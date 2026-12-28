//! When a round of Dodge starts and ends: the countdown, knockouts, the time limit and the
//! placements.
//!
//! The host keeps [`DodgeDirector`] for the round, with the tick each player went out on, so
//! players who go out together share a place. The round ends once at most one dodger is left, or
//! when time is up, when those left are placed by their hearts.

use std::f32::consts::TAU;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::config::{HEART_FIRST_DELAY, HEART_INTERVAL, HazardChoice, TIME_LIMIT};
use super::dodger::{Dodger, Hearts};
use super::hazards::{Lasers, seconds_since};
use super::launcher::Launcher;
use super::{DodgeSystems, HAZARDS_SETTING, PHASE};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;

/// Host only: how the next round of Dodge goes. Tests change it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DodgeRules {
    /// How long everyone waits at their spawn before they can move.
    pub countdown: Duration,
    /// How long the round lasts at most, from the end of the countdown.
    pub time_limit: Duration,
    /// Whether the picked hazards come by themselves. Without, there are only those someone
    /// [launches](super::launcher::spawn_hazard).
    pub hazards: bool,
    /// How long after the start the first heart to pick up may come.
    pub heart_first_delay: Duration,
    /// How long after its time is up the next may.
    pub heart_interval: Duration,
}

impl Default for DodgeRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            time_limit: TIME_LIMIT,
            hazards: true,
            heart_first_delay: HEART_FIRST_DELAY,
            heart_interval: HEART_INTERVAL,
        }
    }
}

/// The tick time is up on. On the round's entity, next to its [`StartTick`].
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndTick(pub Tick);

impl EndTick {
    /// Whole seconds left on tick `now` of a round that starts on tick `start`, rounded up. The
    /// clock waits for the start.
    pub fn seconds_left(self, start: StartTick, now: Tick, timestep: Duration) -> u32 {
        let now = now.max(start.0);
        seconds_since(now, self.0, timestep).max(0.0).ceil() as u32
    }
}

/// Host only: who is out so far in this round. Exists while playing.
#[derive(Resource, Debug, Default)]
pub struct DodgeDirector {
    /// Knocked-out dodgers in the order they went out, with the tick they went out on.
    knocked_out: Vec<(Dodger, Tick)>,
    /// Those who went out and don't have a cannon yet, and where they went out (x, z).
    waiting: Vec<(Dodger, Vec2)>,
    /// Set once the round has handed control back to the session, so it only does that once.
    over: bool,
}

impl DodgeDirector {
    /// Record that `dodger` was knocked out on `tick`, at `spot` (x, z).
    pub fn record_knockout(&mut self, dodger: Dodger, tick: Tick, spot: Vec2) {
        self.waiting.push((dodger.clone(), spot));
        self.knocked_out.push((dodger, tick));
    }

    /// Whether the round has ended.
    pub(super) fn is_over(&self) -> bool {
        self.over
    }

    /// Whether anyone who went out is waiting for a cannon (see
    /// [`cannoneer`](super::cannoneer)).
    pub(super) fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Those waiting for a cannon, and where they went out (x, z). They don't wait any longer.
    pub(super) fn take_waiting(&mut self) -> Vec<(Dodger, Vec2)> {
        std::mem::take(&mut self.waiting)
    }
}

/// Sets rounds up and ends them.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<EndTick>().replicate();
        app.init_resource::<DodgeRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<DodgeDirector>();
        });
        app.add_systems(
            FixedUpdate,
            end_round
                .in_set(DodgeSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<DodgeDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: set the round and its hazards up, and count down to its start (see
/// [`countdown`](smocka_shared::minigames::countdown)).
pub(super) fn start_round(
    rules: Res<DodgeRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let hazards = HazardChoice::from_setting(settings.get(HAZARDS_SETTING));
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    let end = start.0 + countdown_ticks(rules.time_limit, fixed.timestep()) as i32;
    info!(
        "Dodge (hazards: {}) starts in {} s, on tick {}, and ends by tick {}",
        hazards.name(),
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0,
        end.0
    );
    let mut round = commands.spawn((
        start,
        EndTick(end),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    if rules.hazards && hazards.lasers() {
        let mut rng = rand::rng();
        round.insert(Lasers {
            angle: rng.random_range(0.0..TAU),
            reversed: rng.random_bool(0.5),
            pace: hazards.pace(),
        });
    }
    if rules.hazards {
        commands.insert_resource(Launcher::new(hazards));
    }
    commands.insert_resource(DodgeDirector::default());
}

/// Host only: finish once at most one dodger is left or time is up, or abandon the round if
/// everyone else left before anyone went out.
pub(super) fn end_round(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    round: Single<(&StartTick, &EndTick)>,
    mut director: ResMut<DodgeDirector>,
    dodgers: Query<(&Dodger, &Hearts)>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let (start, end) = *round;
    let time_up = timeline.tick() >= end.0;
    let standing: Vec<(Dodger, u32)> = dodgers
        .iter()
        .filter(|(_, hearts)| hearts.left > 0)
        .map(|(dodger, hearts)| (dodger.clone(), hearts.left))
        .collect();
    if standing.len() >= 2 && !time_up {
        return;
    }
    director.over = true;

    if standing.len() < 2 && director.knocked_out.is_empty() {
        match standing.first() {
            Some((dodger, _)) => info!(
                "Abandoning Dodge: every other player left, leaving {} ({:?}) alone",
                dodger.name, dodger.owner
            ),
            None => info!("Abandoning Dodge: every player has left"),
        }
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }

    let knocked_out: Vec<(Dodger, Tick, f32)> = director
        .knocked_out
        .iter()
        .map(|(dodger, tick)| {
            let lasted = seconds_since(start.0, *tick, fixed.timestep());
            (dodger.clone(), *tick, lasted)
        })
        .collect();
    let placements = dodge_placements(&standing, &knocked_out);
    let summary = summary(standing.len());
    let winners: Vec<&str> = placements
        .iter()
        .filter(|placement| placement.place == 1)
        .map(|placement| placement.name.as_str())
        .collect();
    info!("Dodge over ({summary}): winner(s) {winners:?}");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// The results screen's line under the headline, with `standing` players left at the end.
fn summary(standing: usize) -> String {
    match standing {
        0 => "No survivors".into(),
        1 => "Last one standing".into(),
        _ => format!("Time's up, {standing} still standing"),
    }
}

/// Final placements: first those still `standing`, with the hearts they have left, by the most
/// hearts. Then those `knocked_out`, with the tick they went out on and how many seconds they
/// lasted, from the last to go out to the first. Those with as many hearts, or who went out on the
/// same tick, share a place, and the next place skips ahead.
pub fn dodge_placements(
    standing: &[(Dodger, u32)],
    knocked_out: &[(Dodger, Tick, f32)],
) -> Vec<Placement> {
    // What each one is ranked by, best first. Everyone standing beats everyone knocked out.
    let mut ranked: Vec<((u32, Tick), &Dodger, String)> = standing
        .iter()
        .map(|(dodger, hearts)| {
            let note = match hearts {
                1 => "1 heart left".into(),
                _ => format!("{hearts} hearts left"),
            };
            ((*hearts, Tick(0)), dodger, note)
        })
        .chain(knocked_out.iter().map(|(dodger, tick, lasted)| {
            (
                (0, *tick),
                dodger,
                format!("lasted {}", clock(*lasted as u32)),
            )
        }))
        .collect();
    ranked.sort_by_key(|(rank, _, _)| std::cmp::Reverse(*rank));

    let mut placements: Vec<Placement> = Vec::with_capacity(ranked.len());
    let mut previous = None;
    for (index, (rank, dodger, note)) in ranked.into_iter().enumerate() {
        let place = match placements.last() {
            Some(last) if previous == Some(rank) => last.place,
            _ => index as u32 + 1,
        };
        previous = Some(rank);
        placements.push(Placement {
            player: dodger.owner,
            name: dodger.name.clone(),
            color: dodger.color,
            place,
            note,
        });
    }
    placements
}

/// Whole seconds as `M:SS`.
pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use lightyear::prelude::{PeerId, Tick};

    use super::{EndTick, clock, dodge_placements, summary};
    use crate::dodger::Dodger;
    use smocka_shared::minigames::countdown::StartTick;

    fn dodger(name: &str) -> Dodger {
        Dodger {
            owner: PeerId::Netcode(name.len() as u64),
            name: name.into(),
            color: 0,
        }
    }

    fn places(standing: &[(Dodger, u32)], out: &[(Dodger, Tick, f32)]) -> Vec<String> {
        dodge_placements(standing, out)
            .iter()
            .map(super::Placement::describe)
            .collect()
    }

    #[test]
    fn the_last_one_standing_wins_and_the_first_one_out_is_last() {
        let out = [
            (dodger("Bo"), Tick(1000), 8.0),
            (dodger("Cy"), Tick(9000), 70.3),
        ];
        assert_eq!(
            places(&[(dodger("Ada"), 1)], &out),
            [
                "1st Ada (1 heart left)",
                "2nd Cy (lasted 1:10)",
                "3rd Bo (lasted 0:08)",
            ]
        );
    }

    #[test]
    fn going_out_together_shares_the_place() {
        let out = [
            (dodger("Ada"), Tick(500), 4.0),
            (dodger("Bo"), Tick(900), 7.0),
            (dodger("Cy"), Tick(900), 7.0),
        ];
        assert_eq!(
            places(&[], &out),
            [
                "1st Bo (lasted 0:07)",
                "1st Cy (lasted 0:07)",
                "3rd Ada (lasted 0:04)",
            ]
        );
    }

    #[test]
    fn when_time_is_up_hearts_decide() {
        let standing = [(dodger("Ada"), 1), (dodger("Bo"), 3), (dodger("Cy"), 3)];
        assert_eq!(
            places(&standing, &[(dodger("Dee"), Tick(9), 0.5)]),
            [
                "1st Bo (3 hearts left)",
                "1st Cy (3 hearts left)",
                "3rd Ada (1 heart left)",
                "4th Dee (lasted 0:00)",
            ]
        );
    }

    #[test]
    fn says_how_it_ended() {
        assert_eq!(summary(0), "No survivors");
        assert_eq!(summary(1), "Last one standing");
        assert_eq!(summary(3), "Time's up, 3 still standing");
    }

    #[test]
    fn the_clock_waits_for_the_start_and_stops_at_zero() {
        let tick = Duration::from_millis(10);
        let (start, end) = (StartTick(Tick(100)), EndTick(Tick(6100)));
        assert_eq!(end.seconds_left(start, Tick(0), tick), 60);
        assert_eq!(end.seconds_left(start, Tick(100), tick), 60);
        assert_eq!(end.seconds_left(start, Tick(6050), tick), 1);
        assert_eq!(end.seconds_left(start, Tick(7000), tick), 0);
        assert_eq!(clock(61), "1:01");
    }
}
