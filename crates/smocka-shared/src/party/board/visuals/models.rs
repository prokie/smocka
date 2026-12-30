//! Procedural 3D meshes and die face geometry for the party board island.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;

use super::super::layout::{all_tiles, tile};
use super::{
    BATTERY_CORE_COLOR, BATTERY_STEEL_COLOR, BRIDGE_COLOR, CAMERA_OFFSET, CLIFF_COLOR,
    CRYSTAL_COLOR, DEPTH_RING_COLOR, DIE_PIP, DIE_PIP_RED, DIE_WHITE, GOLD_COLOR, GRASS_COLOR,
    GRASS_HILL_COLOR, MINE_CORE_COLOR, MINE_SHELL_COLOR, PINE_COLOR, ROCK_COLOR, ROCK_SPOTS,
    SAND_COLOR, TOKEN_EYE_COLOR, TREE_SPOTS, TRUNK_COLOR, tile_color,
};
use crate::minigames::lighting::brighter;
use crate::minigames::model::Model;

/// Build the static floating island, bridges, tiles, and central shrine into one lit `solid` mesh
/// and one glowing `neon` mesh. Trees and rocks are baked in only when their `.glb` scenes are
/// absent.
pub(super) fn build_island_models(
    with_procedural_trees: bool,
    with_procedural_rocks: bool,
) -> (Model, Model) {
    let mut solid = Model::default();
    let mut neon = Model::default();

    // Main elliptical grass plateau + sandy rim + rocky underside cliff.
    let plateau = Cylinder::new(1.0, 0.36).mesh().resolution(36);
    solid.add(
        plateau,
        GRASS_COLOR,
        Transform::from_xyz(0.0, -0.18, 0.0).with_scale(Vec3::new(14.8, 1.0, 12.2)),
    );
    let sand_rim = Cylinder::new(1.0, 0.32).mesh().resolution(36);
    solid.add(
        sand_rim,
        SAND_COLOR,
        Transform::from_xyz(0.0, -0.34, 0.0).with_scale(Vec3::new(15.4, 1.0, 12.8)),
    );
    let cliff_upper = Cylinder::new(1.0, 1.8).mesh().resolution(24);
    solid.add_flat(
        cliff_upper,
        CLIFF_COLOR,
        Transform::from_xyz(0.0, -1.35, 0.0).with_scale(Vec3::new(13.8, 1.0, 11.4)),
    );
    let cliff_lower = Cone::new(1.0, 4.4).mesh().resolution(18);
    solid.add_flat(
        cliff_lower,
        CLIFF_COLOR,
        Transform::from_xyz(0.0, -4.4, 0.0)
            .with_rotation(Quat::from_rotation_x(PI))
            .with_scale(Vec3::new(12.2, 1.0, 10.0)),
    );

    // Central grassy hill and glowing crystal obelisk landmark.
    solid.add(
        Cylinder::new(3.1, 0.55).mesh().resolution(18),
        GRASS_HILL_COLOR,
        Transform::from_xyz(0.0, 0.25, 0.0),
    );
    solid.add_flat(
        Cylinder::new(0.85, 0.45).mesh().resolution(6),
        ROCK_COLOR,
        Transform::from_xyz(0.0, 0.72, 0.0),
    );
    neon.add_flat(
        Cone::new(0.45, 2.2).mesh().resolution(6),
        brighter(CRYSTAL_COLOR, 2.4),
        Transform::from_xyz(0.0, 2.0, 0.0),
    );

    // Floating ocean depth rings under the island.
    for (radius_x, radius_z, y) in [(17.5, 14.5, -3.5), (20.5, 17.0, -7.5), (24.0, 20.0, -12.0)] {
        let ring = Torus {
            major_radius: 1.0,
            minor_radius: 0.008,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(48);
        neon.add(
            ring,
            DEPTH_RING_COLOR,
            Transform::from_xyz(0.0, y, 0.0).with_scale(Vec3::new(radius_x, 1.0, radius_z)),
        );
    }

    // Fallback procedural pine trees when `tree.glb` is absent.
    if with_procedural_trees {
        for (i, pos) in TREE_SPOTS.into_iter().enumerate() {
            let scale = 0.85 + (i % 3) as f32 * 0.18;
            solid.add(
                Cylinder::new(0.14 * scale, 0.7 * scale)
                    .mesh()
                    .resolution(8),
                TRUNK_COLOR,
                Transform::from_translation(pos + Vec3::Y * (0.35 * scale)),
            );
            solid.add_flat(
                Cone::new(0.75 * scale, 1.45 * scale).mesh().resolution(7),
                PINE_COLOR,
                Transform::from_translation(pos + Vec3::Y * (1.25 * scale)),
            );
            solid.add_flat(
                Cone::new(0.55 * scale, 1.15 * scale).mesh().resolution(7),
                GRASS_HILL_COLOR,
                Transform::from_translation(pos + Vec3::Y * (1.95 * scale)),
            );
        }
    }

    // Fallback procedural rocks when `rock.glb` is absent.
    if with_procedural_rocks {
        for (pos, scale) in ROCK_SPOTS {
            solid.add_flat(
                Sphere::new(scale).mesh().ico(1).unwrap(),
                ROCK_COLOR,
                Transform::from_translation(pos + Vec3::Y * (scale * 0.45))
                    .with_scale(Vec3::new(1.2, 0.7, 1.0)),
            );
        }
    }

    // Bridges and directional chevrons along every directed edge.
    for entry in all_tiles() {
        let from = Vec3::new(entry.position.x, 0.04, entry.position.y);
        for &next_id in entry.next {
            let to = Vec3::new(tile(next_id).position.x, 0.04, tile(next_id).position.y);
            let delta = to - from;
            let len = delta.length();
            if len < 0.1 {
                continue;
            }
            let dir = delta / len;
            let yaw = dir.x.atan2(dir.z);
            let mid = (from + to) * 0.5;
            solid.add(
                Cuboid::new(0.55, 0.08, (len - 1.5).max(0.4)),
                BRIDGE_COLOR,
                Transform::from_translation(mid).with_rotation(Quat::from_rotation_y(yaw)),
            );
            neon.add_flat(
                Cone::new(0.24, 0.42).mesh().resolution(3),
                brighter(GOLD_COLOR, 1.8),
                Transform::from_translation(mid + Vec3::Y * 0.09)
                    .with_rotation(Quat::from_rotation_y(yaw) * Quat::from_rotation_x(FRAC_PI_2)),
            );
        }
    }

    // Raised color-coded tile pads and glowing outer rings.
    for entry in all_tiles() {
        let at = Vec3::new(entry.position.x, 0.08, entry.position.y);
        let color = tile_color(entry.kind);
        solid.add(
            Cylinder::new(0.95, 0.16).mesh().resolution(20),
            color,
            Transform::from_translation(at),
        );
        let ring = Torus {
            major_radius: 0.98,
            minor_radius: 0.06,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(24);
        neon.add(
            ring,
            brighter(color, 2.2),
            Transform::from_translation(at + Vec3::Y * 0.07),
        );
    }

    solid.shade(-4.0, 2.0);
    (solid, neon)
}

/// Glowing 3D Power Battery Station (dark steel pad + glowing cyan/gold Power Battery cell).
pub(super) fn build_battery_model() -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.62, 0.18).mesh().resolution(16),
        BATTERY_STEEL_COLOR,
        Transform::from_xyz(0.0, 0.14, 0.0),
    );
    model.add(
        Cylinder::new(0.46, 0.12).mesh().resolution(16),
        brighter(GOLD_COLOR, 2.4),
        Transform::from_xyz(0.0, 0.30, 0.0),
    );
    model.add(
        Cylinder::new(0.36, 0.78).mesh().resolution(16),
        brighter(BATTERY_CORE_COLOR, 3.6),
        Transform::from_xyz(0.0, 0.76, 0.0),
    );
    model.add(
        Cylinder::new(0.40, 0.14).mesh().resolution(16),
        BATTERY_STEEL_COLOR,
        Transform::from_xyz(0.0, 1.22, 0.0),
    );
    model.add(
        Cylinder::new(0.18, 0.16).mesh().resolution(12),
        brighter(GOLD_COLOR, 3.6),
        Transform::from_xyz(0.0, 1.37, 0.0),
    );
    model
}

/// Outward unit normal on the die cube for face `1..=6` (opposite faces sum to 7).
#[cfg(test)]
fn die_face_normal(face: u8) -> Vec3 {
    match face {
        1 => Vec3::Z,
        2 => Vec3::Y,
        3 => Vec3::X,
        4 => Vec3::NEG_X,
        5 => Vec3::NEG_Y,
        _ => Vec3::NEG_Z,
    }
}

/// Rotation that points `face` (`1..=6`) directly toward the board camera (`CAMERA_OFFSET`).
pub(super) fn die_rotation_for_face(face: u8) -> Quat {
    let face_to_front = match face {
        1 => Quat::IDENTITY,
        2 => Quat::from_rotation_x(FRAC_PI_2),
        3 => Quat::from_rotation_y(-FRAC_PI_2),
        4 => Quat::from_rotation_y(FRAC_PI_2),
        5 => Quat::from_rotation_x(-FRAC_PI_2),
        _ => Quat::from_rotation_y(PI),
    };
    let tilt = Quat::from_rotation_x(-CAMERA_OFFSET.y.atan2(CAMERA_OFFSET.z));
    tilt * face_to_front
}

pub(super) fn build_die_model() -> Model {
    let mut model = Model::default();
    model.add(Cuboid::from_length(0.75), DIE_WHITE, Transform::IDENTITY);

    let pip = Cylinder::new(0.068, 0.024).mesh().resolution(12);
    let o = 0.18_f32;
    let face_offset = 0.376_f32;
    type DieFace<'a> = (Vec3, Vec3, Vec3, Quat, Color, &'a [(f32, f32)]);
    let faces: [DieFace<'_>; 6] = [
        // 1 (+Z): single red center pip.
        (
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            Quat::from_rotation_x(FRAC_PI_2),
            DIE_PIP_RED,
            &[(0.0, 0.0)],
        ),
        // 6 (-Z): two columns of three pips.
        (
            Vec3::NEG_Z,
            Vec3::NEG_X,
            Vec3::Y,
            Quat::from_rotation_x(-FRAC_PI_2),
            DIE_PIP,
            &[(-o, -o), (-o, 0.0), (-o, o), (o, -o), (o, 0.0), (o, o)],
        ),
        // 2 (+Y): diagonal pair.
        (
            Vec3::Y,
            Vec3::X,
            Vec3::NEG_Z,
            Quat::IDENTITY,
            DIE_PIP,
            &[(-o, -o), (o, o)],
        ),
        // 5 (-Y): four corners + center.
        (
            Vec3::NEG_Y,
            Vec3::X,
            Vec3::Z,
            Quat::from_rotation_x(PI),
            DIE_PIP,
            &[(-o, -o), (-o, o), (0.0, 0.0), (o, -o), (o, o)],
        ),
        // 3 (+X): diagonal trio.
        (
            Vec3::X,
            Vec3::NEG_Z,
            Vec3::Y,
            Quat::from_rotation_z(-FRAC_PI_2),
            DIE_PIP,
            &[(-o, -o), (0.0, 0.0), (o, o)],
        ),
        // 4 (-X): four corners.
        (
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::Y,
            Quat::from_rotation_z(FRAC_PI_2),
            DIE_PIP,
            &[(-o, -o), (-o, o), (o, -o), (o, o)],
        ),
    ];

    for (normal, u, v, rot, color, pips) in faces {
        for &(du, dv) in pips {
            let pos = normal * face_offset + u * du + v * dv;
            model.add(
                pip,
                color,
                Transform::from_translation(pos).with_rotation(rot),
            );
        }
    }
    model
}

pub(super) fn build_branch_arrow_model() -> Model {
    let mut model = Model::default();
    let glow_gold = brighter(GOLD_COLOR, 3.2);
    model.add(
        Cuboid::new(0.24, 0.16, 0.70),
        glow_gold,
        Transform::from_xyz(0.0, 0.0, -0.15),
    );
    model.add_flat(
        Cone::new(0.38, 0.55).mesh().resolution(4),
        glow_gold,
        Transform::from_xyz(0.0, 0.0, 0.42).with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    model
}

pub(super) fn build_mine_model() -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.46, 0.18).mesh().resolution(12),
        MINE_SHELL_COLOR,
        Transform::from_xyz(0.0, 0.09, 0.0),
    );
    model.add(
        Sphere::new(0.18).mesh().ico(1).unwrap(),
        brighter(MINE_CORE_COLOR, 3.6),
        Transform::from_xyz(0.0, 0.22, 0.0),
    );
    for i in 0..6 {
        let angle = i as f32 / 6.0 * TAU;
        model.add_flat(
            Cone::new(0.07, 0.20).mesh().resolution(4),
            MINE_SHELL_COLOR,
            Transform::from_xyz(angle.cos() * 0.42, 0.14, angle.sin() * 0.42)
                .with_rotation(Quat::from_rotation_y(-angle) * Quat::from_rotation_z(-0.7)),
        );
    }
    model
}

pub(super) fn build_token_model(color: Color) -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.38, 0.12).mesh().resolution(16),
        Color::srgb(0.14, 0.15, 0.20),
        Transform::from_xyz(0.0, 0.06, 0.0),
    );
    model.add(
        Cylinder::new(0.28, 0.62).mesh().resolution(16),
        color,
        Transform::from_xyz(0.0, 0.42, 0.0),
    );
    model.add(
        Sphere::new(0.32).mesh().ico(2).unwrap(),
        color,
        Transform::from_xyz(0.0, 0.92, 0.0),
    );
    for side in [-0.11, 0.11] {
        model.add(
            Sphere::new(0.055).mesh().ico(1).unwrap(),
            TOKEN_EYE_COLOR,
            Transform::from_xyz(side, 0.95, 0.28),
        );
    }
    model
}

#[cfg(test)]
mod tests {
    use super::super::CAMERA_OFFSET;
    use super::{die_face_normal, die_rotation_for_face};

    #[test]
    fn every_die_face_settles_pointing_toward_the_camera_and_opposites_sum_to_seven() {
        let to_camera = CAMERA_OFFSET.normalize();
        for face in 1..=6u8 {
            let opposite = 7 - face;
            assert!(
                (die_face_normal(face) + die_face_normal(opposite)).length() < 1e-6,
                "faces {face} and {opposite} should be opposite"
            );
            let facing = die_rotation_for_face(face) * die_face_normal(face);
            assert!(
                facing.dot(to_camera) > 0.999,
                "face {face} settled facing {facing}, expected {to_camera}"
            );
        }
    }
}
