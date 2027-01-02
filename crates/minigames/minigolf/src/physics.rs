//! Deterministic substepped 3D ball physics, obstacle collisions, cup capture, water/OOB
//! resets, ball-to-ball bumps, and 1-bounce aim trajectory preview.

use std::f32::consts::TAU;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::ball::{BallPhase, BallState, GolfBall};
use super::config::{
    BALL_RADIUS, BALL_RESTITUTION, CHARGE_RATE, CUP_CAPTURE_SPEED, CUP_RADIUS, FLOOR_RESTITUTION,
    GRAVITY, GREEN_DRAG, GREEN_ROLL_DECEL, MAX_BALL_SPEED, MAX_PUTT_SPEED, MAX_STROKES_PER_HOLE,
    MIN_CHARGE, MIN_PUTT_SPEED, OOB_RESET_DELAY, PHYSICS_SUBSTEPS, SAND_DRAG, SAND_ROLL_DECEL,
    SETTLE_DELAY, SETTLE_SPEED, TURF_DRAG, TURF_ROLL_DECEL, WALL_RESTITUTION, WOOD_DRAG,
    WOOD_ROLL_DECEL,
};
use super::course::{
    BumperPost, HoleLayout, ObstacleMotion, SurfaceKind, WallSegment, hole_layout, rotor_angle,
    slider_pose, yaw_dir_xz,
};
use super::minigolf_input::MinigolfInput;
use super::round::GolfMatch;
use super::{MinigolfSystems, PHASE};
use smocka_shared::minigames::countdown::{StartTick, has_started};
use smocka_shared::network::Simulated;

/// Vertical step-up tolerance for smooth ramp transitions.
const SURFACE_STEP_TOLERANCE: f32 = 0.14;
/// Minimum kick speed applied by bouncy [`BumperPost`]s so hits always feel lively.
const BUMPER_MIN_KICK: f32 = 3.2;

/// Notable physics events produced during a single [`step_ball`] tick (for tests and local logic).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BallEvents {
    /// Launch speed (m/s) if the ball was just putted this tick.
    pub putted: Option<f32>,
    /// Strongest wall impact normal speed this tick (0.0 if none).
    pub wall_hit: f32,
    /// Whether the ball hit a bouncy bumper post this tick.
    pub bumper_hit: bool,
    /// Whether the ball received acceleration from a boost pad this tick.
    pub boosted: bool,
    /// Whether the ball splashed into water or fell out of bounds this tick.
    pub splashed: bool,
    /// Whether the ball dropped into the cup this tick.
    pub sunk: bool,
}

/// Registers fixed-tick ball physics and deterministic ball-to-ball bumps.
pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                move_balls.in_set(MinigolfSystems::Move),
                bump_balls.in_set(MinigolfSystems::Bump),
            )
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

/// Deterministic seconds elapsed since the current hole's [`StartTick`].
pub fn hole_elapsed_seconds(start: StartTick, now: Tick, timestep: Duration) -> f32 {
    (now - start.0).max(0) as f32 * timestep.as_secs_f32()
}

type SimulatedBalls<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut BallState,
        Option<&'static ActionState<MinigolfInput>>,
    ),
    Simulated,
>;

fn move_balls(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    round: Single<(&StartTick, &GolfMatch)>,
    mut balls: SimulatedBalls,
) {
    let (start, golf_match) = *round;
    if golf_match.between_holes {
        return;
    }
    let hole = hole_layout(golf_match.hole_index);
    let hole_time = hole_elapsed_seconds(*start, timeline.tick(), fixed.timestep());
    let dt = time.delta_secs();

    for (mut state, input) in &mut balls {
        if state.hole != golf_match.hole_index {
            continue;
        }
        let input = input.map(|a| a.0).unwrap_or_default();
        let (next, _) = step_ball(*state, input, hole, hole_time, dt);
        state.set_if_neq(next);
    }
}

/// Convert normalized charge `[0.0, 1.0]` to launch speed (m/s) with a fine-touch power curve.
pub fn putt_speed_for_charge(charge: f32) -> f32 {
    let c = charge.clamp(0.0, 1.0).powf(1.25);
    MIN_PUTT_SPEED + (MAX_PUTT_SPEED - MIN_PUTT_SPEED) * c
}

/// Pure deterministic single-tick update for one golf ball. Safe for Lightyear rollback replay.
pub fn step_ball(
    mut state: BallState,
    input: MinigolfInput,
    hole: &HoleLayout,
    hole_time: f32,
    dt: f32,
) -> (BallState, BallEvents) {
    let mut events = BallEvents::default();
    if let Some(yaw) = input.yaw_angle() {
        state.aim_yaw = yaw;
    }

    match state.phase {
        BallPhase::Sunk | BallPhase::StrokeLimit => (state, events),
        BallPhase::OutOfBounds { mut timer } => {
            timer -= dt;
            if timer <= 0.0 {
                state.position = state.last_safe_pos;
                state.velocity = Vec3::ZERO;
                state.phase = if state.strokes >= MAX_STROKES_PER_HOLE {
                    BallPhase::StrokeLimit
                } else {
                    BallPhase::Aiming {
                        charge: 0.0,
                        charge_dir: 1,
                        canceled: input.charging,
                    }
                };
            } else {
                // Keep sinking visually during splash pause.
                state.position.y -= 1.2 * dt;
                state.phase = BallPhase::OutOfBounds { timer };
            }
            (state, events)
        }
        BallPhase::Aiming {
            mut charge,
            mut charge_dir,
            mut canceled,
        } => {
            if input.charging {
                if input.cancel {
                    canceled = true;
                    charge = 0.0;
                    charge_dir = 1;
                } else if !canceled {
                    let dir = if charge_dir >= 0 { 1.0 } else { -1.0 };
                    charge += dir * CHARGE_RATE * dt;
                    if charge >= 1.0 {
                        charge = 1.0;
                        charge_dir = -1;
                    } else if charge <= 0.0 {
                        charge = 0.0;
                        charge_dir = 1;
                    }
                }
                state.phase = BallPhase::Aiming {
                    charge,
                    charge_dir,
                    canceled,
                };
            } else if !canceled && charge >= MIN_CHARGE {
                let speed = putt_speed_for_charge(charge);
                let dir_xz = yaw_dir_xz(state.aim_yaw);
                state.last_safe_pos = state.position;
                state.velocity = Vec3::new(dir_xz.x * speed, 0.0, dir_xz.y * speed);
                state.strokes = state.strokes.saturating_add(1);
                state.phase = BallPhase::Rolling { settle_time: 0.0 };
                events.putted = Some(speed);
            } else {
                state.phase = BallPhase::Aiming {
                    charge: 0.0,
                    charge_dir: 1,
                    canceled: false,
                };
            }
            (state, events)
        }
        BallPhase::Rolling { mut settle_time } => {
            let sub_dt = dt / PHYSICS_SUBSTEPS as f32;
            let mut grounded_gentle = false;

            for sub in 0..PHYSICS_SUBSTEPS {
                let t = hole_time + sub as f32 * sub_dt;

                // Gravity integration.
                state.velocity.y -= GRAVITY * sub_dt;
                state.position += state.velocity * sub_dt;

                // Surface support, slope acceleration, rolling resistance, and boost pads.
                let support = hole.surface_below(
                    state.position.x,
                    state.position.z,
                    state.position.y - BALL_RADIUS + SURFACE_STEP_TOLERANCE,
                );
                let mut grounded = false;
                let mut normal = Vec3::Y;

                if let Some((surf, surf_y)) = support {
                    let min_center_y = surf_y + BALL_RADIUS;
                    let surf_normal = surf.normal();
                    let vn_check = state.velocity.dot(surf_normal);
                    let on_surface = state.position.y <= min_center_y
                        || (state.position.y <= min_center_y + 0.015 && vn_check <= 0.35);

                    if on_surface {
                        normal = surf_normal;
                        state.position.y = min_center_y;

                        let vn = state.velocity.dot(normal);
                        let is_sloped = surf.slope_x.abs() > 1e-4 || surf.slope_z.abs() > 1e-4;
                        if state.velocity.y < -1.2 && vn < -0.65 {
                            let bounce = match surf.kind {
                                SurfaceKind::Sand => 0.12,
                                _ => FLOOR_RESTITUTION,
                            };
                            state.velocity -= (1.0 + bounce) * vn * normal;
                        } else if vn < -0.35 && is_sloped {
                            // Smooth entry onto an uphill ramp: bend velocity onto the ramp plane
                            // preserving tangential speed.
                            let speed_before = state.velocity.length();
                            let projected = state.velocity - vn * normal;
                            if let Some(dir) = projected.try_normalize() {
                                state.velocity = dir * speed_before;
                            } else {
                                state.velocity = projected;
                            }
                        } else {
                            // Keep velocity tangent to the surface (naturally applies exact slope
                            // gravity from the top-of-substep vertical gravity step).
                            state.velocity -= vn * normal;
                        }
                        grounded = true;

                        // Surface drag and linear rolling resistance along the 3D tangent plane.
                        let (drag, decel) = match surf.kind {
                            SurfaceKind::Turf => (TURF_DRAG, TURF_ROLL_DECEL),
                            SurfaceKind::Green => (GREEN_DRAG, GREEN_ROLL_DECEL),
                            SurfaceKind::Wood => (WOOD_DRAG, WOOD_ROLL_DECEL),
                            SurfaceKind::Sand => (SAND_DRAG, SAND_ROLL_DECEL),
                            SurfaceKind::Boost => (WOOD_DRAG * 0.5, WOOD_ROLL_DECEL * 0.5),
                        };
                        let speed = state.velocity.length();
                        if speed > 1e-5 {
                            let next_speed =
                                (speed * (1.0 - drag * sub_dt) - decel * sub_dt).max(0.0);
                            state.velocity *= next_speed / speed;
                        }

                        if surf.kind == SurfaceKind::Boost && surf.boost != Vec2::ZERO {
                            let boost_horiz = Vec3::new(surf.boost.x, 0.0, surf.boost.y);
                            let boost_tangent = boost_horiz - boost_horiz.dot(normal) * normal;
                            let boost_3d = boost_tangent
                                .try_normalize()
                                .map_or(boost_horiz, |d| d * surf.boost.length());
                            state.velocity += boost_3d * sub_dt;
                            events.boosted = true;
                        }
                    }
                }

                // Static border & interior walls.
                for wall in hole.walls {
                    let hit = collide_wall(&mut state.position, &mut state.velocity, wall);
                    events.wall_hit = events.wall_hit.max(hit);
                }

                // Circular bouncy bumper posts.
                for bumper in hole.bumpers {
                    if collide_bumper(&mut state.position, &mut state.velocity, bumper) {
                        events.bumper_hit = true;
                    }
                }

                // Animated moving obstacles (windmill blades, sliders, spinners).
                for obstacle in hole.obstacles {
                    let hit =
                        collide_obstacle(&mut state.position, &mut state.velocity, *obstacle, t);
                    events.wall_hit = events.wall_hit.max(hit);
                }

                // Clamp maximum ball speed.
                let speed_sq = state.velocity.length_squared();
                if speed_sq > MAX_BALL_SPEED * MAX_BALL_SPEED {
                    state.velocity = state.velocity.normalize() * MAX_BALL_SPEED;
                }

                // Cup capture & lip-out check.
                let to_cup_xz =
                    Vec2::new(state.position.x - hole.cup.x, state.position.z - hole.cup.z);
                let dist_cup = to_cup_xz.length();
                if grounded
                    && (state.position.y - (hole.cup.y + BALL_RADIUS)).abs() < 0.12
                    && dist_cup < CUP_RADIUS
                {
                    let horiz_speed = Vec2::new(state.velocity.x, state.velocity.z).length();
                    if horiz_speed <= CUP_CAPTURE_SPEED {
                        state.position = hole.cup + Vec3::Y * (BALL_RADIUS - 0.11);
                        state.velocity = Vec3::ZERO;
                        state.phase = BallPhase::Sunk;
                        events.sunk = true;
                        return (state, events);
                    } else if dist_cup < CUP_RADIUS * 0.75 {
                        // Fast putt lip-out: slight deflection and rim drag scaled by sub_dt.
                        let damp = (1.0 - 2.5 * sub_dt).max(0.0);
                        state.velocity.x *= damp;
                        state.velocity.z *= damp;
                        if let Some(out) = to_cup_xz.try_normalize() {
                            state.velocity.x += out.x * 1.5 * sub_dt;
                            state.velocity.z += out.y * 1.5 * sub_dt;
                        }
                    }
                }

                // Water hazard / fall out-of-bounds check.
                let in_water = !grounded
                    && hole.waters.iter().any(|w| {
                        w.contains(state.position.x, state.position.z)
                            && state.position.y <= w.y + BALL_RADIUS
                    });
                if state.position.y < hole.water_y || in_water {
                    state.velocity = Vec3::ZERO;
                    state.phase = BallPhase::OutOfBounds {
                        timer: OOB_RESET_DELAY,
                    };
                    events.splashed = true;
                    return (state, events);
                }

                grounded_gentle = grounded && normal.y > 0.96;
            }

            if grounded_gentle && state.velocity.length() < SETTLE_SPEED {
                settle_time += dt;
                if settle_time >= SETTLE_DELAY {
                    state.velocity = Vec3::ZERO;
                    state.phase = if state.strokes >= MAX_STROKES_PER_HOLE {
                        BallPhase::StrokeLimit
                    } else {
                        BallPhase::Aiming {
                            charge: 0.0,
                            charge_dir: 1,
                            canceled: input.charging,
                        }
                    };
                } else {
                    state.phase = BallPhase::Rolling { settle_time };
                }
            } else {
                state.phase = BallPhase::Rolling { settle_time: 0.0 };
            }

            (state, events)
        }
    }
}

fn collide_wall(pos: &mut Vec3, vel: &mut Vec3, wall: &WallSegment) -> f32 {
    let p_xz = Vec2::new(pos.x, pos.z);
    let a_xz = Vec2::new(wall.a.x, wall.a.z);
    let b_xz = Vec2::new(wall.b.x, wall.b.z);
    let ab = b_xz - a_xz;
    let len_sq = ab.length_squared();
    let t = if len_sq > 1e-6 {
        ((p_xz - a_xz).dot(ab) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest_xz = a_xz + ab * t;
    let base_y = wall.a.y + (wall.b.y - wall.a.y) * t;
    let top_y = base_y + wall.height;

    if pos.y + BALL_RADIUS < base_y - 0.05 || pos.y - BALL_RADIUS > top_y + 0.05 {
        return 0.0;
    }

    let delta = p_xz - closest_xz;
    let dist = delta.length();
    let min_dist = BALL_RADIUS + wall.half_thickness;
    if dist >= min_dist {
        return 0.0;
    }

    // Check if ball is landing on top of the rail while airborne.
    if pos.y > top_y && vel.y < 0.0 {
        pos.y = top_y + BALL_RADIUS;
        let impact = -vel.y;
        vel.y = impact * FLOOR_RESTITUTION;
        return impact;
    }

    let normal_xz = delta.try_normalize().unwrap_or_else(|| {
        let perp = Vec2::new(-ab.y, ab.x);
        perp.try_normalize().unwrap_or(Vec2::X)
    });
    let push = min_dist - dist;
    pos.x += normal_xz.x * push;
    pos.z += normal_xz.y * push;

    let vn = vel.x * normal_xz.x + vel.z * normal_xz.y;
    if vn < 0.0 {
        let impulse = -(1.0 + WALL_RESTITUTION) * vn;
        vel.x += normal_xz.x * impulse;
        vel.z += normal_xz.y * impulse;
        return -vn;
    }
    0.0
}

fn collide_bumper(pos: &mut Vec3, vel: &mut Vec3, bumper: &BumperPost) -> bool {
    if pos.y + BALL_RADIUS < bumper.base.y || pos.y - BALL_RADIUS > bumper.base.y + bumper.height {
        return false;
    }
    let delta = Vec2::new(pos.x - bumper.base.x, pos.z - bumper.base.z);
    let dist = delta.length();
    let min_dist = BALL_RADIUS + bumper.radius;
    if dist >= min_dist {
        return false;
    }
    let normal = delta.try_normalize().unwrap_or(Vec2::X);
    let push = min_dist - dist;
    pos.x += normal.x * push;
    pos.z += normal.y * push;

    let vn = vel.x * normal.x + vel.z * normal.y;
    if vn < 0.0 {
        let reflected = (-vn * bumper.restitution).max(BUMPER_MIN_KICK);
        vel.x += normal.x * (reflected - vn);
        vel.z += normal.y * (reflected - vn);
        return true;
    }
    false
}

fn collide_aabb(
    pos: &mut Vec3,
    vel: &mut Vec3,
    center: Vec3,
    half_size: Vec3,
    obs_vel: Vec3,
    restitution: f32,
) -> f32 {
    let rel = *pos - center;
    let clamped = rel.clamp(-half_size, half_size);
    let diff = rel - clamped;
    let dist_sq = diff.length_squared();
    if dist_sq >= BALL_RADIUS * BALL_RADIUS {
        return 0.0;
    }

    let (normal, penetration) = if dist_sq > 1e-8 {
        let d = dist_sq.sqrt();
        (diff / d, BALL_RADIUS - d)
    } else {
        // Center is inside the box: push out along shallowest axis.
        let ox = half_size.x - rel.x.abs();
        let oy = half_size.y - rel.y.abs();
        let oz = half_size.z - rel.z.abs();
        if ox <= oy && ox <= oz {
            (Vec3::X * rel.x.signum().max(-1.0), ox + BALL_RADIUS)
        } else if oy <= oz {
            (Vec3::Y * rel.y.signum().max(-1.0), oy + BALL_RADIUS)
        } else {
            (Vec3::Z * rel.z.signum().max(-1.0), oz + BALL_RADIUS)
        }
    };

    *pos += normal * penetration;
    let rel_vel = *vel - obs_vel;
    let vn = rel_vel.dot(normal);
    if vn < 0.0 {
        *vel -= (1.0 + restitution) * vn * normal;
        return -vn;
    }
    0.0
}

fn collide_obstacle(
    pos: &mut Vec3,
    vel: &mut Vec3,
    obstacle: ObstacleMotion,
    hole_time: f32,
) -> f32 {
    match obstacle {
        ObstacleMotion::Slider {
            start,
            end,
            half_size,
            speed,
            phase,
        } => {
            let (center, obs_vel) = slider_pose(start, end, speed, phase, hole_time);
            collide_aabb(pos, vel, center, half_size, obs_vel, WALL_RESTITUTION)
        }
        ObstacleMotion::Spinner {
            pivot,
            half_length,
            half_width,
            height,
            omega,
            phase,
        } => {
            let angle = rotor_angle(omega, phase, hole_time);
            let rot = Quat::from_rotation_y(angle);
            let inv = rot.inverse();
            let center = pivot + Vec3::Y * (height * 0.5);
            let half = Vec3::new(half_length, height * 0.5, half_width);

            let mut local_pos = inv * (*pos - center);
            let r_xz = Vec3::new(pos.x - pivot.x, 0.0, pos.z - pivot.z);
            let tang_world = Vec3::Y.cross(r_xz) * omega;
            let mut local_vel = inv * *vel;
            let local_obs_vel = inv * tang_world;

            let hit = collide_aabb(
                &mut local_pos,
                &mut local_vel,
                Vec3::ZERO,
                half,
                local_obs_vel,
                WALL_RESTITUTION,
            );
            if hit > 0.0 {
                *pos = center + rot * local_pos;
                *vel = rot * local_vel;
            }
            hit
        }
        ObstacleMotion::Windmill {
            hub,
            shaft_xz,
            blade_length,
            blade_half_width,
            blade_half_thickness,
            blade_count,
            omega,
            phase,
        } => {
            let shaft_dir = Vec3::new(shaft_xz.x, 0.0, shaft_xz.y).normalize_or(Vec3::Z);
            let base_rot = Quat::from_rotation_arc(Vec3::Z, shaft_dir);
            let base_angle = rotor_angle(omega, phase, hole_time);
            let count = blade_count.max(1);
            let mut max_hit = 0.0_f32;

            for i in 0..count {
                let blade_angle = base_angle + TAU * f32::from(i) / f32::from(count);
                let rot = base_rot * Quat::from_rotation_z(blade_angle);
                let inv = rot.inverse();

                let mut local_pos = inv * (*pos - hub);
                let r_world = *pos - hub;
                let tang_world = (shaft_dir * omega).cross(r_world);
                let mut local_vel = inv * *vel;
                let local_obs_vel = inv * tang_world;

                // Blade extends from +0.15 m to +blade_length along local +Y.
                let half_len = (blade_length - 0.15).max(0.1) * 0.5;
                let blade_center = Vec3::new(0.0, 0.15 + half_len, 0.0);
                let half = Vec3::new(blade_half_width, half_len, blade_half_thickness);

                let hit = collide_aabb(
                    &mut local_pos,
                    &mut local_vel,
                    blade_center,
                    half,
                    local_obs_vel,
                    WALL_RESTITUTION,
                );
                if hit > 0.0 {
                    *pos = hub + rot * local_pos;
                    *vel = rot * local_vel;
                    max_hit = max_hit.max(hit);
                }
            }
            max_hit
        }
    }
}

/// Deterministic ball-to-ball elastic collisions when `Ball bumps` is enabled.
fn bump_balls(
    golf_match: Single<&GolfMatch>,
    mut balls: Query<(Entity, &GolfBall, &mut BallState), Simulated>,
) {
    if !golf_match.ball_bumps || golf_match.between_holes {
        return;
    }
    let hole = hole_layout(golf_match.hole_index);
    let mut order: Vec<(PeerId, Entity)> = balls
        .iter()
        .filter(|(_, _, s)| {
            s.hole == golf_match.hole_index
                && matches!(
                    s.phase,
                    BallPhase::Aiming { .. } | BallPhase::Rolling { .. }
                )
                && !on_the_tee(s, hole)
        })
        .map(|(e, b, _)| (b.owner, e))
        .collect();
    order.sort_by_key(|(owner, _)| *owner);

    for i in 0..order.len() {
        for j in (i + 1)..order.len() {
            if let Ok([(_, _, mut a), (_, _, mut b)]) = balls.get_many_mut([order[i].1, order[j].1])
                && a.position.distance_squared(b.position) < (2.0 * BALL_RADIUS).powi(2)
            {
                bump(&mut a, &mut b);
            }
        }
    }
}

/// Whether `ball` is still on the tee, or no more than its own width away from it. Everyone tees
/// off from the same spot, so there balls pass through each other: otherwise the first putt would
/// scatter all the others.
fn on_the_tee(ball: &BallState, hole: &HoleLayout) -> bool {
    let tee = hole.tee + Vec3::Y * BALL_RADIUS;
    ball.strokes == 0 || ball.position.distance_squared(tee) < (2.0 * BALL_RADIUS).powi(2)
}

/// Push two overlapping balls apart, and bounce them off each other if they're closing in. One
/// that lay still starts rolling.
fn bump(a: &mut BallState, b: &mut BallState) {
    let delta = b.position - a.position;
    let dist = delta.length();
    let min_dist = 2.0 * BALL_RADIUS;
    if dist >= min_dist || dist < 1e-6 {
        return;
    }
    let normal = delta / dist;
    let overlap = (min_dist - dist) * 0.5;
    a.position -= normal * overlap;
    b.position += normal * overlap;

    let vn = (b.velocity - a.velocity).dot(normal);
    if vn >= 0.0 {
        return;
    }
    let impulse = -(1.0 + BALL_RESTITUTION) * 0.5 * vn * normal;
    a.velocity -= impulse;
    b.velocity += impulse;
    for ball in [a, b] {
        if ball.velocity.length() > SETTLE_SPEED && matches!(ball.phase, BallPhase::Aiming { .. }) {
            ball.last_safe_pos = ball.position;
            ball.phase = BallPhase::Rolling { settle_time: 0.0 };
        }
    }
}

/// Compute a 1-bounce horizontal trajectory preview (up to `max_dist` metres) for the aim guide.
pub fn preview_trajectory(
    start: Vec3,
    dir_xz: Vec2,
    max_dist: f32,
    hole: &HoleLayout,
    samples: usize,
) -> Vec<Vec3> {
    let mut points = Vec::with_capacity(samples);
    let mut pos_xz = Vec2::new(start.x, start.z);
    let mut dir = dir_xz.normalize_or(Vec2::NEG_Y);
    let step_len = (max_dist / samples.max(1) as f32).max(0.12);
    let mut bounces = 0u8;
    let mut cur_y = start.y;

    for _ in 0..samples {
        let next_xz = pos_xz + dir * step_len;
        let mut hit_normal: Option<Vec2> = None;

        if bounces == 0 {
            for wall in hole.walls {
                let a = Vec2::new(wall.a.x, wall.a.z);
                let b = Vec2::new(wall.b.x, wall.b.z);
                let ab = b - a;
                let len_sq = ab.length_squared();
                let t = if len_sq > 1e-6 {
                    ((next_xz - a).dot(ab) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let base_y = wall.a.y + (wall.b.y - wall.a.y) * t;
                if cur_y < base_y - 0.1 || cur_y > base_y + wall.height + 0.1 {
                    continue;
                }
                let closest = a + ab * t;
                let diff = next_xz - closest;
                if diff.length() < BALL_RADIUS + wall.half_thickness {
                    hit_normal = diff.try_normalize();
                    break;
                }
            }
        }

        if let Some(n) = hit_normal {
            let vn = dir.dot(n);
            if vn < 0.0 {
                dir = (dir - 2.0 * vn * n).normalize_or(dir);
                bounces += 1;
            }
            pos_xz += dir * step_len;
        } else {
            pos_xz = next_xz;
        }

        if let Some((_, surf_y)) = hole.surface_below(pos_xz.x, pos_xz.y, cur_y + 0.5) {
            cur_y = surf_y + BALL_RADIUS;
        }
        points.push(Vec3::new(pos_xz.x, cur_y, pos_xz.y));
    }

    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::HOLES;

    const DT: f32 = 1.0 / 128.0;

    fn run_ticks(
        mut state: BallState,
        input: MinigolfInput,
        hole: &HoleLayout,
        ticks: usize,
    ) -> (BallState, BallEvents) {
        let mut agg = BallEvents::default();
        for i in 0..ticks {
            let (next, ev) = step_ball(state, input, hole, i as f32 * DT, DT);
            state = next;
            if ev.putted.is_some() {
                agg.putted = ev.putted;
            }
            agg.wall_hit = agg.wall_hit.max(ev.wall_hit);
            agg.bumper_hit |= ev.bumper_hit;
            agg.boosted |= ev.boosted;
            agg.splashed |= ev.splashed;
            agg.sunk |= ev.sunk;
        }
        (state, agg)
    }

    #[test]
    fn charge_release_launches_ball_and_cancel_aborts_stroke() {
        let hole = &HOLES[0];
        let start = BallState::at_tee(0, hole.tee, hole.tee_yaw);

        // Hold Fire for 0.5 s then cancel with Block and release -> still Aiming, 0 strokes.
        let (charged, _) = run_ticks(
            start,
            MinigolfInput {
                aim_yaw: 0.0,
                charging: true,
                cancel: false,
            },
            hole,
            64,
        );
        let (canceled, _) = step_ball(
            charged,
            MinigolfInput {
                aim_yaw: 0.0,
                charging: true,
                cancel: true,
            },
            hole,
            0.5,
            DT,
        );
        let (after_cancel, ev) = step_ball(canceled, MinigolfInput::default(), hole, 0.51, DT);
        assert_eq!(after_cancel.strokes, 0);
        assert!(ev.putted.is_none());
        assert!(matches!(after_cancel.phase, BallPhase::Aiming { .. }));

        // Charge and release without cancel -> launches forward along -Z with 1 stroke.
        let (launched, ev) = step_ball(charged, MinigolfInput::default(), hole, 0.51, DT);
        assert_eq!(launched.strokes, 1);
        assert!(ev.putted.is_some());
        assert!(launched.velocity.z < -3.0);
        assert!(matches!(launched.phase, BallPhase::Rolling { .. }));
    }

    #[test]
    fn a_rolling_ball_knocks_a_resting_one_on() {
        let hole = &HOLES[0];
        let mut resting = BallState::at_tee(0, hole.tee, 0.0);
        resting.position.z -= 2.0;
        let mut rolling = resting;
        rolling.position.z += BALL_RADIUS;
        rolling.velocity = Vec3::NEG_Z * 5.0;
        rolling.phase = BallPhase::Rolling { settle_time: 0.0 };

        bump(&mut rolling, &mut resting);

        assert!(matches!(resting.phase, BallPhase::Rolling { .. }));
        assert!(resting.velocity.z < rolling.velocity.z, "{resting:?}");
        let apart = resting.position.distance(rolling.position);
        assert!((apart - 2.0 * BALL_RADIUS).abs() < 1e-4, "{apart} apart");
    }

    #[test]
    fn balls_are_on_the_tee_until_putted_clear_of_it() {
        for (index, hole) in (0..).zip(&HOLES) {
            let mut ball = BallState::at_tee(index, hole.tee, hole.tee_yaw);
            assert!(on_the_tee(&ball, hole));
            // Just putted: still over the balls waiting there.
            ball.strokes = 1;
            ball.position += yaw_dir_xz(hole.tee_yaw).extend(0.0).xzy() * BALL_RADIUS;
            assert!(on_the_tee(&ball, hole));
            ball.position += yaw_dir_xz(hole.tee_yaw).extend(0.0).xzy() * BALL_RADIUS * 2.0;
            assert!(!on_the_tee(&ball, hole), "{}", hole.name);
        }
    }

    #[test]
    fn straight_putt_on_hole_1_sinks_into_cup() {
        let hole = &HOLES[0];
        let mut state = BallState::at_tee(0, hole.tee, 0.0);
        // Aim straight at the cup (-Z) with a medium-firm putt over the central ridge.
        state.velocity = Vec3::new(0.0, 0.0, -7.2);
        state.strokes = 1;
        state.phase = BallPhase::Rolling { settle_time: 0.0 };

        let (end, ev) = run_ticks(state, MinigolfInput::default(), hole, 600);
        assert!(ev.sunk, "expected ball to sink on Hole 1, ended at {end:?}");
        assert_eq!(end.phase, BallPhase::Sunk);
    }

    #[test]
    fn fast_putt_lips_out_instead_of_auto_sinking() {
        let hole = &HOLES[0];
        let mut state = BallState::at_tee(0, hole.tee, 0.0);
        // Place just in front of cup at very high speed (> CUP_CAPTURE_SPEED).
        state.position = hole.cup + Vec3::new(0.0, BALL_RADIUS, 0.5);
        state.velocity = Vec3::new(0.0, 0.0, -10.0);
        state.strokes = 1;
        state.phase = BallPhase::Rolling { settle_time: 0.0 };

        let (end, ev) = run_ticks(state, MinigolfInput::default(), hole, 30);
        assert!(!ev.sunk, "blasting 10 m/s over the cup should lip out");
        assert_ne!(end.phase, BallPhase::Sunk);
    }

    #[test]
    fn wall_reflection_and_45_degree_dogleg_bank() {
        let hole = &HOLES[1]; // Dogleg Timber with 45-degree bank at outer elbow
        let mut state = BallState::at_tee(1, hole.tee, 0.0);
        state.position = Vec3::new(-0.9, BALL_RADIUS, -2.5);
        state.velocity = Vec3::new(0.0, 0.0, -6.5);
        state.strokes = 1;
        state.phase = BallPhase::Rolling { settle_time: 0.0 };

        let (end, ev) = run_ticks(state, MinigolfInput::default(), hole, 120);
        assert!(ev.wall_hit > 1.0, "expected bank wall impact");
        assert!(
            end.velocity.x > 2.0,
            "45-degree bank should deflect ball right (+X), got {:?}",
            end.velocity
        );
    }

    #[test]
    fn bumper_post_kicks_ball_back_with_high_restitution() {
        let hole = &HOLES[5]; // Pinball Ruins
        let mut state = BallState::at_tee(5, hole.tee, 0.0);
        state.position = Vec3::new(0.0, BALL_RADIUS, 3.0);
        state.velocity = Vec3::new(0.0, 0.0, -4.5);
        state.strokes = 1;
        state.phase = BallPhase::Rolling { settle_time: 0.0 };

        let (end, ev) = run_ticks(state, MinigolfInput::default(), hole, 80);
        assert!(ev.bumper_hit, "expected bumper post hit on Hole 6");
        assert!(end.velocity.z > 2.0, "bumper should kick ball back (+Z)");
    }

    #[test]
    fn hole_4_boost_ramp_launches_across_water_onto_island() {
        let hole = &HOLES[3]; // Island Hopper
        let mut state = BallState::at_tee(3, hole.tee, 0.0);
        state.velocity = Vec3::new(0.0, 0.0, -7.8);
        state.strokes = 1;
        state.phase = BallPhase::Rolling { settle_time: 0.0 };

        let (end, ev) = run_ticks(state, MinigolfInput::default(), hole, 450);
        assert!(ev.boosted, "expected boost ramp acceleration");
        assert!(
            !ev.splashed,
            "boosted ramp shot should clear the pond, ended at {end:?}"
        );
        assert!(
            end.position.z < -4.4,
            "ball should land on the island green (z < -4.4), got {:?}",
            end.position
        );
    }

    #[test]
    fn water_hazard_splashes_and_resets_to_last_safe_pos() {
        let hole = &HOLES[3]; // Island Hopper
        let mut state = BallState::at_tee(3, hole.tee, 0.0);
        let safe = state.position;
        // Weak shot off the ramp edge drops into the pond.
        state.position = Vec3::new(0.0, 0.55, -0.5);
        state.last_safe_pos = safe;
        state.velocity = Vec3::new(0.0, 0.0, -1.5);
        state.strokes = 1;
        state.phase = BallPhase::Rolling { settle_time: 0.0 };

        let (end, ev) = run_ticks(state, MinigolfInput::default(), hole, 200);
        assert!(ev.splashed, "weak shot into pond should splash");
        assert!(
            end.position.distance(safe) < 0.02,
            "ball should reset to last_safe_pos {safe:?}, got {:?}",
            end.position
        );
        assert!(matches!(end.phase, BallPhase::Aiming { .. }));
    }

    #[test]
    fn sand_slows_ball_much_faster_than_turf() {
        let hole = &HOLES[1];
        let mut on_turf = BallState::at_tee(1, hole.tee, 0.0);
        on_turf.position = Vec3::new(0.0, BALL_RADIUS, 3.0);
        on_turf.velocity = Vec3::new(0.0, 0.0, -4.0);
        on_turf.phase = BallPhase::Rolling { settle_time: 0.0 };

        let mut on_sand = on_turf;
        on_sand.position = Vec3::new(2.2, BALL_RADIUS, -1.5);
        on_sand.velocity = Vec3::new(4.0, 0.0, 0.0);

        let (turf_after, _) = run_ticks(on_turf, MinigolfInput::default(), hole, 30);
        let (sand_after, _) = run_ticks(on_sand, MinigolfInput::default(), hole, 30);
        assert!(
            sand_after.velocity.length() < turf_after.velocity.length() * 0.6,
            "sand should decelerate ball much faster: sand={} turf={}",
            sand_after.velocity.length(),
            turf_after.velocity.length()
        );
    }
}
