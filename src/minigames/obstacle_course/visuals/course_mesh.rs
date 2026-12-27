//! Procedural 3D mesh builder and deterministic obstacle animation for Obstacle Course:
//! candy-colored platforms, checkered start/finish plazas, cyan boost chevrons, striped
//! conveyors, magenta trampoline pads, glowing checkpoint arches, moving platforms, spinning
//! turntables, sweeper beams, wall pistons, swinging pendulum hammers, and bumper pillars.

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use crate::minigames::countdown::StartTick;
use crate::minigames::lighting::brighter;
use crate::minigames::model::Model;
use crate::minigames::obstacle_course::PHASE;
use crate::minigames::obstacle_course::course::{
    BuiltCourse, Hazard, Platform, PlatformKind, PlatformShape, oscillating_pose, pendulum_pose,
    rotor_angle,
};
use crate::minigames::obstacle_course::course_input::CourseInput;
use crate::minigames::obstacle_course::movement::run_elapsed_seconds;
use crate::minigames::obstacle_course::runner::RunnerState;

/// Marker ensuring the course 3D meshes are built once per run.
#[derive(Resource, Default)]
struct CourseBuilt(bool);

/// Animated moving platform or spinning turntable synced from deterministic `run_time`.
#[derive(Component)]
struct AnimatedPlatform(Platform);

/// Animated hazard synced from deterministic `run_time`.
#[derive(Component)]
struct AnimatedHazard(Hazard);

/// Glowing light bar on a checkpoint arch that turns emerald green once the local runner crosses it.
#[derive(Component)]
struct CheckpointBeacon {
    index: u8,
    activated: bool,
}

pub(super) struct CourseMeshPlugin;

impl Plugin for CourseMeshPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CourseBuilt>();
        app.add_systems(OnExit(PHASE), |mut built: ResMut<CourseBuilt>| {
            built.0 = false;
        });
        app.add_systems(
            Update,
            (
                build_course_visuals,
                animate_platforms_and_hazards,
                update_checkpoint_beacons,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn palette_color(variant: u8) -> Color {
    match variant % 4 {
        0 => Color::srgb(0.24, 0.72, 0.94), // sky cyan
        1 => Color::srgb(0.98, 0.56, 0.24), // sunny coral
        2 => Color::srgb(0.56, 0.42, 0.94), // playful violet
        _ => Color::srgb(0.24, 0.80, 0.58), // mint teal
    }
}

fn build_course_visuals(
    course: Option<Single<&BuiltCourse>>,
    mut built: ResMut<CourseBuilt>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    if built.0 {
        return;
    }
    let Some(course) = course else {
        return;
    };
    built.0 = true;

    let mut solid = Model::default();
    let mut glowing = Model::default();

    for &platform in &course.platforms {
        match platform.kind {
            PlatformKind::Moving { .. } | PlatformKind::Turntable { .. } => {
                spawn_animated_platform(platform, &mut meshes, &mut materials, &mut commands);
            }
            _ => {
                add_static_platform(&mut solid, &mut glowing, platform);
            }
        }
    }

    // Checkpoint arches (each gets its own beacon entity so it lights up green on crossing).
    let amber_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgb(1.0, 0.76, 0.20), 2.4),
        unlit: true,
        ..default()
    });
    let beacon_mesh = meshes.add(Cuboid::new(8.2, 0.22, 0.26));
    for cp in &course.checkpoints {
        if cp.index == 0 {
            continue;
        }
        let arch_col = Color::srgb(0.95, 0.96, 0.98);
        for side in [-4.2_f32, 4.2] {
            solid.add(
                Cylinder::new(0.24, 4.0).mesh().resolution(12),
                arch_col,
                Transform::from_xyz(side, cp.y + 2.0, cp.z),
            );
        }
        solid.add(
            Cuboid::new(8.8, 0.42, 0.42),
            arch_col,
            Transform::from_xyz(0.0, cp.y + 4.1, cp.z),
        );
        commands.spawn((
            CheckpointBeacon {
                index: cp.index,
                activated: false,
            },
            Mesh3d(beacon_mesh.clone()),
            MeshMaterial3d(amber_mat.clone()),
            NotShadowCaster,
            Transform::from_xyz(0.0, cp.y + 3.85, cp.z),
            DespawnOnExit(PHASE),
        ));
    }

    // Grand golden finish arch.
    let fz = course.finish_z;
    let fy = course.finish_y;
    let gold = Color::srgb(0.98, 0.78, 0.18);
    for side in [-5.1_f32, 5.1] {
        solid.add(
            Cylinder::new(0.35, 5.2).mesh().resolution(14),
            gold,
            Transform::from_xyz(side, fy + 2.6, fz),
        );
    }
    solid.add(
        Cuboid::new(10.8, 0.75, 0.65),
        gold,
        Transform::from_xyz(0.0, fy + 5.2, fz),
    );
    glowing.add(
        Cuboid::new(9.8, 0.26, 0.70),
        brighter(Color::srgb(1.0, 0.92, 0.35), 2.5),
        Transform::from_xyz(0.0, fy + 5.2, fz),
    );

    // Static bumper pillars & animated hazards.
    for &hazard in &course.hazards {
        match hazard {
            Hazard::Bumper {
                base,
                radius,
                height,
            } => {
                solid.add(
                    Cylinder::new(radius, height).mesh().resolution(18),
                    Color::srgb(0.95, 0.24, 0.42),
                    Transform::from_translation(base + Vec3::Y * (height * 0.5)),
                );
                glowing.add(
                    Cylinder::new(radius + 0.02, 0.14).mesh().resolution(18),
                    brighter(Color::srgb(1.0, 0.88, 0.24), 2.2),
                    Transform::from_translation(base + Vec3::Y * (height * 0.65)),
                );
            }
            _ => {
                spawn_animated_hazard(hazard, &mut meshes, &mut materials, &mut commands);
            }
        }
    }

    let solid_mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.45,
        reflectance: 0.40,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(solid.build())),
        MeshMaterial3d(solid_mat),
        Transform::default(),
        DespawnOnExit(PHASE),
    ));

    if !glowing.positions.is_empty() {
        let glow_mat = materials.add(StandardMaterial {
            unlit: true,
            ..default()
        });
        commands.spawn((
            Mesh3d(meshes.add(glowing.build())),
            MeshMaterial3d(glow_mat),
            NotShadowCaster,
            Transform::default(),
            DespawnOnExit(PHASE),
        ));
    }
}

fn add_static_platform(solid: &mut Model, glowing: &mut Model, platform: Platform) {
    let PlatformShape::Box { half_size } = platform.shape else {
        return;
    };
    let size = half_size * 2.0;
    let tf = if let PlatformKind::Slide { slope_z } = platform.kind {
        let len_z = (size.z * size.z + (slope_z * size.z).powi(2)).sqrt();
        let rot = Quat::from_rotation_x((-slope_z).atan());
        solid.add(
            Cuboid::new(size.x, size.y, len_z),
            Color::srgb(0.42, 0.88, 0.98),
            Transform::from_translation(platform.center).with_rotation(rot),
        );
        return;
    } else {
        Transform::from_translation(platform.center)
    };

    let body_col = match platform.kind {
        PlatformKind::Start => Color::srgb(0.24, 0.62, 0.94),
        PlatformKind::Checkpoint { .. } => Color::srgb(0.92, 0.94, 0.97),
        PlatformKind::Finish => Color::srgb(0.98, 0.86, 0.28),
        PlatformKind::Conveyor { .. } => Color::srgb(0.22, 0.24, 0.30),
        PlatformKind::BoostPad { .. } => Color::srgb(0.12, 0.36, 0.50),
        PlatformKind::BouncePad { .. } => Color::srgb(0.92, 0.22, 0.68),
        _ => palette_color(platform.color_variant),
    };

    // Main platform deck + crisp white side trim cleanly below the top face (no Z-fighting).
    solid.add(Cuboid::from_size(size), body_col, tf);
    solid.add(
        Cuboid::new(size.x + 0.08, 0.07, size.z + 0.08),
        Color::srgb(0.96, 0.97, 0.99),
        Transform::from_translation(platform.center + Vec3::Y * (half_size.y - 0.065)),
    );

    let top_y = platform.center.y + half_size.y + 0.015;
    match platform.kind {
        PlatformKind::Finish | PlatformKind::Start => {
            // Checkered stripe band across the plaza.
            let cols = (size.x as usize).max(4);
            let tile = size.x / cols as f32;
            for i in 0..cols {
                for row in 0..2 {
                    let dark = (i + row).is_multiple_of(2);
                    let x = platform.center.x - half_size.x + (i as f32 + 0.5) * tile;
                    let z = platform.center.z + half_size.z - 1.2 - row as f32 * 0.9;
                    solid.add(
                        Cuboid::new(tile * 0.96, 0.02, 0.86),
                        if dark {
                            Color::srgb(0.12, 0.14, 0.18)
                        } else {
                            Color::WHITE
                        },
                        Transform::from_xyz(x, top_y, z),
                    );
                }
            }
        }
        PlatformKind::Conveyor { .. } => {
            let stripes = (size.z / 1.4).round() as usize;
            for i in 0..stripes {
                let z =
                    platform.center.z - half_size.z + (i as f32 + 0.5) * (size.z / stripes as f32);
                glowing.add(
                    Cuboid::new(size.x * 0.72, 0.02, 0.24),
                    brighter(Color::srgb(0.98, 0.42, 0.24), 2.1),
                    Transform::from_xyz(platform.center.x, top_y, z),
                );
            }
        }
        PlatformKind::BoostPad { .. } => {
            let stripes = (size.z / 1.6).round() as usize;
            for i in 0..stripes {
                let z =
                    platform.center.z - half_size.z + (i as f32 + 0.5) * (size.z / stripes as f32);
                glowing.add(
                    Cuboid::new(size.x * 0.68, 0.02, 0.24),
                    brighter(Color::srgb(0.18, 0.96, 1.0), 2.4),
                    Transform::from_xyz(platform.center.x, top_y, z),
                );
            }
        }
        PlatformKind::BouncePad { .. } => {
            glowing.add(
                Cylinder::new(half_size.x.min(half_size.z) * 0.68, 0.05)
                    .mesh()
                    .resolution(20),
                brighter(Color::srgb(1.0, 0.36, 0.84), 2.3),
                Transform::from_xyz(platform.center.x, top_y + 0.02, platform.center.z),
            );
        }
        _ => {}
    }
}

fn spawn_animated_platform(
    platform: Platform,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    commands: &mut Commands,
) {
    let mut model = Model::default();
    match platform.shape {
        PlatformShape::Box { half_size } => {
            model.add(
                Cuboid::from_size(half_size * 2.0),
                Color::srgb(0.98, 0.74, 0.18),
                Transform::IDENTITY,
            );
            model.add(
                Cuboid::new(half_size.x * 2.04, 0.07, half_size.z * 2.04),
                Color::WHITE,
                Transform::from_xyz(0.0, half_size.y - 0.065, 0.0),
            );
        }
        PlatformShape::Disc {
            radius,
            half_height,
        } => {
            model.add(
                Cylinder::new(radius, half_height * 2.0)
                    .mesh()
                    .resolution(28),
                palette_color(platform.color_variant),
                Transform::IDENTITY,
            );
            // Cross-stripes on top so turntable rotation is unmistakably clear!
            model.add(
                Cuboid::new(radius * 1.9, 0.03, 0.36),
                Color::WHITE,
                Transform::from_xyz(0.0, half_height + 0.01, 0.0),
            );
            model.add(
                Cuboid::new(0.36, 0.03, radius * 1.9),
                Color::WHITE,
                Transform::from_xyz(0.0, half_height + 0.01, 0.0),
            );
        }
    }
    let mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.42,
        ..default()
    });
    commands.spawn((
        AnimatedPlatform(platform),
        Mesh3d(meshes.add(model.build())),
        MeshMaterial3d(mat),
        Transform::from_translation(platform.center),
        DespawnOnExit(PHASE),
    ));
}

fn spawn_animated_hazard(
    hazard: Hazard,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    commands: &mut Commands,
) {
    let mut model = Model::default();
    let initial_tf = match hazard {
        Hazard::Sweeper {
            pivot,
            half_length,
            half_width,
            half_height,
            ..
        } => {
            model.add(
                Cylinder::new(0.42, half_height * 3.0).mesh().resolution(14),
                Color::srgb(0.22, 0.24, 0.30),
                Transform::IDENTITY,
            );
            model.add(
                Cuboid::new(half_length * 2.0, half_height * 2.0, half_width * 2.0),
                Color::srgb(0.98, 0.80, 0.16),
                Transform::IDENTITY,
            );
            for end in [-1.0_f32, 1.0] {
                model.add(
                    Cuboid::new(0.45, half_height * 2.1, half_width * 2.1),
                    Color::srgb(0.92, 0.22, 0.22),
                    Transform::from_xyz(end * (half_length - 0.22), 0.0, 0.0),
                );
            }
            Transform::from_translation(pivot)
        }
        Hazard::Piston {
            retracted,
            half_size,
            ..
        } => {
            model.add(
                Cuboid::from_size(half_size * 2.0),
                Color::srgb(0.96, 0.36, 0.22),
                Transform::IDENTITY,
            );
            model.add(
                Cuboid::new(half_size.x * 2.04, 0.18, half_size.z * 2.04),
                Color::srgb(1.0, 0.88, 0.26),
                Transform::IDENTITY,
            );
            Transform::from_translation(retracted)
        }
        Hazard::Pendulum {
            anchor,
            arm_length,
            bob_radius,
            ..
        } => {
            // Pivot at local origin; arm hangs down along -Y to `-arm_length`.
            model.add(
                Cylinder::new(0.10, arm_length).mesh().resolution(10),
                Color::srgb(0.75, 0.78, 0.84),
                Transform::from_xyz(0.0, -arm_length * 0.5, 0.0),
            );
            model.add(
                Cylinder::new(bob_radius, bob_radius * 1.9)
                    .mesh()
                    .resolution(16),
                Color::srgb(0.94, 0.20, 0.28),
                Transform::from_xyz(0.0, -arm_length, 0.0)
                    .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
            );
            model.add(
                Sphere::new(bob_radius * 0.75).mesh().ico(2).unwrap(),
                Color::srgb(1.0, 0.84, 0.22),
                Transform::from_xyz(0.0, -arm_length, 0.0),
            );
            Transform::from_translation(anchor)
        }
        Hazard::Bumper { .. } => return,
    };

    let mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.38,
        ..default()
    });
    commands.spawn((
        AnimatedHazard(hazard),
        Mesh3d(meshes.add(model.build())),
        MeshMaterial3d(mat),
        initial_tf,
        DespawnOnExit(PHASE),
    ));
}

fn animate_platforms_and_hazards(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    start: Option<Single<&StartTick>>,
    mut platforms: Query<(&AnimatedPlatform, &mut Transform), Without<AnimatedHazard>>,
    mut hazards: Query<(&AnimatedHazard, &mut Transform), Without<AnimatedPlatform>>,
) {
    let run_time = start.map_or(0.0, |s| {
        run_elapsed_seconds(**s, timeline.tick(), fixed.timestep())
    });

    for (AnimatedPlatform(p), mut tf) in &mut platforms {
        let (center, _, omega_y) = p.pose_at(run_time);
        tf.translation = center;
        if omega_y.abs() > 1e-4 {
            tf.rotation = Quat::from_rotation_y(rotor_angle(omega_y, 0.0, run_time));
        }
    }

    for (AnimatedHazard(h), mut tf) in &mut hazards {
        match *h {
            Hazard::Sweeper {
                pivot,
                omega,
                phase,
                ..
            } => {
                tf.translation = pivot;
                tf.rotation = Quat::from_rotation_y(rotor_angle(omega, phase, run_time));
            }
            Hazard::Piston {
                retracted,
                extended,
                speed,
                phase,
                ..
            } => {
                let (pos, _) = oscillating_pose(retracted, extended, speed, phase, run_time);
                tf.translation = pos;
            }
            Hazard::Pendulum {
                anchor,
                arm_length,
                max_angle,
                speed,
                phase,
                ..
            } => {
                let (angle, _, _) =
                    pendulum_pose(anchor, arm_length, max_angle, speed, phase, run_time);
                tf.translation = anchor;
                tf.rotation = Quat::from_rotation_z(angle);
            }
            Hazard::Bumper { .. } => {}
        }
    }
}

fn update_checkpoint_beacons(
    own_runner: Query<&RunnerState, With<InputMarker<CourseInput>>>,
    mut beacons: Query<(&mut CheckpointBeacon, &mut MeshMaterial3d<StandardMaterial>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut green_mat: Local<Option<Handle<StandardMaterial>>>,
) {
    let Some(state) = own_runner.iter().next() else {
        return;
    };
    for (mut beacon, mut mat) in &mut beacons {
        if !beacon.activated && state.checkpoint >= beacon.index {
            beacon.activated = true;
            let handle = green_mat.get_or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: brighter(Color::srgb(0.18, 0.96, 0.42), 2.5),
                    unlit: true,
                    ..default()
                })
            });
            mat.0 = handle.clone();
        }
    }
}
