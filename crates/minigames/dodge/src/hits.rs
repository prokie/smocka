//! Hazards hitting dodgers: each hit costs a heart, throws the dodger, and leaves them a moment
//! when nothing can hit them. The host decides for everyone, and each joiner predicts it for their
//! own dodger. Knocking out is up to the host alone.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::*;

use super::cannoneer::Cannoneer;
use super::config::SAFE_AFTER_HIT;
use super::dodger::{Dodger, DodgerState, Hearts};
use super::hazards::{Bomb, Cannonball, Lasers, seconds_since};
use super::round::DodgeDirector;
use super::{DodgeSystems, PHASE};
use smocka_shared::minigames::countdown::{StartTick, countdown_ticks, has_started};
use smocka_shared::network::Simulated;
use smocka_shared::party::PartyStats;
use smocka_shared::session::undecided;

/// Hits dodgers with the hazards each tick.
pub struct HitsPlugin;

impl Plugin for HitsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            take_hits
                .in_set(DodgeSystems::Hit)
                .run_if(in_state(PHASE))
                .run_if(undecided)
                .run_if(has_started),
        );
    }
}

/// Every hazard in play, on the tick this peer simulates.
#[derive(SystemParam)]
struct Hazards<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    start: Single<'w, 's, &'static StartTick>,
    lasers: Query<'w, 's, &'static Lasers>,
    balls: Query<'w, 's, &'static Cannonball>,
    bombs: Query<'w, 's, &'static Bomb>,
    crews: Query<'w, 's, &'static Cannoneer>,
}

/// What hit a dodger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hazard {
    Laser,
    /// With the player who fired it, if any.
    Cannonball(Option<PeerId>),
    Bomb,
}

impl Hazards<'_, '_> {
    /// What hits a dodger with its feet at `feet` now, if anything, and the velocity it throws the
    /// dodger at.
    fn hit(&self, feet: Vec3) -> Option<(Hazard, Vec3)> {
        let since = |tick: Tick| seconds_since(tick, self.timeline.tick(), self.fixed.timestep());
        let laser = || {
            self.lasers
                .iter()
                .find_map(|lasers| lasers.hit(since(self.start.0), feet))
                .map(|thrown| (Hazard::Laser, thrown))
        };
        let ball = || {
            self.balls.iter().find_map(|ball| {
                let thrown = ball.hit(since(ball.fires_at), feet)?;
                Some((Hazard::Cannonball(ball.fired_by), thrown))
            })
        };
        let bomb = || {
            self.bombs
                .iter()
                .find_map(|bomb| bomb.hit(since(bomb.lands_at), feet))
                .map(|thrown| (Hazard::Bomb, thrown))
        };
        laser().or_else(ball).or_else(bomb)
    }

    /// What logs call `hazard`, with who is behind it.
    fn describe(&self, hazard: Hazard) -> String {
        match hazard {
            Hazard::Laser => "a laser".into(),
            Hazard::Cannonball(None) => "a cannonball".into(),
            Hazard::Cannonball(Some(owner)) => {
                let crew = self.crews.iter().find(|crew| crew.owner == owner);
                let name = crew.map_or("someone gone", |crew| crew.name.as_str());
                format!("a cannonball from {name} ({owner:?})")
            }
            Hazard::Bomb => "a bomb".into(),
        }
    }
}

/// The dodgers this peer decides hits for: all of them on the host, and a joiner's own.
type SimulatedDodgers<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Dodger,
        &'static mut DodgerState,
        &'static mut Hearts,
    ),
    Simulated,
>;

/// Lightyear re-runs it during rollback, so it only reads the tick, the hazards and the state.
/// Only the host has a [`DodgeDirector`], and logs and records what happened.
fn take_hits(
    hazards: Hazards,
    mut dodgers: SimulatedDodgers,
    mut director: Option<ResMut<DodgeDirector>>,
    mut stats: Option<ResMut<PartyStats>>,
    mut commands: Commands,
) {
    let tick = hazards.timeline.tick();
    let safe_for = countdown_ticks(SAFE_AFTER_HIT, hazards.fixed.timestep());
    for (entity, dodger, mut state, mut hearts) in &mut dodgers {
        if !hearts.can_be_hit(tick) {
            continue;
        }
        let Some((hazard, thrown)) = hazards.hit(state.position) else {
            continue;
        };
        hearts.left -= 1;
        hearts.safe_until = Some(tick + safe_for as i32);
        state.velocity = thrown;

        let Some(director) = director.as_deref_mut() else {
            continue;
        };
        let fired_by = match hazard {
            Hazard::Cannonball(owner) => owner,
            Hazard::Laser | Hazard::Bomb => None,
        };
        let hazard = hazards.describe(hazard);
        debug!(
            "{} ({:?}) hit by {hazard}: {} of {} hearts left",
            dodger.name, dodger.owner, hearts.left, hearts.max
        );
        if let Some(stats) = stats.as_deref_mut() {
            stats.record_hazard_hit(dodger.owner);
        }
        if hearts.left == 0 {
            info!(
                "{} ({:?}) knocked out by {hazard} on tick {}",
                dodger.name, dodger.owner, tick.0
            );
            if let (Some(stats), Some(cannoneer)) = (stats.as_deref_mut(), fired_by) {
                stats.record_takedown(cannoneer, dodger.owner);
            }
            director.record_knockout(dodger.clone(), tick, state.ground());
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{Interpolated, LocalTimeline, PeerId, Tick};

    use super::{seconds_since, take_hits};
    use crate::config::HazardChoice;
    use crate::dodge_input::DodgeInput;
    use crate::dodger::{Dodger, DodgerState, Hearts};
    use crate::hazards::{Bomb, Cannonball, Lasers};
    use crate::launcher::{Launcher, launch};
    use crate::movement::step;
    use crate::round::DodgeDirector;
    use smocka_shared::minigames::countdown::StartTick;

    const TIMESTEP: Duration = Duration::from_nanos(7_812_500);
    const DT: f32 = 1.0 / 128.0;

    /// A round that started on tick 0, on tick 0.
    fn round() -> World {
        let mut world = World::new();
        world.init_resource::<LocalTimeline>();
        world.insert_resource(Time::<Fixed>::from_duration(TIMESTEP));
        world.spawn(StartTick(Tick(0)));
        world
    }

    fn dodger(hearts: u32) -> impl Bundle {
        (
            Dodger {
                owner: PeerId::Netcode(1),
                name: "Ada".into(),
                color: 0,
            },
            DodgerState::standing_at(Vec2::new(0.0, 5.0)),
            Hearts::full(hearts),
        )
    }

    fn bomb_on(dodger: Entity, world: &mut World) {
        let target = world.get::<DodgerState>(dodger).unwrap().ground();
        let lands_at = world.resource::<LocalTimeline>().tick();
        world.spawn(Bomb { target, lands_at });
    }

    #[test]
    fn a_hit_costs_a_heart_and_throws_but_not_twice_in_a_row() {
        let mut world = round();
        let ada = world.spawn(dodger(3)).id();
        bomb_on(ada, &mut world);
        for _ in 0..2 {
            world.run_system_once(take_hits).unwrap();
            assert_eq!(world.get::<Hearts>(ada).unwrap().left, 2);
        }
        assert!(world.get::<DodgerState>(ada).unwrap().velocity.y > 0.0);
    }

    #[test]
    fn only_the_host_knocks_out_and_nobody_decides_for_interpolated_dodgers() {
        let mut joiner = round();
        let own = joiner.spawn(dodger(1)).id();
        let other = joiner.spawn((dodger(1), Interpolated)).id();
        bomb_on(own, &mut joiner);
        joiner.run_system_once(take_hits).unwrap();
        assert_eq!(joiner.get::<Hearts>(own).unwrap().left, 0);
        assert_eq!(joiner.get::<Hearts>(other).unwrap().left, 1);

        let mut host = round();
        host.init_resource::<DodgeDirector>();
        let ada = host.spawn(dodger(1)).id();
        bomb_on(ada, &mut host);
        host.run_system_once(take_hits).unwrap();
        assert!(host.get_entity(ada).is_err(), "out");
    }

    /// What there is to dodge, as a player sees it.
    struct Seen {
        lasers: Lasers,
        balls: Vec<Cannonball>,
        bombs: Vec<Bomb>,
    }

    impl Seen {
        fn hits(&self, tick: Tick, feet: Vec3) -> bool {
            let since = |from: Tick| seconds_since(from, tick, TIMESTEP);
            let ball = |ball: &Cannonball| ball.hit(since(ball.fires_at), feet).is_some();
            let bomb = |bomb: &Bomb| bomb.hit(since(bomb.lands_at), feet).is_some();
            self.lasers.hit(since(Tick(0)), feet).is_some()
                || self.balls.iter().any(ball)
                || self.bombs.iter().any(bomb)
        }

        /// How many ticks holding `input` keeps a dodger safe, looking most of a second ahead.
        fn safe_for(&self, tick: Tick, mut state: DodgerState, input: DodgeInput) -> u32 {
            (1..110)
                .find(|ahead| {
                    state = step(state, input, DT);
                    self.hits(tick + *ahead as i32, state.position)
                })
                .unwrap_or(110)
        }

        /// What a careful player does: whatever is safe longest, and nothing if that will do.
        fn dodge(&self, tick: Tick, state: DodgerState) -> DodgeInput {
            let inputs = (0..18).map(|choice: i8| DodgeInput {
                run_x: smocka_shared::controls::AnalogAxis::from_f32(f32::from(choice % 3 - 1)),
                run_y: smocka_shared::controls::AnalogAxis::from_f32(f32::from(choice / 3 % 3 - 1)),
                jump: choice >= 9 && state.on_ground(),
            });
            let rank = |input: &DodgeInput| {
                let idle = *input == DodgeInput::default();
                (self.safe_for(tick, state, *input), idle, !input.jump)
            };
            inputs.max_by_key(rank).unwrap_or_default()
        }
    }

    /// How many hits a player takes in the first `seconds` of a round with everything, doing
    /// nothing, or being `careful` and changing their mind up to eight times a second.
    fn hits_taken(seconds: f32, careful: bool) -> u32 {
        let mut world = round();
        world.insert_resource(Launcher::new(HazardChoice::Everything));
        let lasers = Lasers {
            angle: 0.0,
            reversed: false,
            pace: 1.0,
        };
        world.spawn(lasers);
        let player = world.spawn(dodger(1000)).id();
        let mut input = DodgeInput::default();
        for count in 1..(seconds / DT) as u32 {
            world.resource_mut::<LocalTimeline>().apply_delta(1);
            let tick = Tick(count);
            let state = *world.get::<DodgerState>(player).unwrap();
            if count % 16 == 0 {
                world.run_system_once(launch).unwrap();
                if careful {
                    let seen = Seen {
                        lasers,
                        balls: world.query::<&Cannonball>().iter(&world).copied().collect(),
                        bombs: world.query::<&Bomb>().iter(&world).copied().collect(),
                    };
                    input = seen.dodge(tick, state);
                }
            }
            world.entity_mut(player).insert(step(state, input, DT));
            world.run_system_once(take_hits).unwrap();
        }
        1000 - world.get::<Hearts>(player).unwrap().left
    }

    /// Everything can be dodged, and must be. The hazards are random, so the limits leave room:
    /// doing nothing usually takes 10 hits, and being careful none.
    #[test]
    fn standing_still_loses_and_being_careful_does_not() {
        let (still, careful) = (hits_taken(30.0, false), hits_taken(30.0, true));
        assert!(still >= 5, "{still} hits standing still");
        assert!(careful <= 2, "{careful} hits being careful");
    }
}
