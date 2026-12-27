//! Non-colliding architectural details and themed accent lights mounted on and above 3D Shooter's
//! perimeter walls. Everything here stays outside the playable floor volume so solid arena meshes
//! and colliders remain a 1:1 match while each map gets its own skyline, silhouette and lighting.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::scenery::ArenaLook;
use crate::minigames::model::Model;
use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::arena::ArenaId;
use crate::minigames::shooter3d::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};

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
            ArenaId::Courtyard => add_courtyard_details(&mut details, look),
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

/// Shared corner watchtowers, stadium floodlight masts, wall pilasters and upper cornice beacons.
fn add_shared_perimeter(details: &mut ArenaDetails, look: &ArenaLook) {
    let wall_dark = darkened(look.wall, 0.72);
    let wall_cap = darkened(look.wall, 1.15);
    let steel = Color::srgb(0.26, 0.29, 0.36);
    let trim_glow = glow(look.trim, DETAIL_GLOW);
    let flood_glow = glow(Color::srgb(1.0, 0.96, 0.88), DETAIL_GLOW * 1.4);

    // Four corner pylons with beacon collars and angled floodlight masts.
    for sx in [-1.0_f32, 1.0] {
        for sz in [-1.0_f32, 1.0] {
            let cx = sx * (ARENA_HALF_X + 0.75);
            let cz = sz * (ARENA_HALF_Z + 0.75);
            let tower_h = WALL_HEIGHT + 2.4;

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

            // Angled stadium floodlight mast rising above the pylon.
            let mast_base = Vec3::new(cx, tower_h + 0.3, cz);
            let inward = Vec3::new(-sx, 0.0, -sz).normalize();
            let mast_top = mast_base + Vec3::Y * 2.6 + inward * 0.45;
            details
                .structural
                .add_stick(mast_base, mast_top, 0.11, steel);

            // Floodlight crossbar and glowing lamp face tilted inward.
            let yaw = (-sx).atan2(-sz);
            let head_rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(0.45);
            details.structural.add(
                Cuboid::new(1.5, 0.36, 0.28),
                steel,
                Transform::from_translation(mast_top).with_rotation(head_rot),
            );
            details.glowing.add(
                Cuboid::new(1.32, 0.22, 0.10),
                flood_glow,
                Transform::from_translation(mast_top + inward * 0.14).with_rotation(head_rot),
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

/// Courtyard: sunny park pergola beams above the north/south walls and parapet planter boxes.
fn add_courtyard_details(details: &mut ArenaDetails, look: &ArenaLook) {
    let timber = Color::srgb(0.46, 0.30, 0.20);
    let planter = Color::srgb(0.72, 0.42, 0.28);
    let foliage = Color::srgb(0.24, 0.54, 0.28);

    // Pergola frames perched atop the north and south walls over the side balconies.
    for sz in [-1.0_f32, 1.0] {
        let wz = sz * (ARENA_HALF_Z + 0.45);
        for x in [-6.0_f32, -2.0, 2.0, 6.0] {
            details.structural.add(
                Cuboid::new(0.32, 1.8, 0.32),
                timber,
                Transform::from_xyz(x, WALL_HEIGHT + 0.9, wz),
            );
        }
        details.structural.add(
            Cuboid::new(13.2, 0.28, 0.50),
            timber,
            Transform::from_xyz(0.0, WALL_HEIGHT + 1.85, wz),
        );
        // Cross rafters overhanging slightly into the skyline (y > WALL_HEIGHT).
        for i in -5..=5 {
            let rx = i as f32 * 1.2;
            details.structural.add(
                Cuboid::new(0.18, 0.16, 1.7),
                timber,
                Transform::from_xyz(rx, WALL_HEIGHT + 2.04, wz - sz * 0.35),
            );
        }
    }

    // Parapet planter boxes with stylized hedges along the east/west walls.
    for sx in [-1.0_f32, 1.0] {
        let wx = sx * (ARENA_HALF_X + 0.45);
        for z in [-8.0_f32, 0.0, 8.0] {
            details.structural.add(
                Cuboid::new(0.85, 0.55, 2.4),
                planter,
                Transform::from_xyz(wx, WALL_HEIGHT + 0.28, z),
            );
            for offset in [-0.75_f32, 0.0, 0.75] {
                details.structural.add(
                    Sphere::new(0.48).mesh().uv(10, 6),
                    foliage,
                    Transform::from_xyz(wx, WALL_HEIGHT + 0.85, z + offset)
                        .with_scale(Vec3::new(0.85, 1.15, 0.85)),
                );
            }
        }
    }

    // Subtle warm sunlight bounce lights near the four fort wings.
    let warm = Color::srgb(1.0, 0.94, 0.82);
    for (x, z) in [(-18.0, -7.0), (-18.0, 7.0), (18.0, -7.0), (18.0, 7.0)] {
        details
            .lights
            .push((Vec3::new(x, 4.8, z), warm, 45_000.0, 14.0));
    }
    let _ = look;
}

/// Bridge: steel girder arches flanking the viaduct axis, sunset parapet lamps and overhead cables.
fn add_bridge_details(details: &mut ArenaDetails, look: &ArenaLook) {
    let steel = Color::srgb(0.48, 0.20, 0.22);
    let lamp_post = Color::srgb(0.22, 0.20, 0.28);
    let amber = Color::srgb(1.0, 0.66, 0.26);
    let amber_glow = glow(amber, DETAIL_GLOW * 1.4);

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

    // Sunset parapet street lamps along north and south walls.
    for x in [-12.0_f32, 0.0, 12.0] {
        for sz in [-1.0_f32, 1.0] {
            let wz = sz * (ARENA_HALF_Z + 0.45);
            let base = Vec3::new(x, WALL_HEIGHT, wz);
            let top = base + Vec3::Y * 2.2;
            let arm = top + Vec3::new(0.0, 0.15, -sz * 0.65);
            details.structural.add_stick(base, top, 0.09, lamp_post);
            details.structural.add_stick(top, arm, 0.07, lamp_post);
            details.glowing.add(
                Sphere::new(0.24).mesh().uv(10, 6),
                amber_glow,
                Transform::from_translation(arm - Vec3::Y * 0.12),
            );
        }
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
            details.structural.add_stick(
                Vec3::new(x0, y0, z),
                Vec3::new(x1, y1, z),
                0.05,
                lamp_post,
            );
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

/// Pyramid: sandstone battlements, gilded corner obelisks with turquoise capstones and braziers.
fn add_pyramid_details(details: &mut ArenaDetails, look: &ArenaLook) {
    let sandstone = darkened(look.wall, 1.05);
    let gold = Color::srgb(0.92, 0.72, 0.28);
    let bowl = Color::srgb(0.28, 0.22, 0.18);
    let turquoise_glow = glow(look.trim, DETAIL_GLOW * 1.2);
    let fire = Color::srgb(1.0, 0.55, 0.18);
    let fire_glow = glow(fire, DETAIL_GLOW * 1.6);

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

    // Tall corner obelisks with glowing turquoise tips + desert brazier bowls on wall pedestals.
    for sx in [-1.0_f32, 1.0] {
        for sz in [-1.0_f32, 1.0] {
            let ox = sx * (ARENA_HALF_X + 0.75);
            let oz = sz * (ARENA_HALF_Z + 0.75);
            let base_y = WALL_HEIGHT + 2.75;
            details.structural.add(
                Cuboid::new(0.75, 2.6, 0.75),
                gold,
                Transform::from_xyz(ox, base_y + 1.3, oz),
            );
            details.glowing.add(
                Cone::new(0.55, 0.95).mesh().resolution(4),
                turquoise_glow,
                Transform::from_xyz(ox, base_y + 3.05, oz)
                    .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4)),
            );

            // Brazier bowl perched on the wall top just inward from each corner.
            let bx = sx * (ARENA_HALF_X + 0.45);
            let bz = sz * (ARENA_HALF_Z - 3.5);
            details.structural.add(
                Cylinder::new(0.52, 0.45).mesh().resolution(10),
                bowl,
                Transform::from_xyz(bx, WALL_HEIGHT + 0.25, bz),
            );
            details.glowing.add(
                Sphere::new(0.36).mesh().uv(10, 6),
                fire_glow,
                Transform::from_xyz(bx, WALL_HEIGHT + 0.62, bz),
            );
            details.lights.push((
                Vec3::new(sx * (ARENA_HALF_X - 2.0), WALL_HEIGHT + 0.8, bz),
                fire,
                80_000.0,
                18.0,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ArenaDetails;
    use crate::minigames::shooter3d::arena::ArenaId;
    use crate::minigames::shooter3d::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};
    use crate::minigames::shooter3d::visuals::scenery::look;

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
