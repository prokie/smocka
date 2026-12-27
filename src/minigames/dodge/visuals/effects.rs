//! Short-lived effects: puffs that swell and fade, bits that fly off, and how hard hits shake the
//! camera (see [`impact`](crate::minigames::impact)). All local to each peer.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use rand::RngExt;

use super::hazard_visuals::{BallBurst, BombExploded, CannonFired};
use super::hud::HEART_COLOR;
use crate::minigames::bursts::spawn_flash_light;
use crate::minigames::dodge::PHASE;
use crate::minigames::dodge::config::{BLAST_RADIUS, GRAVITY, PLAYER_HEIGHT};
use crate::minigames::dodge::dodge_input::DodgeInput;
use crate::minigames::dodge::dodger::{DodgerHurt, DodgerKnockedOut, on_floor};
use crate::minigames::dodge::heart_pickups::HeartTaken;
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::{Impact, unfrozen};
use crate::minigames::lighting::brighter;
use crate::players::player_color;

const BLAST_COLOR: Color = Color::srgb(1.0, 0.55, 0.18);
const SMOKE_COLOR: Color = Color::srgb(0.75, 0.76, 0.84);
const HIT_COLOR: Color = Color::srgb(1.0, 0.95, 0.85);
/// How much brighter than their colours a blast and a hit are, to glow.
const BLAST_GLOW: f32 = 6.0;
const HIT_GLOW: f32 = 4.0;

const SHAKE_ON_OWN_HIT: f32 = 0.9;
const SHAKE_ON_BLAST: f32 = 0.22;
const SHAKE_ON_KNOCKOUT: f32 = 0.5;

/// How long bits fly for, in seconds, how many a knockout throws, and how big they are.
const BIT_TIME: f32 = 0.9;
const BITS: usize = 18;
const BIT_SIZE: f32 = 0.3;

/// A ball of light or smoke that swells and fades.
#[derive(Component)]
struct Puff {
    age: f32,
    lasts: f32,
    /// Its radius at the start and at the end.
    radius: (f32, f32),
    color: Color,
}

/// A small cube that flies off and falls.
#[derive(Component)]
struct Bit {
    age: f32,
    velocity: Vec3,
}

/// Meshes every effect shares.
#[derive(Resource)]
struct EffectMeshes {
    ball: Handle<Mesh>,
    bit: Handle<Mesh>,
}

/// Shows effects for what happens in the arena.
pub struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_meshes);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<EffectMeshes>();
        });
        app.add_observer(show_muzzle_smoke);
        app.add_observer(show_blast);
        app.add_observer(show_ball_burst);
        app.add_observer(show_hit);
        app.add_observer(show_knockout);
        app.add_observer(show_heart_taken);
        app.add_systems(
            Update,
            (animate_puffs, animate_bits)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn load_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(EffectMeshes {
        ball: meshes.add(Sphere::new(1.0).mesh().uv(24, 16)),
        bit: meshes.add(Cuboid::from_length(BIT_SIZE)),
    });
}

/// What it takes to show an effect. The meshes are only there during a round.
#[derive(bevy::ecs::system::SystemParam)]
struct Effects<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: Option<Res<'w, EffectMeshes>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    shared: ResMut<'w, EffectMaterials>,
}

impl Effects<'_, '_> {
    fn puff(&mut self, at: Vec3, color: Color, radius: (f32, f32), lasts: f32) {
        let Some(meshes) = &self.meshes else {
            return;
        };
        let material = self.shared.fading(&mut self.materials, color, 1.0);
        self.commands.spawn((
            Puff {
                age: 0.0,
                lasts,
                radius,
                color,
            },
            Mesh3d(meshes.ball.clone()),
            MeshMaterial3d(material),
            NotShadowCaster,
            Transform::from_translation(at).with_scale(Vec3::splat(radius.0)),
            DespawnOnExit(PHASE),
        ));
    }

    fn bits(&mut self, at: Vec3, color: Color, count: usize) {
        let Some(meshes) = &self.meshes else {
            return;
        };
        let material = self.shared.lit(&mut self.materials, color, 0.0);
        let mut rng = rand::rng();
        for _ in 0..count {
            let out = Vec2::from_angle(rng.random_range(0.0..TAU)) * rng.random_range(1.0..4.5);
            self.commands.spawn((
                Bit {
                    age: 0.0,
                    velocity: Vec3::new(out.x, rng.random_range(3.0..8.0), out.y),
                },
                Mesh3d(meshes.bit.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(at),
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn show_muzzle_smoke(fired: On<CannonFired>, mut effects: Effects) {
    effects.puff(fired.muzzle, SMOKE_COLOR.with_alpha(0.7), (0.3, 1.1), 0.45);
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        fired.muzzle,
        BLAST_COLOR,
        55_000.0,
        6.5,
        0.14,
    );
}

fn show_blast(blast: On<BombExploded>, mut effects: Effects, mut impact: ResMut<Impact>) {
    let radius = (BLAST_RADIUS * 0.5, BLAST_RADIUS);
    let fire = brighter(BLAST_COLOR.with_alpha(0.85), BLAST_GLOW);
    effects.puff(blast.position, fire, radius, 0.32);
    effects.puff(
        blast.position + Vec3::Y * 0.3,
        SMOKE_COLOR.with_alpha(0.35),
        (BLAST_RADIUS * 0.4, BLAST_RADIUS * 1.15),
        0.7,
    );
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        blast.position + Vec3::Y * 0.8,
        BLAST_COLOR,
        180_000.0,
        14.0,
        0.38,
    );
    impact.shake(SHAKE_ON_BLAST);
}

fn show_ball_burst(burst: On<BallBurst>, mut effects: Effects) {
    effects.puff(
        burst.position,
        SMOKE_COLOR.with_alpha(0.7),
        (0.4, 1.0),
        0.35,
    );
}

fn show_hit(
    hurt: On<DodgerHurt>,
    own: Query<(), With<InputMarker<DodgeInput>>>,
    mut effects: Effects,
    mut impact: ResMut<Impact>,
) {
    let middle = hurt.position + Vec3::Y * PLAYER_HEIGHT * 0.5;
    let flash = brighter(HIT_COLOR.with_alpha(0.8), HIT_GLOW);
    effects.puff(middle, flash, (0.5, 1.2), 0.22);
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        middle,
        HIT_COLOR,
        70_000.0,
        6.0,
        0.18,
    );
    if own.contains(hurt.dodger) {
        impact.shake(SHAKE_ON_OWN_HIT);
    }
}

fn show_knockout(out: On<DodgerKnockedOut>, mut effects: Effects, mut impact: ResMut<Impact>) {
    let middle = out.position + Vec3::Y * PLAYER_HEIGHT * 0.5;
    let color = player_color(out.color);
    effects.puff(middle, color.with_alpha(0.8), (0.6, 1.7), 0.4);
    effects.bits(middle, color, BITS);
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        middle,
        color,
        110_000.0,
        9.0,
        0.42,
    );
    impact.knockout(SHAKE_ON_KNOCKOUT);
}

fn show_heart_taken(taken: On<HeartTaken>, mut effects: Effects) {
    let middle = on_floor(taken.spot) + Vec3::Y * PLAYER_HEIGHT * 0.5;
    let flash = brighter(HEART_COLOR.with_alpha(0.7), HIT_GLOW);
    effects.puff(middle, flash, (0.4, 1.3), 0.35);
    spawn_flash_light(
        &mut effects.commands,
        PHASE,
        middle,
        HEART_COLOR,
        65_000.0,
        6.5,
        0.32,
    );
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
    for (entity, mut puff, mut transform, mut material) in &mut puffs {
        puff.age += time.delta_secs();
        let progress = puff.age / puff.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        // Swells fast, then slower.
        let swelled = 1.0 - (1.0 - progress).powi(3);
        transform.scale = Vec3::splat(puff.radius.0.lerp(puff.radius.1, swelled));
        let faded = shared.fading(&mut materials, puff.color, 1.0 - progress);
        material.set_if_neq(MeshMaterial3d(faded));
    }
}

fn animate_bits(
    time: Res<Time>,
    mut bits: Query<(Entity, &mut Bit, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut bit, mut transform) in &mut bits {
        bit.age += dt;
        if bit.age >= BIT_TIME {
            commands.entity(entity).despawn();
            continue;
        }
        bit.velocity.y -= GRAVITY * dt;
        transform.translation += bit.velocity * dt;
        transform.rotate_local_x(6.0 * dt);
        transform.rotate_local_y(4.0 * dt);
        transform.scale = Vec3::splat(1.0 - (bit.age / BIT_TIME).powi(3));
    }
}
