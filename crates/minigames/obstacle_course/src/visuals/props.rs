//! Blender `.glb` models for Obstacle Course hazards, arches, and sky backdrop, with procedural
//! fallbacks whenever a `.glb` is missing.
//!
//! `tools/make_obstacle_course_models.py` builds every model listed here. Hitboxes and motion live
//! in [`course`](crate::course) and [`movement`](crate::movement), so the constants below must
//! match both the Blender script and the generated course geometry (verified by unit tests).

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;
use bevy::world_serialization::WorldAsset;

use crate::PHASE;
use smocka_shared::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh, load_glb_scene};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;

const SWEEPER_BEAM_GLB: &str = "minigames/obstacle_course/sweeper_beam.glb";
const PISTON_RAM_GLB: &str = "minigames/obstacle_course/piston_ram.glb";
const PISTON_HOUSING_GLB: &str = "minigames/obstacle_course/piston_housing.glb";
const PENDULUM_HAMMER_GLB: &str = "minigames/obstacle_course/pendulum_hammer.glb";
const PENDULUM_FRAME_GLB: &str = "minigames/obstacle_course/pendulum_frame.glb";
const BUMPER_GLB: &str = "minigames/obstacle_course/bumper.glb";
const CHECKPOINT_ARCH_GLB: &str = "minigames/obstacle_course/checkpoint_arch.glb";
const FINISH_ARCH_GLB: &str = "minigames/obstacle_course/finish_arch.glb";
const FLOATING_ISLAND_GLB: &str = "minigames/obstacle_course/floating_island.glb";
const HOT_AIR_BALLOON_GLB: &str = "minigames/obstacle_course/hot_air_balloon.glb";
const CROWD_BLIMP_GLB: &str = "minigames/obstacle_course/crowd_blimp.glb";

/// Exact dimensions baked into `tools/make_obstacle_course_models.py`.
pub(super) const SWEEPER_HALF_LENGTH: f32 = 4.30;
pub(super) const SWEEPER_HALF_WIDTH: f32 = 0.28;
pub(super) const SWEEPER_HALF_HEIGHT: f32 = 0.24;
pub(super) const SWEEPER_PIVOT_HEIGHT: f32 = 0.55;

pub(super) const PISTON_HALF_SIZE: Vec3 = Vec3::new(1.15, 0.65, 0.72);
/// Half-width of the `PistonAlley` deck where `piston_housing.glb` bolts onto the side edge.
pub(super) const PISTON_ALLEY_HALF_W: f32 = 3.20;

pub(super) const PENDULUM_ARM_LENGTH: f32 = 4.15;
pub(super) const PENDULUM_BOB_RADIUS: f32 = 0.72;
pub(super) const PENDULUM_ANCHOR_HEIGHT: f32 = 5.20;
/// Half-width of the `PendulumBridge` deck where `pendulum_frame.glb` clamps onto the sides.
#[cfg(test)]
const PENDULUM_BRIDGE_HALF_W: f32 = 3.10;

/// Unscaled dimensions of `bumper.glb`; spawned bumpers scale XZ by `radius / BUMPER_BASE_RADIUS`
/// and Y by `height / BUMPER_BASE_HEIGHT`.
pub(super) const BUMPER_BASE_RADIUS: f32 = 0.60;
pub(super) const BUMPER_BASE_HEIGHT: f32 = 1.40;

/// Keeps every Obstacle Course `.glb` scene loaded while the minigame is active.
#[derive(Resource)]
pub(super) struct PropScenes {
    _scenes: Vec<Handle<WorldAsset>>,
}

pub(super) fn load_props(assets: Res<AssetServer>, mut commands: Commands) {
    let scenes = [
        SWEEPER_BEAM_GLB,
        PISTON_RAM_GLB,
        PISTON_HOUSING_GLB,
        PENDULUM_HAMMER_GLB,
        PENDULUM_FRAME_GLB,
        BUMPER_GLB,
        CHECKPOINT_ARCH_GLB,
        FINISH_ARCH_GLB,
        FLOATING_ISLAND_GLB,
        HOT_AIR_BALLOON_GLB,
        CROWD_BLIMP_GLB,
    ];
    commands.insert_resource(PropScenes {
        _scenes: scenes
            .into_iter()
            .filter_map(|path| load_glb_scene(&assets, path))
            .collect(),
    });
}

/// Attach `sweeper_beam.glb` (or fallback) to an animated sweeper entity centered at `pivot`.
pub(super) fn attach_sweeper_beam(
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
        SWEEPER_BEAM_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_sweeper().build()),
        fallback_material.clone(),
    );
}

/// Attach `piston_ram.glb` (or fallback) to an animated wall piston entity.
/// The model faces `-X` by default (`side > 0`), so callers rotate `side < 0` pistons by `PI` on Y.
pub(super) fn attach_piston_ram(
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
        PISTON_RAM_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_piston_ram().build()),
        fallback_material.clone(),
    );
}

/// Spawn the static side launcher housing bolted to the `PistonAlley` deck edge for one piston.
pub(super) fn spawn_piston_housing(
    side: f32,
    deck_y: f32,
    z: f32,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    let yaw = if side < 0.0 { PI } else { 0.0 };
    let entity = commands
        .spawn((
            Transform::from_xyz(side * PISTON_ALLEY_HALF_W, deck_y, z)
                .with_rotation(Quat::from_rotation_y(yaw)),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        PISTON_HOUSING_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_piston_housing().build()),
        fallback_material.clone(),
    );
}

/// Attach `pendulum_hammer.glb` (or fallback) to an animated pendulum entity centered at `anchor`.
pub(super) fn attach_pendulum_hammer(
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
        PENDULUM_HAMMER_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_pendulum_hammer().build()),
        fallback_material.clone(),
    );
}

/// Spawn the static steel truss gantry frame supporting a swinging pendulum above the bridge.
pub(super) fn spawn_pendulum_frame(
    deck_pos: Vec3,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    let entity = commands
        .spawn((
            Transform::from_translation(deck_pos),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        PENDULUM_FRAME_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_pendulum_frame().build()),
        fallback_material.clone(),
    );
}

/// Spawn an inflatable bumper pillar scaled to exact `(radius, height)` from [`crate::course::Hazard::Bumper`].
pub(super) fn spawn_bumper(
    base: Vec3,
    radius: f32,
    height: f32,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    let sxz = radius / BUMPER_BASE_RADIUS;
    let sy = height / BUMPER_BASE_HEIGHT;
    let entity = commands
        .spawn((
            Transform::from_translation(base).with_scale(Vec3::new(sxz, sy, sxz)),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        BUMPER_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_bumper().build()),
        fallback_material.clone(),
    );
}

/// Spawn the inflatable stadium gate framing a checkpoint's dynamic beacon light bar.
pub(super) fn spawn_checkpoint_arch(
    pos: Vec3,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    let entity = commands
        .spawn((
            Transform::from_translation(pos),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        CHECKPOINT_ARCH_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_checkpoint_arch().build()),
        fallback_material.clone(),
    );
}

/// Spawn the grand golden crowned finish arch on the Finish Plaza.
pub(super) fn spawn_finish_arch(
    pos: Vec3,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    let entity = commands
        .spawn((
            Transform::from_translation(pos),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        FINISH_ARCH_GLB,
        TeamColorTint::NONE,
        || meshes.add(fallback_finish_arch().build()),
        fallback_material.clone(),
    );
}

/// Spawn a floating sky island in the backdrop and return its entity (for gentle bobbing).
pub(super) fn spawn_floating_island(
    pos: Vec3,
    yaw: f32,
    scale: f32,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) -> Entity {
    let entity = commands
        .spawn((
            Transform::from_translation(pos)
                .with_rotation(Quat::from_rotation_y(yaw))
                .with_scale(Vec3::splat(scale)),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        FLOATING_ISLAND_GLB,
        TeamColorTint::NONE.without_shadow(),
        || meshes.add(fallback_floating_island().build()),
        fallback_material.clone(),
    );
    entity
}

/// Spawn a tinted festival hot-air balloon in the sky backdrop and return its entity.
pub(super) fn spawn_hot_air_balloon(
    transform: Transform,
    color: Color,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) -> Entity {
    let entity = commands
        .spawn((transform, Visibility::default(), DespawnOnExit(PHASE)))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        HOT_AIR_BALLOON_GLB,
        TeamColorTint::new(color).without_shadow(),
        || meshes.add(fallback_hot_air_balloon(color).build()),
        fallback_material.clone(),
    );
    entity
}

/// Spawn a cruising sky-stadium crowd blimp in the backdrop and return its entity.
pub(super) fn spawn_crowd_blimp(
    pos: Vec3,
    yaw: f32,
    scale: f32,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    fallback_material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) -> Entity {
    let entity = commands
        .spawn((
            Transform::from_translation(pos)
                .with_rotation(Quat::from_rotation_y(yaw))
                .with_scale(Vec3::splat(scale)),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        entity,
        CROWD_BLIMP_GLB,
        TeamColorTint::NONE.without_shadow(),
        || meshes.add(fallback_crowd_blimp().build()),
        fallback_material.clone(),
    );
    entity
}

// ---------------------------------------------------------------------------
// Procedural fallbacks when `.glb` files are absent
// ---------------------------------------------------------------------------

fn fallback_sweeper() -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.42, SWEEPER_PIVOT_HEIGHT + 0.35)
            .mesh()
            .resolution(14),
        Color::srgb(0.22, 0.24, 0.30),
        Transform::from_xyz(0.0, -0.10, 0.0),
    );
    model.add(
        Cuboid::new(
            SWEEPER_HALF_LENGTH * 2.0,
            SWEEPER_HALF_HEIGHT * 2.0,
            SWEEPER_HALF_WIDTH * 2.0,
        ),
        Color::srgb(0.98, 0.80, 0.16),
        Transform::IDENTITY,
    );
    for end in [-1.0_f32, 1.0] {
        model.add(
            Cuboid::new(0.45, SWEEPER_HALF_HEIGHT * 2.1, SWEEPER_HALF_WIDTH * 2.1),
            Color::srgb(0.92, 0.22, 0.22),
            Transform::from_xyz(end * (SWEEPER_HALF_LENGTH - 0.22), 0.0, 0.0),
        );
    }
    model
}

fn fallback_piston_ram() -> Model {
    let mut model = Model::default();
    model.add(
        Cuboid::from_size(PISTON_HALF_SIZE * 2.0),
        Color::srgb(0.92, 0.20, 0.24),
        Transform::IDENTITY,
    );
    model.add(
        Cuboid::new(PISTON_HALF_SIZE.x * 2.04, 0.18, PISTON_HALF_SIZE.z * 2.04),
        Color::srgb(1.0, 0.84, 0.20),
        Transform::IDENTITY,
    );
    model
}

fn fallback_piston_housing() -> Model {
    let mut model = Model::default();
    model.add(
        Cuboid::new(2.2, 1.6, 1.9),
        Color::srgb(0.16, 0.22, 0.36),
        Transform::from_xyz(1.2, 0.8, 0.0),
    );
    model
}

fn fallback_pendulum_hammer() -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.10, PENDULUM_ARM_LENGTH)
            .mesh()
            .resolution(10),
        Color::srgb(0.75, 0.78, 0.84),
        Transform::from_xyz(0.0, -PENDULUM_ARM_LENGTH * 0.5, 0.0),
    );
    model.add(
        Cylinder::new(PENDULUM_BOB_RADIUS * 0.88, PENDULUM_BOB_RADIUS * 2.0)
            .mesh()
            .resolution(16),
        Color::srgb(0.92, 0.18, 0.24),
        Transform::from_xyz(0.0, -PENDULUM_ARM_LENGTH, 0.0)
            .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
    );
    model
}

fn fallback_pendulum_frame() -> Model {
    let mut model = Model::default();
    let frame_col = Color::srgb(0.88, 0.90, 0.94);
    for side in [-4.45_f32, 4.45] {
        model.add(
            Cuboid::new(0.45, PENDULUM_ANCHOR_HEIGHT + 0.5, 0.45),
            frame_col,
            Transform::from_xyz(side, (PENDULUM_ANCHOR_HEIGHT + 0.5) * 0.5, 0.0),
        );
    }
    model.add(
        Cuboid::new(9.2, 0.45, 0.45),
        frame_col,
        Transform::from_xyz(0.0, PENDULUM_ANCHOR_HEIGHT + 0.25, 0.0),
    );
    model
}

fn fallback_bumper() -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(BUMPER_BASE_RADIUS, BUMPER_BASE_HEIGHT)
            .mesh()
            .resolution(18),
        Color::srgb(0.95, 0.24, 0.54),
        Transform::from_xyz(0.0, BUMPER_BASE_HEIGHT * 0.5, 0.0),
    );
    model.add(
        Cylinder::new(BUMPER_BASE_RADIUS + 0.03, 0.16)
            .mesh()
            .resolution(18),
        brighter(Color::srgb(1.0, 0.88, 0.24), 2.0),
        Transform::from_xyz(0.0, BUMPER_BASE_HEIGHT * 0.65, 0.0),
    );
    model
}

fn fallback_checkpoint_arch() -> Model {
    let mut model = Model::default();
    let arch_col = Color::srgb(0.95, 0.96, 0.98);
    for side in [-4.25_f32, 4.25] {
        model.add(
            Cylinder::new(0.32, 4.2).mesh().resolution(12),
            arch_col,
            Transform::from_xyz(side, 2.1, 0.0),
        );
    }
    model.add(
        Cuboid::new(8.9, 0.52, 0.52),
        arch_col,
        Transform::from_xyz(0.0, 4.28, 0.0),
    );
    model
}

fn fallback_finish_arch() -> Model {
    let mut model = Model::default();
    let gold = Color::srgb(0.98, 0.78, 0.18);
    for side in [-5.15_f32, 5.15] {
        model.add(
            Cylinder::new(0.42, 5.4).mesh().resolution(14),
            Color::srgb(0.16, 0.40, 0.86),
            Transform::from_xyz(side, 2.7, 0.0),
        );
    }
    model.add(
        Cuboid::new(11.0, 1.1, 0.75),
        gold,
        Transform::from_xyz(0.0, 5.3, 0.0),
    );
    model
}

fn fallback_floating_island() -> Model {
    let mut model = Model::default();
    model.add(
        Cone::new(4.0, 4.8).mesh().resolution(9),
        Color::srgb(0.55, 0.50, 0.44),
        Transform::from_xyz(0.0, -2.4, 0.0).with_rotation(Quat::from_rotation_x(PI)),
    );
    model.add(
        Cylinder::new(4.2, 0.45).mesh().resolution(12),
        Color::srgb(0.26, 0.70, 0.30),
        Transform::from_xyz(0.0, 0.0, 0.0),
    );
    model
}

fn fallback_hot_air_balloon(color: Color) -> Model {
    let mut model = Model::default();
    model.add(
        Cuboid::new(1.2, 1.0, 1.2),
        Color::srgb(0.62, 0.42, 0.22),
        Transform::from_xyz(0.0, 0.5, 0.0),
    );
    model.add(
        Sphere::new(2.8).mesh().ico(2).unwrap(),
        color,
        Transform::from_xyz(0.0, 5.8, 0.0).with_scale(Vec3::new(1.0, 1.15, 1.0)),
    );
    model
}

fn fallback_crowd_blimp() -> Model {
    let mut model = Model::default();
    model.add(
        Sphere::new(2.6).mesh().ico(2).unwrap(),
        Color::srgb(0.95, 0.96, 0.98),
        Transform::IDENTITY.with_scale(Vec3::new(1.0, 1.0, 2.6)),
    );
    model
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CourseLength, HazardSpeed};
    use crate::course::{BuiltCourse, CourseSpec, Hazard, PlatformShape};

    #[test]
    fn hazard_models_match_course_hitboxes() {
        let mut saw_sweeper = false;
        let mut saw_piston = false;
        let mut saw_pendulum = false;
        let mut saw_bumper = false;

        for seed in 0..8 {
            let course = BuiltCourse::generate(CourseSpec {
                seed,
                length: CourseLength::Long,
                hazards: HazardSpeed::Normal,
                bumps: true,
            });
            for &hazard in &course.hazards {
                match hazard {
                    Hazard::Sweeper {
                        pivot,
                        half_length,
                        half_width,
                        half_height,
                        ..
                    } => {
                        saw_sweeper = true;
                        assert_eq!(
                            (half_length, half_width, half_height, pivot.y),
                            (
                                SWEEPER_HALF_LENGTH,
                                SWEEPER_HALF_WIDTH,
                                SWEEPER_HALF_HEIGHT,
                                SWEEPER_PIVOT_HEIGHT
                            ),
                            "remake `sweeper_beam.glb` to match `course.rs`"
                        );
                    }
                    Hazard::Piston {
                        retracted,
                        half_size,
                        ..
                    } => {
                        saw_piston = true;
                        assert_eq!(
                            half_size, PISTON_HALF_SIZE,
                            "remake `piston_ram.glb` to match `course.rs`"
                        );
                        assert!(
                            (retracted.y - PISTON_HALF_SIZE.y).abs() < 1e-4,
                            "remake `piston_housing.glb` to match `course.rs` piston elevation"
                        );
                        let deck = course
                            .platforms
                            .iter()
                            .find(|p| p.support_at(0.0, retracted.z, 0.0, 0.0).is_some())
                            .expect("piston must sit beside a deck");
                        let PlatformShape::Box {
                            half_size: deck_half,
                        } = deck.shape
                        else {
                            panic!("expected box deck under piston");
                        };
                        assert!(
                            (deck_half.x - PISTON_ALLEY_HALF_W).abs() < 1e-4,
                            "update `PISTON_ALLEY_HALF_W` to match `course.rs`"
                        );
                    }
                    Hazard::Pendulum {
                        anchor,
                        arm_length,
                        bob_radius,
                        ..
                    } => {
                        saw_pendulum = true;
                        assert_eq!(
                            (arm_length, bob_radius, anchor.y),
                            (
                                PENDULUM_ARM_LENGTH,
                                PENDULUM_BOB_RADIUS,
                                PENDULUM_ANCHOR_HEIGHT
                            ),
                            "remake `pendulum_hammer.glb` and `pendulum_frame.glb` to match `course.rs`"
                        );
                        let deck = course
                            .platforms
                            .iter()
                            .find(|p| p.support_at(0.0, anchor.z, 0.0, 0.0).is_some())
                            .expect("pendulum must swing over a bridge deck");
                        let PlatformShape::Box {
                            half_size: deck_half,
                        } = deck.shape
                        else {
                            panic!("expected box deck under pendulum");
                        };
                        assert!(
                            (deck_half.x - PENDULUM_BRIDGE_HALF_W).abs() < 1e-4,
                            "remake `pendulum_frame.glb` outriggers to match `course.rs`"
                        );
                    }
                    Hazard::Bumper { height, radius, .. } => {
                        saw_bumper = true;
                        assert!(
                            (height - BUMPER_BASE_HEIGHT).abs() < 1e-4,
                            "remake `bumper.glb` height to match `course.rs`"
                        );
                        assert!(radius > 0.3 && radius < 1.2);
                    }
                }
            }
        }
        assert!(
            saw_sweeper && saw_piston && saw_pendulum && saw_bumper,
            "test seeds must exercise every hazard type"
        );
    }
}
