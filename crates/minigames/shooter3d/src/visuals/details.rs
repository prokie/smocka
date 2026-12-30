//! Non-colliding architectural details and themed accent lights mounted on and above 3D Shooter's
//! perimeter walls. Everything here stays outside the playable floor volume so solid arena meshes
//! and colliders remain a 1:1 match while each map gets its own skyline, silhouette and lighting. The
//! Blender models that stand on and behind the walls are in [`props`](super::props).

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::props::{FIRE_FROM_CORNER, TOWER_OUT, TOWER_TOP};
use super::scenery::ArenaLook;
use crate::PHASE;
use crate::arena::ArenaId;
use crate::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};
use smocka_shared::minigames::model::Model;

/// How bright glowing architectural trim and beacons shine.
const DETAIL_GLOW: f32 = 3.2;

/// Batched architectural details and accent point lights for one arena.
struct ArenaDetails {
    /// Metallic/stone structural architecture (pylons, buttresses, trusses, battlements).
    structural: Model,
    /// Unlit HDR glowing fixtures (beacons, neon strips, floodlights, brazier embers).
    glowing: Model,
    /// Subtle non-shadow-casting accent lights reinforcing each arena's mood.
    lights: Vec<(Vec3, Color, f32, f32)>,
}

impl ArenaDetails {
    fn of(arena: ArenaId, look: &ArenaLook) -> Self {
        let mut details = Self {
            structural: Model::default(),
            glowing: Model::default(),
            lights: Vec::new(),
        };
        add_shared_perimeter(&mut details, look);
        match arena {
            ArenaId::Courtyard => add_courtyard_details(&mut details),
            ArenaId::Bridge => add_bridge_details(&mut details, look),
            ArenaId::Pillars => add_pillars_details(&mut details, look),
            ArenaId::Pyramid => add_pyramid_details(&mut details, look),
        }
        details
    }
}

/// Spawn batched architectural details and accent lights for `arena`, all despawned on exiting
/// [`PHASE`].
pub(super) fn spawn_arena_details(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    arena: ArenaId,
    look: &ArenaLook,
) {
    let details = ArenaDetails::of(arena, look);

    if !details.structural.positions.is_empty() {
        let material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.42,
            metallic: 0.32,
            clearcoat: 0.20,
            clearcoat_perceptual_roughness: 0.28,
            ..default()
        });
        commands.spawn((
            Mesh3d(meshes.add(details.structural.build())),
            MeshMaterial3d(material),
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ));
    }

    if !details.glowing.positions.is_empty() {
        let material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..default()
        });
        commands.spawn((
            Mesh3d(meshes.add(details.glowing.build())),
            MeshMaterial3d(material),
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ));
    }

    for (pos, color, intensity, range) in details.lights {
        commands.spawn((
            PointLight {
                color,
                intensity,
                range,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(pos),
            DespawnOnExit(PHASE),
        ));
    }
}

fn glow(color: Color, mult: f32) -> LinearRgba {
    color.to_linear() * mult
}

fn darkened(color: Color, factor: f32) -> LinearRgba {
    let c = color.to_linear();
    LinearRgba::rgb(c.red * factor, c.green * factor, c.blue * factor)
}

/// Shared corner watchtowers, wall pilasters and upper cornice beacons.
fn add_shared_perimeter(details: &mut ArenaDetails, look: &ArenaLook) {
    let wall_dark = darkened(look.wall, 0.72);
    let wall_cap = darkened(look.wall, 1.15);
    let trim_glow = glow(look.trim, DETAIL_GLOW);

    // Four corner pylons with beacon collars. `props` puts floodlights or obelisks on them.
    for sx in [-1.0_f32, 1.0] {
        for sz in [-1.0_f32, 1.0] {
            let cx = sx * (ARENA_HALF_X + TOWER_OUT);
            let cz = sz * (ARENA_HALF_Z + TOWER_OUT);
            let tower_h = TOWER_TOP - 0.32;

            // Main pylon shaft (inner edge at 24.75 - 0.75 = 24.0, flush with outer wall).
            details.structural.add(
                Cuboid::new(1.5, tower_h, 1.5),
                wall_dark,
                Transform::from_xyz(cx, tower_h * 0.5, cz),
            );
            // Stepped crown cap.
            details.structural.add(
                Cuboid::new(1.85, 0.32, 1.85),
                wall_cap,
                Transform::from_xyz(cx, tower_h + 0.16, cz),
            );
            // Glowing beacon collar around the pylon top.
            details.glowing.add(
                Cuboid::new(1.62, 0.22, 1.62),
                trim_glow,
                Transform::from_xyz(cx, tower_h - 0.45, cz),
            );
        }
    }

    // Wall pilasters and glowing upper cornice accent bars every 8 m along north/south walls.
    for x in [-16.0_f32, -8.0, 0.0, 8.0, 16.0] {
        for sz in [-1.0_f32, 1.0] {
            let pz = sz * (ARENA_HALF_Z + 0.55);
            details.structural.add(
                Cuboid::new(0.85, WALL_HEIGHT + 0.45, 0.90),
                wall_dark,
                Transform::from_xyz(x, (WALL_HEIGHT + 0.45) * 0.5, pz),
            );
            details.structural.add(
                Cuboid::new(1.05, 0.22, 1.05),
                wall_cap,
                Transform::from_xyz(x, WALL_HEIGHT + 0.56, pz),
            );
            // Flush inner-upper accent bar.
            details.glowing.add(
                Cuboid::new(0.28, 1.15, 0.06),
                trim_glow,
                Transform::from_xyz(x, WALL_HEIGHT - 0.85, sz * (ARENA_HALF_Z - 0.04)),
            );
        }
    }

    // Wall pilasters and glowing upper cornice accent bars along east/west walls.
    for z in [-12.0_f32, -4.0, 4.0, 12.0] {
        for sx in [-1.0_f32, 1.0] {
            let px = sx * (ARENA_HALF_X + 0.55);
            details.structural.add(
                Cuboid::new(0.90, WALL_HEIGHT + 0.45, 0.85),
                wall_dark,
                Transform::from_xyz(px, (WALL_HEIGHT + 0.45) * 0.5, z),
            );
            details.structural.add(
                Cuboid::new(1.05, 0.22, 1.05),
                wall_cap,
                Transform::from_xyz(px, WALL_HEIGHT + 0.56, z),
            );
            details.glowing.add(
                Cuboid::new(0.06, 1.15, 0.28),
                trim_glow,
                Transform::from_xyz(sx * (ARENA_HALF_X - 0.04), WALL_HEIGHT - 0.85, z),
            );
        }
    }
}

/// Courtyard: just the light. Its pergolas, planters and trees are models.
fn add_courtyard_details(details: &mut ArenaDetails) {
    // Subtle warm sunlight bounce lights near the four fort wings.
    let warm = Color::srgb(1.0, 0.94, 0.82);
    for (x, z) in [(-18.0, -7.0), (-18.0, 7.0), (18.0, -7.0), (18.0, 7.0)] {
        details
            .lights
            .push((Vec3::new(x, 4.8, z), warm, 45_000.0, 14.0));
    }
}

/// Bridge: steel girder arches flanking the viaduct axis and overhead cables.
fn add_bridge_details(details: &mut ArenaDetails, look: &ArenaLook) {
    let steel = Color::srgb(0.48, 0.20, 0.22);
    let cable = Color::srgb(0.22, 0.20, 0.28);
    let amber = Color::srgb(1.0, 0.66, 0.26);

    // Tall viaduct portal arches above the east and west walls aligned with the bridge.
    for sx in [-1.0_f32, 1.0] {
        let wx = sx * (ARENA_HALF_X + 0.45);
        for sz in [-1.0_f32, 1.0] {
            details.structural.add(
                Cuboid::new(0.55, 3.6, 0.55),
                steel,
                Transform::from_xyz(wx, WALL_HEIGHT + 1.8, sz * 3.2),
            );
        }
        details.structural.add(
            Cuboid::new(0.55, 0.45, 7.0),
            steel,
            Transform::from_xyz(wx, WALL_HEIGHT + 3.6, 0.0),
        );
        // Diagonal bracing struts.
        for sz in [-1.0_f32, 1.0] {
            details.structural.add_stick(
                Vec3::new(wx, WALL_HEIGHT + 1.8, sz * 3.1),
                Vec3::new(wx, WALL_HEIGHT + 3.5, sz * 1.4),
                0.10,
                steel,
            );
        }
        details.glowing.add(
            Cuboid::new(0.18, 0.18, 5.6),
            glow(look.trim, DETAIL_GLOW),
            Transform::from_xyz(wx - sx * 0.24, WALL_HEIGHT + 3.55, 0.0),
        );
    }

    // High suspension cables strung between the east and west corner towers.
    for sz in [-1.0_f32, 1.0] {
        let z = sz * (ARENA_HALF_Z + 0.6);
        let segs = 12;
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let x0 = (-ARENA_HALF_X).lerp(ARENA_HALF_X, t0);
            let x1 = (-ARENA_HALF_X).lerp(ARENA_HALF_X, t1);
            let sag0 = 1.6 * (1.0 - (2.0 * t0 - 1.0).powi(2));
            let sag1 = 1.6 * (1.0 - (2.0 * t1 - 1.0).powi(2));
            let y0 = WALL_HEIGHT + 3.2 - sag0;
            let y1 = WALL_HEIGHT + 3.2 - sag1;
            details
                .structural
                .add_stick(Vec3::new(x0, y0, z), Vec3::new(x1, y1, z), 0.05, cable);
        }
    }

    // Warm sunset accent lights casting orange glow along the outer lanes.
    for (x, z) in [(-12.0, -14.5), (12.0, -14.5), (-12.0, 14.5), (12.0, 14.5)] {
        details
            .lights
            .push((Vec3::new(x, 6.2, z), amber, 75_000.0, 18.0));
    }
}

/// Pillars: cyber night hall with overhead gantry ribs, neon wall bars and magenta/cyan lights.
fn add_pillars_details(details: &mut ArenaDetails, look: &ArenaLook) {
    let frame = Color::srgb(0.18, 0.20, 0.30);
    let magenta = Color::srgb(0.95, 0.25, 1.0);
    let cyan = Color::srgb(0.25, 0.90, 1.0);
    let magenta_glow = glow(magenta, DETAIL_GLOW * 1.25);
    let cyan_glow = glow(cyan, DETAIL_GLOW * 1.25);

    // Three high overhead cyber-gantry ribs spanning across the arena (y = 7.4..8.6 m).
    for (index, x) in [-12.0_f32, 0.0, 12.0].into_iter().enumerate() {
        let beam_y = WALL_HEIGHT + 2.8;
        // Vertical risers anchored on the north and south wall tops.
        for sz in [-1.0_f32, 1.0] {
            let wz = sz * (ARENA_HALF_Z + 0.5);
            details.structural.add(
                Cuboid::new(0.55, 2.9, 0.55),
                frame,
                Transform::from_xyz(x, WALL_HEIGHT + 1.45, wz),
            );
        }
        // Overhead truss beam.
        details.structural.add(
            Cuboid::new(0.45, 0.45, ARENA_HALF_Z * 2.0 + 1.2),
            frame,
            Transform::from_xyz(x, beam_y, 0.0),
        );
        // Neon strip running along the underside of the overhead gantry.
        let strip_glow = if index % 2 == 0 {
            cyan_glow
        } else {
            magenta_glow
        };
        details.glowing.add(
            Cuboid::new(0.16, 0.14, ARENA_HALF_Z * 2.0 - 1.0),
            strip_glow,
            Transform::from_xyz(x, beam_y - 0.26, 0.0),
        );
    }

    // Horizontal neon billboard bars along the upper inner walls.
    for sz in [-1.0_f32, 1.0] {
        let z = sz * (ARENA_HALF_Z - 0.04);
        for (x, c) in [(-12.0, cyan_glow), (0.0, magenta_glow), (12.0, cyan_glow)] {
            details.glowing.add(
                Cuboid::new(4.2, 0.16, 0.06),
                c,
                Transform::from_xyz(x, WALL_HEIGHT - 0.55, z),
            );
        }
    }

    // Moody magenta/cyan corner point lights for night-arena specular reflections.
    for (x, z, color) in [
        (-19.0, -14.0, cyan),
        (19.0, 14.0, cyan),
        (19.0, -14.0, magenta),
        (-19.0, 14.0, magenta),
    ] {
        details
            .lights
            .push((Vec3::new(x, 5.4, z), color, 95_000.0, 22.0));
    }
    let _ = look;
}

/// Pyramid: sandstone battlements, the blocks its statues lie on, and the light of its fires.
fn add_pyramid_details(details: &mut ArenaDetails, look: &ArenaLook) {
    let sandstone = darkened(look.wall, 1.05);
    let fire = Color::srgb(1.0, 0.55, 0.18);

    // Sandstone battlements (merlons) along the north/south and east/west wall tops.
    for i in -10..=10 {
        let x = i as f32 * 2.2;
        for sz in [-1.0_f32, 1.0] {
            details.structural.add(
                Cuboid::new(1.15, 0.72, 0.90),
                sandstone,
                Transform::from_xyz(x, WALL_HEIGHT + 0.36, sz * (ARENA_HALF_Z + 0.45)),
            );
        }
    }
    for i in -7..=7 {
        let z = i as f32 * 2.2;
        for sx in [-1.0_f32, 1.0] {
            details.structural.add(
                Cuboid::new(0.90, 0.72, 1.15),
                sandstone,
                Transform::from_xyz(sx * (ARENA_HALF_X + 0.45), WALL_HEIGHT + 0.36, z),
            );
        }
    }

    // What the statues half way along each wall lie on, behind the wall.
    let deep = 3.4;
    for (at, size) in [
        (Vec3::X * (ARENA_HALF_X + 1.0), Vec3::new(deep, 0.0, 2.3)),
        (Vec3::Z * (ARENA_HALF_Z + 1.0), Vec3::new(2.3, 0.0, deep)),
    ] {
        let out = at + at.normalize() * deep / 2.0;
        for side in [-1.0_f32, 1.0] {
            details.structural.add(
                Cuboid::from_size(size.with_y(WALL_HEIGHT)),
                sandstone,
                Transform::from_translation((out * side).with_y(WALL_HEIGHT / 2.0)),
            );
        }
    }

    // Firelight from the bowls on the east and west walls.
    for sx in [-1.0_f32, 1.0] {
        for sz in [-1.0_f32, 1.0] {
            let z = sz * (ARENA_HALF_Z - FIRE_FROM_CORNER);
            let at = Vec3::new(sx * (ARENA_HALF_X - 2.0), WALL_HEIGHT + 0.8, z);
            details.lights.push((at, fire, 80_000.0, 18.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ArenaDetails;
    use crate::arena::ArenaId;
    use crate::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};
    use crate::visuals::scenery::look;

    #[test]
    fn every_arena_has_deterministic_details_within_triangle_budget() {
        for arena in ArenaId::ALL {
            let a = ArenaDetails::of(arena, look(arena));
            let b = ArenaDetails::of(arena, look(arena));
            assert!(!a.structural.positions.is_empty(), "{arena:?}");
            assert!(!a.glowing.positions.is_empty(), "{arena:?}");
            assert_eq!(a.structural.positions, b.structural.positions);
            assert_eq!(a.glowing.positions, b.glowing.positions);
            let tris = (a.structural.indices.len() + a.glowing.indices.len()) / 3;
            assert!(tris < 25_000, "{arena:?} details had {tris} triangles");
        }
    }

    #[test]
    fn details_stay_clear_of_the_playable_floor_volume() {
        for arena in ArenaId::ALL {
            let details = ArenaDetails::of(arena, look(arena));
            for model in [&details.structural, &details.glowing] {
                for &p in &model.positions {
                    assert!(
                        p.x.abs() >= ARENA_HALF_X - 0.15
                            || p.z.abs() >= ARENA_HALF_Z - 0.15
                            || p.y >= WALL_HEIGHT - 0.5,
                        "{arena:?} detail vertex {p} intrudes into playable arena volume"
                    );
                }
            }
        }
    }
}
