//! The Blender models on and around the course: gates to putt through, the windmill's sails, the
//! flagstick, and the trees, boulders, lamps and flowers beside it. Any that are missing are built
//! in code.
//!
//! `tools/make_minigolf_models.py` makes them. Balls don't notice them, so what they roll through
//! or hit there has to be as big as it is in [`course`](crate::course).

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::prelude::*;
use bevy::world_serialization::WorldAsset;

use crate::course::{PropKind, PropPlacement};
use smocka_shared::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh, load_glb_scene};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::wind_sway::{WindSway, WindSwayTarget};

const WINDMILL_GLB: &str = "minigames/minigolf/windmill.glb";
const WINDMILL_SAILS_GLB: &str = "minigames/minigolf/windmill_sails.glb";
const CASTLE_ARCH_GLB: &str = "minigames/minigolf/castle_arch.glb";
const TIMBER_ARCH_GLB: &str = "minigames/minigolf/timber_arch.glb";
const PINE_GLB: &str = "minigames/minigolf/pine.glb";
const BOULDER_GLB: &str = "minigames/minigolf/boulder.glb";
const LANTERN_GLB: &str = "minigames/minigolf/lantern.glb";
const FLOWER_BED_GLB: &str = "minigames/minigolf/flower_bed.glb";
const FLAGSTICK_GLB: &str = "minigames/minigolf/flagstick.glb";

/// The sails that `windmill_sails.glb` has: how many, and half the width and thickness of each and
/// how far out it reaches.
const SAIL_COUNT: u8 = 2;
const SAIL_HALF_WIDTH: f32 = 0.14;
const SAIL_HALF_THICKNESS: f32 = 0.07;
const SAIL_LENGTH: f32 = 1.02;

/// Keeps every model loaded while Minigolf is played, so that the next hole's are there at once.
#[derive(Resource)]
pub(super) struct PropScenes {
    _scenes: Vec<Handle<WorldAsset>>,
}

pub(super) fn load_props(assets: Res<AssetServer>, mut commands: Commands) {
    let scenes = [
        WINDMILL_GLB,
        WINDMILL_SAILS_GLB,
        CASTLE_ARCH_GLB,
        TIMBER_ARCH_GLB,
        PINE_GLB,
        BOULDER_GLB,
        LANTERN_GLB,
        FLOWER_BED_GLB,
        FLAGSTICK_GLB,
    ];
    commands.insert_resource(PropScenes {
        _scenes: scenes
            .into_iter()
            .filter_map(|path| load_glb_scene(&assets, path))
            .collect(),
    });
}

/// Spawn a prop where the hole has it, and return it.
pub(super) fn spawn_prop(
    prop: &PropPlacement,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) -> Entity {
    let entity = commands
        .spawn((
            Transform::from_translation(prop.pos)
                .with_rotation(Quat::from_rotation_y(prop.yaw))
                .with_scale(Vec3::splat(prop.scale)),
            Visibility::default(),
        ))
        .id();
    let glb = match prop.kind {
        PropKind::WindmillTower => WINDMILL_GLB,
        PropKind::CastleArch => CASTLE_ARCH_GLB,
        PropKind::TimberArch => TIMBER_ARCH_GLB,
        PropKind::Pine => PINE_GLB,
        PropKind::Boulder => BOULDER_GLB,
        PropKind::Lantern => LANTERN_GLB,
        PropKind::FlowerBed => FLOWER_BED_GLB,
    };
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        glb,
        TeamColorTint::NONE,
        || meshes.add(fallback_prop(prop.kind).build()),
        fallback_material.clone(),
    );
    if prop.kind == PropKind::Pine {
        commands
            .entity(entity)
            .insert(WindSwayTarget(WindSway::tree()));
    }
    entity
}

/// Put the flagstick's model on `entity`, its foot at the bottom.
pub(super) fn attach_flagstick(
    entity: Entity,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        FLAGSTICK_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_flagstick().build()),
        fallback_material.clone(),
    );
}

/// Put the windmill's sails on `entity`, turning about Z.
pub(super) fn attach_windmill_sails(
    entity: Entity,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        WINDMILL_SAILS_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_sails().build()),
        fallback_material.clone(),
    );
}

fn fallback_flagstick() -> Model {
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
    flag
}

fn fallback_sails() -> Model {
    let mut sails = Model::default();
    sails.add(
        Cylinder::new(0.15, 0.26).mesh().resolution(12),
        Color::srgb(0.45, 0.30, 0.18),
        Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    let length = SAIL_LENGTH - 0.15;
    for i in 0..SAIL_COUNT {
        let turn = Quat::from_rotation_z(TAU * f32::from(i) / f32::from(SAIL_COUNT));
        sails.add(
            Cuboid::new(SAIL_HALF_WIDTH * 2.0, length, SAIL_HALF_THICKNESS * 2.0),
            Color::srgb(0.84, 0.62, 0.34),
            Transform::from_translation(turn * Vec3::Y * (0.15 + length * 0.5)).with_rotation(turn),
        );
    }
    sails
}

fn fallback_prop(kind: PropKind) -> Model {
    let mut model = Model::default();
    match kind {
        PropKind::WindmillTower => {
            // Two pillars flanking the 1.3 m fairway opening + red-roofed tower above.
            let wall = Color::srgb(0.90, 0.86, 0.78);
            for side in [-1.05_f32, 1.05] {
                model.add(
                    Cuboid::new(0.65, 1.35, 0.52),
                    wall,
                    Transform::from_xyz(side, 0.675, -0.08),
                );
            }
            model.add(
                Cuboid::new(2.75, 1.55, 0.56),
                wall,
                Transform::from_xyz(0.0, 1.85, -0.09),
            );
            model.add(
                Cone::new(1.55, 1.35).mesh().resolution(8),
                Color::srgb(0.76, 0.20, 0.16),
                Transform::from_xyz(0.0, 3.28, 0.0),
            );
        }
        PropKind::CastleArch => {
            for side in [-1.95_f32, 1.95] {
                model.add(
                    Cylinder::new(0.48, 2.6).mesh().resolution(12),
                    Color::srgb(0.50, 0.49, 0.47),
                    Transform::from_xyz(side, 1.3, 0.0),
                );
                model.add(
                    Cone::new(0.58, 0.85).mesh().resolution(10),
                    Color::srgb(0.24, 0.36, 0.66),
                    Transform::from_xyz(side, 2.95, 0.0),
                );
            }
            model.add(
                Cuboid::new(3.6, 0.65, 0.55),
                Color::srgb(0.36, 0.35, 0.34),
                Transform::from_xyz(0.0, 2.15, 0.0),
            );
        }
        PropKind::TimberArch => {
            let wood = Color::srgb(0.52, 0.33, 0.17);
            for side in [-0.75_f32, 0.75] {
                model.add(
                    Cuboid::new(0.16, 1.55, 0.16),
                    wood,
                    Transform::from_xyz(side, 0.775, 0.0),
                );
            }
            model.add(
                Cuboid::new(1.85, 0.20, 0.22),
                wood,
                Transform::from_xyz(0.0, 1.58, 0.0),
            );
        }
        PropKind::Pine => {
            model.add(
                Cylinder::new(0.18, 1.1).mesh().resolution(8),
                Color::srgb(0.42, 0.26, 0.14),
                Transform::from_xyz(0.0, 0.55, 0.0),
            );
            for (y, r, h) in [(1.5, 0.95, 1.4), (2.3, 0.74, 1.25), (3.0, 0.52, 1.05)] {
                model.add(
                    Cone::new(r, h).mesh().resolution(9),
                    Color::srgb(0.15, 0.44, 0.20),
                    Transform::from_xyz(0.0, y, 0.0),
                );
            }
        }
        PropKind::Boulder => {
            model.add_flat(
                Sphere::new(0.65).mesh().ico(1).unwrap(),
                Color::srgb(0.54, 0.53, 0.50),
                Transform::from_xyz(0.0, 0.38, 0.0).with_scale(Vec3::new(1.2, 0.78, 1.0)),
            );
        }
        PropKind::Lantern => {
            model.add(
                Cylinder::new(0.055, 1.65).mesh().resolution(8),
                Color::srgb(0.24, 0.23, 0.24),
                Transform::from_xyz(0.0, 0.825, 0.0),
            );
            model.add(
                Sphere::new(0.12).mesh().ico(1).unwrap(),
                brighter(Color::srgb(1.0, 0.88, 0.50), 2.5),
                Transform::from_xyz(0.0, 1.70, 0.0),
            );
        }
        PropKind::FlowerBed => {
            model.add(
                Cylinder::new(0.52, 0.14).mesh().resolution(12),
                Color::srgb(0.46, 0.30, 0.16),
                Transform::from_xyz(0.0, 0.07, 0.0),
            );
            let petals = [
                Color::srgb(0.95, 0.32, 0.38),
                Color::srgb(0.98, 0.82, 0.22),
                Color::srgb(0.95, 0.50, 0.78),
            ];
            for i in 0..6 {
                let a = TAU * i as f32 / 6.0;
                model.add(
                    Sphere::new(0.11).mesh().ico(1).unwrap(),
                    petals[i % petals.len()],
                    Transform::from_xyz(a.cos() * 0.26, 0.18, a.sin() * 0.26),
                );
            }
        }
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::{HOLES, ObstacleMotion};

    #[test]
    fn windmill_sails_are_as_big_as_what_balls_hit() {
        for obstacle in HOLES.iter().flat_map(|hole| hole.obstacles) {
            if let ObstacleMotion::Windmill {
                blade_length,
                blade_half_width,
                blade_half_thickness,
                blade_count,
                ..
            } = *obstacle
            {
                assert_eq!(
                    (
                        blade_length,
                        blade_half_width,
                        blade_half_thickness,
                        blade_count
                    ),
                    (
                        SAIL_LENGTH,
                        SAIL_HALF_WIDTH,
                        SAIL_HALF_THICKNESS,
                        SAIL_COUNT
                    ),
                    "remake `windmill_sails.glb` to match"
                );
            }
        }
    }
}
