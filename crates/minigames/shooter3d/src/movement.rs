//! Walking, jumping, gravity, wall/ramp sliding via Avian3d's [`MoveAndSlide`], and
//! player-to-player separation.

use std::time::Duration;

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::arena::ShooterLayer;
use super::body::{Health, Shooter, ShooterState};
use super::config::{
    AIR_ACCELERATION, GRAVITY, GROUND_ACCELERATION, GROUND_BRAKING, GROUND_PROBE_DISTANCE,
    JUMP_SPEED, MAX_SLOPE_ANGLE, PLAYER_HEIGHT, PLAYER_RADIUS, RAMP_SNAP_DISTANCE, WALK_SPEED,
};
use super::shooter_input::ShooterInput;
use super::{PHASE, Shooter3dSystems};
use smocka_shared::minigames::util::approach_velocity;

/// Separation passes per tick to resolve chains of overlapping players.
const SEPARATION_PASSES: usize = 3;
/// Small upward lift when starting a downward ground shape cast so flush contact never starts
/// penetrating.
const GROUND_PROBE_LIFT: f32 = 0.04;
/// Minimum upward normal Y component for a surface to count as walkable ground.
fn is_walkable(normal: Vec3) -> bool {
    normal.y >= MAX_SLOPE_ANGLE.cos()
}

/// Walks, jumps and separates players each fixed tick in [`Shooter3dSystems::Move`].
pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (move_shooters, separate_shooters)
                .chain()
                .in_set(Shooter3dSystems::Move)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Horizontal wish velocity on the XZ plane for `input` relative to `yaw` (CCW around +Y from
/// `-Z`). Preserves partial stick deflection while keeping diagonals capped at `WALK_SPEED`.
pub fn wish_velocity(input: ShooterInput, yaw: f32) -> Vec3 {
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let wish = smocka_shared::controls::analog_vec2(input.move_x, input.move_z);
    (right * wish.x + forward * wish.y) * WALK_SPEED
}

/// One tick of kinematic movement for a single player against static arena colliders.
///
/// Pure with respect to entity state and static arena geometry, so Lightyear rollback replays it
/// identically.
pub fn step_player(
    move_and_slide: &MoveAndSlide,
    collider: &Collider,
    position: Vec3,
    velocity: Vec3,
    state: ShooterState,
    input: ShooterInput,
    delta: Duration,
) -> (Vec3, Quat, Vec3, ShooterState) {
    let dt = delta.as_secs_f32();
    let yaw = input.yaw_angle().unwrap_or(state.yaw);
    let pitch = input.pitch_angle().unwrap_or(state.pitch);
    let rotation = Quat::from_rotation_y(yaw);

    let arena_filter = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
    let config = MoveAndSlideConfig::default();

    let wish = wish_velocity(input, yaw).xz();
    let (accel, brake) = if state.grounded {
        (GROUND_ACCELERATION, GROUND_BRAKING)
    } else {
        (AIR_ACCELERATION, AIR_ACCELERATION)
    };
    let mut horiz_xz = approach_velocity(velocity.xz(), wish, accel, brake, dt);
    let horiz = Vec3::new(horiz_xz.x, 0.0, horiz_xz.y);
    let jumping = state.grounded && input.jump;

    let mut pos = position;
    let mut vertical_speed = if jumping {
        JUMP_SPEED
    } else if state.grounded {
        0.0
    } else {
        velocity.y
    };
    let mut grounded = state.grounded && !jumping;

    if grounded {
        // Move horizontally along floors, walls and upward ramps without applying downward gravity
        // so standing still on a ramp never slides downward.
        let mut climbed_slope = false;
        if horiz != Vec3::ZERO {
            let output = move_and_slide.move_and_slide(
                collider,
                pos,
                Quat::IDENTITY,
                horiz,
                delta,
                &config,
                &arena_filter,
                |hit| {
                    if is_walkable(**hit.normal) {
                        climbed_slope = true;
                    } else if let Some(wall) = Vec2::new(hit.normal.x, hit.normal.z).try_normalize()
                    {
                        let into = horiz_xz.dot(wall);
                        if into < 0.0 {
                            horiz_xz -= wall * into;
                        }
                    }
                    MoveAndSlideHitResponse::Accept
                },
            );
            pos = output.position;
        }

        if climbed_slope && pos.y > position.y + 1e-4 {
            // Climbing a walkable ramp: stay grounded without pulling back down into the slope.
            vertical_speed = 0.0;
            grounded = true;
        } else {
            // Check ground below (including snapping cleanly down ramps when walking downhill).
            let snap_dist = if horiz != Vec3::ZERO {
                RAMP_SNAP_DISTANCE
            } else {
                GROUND_PROBE_DISTANCE
            };
            if let Some(hit) = probe_ground(
                &move_and_slide.spatial_query,
                collider,
                pos,
                snap_dist,
                &arena_filter,
            ) {
                let drop = (hit.distance - GROUND_PROBE_LIFT - config.skin_width).max(0.0);
                pos.y -= drop;
                vertical_speed = 0.0;
                grounded = true;
            } else {
                grounded = false;
            }
        }
    } else {
        vertical_speed -= GRAVITY * dt;
        let step_vel = Vec3::new(horiz.x, vertical_speed, horiz.z);
        let mut landed_on_walkable = false;
        let output = move_and_slide.move_and_slide(
            collider,
            pos,
            Quat::IDENTITY,
            step_vel,
            delta,
            &config,
            &arena_filter,
            |hit| {
                if is_walkable(**hit.normal) {
                    landed_on_walkable = true;
                } else if let Some(wall) = Vec2::new(hit.normal.x, hit.normal.z).try_normalize() {
                    let into = horiz_xz.dot(wall);
                    if into < 0.0 {
                        horiz_xz -= wall * into;
                    }
                }
                MoveAndSlideHitResponse::Accept
            },
        );
        pos = output.position;
        vertical_speed = output.projected_velocity.y;

        if vertical_speed <= 0.0
            && (landed_on_walkable
                || probe_ground(
                    &move_and_slide.spatial_query,
                    collider,
                    pos,
                    GROUND_PROBE_DISTANCE,
                    &arena_filter,
                )
                .is_some())
        {
            grounded = true;
            vertical_speed = 0.0;
        }
    }

    if horiz_xz.length_squared() < 1e-8 {
        horiz_xz = Vec2::ZERO;
    }
    let final_vel = Vec3::new(horiz_xz.x, vertical_speed, horiz_xz.y);
    let next_state = ShooterState {
        yaw,
        pitch,
        grounded,
        life: state.life,
    };
    (pos, rotation, final_vel, next_state)
}

fn probe_ground(
    spatial_query: &SpatialQuery,
    probe_shape: &Collider,
    center: Vec3,
    max_below: f32,
    filter: &SpatialQueryFilter,
) -> Option<ShapeHitData> {
    let origin = center + Vec3::Y * GROUND_PROBE_LIFT;
    let cast = ShapeCastConfig::from_max_distance(GROUND_PROBE_LIFT + max_below);
    spatial_query
        .cast_shape(
            probe_shape,
            origin,
            Quat::IDENTITY,
            Dir3::NEG_Y,
            &cast,
            filter,
        )
        .filter(|hit| is_walkable(hit.normal1))
}

type ReadShooter<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Shooter,
        &'static Position,
        &'static LinearVelocity,
        &'static ShooterState,
        &'static Health,
        &'static Collider,
        Option<&'static ActionState<ShooterInput>>,
    ),
    Without<Interpolated>,
>;

type WriteShooter<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Position,
        &'static mut Rotation,
        &'static mut LinearVelocity,
        &'static mut ShooterState,
    ),
    (With<Shooter>, Without<Interpolated>),
>;

/// Runs on the host for every player and on each joiner for their own predicted player.
/// Uses a [`ParamSet`] so Avian's [`MoveAndSlide`] (which reads `&Position` and `&Rotation`) does
/// not conflict with writing `&mut Position` / `&mut Rotation`.
fn move_shooters(
    time: Res<Time>,
    mut params: ParamSet<((MoveAndSlide, ReadShooter), WriteShooter)>,
) {
    let delta = time.delta();
    let updates: Vec<(Entity, Vec3, Quat, Vec3, ShooterState)> = {
        let (move_and_slide, shooters) = params.p0();
        let mut results = Vec::new();
        for (entity, _shooter, pos, vel, state, health, collider, input) in &shooters {
            if !health.is_alive() {
                continue;
            }
            let input = input.map(|i| i.0).unwrap_or_default();
            let (next_pos, next_rot, next_vel, next_state) = step_player(
                &move_and_slide,
                collider,
                pos.0,
                vel.0,
                *state,
                input,
                delta,
            );
            results.push((entity, next_pos, next_rot, next_vel, next_state));
        }
        results
    };

    let mut writers = params.p1();
    for (entity, next_pos, next_rot, next_vel, next_state) in updates {
        if let Ok((mut pos, mut rot, mut vel, mut state)) = writers.get_mut(entity) {
            pos.set_if_neq(Position(next_pos));
            rot.set_if_neq(Rotation(next_rot));
            vel.set_if_neq(LinearVelocity(next_vel));
            state.set_if_neq(next_state);
        }
    }
}

type ReadSimulatedForSep<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Shooter,
        &'static Position,
        &'static Health,
        &'static Collider,
    ),
    Without<Interpolated>,
>;

type ReadInterpolatedForSep<'w, 's> =
    Query<'w, 's, (&'static Position, &'static Health), (With<Shooter>, With<Interpolated>)>;

type WritePositions<'w, 's> =
    Query<'w, 's, &'static mut Position, (With<Shooter>, Without<Interpolated>)>;
type SeparationRead<'w, 's> = (
    MoveAndSlide<'w, 's>,
    ReadSimulatedForSep<'w, 's>,
    ReadInterpolatedForSep<'w, 's>,
);

/// Push overlapping players apart horizontally (when their heights overlap), depenetrating against
/// arena geometry so no player is pushed into a wall. Mirrors `shootout::movement::separate_gunners`:
/// the host pushes simulated pairs apart equally in deterministic owner order, while a joiner only
/// pushes its own predicted body out of interpolated opponents.
fn separate_shooters(mut params: ParamSet<(SeparationRead, WritePositions)>) {
    let arena_filter = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
    let depen_config = (&MoveAndSlideConfig::default()).into();

    let resolved: Vec<(Entity, Vec3)> = {
        let (move_and_slide, simulated, interpolated) = params.p0();
        let mut players: Vec<(PeerId, Entity, Vec3, Collider)> = simulated
            .iter()
            .filter(|(_, _, _, health, _)| health.is_alive())
            .map(|(entity, shooter, pos, _, collider)| {
                (shooter.owner, entity, pos.0, collider.clone())
            })
            .collect();
        players.sort_by_key(|(owner, _, _, _)| *owner);
        let others: Vec<Vec3> = interpolated
            .iter()
            .filter(|(_, health)| health.is_alive())
            .map(|(pos, _)| pos.0)
            .collect();

        if players.len() < 2 && others.is_empty() {
            return;
        }

        let mut changed = false;
        for _ in 0..SEPARATION_PASSES {
            for i in 0..players.len() {
                for j in (i + 1)..players.len() {
                    let (a_pos, b_pos) = (players[i].2, players[j].2);
                    if let Some((next_a, next_b)) = separate_horizontal_pair(a_pos, b_pos) {
                        let corr_a = move_and_slide.depenetrate(
                            &players[i].3,
                            next_a,
                            Quat::IDENTITY,
                            &depen_config,
                            &arena_filter,
                        );
                        let corr_b = move_and_slide.depenetrate(
                            &players[j].3,
                            next_b,
                            Quat::IDENTITY,
                            &depen_config,
                            &arena_filter,
                        );
                        players[i].2 = next_a + corr_a;
                        players[j].2 = next_b + corr_b;
                        changed = true;
                    }
                }
            }
            if !others.is_empty() {
                for (_, _, pos, collider) in &mut players {
                    for &other in &others {
                        if let Some(pushed) = push_out_horizontal(*pos, other) {
                            let corr = move_and_slide.depenetrate(
                                collider,
                                pushed,
                                Quat::IDENTITY,
                                &depen_config,
                                &arena_filter,
                            );
                            *pos = pushed + corr;
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            return;
        }
        players
            .into_iter()
            .map(|(_, entity, pos, _)| (entity, pos))
            .collect()
    };

    let mut positions = params.p1();
    for (entity, next_pos) in resolved {
        if let Ok(mut pos) = positions.get_mut(entity) {
            pos.set_if_neq(Position(next_pos));
        }
    }
}

fn heights_overlap(a: Vec3, b: Vec3) -> bool {
    (a.y - b.y).abs() < PLAYER_HEIGHT
}

/// If two capsules at `a` and `b` overlap in both height and XZ, return their horizontally pushed
/// positions (half the push each).
fn separate_horizontal_pair(a: Vec3, b: Vec3) -> Option<(Vec3, Vec3)> {
    if !heights_overlap(a, b) {
        return None;
    }
    let gap = Vec2::new(b.x - a.x, b.z - a.z);
    let min_dist = 2.0 * PLAYER_RADIUS;
    let dist = gap.length();
    if dist >= min_dist {
        return None;
    }
    let dir = gap.try_normalize().unwrap_or(Vec2::X);
    let half = dir * ((min_dist - dist) * 0.5);
    Some((
        Vec3::new(a.x - half.x, a.y, a.z - half.y),
        Vec3::new(b.x + half.x, b.y, b.z + half.y),
    ))
}

/// Push `position` horizontally out of `other` if their capsules overlap.
fn push_out_horizontal(position: Vec3, other: Vec3) -> Option<Vec3> {
    if !heights_overlap(position, other) {
        return None;
    }
    let gap = Vec2::new(position.x - other.x, position.z - other.z);
    let min_dist = 2.0 * PLAYER_RADIUS;
    let dist = gap.length();
    if dist >= min_dist {
        return None;
    }
    let dir = gap.try_normalize().unwrap_or(Vec2::X);
    let pushed = Vec2::new(other.x, other.z) + dir * min_dist;
    Some(Vec3::new(pushed.x, position.y, pushed.y))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    use std::time::Duration;

    use avian3d::prelude::*;
    use bevy::ecs::system::SystemState;
    use bevy::prelude::*;

    use super::{step_player, wish_velocity};
    use crate::arena::{ArenaLayout, BRIDGE, COURTYARD, PYRAMID, spawn_layout_colliders};
    use crate::body::{ShooterState, body_center_from_feet, player_collider};
    use crate::config::{ARENA_HALF_X, PLAYER_HEIGHT, PLAYER_RADIUS, WALK_SPEED};
    use crate::shooter_input::ShooterInput;
    use smocka_shared::network::NetworkPlugin;
    use smocka_shared::physics::PhysicsPlugin;

    const DT: Duration = Duration::from_nanos(7_812_500); // 128 Hz

    fn arena_app() -> App {
        app_with(&COURTYARD)
    }

    fn app_with(layout: &ArenaLayout) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        spawn_layout_colliders(&mut app.world_mut().commands(), layout);
        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);
        app
    }

    fn simulate(
        app: &mut App,
        mut pos: Vec3,
        mut vel: Vec3,
        mut state: ShooterState,
        input: ShooterInput,
        ticks: usize,
    ) -> (Vec3, Vec3, ShooterState) {
        let collider = player_collider();
        let mut sys = SystemState::<MoveAndSlide>::new(app.world_mut());
        let move_and_slide = sys.get(app.world()).unwrap();
        for _ in 0..ticks {
            let (p, _, v, s) = step_player(&move_and_slide, &collider, pos, vel, state, input, DT);
            pos = p;
            vel = v;
            state = s;
        }
        (pos, vel, state)
    }

    #[test]
    fn diagonal_walking_is_no_faster_than_straight() {
        let straight = wish_velocity(
            ShooterInput::from_actions(true, false, false, false, 0.0, 0.0, false, false),
            0.0,
        );
        let diagonal = wish_velocity(
            ShooterInput::from_actions(true, false, false, true, 0.0, 0.0, false, false),
            0.0,
        );
        assert!((straight.length() - WALK_SPEED).abs() < 1e-4);
        assert!((diagonal.length() - WALK_SPEED).abs() < 1e-4);
    }

    #[test]
    fn walking_diagonally_into_a_wall_slides_along_it() {
        let mut app = arena_app();
        // Start right next to the east outer wall (+X = 16.0), facing NE (yaw = -pi/4).
        let start = body_center_from_feet(Vec3::new(ARENA_HALF_X - 0.6, 0.0, 0.0));
        let state = ShooterState {
            yaw: -FRAC_PI_4,
            pitch: 0.0,
            grounded: true,
            life: 0,
        };
        let input =
            ShooterInput::from_actions(true, false, false, false, state.yaw, 0.0, false, false);
        let (pos, _, end_state) = simulate(&mut app, start, Vec3::ZERO, state, input, 64);

        assert!(
            pos.x <= ARENA_HALF_X - PLAYER_RADIUS + 0.05,
            "stopped by east wall: x = {}",
            pos.x
        );
        assert!(pos.z < -2.0, "slid north along the wall: z = {}", pos.z);
        assert!(end_state.grounded);
    }

    #[test]
    fn walking_up_a_ramp_climbs_onto_the_raised_platform() {
        let mut app = arena_app();
        // East ramp starts at x = 10.0, climbs to y = 2.0 at x = 15.0 (platform x in 15..21).
        // Facing +X is yaw = -pi/2.
        let yaw = -FRAC_PI_2;
        let start = body_center_from_feet(Vec3::new(9.0, 0.0, 0.0));
        let state = ShooterState {
            yaw,
            pitch: 0.0,
            grounded: true,
            life: 0,
        };
        let input = ShooterInput::from_actions(true, false, false, false, yaw, 0.0, false, false);
        // 1.1 seconds at 7.5 m/s carries the player cleanly up the 5.0 m ramp onto the platform.
        let (pos, _, end_state) = simulate(&mut app, start, Vec3::ZERO, state, input, 140);

        assert!(pos.x > 15.0, "reached east platform: x = {}", pos.x);
        let expected_y = 2.0 + PLAYER_HEIGHT * 0.5;
        assert!(
            (pos.y - expected_y).abs() < 0.08,
            "standing on top of platform: y = {} (expected ~{expected_y})",
            pos.y
        );
        assert!(end_state.grounded);
    }

    /// Walk `forward` from `feet` for `ticks`, returning the feet's position at the end.
    fn walk(app: &mut App, feet: Vec3, yaw: f32, jump: bool, ticks: usize) -> Vec3 {
        let state = ShooterState {
            yaw,
            pitch: 0.0,
            grounded: true,
            life: 0,
        };
        let input = ShooterInput::from_actions(true, false, false, false, yaw, 0.0, jump, false);
        let start = body_center_from_feet(feet);
        let (pos, _, _) = simulate(app, start, Vec3::ZERO, state, input, ticks);
        pos - Vec3::Y * PLAYER_HEIGHT * 0.5
    }

    #[test]
    fn the_bridge_can_be_walked_over_and_under() {
        let mut app = app_with(&BRIDGE);
        // Facing +X, up the west ramp (-16..-9) and out onto the deck (-9..9).
        let over = walk(&mut app, Vec3::new(-17.0, 0.0, 0.0), -FRAC_PI_2, false, 220);
        assert!(over.x > -7.0, "reached the deck: {over}");
        assert!((over.y - 2.4).abs() < 0.08, "on top of the deck: {over}");

        // Facing -Z, through the centre arch between the two piers (x = ±4.0), then jumping under
        // the deck, which only bumps a head.
        for (from, jump) in [(4.0, false), (1.0, true)] {
            let under = walk(&mut app, Vec3::new(0.0, 0.0, from), 0.0, jump, 128);
            assert!(under.z < -2.0, "came out the other side: {under}");
            assert!(under.y < 1.5, "never went through the deck: {under}");
        }
    }

    #[test]
    fn the_pyramids_ramps_lead_from_the_floor_to_the_top() {
        let mut app = app_with(&PYRAMID);
        // Facing +Z up the north ramp (z = -11..-7), then +X up the upper west ramp (x = -9..-5).
        let step = walk(&mut app, Vec3::new(-3.0, 0.0, -12.0), PI, false, 110);
        assert!((step.y - 1.2).abs() < 0.08, "on the lower step: {step}");
        let top = walk(&mut app, Vec3::new(-9.5, 1.2, 0.0), -FRAC_PI_2, false, 110);
        assert!((top.y - 2.4).abs() < 0.08, "on the top step: {top}");
    }

    #[test]
    fn landing_on_a_platform_stops_the_fall_and_mid_air_jump_is_ignored() {
        let mut app = arena_app();
        // Drop from 2 m above the east platform (top at y = 2.0, x in 15..21).
        let start = body_center_from_feet(Vec3::new(18.0, 4.0, 0.0));
        let airborne = ShooterState {
            yaw: 0.0,
            pitch: 0.0,
            grounded: false,
            life: 0,
        };
        // Holding jump while airborne must NOT grant an upward boost.
        let jump_held =
            ShooterInput::from_actions(false, false, false, false, 0.0, 0.0, true, false);
        let (mid_pos, mid_vel, mid_state) =
            simulate(&mut app, start, Vec3::ZERO, airborne, jump_held, 10);
        assert!(mid_vel.y < 0.0, "still falling: vy = {}", mid_vel.y);
        assert!(mid_pos.y < start.y);
        assert!(!mid_state.grounded);

        // Let the fall finish without jump held: must land cleanly on the platform top (y = 2.0).
        let idle = ShooterInput::default();
        let (land_pos, land_vel, land_state) =
            simulate(&mut app, mid_pos, mid_vel, mid_state, idle, 128);
        let expected_y = 2.0 + PLAYER_HEIGHT * 0.5;
        assert!(
            (land_pos.y - expected_y).abs() < 0.08,
            "landed on platform: y = {} (expected ~{expected_y})",
            land_pos.y
        );
        assert!(land_state.grounded);
        assert!(land_vel.y.abs() < 1e-4);
    }

    #[test]
    fn ground_movement_accelerates_smoothly_and_brakes_faster() {
        let mut app = arena_app();
        let start = body_center_from_feet(Vec3::new(0.0, 0.0, 6.0));
        let state = ShooterState {
            yaw: 0.0,
            pitch: 0.0,
            grounded: true,
            life: 0,
        };
        let forward = ShooterInput::from_actions(true, false, false, false, 0.0, 0.0, false, false);

        // After ~75 ms (half of the 150 ms ramp), still ramping up and below full speed.
        let (mid_pos, mid_vel, mid_state) =
            simulate(&mut app, start, Vec3::ZERO, state, forward, 10);
        let mid_speed = mid_vel.xz().length();
        assert!(
            mid_speed > 2.0 && mid_speed < WALK_SPEED - 1.0,
            "mid-ramp speed = {mid_speed}"
        );

        // By ~160 ms total (21 ticks), reaches full WALK_SPEED without overshooting.
        let (full_pos, full_vel, full_state) =
            simulate(&mut app, mid_pos, mid_vel, mid_state, forward, 11);
        assert!(
            (full_vel.xz().length() - WALK_SPEED).abs() < 1e-3,
            "full speed = {}",
            full_vel.xz().length()
        );

        // Releasing movement brakes to a dead stop within ~110 ms (14 ticks).
        let (_, stopped_vel, _) = simulate(
            &mut app,
            full_pos,
            full_vel,
            full_state,
            ShooterInput::default(),
            14,
        );
        assert_eq!(stopped_vel.xz(), Vec2::ZERO);
    }

    #[test]
    fn air_steering_changes_velocity_more_gradually_than_ground() {
        let mut app = arena_app();
        let start = body_center_from_feet(Vec3::new(0.0, 3.0, 6.0));
        let airborne = ShooterState {
            yaw: 0.0,
            pitch: 0.0,
            grounded: false,
            life: 0,
        };
        let forward = ShooterInput::from_actions(true, false, false, false, 0.0, 0.0, false, false);
        let (_, air_vel, _) = simulate(&mut app, start, Vec3::ZERO, airborne, forward, 10);
        let grounded = ShooterState {
            grounded: true,
            ..airborne
        };
        let (_, ground_vel, _) = simulate(
            &mut app,
            body_center_from_feet(Vec3::new(0.0, 0.0, 6.0)),
            Vec3::ZERO,
            grounded,
            forward,
            10,
        );
        assert!(
            air_vel.xz().length() < ground_vel.xz().length(),
            "air={} should be less than ground={}",
            air_vel.xz().length(),
            ground_vel.xz().length()
        );
    }
}
