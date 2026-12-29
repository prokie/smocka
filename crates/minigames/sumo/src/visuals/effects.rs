//! Short-lived 3D effects for Sumo: full 3D wrestlers tumbling off the *dohyō* on ring-outs,
//! belly-clash flash puffs and golden shock shards, clay dust puffs on charges and slides, and how
//! hard hits shake the camera (see [`impact`](smocka_shared::minigames::impact)). All local to each
//! peer.

use std::f32::consts::TAU;

use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::{
    CushionLanded, EffectMaterials, SumoWrestlerAssets, WORLD_SCALE, WRESTLER_RADIUS_3D,
    facing_rotation, spawn_wrestler_meshes, to_world,
};
use crate::PHASE;
use crate::bumps::SumoWrestlersClashed;
use crate::config::CHARGE_SPEED;
use crate::wrestler::{
    SumoWrestler, SumoWrestlerCharged, SumoWrestlerEliminated, SumoWrestlerState,
};
use smocka_shared::minigames::bursts::spawn_flash_light;
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::players::player_color;
use smocka_shared::ui::callouts::{TextEffect, WorldPopupSpec, spawn_world_popup};

const GRAVITY: f32 = 28.0;
const FALL_DURATION: f32 = 1.15;
const FALL_OUTWARD_SPEED: f32 = 3.4;
const FALL_UP_SPEED: f32 = 3.8;

const CLASH_MIN_IMPACT: f32 = 24.0;
const CLASH_FLASH_COLOR: Color = Color::srgba(1.0, 0.90, 0.50, 0.90);
const CLASH_SHARD_COLOR: Color = Color::srgb(1.0, 0.74, 0.24);
/// How much brighter than their colours the flash and the shards are, to glow.
const CLASH_FLASH_GLOW: f32 = 4.0;
const CLASH_SHARD_GLOW: f32 = 7.0;
const CLASH_SHARD_LIFE: f32 = 0.42;
const CLASH_SHARD_SIZE: f32 = 0.11;

const DUST_COLOR: Color = Color::srgba(0.82, 0.72, 0.58, 0.72);
const DUST_MIN_SLIDE: f32 = 42.0;
const DUST_COOLDOWN_SECS: f32 = 0.06;
const DUST_DURATION: f32 = 0.36;

/// How many puffs fly out from under a landing cushion, how fast (metres per second), and the bits
/// of stuffing it loses.
const CUSHION_PUFFS: usize = 7;
const CUSHION_PUFF_SPEED: f32 = 3.0;
const STUFFING_COLOR: Color = Color::srgb(0.96, 0.94, 0.88);

const SHAKE_ON_CUSHION: f32 = 0.10;
const SHAKE_ON_RING_OUT: f32 = 0.72;
const SHAKE_MAX_ON_CLASH: f32 = 0.46;

#[derive(Resource)]
struct EffectMeshes {
    sphere: Handle<Mesh>,
    shard: Handle<Mesh>,
}

#[derive(Component)]
struct DustCooldown(Timer);

#[derive(Component)]
struct FallingWrestler {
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
    color: Color,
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
        app.add_systems(OnEnter(PHASE), load_effect_meshes);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<EffectMeshes>();
        });
        app.add_observer(attach_dust_cooldown);
        app.add_observer(spawn_falling_wrestler);
        app.add_observer(spawn_clash_sparks);
        app.add_observer(spawn_charge_dust);
        app.add_observer(spawn_cushion_dust);
        app.add_systems(
            Update,
            (
                spawn_slide_dust,
                animate_falling_wrestlers,
                animate_puffs,
                animate_shards,
            )
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn load_effect_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(EffectMeshes {
        sphere: meshes.add(Sphere::new(1.0).mesh().uv(16, 10)),
        shard: meshes.add(Cuboid::from_length(CLASH_SHARD_SIZE)),
    });
}

fn attach_dust_cooldown(trigger: On<Add<SumoWrestler>>, mut commands: Commands) {
    let mut timer = Timer::from_seconds(DUST_COOLDOWN_SECS, TimerMode::Once);
    timer.set_elapsed(timer.duration());
    commands.entity(trigger.entity).insert(DustCooldown(timer));
}

#[derive(SystemParam)]
struct Effects<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: Option<Res<'w, EffectMeshes>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    shared: ResMut<'w, EffectMaterials>,
}

impl Effects<'_, '_> {
    fn puff(&mut self, at: Vec3, color: Color, radius: (f32, f32), velocity: Vec3, lasts: f32) {
        let Some(meshes) = &self.meshes else {
            return;
        };
        let material = self.shared.fading(&mut self.materials, color, 1.0);
        self.commands.spawn((
            Puff {
                age: 0.0,
                lasts,
                radius,
                velocity,
                color,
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
        let material = self.shared.glowing(&mut self.materials, color);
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

/// Floating world popup text and accent colour for a Sumo ring-out.
fn ring_out_popup_label(self_ko: bool) -> (&'static str, Color) {
    if self_ko {
        ("SELF-KO!", Color::srgb(1.0, 0.45, 0.26))
    } else {
        ("RING OUT!", Color::srgb(1.0, 0.84, 0.26))
    }
}

fn spawn_falling_wrestler(
    trigger: On<SumoWrestlerEliminated>,
    wrestler_assets: Option<Res<SumoWrestlerAssets>>,
    mut effects: Effects,
    mut impact: ResMut<Impact>,
) {
    let color = player_color(trigger.color);
    let origin = to_world(trigger.position, 0.0);
    let outward = Vec3::new(origin.x, 0.0, origin.z).normalize_or(Vec3::X);
    let mut rng = rand::rng();

    if let Some(assets) = wrestler_assets {
        let rig = spawn_wrestler_meshes(
            &mut effects.commands,
            &mut effects.materials,
            &assets,
            color,
            false,
        );
        effects
            .commands
            .spawn((
                FallingWrestler {
                    age: 0.0,
                    velocity: outward * FALL_OUTWARD_SPEED + Vec3::Y * FALL_UP_SPEED,
                    angular_velocity: Vec3::new(
                        rng.random_range(-6.0..6.0),
                        rng.random_range(-4.5..4.5),
                        if origin.x >= 0.0 { -5.5 } else { 5.5 },
                    ),
                },
                Transform::from_translation(origin).with_rotation(facing_rotation(trigger.facing)),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ))
            .add_child(rig.pivot);
    }

    effects.puff(
        origin + Vec3::Y * 0.45,
        color.with_alpha(0.75),
        (0.32, 1.15),
        Vec3::Y * 0.7,
        0.38,
    );
    effects.shards(
        origin + Vec3::Y * 0.5,
        color,
        14,
        (1.6, 5.2),
        (2.8, 7.2),
        0.80,
    );
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        origin + Vec3::Y * 0.8,
        color,
        95_000.0,
        8.5,
        0.42,
    );
    let (label, accent) = ring_out_popup_label(trigger.self_ko);
    spawn_world_popup(
        &mut effects.commands,
        PHASE,
        WorldPopupSpec::new(label, origin + Vec3::Y * 1.1, accent)
            .with_font_size(24.0)
            .with_duration(1.35)
            .with_rise_speed(1.65)
            .with_effect(TextEffect::impact_shake()),
    );
    impact.knockout(SHAKE_ON_RING_OUT);
}

fn animate_falling_wrestlers(
    time: Res<Time>,
    mut falling: Query<(Entity, &mut FallingWrestler, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut wrestler, mut transform) in &mut falling {
        wrestler.age += dt;
        if wrestler.age >= FALL_DURATION {
            commands.entity(entity).despawn();
            continue;
        }
        wrestler.velocity.y -= GRAVITY * dt;
        transform.translation += wrestler.velocity * dt;
        transform.rotate_local_x(wrestler.angular_velocity.x * dt);
        transform.rotate_local_y(wrestler.angular_velocity.y * dt);
        transform.rotate_local_z(wrestler.angular_velocity.z * dt);
        let progress = wrestler.age / FALL_DURATION;
        let shrink = if progress > 0.72 {
            1.0 - (progress - 0.72) / 0.28
        } else {
            1.0
        };
        transform.scale = Vec3::splat(shrink.max(0.05));
    }
}

fn spawn_clash_sparks(
    trigger: On<SumoWrestlersClashed>,
    mut effects: Effects,
    mut impact: ResMut<Impact>,
) {
    if trigger.impact < CLASH_MIN_IMPACT {
        return;
    }
    let intensity = (trigger.impact / (1.05 * CHARGE_SPEED)).clamp(0.45, 1.40);
    let at = to_world(trigger.position, 0.58);
    effects.puff(
        at,
        brighter(CLASH_FLASH_COLOR, CLASH_FLASH_GLOW),
        (0.18 * intensity, 0.70 * intensity),
        Vec3::Y * 0.45,
        0.20,
    );
    let count = (8.0 * intensity).round().clamp(6.0, 14.0) as usize;
    effects.shards(
        at,
        brighter(CLASH_SHARD_COLOR, CLASH_SHARD_GLOW),
        count,
        (2.0, 5.2 * intensity),
        (2.6, 6.4 * intensity),
        CLASH_SHARD_LIFE,
    );
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        at + Vec3::Y * 0.35,
        CLASH_FLASH_COLOR,
        75_000.0 * intensity,
        6.5,
        0.22,
    );
    impact.shake((intensity * 0.30).min(SHAKE_MAX_ON_CLASH));
}

fn spawn_charge_dust(trigger: On<SumoWrestlerCharged>, mut effects: Effects) {
    let forward = Vec2::from_angle(trigger.facing);
    let side = forward.perp();
    for lateral in [-4.5_f32, 0.0, 4.5] {
        let pos2 = trigger.position - forward * 9.0 + side * lateral;
        let vel2 = -forward * 44.0 + side * (lateral * 7.0);
        let vel = to_world(vel2, 0.0) + Vec3::Y * 0.9;
        effects.puff(
            to_world(pos2, 0.14),
            DUST_COLOR.with_alpha(0.84),
            (0.18, 0.54),
            vel,
            DUST_DURATION,
        );
    }
}

fn spawn_cushion_dust(
    trigger: On<CushionLanded>,
    mut effects: Effects,
    mut impact: ResMut<Impact>,
) {
    let at = trigger.position + Vec3::Y * 0.12;
    for index in 0..CUSHION_PUFFS {
        let out = Vec2::from_angle(index as f32 * TAU / CUSHION_PUFFS as f32) * CUSHION_PUFF_SPEED;
        effects.puff(
            at,
            DUST_COLOR,
            (0.16, 0.46),
            Vec3::new(out.x, 0.5, out.y),
            DUST_DURATION,
        );
    }
    effects.puff(
        at,
        trigger.color.with_alpha(0.5),
        (0.25, 0.9),
        Vec3::Y * 0.6,
        0.26,
    );
    effects.shards(at, STUFFING_COLOR, 6, (0.8, 2.6), (2.0, 4.4), 0.5);
    impact.shake(SHAKE_ON_CUSHION);
}

fn spawn_slide_dust(
    time: Res<Time>,
    mut effects: Effects,
    mut wrestlers: Query<(&SumoWrestlerState, &mut DustCooldown), With<SumoWrestler>>,
) {
    for (state, mut cooldown) in &mut wrestlers {
        cooldown.0.tick(time.delta());
        let slide_speed = state.knockback.length();
        if slide_speed < DUST_MIN_SLIDE || !cooldown.0.is_finished() {
            continue;
        }
        cooldown.0.reset();
        let slide_dir = state.knockback / slide_speed;
        let offset = -slide_dir * (WRESTLER_RADIUS_3D / WORLD_SCALE * 0.6);
        let vel = to_world(-slide_dir * (slide_speed * 0.14), 0.0) + Vec3::Y * 0.65;
        effects.puff(
            to_world(state.position + offset, 0.10),
            DUST_COLOR,
            (0.14, 0.40),
            vel,
            DUST_DURATION,
        );
    }
}

fn animate_puffs(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shared: ResMut<EffectMaterials>,
    mut puffs: Query<(
        Entity,
        &mut Puff,
        &mut Transform,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut puff, mut transform, mut material) in &mut puffs {
        puff.age += dt;
        let progress = puff.age / puff.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        transform.translation += puff.velocity * dt;
        let swelled = 1.0 - (1.0 - progress).powi(3);
        transform.scale = Vec3::splat(puff.radius.0.lerp(puff.radius.1, swelled));
        let faded = shared.fading(&mut materials, puff.color, 1.0 - progress);
        material.set_if_neq(MeshMaterial3d(faded));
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

#[cfg(test)]
mod tests {
    use super::ring_out_popup_label;

    #[test]
    fn self_ko_uses_cheeky_label() {
        assert_eq!(ring_out_popup_label(true).0, "SELF-KO!");
        assert_eq!(ring_out_popup_label(false).0, "RING OUT!");
    }
}
