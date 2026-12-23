//! The run as a whole: which slope it's on, who has finished or been buried, and when it ends. The
//! host decides all of it; clients see each skier's replicated [`RunStatus`] and the [`LastCall`].

use std::cmp::Ordering;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{FINISH_GRACE, Obstacles, RunLength};
use super::movement::seconds_into_run;
use super::skier::{Skier, SkierState};
use super::slope::{Course, Slope};
use super::{AVALANCHE_SETTING, LENGTH_SETTING, OBSTACLES_SETTING, PHASE, SkiingSystems};
use crate::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use crate::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use crate::minigames::racing::race::lap_time_label;
use crate::minigames::settings::MinigameSettings;
use crate::network::is_host;

/// How a skier's run is going. On each skier, decided by the host and replicated.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Skiing,
    /// Over the finish line.
    Finished {
        /// Counting from 1.
        place: u32,
        /// How long it took, in milliseconds.
        millis: u32,
    },
    /// The avalanche got them.
    Buried,
}

/// The tick the run ends on, whoever's still on it. On the same entity as its [`Slope`], from when
/// the first skier finishes.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastCall(pub Tick);

/// Host only: how the next run is timed, and which slope it's on. What the host picks in the lobby
/// comes on top: [`LENGTH_SETTING`], [`OBSTACLES_SETTING`] and [`AVALANCHE_SETTING`].
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunRules {
    /// Defaults to [`START_COUNTDOWN`].
    pub countdown: Duration,
    /// Defaults to [`FINISH_GRACE`].
    pub finish_grace: Duration,
    /// Which slope. A new one every time by default.
    pub seed: Option<u64>,
}

impl Default for RunRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            finish_grace: FINISH_GRACE,
            seed: None,
        }
    }
}

/// Host only: who got down, in order, and who was buried (with their distance). Exists while
/// skiing.
#[derive(Resource, Debug, Default)]
pub struct RunDirector {
    /// Players who leave after finishing stay in it.
    finishers: Vec<(Skier, Duration)>,
    /// Players who leave after being buried stay in it so a 2-player run still awards a winner.
    buried: Vec<(Skier, f32)>,
    /// Set once the run has handed control back to the session, so it only does that once.
    over: bool,
}

/// Registers what's replicated about the run, and runs it on the host.
pub struct RunPlugin;

impl Plugin for RunPlugin {
    fn build(&self, app: &mut App) {
        app.component::<RunStatus>().replicate();
        app.component::<LastCall>().replicate();
        app.init_resource::<RunRules>();
        app.add_systems(OnEnter(PHASE), start_run.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<RunDirector>();
        });
        app.add_systems(
            FixedUpdate,
            (
                judge_skiers.in_set(SkiingSystems::Judge),
                end_run.in_set(SkiingSystems::Finish),
            )
                .run_if(is_host)
                .run_if(resource_exists::<RunDirector>)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(Update, (log_slope, log_statuses).run_if(in_state(PHASE)));
    }
}

/// Host only: pick the slope and start the countdown. The [`Slope`] goes on the same entity as the
/// [`StartTick`], so they reach every peer together.
pub(super) fn start_run(
    rules: Res<RunRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let slope = Slope {
        seed: rules.seed.unwrap_or_else(rand::random),
        length: RunLength::from_setting(settings.get(LENGTH_SETTING)),
        obstacles: Obstacles::from_setting(settings.get(OBSTACLES_SETTING)),
        avalanche: settings.get(AVALANCHE_SETTING) != 0,
    };
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "A {} m ski run starts in {} s, on tick {}",
        slope.length.metres(),
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        slope,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(RunDirector::default());
}

/// Log the slope on every peer, so two that somehow differ can be told apart.
fn log_slope(slopes: Query<&Slope, Added<Slope>>) {
    for slope in &slopes {
        info!("Skiing on {slope:?}");
    }
}

/// Log finishes and burials on every peer as it hears of them.
fn log_statuses(skiers: Query<(&Skier, &SkierState, &RunStatus), Changed<RunStatus>>) {
    for (skier, state, status) in &skiers {
        match status {
            RunStatus::Skiing => {}
            RunStatus::Finished { place, millis } => debug!(
                "{} ({:?}) finished in place {place} after {}",
                skier.name,
                skier.owner,
                time_label(*millis)
            ),
            RunStatus::Buried => debug!(
                "The avalanche buried {} ({:?}) {:.0} m down",
                skier.name,
                skier.owner,
                state.down()
            ),
        }
    }
}

/// Host only: who crossed the finish line this tick, and who the avalanche reached. Those who
/// cross it on the same tick finish in the order they'd have crossed it in between ticks.
fn judge_skiers(
    rules: Res<RunRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    run: Single<(Entity, &StartTick, &Course, Has<LastCall>)>,
    mut director: ResMut<RunDirector>,
    mut skiers: Query<(&Skier, &SkierState, &mut RunStatus)>,
    mut commands: Commands,
) {
    let (run, start, course, last_call) = *run;
    let tick = timeline.tick();
    if !start.has_started(tick) {
        return;
    }
    let seconds = seconds_into_run(*start, tick, fixed.timestep());
    let front = course.slope().avalanche_front(seconds);
    let mut over_the_line = Vec::new();
    for (skier, state, mut status) in &mut skiers {
        if *status != RunStatus::Skiing {
            continue;
        }
        let past = state.down() - course.length();
        if past >= 0.0 {
            // When in the tick they crossed it.
            let ago = (past / state.velocity().y.max(1.0)).min(fixed.timestep().as_secs_f32());
            over_the_line.push((seconds - ago, skier, status));
        } else if state.down() <= front {
            *status = RunStatus::Buried;
            director.buried.push((skier.clone(), state.down()));
        }
    }
    if over_the_line.is_empty() {
        return;
    }
    over_the_line.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (seconds, skier, mut status) in over_the_line {
        let time = Duration::from_secs_f32(seconds.max(0.0));
        director.finishers.push((skier.clone(), time));
        *status = RunStatus::Finished {
            place: director.finishers.len() as u32,
            millis: time.as_millis() as u32,
        };
    }
    if !last_call {
        let ends = tick + countdown_ticks(rules.finish_grace, fixed.timestep()) as i32;
        info!(
            "First skier down: the run ends in {} s unless everyone finishes",
            rules.finish_grace.as_secs()
        );
        commands.entity(run).insert(LastCall(ends));
    }
}

/// Host only: end the run once nobody's still skiing, or on the [`LastCall`]. If fewer than two
/// skiers are left before anyone has finished, abandon it: there's nobody left to race.
fn end_run(
    timeline: Res<LocalTimeline>,
    run: Single<(&Course, Option<&LastCall>)>,
    skiers: Query<(&Skier, &SkierState, &RunStatus)>,
    mut director: ResMut<RunDirector>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    if skiers.iter().len() < 2 && director.finishers.is_empty() && director.buried.is_empty() {
        match skiers.iter().next() {
            Some((skier, ..)) => info!(
                "Abandoning the ski run: every other player left, leaving {} ({:?}) alone before \
                 anyone finished",
                skier.name, skier.owner
            ),
            None => info!("Abandoning the ski run: every skier's player has left"),
        }
        director.over = true;
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }
    let (course, last_call) = *run;
    let still_skiing = skiers
        .iter()
        .any(|(.., status)| *status == RunStatus::Skiing);
    let time_is_up = last_call.is_some_and(|last_call| timeline.tick() >= last_call.0);
    if still_skiing && !time_is_up {
        return;
    }
    let mut others: Vec<_> = skiers
        .iter()
        .filter(|(.., status)| !matches!(status, RunStatus::Finished { .. }))
        .map(|(skier, state, status)| (skier.clone(), state.down(), *status))
        .collect();
    for (buried_skier, down) in &director.buried {
        if !skiers.iter().any(|(s, ..)| s.owner == buried_skier.owner)
            && !director
                .finishers
                .iter()
                .any(|(s, _)| s.owner == buried_skier.owner)
        {
            others.push((buried_skier.clone(), *down, RunStatus::Buried));
        }
    }
    let placements = run_placements(&director.finishers, others);
    let summary = run_summary(course.length(), &director.finishers);
    info!(
        "Ski run over ({}). {summary}",
        if still_skiing {
            "time ran out after the first finish"
        } else {
            "nobody's still skiing"
        }
    );
    director.over = true;
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// The final order: the finishers in the order they finished, with their times, then everyone else
/// by how far they got.
pub fn run_placements(
    finishers: &[(Skier, Duration)],
    mut others: Vec<(Skier, f32, RunStatus)>,
) -> Vec<Placement> {
    others.sort_by(|a, b| b.1.total_cmp(&a.1));
    finishers
        .iter()
        .map(|(skier, time)| (skier, lap_time_label(*time)))
        .chain(others.iter().map(|(skier, down, status)| {
            let metres = down.max(0.0) as u32;
            let note = match status {
                RunStatus::Buried => format!("buried at {metres} m"),
                RunStatus::Skiing | RunStatus::Finished { .. } => format!("{metres} m"),
            };
            (skier, note)
        }))
        .zip(1..)
        .map(|((skier, note), place)| Placement {
            player: skier.owner,
            name: skier.name.clone(),
            color: skier.color,
            place,
            note,
        })
        .collect()
}

/// The results screen's line under the headline.
pub fn run_summary(length: f32, finishers: &[(Skier, Duration)]) -> String {
    match finishers.first() {
        Some((skier, time)) => format!(
            "{} skied {length} m in {}",
            skier.name,
            lap_time_label(*time)
        ),
        None => "The avalanche got everyone".into(),
    }
}

/// A finish time, e.g. "41.32 s".
pub fn time_label(millis: u32) -> String {
    lap_time_label(Duration::from_millis(millis.into()))
}

/// Orders skiers from first to last, by how their run is going and how far down they are.
pub fn running_order(a: (RunStatus, f32), b: (RunStatus, f32)) -> Ordering {
    let place = |status| match status {
        RunStatus::Finished { place, .. } => place,
        RunStatus::Skiing | RunStatus::Buried => u32::MAX,
    };
    place(a.0).cmp(&place(b.0)).then(b.1.total_cmp(&a.1))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use lightyear::prelude::PeerId;

    use super::{RunStatus, run_placements, run_summary, running_order, time_label};
    use crate::minigames::skiing::skier::Skier;

    fn skier(number: u8) -> Skier {
        Skier {
            owner: PeerId::Netcode(number.into()),
            name: format!("Player {number}"),
            color: number,
        }
    }

    #[test]
    fn finishers_come_first_then_whoever_got_furthest() {
        let finishers = [
            (skier(3), Duration::from_millis(41_320)),
            (skier(1), Duration::from_millis(43_000)),
        ];
        let others = vec![
            (skier(2), 412.7, RunStatus::Buried),
            (skier(4), 800.2, RunStatus::Skiing),
        ];
        let order: Vec<_> = run_placements(&finishers, others)
            .into_iter()
            .map(|placement| (placement.place, placement.name, placement.note))
            .collect();
        let expected = [
            (1, "Player 3", "41.32 s"),
            (2, "Player 1", "43.00 s"),
            (3, "Player 4", "800 m"),
            (4, "Player 2", "buried at 412 m"),
        ]
        .map(|(place, name, note)| (place, name.to_string(), note.to_string()));
        assert_eq!(order, expected);
    }

    #[test]
    fn whoever_got_furthest_wins_if_nobody_gets_down() {
        let others = vec![
            (skier(1), 100.0, RunStatus::Buried),
            (skier(2), 300.0, RunStatus::Buried),
        ];
        let placements = run_placements(&[], others);
        assert_eq!(placements[0].name, "Player 2");
        assert_eq!(run_summary(900.0, &[]), "The avalanche got everyone");
    }

    #[test]
    fn the_summary_says_who_won_and_how_fast() {
        let finishers = [(skier(2), Duration::from_millis(41_320))];
        assert_eq!(
            run_summary(900.0, &finishers),
            "Player 2 skied 900 m in 41.32 s"
        );
        assert_eq!(time_label(62_350), "1:02.35");
    }

    #[test]
    fn orders_skiers_on_the_way_down() {
        let finished = |place| RunStatus::Finished { place, millis: 0 };
        let mut skiers = [
            (RunStatus::Skiing, 10.0),
            (finished(2), 950.0),
            (RunStatus::Buried, 50.0),
            (finished(1), 930.0),
        ];
        skiers.sort_by(|a, b| running_order(*a, *b));
        assert_eq!(
            skiers
                .iter()
                .map(|skier| skier.1 as u32)
                .collect::<Vec<_>>(),
            [930, 950, 50, 10]
        );
    }

    #[test]
    fn buried_player_quitting_still_ends_with_a_winner() {
        use bevy::ecs::system::RunSystemOnce;
        use bevy::prelude::*;
        use lightyear::prelude::LocalTimeline;

        use super::{RunDirector, end_run};
        use crate::minigames::outcome::MinigameEnded;
        use crate::minigames::skiing::config::{Obstacles, RunLength};
        use crate::minigames::skiing::skier::SkierState;
        use crate::minigames::skiing::slope::{Course, Slope};

        #[derive(Resource, Default)]
        struct Outcome(Option<MinigameEnded>);

        let mut world = World::new();
        world.init_resource::<LocalTimeline>();
        world.init_resource::<Outcome>();
        world.add_observer(|trigger: On<MinigameEnded>, mut outcome: ResMut<Outcome>| {
            outcome.0 = Some(trigger.event().clone());
        });
        let slope = Slope {
            seed: 1,
            length: RunLength::Short,
            obstacles: Obstacles::Few,
            avalanche: true,
        };
        world.spawn(Course::new(slope));
        let survivor = skier(1);
        let quit_buried = skier(2);
        world.spawn((
            survivor.clone(),
            SkierState::standing_at(bevy::math::Vec3::new(0.0, 0.0, -500.0)),
            RunStatus::Finished {
                place: 1,
                millis: 20_000,
            },
        ));
        world.insert_resource(RunDirector {
            finishers: vec![(survivor.clone(), std::time::Duration::from_secs(20))],
            buried: vec![(quit_buried.clone(), 200.0)],
            over: false,
        });
        world.run_system_once(end_run).unwrap();
        let Some(MinigameEnded::Won(result)) = &world.resource::<Outcome>().0 else {
            panic!("expected Won, got {:?}", world.resource::<Outcome>().0);
        };
        assert_eq!(result.placements.len(), 2);
        assert_eq!(result.placements[0].player, survivor.owner);
        assert_eq!(result.placements[1].player, quit_buried.owner);
    }
}
