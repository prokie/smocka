//! How skiers move: the slope speeds them up, the more so the straighter down they point, and they
//! steer, tuck, brake and jump. Ramps throw them into the air, gates boost them, deep snow slows
//! them down, and hitting something sends them tumbling.

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::config::{
    ACCELERATION, ACROSS_SHARE, AIR_TURN_SHARE, BOOST_ACCELERATION, BOOST_SPEED, BRAKE_SPEED,
    BRAKING, CLEAN_LANDING_HEADING, CROOKED_LANDING_HEADING, CROOKED_LANDING_SPEED_SHARE,
    CRUISE_SPEED, DRAG, GATE_BOOST_TIME, GRAVITY, JUMP_SPEED, LANDING_BIG_AIR_SECS,
    LANDING_BOOST_TIME, LANDING_HUMP_AIR_SECS, MAX_HEADING, POWDER_DRAG, POWDER_SPEED,
    RAMP_BOOST_TIME, RAMP_HEIGHT, RAMP_LENGTH, SAFE_TIME, SHOVE_DECELERATION, STOMP_BOOST_TIME,
    STRAIGHTEN_RATE, TUCK_SPEED, TUCK_TURN_SHARE, TUMBLE_HOP, TUMBLE_TIME, TURN_RATE,
};
use super::ski_input::SkiInput;
use super::skier::{Skier, SkierState};
use super::slope::Course;
use super::{PHASE, SkiingSystems};
use crate::minigames::countdown::StartTick;
use crate::party::PartyStats;

/// How much faster than falling the snow has to drop away, in metres per second each tick, for a
/// skier to leave it. Keeps skis on snow that's only just steep enough.
const STICKINESS: f32 = 0.06;

/// Moves the skiers each tick.
pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            move_skiers
                .in_set(SkiingSystems::Move)
                .run_if(in_state(PHASE)),
        );
    }
}

/// How many seconds into the run tick `tick` is. Negative before the start.
pub fn seconds_into_run(start: StartTick, tick: Tick, timestep: std::time::Duration) -> f32 {
    (tick - start.0) as f32 * timestep.as_secs_f32()
}

/// Every skier this peer simulates (not a spectator's interpolated ones), and their input, if any
/// has arrived.
type SimulatedSkier = (
    &'static Skier,
    &'static mut SkierState,
    Option<&'static ActionState<SkiInput>>,
);

/// Runs on the host, and on the machine of everyone in the run for all the skiers they predict.
/// Until the start, and until the run has arrived, everyone stands still. That's judged by the
/// tick being simulated, so a rollback replaying ticks from before the start does the same.
///
/// Falls are logged, and counted by the host for the party's awards, but not again by rollbacks.
fn move_skiers(
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    run: Option<Single<(&StartTick, &Course)>>,
    rollback: Option<Res<Rollback>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut skiers: Query<SimulatedSkier, Without<Interpolated>>,
) {
    let Some((start, course)) = run.map(|run| *run) else {
        return;
    };
    let tick = timeline.tick();
    if !start.has_started(tick) {
        return;
    }
    let seconds = seconds_into_run(*start, tick, fixed.timestep());
    let front = course.slope().avalanche_front(seconds);
    for (skier, mut state, input) in &mut skiers {
        let input = input.map(|input| input.0).unwrap_or_default();
        let next = step(*state, input, course, front, fixed.timestep().as_secs_f32());
        let fell = next.tumble > state.tumble;
        state.set_if_neq(next);
        if !fell || rollback.is_some() {
            continue;
        }
        debug!(
            "{} ({:?}) fell {:.0} m down",
            skier.name,
            skier.owner,
            next.down()
        );
        if let Some(stats) = party_stats.as_deref_mut() {
            stats.record_crash(skier.owner);
        }
    }
}

/// A skier's state after `dt` seconds of skiing down `course` with `input`, with the avalanche as
/// far down as `front`. A pure function, so Lightyear can re-run it during rollback.
///
/// The avalanche stops whoever it reaches for good, and past the finish everyone brakes whatever
/// their input, so what happens there doesn't wait for the host to say so.
pub fn step(
    state: SkierState,
    input: SkiInput,
    course: &Course,
    front: f32,
    dt: f32,
) -> SkierState {
    let down = state.down();
    if down <= front {
        return SkierState {
            speed: 0.0,
            shove: 0.0,
            rising: 0.0,
            air_time: 0.0,
            boost: 0.0,
            ..state
        };
    }
    let finished = down >= course.length();
    let tumbling = state.tumble > 0.0;
    let doing = if finished {
        SkiInput {
            brake: true,
            ..default()
        }
    } else if tumbling {
        SkiInput::default()
    } else {
        input
    };

    let heading = turned(state, doing, dt);
    let mut speed = new_speed(state, doing, course, dt);
    let mut shove = towards_zero(state.shove, SHOVE_DECELERATION * dt);

    let (across, along) = heading.sin_cos();
    let new_down = down + along * speed * dt;
    let wanted = state.position.x + (across * speed + shove) * dt;
    let x = course.keep_out_of_forest(wanted, new_down);
    if (x - wanted).abs() > 1e-6 {
        shove = 0.0;
        speed = speed.min(POWDER_SPEED);
    }

    let jumping = doing.jump && state.jump_ready && state.grounded;
    let (height, rising, grounded) = new_height(state, jumping, course, x, new_down, dt);
    let air_time = if grounded { 0.0 } else { state.air_time + dt };

    let mut boost = (state.boost - dt).max(0.0);
    if !tumbling {
        if course.goes_through_gate(x, down, new_down) {
            boost = boost.max(GATE_BOOST_TIME);
        }
        if grounded && course.is_on_ramp(x, new_down) {
            boost = boost.max(RAMP_BOOST_TIME);
        }
        if !state.grounded && grounded && !finished {
            let abs_heading = heading.abs();
            let on_backside = course.is_hump_backside(new_down);
            if abs_heading >= CROOKED_LANDING_HEADING && state.air_time >= LANDING_HUMP_AIR_SECS {
                speed *= CROOKED_LANDING_SPEED_SHARE;
                boost = 0.0;
            } else if abs_heading <= CLEAN_LANDING_HEADING {
                if on_backside && state.air_time >= LANDING_HUMP_AIR_SECS {
                    boost = boost.max(STOMP_BOOST_TIME);
                } else if state.air_time >= LANDING_BIG_AIR_SECS {
                    boost = boost.max(LANDING_BOOST_TIME);
                }
            }
        }
    }
    let tumble = (state.tumble - dt).max(0.0);
    let next = SkierState {
        position: Vec3::new(x, height, -new_down),
        heading,
        speed,
        shove,
        rising,
        grounded,
        air_time,
        boost,
        tumble,
        safe: if tumbling && tumble <= 0.0 {
            SAFE_TIME
        } else {
            (state.safe - dt).max(0.0)
        },
        // Let go in the air and pressed again, they jump on landing.
        jump_ready: !jumping && (state.jump_ready || !input.jump),
    };
    if finished || !next.is_solid() {
        return next;
    }
    match course.hit(next.position) {
        Some(obstacle) => {
            let beside = obstacle.pushed_out(x, new_down);
            SkierState {
                position: Vec3::new(beside.x, height, -beside.y),
                speed: 0.0,
                shove: 0.0,
                rising: TUMBLE_HOP,
                grounded: false,
                air_time: 0.0,
                boost: 0.0,
                tumble: TUMBLE_TIME,
                ..next
            }
        }
        None => next,
    }
}

/// Which way the skier points after `dt` seconds of steering. Left alone, they turn back straight
/// down the slope.
fn turned(state: SkierState, input: SkiInput, dt: f32) -> f32 {
    if input.steer.is_zero() {
        return if state.grounded {
            towards_zero(state.heading, STRAIGHTEN_RATE * dt)
        } else {
            state.heading
        };
    }
    let share = if !state.grounded {
        AIR_TURN_SHARE
    } else if input.tuck {
        TUCK_TURN_SHARE
    } else {
        1.0
    };
    let turn = input.steer.as_f32() * TURN_RATE * share * dt;
    (state.heading + turn).clamp(-MAX_HEADING, MAX_HEADING)
}

/// How fast the skier goes after `dt` seconds. In the air nothing speeds them up or brakes them,
/// but a boost wears off as it does on the snow: otherwise hopping would keep it for good.
fn new_speed(state: SkierState, input: SkiInput, course: &Course, dt: f32) -> f32 {
    if state.tumble > 0.0 {
        return towards(state.speed, 0.0, BRAKING * dt);
    }
    let boosted = state.boost > 0.0;
    let flat_out = if boosted {
        BOOST_SPEED
    } else if input.tuck {
        TUCK_SPEED
    } else {
        CRUISE_SPEED
    };
    if !state.grounded {
        return state.speed.min((state.speed - DRAG * dt).max(flat_out));
    }
    if input.brake {
        return if state.down() >= course.length() {
            towards(state.speed, 0.0, BRAKING * dt)
        } else if state.speed > BRAKE_SPEED {
            (state.speed - BRAKING * dt).max(BRAKE_SPEED)
        } else {
            towards(state.speed, BRAKE_SPEED, ACCELERATION * dt)
        };
    }
    let powder = course.is_powder(state.position.x, state.down());
    // Across the slope there's less of it to go down.
    let share = ACROSS_SHARE.lerp(1.0, state.heading.cos());
    let mut top = flat_out * share;
    if powder {
        top = top.min(POWDER_SPEED);
    }
    if state.speed > top {
        let drag = if powder { POWDER_DRAG } else { DRAG };
        (state.speed - drag * dt).max(top)
    } else {
        let acceleration = if boosted && !powder {
            BOOST_ACCELERATION
        } else {
            ACCELERATION
        };
        (state.speed + acceleration * dt).min(top)
    }
}

/// How fast a skier may climb relative to the snow underneath them, matching the fastest ride up a
/// ramp so crossing a ramp's steep side edge never flings them skyward.
const MAX_CLIMB_SPEED: f32 = BOOST_SPEED * (RAMP_HEIGHT / RAMP_LENGTH);

/// How high the skier is at (`x`, `down`) `dt` seconds later, how fast they rise, and whether
/// they're on the snow. They leave it by jumping, or where it drops away faster than they fall,
/// such as off a ramp's lip.
fn new_height(
    state: SkierState,
    jumping: bool,
    course: &Course,
    x: f32,
    down: f32,
    dt: f32,
) -> (f32, f32, bool) {
    let surface = course.surface(x, down);
    let snow_climb = (course.snow(x, down) - course.snow(state.position.x, state.down())) / dt;
    let max_climb = snow_climb + MAX_CLIMB_SPEED;
    let falling = state.rising - GRAVITY * dt;
    if state.grounded {
        let climb = ((surface - state.position.y) / dt).min(max_climb);
        if jumping {
            let rising = climb.max(state.rising) + JUMP_SPEED;
            return (state.position.y + rising * dt, rising, false);
        }
        if climb >= falling - STICKINESS {
            return (surface, climb, true);
        }
    }
    let height = state.position.y + falling * dt;
    if height <= surface {
        // Lands going the way the snow does.
        let before = course.surface(state.position.x, state.down());
        return (surface, ((surface - before) / dt).min(max_climb), true);
    }
    (height, falling, false)
}

/// `value` moved towards `target` by at most `amount`.
fn towards(value: f32, target: f32, amount: f32) -> f32 {
    value + (target - value).clamp(-amount, amount)
}

fn towards_zero(value: f32, amount: f32) -> f32 {
    towards(value, 0.0, amount)
}

/// Skiing without a player: for [bots](crate::bots), and to test the slope with.
pub(crate) mod autopilot {
    use super::{Course, SkiInput, SkierState, step};
    #[cfg(test)]
    use crate::minigames::skiing::slope::{ObstacleKind, Slope};

    pub const DT: f32 = 1.0 / 128.0;

    /// What a careful player would do: look ahead, and pick whatever gets furthest without hitting
    /// anything.
    pub fn choose(state: SkierState, course: &Course) -> SkiInput {
        let mut best = (f32::NEG_INFINITY, SkiInput::default());
        for steer in [
            crate::controls::AnalogAxis::ZERO,
            crate::controls::AnalogAxis::NEG_FULL,
            crate::controls::AnalogAxis::FULL,
        ] {
            for (tuck, jump) in [(true, false), (false, false), (true, true)] {
                let input = SkiInput {
                    steer,
                    tuck,
                    brake: false,
                    jump,
                };
                let mut ahead = state;
                let mut score = 0.0;
                for tick in 0..130 {
                    // Steer for a moment, then see where that leads.
                    let held = if tick < 45 {
                        input
                    } else {
                        SkiInput {
                            steer: crate::controls::AnalogAxis::ZERO,
                            ..input
                        }
                    };
                    ahead = step(ahead, held, course, f32::NEG_INFINITY, DT);
                    if ahead.tumble > 0.0 {
                        score -= 200.0 - tick as f32;
                        break;
                    }
                }
                let off = (ahead.position.x - course.middle(ahead.down())).abs();
                score += ahead.down() - state.down() - (off - 9.0).max(0.0) * 2.0;
                if score > best.0 {
                    best = (score, input);
                }
            }
        }
        best.1
    }

    /// Skis all the way down `slope`. How long it took in seconds, and how many falls.
    #[cfg(test)]
    pub fn ski_down(
        slope: Slope,
        mut choose: impl FnMut(SkierState, &Course) -> SkiInput,
    ) -> (f32, u32) {
        let course = Course::new(slope);
        let mut state = SkierState::standing_at(course.on_surface(0.0, 0.0));
        let mut input = SkiInput::default();
        let mut falls = 0;
        for tick in 0..128 * 240 {
            if tick % 12 == 0 {
                input = choose(state, &course);
            }
            let next = step(state, input, &course, f32::NEG_INFINITY, DT);
            falls += u32::from(next.tumble > state.tumble);
            state = next;
            if state.down() >= course.length() {
                return (tick as f32 * DT, falls);
            }
        }
        panic!("stuck at {:?} on {slope:?}", state.position);
    }

    /// The first `kind` of obstacle on `course` that's on the run.
    #[cfg(test)]
    pub fn first(course: &Course, kind: ObstacleKind) -> crate::minigames::skiing::slope::Obstacle {
        *course
            .obstacles()
            .iter()
            .find(|obstacle| obstacle.kind == kind && !course.is_powder(obstacle.x, obstacle.down))
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::autopilot::{DT, choose, first, ski_down};
    use super::{SkiInput, SkierState, step};
    use crate::minigames::skiing::config::{
        AVALANCHE_STOPS_SHORT, BOOST_SPEED, BRAKE_SPEED, CRUISE_SPEED, GATE_BOOST_TIME, Obstacles,
        PISTE_HALF_WIDTH, POWDER_SPEED, RAMP_LENGTH, RunLength, SAFE_TIME, TUCK_SPEED, TUMBLE_TIME,
    };
    use crate::minigames::skiing::slope::{Course, ObstacleKind, Slope};

    const NO_AVALANCHE: f32 = f32::NEG_INFINITY;
    const SLOPE: Slope = Slope {
        seed: 3,
        length: RunLength::Medium,
        obstacles: Obstacles::Some,
        avalanche: true,
    };
    const NOTHING: SkiInput = SkiInput {
        steer: crate::controls::AnalogAxis::ZERO,
        tuck: false,
        brake: false,
        jump: false,
    };
    const TUCK: SkiInput = SkiInput {
        tuck: true,
        ..NOTHING
    };
    const JUMP: SkiInput = SkiInput {
        jump: true,
        ..NOTHING
    };

    fn course() -> Course {
        Course::new(SLOPE)
    }

    fn run(mut state: SkierState, input: SkiInput, course: &Course, seconds: f32) -> SkierState {
        for _ in 0..(seconds / DT) as u32 {
            state = step(state, input, course, NO_AVALANCHE, DT);
        }
        state
    }

    fn at(course: &Course, x: f32, down: f32) -> SkierState {
        SkierState::standing_at(course.on_surface(x, down))
    }

    /// Skiing at `speed` a little above `x`, `down`.
    fn moving(course: &Course, x: f32, down: f32, speed: f32) -> SkierState {
        SkierState {
            speed,
            rising: -0.34 * speed,
            ..at(course, x, down)
        }
    }

    #[test]
    fn the_slope_does_the_work_and_tucking_is_faster() {
        let course = course();
        let cruising = run(at(&course, 0.0, -20.0), NOTHING, &course, 3.0);
        assert!((cruising.speed - CRUISE_SPEED).abs() < 0.01, "{cruising:?}");
        let tucked = run(at(&course, 0.0, -20.0), TUCK, &course, 3.3);
        assert!(tucked.speed > CRUISE_SPEED + 3.0 && tucked.speed <= TUCK_SPEED);
        assert!(tucked.down() > cruising.down());
    }

    #[test]
    fn steering_turns_and_letting_go_straightens_up() {
        let course = course();
        let right = SkiInput {
            steer: crate::controls::AnalogAxis::FULL,
            ..NOTHING
        };
        let turned = run(moving(&course, 0.0, 0.0, 15.0), right, &course, 0.4);
        assert!(
            turned.heading > 0.9 && turned.position.x > 1.0,
            "{turned:?}"
        );
        let half = SkiInput {
            steer: crate::controls::AnalogAxis::from_f32(0.5),
            ..NOTHING
        };
        let gentler = run(moving(&course, 0.0, 0.0, 15.0), half, &course, 0.4);
        assert!(gentler.heading > 0.3 && gentler.heading < turned.heading - 0.3);
        let tucked = SkiInput {
            tuck: true,
            ..right
        };
        let wider = run(moving(&course, 0.0, 0.0, 15.0), tucked, &course, 0.4);
        assert!(wider.heading < turned.heading - 0.2, "a tuck turns less");
        let partial = run(turned, NOTHING, &course, 1.0);
        assert!(
            partial.heading > 0.0 && partial.heading < turned.heading,
            "straightens gently over time: {partial:?}"
        );
        let straight = run(turned, NOTHING, &course, 2.5);
        assert!(straight.heading.abs() < 1e-3);
    }

    #[test]
    fn braking_slows_down_but_does_not_stop() {
        let course = course();
        let brake = SkiInput {
            brake: true,
            ..NOTHING
        };
        let slow = run(moving(&course, 0.0, 0.0, 20.0), brake, &course, 1.5);
        assert!((slow.speed - BRAKE_SPEED).abs() < 0.01, "{slow:?}");
    }

    #[test]
    fn deep_snow_slows_you_down_and_the_forest_keeps_you_in() {
        let course = course();
        let mut state = SkierState {
            safe: 100.0,
            ..moving(
                &course,
                course.middle(20.0) + PISTE_HALF_WIDTH + 2.0,
                20.0,
                20.0,
            )
        };
        let right = SkiInput {
            steer: crate::controls::AnalogAxis::FULL,
            ..NOTHING
        };
        state = run(state, right, &course, 4.0);
        assert!(state.speed <= POWDER_SPEED + 1e-3, "{state:?}");
        let edge = course.keep_out_of_forest(1000.0, state.down());
        assert!(state.position.x <= edge + 1e-3);
    }

    #[test]
    fn a_jump_leaves_the_snow_and_lands_again() {
        let course = course();
        let state = moving(&course, 0.0, 0.0, 18.0);
        let (mut state, mut ticks, mut highest) =
            (step(state, JUMP, &course, NO_AVALANCHE, DT), 1, 0.0_f32);
        assert!(!state.grounded);
        while !state.grounded {
            state = step(state, JUMP, &course, NO_AVALANCHE, DT);
            let over = state.position.y - course.snow(state.position.x, state.down());
            highest = highest.max(over);
            ticks += 1;
        }
        let seconds = ticks as f32 * DT;
        assert!((0.6..1.1).contains(&seconds), "{seconds} s in the air");
        assert!(highest > 0.9, "{highest} m");
        // Still held, it doesn't jump again.
        assert!(run(state, JUMP, &course, 0.1).grounded);
        let let_go = step(state, NOTHING, &course, NO_AVALANCHE, DT);
        assert!(!step(let_go, JUMP, &course, NO_AVALANCHE, DT).grounded);
    }

    #[test]
    fn a_ramp_throws_you_further_than_a_jump() {
        let course = course();
        for ramp in course.ramps() {
            let mut state = moving(&course, ramp.x, ramp.down - 5.0, 22.0);
            while state.down() < ramp.down + RAMP_LENGTH + 0.3 {
                state = step(state, NOTHING, &course, NO_AVALANCHE, DT);
            }
            assert!(!state.grounded, "in the air past the lip: {state:?}");
            assert!(state.boost > 0.0);
            let took_off = state.down();
            while !state.grounded {
                state = step(state, NOTHING, &course, NO_AVALANCHE, DT);
                assert!(state.tumble <= 0.0, "lands clear: {state:?}");
            }
            assert!(
                state.down() - took_off > 14.0,
                "{}",
                state.down() - took_off
            );
        }
    }

    #[test]
    fn going_through_a_gate_boosts_you_past_it_does_not() {
        let course = course();
        let gate = course.gates()[0];
        let through = |x: f32| {
            let state = SkierState {
                safe: 10.0,
                ..moving(&course, x, gate.down - 1.0, CRUISE_SPEED)
            };
            run(state, NOTHING, &course, 0.5)
        };
        let boosted = through(gate.x + 1.0);
        assert!(boosted.boost > GATE_BOOST_TIME - 0.6);
        assert!(boosted.speed > TUCK_SPEED && boosted.speed <= BOOST_SPEED);
        assert!(through(gate.x + 3.5).boost <= 0.0);
    }

    /// Jumping again on every landing used to keep a boost's speed all the way down.
    #[test]
    fn hopping_does_not_keep_a_boost_going() {
        let course = course();
        let mut state = SkierState {
            safe: 100.0,
            ..moving(&course, 0.0, 0.0, BOOST_SPEED)
        };
        for tick in 0..(2.5 / DT) as u32 {
            let hop = if tick % 2 == 0 { JUMP } else { NOTHING };
            state = step(state, hop, &course, NO_AVALANCHE, DT);
            state.boost = 0.0;
        }
        assert!(state.speed <= CRUISE_SPEED + 0.01, "{state:?}");
    }

    #[test]
    fn hitting_a_tree_means_a_tumble_then_a_moment_of_safety() {
        let course = course();
        let tree = first(&course, ObstacleKind::Tree);
        let mut state = moving(&course, tree.x, tree.down - 3.0, 20.0);
        let mut ticks = 0;
        while state.tumble <= 0.0 {
            state = step(state, NOTHING, &course, NO_AVALANCHE, DT);
            ticks += 1;
            assert!(ticks < 60, "went through the tree");
        }
        assert!(state.speed.abs() < 1e-6 && state.down() < tree.down);
        // Steering and tucking do nothing meanwhile.
        let down = run(state, TUCK, &course, TUMBLE_TIME - 0.1);
        assert!((down.down() - state.down()).abs() < 0.2);
        // Then they're off again, through the tree they're up against.
        let up = run(down, NOTHING, &course, SAFE_TIME);
        assert!(up.tumble <= 0.0 && up.speed > 5.0, "{up:?}");
        assert!(up.down() > tree.down);
    }

    #[test]
    fn logs_can_be_jumped() {
        let course = course();
        let log = first(&course, ObstacleKind::Log);
        let hits = |input: SkiInput| {
            let mut state = moving(&course, log.x, log.down - 6.0, 18.0);
            let mut hit = false;
            while state.down() < log.down + 2.0 && !hit {
                state = step(state, input, &course, NO_AVALANCHE, DT);
                hit = state.tumble > 0.0;
            }
            hit
        };
        assert!(hits(NOTHING));
        assert!(!hits(JUMP));
    }

    #[test]
    fn the_avalanche_stops_whoever_it_reaches_for_good() {
        let course = course();
        let state = moving(&course, 0.0, 100.0, 20.0);
        let ahead = step(state, TUCK, &course, 99.0, DT);
        assert!(ahead.down() > 100.0);
        let buried = step(state, TUCK, &course, 100.5, DT);
        assert_eq!(buried.position, state.position);
        assert!(buried.speed.abs() < 1e-6);
    }

    #[test]
    fn everyone_stops_after_the_finish_out_of_reach_of_the_avalanche() {
        let course = course();
        let x = course.middle(course.length());
        let state = moving(&course, x, course.length() - 1.0, BOOST_SPEED);
        let stopped = run(state, TUCK, &course, 4.0);
        assert!(stopped.speed.abs() < 1e-3, "{stopped:?}");
        assert!((5.0..60.0).contains(&(stopped.down() - course.length())));
        const { assert!(AVALANCHE_STOPS_SHORT > 0.0) };
    }

    /// The avalanche is fair: skiing well beats it on any run, however long, with time to spare for
    /// a few falls.
    #[test]
    fn a_careful_skier_gets_down_any_run_ahead_of_the_avalanche() {
        for length in [RunLength::Short, RunLength::Medium, RunLength::Long] {
            for obstacles in [Obstacles::Few, Obstacles::Some, Obstacles::Many] {
                for seed in 0..6 {
                    let slope = Slope {
                        seed,
                        length,
                        obstacles,
                        avalanche: true,
                    };
                    let (seconds, falls) = ski_down(slope, choose);
                    assert!(falls <= 1, "fell {falls} times on {slope:?}");
                    let front = slope.avalanche_front(seconds);
                    let ahead = length.metres() - front;
                    assert!(ahead > 100.0, "only {ahead} m ahead on {slope:?}");
                }
            }
        }
    }

    /// Going straight down into everything on the way is slow.
    #[test]
    fn not_steering_at_all_loses_to_the_avalanche() {
        let slope = Slope {
            obstacles: Obstacles::Many,
            ..SLOPE
        };
        let (seconds, falls) = ski_down(slope, |_, _| SkiInput::default());
        assert!(falls >= 3, "{falls} falls");
        let stops = slope.length.metres() - AVALANCHE_STOPS_SHORT;
        assert!(slope.avalanche_front(seconds) >= stops, "{seconds} s");
    }

    #[test]
    fn crossing_a_ramps_side_edge_does_not_fling_the_skier_skyward() {
        use crate::minigames::skiing::config::{RAMP_HALF_WIDTH, RAMP_LENGTH};

        let course = course();
        let ramp = course.ramps()[0];
        let down = ramp.down + RAMP_LENGTH - 0.5;
        let x = ramp.x - RAMP_HALF_WIDTH - 0.2;
        let mut state = SkierState {
            heading: 0.7,
            safe: 10.0,
            ..moving(&course, x, down, BOOST_SPEED)
        };
        let mut max_above_snow = 0.0_f32;
        for _ in 0..120 {
            state = step(state, TUCK, &course, NO_AVALANCHE, DT);
            let above = state.position.y - course.snow(state.position.x, state.down());
            max_above_snow = max_above_snow.max(above);
        }
        assert!(
            max_above_snow < 4.0,
            "skier was flung {max_above_snow:.2} m above the snow"
        );
    }

    #[test]
    fn humpback_keeps_standing_skiers_grounded_and_launches_tucked_and_boosted() {
        let course = course();
        let hump = course.humpbacks()[0];

        let air_distance = |input: SkiInput, initial_speed: f32, initial_boost: f32| {
            let start_down = hump.down - 4.0;
            let x0 = course.middle(start_down);
            let slope_y = (course.snow(x0, start_down + 0.1) - course.snow(x0, start_down)) / 0.1;
            let mut state = SkierState {
                safe: 100.0,
                boost: initial_boost,
                rising: slope_y * initial_speed,
                ..moving(&course, x0, start_down, initial_speed)
            };
            let mut air_start: Option<f32> = None;
            let mut best_flight = 0.0_f32;
            while state.down() < hump.end() + 40.0 {
                state.position.x = course.middle(state.down());
                state = step(state, input, &course, NO_AVALANCHE, DT);
                if !state.grounded && state.down() >= hump.down {
                    air_start.get_or_insert(state.down());
                } else if state.grounded
                    && let Some(from) = air_start.take()
                {
                    best_flight = best_flight.max(state.down() - from);
                }
            }
            best_flight
        };

        let standing = air_distance(NOTHING, CRUISE_SPEED, 0.0);
        let tucked = air_distance(TUCK, TUCK_SPEED, 0.0);
        let boosted = air_distance(TUCK, BOOST_SPEED, 2.0);
        assert!(
            standing < 3.5,
            "standing skier should stay grounded or barely skim, flew {standing:.1} m"
        );
        assert!(
            tucked > 7.5 && tucked > standing + 7.0,
            "tucked skier ({tucked:.1} m) should launch clearly past standing ({standing:.1} m)"
        );
        assert!(
            boosted > tucked + 1.5,
            "boosted skier ({boosted:.1} m) should fly further than tucked ({tucked:.1} m)"
        );
    }

    #[test]
    fn clean_humpback_landing_grants_boost_and_crooked_landing_scrubs_speed() {
        let course = course();
        let hump = course.humpbacks()[0];

        // 1. Clean straight landing off a humpback grants a landing boost.
        let start_down = hump.down - 4.0;
        let x0 = course.middle(start_down);
        let slope_y = (course.snow(x0, start_down + 0.1) - course.snow(x0, start_down)) / 0.1;
        let mut clean = SkierState {
            safe: 100.0,
            rising: slope_y * TUCK_SPEED,
            ..moving(&course, x0, start_down, TUCK_SPEED)
        };
        let mut was_airborne = false;
        let mut got_boost = false;
        while clean.down() < hump.end() + 35.0 {
            clean.position.x = course.middle(clean.down());
            let prev_grounded = clean.grounded;
            clean = step(clean, TUCK, &course, NO_AVALANCHE, DT);
            if !clean.grounded && clean.down() >= hump.down {
                was_airborne = true;
            }
            if was_airborne && !prev_grounded && clean.grounded && clean.boost > 0.5 {
                got_boost = true;
                break;
            }
        }
        assert!(got_boost, "clean humpback landing should grant a boost");

        // 2. Crooked landing after big air scrubs speed and strips boost.
        let mut crooked = SkierState {
            position: course.on_surface(course.middle(hump.crest()), hump.crest()) + Vec3::Y * 1.2,
            heading: 0.65,
            speed: TUCK_SPEED,
            rising: -4.0,
            grounded: false,
            air_time: 0.65,
            boost: 0.8,
            safe: 100.0,
            ..SkierState::standing_at(Vec3::ZERO)
        };
        let speed_before = crooked.speed;
        while !crooked.grounded {
            crooked = step(crooked, NOTHING, &course, NO_AVALANCHE, DT);
        }
        assert!(
            crooked.speed < speed_before * 0.86,
            "crooked landing should scrub speed: before {speed_before}, after {}",
            crooked.speed
        );
        assert!(crooked.boost <= 0.0, "crooked landing should clear boost");

        // 3. A flat-ground standing jump never grants a free landing boost.
        let mut flat_jump = SkierState {
            safe: 100.0,
            ..moving(&course, 0.0, 0.0, CRUISE_SPEED)
        };
        flat_jump = step(flat_jump, JUMP, &course, NO_AVALANCHE, DT);
        while !flat_jump.grounded {
            flat_jump = step(flat_jump, NOTHING, &course, NO_AVALANCHE, DT);
        }
        assert!(
            flat_jump.boost <= 0.0,
            "flat-ground standing jump should not grant a free boost: {}",
            flat_jump.boost
        );
    }
}
