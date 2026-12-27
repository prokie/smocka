//! Short-lived particle bursts for Obstacle Course (jump puffs, dive air bursts, bounce sparks,
//! hit stars, checkpoint emerald bursts, cloud respawn puffs, and finish confetti) using
//! [`ObstacleSharedAssets`] and [`EffectMaterials`].

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::runners::ObstacleSharedAssets;
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::{Impact, unfrozen};
use crate::minigames::lighting::brighter;
use crate::minigames::obstacle_course::PHASE;
use crate::minigames::obstacle_course::sounds::RunnerCue;
use crate::players::player_color;

#[derive(Component)]
struct CourseParticle {
    velocity: Vec3,
    age: f32,
    lifetime: f32,
    gravity: f32,
    color: Color,
    glowing: bool,
}

pub(super) struct EffectsVisualsPlugin;

impl Plugin for EffectsVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_runner_cue);
        app.add_systems(
            Update,
            step_particles.run_if(unfrozen).run_if(in_state(PHASE)),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_burst(
    commands: &mut Commands,
    shared: &ObstacleSharedAssets,
    materials: &mut Assets<StandardMaterial>,
    effect_mats: &mut EffectMaterials,
    center: Vec3,
    count: usize,
    speed: f32,
    scale: f32,
    color: Color,
    glowing: bool,
) {
    let mut rng = rand::rng();
    let mat = if glowing {
        effect_mats.glowing(materials, brighter(color, 2.2))
    } else {
        effect_mats.lit(materials, color, 0.35)
    };
    for _ in 0..count {
        let dir = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(0.3..1.4),
            rng.random_range(-1.0..1.0),
        )
        .normalize_or(Vec3::Y);
        commands.spawn((
            CourseParticle {
                velocity: dir * speed * rng.random_range(0.55..1.25),
                age: 0.0,
                lifetime: rng.random_range(0.28..0.60),
                gravity: if glowing { 8.0 } else { 15.0 },
                color,
                glowing,
            },
            Mesh3d(shared.particle_mesh.clone()),
            MeshMaterial3d(mat.clone()),
            NotShadowCaster,
            Transform::from_translation(center).with_scale(Vec3::splat(scale)),
            DespawnOnExit(PHASE),
        ));
    }
}

fn on_runner_cue(
    trigger: On<RunnerCue>,
    shared: Res<ObstacleSharedAssets>,
    mut impact: ResMut<Impact>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    match *trigger.event() {
        RunnerCue::Jumped { position, .. } => {
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.1,
                5,
                2.4,
                0.7,
                Color::srgb(0.95, 0.97, 1.0),
                false,
            );
        }
        RunnerCue::Dived { position, .. } => {
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.5,
                8,
                3.2,
                0.75,
                Color::srgb(0.55, 0.92, 1.0),
                true,
            );
        }
        RunnerCue::Bounced { position, own } => {
            if own {
                impact.shake(0.18);
            }
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.2,
                12,
                4.4,
                0.9,
                Color::srgb(1.0, 0.36, 0.84),
                true,
            );
        }
        RunnerCue::Hit { position, own } => {
            if own {
                impact.shake(0.32);
            }
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.7,
                10,
                4.6,
                0.85,
                Color::srgb(1.0, 0.32, 0.22),
                true,
            );
        }
        RunnerCue::Checkpoint { position, own } => {
            if own {
                spawn_burst(
                    &mut commands,
                    &shared,
                    &mut materials,
                    &mut effect_mats,
                    position + Vec3::Y * 0.8,
                    12,
                    4.2,
                    0.9,
                    Color::srgb(0.20, 0.96, 0.44),
                    true,
                );
            }
        }
        RunnerCue::Respawned { position, .. } => {
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.5,
                10,
                3.0,
                1.0,
                Color::srgb(0.94, 0.97, 1.0),
                false,
            );
        }
        RunnerCue::Finished {
            position,
            color,
            own,
            ..
        } => {
            if own {
                impact.shake(0.20);
            }
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.9,
                14,
                5.0,
                1.0,
                Color::srgb(1.0, 0.86, 0.22),
                true,
            );
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.9,
                10,
                4.4,
                0.9,
                player_color(color),
                true,
            );
        }
    }
}

fn step_particles(
    time: Res<Time>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut particles: Query<(
        Entity,
        &mut CourseParticle,
        &mut Transform,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut p, mut tf, mut mat) in &mut particles {
        p.age += dt;
        if p.age >= p.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        p.velocity.y -= p.gravity * dt;
        tf.translation += p.velocity * dt;
        let left = (1.0 - p.age / p.lifetime).clamp(0.0, 1.0);
        tf.scale = Vec3::splat(left.max(0.15));
        if !p.glowing {
            mat.0 = effect_mats.fading(&mut materials, p.color, left);
        }
    }
}
