//! Short-lived particle bursts (putt turf puffs, bounce sparks, water splashes, and cup-sink
//! celebration confetti) using cached [`MinigolfSharedAssets`] and [`EffectMaterials`].

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::above_grass;
use super::balls::MinigolfSharedAssets;
use crate::PHASE;
use crate::sounds::BallCue;
use smocka_shared::minigames::bursts::{Bursts, PuffBurst, SparkSpray};
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::players::player_color;

#[derive(Component)]
struct GolfParticle {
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
        app.add_observer(on_ball_cue);
        app.add_observer(on_ball_cue_bursts);
        app.add_systems(
            Update,
            step_particles.run_if(unfrozen).run_if(in_state(PHASE)),
        );
    }
}

fn on_ball_cue_bursts(trigger: On<BallCue>, mut bursts: Bursts) {
    match *trigger.event() {
        BallCue::Bounce {
            position, bumper, ..
        } if bumper => {
            bursts.sparks(
                position,
                brighter(Color::srgb(1.0, 0.86, 0.28), 6.0),
                SparkSpray {
                    count: 10,
                    speed: 5.5,
                    gravity: 14.0,
                    lasts: 0.32,
                },
            );
        }
        BallCue::Putt { .. } | BallCue::Bounce { .. } => {}
        BallCue::Boost { position, .. } => {
            bursts.sparks(
                position + Vec3::Y * 0.08,
                brighter(Color::srgb(0.20, 0.94, 1.0), 6.5),
                SparkSpray {
                    count: 10,
                    speed: 5.0,
                    gravity: 10.0,
                    lasts: 0.34,
                },
            );
        }
        BallCue::Splash { position, .. } => {
            bursts.puffs(
                above_grass(position) + Vec3::Y * 0.12,
                Color::srgba(0.74, 0.94, 1.0, 0.65),
                PuffBurst {
                    count: 9,
                    speed: 2.4,
                    spread_y: 2.6,
                    drag: 2.8,
                    lift: -1.8,
                    scale: (0.24, 0.85),
                    lasts: 0.55,
                },
            );
        }
        BallCue::Sunk {
            position, color, ..
        } => {
            let at = position + Vec3::Y * 0.25;
            bursts.confetti(at, 28, 5.2, Some(player_color(color)));
            bursts.sparks(
                at,
                brighter(Color::srgb(1.0, 0.86, 0.24), 6.0),
                SparkSpray {
                    count: 14,
                    speed: 6.2,
                    gravity: 12.0,
                    lasts: 0.42,
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_burst(
    commands: &mut Commands,
    shared: &MinigolfSharedAssets,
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
            rng.random_range(0.35..1.45),
            rng.random_range(-1.0..1.0),
        )
        .normalize_or(Vec3::Y);
        commands.spawn((
            GolfParticle {
                velocity: dir * speed * rng.random_range(0.55..1.25),
                age: 0.0,
                lifetime: rng.random_range(0.28..0.62),
                gravity: if glowing { 7.0 } else { 13.0 },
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

fn on_ball_cue(
    trigger: On<BallCue>,
    shared: Res<MinigolfSharedAssets>,
    mut impact: ResMut<Impact>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    match *trigger.event() {
        BallCue::Putt {
            position,
            speed,
            own,
        } => {
            if own && speed > 7.5 {
                impact.shake(0.14);
            }
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position,
                6,
                2.2,
                0.7,
                Color::srgb(0.45, 0.85, 0.42),
                false,
            );
        }
        BallCue::Bounce {
            position,
            bumper,
            own,
            ..
        } => {
            if own && bumper {
                impact.shake(0.22);
            }
            let color = if bumper {
                Color::srgb(1.0, 0.86, 0.28)
            } else {
                Color::srgb(0.95, 0.82, 0.56)
            };
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position,
                if bumper { 10 } else { 5 },
                if bumper { 3.6 } else { 2.0 },
                if bumper { 0.85 } else { 0.6 },
                color,
                bumper,
            );
        }
        BallCue::Boost { position, .. } => {
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position,
                8,
                3.0,
                0.75,
                Color::srgb(0.20, 0.94, 1.0),
                true,
            );
        }
        BallCue::Splash { position, own } => {
            if own {
                impact.shake(0.18);
            }
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                above_grass(position) + Vec3::Y * 0.1,
                14,
                3.8,
                0.9,
                Color::srgb(0.32, 0.82, 0.98),
                false,
            );
        }
        BallCue::Sunk {
            position,
            color,
            own,
            ..
        } => {
            if own {
                impact.shake(0.18);
            }
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.2,
                14,
                4.4,
                0.95,
                Color::srgb(1.0, 0.86, 0.24),
                true,
            );
            spawn_burst(
                &mut commands,
                &shared,
                &mut materials,
                &mut effect_mats,
                position + Vec3::Y * 0.2,
                10,
                3.8,
                0.85,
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
        &mut GolfParticle,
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
