//! Short-lived 3D effects for Sumo: full 3D rammers tumbling off the edge on ring-outs, bump
//! impact flash puffs and hot spark shards, clay dust puffs when dashing or sliding, and camera
//! shake. All local to each peer.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::{
    CAMERA_EYE, CAR_WIDTH_3D, SumoCarAssets, WORLD_SCALE, camera_at_rest, car_rotation,
    spawn_rammer_meshes, to_world,
};
use crate::camera::GameplayCamera;
use crate::minigames::sumo::PHASE;
use crate::minigames::sumo::bumps::SumoCarsBumped;
use crate::minigames::sumo::car::{SumoCar, SumoCarDashed, SumoCarEliminated, SumoCarState};
use crate::minigames::sumo::config::MAX_SPEED;
use crate::players::player_color;

const GRAVITY: f32 = 28.0;
const FALL_DURATION: f32 = 1.15;
const FALL_OUTWARD_SPEED: f32 = 3.2;
const FALL_UP_SPEED: f32 = 3.4;

const SPARK_MIN_IMPACT: f32 = 24.0;
const SPARK_FLASH_COLOR: Color = Color::srgba(1.0, 0.88, 0.42, 0.90);
const SPARK_SHARD_COLOR: Color = Color::srgb(1.0, 0.72, 0.22);
const SPARK_SHARD_LIFE: f32 = 0.42;
const SPARK_SHARD_SIZE: f32 = 0.095;

const DUST_COLOR: Color = Color::srgba(0.80, 0.70, 0.56, 0.72);
const DUST_MIN_SLIDE: f32 = 42.0;
const DUST_COOLDOWN_SECS: f32 = 0.06;
const DUST_DURATION: f32 = 0.36;

const SHAKE_REACH: f32 = 0.34;
const SHAKE_DECAY: f32 = 3.2;
const SHAKE_ON_RING_OUT: f32 = 0.70;
const SHAKE_MAX_ON_BUMP: f32 = 0.42;

/// How much the camera shakes, from 0 to 1.
#[derive(Resource, Debug, Default)]
pub(super) struct Shake(f32);

impl Shake {
    fn at_least(&mut self, amount: f32) {
        self.0 = self.0.max(amount);
    }
}

/// Shared low-poly meshes for sparks, puffs, and tumbling fragments.
#[derive(Resource)]
struct EffectMeshes {
    sphere: Handle<Mesh>,
    shard: Handle<Mesh>,
}

#[derive(Component)]
struct DustCooldown(Timer);

#[derive(Component)]
struct FallingCar {
    age: f32,
    velocity: Vec3,
    angular_velocity: Vec3,
}

#[derive(Component)]
struct Puff {
    age: f32,
    lasts: f32,
    radius: (f32, f32),
    velocity: Vec3,
    alpha: f32,
    material: Handle<StandardMaterial>,
}

#[derive(Component)]
struct Shard {
    age: f32,
    lasts: f32,
    velocity: Vec3,
    spin: Vec3,
}

/// Local-only 3D effects plugin added by [`SumoVisualsPlugin`](super::SumoVisualsPlugin).
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shake>();
        app.add_systems(OnEnter(PHASE), load_effect_meshes);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<EffectMeshes>();
            commands.insert_resource(Shake::default());
        });
        app.add_observer(attach_dust_cooldown);
        app.add_observer(spawn_falling_car);
        app.add_observer(spawn_bump_sparks);
        app.add_observer(spawn_dash_dust);
        app.add_systems(
            Update,
            (
                spawn_slide_dust,
                animate_falling_cars,
                animate_puffs,
                animate_shards,
                shake_camera,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn load_effect_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(EffectMeshes {
        sphere: meshes.add(Sphere::new(1.0).mesh().uv(16, 10)),
        shard: meshes.add(Cuboid::from_length(SPARK_SHARD_SIZE)),
    });
}

fn attach_dust_cooldown(trigger: On<Add<SumoCar>>, mut commands: Commands) {
    let mut timer = Timer::from_seconds(DUST_COOLDOWN_SECS, TimerMode::Once);
    timer.set_elapsed(timer.duration());
    commands.entity(trigger.entity).insert(DustCooldown(timer));
}

#[derive(bevy::ecs::system::SystemParam)]
struct Effects<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: Option<Res<'w, EffectMeshes>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
}

impl Effects<'_, '_> {
    fn puff(&mut self, at: Vec3, color: Color, radius: (f32, f32), velocity: Vec3, lasts: f32) {
        let Some(meshes) = &self.meshes else {
            return;
        };
        let material = self.materials.add(StandardMaterial {
            base_color: color,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        self.commands.spawn((
            Puff {
                age: 0.0,
                lasts,
                radius,
                velocity,
                alpha: color.alpha(),
                material: material.clone(),
            },
            Mesh3d(meshes.sphere.clone()),
            MeshMaterial3d(material),
            NotShadowCaster,
            Transform::from_translation(at).with_scale(Vec3::splat(radius.0)),
            DespawnOnExit(PHASE),
        ));
    }

    fn shards(
        &mut self,
        at: Vec3,
        color: Color,
        count: usize,
        speed_range: (f32, f32),
        up_range: (f32, f32),
        lasts: f32,
    ) {
        let Some(meshes) = &self.meshes else {
            return;
        };
        let material = self.materials.add(StandardMaterial {
            base_color: color,
            unlit: true,
            ..default()
        });
        let mut rng = rand::rng();
        for _ in 0..count {
            let out = Vec2::from_angle(rng.random_range(0.0..TAU))
                * rng.random_range(speed_range.0..speed_range.1);
            self.commands.spawn((
                Shard {
                    age: 0.0,
                    lasts,
                    velocity: Vec3::new(out.x, rng.random_range(up_range.0..up_range.1), out.y),
                    spin: Vec3::new(
                        rng.random_range(-9.0..9.0),
                        rng.random_range(-9.0..9.0),
                        rng.random_range(-9.0..9.0),
                    ),
                },
                Mesh3d(meshes.shard.clone()),
                MeshMaterial3d(material.clone()),
                NotShadowCaster,
                Transform::from_translation(at),
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn spawn_falling_car(
    trigger: On<SumoCarEliminated>,
    car_assets: Option<Res<SumoCarAssets>>,
    mut effects: Effects,
    mut shake: ResMut<Shake>,
) {
    let color = player_color(trigger.color);
    let origin = to_world(trigger.position, 0.0);
    let outward = Vec3::new(origin.x, 0.0, origin.z).normalize_or(Vec3::X);
    let mut rng = rand::rng();

    if let Some(assets) = car_assets {
        let rig = spawn_rammer_meshes(
            &mut effects.commands,
            &mut effects.materials,
            &assets,
            color,
            false,
        );
        effects
            .commands
            .spawn((
                FallingCar {
                    age: 0.0,
                    velocity: outward * FALL_OUTWARD_SPEED + Vec3::Y * FALL_UP_SPEED,
                    angular_velocity: Vec3::new(
                        rng.random_range(-5.5..5.5),
                        rng.random_range(-4.5..4.5),
                        if origin.x >= 0.0 { -5.0 } else { 5.0 },
                    ),
                },
                Transform::from_translation(origin).with_rotation(car_rotation(trigger.heading)),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ))
            .add_child(rig.pivot);
    }

    effects.puff(
        origin + Vec3::Y * 0.25,
        color.with_alpha(0.75),
        (0.28, 0.95),
        Vec3::Y * 0.6,
        0.35,
    );
    effects.shards(
        origin + Vec3::Y * 0.3,
        color,
        14,
        (1.6, 5.0),
        (2.8, 7.2),
        0.78,
    );
    shake.at_least(SHAKE_ON_RING_OUT);
}

fn animate_falling_cars(
    time: Res<Time>,
    mut falling: Query<(Entity, &mut FallingCar, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut car, mut transform) in &mut falling {
        car.age += dt;
        if car.age >= FALL_DURATION {
            commands.entity(entity).despawn();
            continue;
        }
        car.velocity.y -= GRAVITY * dt;
        transform.translation += car.velocity * dt;
        transform.rotate_local_x(car.angular_velocity.x * dt);
        transform.rotate_local_y(car.angular_velocity.y * dt);
        transform.rotate_local_z(car.angular_velocity.z * dt);
        let progress = car.age / FALL_DURATION;
        let shrink = if progress > 0.72 {
            1.0 - (progress - 0.72) / 0.28
        } else {
            1.0
        };
        transform.scale = Vec3::splat(shrink.max(0.05));
    }
}

fn spawn_bump_sparks(trigger: On<SumoCarsBumped>, mut effects: Effects, mut shake: ResMut<Shake>) {
    if trigger.impact < SPARK_MIN_IMPACT {
        return;
    }
    let intensity = (trigger.impact / (1.5 * MAX_SPEED)).clamp(0.4, 1.35);
    let at = to_world(trigger.position, 0.26);
    effects.puff(
        at,
        SPARK_FLASH_COLOR,
        (0.14 * intensity, 0.56 * intensity),
        Vec3::Y * 0.4,
        0.20,
    );
    let count = (8.0 * intensity).round().clamp(6.0, 14.0) as usize;
    effects.shards(
        at,
        SPARK_SHARD_COLOR,
        count,
        (2.0, 5.2 * intensity),
        (2.6, 6.4 * intensity),
        SPARK_SHARD_LIFE,
    );
    shake.at_least((intensity * 0.30).min(SHAKE_MAX_ON_BUMP));
}

fn spawn_dash_dust(trigger: On<SumoCarDashed>, mut effects: Effects) {
    let forward = Vec2::from_angle(trigger.heading);
    let side = forward.perp();
    for lateral in [-2.6_f32, 0.0, 2.6] {
        let pos2 = trigger.position - forward * 8.5 + side * lateral;
        let vel2 = -forward * 48.0 + side * (lateral * 8.0);
        let vel = to_world(vel2, 0.0) + Vec3::Y * 0.9;
        effects.puff(
            to_world(pos2, 0.14),
            DUST_COLOR.with_alpha(0.82),
            (0.16, 0.48),
            vel,
            DUST_DURATION,
        );
    }
}

fn spawn_slide_dust(
    time: Res<Time>,
    mut effects: Effects,
    mut cars: Query<(&SumoCarState, &mut DustCooldown), With<SumoCar>>,
) {
    for (state, mut cooldown) in &mut cars {
        cooldown.0.tick(time.delta());
        let slide_speed = state.slide.length();
        if slide_speed < DUST_MIN_SLIDE || !cooldown.0.is_finished() {
            continue;
        }
        cooldown.0.reset();
        let slide_dir = state.slide / slide_speed;
        let offset = -slide_dir * (CAR_WIDTH_3D / WORLD_SCALE * 0.45);
        let vel = to_world(-slide_dir * (slide_speed * 0.14), 0.0) + Vec3::Y * 0.65;
        effects.puff(
            to_world(state.position + offset, 0.10),
            DUST_COLOR,
            (0.12, 0.34),
            vel,
            DUST_DURATION,
        );
    }
}

fn animate_puffs(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut puffs: Query<(Entity, &mut Puff, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut puff, mut transform) in &mut puffs {
        puff.age += dt;
        let progress = puff.age / puff.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        transform.translation += puff.velocity * dt;
        let swelled = 1.0 - (1.0 - progress).powi(3);
        transform.scale = Vec3::splat(puff.radius.0.lerp(puff.radius.1, swelled));
        if let Some(mut material) = materials.get_mut(&puff.material) {
            material.base_color.set_alpha(puff.alpha * (1.0 - progress));
        }
    }
}

fn animate_shards(
    time: Res<Time>,
    mut shards: Query<(Entity, &mut Shard, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut shard, mut transform) in &mut shards {
        shard.age += dt;
        if shard.age >= shard.lasts {
            commands.entity(entity).despawn();
            continue;
        }
        shard.velocity.y -= GRAVITY * dt;
        transform.translation += shard.velocity * dt;
        transform.rotate_local_x(shard.spin.x * dt);
        transform.rotate_local_y(shard.spin.y * dt);
        transform.rotate_local_z(shard.spin.z * dt);
        transform.scale = Vec3::splat((1.0 - (shard.age / shard.lasts).powi(2)).max(0.0));
    }
}

/// Move the camera around [`CAMERA_EYE`] while there is active [`Shake`].
fn shake_camera(
    time: Res<Time>,
    mut shake: ResMut<Shake>,
    mut cameras: Query<&mut Transform, With<GameplayCamera>>,
) {
    if shake.0 <= 0.0 {
        return;
    }
    shake.0 = (shake.0 - SHAKE_DECAY * time.delta_secs()).max(0.0);
    let at = time.elapsed_secs();
    let sway = Vec2::new((at * 71.0).sin(), (at * 57.0 + 1.0).sin());
    let rest = camera_at_rest();
    let offset = rest.rotation * sway.extend(0.0) * (SHAKE_REACH * shake.0 * shake.0);
    for mut camera in &mut cameras {
        camera.translation = CAMERA_EYE + offset;
    }
}
