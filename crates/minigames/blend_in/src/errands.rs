//! Errands: each player has one to run at some [`Stop`], and only they know which. Standing still
//! there for a moment does it, just as the townsfolk stand about. Then a bell rings at that stop for
//! everyone: one of the people there is a player.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use rand::Rng;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use super::blend_input::BlendInput;
use super::config::{ERRAND_POINTS, ERRAND_TIME};
use super::figure::{FigureState, GoneOn, Person, Unmasked};
use super::round::{BlendInDirector, Scoreboard};
use super::square::Stop;
use super::{BlendInSystems, PHASE};
use smocka_shared::minigames::countdown::{countdown_ticks, has_started};
use smocka_shared::network::is_host;

/// What a player has to do. Only they are sent it.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Errand {
    pub player: PeerId,
    pub stop: Stop,
    /// The tick they started on, if they're standing there now.
    pub since: Option<Tick>,
}

impl Errand {
    /// The first errand of `player`, who's at `at`: anywhere but there.
    pub fn first(player: PeerId, at: Vec2, rng: &mut impl Rng) -> Self {
        Self {
            player,
            stop: another_stop(Stop::around(at), rng),
            since: None,
        }
    }

    /// Give them another errand, at some other stop.
    pub fn renew(&mut self, rng: &mut impl Rng) {
        self.stop = another_stop(Some(self.stop), rng);
        self.since = None;
    }

    /// How much of it is done on tick `now`, from 0 to 1.
    pub fn progress(&self, now: Tick, timestep: Duration) -> f32 {
        let all = countdown_ticks(ERRAND_TIME, timestep) as f32;
        self.since
            .map_or(0.0, |since| ((now - since) as f32 / all).clamp(0.0, 1.0))
    }
}

fn another_stop(but: Option<Stop>, rng: &mut impl Rng) -> Stop {
    let others: Vec<Stop> = Stop::ALL
        .into_iter()
        .filter(|stop| Some(*stop) != but)
        .collect();
    others.choose(rng).copied().unwrap_or(Stop::Fountain)
}

/// Someone ran an errand at this stop just now. Everyone gets to know, but not who it was. Gone
/// again a moment later.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrandDone {
    pub stop: Stop,
}

/// Registers errands, and has the host see to them.
pub struct ErrandsPlugin;

impl Plugin for ErrandsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Errand>().replicate();
        app.component::<ErrandDone>().replicate();
        app.add_observer(announce_errand);
        app.add_systems(
            FixedUpdate,
            run_errands
                .in_set(BlendInSystems::Errands)
                .run_if(is_host)
                .run_if(resource_exists::<BlendInDirector>)
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

/// Log on every peer where an errand was run, but not by whom: that's for them to find out.
fn announce_errand(trigger: On<Add<ErrandDone>>, done: Query<&ErrandDone>) {
    if let Ok(done) = done.get(trigger.entity) {
        debug!("Someone ran an errand at the {}", done.stop.name());
    }
}

/// Host only: give `player` their errands, starting with one for someone at `at`.
pub(super) fn give_errands(
    commands: &mut Commands,
    player: PeerId,
    link: Entity,
    at: Vec2,
    rng: &mut impl Rng,
) {
    commands.spawn((
        Errand::first(player, at, rng),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::Single(player)),
        // Removed when their client disconnects.
        ControlledBy {
            owner: link,
            lifetime: Lifetime::default(),
        },
    ));
}

/// The players who are on the square now, and what they're doing there.
type PlayersAbout<'w, 's> = Query<
    'w,
    's,
    (
        &'static Person,
        &'static FigureState,
        Option<&'static ActionState<BlendInput>>,
    ),
    Without<Unmasked>,
>;

/// Host only: see who's standing where they have to be, and for how long, and ring the bell for
/// whoever is done.
fn run_errands(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    director: Res<BlendInDirector>,
    players: PlayersAbout,
    mut errands: Query<&mut Errand>,
    mut boards: Query<&mut Scoreboard>,
    mut commands: Commands,
) {
    if director.is_over() {
        return;
    }
    let (now, timestep) = (timeline.tick(), fixed.timestep());
    for mut errand in &mut errands {
        let busy = players
            .iter()
            .find(|(person, ..)| person.0.player == errand.player)
            .is_some_and(|(_, state, input)| {
                let still = input.is_none_or(|input| input.0.direction() == Vec2::ZERO);
                still && state.is_strolling() && errand.stop.is_at(state.position)
            });
        let since = match errand.since {
            Some(since) if busy => since,
            None if busy => now,
            _ => {
                if errand.since.is_some() {
                    errand.since = None;
                }
                continue;
            }
        };
        if errand.since != Some(since) {
            errand.since = Some(since);
        }
        if errand.progress(now, timestep) < 1.0 {
            continue;
        }
        let stop = errand.stop;
        if let Ok(mut board) = boards.single_mut()
            && let Some(entry) = board.entry_mut(errand.player)
        {
            entry.points += ERRAND_POINTS;
            entry.errands += 1;
        }
        errand.renew(&mut rand::rng());
        commands.spawn((
            ErrandDone { stop },
            GoneOn::after(now, timestep),
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::math::Vec2;
    use lightyear::prelude::{PeerId, Tick};
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::Errand;
    use crate::square::Stop;

    #[test]
    fn the_next_errand_is_always_somewhere_else() {
        let mut rng = StdRng::seed_from_u64(10);
        let ada = PeerId::Netcode(1);
        for stop in Stop::ALL {
            for _ in 0..50 {
                let mut errand = Errand::first(ada, stop.random_spot(&mut rng), &mut rng);
                assert_ne!(errand.stop, stop);
                let before = errand.stop;
                errand.renew(&mut rng);
                assert_ne!(errand.stop, before);
            }
        }
    }

    #[test]
    fn an_errand_progresses_only_while_someone_is_on_it() {
        let timestep = Duration::from_millis(10);
        let mut errand = Errand::first(
            PeerId::Netcode(1),
            Vec2::ZERO,
            &mut StdRng::seed_from_u64(11),
        );
        assert!(errand.progress(Tick(500), timestep) <= 0.0);
        errand.since = Some(Tick(500));
        let halfway = errand.progress(Tick(575), timestep);
        assert!((halfway - 0.5).abs() < 0.01, "{halfway}");
        assert!(errand.progress(Tick(650), timestep) >= 1.0);
        // A joiner hears of it from a tick ahead of its own.
        assert!(errand.progress(Tick(490), timestep) <= 0.0);
    }
}
