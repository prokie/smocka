//! Run lifecycle for Obstacle Course: picking a deterministic seed, detecting finish-line
//! crossings, starting the grace timer (`LastCall`), ranking finishers by time and others by
//! distance, and abandoning if everyone else leaves before a finish.

use std::cmp::Ordering;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{CourseLength, FINISH_GRACE, HazardSpeed};
use super::course::{BuiltCourse, CourseSpec};
use super::movement::run_elapsed_seconds;
use super::runner::{Runner, RunnerState};
use super::{BUMPS_SETTING, HAZARDS_SETTING, LENGTH_SETTING, ObstacleSystems, PHASE};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::minigames::util::lap_time_label;
use smocka_shared::network::is_host;

/// How a runner's run is going, replicated on each [`Runner`] entity.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    Finished {
        /// 1-based finish place.
        place: u32,
        /// Elapsed time in milliseconds.
        millis: u32,
    },
}

/// The tick the run ends on once the first runner crosses the finish line.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastCall(pub Tick);

/// Host-only timing and course overrides for Obstacle Course (used by tests).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObstacleRules {
    pub countdown: Duration,
    pub finish_grace: Duration,
    pub seed: Option<u64>,
    pub length_override: Option<CourseLength>,
    pub bumps_override: Option<bool>,
}

impl Default for ObstacleRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            finish_grace: FINISH_GRACE,
            seed: None,
            length_override: None,
            bumps_override: None,
        }
    }
}

/// Host-only tracker for finishers during a running Obstacle Course match.
#[derive(Resource, Debug, Default)]
pub struct RunDirector {
    finishers: Vec<(Runner, Duration)>,
    over: bool,
}

/// Registers replicated run components and host judging/ending systems.
pub struct RunPlugin;

impl Plugin for RunPlugin {
    fn build(&self, app: &mut App) {
        app.component::<RunStatus>().replicate();
        app.component::<LastCall>().replicate();
        app.init_resource::<ObstacleRules>();
        app.add_systems(OnEnter(PHASE), start_run.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<RunDirector>();
        });
        app.add_systems(
            FixedUpdate,
            (
                judge_runners.in_set(ObstacleSystems::Judge),
                end_run.in_set(ObstacleSystems::Finish),
            )
                .run_if(is_host)
                .run_if(resource_exists::<RunDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: pick [`CourseSpec`] and spawn it alongside [`StartTick`].
pub(super) fn start_run(
    rules: Res<ObstacleRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let spec = CourseSpec {
        seed: rules.seed.unwrap_or_else(rand::random),
        length: rules
            .length_override
            .unwrap_or_else(|| CourseLength::from_setting(settings.get(LENGTH_SETTING))),
        hazards: HazardSpeed::from_setting(settings.get(HAZARDS_SETTING)),
        bumps: rules
            .bumps_override
            .unwrap_or_else(|| settings.get(BUMPS_SETTING) != 0),
    };
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Starting Obstacle Course ({:?}, {:?}, bumps={}) with seed {}",
        spec.length, spec.hazards, spec.bumps, spec.seed
    );
    commands.spawn((
        start,
        spec,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(RunDirector::default());
}

fn judge_runners(
    rules: Res<ObstacleRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    run: Single<(Entity, &StartTick, &BuiltCourse, Has<LastCall>)>,
    mut director: ResMut<RunDirector>,
    mut runners: Query<(&Runner, &RunnerState, &mut RunStatus)>,
    mut commands: Commands,
) {
    let (run_entity, start, course, has_last_call) = *run;
    let tick = timeline.tick();
    if !start.has_started(tick) {
        return;
    }
    let elapsed = run_elapsed_seconds(*start, tick, fixed.timestep());
    let mut crossed = Vec::new();
    for (runner, state, status) in &mut runners {
        if *status != RunStatus::Running {
            continue;
        }
        if state.position.z <= course.finish_z && state.position.y >= course.finish_y - 1.0 {
            let past = course.finish_z - state.position.z;
            let ago = (past / (-state.velocity.z).max(1.0)).min(fixed.timestep().as_secs_f32());
            crossed.push((elapsed - ago, runner, status));
        }
    }
    if crossed.is_empty() {
        return;
    }
    crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (seconds, runner, mut status) in crossed {
        let time = Duration::from_secs_f32(seconds.max(0.0));
        director.finishers.push((runner.clone(), time));
        *status = RunStatus::Finished {
            place: director.finishers.len() as u32,
            millis: time.as_millis() as u32,
        };
        info!(
            "{} finished Obstacle Course in place {} ({})",
            runner.name,
            director.finishers.len(),
            lap_time_label(time)
        );
    }
    if !has_last_call {
        let ends = tick + countdown_ticks(rules.finish_grace, fixed.timestep()) as i32;
        commands.entity(run_entity).insert(LastCall(ends));
    }
}

fn end_run(
    timeline: Res<LocalTimeline>,
    run: Single<(&BuiltCourse, Option<&LastCall>)>,
    runners: Query<(&Runner, &RunnerState, &RunStatus)>,
    mut director: ResMut<RunDirector>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    if runners.iter().len() < 2 && director.finishers.is_empty() {
        info!("Abandoning Obstacle Course: fewer than two runners remain before any finish");
        director.over = true;
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }
    let (course, last_call) = *run;
    let still_running = runners
        .iter()
        .any(|(.., status)| *status == RunStatus::Running);
    let time_is_up = last_call.is_some_and(|lc| timeline.tick() >= lc.0);
    if still_running && !time_is_up {
        return;
    }
    let others: Vec<(Runner, f32)> = runners
        .iter()
        .filter(|(.., status)| **status == RunStatus::Running)
        .map(|(runner, state, _)| (runner.clone(), course.distance(state.position)))
        .collect();
    let placements = run_placements(&director.finishers, others);
    let summary = run_summary(&director.finishers);
    info!("Obstacle Course over: {summary}");
    director.over = true;
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// Final placements: finishers ordered by finish time, then unfinished runners by furthest distance.
pub fn run_placements(
    finishers: &[(Runner, Duration)],
    mut others: Vec<(Runner, f32)>,
) -> Vec<Placement> {
    others.sort_by(|a, b| b.1.total_cmp(&a.1));
    finishers
        .iter()
        .map(|(r, t)| (r, lap_time_label(*t)))
        .chain(
            others
                .iter()
                .map(|(r, dist)| (r, format!("{} m", dist.max(0.0) as u32))),
        )
        .zip(1u32..)
        .map(|((runner, note), place)| Placement {
            player: runner.owner,
            name: runner.name.clone(),
            color: runner.color,
            place,
            note,
        })
        .collect()
}

/// Summary line for the results screen.
pub fn run_summary(finishers: &[(Runner, Duration)]) -> String {
    match finishers.first() {
        Some((winner, time)) => format!("{} finished in {}", winner.name, lap_time_label(*time)),
        None => "Nobody reached the finish".into(),
    }
}

/// Live race order comparator: finished runners by place, then running runners by furthest distance.
pub fn running_order(a: (RunStatus, f32), b: (RunStatus, f32)) -> Ordering {
    let place = |s| match s {
        RunStatus::Finished { place, .. } => place,
        RunStatus::Running => u32::MAX,
    };
    place(a.0).cmp(&place(b.0)).then(b.1.total_cmp(&a.1))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use lightyear::prelude::PeerId;

    use super::{run_placements, run_summary};
    use crate::runner::Runner;

    fn runner(n: u8) -> Runner {
        Runner {
            owner: PeerId::Netcode(n.into()),
            name: format!("Player {n}"),
            color: n,
            slot: n,
            total: 3,
        }
    }

    #[test]
    fn finishers_rank_by_time_then_others_by_distance() {
        let finishers = [(runner(2), Duration::from_millis(24_500))];
        let others = vec![(runner(1), 62.4), (runner(3), 94.8)];
        let placements = run_placements(&finishers, others);
        assert_eq!(placements[0].name, "Player 2");
        assert_eq!(placements[0].place, 1);
        assert_eq!(placements[1].name, "Player 3");
        assert_eq!(placements[1].note, "94 m");
        assert_eq!(placements[2].name, "Player 1");
        assert_eq!(placements[2].note, "62 m");
        assert_eq!(run_summary(&finishers), "Player 2 finished in 24.50 s");
    }
}
