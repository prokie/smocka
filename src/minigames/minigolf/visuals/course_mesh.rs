//! Procedural 3D course mesh builder for each Adventure Minigolf hole: striped turf, putting
//! greens, golden sand bunkers, timber bridges, glowing boost pads, walls, shimmering water,
//! bumper posts, adventure props, rising flagstick, and animated moving obstacles.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;

use crate::minigames::countdown::StartTick;
use crate::minigames::lighting::brighter;
use crate::minigames::minigolf::PHASE;
use crate::minigames::minigolf::ball::BallState;
use crate::minigames::minigolf::config::CUP_RADIUS;
use crate::minigames::minigolf::course::{
    BumperPost, HoleLayout, ObstacleMotion, PropKind, PropPlacement, SurfaceKind, SurfaceRect,
    WallKind, WallSegment, hole_layout, rotor_angle, slider_pose,
};
use crate::minigames::minigolf::physics::hole_elapsed_seconds;
use crate::minigames::minigolf::round::GolfMatch;
use crate::minigames::model::Model;
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::water::{StylizedWater, StylizedWaterMaterial};

/// Marker on every entity belonging to the currently displayed hole so switching holes cleans up
/// completely.
#[derive(Component)]
struct HoleVisual;

/// Tracks which hole index is currently built in the 3D scene.
#[derive(Resource, Default)]
struct BuiltHole(Option<u8>);

/// Flagstick entity that lifts upward when any ball rolls close to the cup.
#[derive(Component)]
struct Flagstick {
    base_y: f32,
    cup_xz: Vec2,
}

/// Animated moving obstacle synced each frame from deterministic `hole_time`.
#[derive(Component)]
struct AnimatedObstacle {
    motion: ObstacleMotion,
}

pub(super) struct CourseVisualsPlugin;

impl Plugin for CourseVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BuiltHole>();
        app.add_systems(OnExit(PHASE), |mut built: ResMut<BuiltHole>| {
            built.0 = None;
        });
        app.add_systems(
            Update,
            (rebuild_hole_when_changed, animate_obstacles, lift_flagstick).run_if(in_state(PHASE)),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn rebuild_hole_when_changed(
    golf_match: Option<Single<&GolfMatch>>,
    mut built: ResMut<BuiltHole>,
    existing: Query<Entity, With<HoleVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut water_materials: ResMut<Assets<StylizedWaterMaterial>>,
    mut commands: Commands,
) {
    let Some(golf_match) = golf_match else {
        return;
    };
    if built.0 == Some(golf_match.hole_index) {
        return;
    }
    built.0 = Some(golf_match.hole_index);
    for entity in &existing {
        commands.entity(entity).despawn();
    }

    let hole = hole_layout(golf_match.hole_index);
    spawn_hole_geometry(
        hole,
        &mut meshes,
        &mut materials,
        &mut grain_materials,
        &mut water_materials,
        &mut commands,
    );
}

fn spawn_hole_geometry(
    hole: &HoleLayout,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    grain_materials: &mut Assets<SurfaceGrainMaterial>,
    water_materials: &mut Assets<StylizedWaterMaterial>,
    commands: &mut Commands,
) {
    let mut solid = Model::default();
    let mut glowing = Model::default();

    // 1. Rollable decks & ramps (with mowed stripe bands on Turf/Green).
    for surf in hole.surfaces {
        add_surface(&mut solid, &mut glowing, surf);
    }

    // 2. Border rails and bank walls.
    for wall in hole.walls {
        add_wall(&mut solid, wall);
    }

    // 3. Tee mat & brass markers.
    add_tee_markers(&mut solid, hole.tee, hole.tee_yaw);

    // 4. Sunken cup rim & dark interior hole.
    add_cup(&mut solid, hole.cup);

    // 5. Bouncy bumper posts.
    for bumper in hole.bumpers {
        add_bumper(&mut solid, &mut glowing, bumper);
    }

    // 6. Decorative adventure props.
    for prop in hole.props {
        add_prop(&mut solid, &mut glowing, prop);
    }

    let solid_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.68,
            reflectance: 0.28,
            ..default()
        },
        extension: SurfaceGrain::turf(),
    });
    commands.spawn((
        HoleVisual,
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
            HoleVisual,
            Mesh3d(meshes.add(glowing.build())),
            MeshMaterial3d(glow_mat),
            NotShadowCaster,
            Transform::default(),
            DespawnOnExit(PHASE),
        ));
    }

    // 7. Shimmering translucent water hazards.
    if !hole.waters.is_empty() {
        let mut water_model = Model::default();
        for w in hole.waters {
            let sx = (w.max_x - w.min_x).max(0.1);
            let sz = (w.max_z - w.min_z).max(0.1);
            water_model.add(
                Cuboid::new(sx, 0.12, sz),
                Color::srgb(0.14, 0.64, 0.86),
                Transform::from_xyz(
                    (w.min_x + w.max_x) * 0.5,
                    w.y - 0.06,
                    (w.min_z + w.max_z) * 0.5,
                ),
            );
        }
        let water_mat = water_materials.add(StylizedWaterMaterial {
            base: StandardMaterial {
                base_color: Color::srgba(0.22, 0.72, 0.92, 0.84),
                perceptual_roughness: 0.14,
                reflectance: 0.8,
                alpha_mode: AlphaMode::Blend,
                ..default()
            },
            extension: StylizedWater::pond(),
        });
        commands.spawn((
            HoleVisual,
            Mesh3d(meshes.add(water_model.build())),
            MeshMaterial3d(water_mat),
            NotShadowCaster,
            Transform::default(),
            DespawnOnExit(PHASE),
        ));
    }

    // 8. Rising flagstick.
    let mut flag = Model::default();
    flag.add(
        Cylinder::new(0.022, 1.85).mesh().resolution(10),
        Color::srgb(0.95, 0.95, 0.96),
        Transform::from_xyz(0.0, 0.92, 0.0),
    );
    flag.add(
        Sphere::new(0.045).mesh().ico(1).unwrap(),
        Color::srgb(0.96, 0.78, 0.22),
        Transform::from_xyz(0.0, 1.86, 0.0),
    );
    flag.add(
        Cuboid::new(0.52, 0.30, 0.025),
        Color::srgb(0.92, 0.20, 0.18),
        Transform::from_xyz(0.27, 1.64, 0.0),
    );
    let flag_mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.45,
        ..default()
    });
    commands.spawn((
        HoleVisual,
        Flagstick {
            base_y: hole.cup.y,
            cup_xz: Vec2::new(hole.cup.x, hole.cup.z),
        },
        Mesh3d(meshes.add(flag.build())),
        MeshMaterial3d(flag_mat),
        Transform::from_translation(hole.cup),
        DespawnOnExit(PHASE),
    ));

    // 9. Animated moving obstacles.
    for &motion in hole.obstacles {
        spawn_animated_obstacle(motion, meshes, materials, commands);
    }
}

fn add_surface(solid: &mut Model, glowing: &mut Model, surf: &SurfaceRect) {
    let thickness = 0.28;
    let is_sloped = surf.slope_x.abs() > 1e-4 || surf.slope_z.abs() > 1e-4;

    // Dark timber/earth underside apron so floating decks look substantial.
    add_sloped_slab(
        solid,
        surf.min_x,
        surf.max_x,
        surf.min_z,
        surf.max_z,
        surf.y_at_min - 0.02,
        surf.slope_x,
        surf.slope_z,
        thickness,
        Color::srgb(0.32, 0.24, 0.17),
    );

    match surf.kind {
        SurfaceKind::Turf | SurfaceKind::Green => {
            let (light, dark) = if surf.kind == SurfaceKind::Green {
                (Color::srgb(0.24, 0.76, 0.32), Color::srgb(0.20, 0.69, 0.28))
            } else {
                (Color::srgb(0.22, 0.68, 0.28), Color::srgb(0.18, 0.60, 0.24))
            };
            // Slice along Z into crisp 1.0 m mowed lawn stripes.
            let stripe = 1.0_f32;
            let mut z = surf.min_z;
            let mut idx = 0usize;
            while z < surf.max_z - 1e-3 {
                let z_next = (z + stripe).min(surf.max_z);
                let y_start = surf.y_at_min + surf.slope_z * (z - surf.min_z);
                add_sloped_slab(
                    solid,
                    surf.min_x,
                    surf.max_x,
                    z,
                    z_next,
                    y_start,
                    surf.slope_x,
                    surf.slope_z,
                    0.04,
                    if idx.is_multiple_of(2) { light } else { dark },
                );
                z = z_next;
                idx += 1;
            }
        }
        SurfaceKind::Sand => {
            add_sloped_slab(
                solid,
                surf.min_x,
                surf.max_x,
                surf.min_z,
                surf.max_z,
                surf.y_at_min,
                surf.slope_x,
                surf.slope_z,
                0.04,
                Color::srgb(0.90, 0.80, 0.52),
            );
        }
        SurfaceKind::Wood => {
            // Plank strips along Z.
            let plank = 0.45_f32;
            let mut z = surf.min_z;
            let mut idx = 0usize;
            while z < surf.max_z - 1e-3 {
                let z_next = (z + plank).min(surf.max_z);
                let y_start = surf.y_at_min + surf.slope_z * (z - surf.min_z);
                let col = if idx.is_multiple_of(2) {
                    Color::srgb(0.64, 0.44, 0.25)
                } else {
                    Color::srgb(0.57, 0.38, 0.21)
                };
                add_sloped_slab(
                    solid,
                    surf.min_x,
                    surf.max_x,
                    z,
                    z_next,
                    y_start,
                    surf.slope_x,
                    surf.slope_z,
                    0.04,
                    col,
                );
                z = z_next;
                idx += 1;
            }
        }
        SurfaceKind::Boost => {
            add_sloped_slab(
                solid,
                surf.min_x,
                surf.max_x,
                surf.min_z,
                surf.max_z,
                surf.y_at_min,
                surf.slope_x,
                surf.slope_z,
                0.04,
                Color::srgb(0.12, 0.32, 0.44),
            );
            // Glowing cyan boost chevrons along the pad.
            let cx = (surf.min_x + surf.max_x) * 0.5;
            let width = (surf.max_x - surf.min_x) * 0.62;
            let len = surf.max_z - surf.min_z;
            let stripes = ((len / 0.55).round() as usize).clamp(2, 6);
            for i in 0..stripes {
                let f = (i as f32 + 0.5) / stripes as f32;
                let z = surf.min_z + len * f;
                let y = surf.height_at(cx, z) + 0.015;
                let rot = if is_sloped {
                    Quat::from_rotation_x((-surf.slope_z).atan())
                } else {
                    Quat::IDENTITY
                };
                glowing.add(
                    Cuboid::new(width, 0.018, 0.14),
                    brighter(Color::srgb(0.18, 0.92, 1.0), 2.4),
                    Transform::from_xyz(cx, y, z).with_rotation(rot),
                );
            }
        }
    }
}

/// Add a 3D slab whose top face matches `y(x, z) = y_at_min + slope_x*(x - min_x) + slope_z*(z - min_z)`.
#[allow(clippy::too_many_arguments)]
fn add_sloped_slab(
    model: &mut Model,
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
    y_at_min: f32,
    slope_x: f32,
    slope_z: f32,
    thickness: f32,
    color: Color,
) {
    let sx = (max_x - min_x).max(0.01);
    let sz = (max_z - min_z).max(0.01);
    let cx = (min_x + max_x) * 0.5;
    let cz = (min_z + max_z) * 0.5;
    let cy = y_at_min + slope_x * (cx - min_x) + slope_z * (cz - min_z) - thickness * 0.5;

    let length_x = (sx * sx + (slope_x * sx).powi(2)).sqrt();
    let length_z = (sz * sz + (slope_z * sz).powi(2)).sqrt();
    let rot_x = (-slope_z).atan();
    let rot_z = slope_x.atan();
    let rot = Quat::from_rotation_x(rot_x) * Quat::from_rotation_z(rot_z);

    model.add(
        Cuboid::new(length_x, thickness, length_z),
        color,
        Transform::from_xyz(cx, cy, cz).with_rotation(rot),
    );
}

fn add_wall(solid: &mut Model, wall: &WallSegment) {
    let delta = wall.b - wall.a;
    let horiz = Vec2::new(delta.x, delta.z);
    let hlen = horiz.length();
    if hlen < 1e-4 {
        return;
    }
    let len3 = delta.length();
    let mid = (wall.a + wall.b) * 0.5 + Vec3::Y * (wall.height * 0.5);
    let yaw = (-delta.z).atan2(delta.x);
    let pitch = delta.y.atan2(hlen);
    let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_z(pitch);

    let (body_col, cap_col) = match wall.kind {
        WallKind::Timber => (Color::srgb(0.54, 0.34, 0.17), Color::srgb(0.68, 0.46, 0.24)),
        WallKind::Stone => (Color::srgb(0.56, 0.55, 0.52), Color::srgb(0.68, 0.67, 0.63)),
        WallKind::Castle => (Color::srgb(0.46, 0.45, 0.44), Color::srgb(0.60, 0.58, 0.55)),
    };

    solid.add(
        Cuboid::new(
            len3 + wall.half_thickness * 1.4,
            wall.height,
            wall.half_thickness * 2.0,
        ),
        body_col,
        Transform::from_translation(mid).with_rotation(rot),
    );
    solid.add(
        Cuboid::new(
            len3 + wall.half_thickness * 1.6,
            0.045,
            wall.half_thickness * 2.25,
        ),
        cap_col,
        Transform::from_translation(mid + Vec3::Y * (wall.height * 0.5)).with_rotation(rot),
    );
}

fn add_tee_markers(solid: &mut Model, tee: Vec3, tee_yaw: f32) {
    let rot = Quat::from_rotation_y(tee_yaw);
    solid.add(
        Cuboid::new(0.86, 0.016, 0.42),
        Color::srgb(0.16, 0.50, 0.22),
        Transform::from_translation(tee + Vec3::Y * 0.008).with_rotation(rot),
    );
    for side in [-0.36_f32, 0.36] {
        let offset = rot * Vec3::new(side, 0.045, 0.0);
        solid.add(
            Sphere::new(0.045).mesh().ico(1).unwrap(),
            Color::srgb(0.95, 0.78, 0.22),
            Transform::from_translation(tee + offset),
        );
    }
}

fn add_cup(solid: &mut Model, cup: Vec3) {
    // Crisp white inner rim ring & dark cup opening.
    solid.add(
        Cylinder::new(CUP_RADIUS + 0.025, 0.016)
            .mesh()
            .resolution(24),
        Color::srgb(0.94, 0.94, 0.95),
        Transform::from_translation(cup + Vec3::Y * 0.006),
    );
    solid.add(
        Cylinder::new(CUP_RADIUS - 0.01, 0.022)
            .mesh()
            .resolution(24),
        Color::srgb(0.06, 0.07, 0.08),
        Transform::from_translation(cup + Vec3::Y * 0.008),
    );
}

fn add_bumper(solid: &mut Model, glowing: &mut Model, bumper: &BumperPost) {
    solid.add(
        Cylinder::new(bumper.radius, bumper.height)
            .mesh()
            .resolution(20),
        Color::srgb(0.82, 0.22, 0.20),
        Transform::from_translation(bumper.base + Vec3::Y * (bumper.height * 0.5)),
    );
    solid.add(
        Cylinder::new(bumper.radius * 0.78, 0.07)
            .mesh()
            .resolution(20),
        Color::srgb(0.92, 0.74, 0.24),
        Transform::from_translation(bumper.base + Vec3::Y * (bumper.height + 0.03)),
    );
    glowing.add(
        Cylinder::new(bumper.radius + 0.012, 0.06)
            .mesh()
            .resolution(20),
        brighter(Color::srgb(1.0, 0.85, 0.25), 2.1),
        Transform::from_translation(bumper.base + Vec3::Y * (bumper.height * 0.55)),
    );
}

fn add_prop(solid: &mut Model, glowing: &mut Model, prop: &PropPlacement) {
    let base = Transform::from_translation(prop.pos)
        .with_rotation(Quat::from_rotation_y(prop.yaw))
        .with_scale(Vec3::splat(prop.scale));

    let place = |local: Transform| base * local;

    match prop.kind {
        PropKind::WindmillTower => {
            // Two stone arch pillars flanking the 1.3 m fairway opening + red-roofed tower above.
            let wall = Color::srgb(0.90, 0.86, 0.78);
            let roof = Color::srgb(0.76, 0.20, 0.16);
            let trim = Color::srgb(0.45, 0.30, 0.18);
            solid.add(
                Cuboid::new(0.65, 1.35, 0.70),
                wall,
                place(Transform::from_xyz(-1.05, 0.675, 0.0)),
            );
            solid.add(
                Cuboid::new(0.65, 1.35, 0.70),
                wall,
                place(Transform::from_xyz(1.05, 0.675, 0.0)),
            );
            solid.add(
                Cuboid::new(2.75, 1.55, 0.76),
                wall,
                place(Transform::from_xyz(0.0, 1.85, 0.0)),
            );
            solid.add(
                Cuboid::new(2.85, 0.12, 0.82),
                trim,
                place(Transform::from_xyz(0.0, 1.12, 0.0)),
            );
            solid.add(
                Cone::new(1.55, 1.35).mesh().resolution(8),
                roof,
                place(Transform::from_xyz(0.0, 3.28, 0.0)),
            );
        }
        PropKind::CastleArch => {
            let stone = Color::srgb(0.50, 0.49, 0.47);
            let dark = Color::srgb(0.36, 0.35, 0.34);
            for side in [-1.95_f32, 1.95] {
                solid.add(
                    Cylinder::new(0.48, 2.6).mesh().resolution(12),
                    stone,
                    place(Transform::from_xyz(side, 1.3, 0.0)),
                );
                solid.add(
                    Cone::new(0.58, 0.85).mesh().resolution(10),
                    Color::srgb(0.24, 0.36, 0.66),
                    place(Transform::from_xyz(side, 2.95, 0.0)),
                );
            }
            solid.add(
                Cuboid::new(3.6, 0.65, 0.55),
                dark,
                place(Transform::from_xyz(0.0, 2.15, 0.0)),
            );
        }
        PropKind::TimberArch => {
            let wood = Color::srgb(0.52, 0.33, 0.17);
            for side in [-0.75_f32, 0.75] {
                solid.add(
                    Cuboid::new(0.16, 1.55, 0.16),
                    wood,
                    place(Transform::from_xyz(side, 0.775, 0.0)),
                );
            }
            solid.add(
                Cuboid::new(1.85, 0.20, 0.22),
                wood,
                place(Transform::from_xyz(0.0, 1.58, 0.0)),
            );
        }
        PropKind::Pine => {
            solid.add(
                Cylinder::new(0.18, 1.1).mesh().resolution(8),
                Color::srgb(0.42, 0.26, 0.14),
                place(Transform::from_xyz(0.0, 0.55, 0.0)),
            );
            for (y, r, h) in [(1.5, 0.95, 1.4), (2.3, 0.74, 1.25), (3.0, 0.52, 1.05)] {
                solid.add(
                    Cone::new(r, h).mesh().resolution(9),
                    Color::srgb(0.15, 0.44, 0.20),
                    place(Transform::from_xyz(0.0, y, 0.0)),
                );
            }
        }
        PropKind::Boulder => {
            solid.add_flat(
                Sphere::new(0.65).mesh().ico(1).unwrap(),
                Color::srgb(0.54, 0.53, 0.50),
                place(Transform::from_xyz(0.0, 0.38, 0.0).with_scale(Vec3::new(1.2, 0.78, 1.0))),
            );
        }
        PropKind::Lantern => {
            solid.add(
                Cylinder::new(0.055, 1.15).mesh().resolution(8),
                Color::srgb(0.24, 0.23, 0.24),
                place(Transform::from_xyz(0.0, 0.575, 0.0)),
            );
            glowing.add(
                Sphere::new(0.12).mesh().ico(1).unwrap(),
                brighter(Color::srgb(1.0, 0.88, 0.50), 2.5),
                place(Transform::from_xyz(0.0, 1.20, 0.0)),
            );
        }
        PropKind::FlowerBed => {
            solid.add(
                Cylinder::new(0.52, 0.14).mesh().resolution(12),
                Color::srgb(0.46, 0.30, 0.16),
                place(Transform::from_xyz(0.0, 0.07, 0.0)),
            );
            let petals = [
                Color::srgb(0.95, 0.32, 0.38),
                Color::srgb(0.98, 0.82, 0.22),
                Color::srgb(0.95, 0.50, 0.78),
            ];
            for i in 0..6 {
                let a = TAU * i as f32 / 6.0;
                solid.add(
                    Sphere::new(0.11).mesh().ico(1).unwrap(),
                    petals[i % petals.len()],
                    place(Transform::from_xyz(a.cos() * 0.26, 0.18, a.sin() * 0.26)),
                );
            }
        }
    }
}

fn spawn_animated_obstacle(
    motion: ObstacleMotion,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    commands: &mut Commands,
) {
    let mut model = Model::default();
    let initial_tf = match motion {
        ObstacleMotion::Windmill {
            hub,
            shaft_xz,
            blade_length,
            blade_half_width,
            blade_half_thickness,
            blade_count,
            ..
        } => {
            model.add(
                Cylinder::new(0.15, 0.26).mesh().resolution(12),
                Color::srgb(0.45, 0.30, 0.18),
                Transform::from_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
            );
            let count = blade_count.max(1);
            let len = (blade_length - 0.15).max(0.1);
            for i in 0..count {
                let a = TAU * f32::from(i) / f32::from(count);
                let rot = Quat::from_rotation_z(a);
                let offset = rot * Vec3::new(0.0, 0.15 + len * 0.5, 0.0);
                model.add(
                    Cuboid::new(blade_half_width * 2.0, len, blade_half_thickness * 2.0),
                    Color::srgb(0.84, 0.62, 0.34),
                    Transform::from_translation(offset).with_rotation(rot),
                );
            }
            let shaft_dir = Vec3::new(shaft_xz.x, 0.0, shaft_xz.y).normalize_or(Vec3::Z);
            Transform::from_translation(hub)
                .with_rotation(Quat::from_rotation_arc(Vec3::Z, shaft_dir))
        }
        ObstacleMotion::Slider {
            start, half_size, ..
        } => {
            model.add(
                Cuboid::from_size(half_size * 2.0),
                Color::srgb(0.84, 0.26, 0.22),
                Transform::IDENTITY,
            );
            model.add(
                Cuboid::new(half_size.x * 2.04, 0.05, half_size.z * 2.04),
                Color::srgb(0.96, 0.84, 0.28),
                Transform::from_xyz(0.0, half_size.y * 0.35, 0.0),
            );
            Transform::from_translation(start)
        }
        ObstacleMotion::Spinner {
            pivot,
            half_length,
            half_width,
            height,
            ..
        } => {
            model.add(
                Cylinder::new(0.20, height + 0.12).mesh().resolution(14),
                Color::srgb(0.88, 0.72, 0.24),
                Transform::from_xyz(0.0, (height + 0.12) * 0.5, 0.0),
            );
            model.add(
                Cuboid::new(half_length * 2.0, height, half_width * 2.0),
                Color::srgb(0.76, 0.24, 0.22),
                Transform::from_xyz(0.0, height * 0.5, 0.0),
            );
            Transform::from_translation(pivot)
        }
    };

    let mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.52,
        ..default()
    });
    commands.spawn((
        HoleVisual,
        AnimatedObstacle { motion },
        Mesh3d(meshes.add(model.build())),
        MeshMaterial3d(mat),
        initial_tf,
        DespawnOnExit(PHASE),
    ));
}

fn animate_obstacles(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    start: Option<Single<&StartTick>>,
    mut obstacles: Query<(&AnimatedObstacle, &mut Transform)>,
) {
    let hole_time = start.map_or(0.0, |s| {
        hole_elapsed_seconds(**s, timeline.tick(), fixed.timestep())
    });
    for (obs, mut tf) in &mut obstacles {
        match obs.motion {
            ObstacleMotion::Windmill {
                hub,
                shaft_xz,
                omega,
                phase,
                ..
            } => {
                let shaft_dir = Vec3::new(shaft_xz.x, 0.0, shaft_xz.y).normalize_or(Vec3::Z);
                let base_rot = Quat::from_rotation_arc(Vec3::Z, shaft_dir);
                let angle = rotor_angle(omega, phase, hole_time);
                tf.translation = hub;
                tf.rotation = base_rot * Quat::from_rotation_z(angle);
            }
            ObstacleMotion::Slider {
                start,
                end,
                speed,
                phase,
                ..
            } => {
                let (pos, _) = slider_pose(start, end, speed, phase, hole_time);
                tf.translation = pos;
            }
            ObstacleMotion::Spinner {
                pivot,
                omega,
                phase,
                ..
            } => {
                tf.translation = pivot;
                tf.rotation = Quat::from_rotation_y(rotor_angle(omega, phase, hole_time));
            }
        }
    }
}

fn lift_flagstick(
    time: Res<Time>,
    balls: Query<&BallState>,
    mut flags: Query<(&Flagstick, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (flag, mut tf) in &mut flags {
        let closest = balls
            .iter()
            .map(|b| Vec2::new(b.position.x, b.position.z).distance(flag.cup_xz))
            .fold(f32::INFINITY, f32::min);
        let lift = if closest < 1.8 { 1.35 } else { 0.0 };
        let target_y = flag.base_y + lift;
        let alpha = 1.0 - (-10.0 * dt).exp();
        tf.translation.y += (target_y - tf.translation.y) * alpha;
    }
}
