//! How bots run the Obstacle Course: imagine a few steps and jumps, and take whichever gets
//! furthest and still ends up standing on something.

use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use super::brain::play;
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::countdown::StartTick;
use crate::minigames::obstacle_course::CourseInput;
use crate::minigames::obstacle_course::config::RUNNER_RADIUS;
use crate::minigames::obstacle_course::course::{BuiltCourse, Hazard};
use crate::minigames::obstacle_course::movement::{run_elapsed_seconds, step_runner};
use crate::minigames::obstacle_course::runner::{Runner, RunnerState};

/// How often a bot changes its mind, in ticks.
const THINK_EVERY: std::ops::RangeInclusive<u32> = 7..=12;
/// How far ahead a bot imagines, in steps of [`STEP`] seconds: a bit over a second.
const STEPS: usize = 72;
const STEP: f32 = 1.0 / 64.0;
/// Which ways a bot considers running, in radians to the side of straight ahead.
const WAYS: [f32; 11] = [0.0, 0.25, -0.25, 0.5, -0.5, 0.8, -0.8, 1.3, -1.3, 2.4, -2.4];
/// How many steps from now a bot considers jumping. `None` is not at all.
const JUMPS: [Option<usize>; 5] = [None, Some(0), Some(5), Some(10), Some(18)];
/// Without a jump, a bot only imagines running for this many steps before it stops: it'll have
/// thought again by then.
const RUN_STEPS: usize = 26;
/// The part of the course a bot looks at, in metres from where it is.
const SIGHT: f32 = 22.0;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::ObstacleCourse, run);
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    wanted: CourseInput,
    /// How many ticks until it thinks again.
    think_in: u32,
}

type Me<'w> = (
    &'w Runner,
    &'w RunnerState,
    &'w mut ActionState<CourseInput>,
);

fn run(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    course: Option<Single<(&StartTick, &BuiltCourse)>>,
    runner: Single<Me, With<InputMarker<CourseInput>>>,
    mut mind: Local<Mind>,
) {
    let Some((start, course)) = course.map(Single::into_inner) else {
        return;
    };
    let (runner, state, mut input) = runner.into_inner();
    if mind.think_in == 0 {
        mind.think_in = rand::rng().random_range(THINK_EVERY);
        let seat = (usize::from(runner.slot), usize::from(runner.total));
        let time = run_elapsed_seconds(*start, timeline.tick(), fixed.timestep());
        mind.wanted = best_input(*state, &nearby(course, state.position), time, seat);
    } else {
        // A jump is only pressed for a moment, or the next one wouldn't count.
        mind.wanted.jump &= mind.think_in > 3;
    }
    mind.think_in -= 1;
    input.0 = mind.wanted;
}

/// The part of `course` around `position`, to imagine running on without going through all of it.
fn nearby(course: &BuiltCourse, position: Vec3) -> BuiltCourse {
    let is_near = |z: f32| (z - position.z).abs() < SIGHT;
    BuiltCourse {
        platforms: course
            .platforms
            .iter()
            .filter(|platform| is_near(platform.center.z))
            .copied()
            .collect(),
        hazards: course
            .hazards
            .iter()
            .filter(|hazard| {
                is_near(match hazard {
                    Hazard::Sweeper { pivot, .. } => pivot.z,
                    Hazard::Piston { extended, .. } => extended.z,
                    Hazard::Pendulum { anchor, .. } => anchor.z,
                    Hazard::Bumper { base, .. } => base.z,
                })
            })
            .copied()
            .collect(),
        checkpoints: course.checkpoints.clone(),
        ..*course
    }
}

/// What to do for a runner in `state`, `time` seconds into the run, in `seat` (its slot, and out
/// of how many).
fn best_input(
    state: RunnerState,
    course: &BuiltCourse,
    time: f32,
    seat: (usize, usize),
) -> CourseInput {
    let mut best = (f32::NEG_INFINITY, CourseInput::default());
    let mut consider = |way: Vec2, jump: Option<usize>| {
        let score = judge(state, course, time, seat, way, jump);
        if score > best.0 {
            best = (score, towards(way, jump == Some(0)));
        }
    };
    consider(Vec2::ZERO, None);
    for angle in WAYS {
        // (x, z), where straight ahead is `-z`.
        let way = Vec2::new(angle.sin(), -angle.cos());
        for jump in JUMPS {
            consider(way, jump);
        }
    }
    best.1
}

/// The input to run `way` (x, z).
fn towards(way: Vec2, jump: bool) -> CourseInput {
    CourseInput {
        move_x: AnalogAxis::from_f32(way.x),
        move_z: AnalogAxis::from_f32(-way.y),
        jump,
        dive: false,
    }
}

/// How well it goes to run `way` (x, z) and jump on step `jump`, stopping after landing: how far it
/// gets, unless that ends in a fall.
fn judge(
    mut state: RunnerState,
    course: &BuiltCourse,
    time: f32,
    (slot, total): (usize, usize),
    way: Vec2,
    jump: Option<usize>,
) -> f32 {
    let from = state.position.z;
    let mut knocks = 0;
    let mut left_ground = false;
    let mut landed = false;
    // The button has to be let go before it can jump again.
    state.jump_held_prev = false;
    for index in 0..STEPS {
        let stop = landed || (jump.is_none() && index >= RUN_STEPS);
        let input = towards(if stop { Vec2::ZERO } else { way }, jump == Some(index));
        let at = time + index as f32 * STEP;
        let (next, events) = step_runner(state, input, course, at, slot, total, STEP);
        state = next;
        if events.respawned {
            return -100.0 + index as f32 * STEP;
        }
        knocks += u32::from(events.hit);
        left_ground |= !state.grounded;
        landed |= left_ground && state.grounded;
    }
    let end = time + STEPS as f32 * STEP;
    let over_ground = state.grounded
        || course.platforms.iter().any(|platform| {
            let (x, z) = (state.position.x, state.position.z);
            platform
                .support_at(x, z, -0.5 * RUNNER_RADIUS, end)
                .is_some_and(|(top, ..)| top <= state.position.y + 0.3)
        });
    let progress = from - state.position.z;
    let effort = if jump.is_some() { 0.3 } else { 0.0 };
    let doom = if over_ground { 0.0 } else { 60.0 };
    progress - effort - doom - 3.0 * knocks.min(3) as f32 - 0.05 * state.position.x.abs()
}

#[cfg(test)]
mod tests {
    use super::{Mind, best_input, nearby};
    use crate::minigames::obstacle_course::config::{CourseLength, HazardSpeed};
    use crate::minigames::obstacle_course::course::{BuiltCourse, CourseSpec};
    use crate::minigames::obstacle_course::movement::step_runner;
    use crate::minigames::obstacle_course::runner::RunnerState;

    /// How long a bot takes over the course of `spec`, in seconds, and how often it falls.
    fn run(spec: CourseSpec) -> (f32, u16) {
        let course = BuiltCourse::generate(spec);
        let dt = 1.0 / 128.0;
        let seat = (1, 4);
        let mut state = RunnerState::standing_at(course.checkpoint_spawn(0, seat.0, seat.1));
        let mut mind = Mind::default();
        let mut time = 0.0;
        while state.position.z > course.finish_z {
            if mind.think_in == 0 {
                mind.think_in = 9;
                mind.wanted = best_input(state, &nearby(&course, state.position), time, seat);
            } else {
                mind.wanted.jump &= mind.think_in > 3;
            }
            mind.think_in -= 1;
            (state, _) = step_runner(state, mind.wanted, &course, time, seat.0, seat.1, dt);
            time += dt;
            assert!(time < 300.0, "stuck at {state:?} on {spec:?}");
        }
        (time, state.life)
    }

    #[test]
    fn a_bot_finishes_every_kind_of_course() {
        for hazards in [HazardSpeed::Calm, HazardSpeed::Normal, HazardSpeed::Wild] {
            for seed in 0..8 {
                let spec = CourseSpec {
                    seed,
                    length: CourseLength::Medium,
                    hazards,
                    bumps: false,
                };
                let (time, falls) = run(spec);
                assert!(
                    time < 60.0 && falls < 8,
                    "{time} s and {falls} falls on {spec:?}"
                );
            }
        }
    }
}
