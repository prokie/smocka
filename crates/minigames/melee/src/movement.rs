//! Walking, jumping, knockback, gravity, wall/ramp sliding via Avian3d's [`MoveAndSlide`], and
//! fighter-to-fighter separation.

use std::time::Duration;

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::arena::MeleeLayer;
use super::body::{CombatState, Fighter, FighterState, Gear, Health, SwingPhase};
use super::combat::ticks_for;
use super::config::{
    AIR_ACCELERATION, GRAVITY, GROUND_ACCELERATION, GROUND_BRAKING, GROUND_PROBE_DISTANCE,
    JUMP_SPEED, JUMP_STAMINA_COST, KNOCKBACK_DECAY, MAX_SLOPE_ANGLE, PLAYER_HEIGHT, PLAYER_RADIUS,
    RAMP_SNAP_DISTANCE, STAGGER_MOVE_SHARE, STAMINA_REGEN_DELAY_SECS, SWING_ACTIVE_MOVE_SHARE,
    SWING_RECOVERY_MOVE_SHARE, SWING_WINDUP_MOVE_SHARE, WALK_SPEED,
};
use super::melee_input::MeleeInput;
use super::{MeleeSystems, PHASE};
use smocka_shared::minigames::kinematic_3d::{
    DEFAULT_LANDING_PROBE_DISTANCE, KinematicConfig, horizontal_wish_velocity, separate_capsules,
    step_kinematic_body,
};
use smocka_shared::minigames::util::approach_velocity;

const KINEMATIC_CONFIG: KinematicConfig = KinematicConfig {
    gravity: GRAVITY,
    max_slope_angle: MAX_SLOPE_ANGLE,
    ground_probe_distance: GROUND_PROBE_DISTANCE,
    landing_probe_distance: DEFAULT_LANDING_PROBE_DISTANCE,
    ramp_snap_distance: RAMP_SNAP_DISTANCE,
};

/// Walks, jumps, applies knockback and separates alive fighters each fixed tick.
pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (move_fighters, separate_fighters)
                .chain()
                .in_set(MeleeSystems::Move)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Horizontal wish velocity on XZ for `input` relative to `yaw` and movement `speed_scale`.
pub fn wish_velocity(input: MeleeInput, yaw: f32, speed_scale: f32) -> Vec3 {
    horizontal_wish_velocity(input.move_x, input.move_z, yaw, WALK_SPEED * speed_scale)
}

fn speed_multiplier(gear: Gear, combat: CombatState, tick: Tick, dt: f32) -> f32 {
    let mut mult = gear.speed_mult * combat.slow_multiplier(tick);
    if combat.is_staggered(tick) {
        mult *= STAGGER_MOVE_SHARE;
    } else if combat.blocking {
        mult *= gear.shield.map_or(0.80, |s| s.block_move_share());
    } else if let Some(phase) = combat.swing_phase(tick, dt) {
        mult *= match phase {
            SwingPhase::Windup(_) => SWING_WINDUP_MOVE_SHARE,
            SwingPhase::Active(_) => SWING_ACTIVE_MOVE_SHARE,
            SwingPhase::Recovery(_) => SWING_RECOVERY_MOVE_SHARE,
        };
    }
    mult
}

#[allow(clippy::too_many_arguments)]
fn step_fighter(
    move_and_slide: &MoveAndSlide,
    collider: &Collider,
    position: Vec3,
    velocity: Vec3,
    state: FighterState,
    input: MeleeInput,
    speed_scale: f32,
    lunge: Vec3,
    can_jump: bool,
    delta: Duration,
) -> (Vec3, Quat, Vec3, FighterState, bool) {
    let dt = delta.as_secs_f32();
    let yaw = input.yaw_angle().unwrap_or(state.yaw);
    let pitch = input.pitch_angle().unwrap_or(state.pitch);
    let rotation = Quat::from_rotation_y(yaw);

    let arena_filter = SpatialQueryFilter::from_mask(MeleeLayer::Arena);

    let launched_up = state.knockback.y > 0.5;
    let jumping = !launched_up && state.grounded && input.jump && can_jump;
    let will_be_airborne = launched_up || jumping || !state.grounded;

    // Horizontal knockback decays slower while airborne so wizard blasts send fighters soaring.
    let kb_decay = if will_be_airborne {
        KNOCKBACK_DECAY * 0.35
    } else {
        KNOCKBACK_DECAY
    };
    let knockback = state.knockback.with_y(0.0) * (-kb_decay * dt).exp();
    let wish = wish_velocity(input, yaw, speed_scale).xz();
    let (accel, brake) = if state.grounded {
        (GROUND_ACCELERATION, GROUND_BRAKING)
    } else {
        (AIR_ACCELERATION, AIR_ACCELERATION)
    };
    let walk_vel = approach_velocity(state.walk_velocity, wish, accel, brake, dt);
    let extra_horiz = lunge.xz() + state.knockback.xz();
    let vertical_speed = if launched_up {
        velocity.y.max(state.knockback.y)
    } else if jumping {
        JUMP_SPEED
    } else if state.grounded {
        0.0
    } else {
        velocity.y
    };

    let stepped = step_kinematic_body(
        move_and_slide,
        collider,
        &arena_filter,
        KINEMATIC_CONFIG,
        position,
        walk_vel,
        extra_horiz,
        vertical_speed,
        state.grounded && !jumping && !launched_up,
        delta,
    );

    let final_horiz = stepped.walk_vel + extra_horiz;
    let next_state = FighterState {
        yaw,
        pitch,
        grounded: stepped.grounded,
        walk_velocity: stepped.walk_vel,
        knockback: if knockback.length_squared() < 1e-4 {
            Vec3::ZERO
        } else {
            knockback
        },
        life: state.life,
    };
    (
        stepped.position,
        rotation,
        Vec3::new(final_horiz.x, stepped.vertical_speed, final_horiz.y),
        next_state,
        jumping,
    )
}

type ReadFighter<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Collider,
        &'static Position,
        &'static LinearVelocity,
        &'static FighterState,
        &'static Gear,
        &'static CombatState,
        &'static Health,
        Option<&'static ActionState<MeleeInput>>,
    ),
    (With<Fighter>, Without<Interpolated>),
>;

type WriteFighter<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Position,
        &'static mut Rotation,
        &'static mut LinearVelocity,
        &'static mut FighterState,
        &'static mut CombatState,
    ),
    (With<Fighter>, Without<Interpolated>),
>;

/// Uses a [`ParamSet`] so Avian's [`MoveAndSlide`] (which reads `&Position` and `&Rotation`) does
/// not conflict with writing `&mut Position` / `&mut Rotation`.
fn move_fighters(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut params: ParamSet<((MoveAndSlide, ReadFighter), WriteFighter)>,
) {
    let delta = time.delta();
    let dt = delta.as_secs_f32();
    let tick = timeline.tick();

    let updates: Vec<(Entity, Vec3, Quat, Vec3, FighterState, bool)> = {
        let (move_and_slide, fighters) = params.p0();
        let mut results = Vec::new();
        for (entity, collider, pos, vel, state, gear, combat, health, action) in &fighters {
            if !health.is_alive() {
                continue;
            }
            let input = action.map(|a| a.0).unwrap_or_default();
            let scale = speed_multiplier(*gear, *combat, tick, dt);
            let yaw = input.yaw_angle().unwrap_or(state.yaw);
            let lunge = if !combat.is_staggered(tick)
                && let Some(SwingPhase::Active(t)) = combat.swing_phase(tick, dt)
            {
                let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                forward * (combat.swing_weapon.stats().lunge_speed * (1.0 - t))
            } else {
                Vec3::ZERO
            };
            let can_jump = !combat.is_staggered(tick) && combat.has_stamina_for(JUMP_STAMINA_COST);
            let (next_pos, next_rot, next_vel, next_state, jumped) = step_fighter(
                &move_and_slide,
                collider,
                pos.0,
                vel.0,
                *state,
                input,
                scale,
                lunge,
                can_jump,
                delta,
            );
            results.push((entity, next_pos, next_rot, next_vel, next_state, jumped));
        }
        results
    };

    let mut writers = params.p1();
    let delay_ticks = ticks_for(STAMINA_REGEN_DELAY_SECS, dt);
    for (entity, next_pos, next_rot, next_vel, next_state, jumped) in updates {
        if let Ok((mut pos, mut rot, mut vel, mut state, mut combat)) = writers.get_mut(entity) {
            pos.set_if_neq(Position(next_pos));
            rot.set_if_neq(Rotation(next_rot));
            vel.set_if_neq(LinearVelocity(next_vel));
            state.set_if_neq(next_state);
            if jumped {
                combat.spend_stamina(JUMP_STAMINA_COST, tick, delay_ticks);
            }
        }
    }
}

type ReadSimulatedForSep<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Fighter,
        &'static Position,
        &'static Health,
        &'static Collider,
    ),
    Without<Interpolated>,
>;

type ReadInterpolatedForSep<'w, 's> =
    Query<'w, 's, (&'static Position, &'static Health), (With<Fighter>, With<Interpolated>)>;

type WritePositions<'w, 's> =
    Query<'w, 's, &'static mut Position, (With<Fighter>, Without<Interpolated>)>;
type SeparationRead<'w, 's> = (
    MoveAndSlide<'w, 's>,
    ReadSimulatedForSep<'w, 's>,
    ReadInterpolatedForSep<'w, 's>,
);

/// Push overlapping alive fighters apart horizontally (when their heights overlap), depenetrating
/// against arena geometry so no fighter is pushed into a wall or pillar. Simulated pairs push
/// apart equally in deterministic owner order; joiners only push their predicted body out of
/// interpolated opponents.
fn separate_fighters(mut params: ParamSet<(SeparationRead, WritePositions)>) {
    let arena_filter = SpatialQueryFilter::from_mask(MeleeLayer::Arena);

    let resolved: Vec<(Entity, Vec3)> = {
        let (move_and_slide, simulated, interpolated) = params.p0();
        let mut players: Vec<(PeerId, Entity, Vec3, Collider)> = simulated
            .iter()
            .filter(|(_, _, _, health, _)| health.is_alive())
            .map(|(entity, fighter, pos, _, collider)| {
                (fighter.owner, entity, pos.0, collider.clone())
            })
            .collect();
        let others: Vec<Vec3> = interpolated
            .iter()
            .filter(|(_, health)| health.is_alive())
            .map(|(pos, _)| pos.0)
            .collect();

        if !separate_capsules(
            &move_and_slide,
            &mut players,
            &others,
            PLAYER_RADIUS,
            PLAYER_HEIGHT,
            &arena_filter,
        ) {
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use avian3d::prelude::*;
    use bevy::ecs::system::SystemState;
    use bevy::prelude::*;

    use super::step_fighter;
    use crate::arena::{COLOSSEUM, MeleeLayer};
    use crate::body::{FighterState, body_center_from_feet, fighter_collider};
    use crate::config::WALK_SPEED;
    use crate::melee_input::MeleeInput;
    use smocka_shared::controls::AnalogAxis;
    use smocka_shared::network::NetworkPlugin;
    use smocka_shared::physics::PhysicsPlugin;

    const DT: Duration = Duration::from_nanos(7_812_500); // 128 Hz

    fn arena_app() -> App {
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
        let layers = CollisionLayers::new(MeleeLayer::Arena, LayerMask::ALL);
        for block in COLOSSEUM.blocks() {
            let size = block.size();
            app.world_mut().spawn((
                RigidBody::Static,
                Collider::cuboid(size.x, size.y, size.z),
                layers,
                Position(block.center()),
                Transform::from_translation(block.center()),
            ));
        }
        for &ramp in COLOSSEUM.ramps {
            app.world_mut().spawn((
                RigidBody::Static,
                ramp.collider(),
                layers,
                Position(ramp.center()),
                Transform::from_translation(ramp.center()),
            ));
        }
        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);
        app
    }

    fn simulate(
        app: &mut App,
        mut pos: Vec3,
        mut vel: Vec3,
        mut state: FighterState,
        input: MeleeInput,
        ticks: usize,
    ) -> (Vec3, Vec3, FighterState) {
        let collider = fighter_collider();
        let mut sys = SystemState::<MoveAndSlide>::new(app.world_mut());
        let move_and_slide = sys.get(app.world()).unwrap();
        for _ in 0..ticks {
            let (p, _, v, s, _) = step_fighter(
                &move_and_slide,
                &collider,
                pos,
                vel,
                state,
                input,
                1.0,
                Vec3::ZERO,
                true,
                DT,
            );
            pos = p;
            vel = v;
            state = s;
        }
        (pos, vel, state)
    }

    #[test]
    fn ground_movement_accelerates_smoothly_and_brakes_faster() {
        let mut app = arena_app();
        let start = body_center_from_feet(Vec3::new(0.0, 0.0, 6.0));
        let state = FighterState {
            yaw: 0.0,
            ..FighterState::facing_center(Vec3::new(0.0, 0.0, 6.0))
        };
        let forward = MeleeInput {
            move_z: AnalogAxis::FULL,
            ..default()
        };

        // Halfway through the ~150 ms ramp, still building speed.
        let (mid_pos, mid_vel, mid_state) =
            simulate(&mut app, start, Vec3::ZERO, state, forward, 10);
        let mid_speed = mid_vel.xz().length();
        assert!(
            mid_speed > 1.5 && mid_speed < WALK_SPEED - 0.8,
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

        // Releasing movement brakes to a full stop within ~110 ms (14 ticks).
        let (_, stopped_vel, stopped_state) = simulate(
            &mut app,
            full_pos,
            full_vel,
            full_state,
            MeleeInput::default(),
            14,
        );
        assert_eq!(stopped_vel.xz(), Vec2::ZERO);
        assert_eq!(stopped_state.walk_velocity, Vec2::ZERO);
    }

    #[test]
    fn knockback_does_not_leak_into_walk_velocity() {
        let mut app = arena_app();
        let start = body_center_from_feet(Vec3::new(0.0, 0.0, 6.0));
        let state = FighterState {
            yaw: 0.0,
            knockback: Vec3::new(6.0, 0.0, 0.0),
            ..FighterState::facing_center(Vec3::new(0.0, 0.0, 6.0))
        };

        let (_, _, after) = simulate(
            &mut app,
            start,
            Vec3::ZERO,
            state,
            MeleeInput::default(),
            64,
        );
        assert_eq!(after.walk_velocity, Vec2::ZERO);
        assert!(after.knockback.length() < 0.05);
    }

    #[test]
    fn falling_fighter_does_not_ground_in_mid_air_and_lands_on_uphill_ramp() {
        let mut app = arena_app();
        // 18 cm above flat floor: inside old 25 cm GROUND_PROBE_DISTANCE, outside 2 cm landing probe.
        let airborne_start = body_center_from_feet(Vec3::new(0.0, 0.18, 6.0));
        let airborne = FighterState {
            yaw: 0.0,
            grounded: false,
            ..FighterState::facing_center(Vec3::new(0.0, 0.18, 6.0))
        };
        let (pos, vel, state) = simulate(
            &mut app,
            airborne_start,
            Vec3::new(0.0, -1.0, 0.0),
            airborne,
            MeleeInput::default(),
            1,
        );
        assert!(
            !state.grounded,
            "fighter 18 cm above floor must stay airborne, got y={}",
            pos.y
        );
        assert!(vel.y < 0.0);

        // Colosseum ramp at x in [-15.5, -12.5], z in [-8.0, -5.0], rising from y=0 to y=1.2 along +Z.
        // Drop onto the middle of the ramp (z=-6.5 -> slope y=0.6) while moving uphill (+Z, yaw=PI).
        let ramp_drop_feet = Vec3::new(-14.0, 0.68, -6.5);
        let uphill_state = FighterState {
            yaw: std::f32::consts::PI,
            grounded: false,
            walk_velocity: Vec2::new(0.0, WALK_SPEED),
            ..FighterState::facing_center(ramp_drop_feet)
        };
        let forward = MeleeInput {
            move_z: AnalogAxis::FULL,
            ..default()
        };
        let (mut p, mut v, mut s) = (
            body_center_from_feet(ramp_drop_feet),
            Vec3::new(0.0, -3.5, WALK_SPEED),
            uphill_state,
        );
        let mut landed = false;
        for _ in 0..8 {
            let (np, nv, ns) = simulate(&mut app, p, v, s, forward, 1);
            p = np;
            v = nv;
            s = ns;
            if s.grounded {
                landed = true;
                break;
            }
        }
        assert!(
            landed,
            "falling fighter moving uphill onto a ramp must land cleanly on contact"
        );
    }
}
