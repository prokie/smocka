//! Walking and jumping about the keep, climbing back up its wall, and being thrown.

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::KeepSystems;
use super::body::{Deeds, Hero, HeroState, Vitals, body_center};
use super::config::{
    AIR_ACCELERATION, ATTACK_MOVE_SHARE, CLIMB_PUSH, CLIMB_SPEED, GRAVITY, GROUND_ACCELERATION,
    GROUND_BRAKING, GROUND_PROBE_DISTANCE, JUMP_SPEED, KNOCKBACK_DECAY, LADDER_PULL,
    MAX_SLOPE_ANGLE, RAMP_SNAP_DISTANCE, WALK_SPEED,
};
use super::fortress::{KeepLayer, ladder_in_reach};
use super::keep_input::KeepInput;
use smocka_shared::minigames::kinematic_3d::{
    DEFAULT_LANDING_PROBE_DISTANCE, KinematicConfig, horizontal_wish_velocity, step_kinematic_body,
};
use smocka_shared::minigames::util::approach_velocity;
use smocka_shared::network::Simulated;

const KINEMATICS: KinematicConfig = KinematicConfig {
    gravity: GRAVITY,
    max_slope_angle: MAX_SLOPE_ANGLE,
    ground_probe_distance: GROUND_PROBE_DISTANCE,
    landing_probe_distance: DEFAULT_LANDING_PROBE_DISTANCE,
    ramp_snap_distance: RAMP_SNAP_DISTANCE,
};

pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedUpdate, move_heroes.in_set(KeepSystems::Move));
    }
}

type Reads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Hero,
        &'static Collider,
        &'static Position,
        &'static LinearVelocity,
        &'static HeroState,
        &'static Deeds,
        &'static Vitals,
        Option<&'static ActionState<KeepInput>>,
    ),
    Simulated,
>;

type Writes<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Position,
        &'static mut Rotation,
        &'static mut LinearVelocity,
        &'static mut HeroState,
    ),
    (With<Hero>, Simulated),
>;

/// The [`ParamSet`] is there because [`MoveAndSlide`] reads every body's position.
fn move_heroes(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut params: ParamSet<((MoveAndSlide, Reads), Writes)>,
) {
    let (delta, tick) = (time.delta(), timeline.tick());
    let dt = delta.as_secs_f32();
    let filter = SpatialQueryFilter::from_mask(KeepLayer::Keep);

    let moved: Vec<(Entity, Vec3, Vec3, HeroState)> = {
        let (slide, heroes) = params.p0();
        heroes
            .iter()
            .map(
                |(entity, hero, collider, position, velocity, state, deeds, vitals, action)| {
                    // Someone knocked out lies there, but still falls and slides to a stop.
                    let input = action.filter(|_| vitals.is_up()).map_or(
                        KeepInput {
                            yaw: state.yaw,
                            pitch: state.pitch,
                            ..default()
                        },
                        |a| a.0,
                    );
                    let (yaw, pitch) = input.look(*state);
                    let stats = hero.kind.stats();
                    let attacking = !deeds.can_attack(hero.kind, tick, dt);
                    let share = if attacking || input.help {
                        ATTACK_MOVE_SHARE
                    } else {
                        1.0
                    };
                    let speed = WALK_SPEED * stats.speed * share;
                    let mut wish =
                        horizontal_wish_velocity(input.move_x, input.move_z, yaw, speed).xz();

                    let thrown = state.knockback.y > 0.5;
                    // The ladders are on the outside of the wall, so inwards is up.
                    let feet = position.0 - body_center(Vec3::ZERO);
                    let ladder =
                        ladder_in_reach(feet).filter(|_| !thrown && wish.y > CLIMB_PUSH * speed);
                    let climbs = ladder.is_some();
                    if let Some(ladder) = ladder {
                        // They hold on to it, however askew they push.
                        wish.x = (ladder.x - feet.x) * LADDER_PULL;
                    }
                    let jumps = state.grounded && input.jump && !thrown && !climbs;
                    // On a ladder as well, or whoever runs at it from the side slips off.
                    let (faster, slower) = if state.grounded || climbs {
                        (GROUND_ACCELERATION, GROUND_BRAKING)
                    } else {
                        (AIR_ACCELERATION, AIR_ACCELERATION)
                    };
                    let walk = approach_velocity(state.walk_velocity, wish, faster, slower, dt);
                    let vertical = if thrown {
                        velocity.y.max(state.knockback.y)
                    } else if climbs {
                        // The step takes this tick's fall off again.
                        CLIMB_SPEED + GRAVITY * dt
                    } else if jumps {
                        JUMP_SPEED
                    } else if state.grounded {
                        0.0
                    } else {
                        velocity.y
                    };
                    let push = state.knockback.xz();
                    let step = step_kinematic_body(
                        &slide,
                        collider,
                        &filter,
                        KINEMATICS,
                        position.0,
                        walk,
                        push,
                        vertical,
                        state.grounded && !jumps && !thrown && !climbs,
                        delta,
                    );
                    let knockback = state.knockback.with_y(0.0) * (-KNOCKBACK_DECAY * dt).exp();
                    let horizontal = step.walk_vel + push;
                    let next = HeroState {
                        yaw,
                        pitch,
                        grounded: step.grounded,
                        walk_velocity: step.walk_vel,
                        knockback: if knockback.length_squared() < 1e-3 {
                            Vec3::ZERO
                        } else {
                            knockback
                        },
                        life: state.life,
                    };
                    let velocity = Vec3::new(horizontal.x, step.vertical_speed, horizontal.y);
                    (entity, step.position, velocity, next)
                },
            )
            .collect()
    };

    let mut heroes = params.p1();
    for (entity, to, speed, next) in moved {
        if let Ok((mut position, mut rotation, mut velocity, mut state)) = heroes.get_mut(entity) {
            position.set_if_neq(Position(to));
            rotation.set_if_neq(Rotation(Quat::from_rotation_y(next.yaw)));
            velocity.set_if_neq(LinearVelocity(speed));
            state.set_if_neq(next);
        }
    }
}
