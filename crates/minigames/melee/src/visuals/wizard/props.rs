//! Interactive loose courtyard props (barrels, crates, stone rubble) that physically explode
//! skyward, orbit inside gravity vortices, bounce off arena walls, and settle back down.

use bevy::prelude::*;
use rand::RngExt;

use super::spells::VisualVortex;
use crate::PHASE;
use crate::arena::ArenaId;
use crate::config::{ARENA_HALF_X, ARENA_HALF_Z, VORTEX_RADIUS};
use smocka_shared::camera::GameplayCamera;

const PROP_GRAVITY: f32 = 19.5;
const PROP_BOUNCE: f32 = 0.42;
const PROP_FRICTION: f32 = 0.78;
const PROP_WALL_MARGIN: f32 = 0.6;

/// Loose courtyard prop (barrel, crate, stone rubble) that physically reacts to wizard spells.
#[derive(Component)]
pub(super) struct ArenaProp {
    velocity: Vec3,
    angular_vel: Vec3,
    half_height: f32,
    home: Vec3,
    idle_secs: f32,
}

/// Scatter loose barrels, crates, and stone rubble around the arena courtyard for spells to fling.
pub(super) fn spawn_arena_props(
    arena: Option<Single<&ArenaId, Added<ArenaId>>>,
    existing: Query<Entity, With<ArenaProp>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(arena) = arena else {
        return;
    };
    for e in &existing {
        commands.entity(e).despawn();
    }

    let layout = arena.layout();
    let wood_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.42, 0.27, 0.15),
        perceptual_roughness: 0.88,
        ..default()
    });
    let crate_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.54, 0.38, 0.22),
        perceptual_roughness: 0.85,
        ..default()
    });
    let stone_mat = materials.add(StandardMaterial {
        base_color: if layout.sand_floor {
            Color::srgb(0.70, 0.58, 0.40)
        } else {
            Color::srgb(0.48, 0.46, 0.44)
        },
        perceptual_roughness: 0.92,
        ..default()
    });

    let barrel_mesh = meshes.add(Cylinder::new(0.28, 0.76).mesh().resolution(10));
    let crate_mesh = meshes.add(Cuboid::new(0.62, 0.62, 0.62));
    let boulder_mesh = meshes.add(Sphere::new(0.32).mesh().ico(0).unwrap());
    let plank_mesh = meshes.add(Cuboid::new(1.15, 0.10, 0.24));

    // Deterministic ring of props scattered across open courtyard spaces (away from spawn spots).
    let spots: [(f32, f32, usize); 28] = [
        (-13.2, -13.2, 0),
        (-12.3, -13.6, 1),
        (13.2, -13.2, 0),
        (12.4, -12.6, 2),
        (-13.2, 13.2, 1),
        (-12.4, 12.6, 3),
        (13.2, 13.2, 0),
        (12.6, 12.2, 1),
        (-13.8, -4.5, 2),
        (-13.6, 4.5, 0),
        (13.8, -4.5, 1),
        (13.6, 4.5, 2),
        (-4.8, -13.8, 0),
        (4.8, -13.8, 1),
        (-4.8, 13.8, 2),
        (4.8, 13.8, 0),
        (-6.2, -5.8, 2),
        (6.2, -5.8, 3),
        (-6.2, 5.8, 1),
        (6.2, 5.8, 2),
        (-10.5, -1.8, 3),
        (10.5, 1.8, 0),
        (-1.8, -10.5, 2),
        (1.8, 10.5, 1),
        (-5.2, 0.0, 2),
        (5.2, 0.0, 2),
        (0.0, -5.2, 3),
        (0.0, 5.2, 3),
    ];

    for (idx, (x, z, kind)) in spots.into_iter().enumerate() {
        let (mesh, mat, half_h) = match kind % 4 {
            0 => (barrel_mesh.clone(), wood_mat.clone(), 0.38),
            1 => (crate_mesh.clone(), crate_mat.clone(), 0.31),
            2 => (boulder_mesh.clone(), stone_mat.clone(), 0.28),
            _ => (plank_mesh.clone(), wood_mat.clone(), 0.06),
        };
        let home = Vec3::new(x, half_h, z);
        let yaw = (idx as f32) * 1.13;
        commands.spawn((
            ArenaProp {
                velocity: Vec3::ZERO,
                angular_vel: Vec3::ZERO,
                half_height: half_h,
                home,
                idle_secs: 0.0,
            },
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_translation(home).with_rotation(Quat::from_rotation_y(yaw)),
            DespawnOnExit(PHASE),
        ));
    }
}

pub(super) fn blast_arena_props(
    props: &mut Query<(&Transform, &mut ArenaProp), Without<GameplayCamera>>,
    center: Vec3,
    radius: f32,
    horiz_power: f32,
    up_power: f32,
) {
    let mut rng = rand::rng();
    for (tf, mut prop) in props.iter_mut() {
        let diff = tf.translation - center;
        let dist = diff.with_y(0.0).length();
        if dist > radius {
            continue;
        }
        let falloff = (1.0 - dist / radius).clamp(0.35, 1.0);
        let dir = diff.with_y(0.0).try_normalize().unwrap_or_else(|| {
            Vec3::new(
                rng.random_range(-1.0..1.0),
                0.0,
                rng.random_range(-1.0..1.0),
            )
            .normalize_or(Vec3::X)
        });
        prop.velocity += dir * (horiz_power * falloff * rng.random_range(0.75..1.25))
            + Vec3::Y * (up_power * falloff * rng.random_range(0.70..1.25));
        prop.angular_vel = Vec3::new(
            rng.random_range(-10.0..10.0),
            rng.random_range(-10.0..10.0),
            rng.random_range(-10.0..10.0),
        );
        prop.idle_secs = 0.0;
    }
}

pub(super) fn step_arena_props(
    time: Res<Time>,
    vortices: Query<&VisualVortex>,
    mut props: Query<(&mut ArenaProp, &mut Transform)>,
) {
    let dt = time.delta_secs();
    let max_x = ARENA_HALF_X - PROP_WALL_MARGIN;
    let max_z = ARENA_HALF_Z - PROP_WALL_MARGIN;

    for (mut prop, mut tf) in &mut props {
        let mut in_vortex = false;
        for vortex in &vortices {
            let to_center = (vortex.center - tf.translation).with_y(0.0);
            let dist = to_center.length();
            if dist < VORTEX_RADIUS * 1.75 {
                in_vortex = true;
                let inward = to_center.try_normalize().unwrap_or(Vec3::X);
                let tangent = Vec3::new(-inward.z, 0.0, inward.x);
                let desired_radius = 2.0 + (tf.translation.y * 0.35).min(3.5);
                let radial_push = (dist - desired_radius) * 5.5;
                let lift = (6.2 - tf.translation.y).clamp(-2.0, 12.0);
                let target_vel = inward * radial_push + tangent * 12.0 + Vec3::Y * lift;
                prop.velocity = prop.velocity.lerp(target_vel, (dt * 6.0).min(1.0));
                prop.angular_vel += Vec3::new(2.0, 5.0, 3.0) * dt;
                prop.idle_secs = 0.0;
            }
        }

        if !in_vortex && (tf.translation.y > prop.half_height + 0.01 || prop.velocity.y > 0.01) {
            prop.velocity.y -= PROP_GRAVITY * dt;
        }

        if prop.velocity.length_squared() > 1e-4 {
            tf.translation += prop.velocity * dt;
            tf.rotation *= Quat::from_scaled_axis(prop.angular_vel * dt);
            prop.idle_secs = 0.0;

            if tf.translation.y < prop.half_height {
                tf.translation.y = prop.half_height;
                if prop.velocity.y < -1.2 {
                    prop.velocity.y = -prop.velocity.y * PROP_BOUNCE;
                } else {
                    prop.velocity.y = 0.0;
                }
                prop.velocity.x *= PROP_FRICTION;
                prop.velocity.z *= PROP_FRICTION;
                prop.angular_vel *= 0.72;
            }
            if tf.translation.x.abs() > max_x {
                tf.translation.x = tf.translation.x.clamp(-max_x, max_x);
                prop.velocity.x = -prop.velocity.x * 0.55;
            }
            if tf.translation.z.abs() > max_z {
                tf.translation.z = tf.translation.z.clamp(-max_z, max_z);
                prop.velocity.z = -prop.velocity.z * 0.55;
            }

            if !in_vortex
                && tf.translation.y <= prop.half_height + 0.02
                && prop.velocity.length_squared() < 0.08
            {
                prop.velocity = Vec3::ZERO;
                prop.angular_vel = Vec3::ZERO;
            }
        } else {
            prop.idle_secs += dt;
            if prop.idle_secs > 18.0 && tf.translation.distance(prop.home) > 12.0 {
                tf.translation = prop.home;
                tf.rotation = Quat::IDENTITY;
                prop.idle_secs = 0.0;
            }
        }
    }
}
