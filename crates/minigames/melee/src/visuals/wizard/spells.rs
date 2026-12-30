//! Wizard spell VFX: sky meteors, heaving stone floor slabs, glacial crystal spires, gravity
//! vortex cyclones, shockwave domes/rings, sky beams, and flying spell debris.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::props::{ArenaProp, blast_arena_props};
use super::{
    FROST_COLOR, FROST_CORE_COLOR, METEOR_COLOR, METEOR_CORE_COLOR, VORTEX_ACCENT, VORTEX_COLOR,
    WizardVfxMeshes,
};
use crate::PHASE;
use crate::arena::ArenaId;
use crate::config::{
    ARENA_HALF_X, ARENA_HALF_Z, FROSTQUAKE_IMPACT_DELAY_SECS, FROSTQUAKE_RADIUS,
    METEOR_IMPACT_DELAY_SECS, METEOR_RADIUS, VORTEX_DURATION_SECS, VORTEX_RADIUS,
};
use crate::wizard::{LocalWizardSpell, SpellKind, SpellPhase};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::bursts::spawn_flash_light;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::Impact;
use smocka_shared::minigames::lighting::brighter;

/// Temporary flying boulder/ember/ice shard spawned by spell detonations.
#[derive(Component)]
pub(super) struct SpellDebris {
    velocity: Vec3,
    angular_vel: Vec3,
    age: f32,
    lifetime: f32,
    gravity: f32,
    base_scale: Vec3,
}

/// Heaving stone floor slab ripped out of the arena floor by a Meteor blast.
#[derive(Component)]
pub(super) struct HeavingSlab {
    base_pos: Vec3,
    outward_dir: Vec3,
    delay: f32,
    age: f32,
    duration: f32,
    peak_lift: f32,
    peak_tilt: f32,
    base_yaw: f32,
}

/// Jagged glacial crystal spire erupting out of the ground during Frostquake.
#[derive(Component)]
pub(super) struct FrostSpire {
    base_pos: Vec3,
    tilt_rot: Quat,
    delay: f32,
    age: f32,
    duration: f32,
    max_scale: Vec3,
}

/// Sky-falling blazing meteor projectile heading toward `target`.
#[derive(Component)]
pub(super) struct FallingMeteor {
    start: Vec3,
    target: Vec3,
    age: f32,
    duration: f32,
    ember_timer: f32,
}

/// Expanding translucent shockwave dome or ground ring.
#[derive(Component)]
pub(super) struct ExpandingWave {
    age: f32,
    duration: f32,
    start_scale: Vec3,
    end_scale: Vec3,
    base_color: Color,
    spin_speed: f32,
}

/// Sky-to-ground arcane beam or lightning pillar.
#[derive(Component)]
pub(super) struct SkyBeam {
    age: f32,
    duration: f32,
    base_radius: f32,
    base_color: Color,
}

/// Ongoing swirling Gravity Vortex cyclone visual & physics puller for props.
#[derive(Component)]
pub(super) struct VisualVortex {
    pub(super) center: Vec3,
    age: f32,
    duration: f32,
    rings: Vec<Entity>,
    core: Entity,
    rumble_timer: f32,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_wizard_spell_vfx(
    trigger: On<LocalWizardSpell>,
    arena: Option<Single<&ArenaId>>,
    camera: Query<&Transform, With<GameplayCamera>>,
    mut props: Query<(&Transform, &mut ArenaProp), Without<GameplayCamera>>,
    mut impact: ResMut<Impact>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let Some(vfx_meshes) = vfx_meshes else {
        return;
    };
    let event = trigger.event().0;
    let cam_pos = camera.iter().next().map_or(Vec3::ZERO, |tf| tf.translation);
    let dist_to_cam = cam_pos.distance(event.target);
    let shake_scale = (1.0 - (dist_to_cam / 38.0)).clamp(0.40, 1.0);
    let sand_floor = arena.is_some_and(|a| a.layout().sand_floor);
    let slab_color = if sand_floor {
        Color::srgb(0.74, 0.62, 0.42)
    } else {
        Color::srgb(0.46, 0.44, 0.42)
    };

    match (event.kind, event.phase) {
        (SpellKind::Meteor, SpellPhase::Cast) => {
            let start = event.target + Vec3::new(5.5, 25.0, -4.5);
            let meteor_mat = materials.add(StandardMaterial {
                base_color: brighter(METEOR_COLOR, 7.5),
                unlit: true,
                ..default()
            });
            let core_mat = materials.add(StandardMaterial {
                base_color: brighter(METEOR_CORE_COLOR, 9.0),
                unlit: true,
                ..default()
            });
            let meteor = commands
                .spawn((
                    FallingMeteor {
                        start,
                        target: event.target,
                        age: 0.0,
                        duration: METEOR_IMPACT_DELAY_SECS,
                        ember_timer: 0.0,
                    },
                    Mesh3d(vfx_meshes.meteor_outer.clone()),
                    MeshMaterial3d(meteor_mat),
                    NotShadowCaster,
                    Transform::from_translation(start),
                    DespawnOnExit(PHASE),
                ))
                .id();
            commands.spawn((
                Mesh3d(vfx_meshes.meteor_core.clone()),
                MeshMaterial3d(core_mat),
                NotShadowCaster,
                Transform::default(),
                ChildOf(meteor),
            ));

            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.08,
                Vec3::new(0.8, 0.4, 0.8),
                Vec3::new(METEOR_RADIUS, 0.4, METEOR_RADIUS),
                METEOR_COLOR,
                METEOR_IMPACT_DELAY_SECS,
                3.2,
                true,
            );
            spawn_sky_beam(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target,
                0.35,
                METEOR_COLOR,
                METEOR_IMPACT_DELAY_SECS,
            );
            impact.shake(0.28 * shake_scale);
        }

        (SpellKind::Meteor, SpellPhase::Impact) => {
            impact.shake(0.95 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 1.8,
                METEOR_COLOR,
                68_000.0,
                28.0,
                0.42,
            );

            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.2,
                Vec3::splat(0.6),
                Vec3::splat(METEOR_RADIUS * 1.25),
                METEOR_COLOR,
                0.52,
                0.0,
                false,
            );
            for (i, (end_r, dur, col)) in [
                (METEOR_RADIUS * 1.4, 0.45, METEOR_CORE_COLOR),
                (METEOR_RADIUS * 1.85, 0.65, METEOR_COLOR),
                (METEOR_RADIUS * 2.2, 0.85, VORTEX_COLOR),
            ]
            .into_iter()
            .enumerate()
            {
                spawn_wave(
                    &mut commands,
                    &vfx_meshes,
                    &mut materials,
                    event.target + Vec3::Y * (0.12 + i as f32 * 0.08),
                    Vec3::new(0.8, 0.5, 0.8),
                    Vec3::new(end_r, 0.2, end_r),
                    col,
                    dur,
                    2.5 * (if i % 2 == 0 { 1.0 } else { -1.0 }),
                    true,
                );
            }

            spawn_heaving_slabs(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target,
                slab_color,
                METEOR_COLOR,
            );

            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.4,
                22,
                14.5,
                0.24,
                slab_color,
                false,
                1.4,
                19.0,
            );
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.6,
                20,
                16.0,
                0.15,
                METEOR_CORE_COLOR,
                true,
                0.85,
                11.0,
            );

            blast_arena_props(&mut props, event.target, 13.5, 16.5, 16.0);
        }

        (SpellKind::Vortex, SpellPhase::Cast) => {
            impact.shake(0.45 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 2.5,
                VORTEX_COLOR,
                46_000.0,
                22.0,
                VORTEX_DURATION_SECS,
            );

            let ring_mat = materials.add(StandardMaterial {
                base_color: brighter(VORTEX_COLOR, 4.8),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });
            let accent_mat = materials.add(StandardMaterial {
                base_color: brighter(VORTEX_ACCENT, 5.2),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });
            let core_mat = materials.add(StandardMaterial {
                base_color: brighter(Color::srgba(0.55, 0.22, 0.95, 0.55), 3.6),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });

            let core = commands
                .spawn((
                    Mesh3d(vfx_meshes.vortex_core.clone()),
                    MeshMaterial3d(core_mat),
                    NotShadowCaster,
                    Transform::from_translation(event.target + Vec3::Y * 4.75),
                    DespawnOnExit(PHASE),
                ))
                .id();

            let mut rings = Vec::new();
            for (i, ring_mesh) in vfx_meshes.vortex_rings.iter().enumerate() {
                let frac = i as f32 / 4.0;
                let y = 0.25 + frac * 6.2;
                let ring = commands
                    .spawn((
                        Mesh3d(ring_mesh.clone()),
                        MeshMaterial3d(if i % 2 == 0 {
                            ring_mat.clone()
                        } else {
                            accent_mat.clone()
                        }),
                        NotShadowCaster,
                        Transform::from_translation(event.target + Vec3::Y * y),
                        DespawnOnExit(PHASE),
                    ))
                    .id();
                rings.push(ring);
            }

            commands.spawn((
                VisualVortex {
                    center: event.target,
                    age: 0.0,
                    duration: VORTEX_DURATION_SECS,
                    rings,
                    core,
                    rumble_timer: 0.0,
                },
                DespawnOnExit(PHASE),
            ));

            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.5,
                18,
                8.5,
                0.22,
                slab_color,
                false,
                1.8,
                6.0,
            );
        }

        (SpellKind::Vortex, SpellPhase::Impact) => {
            impact.shake(0.75 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 2.0,
                VORTEX_ACCENT,
                52_000.0,
                24.0,
                0.35,
            );
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.5,
                Vec3::splat(1.0),
                Vec3::splat(VORTEX_RADIUS * 1.35),
                VORTEX_COLOR,
                0.48,
                0.0,
                false,
            );
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 1.5,
                22,
                15.0,
                0.16,
                VORTEX_ACCENT,
                true,
                0.75,
                9.0,
            );
            blast_arena_props(&mut props, event.target, 14.0, 18.0, 12.0);
        }

        (SpellKind::Frostquake, SpellPhase::Cast) => {
            spawn_sky_beam(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target,
                0.65,
                FROST_CORE_COLOR,
                0.42,
            );
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.1,
                Vec3::new(0.6, 0.3, 0.6),
                Vec3::new(FROSTQUAKE_RADIUS, 0.3, FROSTQUAKE_RADIUS),
                FROST_COLOR,
                FROSTQUAKE_IMPACT_DELAY_SECS + 0.25,
                -4.5,
                true,
            );
            impact.shake(0.40 * shake_scale);
        }

        (SpellKind::Frostquake, SpellPhase::Impact) => {
            impact.shake(0.86 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 1.5,
                FROST_COLOR,
                58_000.0,
                26.0,
                0.45,
            );
            spawn_frost_spires(&mut commands, &vfx_meshes, &mut materials, event.target);
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.15,
                Vec3::splat(0.5),
                Vec3::splat(FROSTQUAKE_RADIUS * 1.15),
                FROST_COLOR,
                0.50,
                0.0,
                false,
            );
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.12,
                Vec3::new(1.0, 0.3, 1.0),
                Vec3::new(FROSTQUAKE_RADIUS * 1.65, 0.2, FROSTQUAKE_RADIUS * 1.65),
                FROST_CORE_COLOR,
                0.62,
                3.0,
                true,
            );
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.5,
                24,
                13.5,
                0.18,
                FROST_CORE_COLOR,
                true,
                1.0,
                15.0,
            );
            blast_arena_props(&mut props, event.target, 12.0, 13.5, 11.5);
        }
    }
}

fn spawn_heaving_slabs(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    center: Vec3,
    stone_color: Color,
    glow_color: Color,
) {
    let slab_mesh = vfx_meshes.slab.clone();
    let slab_mat = materials.add(StandardMaterial {
        base_color: stone_color,
        emissive: LinearRgba::from(glow_color) * 0.55,
        perceptual_roughness: 0.85,
        ..default()
    });

    for (ring_idx, (count, radius, lift, tilt, delay_base)) in [
        (5usize, 2.3_f32, 1.65_f32, 0.95_f32, 0.0_f32),
        (7usize, 4.4_f32, 1.15_f32, 0.65_f32, 0.10_f32),
    ]
    .into_iter()
    .enumerate()
    {
        for i in 0..count {
            let angle = (i as f32 / count as f32) * TAU + ring_idx as f32 * 0.42;
            let outward = Vec3::new(angle.cos(), 0.0, angle.sin());
            let base = Vec3::new(
                (center.x + outward.x * radius).clamp(-ARENA_HALF_X + 1.0, ARENA_HALF_X - 1.0),
                center.y - 0.24,
                (center.z + outward.z * radius).clamp(-ARENA_HALF_Z + 1.0, ARENA_HALF_Z - 1.0),
            );
            commands.spawn((
                HeavingSlab {
                    base_pos: base,
                    outward_dir: outward,
                    delay: delay_base + (i % 3) as f32 * 0.03,
                    age: 0.0,
                    duration: 1.05,
                    peak_lift: lift,
                    peak_tilt: tilt,
                    base_yaw: -angle,
                },
                Mesh3d(slab_mesh.clone()),
                MeshMaterial3d(slab_mat.clone()),
                Transform::from_translation(base),
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn spawn_frost_spires(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    center: Vec3,
) {
    let spire_mesh = vfx_meshes.frost_spire.clone();
    let spire_mat = materials.add(StandardMaterial {
        base_color: brighter(FROST_COLOR, 2.4),
        emissive: LinearRgba::from(FROST_CORE_COLOR) * 1.4,
        perceptual_roughness: 0.15,
        metallic: 0.15,
        ..default()
    });
    let mut rng = rand::rng();
    let count = 14usize;
    for i in 0..count {
        let angle = (i as f32 / count as f32) * TAU;
        let ring_r = if i % 2 == 0 {
            rng.random_range(1.6..3.2)
        } else {
            rng.random_range(3.8..5.6)
        };
        let outward = Vec3::new(angle.cos(), 0.0, angle.sin());
        let base = Vec3::new(
            (center.x + outward.x * ring_r).clamp(-ARENA_HALF_X + 0.8, ARENA_HALF_X - 0.8),
            center.y,
            (center.z + outward.z * ring_r).clamp(-ARENA_HALF_Z + 0.8, ARENA_HALF_Z - 0.8),
        );
        let tangent = Vec3::new(-outward.z, 0.0, outward.x);
        let tilt = Quat::from_axis_angle(tangent, rng.random_range(0.22..0.52))
            * Quat::from_rotation_y(rng.random_range(0.0..TAU));
        let height_scale = rng.random_range(0.75..1.35);
        let width_scale = rng.random_range(0.75..1.15);
        commands.spawn((
            FrostSpire {
                base_pos: base,
                tilt_rot: tilt,
                delay: (ring_r / FROSTQUAKE_RADIUS) * 0.18,
                age: 0.0,
                duration: 2.3,
                max_scale: Vec3::new(width_scale, height_scale, width_scale),
            },
            Mesh3d(spire_mesh.clone()),
            MeshMaterial3d(spire_mat.clone()),
            Transform::from_translation(base).with_scale(Vec3::splat(0.01)),
            DespawnOnExit(PHASE),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_wave(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    position: Vec3,
    start_scale: Vec3,
    end_scale: Vec3,
    color: Color,
    duration: f32,
    spin_speed: f32,
    is_ring: bool,
) {
    let mesh = if is_ring {
        vfx_meshes.wave_ring.clone()
    } else {
        vfx_meshes.wave_dome.clone()
    };
    let mat = materials.add(StandardMaterial {
        base_color: brighter(color.with_alpha(0.65), 4.2),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    commands.spawn((
        ExpandingWave {
            age: 0.0,
            duration,
            start_scale,
            end_scale,
            base_color: color,
            spin_speed,
        },
        Mesh3d(mesh),
        MeshMaterial3d(mat),
        NotShadowCaster,
        Transform::from_translation(position).with_scale(start_scale),
        DespawnOnExit(PHASE),
    ));
}

fn spawn_sky_beam(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    target: Vec3,
    radius: f32,
    color: Color,
    duration: f32,
) {
    let beam_h = 28.0;
    let mat = materials.add(StandardMaterial {
        base_color: brighter(color.with_alpha(0.82), 7.0),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    commands.spawn((
        SkyBeam {
            age: 0.0,
            duration,
            base_radius: radius,
            base_color: color,
        },
        Mesh3d(vfx_meshes.sky_beam.clone()),
        MeshMaterial3d(mat),
        NotShadowCaster,
        Transform::from_translation(target + Vec3::Y * (beam_h * 0.5))
            .with_scale(Vec3::new(radius, 1.0, radius)),
        DespawnOnExit(PHASE),
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_debris_burst(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    effect_mats: &mut EffectMaterials,
    center: Vec3,
    count: usize,
    speed: f32,
    size: f32,
    color: Color,
    glowing: bool,
    lifetime: f32,
    gravity: f32,
) {
    let mut rng = rand::rng();
    let mesh = vfx_meshes.debris_cube.clone();
    let mat = if glowing {
        effect_mats.glowing(materials, brighter(color, 5.5))
    } else {
        effect_mats.lit(materials, color, 0.85)
    };
    for _ in 0..count {
        let dir = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(0.35..1.45),
            rng.random_range(-1.0..1.0),
        )
        .normalize_or(Vec3::Y);
        let scale = Vec3::new(
            rng.random_range(0.6..1.5),
            rng.random_range(0.6..1.5),
            rng.random_range(0.6..1.5),
        ) * size;
        commands.spawn((
            SpellDebris {
                velocity: dir * speed * rng.random_range(0.55..1.30),
                angular_vel: Vec3::new(
                    rng.random_range(-12.0..12.0),
                    rng.random_range(-12.0..12.0),
                    rng.random_range(-12.0..12.0),
                ),
                age: 0.0,
                lifetime: lifetime * rng.random_range(0.70..1.25),
                gravity,
                base_scale: scale,
            },
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(center).with_scale(scale),
            DespawnOnExit(PHASE),
        ));
    }
}

pub(super) fn step_spell_debris(
    time: Res<Time>,
    mut debris: Query<(Entity, &mut SpellDebris, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut d, mut tf) in &mut debris {
        d.age += dt;
        if d.age >= d.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        d.velocity.y -= d.gravity * dt;
        tf.translation += d.velocity * dt;
        tf.rotation *= Quat::from_scaled_axis(d.angular_vel * dt);
        if tf.translation.y < 0.12 {
            tf.translation.y = 0.12;
            d.velocity.y = d.velocity.y.abs() * 0.40;
            d.velocity.x *= 0.75;
            d.velocity.z *= 0.75;
        }
        let remain = (1.0 - d.age / d.lifetime).clamp(0.0, 1.0);
        tf.scale = d.base_scale * remain.sqrt();
    }
}

pub(super) fn step_heaving_slabs(
    time: Res<Time>,
    mut slabs: Query<(Entity, &mut HeavingSlab, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut slab, mut tf) in &mut slabs {
        slab.age += dt;
        let active_age = slab.age - slab.delay;
        if active_age < 0.0 {
            continue;
        }
        if active_age >= slab.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (active_age / slab.duration).clamp(0.0, 1.0);
        let heave = if u < 0.25 {
            let t = u / 0.25;
            1.0 - (1.0 - t).powi(3)
        } else {
            let t = (u - 0.25) / 0.75;
            1.0 - t * t
        };
        tf.translation =
            slab.base_pos + Vec3::Y * (heave * slab.peak_lift) + slab.outward_dir * (heave * 0.35);
        let tilt_axis = Vec3::new(-slab.outward_dir.z, 0.0, slab.outward_dir.x);
        tf.rotation = Quat::from_axis_angle(tilt_axis, heave * slab.peak_tilt)
            * Quat::from_rotation_y(slab.base_yaw);
    }
}

pub(super) fn step_frost_spires(
    time: Res<Time>,
    mut spires: Query<(Entity, &mut FrostSpire, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut spire, mut tf) in &mut spires {
        spire.age += dt;
        let active = spire.age - spire.delay;
        if active < 0.0 {
            continue;
        }
        if active >= spire.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (active / spire.duration).clamp(0.0, 1.0);
        let growth = if u < 0.12 {
            let t = u / 0.12;
            1.0 - (1.0 - t).powi(3)
        } else if u > 0.78 {
            ((1.0 - u) / 0.22).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let scale = spire.max_scale * growth.max(0.01);
        tf.scale = scale;
        tf.rotation = spire.tilt_rot;
        tf.translation = spire.base_pos + Vec3::Y * (1.25 * scale.y);
    }
}

pub(super) fn step_falling_meteors(
    time: Res<Time>,
    mut meteors: Query<(Entity, &mut FallingMeteor, &mut Transform)>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut meteor, mut tf) in &mut meteors {
        meteor.age += dt;
        if meteor.age >= meteor.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let t = (meteor.age / meteor.duration).clamp(0.0, 1.0);
        let eased = t * t;
        tf.translation = meteor.start.lerp(meteor.target + Vec3::Y * 0.4, eased);
        tf.rotation *= Quat::from_euler(EulerRot::XYZ, dt * 8.0, dt * 6.0, dt * 5.0);

        meteor.ember_timer -= dt;
        if meteor.ember_timer <= 0.0 {
            meteor.ember_timer = 0.04;
            if let Some(vfx_meshes) = vfx_meshes.as_deref() {
                spawn_debris_burst(
                    &mut commands,
                    vfx_meshes,
                    &mut materials,
                    &mut effect_mats,
                    tf.translation,
                    3,
                    4.0,
                    0.16,
                    METEOR_CORE_COLOR,
                    true,
                    0.32,
                    2.0,
                );
            }
        }
    }
}

pub(super) fn step_expanding_waves(
    time: Res<Time>,
    mut waves: Query<(
        Entity,
        &mut ExpandingWave,
        &mut Transform,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut wave, mut tf, mat_handle) in &mut waves {
        wave.age += dt;
        if wave.age >= wave.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (wave.age / wave.duration).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - u).powi(3);
        tf.scale = wave.start_scale.lerp(wave.end_scale, ease);
        if wave.spin_speed.abs() > 1e-3 {
            tf.rotation *= Quat::from_rotation_y(wave.spin_speed * dt);
        }
        if let Some(mut mat) = materials.get_mut(&mat_handle.0) {
            let alpha = (1.0 - u).powi(2) * 0.72;
            mat.base_color = brighter(wave.base_color.with_alpha(alpha), 4.2);
        }
    }
}

pub(super) fn step_sky_beams(
    time: Res<Time>,
    mut beams: Query<(
        Entity,
        &mut SkyBeam,
        &mut Transform,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut beam, mut tf, mat_handle) in &mut beams {
        beam.age += dt;
        if beam.age >= beam.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (beam.age / beam.duration).clamp(0.0, 1.0);
        let r = beam.base_radius * (1.0 - u * 0.75);
        tf.scale = Vec3::new(r, 1.0, r);
        if let Some(mut mat) = materials.get_mut(&mat_handle.0) {
            mat.base_color = brighter(beam.base_color.with_alpha((1.0 - u) * 0.85), 7.0);
        }
    }
}

pub(super) fn step_visual_vortices(
    time: Res<Time>,
    camera: Query<&Transform, With<GameplayCamera>>,
    mut impact: ResMut<Impact>,
    mut vortices: Query<(Entity, &mut VisualVortex)>,
    mut transforms: Query<&mut Transform, Without<GameplayCamera>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let elapsed = time.elapsed_secs();
    let cam_pos = camera.iter().next().map_or(Vec3::ZERO, |tf| tf.translation);

    for (entity, mut vortex) in &mut vortices {
        vortex.age += dt;
        if vortex.age >= vortex.duration {
            commands.entity(vortex.core).despawn();
            for ring in &vortex.rings {
                commands.entity(*ring).despawn();
            }
            commands.entity(entity).despawn();
            continue;
        }
        let u = (vortex.age / vortex.duration).clamp(0.0, 1.0);
        let envelope = if u < 0.12 {
            u / 0.12
        } else if u > 0.88 {
            (1.0 - u) / 0.12
        } else {
            1.0
        };

        if let Ok(mut core_tf) = transforms.get_mut(vortex.core) {
            core_tf.rotation = Quat::from_rotation_y(elapsed * 7.0);
            let pulse = (0.85 + 0.25 * (elapsed * 11.0).sin()) * envelope.max(0.05);
            core_tf.scale = Vec3::new(pulse, envelope.max(0.05), pulse);
        }

        for (i, &ring_entity) in vortex.rings.iter().enumerate() {
            if let Ok(mut ring_tf) = transforms.get_mut(ring_entity) {
                let frac = i as f32 / 4.0;
                let spin = if i % 2 == 0 { 5.5 } else { -4.5 };
                let bob = (elapsed * 4.5 + i as f32 * 1.1).sin() * 0.45;
                ring_tf.translation = vortex.center + Vec3::Y * (0.35 + frac * 6.0 + bob);
                ring_tf.rotation = Quat::from_rotation_y(elapsed * spin)
                    * Quat::from_rotation_x(0.14 * (elapsed * 3.0 + i as f32).sin());
                ring_tf.scale = Vec3::splat(envelope.max(0.05));
            }
        }

        vortex.rumble_timer -= dt;
        if vortex.rumble_timer <= 0.0 {
            vortex.rumble_timer = 0.22;
            let dist = cam_pos.distance(vortex.center);
            if dist < 24.0 {
                let strength = (1.0 - dist / 24.0) * 0.34;
                impact.shake(strength);
            }
        }
    }
}
