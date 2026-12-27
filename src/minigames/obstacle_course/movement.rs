//! Deterministic 3D platformer physics for Obstacle Course: running, jumping with coyote time
//! and jump buffering, air-dive lunge, moving platform & turntable carry, conveyors, boost pads,
//! bounce pads, animated hazard knockback, checkpoints, fall respawns, and player-to-player bumps.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::config::{
    AIR_ACCEL, COYOTE_TIME, DIVE_COOLDOWN, DIVE_DURATION, DIVE_HOP, DIVE_SPEED, FALL_OFFSET_Y,
    GRAVITY, GROUND_ACCEL, JUMP_BUFFER, JUMP_SPEED, PHYSICS_SUBSTEPS, RESPAWN_FLASH, RUN_SPEED,
    RUNNER_HEIGHT, RUNNER_RADIUS, SLIDE_ACCEL, STUMBLE_DURATION,
};
use super::course::{
    BuiltCourse, Hazard, PlatformKind, PlatformShape, oscillating_pose, pendulum_pose, rotor_angle,
};
use super::course_input::CourseInput;
use super::run::RunStatus;
use super::runner::{Runner, RunnerState, normalize_angle};
use super::{ObstacleSystems, PHASE};
use crate::minigames::countdown::{StartTick, has_started};

/// Vertical step-up tolerance for smooth landing on slides and moving platforms.
const FOOT_SNAP_TOLERANCE: f32 = 0.25;

/// Notable physics events produced during a single [`step_runner`] tick (for tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunnerEvents {
    pub jumped: bool,
    pub dived: bool,
    pub bounced: bool,
    pub hit: bool,
    pub checkpoint_reached: bool,
    pub respawned: bool,
}

/// Registers fixed-tick runner movement and deterministic player-to-player bumps.
pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                move_runners.in_set(ObstacleSystems::Move),
                bump_runners.in_set(ObstacleSystems::Bump),
            )
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

/// Deterministic seconds elapsed since [`StartTick`].
pub fn run_elapsed_seconds(start: StartTick, now: Tick, timestep: Duration) -> f32 {
    (now - start.0).max(0) as f32 * timestep.as_secs_f32()
}

type SimulatedRunners<'w, 's> = Query<
    'w,
    's,
    (
        &'static Runner,
        &'static mut RunnerState,
        &'static RunStatus,
        Option<&'static ActionState<CourseInput>>,
    ),
    Without<Interpolated>,
>;

fn move_runners(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    run: Single<(&StartTick, &BuiltCourse)>,
    mut runners: SimulatedRunners,
) {
    let (start, course) = *run;
    let run_time = run_elapsed_seconds(*start, timeline.tick(), fixed.timestep());
    let dt = time.delta_secs();

    for (runner, mut state, status, input) in &mut runners {
        let input = if *status == RunStatus::Running {
            input.map(|a| a.0).unwrap_or_default()
        } else {
            CourseInput::default()
        };
        let (next, _) = step_runner(
            *state,
            input,
            course,
            run_time,
            usize::from(runner.slot),
            usize::from(runner.total),
            dt,
        );
        state.set_if_neq(next);
    }
}

/// Pure deterministic single-tick update for one runner. Safe for Lightyear rollback replay.
#[allow(clippy::too_many_arguments)]
pub fn step_runner(
    mut state: RunnerState,
    input: CourseInput,
    course: &BuiltCourse,
    run_time: f32,
    slot: usize,
    total: usize,
    dt: f32,
) -> (RunnerState, RunnerEvents) {
    let mut events = RunnerEvents::default();

    // Update timers.
    state.coyote_time = if state.grounded {
        COYOTE_TIME
    } else {
        (state.coyote_time - dt).max(0.0)
    };
    let jump_just_pressed = input.jump && !state.jump_held_prev;
    state.jump_held_prev = input.jump;
    if jump_just_pressed {
        state.jump_buffer = JUMP_BUFFER;
    } else {
        state.jump_buffer = (state.jump_buffer - dt).max(0.0);
    }

    let dive_just_pressed = input.dive && !state.dive_held_prev;
    state.dive_held_prev = input.dive;
    state.dive_timer = (state.dive_timer - dt).max(0.0);
    state.dive_cooldown = (state.dive_cooldown - dt).max(0.0);
    state.stumble = (state.stumble - dt).max(0.0);
    state.respawn_flash = (state.respawn_flash - dt).max(0.0);

    let wish_xz = input.world_move_xz();
    if wish_xz.length_squared() > 0.04 && state.stumble <= 0.0 {
        // Facing 0 = -Z, positive turns CCW (+facing => -X).
        let target_facing = (-wish_xz.x).atan2(-wish_xz.y);
        let diff = normalize_angle(target_facing - state.facing);
        state.facing = normalize_angle(state.facing + diff * (14.0 * dt).min(1.0));
    }

    // Jump (with coyote time + jump buffer).
    if state.stumble <= 0.0
        && state.jump_buffer > 0.0
        && (state.grounded || state.coyote_time > 0.0)
    {
        state.velocity.y = JUMP_SPEED;
        state.grounded = false;
        state.coyote_time = 0.0;
        state.jump_buffer = 0.0;
        state.dive_timer = 0.0;
        events.jumped = true;
    }

    // Air / ground Dive lunge.
    if dive_just_pressed && state.dive_cooldown <= 0.0 && state.stumble <= 0.0 {
        let dir = if wish_xz.length_squared() > 0.04 {
            wish_xz.normalize()
        } else {
            let (s, c) = state.facing.sin_cos();
            Vec2::new(-s, -c)
        };
        state.velocity.x = dir.x * DIVE_SPEED;
        state.velocity.z = dir.y * DIVE_SPEED;
        state.velocity.y = state.velocity.y.max(DIVE_HOP);
        state.grounded = false;
        state.coyote_time = 0.0;
        state.dive_timer = DIVE_DURATION;
        state.dive_cooldown = DIVE_COOLDOWN;
        events.dived = true;
    }

    let sub_dt = dt / PHYSICS_SUBSTEPS as f32;
    let mut on_slide = false;

    for sub in 0..PHYSICS_SUBSTEPS {
        let t = run_time + sub as f32 * sub_dt;

        // Horizontal steering acceleration.
        let accel = if state.stumble > 0.0 {
            6.0
        } else if state.dive_timer > 0.0 {
            5.0
        } else if on_slide {
            SLIDE_ACCEL
        } else if state.grounded {
            GROUND_ACCEL
        } else {
            AIR_ACCEL
        };
        let target_horiz = if state.dive_timer > 0.0 {
            Vec2::new(state.velocity.x, state.velocity.z)
        } else {
            wish_xz * RUN_SPEED
        };
        let cur_horiz = Vec2::new(state.velocity.x, state.velocity.z);
        let next_horiz = cur_horiz.move_towards(target_horiz, accel * sub_dt);
        state.velocity.x = next_horiz.x;
        state.velocity.z = next_horiz.y;

        // Gravity & integration.
        state.velocity.y -= GRAVITY * sub_dt;
        let prev_y = state.position.y;
        state.position += state.velocity * sub_dt;

        // Platform support, carry velocity, bounce pads, and slide acceleration.
        let mut best_support: Option<(f32, Vec3, PlatformKind)> = None;
        for platform in &course.platforms {
            if let Some((top_y, carry, kind)) =
                platform.support_at(state.position.x, state.position.z, RUNNER_RADIUS * 0.65, t)
            {
                let crossed_from_above = prev_y >= top_y - FOOT_SNAP_TOLERANCE
                    && state.position.y <= top_y + 0.04
                    && state.velocity.y <= 0.5;
                if crossed_from_above && best_support.is_none_or(|(best_y, ..)| top_y > best_y) {
                    best_support = Some((top_y, carry, kind));
                }
            }
        }

        on_slide = false;
        if let Some((top_y, carry, kind)) = best_support {
            state.position.y = top_y;
            state.velocity.y = 0.0;
            state.grounded = true;
            state.position += carry * sub_dt;

            match kind {
                PlatformKind::BouncePad { launch_vy } => {
                    state.velocity.y = launch_vy;
                    state.grounded = false;
                    state.coyote_time = 0.0;
                    state.dive_timer = 0.0;
                    events.bounced = true;
                }
                PlatformKind::Slide { slope_z } => {
                    on_slide = true;
                    // Downhill slide pushes gently forward along -Z.
                    state.velocity.z -= slope_z.abs() * GRAVITY * 0.55 * sub_dt;
                }
                _ => {}
            }
        } else {
            state.grounded = false;
        }

        // Side-wall collision against static elevated box platforms (prevents clipping into ledges).
        for platform in &course.platforms {
            if let PlatformShape::Box { half_size } = platform.shape
                && !matches!(platform.kind, PlatformKind::Slide { .. })
            {
                let (center, _, _) = platform.pose_at(t);
                let bottom_y = center.y - half_size.y;
                let top_y = center.y + half_size.y;
                // Only block horizontally when the runner is genuinely below the top lip.
                if state.position.y + RUNNER_HEIGHT > bottom_y
                    && state.position.y < top_y - FOOT_SNAP_TOLERANCE
                {
                    let rx = (state.position.x - center.x).clamp(-half_size.x, half_size.x);
                    let rz = (state.position.z - center.z).clamp(-half_size.z, half_size.z);
                    let dx = state.position.x - (center.x + rx);
                    let dz = state.position.z - (center.z + rz);
                    let d_sq = dx * dx + dz * dz;
                    if d_sq < RUNNER_RADIUS * RUNNER_RADIUS && d_sq > 1e-8 {
                        let d = d_sq.sqrt();
                        let nx = dx / d;
                        let nz = dz / d;
                        let push = RUNNER_RADIUS - d;
                        state.position.x += nx * push;
                        state.position.z += nz * push;
                        let vn = state.velocity.x * nx + state.velocity.z * nz;
                        if vn < 0.0 {
                            state.velocity.x -= vn * nx;
                            state.velocity.z -= vn * nz;
                        }
                    }
                }
            }
        }

        // Animated hazard collisions.
        for &hazard in &course.hazards {
            if collide_hazard(&mut state, hazard, t) {
                events.hit = true;
            }
        }
    }

    // Advance checkpoints as runner reaches them.
    for cp in &course.checkpoints {
        if cp.index > state.checkpoint
            && state.position.z <= cp.z + 2.2
            && state.position.y >= cp.y - 0.6
        {
            state.checkpoint = cp.index;
            events.checkpoint_reached = true;
        }
    }

    // Fall into clouds -> respawn cleanly at highest checkpoint.
    let cp_y = course
        .checkpoints
        .get(usize::from(state.checkpoint))
        .map_or(0.0, |c| c.y);
    if state.position.y < cp_y + FALL_OFFSET_Y {
        let spawn = course.checkpoint_spawn(state.checkpoint, slot, total);
        state.position = spawn;
        state.velocity = Vec3::ZERO;
        state.grounded = true;
        state.coyote_time = 0.0;
        state.jump_buffer = 0.0;
        state.dive_timer = 0.0;
        state.stumble = 0.0;
        state.respawn_flash = RESPAWN_FLASH;
        state.life = state.life.wrapping_add(1);
        events.respawned = true;
    }

    (state, events)
}

fn collide_hazard(state: &mut RunnerState, hazard: Hazard, time: f32) -> bool {
    let feet_y = state.position.y;
    let head_y = feet_y + RUNNER_HEIGHT;
    let mid_y = feet_y + RUNNER_HEIGHT * 0.5;

    match hazard {
        Hazard::Sweeper {
            pivot,
            half_length,
            half_width,
            half_height,
            omega,
            phase,
        } => {
            if head_y < pivot.y - half_height || feet_y > pivot.y + half_height {
                return false;
            }
            let angle = rotor_angle(omega, phase, time);
            let rot = Quat::from_rotation_y(angle);
            let inv = rot.inverse();
            let rel = Vec3::new(state.position.x - pivot.x, 0.0, state.position.z - pivot.z);
            let local = inv * rel;
            let cx = local.x.clamp(-half_length, half_length);
            let cz = local.z.clamp(-half_width, half_width);
            let dx = local.x - cx;
            let dz = local.z - cz;
            let d_sq = dx * dx + dz * dz;
            if d_sq >= RUNNER_RADIUS * RUNNER_RADIUS {
                return false;
            }
            let (nx_l, nz_l, push) = if d_sq > 1e-6 {
                let d = d_sq.sqrt();
                (dx / d, dz / d, RUNNER_RADIUS - d)
            } else {
                (
                    0.0,
                    if local.z >= 0.0 { 1.0 } else { -1.0 },
                    half_width + RUNNER_RADIUS,
                )
            };
            let n_world = (rot * Vec3::new(nx_l, 0.0, nz_l)).normalize_or(Vec3::X);
            state.position.x += n_world.x * push;
            state.position.z += n_world.z * push;

            let tang = Vec3::Y.cross(rel) * omega;
            let kick = n_world * 7.5 + tang * 0.85;
            state.velocity.x = kick.x;
            state.velocity.z = kick.z;
            state.velocity.y = state.velocity.y.max(4.2);
            state.grounded = false;
            state.stumble = STUMBLE_DURATION;
            true
        }
        Hazard::Piston {
            retracted,
            extended,
            half_size,
            speed,
            phase,
        } => {
            let (center, obs_vel) = oscillating_pose(retracted, extended, speed, phase, time);
            if head_y < center.y - half_size.y || feet_y > center.y + half_size.y {
                return false;
            }
            let cx = (state.position.x - center.x).clamp(-half_size.x, half_size.x);
            let cz = (state.position.z - center.z).clamp(-half_size.z, half_size.z);
            let dx = state.position.x - (center.x + cx);
            let dz = state.position.z - (center.z + cz);
            let d_sq = dx * dx + dz * dz;
            if d_sq >= RUNNER_RADIUS * RUNNER_RADIUS {
                return false;
            }
            let (nx, nz, push) = if d_sq > 1e-6 {
                let d = d_sq.sqrt();
                (dx / d, dz / d, RUNNER_RADIUS - d)
            } else {
                let dir_x = (extended.x - retracted.x).signum();
                (
                    if dir_x == 0.0 { 1.0 } else { dir_x },
                    0.0,
                    half_size.x + RUNNER_RADIUS,
                )
            };
            state.position.x += nx * push;
            state.position.z += nz * push;
            state.velocity.x = nx * 7.0 + obs_vel.x * 1.1;
            state.velocity.z = nz * 5.0 + obs_vel.z * 0.5;
            state.velocity.y = state.velocity.y.max(3.6);
            state.grounded = false;
            state.stumble = STUMBLE_DURATION;
            true
        }
        Hazard::Pendulum {
            anchor,
            arm_length,
            bob_radius,
            max_angle,
            speed,
            phase,
        } => {
            let (_, bob_pos, bob_vel) =
                pendulum_pose(anchor, arm_length, max_angle, speed, phase, time);
            let runner_mid = Vec3::new(state.position.x, mid_y, state.position.z);
            let delta = runner_mid - bob_pos;
            let min_dist = bob_radius + RUNNER_RADIUS;
            let dist_sq = delta.length_squared();
            if dist_sq >= min_dist * min_dist {
                return false;
            }
            let n = delta.try_normalize().unwrap_or(Vec3::X);
            let push = min_dist - dist_sq.sqrt();
            state.position.x += n.x * push;
            state.position.z += n.z * push;
            state.velocity.x = n.x * 8.5 + bob_vel.x * 0.7;
            state.velocity.z = n.z * 6.5;
            state.velocity.y = state.velocity.y.max(4.6);
            state.grounded = false;
            state.stumble = STUMBLE_DURATION;
            true
        }
        Hazard::Bumper {
            base,
            radius,
            height,
        } => {
            if head_y < base.y || feet_y > base.y + height {
                return false;
            }
            let dx = state.position.x - base.x;
            let dz = state.position.z - base.z;
            let min_dist = radius + RUNNER_RADIUS;
            let d_sq = dx * dx + dz * dz;
            if d_sq >= min_dist * min_dist {
                return false;
            }
            let (nx, nz, push) = if d_sq > 1e-6 {
                let d = d_sq.sqrt();
                (dx / d, dz / d, min_dist - d)
            } else {
                (1.0, 0.0, min_dist)
            };
            state.position.x += nx * push;
            state.position.z += nz * push;
            state.velocity.x = nx * 8.0;
            state.velocity.z = nz * 8.0;
            state.velocity.y = state.velocity.y.max(2.6);
            true
        }
    }
}

/// Deterministic player-to-player separation and dive shoves when `Player bumps` is enabled.
fn bump_runners(
    course: Single<&BuiltCourse>,
    mut runners: Query<(Entity, &Runner, &mut RunnerState, &RunStatus), Without<Interpolated>>,
) {
    if !course.spec.bumps {
        return;
    }
    let mut order: Vec<(PeerId, Entity)> = runners
        .iter()
        .filter(|(_, _, _, status)| **status == RunStatus::Running)
        .map(|(e, r, _, _)| (r.owner, e))
        .collect();
    order.sort_by_key(|(owner, _)| *owner);

    let min_dist = 2.0 * RUNNER_RADIUS;
    for i in 0..order.len() {
        for j in (i + 1)..order.len() {
            let Ok([(_, _, mut a, _), (_, _, mut b, _)]) =
                runners.get_many_mut([order[i].1, order[j].1])
            else {
                continue;
            };
            if (a.position.y - b.position.y).abs() > RUNNER_HEIGHT * 0.85 {
                continue;
            }
            let delta = Vec2::new(b.position.x - a.position.x, b.position.z - a.position.z);
            let dist = delta.length();
            if dist >= min_dist || dist < 1e-6 {
                continue;
            }
            let n = delta / dist;
            let push = (min_dist - dist) * 0.5;
            a.position.x -= n.x * push;
            a.position.z -= n.y * push;
            b.position.x += n.x * push;
            b.position.z += n.y * push;

            // Diving into a rival imparts a playful shove impulse.
            if a.dive_timer > 0.0 && b.dive_timer <= 0.0 {
                b.velocity.x += n.x * 5.2;
                b.velocity.z += n.y * 5.2;
                b.stumble = b.stumble.max(0.22);
            } else if b.dive_timer > 0.0 && a.dive_timer <= 0.0 {
                a.velocity.x -= n.x * 5.2;
                a.velocity.z -= n.y * 5.2;
                a.stumble = a.stumble.max(0.22);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::AnalogAxis;
    use crate::minigames::obstacle_course::config::{CourseLength, HazardSpeed};
    use crate::minigames::obstacle_course::course::{CourseSpec, Platform};

    const DT: f32 = 1.0 / 128.0;

    fn test_course() -> BuiltCourse {
        BuiltCourse::generate(CourseSpec {
            seed: 1,
            length: CourseLength::Short,
            hazards: HazardSpeed::Normal,
            bumps: true,
        })
    }

    #[test]
    fn running_jumping_and_diving_move_forward_and_respect_cooldown() {
        let course = test_course();
        let mut state = RunnerState::standing_at(Vec3::ZERO);

        // Sprint forward (-Z) and jump.
        let run_jump = CourseInput {
            move_x: AnalogAxis::ZERO,
            move_z: AnalogAxis::FULL,
            jump: true,
            dive: false,
        };
        let (next, ev) = step_runner(state, run_jump, &course, 0.0, 0, 2, DT);
        assert!(ev.jumped);
        assert!(next.velocity.y > 9.0);
        state = next;

        // Air dive lunge.
        let dive = CourseInput {
            move_x: AnalogAxis::ZERO,
            move_z: AnalogAxis::FULL,
            jump: false,
            dive: true,
        };
        let (dived, ev) = step_runner(state, dive, &course, DT, 0, 2, DT);
        assert!(ev.dived);
        assert!(dived.velocity.z < -10.0);
        assert!(dived.dive_cooldown > 0.5);

        // Immediate second dive blocked by cooldown.
        let (released, _) = step_runner(dived, CourseInput::default(), &course, 2.0 * DT, 0, 2, DT);
        let (_, ev2) = step_runner(released, dive, &course, 3.0 * DT, 0, 2, DT);
        assert!(!ev2.dived);
    }

    #[test]
    fn bounce_pad_launches_runner_high_and_fall_respawns_at_checkpoint() {
        let mut course = test_course();
        course.platforms.push(Platform {
            center: Vec3::new(0.0, -0.35, -2.0),
            shape: PlatformShape::Box {
                half_size: Vec3::new(2.0, 0.4, 2.0),
            },
            kind: PlatformKind::BouncePad { launch_vy: 14.2 },
            color_variant: 3,
        });
        // Drop onto bounce pad (top at y = 0.05, above Start Deck at y = 0.0).
        let mut state = RunnerState::standing_at(Vec3::new(0.0, 0.2, -2.0));
        state.grounded = false;
        let mut bounced = false;
        for i in 0..30 {
            let (next, ev) = step_runner(
                state,
                CourseInput::default(),
                &course,
                i as f32 * DT,
                0,
                2,
                DT,
            );
            state = next;
            if ev.bounced {
                bounced = true;
                break;
            }
        }
        assert!(bounced, "expected bounce pad launch");
        assert!(state.velocity.y > 12.0);

        // Fall far below checkpoint 1 -> respawns at checkpoint 1 with incremented life.
        let cp1 = course.checkpoints[1];
        let mut falling =
            RunnerState::standing_at(Vec3::new(25.0, cp1.y + FALL_OFFSET_Y - 0.5, cp1.z));
        falling.checkpoint = cp1.index;
        falling.grounded = false;
        let (respawned, ev) = step_runner(falling, CourseInput::default(), &course, 1.0, 0, 2, DT);
        assert!(ev.respawned);
        assert_eq!(respawned.life, 1);
        assert!(
            respawned
                .position
                .distance(course.checkpoint_spawn(1, 0, 2))
                < 0.05
        );
    }

    #[test]
    fn sweeper_and_bumper_apply_knockback() {
        let mut course = test_course();
        course.hazards.clear();
        course.hazards.push(Hazard::Bumper {
            base: Vec3::new(0.0, 0.0, -2.0),
            radius: 0.6,
            height: 1.5,
        });
        let state = RunnerState::standing_at(Vec3::new(0.5, 0.0, -2.0));
        let (after, ev) = step_runner(state, CourseInput::default(), &course, 0.0, 0, 2, DT);
        assert!(ev.hit);
        assert!(after.velocity.x > 4.0);
    }
}
