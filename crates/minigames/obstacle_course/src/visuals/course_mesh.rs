//! Procedural 3D platform builder, Blender `.glb` hazards & arches, animated sky backdrop, and
//! deterministic obstacle animation for Obstacle Course.

use std::f32::consts::{FRAC_PI_4, PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::props::{
    PENDULUM_ANCHOR_HEIGHT, PropScenes, attach_pendulum_hammer, attach_piston_ram,
    attach_sweeper_beam, load_props, spawn_bumper, spawn_checkpoint_arch, spawn_crowd_blimp,
    spawn_finish_arch, spawn_floating_island, spawn_hot_air_balloon, spawn_pendulum_frame,
    spawn_piston_housing,
};
use crate::PHASE;
use crate::course::{
    BuiltCourse, Hazard, Platform, PlatformKind, PlatformShape, oscillating_pose, pendulum_pose,
    rotor_angle,
};
use crate::course_input::CourseInput;
use crate::movement::run_elapsed_seconds;
use crate::runner::RunnerState;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};

/// Marker ensuring the course 3D meshes are built once per run.
#[derive(Resource, Default)]
struct CourseBuilt(bool);

/// Animated moving platform or spinning turntable synced from deterministic `run_time`.
#[derive(Component)]
struct AnimatedPlatform(Platform);

/// Animated hazard synced from deterministic `run_time`.
#[derive(Component)]
struct AnimatedHazard(Hazard);

/// Gently bobbing / drifting sky backdrop prop (floating island, hot-air balloon, crowd blimp).
#[derive(Component)]
struct SkyBackdropMotion {
    base_pos: Vec3,
    base_yaw: f32,
    bob_amp: f32,
    bob_speed: f32,
    drift_z: f32,
    spin_speed: f32,
    phase: f32,
}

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
        app.add_systems(OnEnter(PHASE), load_props);
        app.add_systems(
            OnExit(PHASE),
            |mut built: ResMut<CourseBuilt>, mut commands: Commands| {
                built.0 = false;
                commands.remove_resource::<PropScenes>();
            },
        );
        app.add_systems(
            Update,
            (
                build_course_visuals,
                animate_platforms_and_hazards,
                animate_sky_backdrop,
                update_checkpoint_beacons,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

/// Vibrant platform palette designed to pop cleanly against the bright blue sky.
fn palette_color(variant: u8) -> Color {
    match variant % 4 {
        0 => Color::srgb(0.98, 0.44, 0.22), // sunny coral-tangerine
        1 => Color::srgb(0.98, 0.66, 0.16), // warm mango-amber
        2 => Color::srgb(0.56, 0.34, 0.94), // playful royal violet
        _ => Color::srgb(0.16, 0.78, 0.56), // crisp emerald mint
    }
}

#[allow(clippy::too_many_arguments)]
fn build_course_visuals(
    course: Option<Single<&BuiltCourse>>,
    mut built: ResMut<CourseBuilt>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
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

    let fallback_mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.42,
        reflectance: 0.38,
        ..default()
    });

    // Checkpoint inflatable gates (each gets its own beacon light bar turning emerald on crossing).
    let amber_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgb(1.0, 0.76, 0.20), 2.4),
        unlit: true,
        ..default()
    });
    let beacon_mesh = meshes.add(Cuboid::new(7.7, 0.22, 0.28));
    for cp in &course.checkpoints {
        if cp.index == 0 {
            continue;
        }
        spawn_checkpoint_arch(
            Vec3::new(0.0, cp.y, cp.z),
            &assets,
            &mut meshes,
            &fallback_mat,
            &mut commands,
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

    // Grand crowned golden Finish Arch.
    spawn_finish_arch(
        Vec3::new(0.0, course.finish_y, course.finish_z),
        &assets,
        &mut meshes,
        &fallback_mat,
        &mut commands,
    );

    // GLB hazards (bumper pillars, sweepers, wall pistons + side housings, pendulum hammers + frames).
    for &hazard in &course.hazards {
        match hazard {
            Hazard::Bumper {
                base,
                radius,
                height,
            } => {
                spawn_bumper(
                    base,
                    radius,
                    height,
                    &assets,
                    &mut meshes,
                    &fallback_mat,
                    &mut commands,
                );
            }
            _ => {
                spawn_animated_hazard(hazard, &assets, &mut meshes, &fallback_mat, &mut commands);
            }
        }
    }

    // Deterministic sky-parkour backdrop: floating islands, festival hot-air balloons, crowd blimps.
    spawn_sky_backdrop(&course, &assets, &mut meshes, &fallback_mat, &mut commands);

    // Rubber to run on. Only for what stands still, as the grain does too.
    let solid_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.44,
            reflectance: 0.38,
            ..default()
        },
        extension: SurfaceGrain::new(2.0, 0.05, 0.08).with_relief(11.0, 0.20),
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

/// Build an octagonal-cornered, top-and-bottom beveled platform deck mesh centered at the origin.
/// Its flat top sits exactly at `y = +half.y` so runner feet never float or sink.
fn beveled_deck_mesh(half: Vec3, corner: f32, edge_bevel: f32) -> Mesh {
    let c = corner.min(half.x * 0.42).min(half.z * 0.42);
    let eb = edge_bevel.min(half.y * 0.40).min(c * 0.75);
    let inset = eb * 0.85;

    let ring = |hx: f32, hz: f32, cr: f32, y: f32| -> [[f32; 3]; 8] {
        let ix = (hx - cr).max(0.0);
        let iz = (hz - cr).max(0.0);
        [
            [hx, y, iz],
            [ix, y, hz],
            [-ix, y, hz],
            [-hx, y, iz],
            [-hx, y, -iz],
            [-ix, y, -hz],
            [ix, y, -hz],
            [hx, y, -iz],
        ]
    };

    let levels = [
        ring(
            half.x - inset,
            half.z - inset,
            (c - inset * 0.4).max(0.02),
            -half.y,
        ),
        ring(half.x, half.z, c, -half.y + eb),
        ring(half.x, half.z, c, half.y - eb),
        ring(
            half.x - inset,
            half.z - inset,
            (c - inset * 0.4).max(0.02),
            half.y,
        ),
    ];

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    let mut push_tri = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
        let va = Vec3::from_array(a);
        let vb = Vec3::from_array(b);
        let vc = Vec3::from_array(c);
        let n = (vb - va).cross(vc - va).normalize_or(Vec3::Y).to_array();
        let base = positions.len() as u32;
        positions.extend([a, b, c]);
        normals.extend([n, n, n]);
        indices.extend([base, base + 1, base + 2]);
    };

    // Side bands between rings (CCW outward winding).
    for pair in levels.windows(2) {
        let r0 = &pair[0];
        let r1 = &pair[1];
        for i in 0..8 {
            let k = (i + 1) % 8;
            push_tri(r0[i], r1[i], r1[k]);
            push_tri(r0[i], r1[k], r0[k]);
        }
    }

    // Flat top cap (+Y) and bottom cap (-Y).
    let top_center = [0.0, half.y, 0.0];
    let bot_center = [0.0, -half.y, 0.0];
    for i in 0..8 {
        let k = (i + 1) % 8;
        push_tri(top_center, levels[3][k], levels[3][i]);
        push_tri(bot_center, levels[0][i], levels[0][k]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Add a glowing underside hover-thruster bell centered horizontally at `(x, bottom_y, z)`.
fn add_hover_thruster(
    solid: &mut Model,
    glowing: &mut Model,
    x: f32,
    bottom_y: f32,
    z: f32,
    scale: f32,
) {
    let navy = Color::srgb(0.15, 0.21, 0.35);
    let steel = Color::srgb(0.66, 0.72, 0.80);
    let jet = brighter(Color::srgb(0.18, 0.94, 1.0), 2.5);

    // Mounting flange + tapered nozzle bell.
    solid.add(
        Cylinder::new(0.56 * scale, 0.14 * scale)
            .mesh()
            .resolution(12),
        steel,
        Transform::from_xyz(x, bottom_y - 0.06 * scale, z),
    );
    solid.add(
        Cylinder::new(0.46 * scale, 0.30 * scale)
            .mesh()
            .resolution(12),
        navy,
        Transform::from_xyz(x, bottom_y - 0.24 * scale, z),
    );
    solid.add(
        Cylinder::new(0.52 * scale, 0.10 * scale)
            .mesh()
            .resolution(12),
        Color::srgb(0.98, 0.68, 0.18),
        Transform::from_xyz(x, bottom_y - 0.40 * scale, z),
    );
    // Glowing cyan hover-jet core underneath.
    glowing.add(
        Cylinder::new(0.36 * scale, 0.08 * scale)
            .mesh()
            .resolution(12),
        jet,
        Transform::from_xyz(x, bottom_y - 0.45 * scale, z),
    );
}

/// Add a forward- or backward-pointing glowing chevron (`dir_z = -1.0` for forward, `+1.0` for reverse).
fn add_chevron(glowing: &mut Model, x: f32, y: f32, z: f32, width: f32, dir_z: f32, color: Color) {
    let arm_len = width * 0.56;
    let arm_offset_x = width * 0.22;
    for side in [-1.0_f32, 1.0] {
        let yaw = side * dir_z * FRAC_PI_4;
        glowing.add(
            Cuboid::new(arm_len, 0.025, 0.20),
            color,
            Transform::from_xyz(x + side * arm_offset_x, y, z)
                .with_rotation(Quat::from_rotation_y(yaw)),
        );
    }
}

fn add_static_platform(solid: &mut Model, glowing: &mut Model, platform: Platform) {
    let PlatformShape::Box { half_size } = platform.shape else {
        return;
    };
    let size = half_size * 2.0;

    // Special handling for sloped downhill slide: glossy aqua chute with raised side rails & struts.
    if let PlatformKind::Slide { slope_z } = platform.kind {
        let len_z = (size.z * size.z + (slope_z * size.z).powi(2)).sqrt();
        let rot = Quat::from_rotation_x((-slope_z).atan());
        let slide_tf = Transform::from_translation(platform.center).with_rotation(rot);

        solid.add(
            Cuboid::new(size.x, size.y, len_z),
            Color::srgb(0.18, 0.80, 0.94),
            slide_tf,
        );
        // Dark underside spine + raised glossy white & coral guard rails along both sides.
        solid.add(
            Cuboid::new(size.x - 0.55, 0.24, len_z - 0.4),
            Color::srgb(0.15, 0.21, 0.35),
            slide_tf * Transform::from_xyz(0.0, -half_size.y - 0.11, 0.0),
        );
        for side in [-1.0_f32, 1.0] {
            solid.add(
                Cuboid::new(0.24, 0.48, len_z + 0.04),
                Color::srgb(0.96, 0.97, 0.99),
                slide_tf
                    * Transform::from_xyz(side * (half_size.x + 0.10), half_size.y + 0.08, 0.0),
            );
            solid.add(
                Cuboid::new(0.28, 0.12, len_z + 0.06),
                Color::srgb(0.96, 0.32, 0.26),
                slide_tf
                    * Transform::from_xyz(side * (half_size.x + 0.10), half_size.y + 0.34, 0.0),
            );
        }
        // Speed chevrons down the icy slide chute.
        let chevrons = 5;
        for i in 0..chevrons {
            let local_z = -len_z * 0.42 + (i as f32 + 0.5) * (len_z * 0.84 / chevrons as f32);
            let local_y = half_size.y + 0.02;
            for side in [-1.0_f32, 1.0] {
                glowing.add(
                    Cuboid::new(1.15, 0.025, 0.20),
                    brighter(Color::srgb(0.75, 0.98, 1.0), 2.1),
                    slide_tf
                        * Transform::from_xyz(side * 0.45, local_y, local_z)
                            .with_rotation(Quat::from_rotation_y(-side * FRAC_PI_4)),
                );
            }
        }
        // Pair of hover thrusters supporting the middle of the slide from below.
        for side in [-1.0_f32, 1.0] {
            add_hover_thruster(
                solid,
                glowing,
                platform.center.x + side * (half_size.x * 0.55),
                platform.center.y - half_size.y - 0.18,
                platform.center.z,
                0.85,
            );
        }
        return;
    }

    let (body_col, trim_col, panel_col) = match platform.kind {
        PlatformKind::Start => (
            Color::srgb(0.96, 0.95, 0.91), // crisp cream stadium deck (pops against sky!)
            Color::srgb(0.94, 0.26, 0.28), // bold coral-red bumper trim
            Color::srgb(0.15, 0.22, 0.38), // deep royal navy side panels
        ),
        PlatformKind::Checkpoint { .. } => (
            Color::srgb(0.94, 0.95, 0.98), // pearl white deck
            Color::srgb(0.16, 0.78, 0.94), // electric cyan trim
            Color::srgb(0.15, 0.22, 0.38),
        ),
        PlatformKind::Finish => (
            Color::srgb(0.98, 0.78, 0.20), // royal gold finish plaza
            Color::srgb(0.96, 0.97, 0.99), // white marble trim
            Color::srgb(0.16, 0.38, 0.84), // royal blue side panels
        ),
        PlatformKind::Conveyor { .. } => (
            Color::srgb(0.20, 0.22, 0.28),
            Color::srgb(0.98, 0.76, 0.16),
            Color::srgb(0.14, 0.15, 0.20),
        ),
        PlatformKind::BoostPad { .. } => (
            Color::srgb(0.10, 0.30, 0.46),
            Color::srgb(0.20, 0.92, 1.0),
            Color::srgb(0.12, 0.20, 0.34),
        ),
        PlatformKind::BouncePad { .. } => (
            Color::srgb(0.88, 0.16, 0.58),
            Color::srgb(0.99, 0.82, 0.20),
            Color::srgb(0.46, 0.12, 0.44),
        ),
        _ => (
            palette_color(platform.color_variant),
            Color::srgb(0.96, 0.97, 0.99),
            Color::srgb(0.16, 0.22, 0.36),
        ),
    };

    let tf = Transform::from_translation(platform.center);
    let corner = if size.x <= 2.6 { 0.22 } else { 0.30 };
    solid.add(beveled_deck_mesh(half_size, corner, 0.085), body_col, tf);

    // Contrasting upper bumper collar cleanly below the top bevel (no Z-fighting).
    let collar_y = platform.center.y + half_size.y - 0.14;
    solid.add(
        beveled_deck_mesh(
            Vec3::new(half_size.x + 0.05, 0.065, half_size.z + 0.05),
            corner + 0.02,
            0.025,
        ),
        trim_col,
        Transform::from_xyz(platform.center.x, collar_y, platform.center.z),
    );

    // Dark recessed side panels + underside hover chassis plate.
    let panel_h = (size.y * 0.42).max(0.22);
    let panel_y = platform.center.y - 0.08;
    if size.z > 2.4 {
        let panel_len = (size.z - corner * 2.2).max(0.8);
        for side in [-1.0_f32, 1.0] {
            solid.add(
                Cuboid::new(0.08, panel_h, panel_len),
                panel_col,
                Transform::from_xyz(
                    platform.center.x + side * (half_size.x + 0.015),
                    panel_y,
                    platform.center.z,
                ),
            );
        }
    }
    if size.x > 2.4 {
        let panel_w = (size.x - corner * 2.2).max(0.8);
        for side in [-1.0_f32, 1.0] {
            solid.add(
                Cuboid::new(panel_w, panel_h, 0.08),
                panel_col,
                Transform::from_xyz(
                    platform.center.x,
                    panel_y,
                    platform.center.z + side * (half_size.z + 0.015),
                ),
            );
        }
    }

    // Tapered dark-navy under-hull belly plate.
    let bottom_y = platform.center.y - half_size.y;
    solid.add(
        beveled_deck_mesh(
            Vec3::new(
                (half_size.x - 0.25).max(0.45),
                0.11,
                (half_size.z - 0.25).max(0.45),
            ),
            corner * 0.8,
            0.04,
        ),
        Color::srgb(0.14, 0.19, 0.32),
        Transform::from_xyz(platform.center.x, bottom_y - 0.08, platform.center.z),
    );

    // Underside hover-thrusters (single central thruster on stepping stones, multi-pod on decks).
    let thruster_y = bottom_y - 0.14;
    if half_size.x <= 1.5 && half_size.z <= 2.0 {
        add_hover_thruster(
            solid,
            glowing,
            platform.center.x,
            thruster_y,
            platform.center.z,
            0.65,
        );
    } else if !matches!(platform.kind, PlatformKind::BoostPad { .. }) {
        let ox = (half_size.x - 1.15).max(0.8);
        let oz = (half_size.z - 1.25).max(0.9);
        let z_rows: &[f32] = if size.z >= 14.0 {
            &[-oz, 0.0, oz]
        } else {
            &[-oz, oz]
        };
        for &rz in z_rows {
            for sx in [-1.0_f32, 1.0] {
                add_hover_thruster(
                    solid,
                    glowing,
                    platform.center.x + sx * ox,
                    thruster_y,
                    platform.center.z + rz,
                    0.82,
                );
            }
        }
    }

    // Surface markings & accents cleanly above top_y.
    let top_y = platform.center.y + half_size.y + 0.015;
    match platform.kind {
        PlatformKind::Finish | PlatformKind::Start => {
            // Checkered stripe band across the plaza + side accent curbs.
            let cols = (size.x as usize).max(6);
            let tile = (size.x - 0.5) / cols as f32;
            let z_base = if matches!(platform.kind, PlatformKind::Start) {
                platform.center.z - half_size.z + 1.4
            } else {
                platform.center.z + half_size.z - 1.2
            };
            for i in 0..cols {
                for row in 0..2 {
                    let dark = (i + row).is_multiple_of(2);
                    let x = platform.center.x - (size.x - 0.5) * 0.5 + (i as f32 + 0.5) * tile;
                    let z = z_base - row as f32 * 0.85;
                    solid.add(
                        Cuboid::new(tile * 0.98, 0.025, 0.83),
                        if dark {
                            Color::srgb(0.11, 0.12, 0.16)
                        } else {
                            Color::WHITE
                        },
                        Transform::from_xyz(x, top_y, z),
                    );
                }
            }
            // Low decorative side curb bumpers on Start and Finish plazas.
            let curb_col = if matches!(platform.kind, PlatformKind::Start) {
                Color::srgb(0.94, 0.26, 0.28)
            } else {
                Color::srgb(0.16, 0.40, 0.86)
            };
            for side in [-1.0_f32, 1.0] {
                solid.add(
                    Cuboid::new(0.24, 0.18, size.z - 0.9),
                    curb_col,
                    Transform::from_xyz(
                        platform.center.x + side * (half_size.x - 0.18),
                        top_y + 0.08,
                        platform.center.z,
                    ),
                );
            }
        }
        PlatformKind::Conveyor { velocity } => {
            let dir_z = if velocity.z >= 0.0 { 1.0 } else { -1.0 };
            let stripes = (size.z / 2.2).round() as usize;
            let col = brighter(Color::srgb(1.0, 0.44, 0.20), 2.2);
            for i in 0..stripes {
                let z =
                    platform.center.z - half_size.z + (i as f32 + 0.5) * (size.z / stripes as f32);
                add_chevron(
                    glowing,
                    platform.center.x,
                    top_y,
                    z,
                    size.x * 0.62,
                    dir_z,
                    col,
                );
            }
            // Metallic roller drums at both ends of the conveyor belt.
            for end in [-1.0_f32, 1.0] {
                solid.add(
                    Cylinder::new(0.26, size.x - 0.2).mesh().resolution(12),
                    Color::srgb(0.66, 0.72, 0.80),
                    Transform::from_xyz(
                        platform.center.x,
                        platform.center.y + half_size.y - 0.20,
                        platform.center.z + end * (half_size.z - 0.04),
                    )
                    .with_rotation(Quat::from_rotation_z(PI * 0.5)),
                );
            }
        }
        PlatformKind::BoostPad { .. } => {
            let stripes = (size.z / 2.2).round() as usize;
            let col = brighter(Color::srgb(0.18, 0.96, 1.0), 2.5);
            for i in 0..stripes {
                let z =
                    platform.center.z - half_size.z + (i as f32 + 0.5) * (size.z / stripes as f32);
                add_chevron(
                    glowing,
                    platform.center.x,
                    top_y,
                    z,
                    size.x * 0.68,
                    -1.0,
                    col,
                );
            }
        }
        PlatformKind::BouncePad { .. } => {
            let r = half_size.x.min(half_size.z) * 0.74;
            // Raised elastic trampoline mat + concentric glowing rings + 4 yellow corner springs.
            solid.add(
                Cylinder::new(r, 0.09).mesh().resolution(24),
                Color::srgb(0.20, 0.14, 0.30),
                Transform::from_xyz(platform.center.x, top_y + 0.03, platform.center.z),
            );
            glowing.add(
                Cylinder::new(r * 0.84, 0.06).mesh().resolution(24),
                brighter(Color::srgb(1.0, 0.30, 0.82), 2.3),
                Transform::from_xyz(platform.center.x, top_y + 0.06, platform.center.z),
            );
            solid.add(
                Cylinder::new(r * 0.45, 0.075).mesh().resolution(20),
                Color::srgb(1.0, 0.88, 0.24),
                Transform::from_xyz(platform.center.x, top_y + 0.065, platform.center.z),
            );
            for sx in [-1.0_f32, 1.0] {
                for sz in [-1.0_f32, 1.0] {
                    solid.add(
                        Cylinder::new(0.28, 0.14).mesh().resolution(10),
                        Color::srgb(0.99, 0.80, 0.16),
                        Transform::from_xyz(
                            platform.center.x + sx * (half_size.x - 0.55),
                            top_y + 0.05,
                            platform.center.z + sz * (half_size.z - 0.55),
                        ),
                    );
                }
            }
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
    let mut glow_model = Model::default();

    match platform.shape {
        PlatformShape::Box { half_size } => {
            model.add(
                beveled_deck_mesh(half_size, 0.26, 0.08),
                Color::srgb(0.99, 0.72, 0.16),
                Transform::IDENTITY,
            );
            model.add(
                beveled_deck_mesh(
                    Vec3::new(half_size.x + 0.05, 0.065, half_size.z + 0.05),
                    0.28,
                    0.025,
                ),
                Color::WHITE,
                Transform::from_xyz(0.0, half_size.y - 0.13, 0.0),
            );
            model.add(
                beveled_deck_mesh(
                    Vec3::new(half_size.x - 0.25, 0.11, half_size.z - 0.25),
                    0.20,
                    0.04,
                ),
                Color::srgb(0.15, 0.21, 0.35),
                Transform::from_xyz(0.0, -half_size.y - 0.07, 0.0),
            );
            // Twin hover-thrusters under moving gliding platforms.
            for sx in [-0.95_f32, 0.95] {
                add_hover_thruster(
                    &mut model,
                    &mut glow_model,
                    sx,
                    -half_size.y - 0.12,
                    0.0,
                    0.70,
                );
            }
        }
        PlatformShape::Disc {
            radius,
            half_height,
        } => {
            let omega = match platform.kind {
                PlatformKind::Turntable { omega } => omega,
                _ => 1.0,
            };
            let spin_sign = if omega >= 0.0 { 1.0 } else { -1.0 };

            // Main disc + raised crisp white outer bevel ring + dark navy under-turbine.
            model.add(
                Cylinder::new(radius, half_height * 2.0)
                    .mesh()
                    .resolution(32),
                palette_color(platform.color_variant),
                Transform::IDENTITY,
            );
            model.add(
                Cylinder::new(radius + 0.08, 0.14).mesh().resolution(32),
                Color::srgb(0.96, 0.97, 0.99),
                Transform::from_xyz(0.0, half_height - 0.14, 0.0),
            );
            model.add(
                Cylinder::new(radius * 0.84, 0.20).mesh().resolution(24),
                Color::srgb(0.15, 0.21, 0.35),
                Transform::from_xyz(0.0, -half_height - 0.09, 0.0),
            );

            // Cross-stripes + outer perimeter directional chevron bars so spin direction is unmistakable!
            model.add(
                Cuboid::new(radius * 1.88, 0.03, 0.34),
                Color::WHITE,
                Transform::from_xyz(0.0, half_height + 0.012, 0.0),
            );
            model.add(
                Cuboid::new(0.34, 0.03, radius * 1.88),
                Color::WHITE,
                Transform::from_xyz(0.0, half_height + 0.012, 0.0),
            );
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0 + FRAC_PI_4 * 0.5;
                let r_mark = radius * 0.72;
                let x = a.cos() * r_mark;
                let z = a.sin() * r_mark;
                glow_model.add(
                    Cuboid::new(0.62, 0.03, 0.18),
                    brighter(Color::srgb(1.0, 0.92, 0.34), 1.8),
                    Transform::from_xyz(x, half_height + 0.018, z)
                        .with_rotation(Quat::from_rotation_y(-a + spin_sign * 0.35)),
                );
            }
            // Central underside hover-turbine.
            add_hover_thruster(
                &mut model,
                &mut glow_model,
                0.0,
                -half_height - 0.14,
                0.0,
                1.35,
            );
        }
    }

    let mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.42,
        ..default()
    });
    let parent = commands
        .spawn((
            AnimatedPlatform(platform),
            Mesh3d(meshes.add(model.build())),
            MeshMaterial3d(mat),
            Transform::from_translation(platform.center),
            DespawnOnExit(PHASE),
        ))
        .id();

    if !glow_model.positions.is_empty() {
        let glow_mat = materials.add(StandardMaterial {
            unlit: true,
            ..default()
        });
        let child = commands
            .spawn((
                Mesh3d(meshes.add(glow_model.build())),
                MeshMaterial3d(glow_mat),
                NotShadowCaster,
                Transform::IDENTITY,
            ))
            .id();
        commands.entity(parent).add_child(child);
    }
}

fn spawn_animated_hazard(
    hazard: Hazard,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    match hazard {
        Hazard::Sweeper { pivot, .. } => {
            let entity = commands
                .spawn((
                    AnimatedHazard(hazard),
                    Transform::from_translation(pivot),
                    Visibility::default(),
                    DespawnOnExit(PHASE),
                ))
                .id();
            attach_sweeper_beam(entity, assets, meshes, fallback_material, commands);
        }
        Hazard::Piston {
            retracted,
            extended,
            half_size,
            ..
        } => {
            let side = if retracted.x >= extended.x { 1.0 } else { -1.0 };
            let deck_y = retracted.y - half_size.y;
            spawn_piston_housing(
                side,
                deck_y,
                retracted.z,
                assets,
                meshes,
                fallback_material,
                commands,
            );
            let yaw = if side < 0.0 { PI } else { 0.0 };
            let entity = commands
                .spawn((
                    AnimatedHazard(hazard),
                    Transform::from_translation(retracted)
                        .with_rotation(Quat::from_rotation_y(yaw)),
                    Visibility::default(),
                    DespawnOnExit(PHASE),
                ))
                .id();
            attach_piston_ram(entity, assets, meshes, fallback_material, commands);
        }
        Hazard::Pendulum { anchor, .. } => {
            spawn_pendulum_frame(
                Vec3::new(anchor.x, anchor.y - PENDULUM_ANCHOR_HEIGHT, anchor.z),
                assets,
                meshes,
                fallback_material,
                commands,
            );
            let entity = commands
                .spawn((
                    AnimatedHazard(hazard),
                    Transform::from_translation(anchor),
                    Visibility::default(),
                    DespawnOnExit(PHASE),
                ))
                .id();
            attach_pendulum_hammer(entity, assets, meshes, fallback_material, commands);
        }
        Hazard::Bumper { .. } => {}
    }
}

fn spawn_sky_backdrop(
    course: &BuiltCourse,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    let mut rng = StdRng::seed_from_u64(course.spec.seed ^ 0x0B57_AC1E);
    let course_len = (-course.finish_z).max(60.0);

    // Floating sky islands flanking the course (strictly clear of the track: |x| >= 16 m).
    let island_count = ((course_len / 20.0).ceil() as usize).clamp(5, 11);
    for i in 0..island_count {
        let side = if i % 2 == 0 { -1.0_f32 } else { 1.0 };
        let z = 6.0 - i as f32 * (course_len + 24.0) / island_count as f32
            + rng.random_range(-4.0..4.0);
        let x = side * rng.random_range(16.5..29.5);
        let y = rng.random_range(-5.5..3.0);
        let scale = rng.random_range(0.85..1.45);
        let yaw = rng.random_range(0.0..TAU);
        let pos = Vec3::new(x, y, z);
        let entity =
            spawn_floating_island(pos, yaw, scale, assets, meshes, fallback_material, commands);
        commands.entity(entity).insert(SkyBackdropMotion {
            base_pos: pos,
            base_yaw: yaw,
            bob_amp: rng.random_range(0.35..0.70),
            bob_speed: rng.random_range(0.35..0.60),
            drift_z: 0.0,
            spin_speed: 0.0,
            phase: rng.random_range(0.0..TAU),
        });
    }

    // Festival hot-air balloons in varied carnival colours floating beside and ahead of runners.
    let balloon_palette = [
        Color::srgb(0.96, 0.28, 0.28), // coral red
        Color::srgb(0.94, 0.22, 0.62), // hot magenta
        Color::srgb(0.16, 0.78, 0.96), // sky cyan
        Color::srgb(0.58, 0.34, 0.96), // royal violet
        Color::srgb(0.18, 0.80, 0.54), // emerald mint
        Color::srgb(0.99, 0.52, 0.14), // bright tangerine
    ];
    let balloon_count = ((course_len / 16.0).ceil() as usize).clamp(6, 13);
    for i in 0..balloon_count {
        let side = if i % 2 == 0 { 1.0_f32 } else { -1.0 };
        let z = -4.0 - i as f32 * (course_len + 18.0) / balloon_count as f32
            + rng.random_range(-3.0..3.0);
        let x = side * rng.random_range(14.5..28.0);
        let y = rng.random_range(-1.5..9.5);
        let scale = rng.random_range(0.75..1.18);
        let yaw = rng.random_range(0.0..TAU);
        let color = balloon_palette[i % balloon_palette.len()];
        let pos = Vec3::new(x, y, z);
        let entity = spawn_hot_air_balloon(
            Transform::from_translation(pos)
                .with_rotation(Quat::from_rotation_y(yaw))
                .with_scale(Vec3::splat(scale)),
            color,
            assets,
            meshes,
            fallback_material,
            commands,
        );
        commands.entity(entity).insert(SkyBackdropMotion {
            base_pos: pos,
            base_yaw: yaw,
            bob_amp: rng.random_range(0.60..1.15),
            bob_speed: rng.random_range(0.45..0.75),
            drift_z: 0.0,
            spin_speed: rng.random_range(-0.10..0.10),
            phase: rng.random_range(0.0..TAU),
        });
    }

    // Two cruising crowd blimps hovering proudly above opposite sides of the course.
    for (idx, (side, frac, y, yaw)) in [
        (1.0_f32, 0.30_f32, 13.5_f32, 0.12_f32),
        (-1.0_f32, 0.88_f32, 14.5_f32, PI - 0.16),
    ]
    .into_iter()
    .enumerate()
    {
        let pos = Vec3::new(side * 22.0, y, -course_len * frac);
        let entity = spawn_crowd_blimp(pos, yaw, 1.10, assets, meshes, fallback_material, commands);
        commands.entity(entity).insert(SkyBackdropMotion {
            base_pos: pos,
            base_yaw: yaw,
            bob_amp: 0.85,
            bob_speed: 0.42,
            drift_z: 6.5,
            spin_speed: 0.0,
            phase: idx as f32 * 2.4,
        });
    }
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

fn animate_sky_backdrop(time: Res<Time>, mut props: Query<(&SkyBackdropMotion, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (motion, mut tf) in &mut props {
        let bob = (motion.phase + t * motion.bob_speed).sin() * motion.bob_amp;
        let dz = if motion.drift_z > 0.0 {
            (motion.phase + t * 0.14).sin() * motion.drift_z
        } else {
            0.0
        };
        tf.translation = motion.base_pos + Vec3::new(0.0, bob, dz);
        if motion.spin_speed.abs() > 1e-4 {
            tf.rotation = Quat::from_rotation_y(motion.base_yaw + t * motion.spin_speed);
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
