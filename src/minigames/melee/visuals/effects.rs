//! Sparks, wooden shield splinters, impact camera shake/freeze and pickup shimmer bursts using
//! [`EffectMaterials`] and [`Impact`].

use bevy::prelude::*;
use rand::RngExt;

use crate::minigames::bursts::spawn_flash_light;
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::{Impact, unfrozen};
use crate::minigames::lighting::brighter;
use crate::minigames::melee::PHASE;
use crate::minigames::melee::combat::{HitKind, MeleeCombatFeedback};
use crate::minigames::melee::pickups::LocalPickupTaken;

#[derive(Component)]
struct Particle {
    velocity: Vec3,
    age: f32,
    lifetime: f32,
    gravity: f32,
    color: Color,
    fade: bool,
}

pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_combat_feedback);
        app.add_observer(on_pickup_taken);
        app.add_systems(
            Update,
            step_particles.run_if(unfrozen).run_if(in_state(PHASE)),
        );
    }
}

#[derive(Clone, Copy)]
struct Burst {
    center: Vec3,
    count: usize,
    speed: f32,
    size: f32,
    color: Color,
    glowing: bool,
}

fn spawn_burst(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    effect_mats: &mut EffectMaterials,
    burst: Burst,
) {
    let mut rng = rand::rng();
    let mesh = meshes.add(Sphere::new(burst.size).mesh().ico(0).unwrap());
    let mat = if burst.glowing {
        effect_mats.glowing(materials, burst.color)
    } else {
        effect_mats.lit(materials, burst.color, 0.45)
    };
    for _ in 0..burst.count {
        let dir = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(0.1..1.2),
            rng.random_range(-1.0..1.0),
        )
        .normalize_or(Vec3::Y);
        commands.spawn((
            Particle {
                velocity: dir * burst.speed * rng.random_range(0.55..1.25),
                age: 0.0,
                lifetime: rng.random_range(0.25..0.55),
                gravity: if burst.glowing { 6.0 } else { 14.0 },
                color: burst.color,
                fade: !burst.glowing,
            },
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(burst.center),
            DespawnOnExit(PHASE),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn on_combat_feedback(
    trigger: On<MeleeCombatFeedback>,
    mut impact: ResMut<Impact>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let event = trigger.event().0;
    let burst = match event.kind {
        HitKind::Clean => {
            impact.shake(0.35);
            Burst {
                center: event.position,
                count: 10,
                speed: 4.2,
                size: 0.06,
                color: Color::srgb(0.88, 0.16, 0.14),
                glowing: false,
            }
        }
        HitKind::Blocked => {
            impact.shake(0.22);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position,
                Color::srgb(1.0, 0.85, 0.45),
                55_000.0,
                5.0,
                0.18,
            );
            Burst {
                center: event.position,
                count: 9,
                speed: 5.5,
                size: 0.035,
                color: brighter(Color::srgb(1.0, 0.85, 0.45), 3.0),
                glowing: true,
            }
        }
        HitKind::Parried => {
            impact.shake(0.45);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position,
                Color::srgb(1.0, 0.92, 0.35),
                110_000.0,
                7.0,
                0.28,
            );
            Burst {
                center: event.position,
                count: 18,
                speed: 7.2,
                size: 0.045,
                color: brighter(Color::srgb(1.0, 0.92, 0.35), 4.0),
                glowing: true,
            }
        }
        HitKind::ShieldBroken => {
            impact.shake(0.65);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position,
                Color::srgb(1.0, 0.65, 0.25),
                85_000.0,
                6.5,
                0.28,
            );
            Burst {
                center: event.position,
                count: 16,
                speed: 6.0,
                size: 0.075,
                color: Color::srgb(0.55, 0.36, 0.20),
                glowing: false,
            }
        }
        HitKind::KnockedOut => {
            impact.knockout(0.80);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position + Vec3::Y * 0.4,
                Color::srgb(1.0, 0.28, 0.18),
                120_000.0,
                8.5,
                0.38,
            );
            Burst {
                center: event.position,
                count: 22,
                speed: 7.0,
                size: 0.075,
                color: brighter(Color::srgb(1.0, 0.35, 0.20), 2.8),
                glowing: true,
            }
        }
    };
    spawn_burst(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut effect_mats,
        burst,
    );
}

fn on_pickup_taken(
    trigger: On<LocalPickupTaken>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let pos = trigger.event().0.position;
    spawn_flash_light(
        &mut commands,
        PHASE,
        pos + Vec3::Y * 0.3,
        Color::srgb(1.0, 0.88, 0.35),
        55_000.0,
        5.5,
        0.25,
    );
    spawn_burst(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut effect_mats,
        Burst {
            center: pos,
            count: 10,
            speed: 3.2,
            size: 0.045,
            color: brighter(Color::srgb(1.0, 0.88, 0.35), 3.0),
            glowing: true,
        },
    );
}

fn step_particles(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut particles: Query<(
        Entity,
        &mut Particle,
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
        let left = 1.0 - p.age / p.lifetime;
        tf.scale = Vec3::splat(left.max(0.15));
        if p.fade {
            mat.0 = effect_mats.fading(&mut materials, p.color, left);
        }
    }
}
