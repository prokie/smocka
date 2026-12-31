//! What stands still in the scene behind the menus, or nearly so: the island with its trees,
//! buildings and lights, the sea around it, and what's out there. Much of it comes from the
//! minigames.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::Stage;
use super::island::{
    ARENA, DOHYO, PALM_ANGLE, START_LINE, WATER_LEVEL, along, golf_green, ground_height, hill,
    is_meadow, island_mesh, meadow_radius, on_ground, path_radius, roadside_radius, shore_band,
    shore_radius, track_radius,
};
use super::motion::{HURDLE_HEIGHT, HURDLES, Motion, facing_x, facing_z};
use crate::minigames::gltf_models::TeamColorTint;
use crate::minigames::lighting::brighter;
use crate::minigames::model::{Model, Rounded};
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::water::{StylizedWater, StylizedWaterMaterial};
use crate::minigames::wind_sway::{WindSway, WindSwayMaterial, WindSwayTarget};
use crate::players::PLAYER_COLORS;

const TREE_GLB: &str = "minigames/racing/tree.glb";
const GRANDSTAND_GLB: &str = "minigames/racing/grandstand.glb";
const TIRES_GLB: &str = "minigames/racing/tire_stack.glb";
const CABIN_GLB: &str = "minigames/skiing/cabin.glb";
const SNOW_PINE_GLB: &str = "minigames/skiing/pine.glb";
const GATE_FLAG_GLB: &str = "minigames/skiing/gate_flag.glb";
const BANNER_GLB: &str = "minigames/melee/banner.glb";
const BRAZIER_GLB: &str = "minigames/melee/brazier.glb";
const CANNON_STAND_GLB: &str = "minigames/dodge/cannon_stand.glb";
const CANNON_BARREL_GLB: &str = "minigames/dodge/cannon_barrel.glb";
const BOMB_GLB: &str = "minigames/dodge/bomb.glb";
const WINDMILL_GLB: &str = "minigames/minigolf/windmill.glb";
const SAILS_GLB: &str = "minigames/minigolf/windmill_sails.glb";
const FLAGSTICK_GLB: &str = "minigames/minigolf/flagstick.glb";
const BOULDER_GLB: &str = "minigames/minigolf/boulder.glb";
const FLOWER_BED_GLB: &str = "minigames/minigolf/flower_bed.glb";
const FINISH_ARCH_GLB: &str = "minigames/obstacle_course/finish_arch.glb";
const CHECKPOINT_ARCH_GLB: &str = "minigames/obstacle_course/checkpoint_arch.glb";
const BALLOON_GLB: &str = "minigames/obstacle_course/hot_air_balloon.glb";
const BLIMP_GLB: &str = "minigames/obstacle_course/crowd_blimp.glb";
const FLOATING_ISLAND_GLB: &str = "minigames/obstacle_course/floating_island.glb";
const PALM_GLB: &str = "minigames/shooter3d/palm.glb";
const SIGNPOST_GLB: &str = "minigames/blend_in/signpost.glb";

/// How high the dohyō and the arena's paving are above the ground.
pub(super) const SLAB_HEIGHT: f32 = 0.12;

const FLAME_COLOR: Color = Color::srgb(1.0, 0.56, 0.14);
const CRYSTAL_COLOR: Color = Color::srgb(0.32, 0.88, 1.0);
const DARK_WOOD: Color = Color::srgb(0.30, 0.21, 0.16);
const WOOD: Color = Color::srgb(0.62, 0.45, 0.29);
const STONE: Color = Color::srgb(0.58, 0.58, 0.63);
const CLAY: Color = Color::srgb(0.74, 0.55, 0.38);
const ROPE: Color = Color::srgb(0.93, 0.88, 0.74);
const WHITE: Color = Color::srgb(0.95, 0.95, 0.94);
const SIGNAL_RED: Color = Color::srgb(0.88, 0.22, 0.20);

const LAMP_POSTS: usize = 18;
const LAMP_HEIGHT: f32 = 1.35;
const TUFTS: usize = 420;
const FLOWERS: usize = 260;
const FIREFLIES: usize = 14;

pub(super) fn spawn(
    stage: &mut Stage,
    grain: Option<&mut Assets<SurfaceGrainMaterial>>,
    water: Option<&mut Assets<StylizedWaterMaterial>>,
    wind: Option<&mut Assets<WindSwayMaterial>>,
) {
    spawn_ground(stage, grain);
    spawn_sea(stage, water);
    spawn_plants(stage, wind);
    for prop in props() {
        prop.spawn(stage);
    }
    let fixtures = stage.meshes.add(fixtures().build());
    stage.spawn((
        Mesh3d(fixtures),
        MeshMaterial3d(stage.solid.clone()),
        Transform::IDENTITY,
    ));
    spawn_string_lights(stage);
    spawn_flames(stage);
    spawn_crowd(stage);
    spawn_crystal(stage);
    spawn_windmill_sails(stage);
    spawn_banners(stage);
    spawn_far_away(stage);
    spawn_fireflies(stage);
}

fn spawn_ground(stage: &mut Stage, grain: Option<&mut Assets<SurfaceGrainMaterial>>) {
    let mesh = Mesh3d(stage.meshes.add(island_mesh()));
    let base = StandardMaterial {
        perceptual_roughness: 0.88,
        reflectance: 0.16,
        ..default()
    };
    if let Some(grain) = grain {
        let material = grain.add(SurfaceGrainMaterial {
            base,
            extension: SurfaceGrain::new(1.5, 0.08, 0.08)
                .with_relief(30.0, 0.12)
                .with_grass_relief(16.0, 0.28),
        });
        stage.spawn((mesh, MeshMaterial3d(material), Transform::IDENTITY));
    } else {
        let material = stage.materials.add(base);
        stage.spawn((mesh, MeshMaterial3d(material), Transform::IDENTITY));
    }
}

fn spawn_sea(stage: &mut Stage, water: Option<&mut Assets<StylizedWaterMaterial>>) {
    let sea = Mesh3d(
        stage
            .meshes
            .add(Plane3d::default().mesh().size(900.0, 900.0)),
    );
    let at = Transform::from_xyz(0.0, WATER_LEVEL, 0.0);
    let base = StandardMaterial {
        base_color: Color::srgb(0.08, 0.40, 0.62),
        perceptual_roughness: 0.34,
        reflectance: 0.28,
        ..default()
    };
    if let Some(water) = water {
        let material = water.add(StylizedWaterMaterial {
            base,
            extension: StylizedWater::new(
                0.24,
                0.55,
                0.42,
                Color::srgb(0.04, 0.20, 0.44),
                Color::srgb(0.98, 0.78, 0.72),
            ),
        });
        stage.spawn((sea, MeshMaterial3d(material), NotShadowCaster, at));
    } else {
        let material = stage.materials.add(base);
        stage.spawn((sea, MeshMaterial3d(material), NotShadowCaster, at));
    }

    // Shallow water over the sand, and foam where it washes up.
    let overlay = stage.materials.add(StandardMaterial {
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.95,
        reflectance: 0.05,
        ..default()
    });
    let shallows = shore_band(
        Color::srgb(0.24, 0.80, 0.78),
        &[(-0.3, 0.0), (0.0, 0.62), (0.9, 0.42), (2.8, 0.0)],
    );
    let shallows = Mesh3d(stage.meshes.add(shallows));
    stage.spawn((
        shallows,
        MeshMaterial3d(overlay.clone()),
        NotShadowCaster,
        Transform::from_xyz(0.0, WATER_LEVEL + 0.012, 0.0),
    ));
    for (phase, out, alpha) in [(0.0, 0.0, 0.85), (2.4, 0.34, 0.45)] {
        let foam = shore_band(
            Color::srgb(1.0, 0.97, 0.94),
            &[
                (out - 0.07, 0.0),
                (out, alpha),
                (out + 0.04, alpha),
                (out + 0.17, 0.0),
            ],
        );
        let foam = Mesh3d(stage.meshes.add(foam));
        stage.spawn((
            foam,
            MeshMaterial3d(overlay.clone()),
            NotShadowCaster,
            Motion::Surf { phase },
        ));
    }
}

/// Tufts of grass and flowers all over the meadow, as one mesh.
fn spawn_plants(stage: &mut Stage, wind: Option<&mut Assets<WindSwayMaterial>>) {
    let mut rng = StdRng::seed_from_u64(11);
    let mut plants = Model::default();
    let props = props();
    let free = |at: Vec2| {
        is_meadow(at)
            && props
                .iter()
                .all(|prop| at.distance(prop.at) > prop.reach * 0.6)
    };
    let places = |count: usize, rng: &mut StdRng| -> Vec<Vec2> {
        let mut found = Vec::with_capacity(count);
        while found.len() < count {
            let at = Vec2::new(rng.random_range(-14.0..14.0), rng.random_range(-14.0..14.0));
            if free(at) {
                found.push(at);
            }
        }
        found
    };
    for at in places(TUFTS, &mut rng) {
        let green = Color::srgb(0.26, 0.58, 0.22)
            .mix(&Color::srgb(0.56, 0.76, 0.32), rng.random_range(0.0..1.0));
        for blade in 0..3 {
            let turn = blade as f32 * TAU / 3.0 + rng.random_range(0.0..1.0);
            let high = rng.random_range(0.10..0.20);
            plants.add_flat(
                Cone::new(0.026, high).mesh().resolution(3),
                green,
                Transform::from_translation(on_ground(at) + Vec3::Y * high * 0.42)
                    .with_rotation(Quat::from_rotation_y(turn) * Quat::from_rotation_z(0.38))
                    * Transform::from_xyz(-0.03, 0.0, 0.0),
            );
        }
    }
    // In patches of one colour.
    let petals = [
        Color::srgb(1.0, 0.95, 0.90),
        Color::srgb(1.0, 0.82, 0.28),
        Color::srgb(0.98, 0.46, 0.60),
        Color::srgb(0.70, 0.52, 0.98),
        Color::srgb(1.0, 0.42, 0.34),
    ];
    for (patch, middle) in places(FLOWERS / 10, &mut rng).into_iter().enumerate() {
        for _ in 0..10 {
            let away = Vec2::from_angle(rng.random_range(0.0..TAU)) * rng.random_range(0.0..0.5);
            let at = middle + away;
            if !free(at) {
                continue;
            }
            let high = rng.random_range(0.08..0.15);
            let top = on_ground(at) + Vec3::Y * high;
            plants.add_stick(on_ground(at), top, 0.008, Color::srgb(0.30, 0.58, 0.24));
            plants.add_flat(
                Sphere::new(rng.random_range(0.032..0.046))
                    .mesh()
                    .ico(0)
                    .unwrap(),
                petals[patch % petals.len()],
                Transform::from_translation(top).with_scale(Vec3::new(1.0, 0.7, 1.0)),
            );
        }
    }
    let mesh = Mesh3d(stage.meshes.add(plants.build()));
    let base = StandardMaterial {
        perceptual_roughness: 0.9,
        reflectance: 0.12,
        ..default()
    };
    if let Some(wind) = wind {
        let material = wind.add(WindSwayMaterial {
            base,
            extension: WindSway::new(0.012, 2.2, 0.0),
        });
        stage.spawn((
            mesh,
            MeshMaterial3d(material),
            NotShadowCaster,
            Transform::IDENTITY,
        ));
    } else {
        let material = stage.materials.add(base);
        stage.spawn((
            mesh,
            MeshMaterial3d(material),
            NotShadowCaster,
            Transform::IDENTITY,
        ));
    }
}

/// A model from a minigame, standing on the island.
#[derive(Clone, Copy, Debug)]
pub(super) struct Prop {
    glb: &'static str,
    pub(super) at: Vec2,
    /// How far above the ground its origin is.
    lift: f32,
    rotation: Quat,
    scale: f32,
    /// How far from `at` it reaches along the ground.
    pub(super) reach: f32,
    color: Option<Color>,
    sways: bool,
}

impl Prop {
    /// Something `reach` metres across from its middle to its edge before it's scaled.
    fn new(glb: &'static str, at: Vec2, scale: f32, reach: f32) -> Self {
        Self {
            glb,
            at,
            lift: 0.0,
            rotation: Quat::IDENTITY,
            scale,
            reach: reach * scale,
            color: None,
            sways: false,
        }
    }

    /// Whether it stands over the road, for cars to go through.
    #[cfg(test)]
    pub(super) fn is_arch(&self) -> bool {
        [FINISH_ARCH_GLB, CHECKPOINT_ARCH_GLB].contains(&self.glb)
    }

    fn turned(self, rotation: Quat) -> Self {
        Self { rotation, ..self }
    }

    fn lifted(self, lift: f32) -> Self {
        Self { lift, ..self }
    }

    fn colored(self, color: Color) -> Self {
        Self {
            color: Some(color),
            ..self
        }
    }

    fn swaying(self) -> Self {
        Self {
            sways: true,
            ..self
        }
    }

    fn transform(&self) -> Transform {
        Transform::from_translation(on_ground(self.at) + Vec3::Y * self.lift)
            .with_rotation(self.rotation)
            .with_scale(Vec3::splat(self.scale))
    }

    fn spawn(&self, stage: &mut Stage) {
        let tint = self.color.map_or(TeamColorTint::NONE, TeamColorTint::new);
        let Some(entity) = stage.model(self.glb, (self.transform(), tint)) else {
            return;
        };
        if self.sways {
            stage
                .commands
                .entity(entity)
                .insert(WindSwayTarget(WindSway::tree()));
        }
    }
}

/// The two braziers by the arena.
fn braziers() -> [Vec2; 2] {
    [-1.0, 1.0].map(|side| ARENA.middle + Vec2::new(0.95, side * 1.62))
}
const BRAZIER_SCALE: f32 = 0.62;

/// Where the windmill is, and which way its sails face.
fn windmill() -> (Vec2, Vec2) {
    let green = golf_green().middle;
    let outward = green.normalize();
    (green + outward * 1.35, -outward)
}
const WINDMILL_SCALE: f32 = 0.66;

/// Where the grandstand is, and which way it faces.
fn grandstand() -> (Vec2, Vec2) {
    let (at, onward) = along(|angle| roadside_radius(angle) + 1.08, START_LINE + 0.36);
    (at, onward.perp())
}
const GRANDSTAND_SCALE: f32 = 0.66;

/// Every model standing on the island, except those that move.
pub(super) fn props() -> Vec<Prop> {
    let mut props = Vec::new();

    // Skiing: a cabin among pines on the snowy hill, and a gate on the slope.
    let hill = hill().middle;
    let outward = hill.normalize();
    let sideways = outward.perp();
    props.push(Prop::new(CABIN_GLB, hill + outward * 0.2, 0.40, 5.0).turned(facing_x(-outward)));
    for (out, side, scale) in [
        (1.6, 2.25, 0.42),
        (2.3, 1.1, 0.34),
        (0.2, 2.75, 0.31),
        (1.9, -2.0, 0.46),
        (0.5, -2.7, 0.35),
        (2.7, -0.5, 0.30),
    ] {
        let at = hill + outward * out + sideways * side;
        props.push(
            Prop::new(SNOW_PINE_GLB, at, scale, 1.2).turned(Quat::from_rotation_y(side * 3.0)),
        );
    }
    for (side, color) in [(-1.75, SIGNAL_RED), (1.75, PLAYER_COLORS[0])] {
        let at = hill - outward * 1.55 + sideways * side;
        props.push(
            Prop::new(GATE_FLAG_GLB, at, 0.36, 0.7)
                .turned(facing_z(-outward))
                .colored(color),
        );
    }

    // Minigolf: the windmill on its green.
    let (mill, front) = windmill();
    let green = golf_green().middle;
    props.push(Prop::new(WINDMILL_GLB, mill, WINDMILL_SCALE, 1.45).turned(facing_z(front)));
    let hole = green + front * 0.65 + front.perp() * 0.35;
    props.push(Prop::new(FLAGSTICK_GLB, hole, 0.72, 0.1).turned(facing_x(front.perp())));
    for side in [-1.0, 1.0] {
        let at = mill + front.perp() * side * 1.45;
        props.push(Prop::new(FLOWER_BED_GLB, at, 0.62, 0.55));
    }

    // Racing and Obstacle Course: arches over the road, a grandstand, and tires.
    for (glb, angle, scale) in [
        (FINISH_ARCH_GLB, START_LINE, 0.215),
        (CHECKPOINT_ARCH_GLB, START_LINE + PI, 0.262),
    ] {
        let (at, onward) = along(track_radius, angle);
        props.push(Prop::new(glb, at, scale, 5.2).turned(facing_z(onward)));
    }
    let (stand, inward) = grandstand();
    props.push(Prop::new(GRANDSTAND_GLB, stand, GRANDSTAND_SCALE, 2.1).turned(facing_z(inward)));
    for (angle, out) in [
        (1.62, 0.26),
        (1.67, 0.26),
        (1.72, 0.26),
        (-1.12, 0.26),
        (-1.18, 0.26),
    ] {
        let at = Vec2::from_angle(angle) * (roadside_radius(angle) + out);
        props.push(Prop::new(TIRES_GLB, at, 0.95, 0.2));
    }

    // Dodge: a cannon and its bombs.
    let cannon = Vec2::new(0.1, -2.55);
    props.push(Prop::new(CANNON_STAND_GLB, cannon, 0.5, 0.88).lifted(0.3));
    props.push(
        Prop::new(CANNON_BARREL_GLB, cannon, 0.5, 0.6)
            .lifted(0.56)
            .turned(facing_x(Vec2::new(-0.3, -1.0)) * Quat::from_rotation_z(0.85)),
    );
    for (x, z) in [(0.82, -2.35), (1.12, -2.62), (0.92, -2.86)] {
        props.push(Prop::new(BOMB_GLB, Vec2::new(x, z), 0.34, 0.45).lifted(0.13));
    }

    // Medieval Melee: fires by the arena.
    for at in braziers() {
        props.push(Prop::new(BRAZIER_GLB, at, BRAZIER_SCALE, 0.55));
    }

    props.push(
        Prop::new(SIGNPOST_GLB, Vec2::new(-0.2, 2.6), 0.62, 0.3)
            .turned(facing_z(Vec2::new(0.3, 1.0))),
    );
    props.push(Prop::new(FLOWER_BED_GLB, Vec2::new(0.75, 2.75), 0.7, 0.55));
    props.push(Prop::new(FLOWER_BED_GLB, Vec2::new(-1.05, 2.9), 0.6, 0.55));

    // Palms on the wide beach, leaning out to sea.
    for (away, out, scale) in [(-0.24, 0.35, 0.36), (0.02, 0.55, 0.42), (0.25, 0.30, 0.33)] {
        let angle = PALM_ANGLE + away;
        let at = Vec2::from_angle(angle) * (meadow_radius(angle) + out);
        props.push(
            Prop::new(PALM_GLB, at, scale, 0.4)
                .turned(facing_x(at + at.perp() * away * 2.0))
                .swaying(),
        );
    }

    // Trees along the road and on the meadow inside it.
    for (angle, out, scale) in [
        (0.42, 0.78, 1.05),
        (0.62, 1.5, 1.25),
        (1.42, 1.1, 1.2),
        (1.52, 0.62, 0.9),
        (1.98, 0.70, 1.1),
        (2.95, 0.72, 1.15),
        (3.12, 0.60, 0.85),
        (3.42, 0.72, 1.2),
        (3.62, 0.62, 0.95),
        (-1.42, 1.0, 1.15),
        (-1.30, 0.60, 0.85),
        (-0.98, 0.70, 1.1),
        (-0.80, 0.62, 0.9),
    ] {
        let at = Vec2::from_angle(angle) * (roadside_radius(angle) + out);
        props.push(
            Prop::new(TREE_GLB, at, scale * 0.86, 0.55)
                .turned(Quat::from_rotation_y(angle * 7.0))
                .swaying(),
        );
    }
    for (x, z, scale) in [
        (1.95, 2.35, 1.0),
        (-1.9, -2.55, 1.05),
        (2.05, -2.45, 0.85),
        (-1.95, 2.75, 0.9),
    ] {
        props.push(
            Prop::new(TREE_GLB, Vec2::new(x, z), scale * 0.86, 0.55)
                .turned(Quat::from_rotation_y(x * 5.0 + z))
                .swaying(),
        );
    }

    // Boulders on the shore.
    for (angle, out, scale) in [
        (-0.75, 0.1, 0.55),
        (-0.82, 0.5, 0.35),
        (0.28, 0.2, 0.42),
        (1.98, 0.15, 0.5),
        (3.25, 0.1, 0.62),
        (3.33, 0.55, 0.38),
        (-2.75, 0.2, 0.7),
        (-2.62, 0.5, 0.45),
        (-1.45, 0.25, 0.6),
    ] {
        let at = Vec2::from_angle(angle) * (shore_radius(angle) + out);
        props.push(
            Prop::new(BOULDER_GLB, at, scale, 0.85).turned(Quat::from_rotation_y(angle * 9.0)),
        );
    }
    props
}

/// The lamp posts around the road: where the top of each is.
fn lamp_posts() -> Vec<Vec3> {
    (0..LAMP_POSTS)
        .map(|post| {
            let angle = START_LINE + (post as f32 + 0.5) / LAMP_POSTS as f32 * TAU;
            let at = Vec2::from_angle(angle) * (roadside_radius(angle) + 0.26);
            on_ground(at) + Vec3::Y * LAMP_HEIGHT
        })
        .collect()
}

/// `count` points along a string hung from `from` to `to`, with both ends.
fn hung(from: Vec3, to: Vec3, count: usize) -> impl Iterator<Item = Vec3> {
    (0..count).map(move |point| {
        let share = point as f32 / (count - 1) as f32;
        from.lerp(to, share) - Vec3::Y * 0.38 * 4.0 * share * (1.0 - share)
    })
}

/// Everything that's built here instead of coming from a model, as one mesh.
fn fixtures() -> Model {
    let mut m = Model::default();

    // The dohyō: clay, with a ring of rope half sunk into it.
    let middle = on_ground(DOHYO.middle);
    m.add(
        ConicalFrustum {
            radius_top: DOHYO.radius - 0.08,
            radius_bottom: DOHYO.radius,
            height: SLAB_HEIGHT,
        }
        .mesh()
        .resolution(40),
        CLAY,
        Transform::from_translation(middle + Vec3::Y * SLAB_HEIGHT * 0.5),
    );
    m.add(
        Torus {
            major_radius: DOHYO.radius - 0.24,
            minor_radius: 0.05,
        }
        .mesh()
        .major_resolution(40)
        .minor_resolution(8),
        ROPE,
        Transform::from_translation(middle + Vec3::Y * SLAB_HEIGHT),
    );

    // The arena: two rings of paving around a round stone.
    let middle = on_ground(ARENA.middle);
    let mut rng = StdRng::seed_from_u64(3);
    for (inner, outer, stones) in [(0.0, 0.42, 1), (0.45, 0.93, 9), (0.96, ARENA.radius, 15)] {
        for stone in 0..stones {
            let shade = rng.random_range(0.82..1.12);
            let color = STONE.to_linear() * shade;
            if stones == 1 {
                m.add_flat(
                    Cylinder::new(outer, SLAB_HEIGHT).mesh().resolution(9),
                    color,
                    Transform::from_translation(middle + Vec3::Y * SLAB_HEIGHT * 0.5),
                );
                continue;
            }
            let wide = TAU / stones as f32;
            let radius = (inner + outer) * 0.5;
            let turn = Quat::from_rotation_y((stone as f32 + 0.5) * wide);
            m.add_flat(
                Cuboid::new(outer - inner, SLAB_HEIGHT, wide * radius * 0.94),
                color,
                Transform::from_translation(
                    middle + turn * Vec3::X * radius + Vec3::Y * SLAB_HEIGHT * 0.5,
                )
                .with_rotation(turn),
            );
        }
    }

    // Steps up to the crystal in the middle.
    let knoll = ground_height(Vec2::ZERO);
    for (radius, height) in [(0.85, 0.14), (0.62, 0.30), (0.40, 0.46)] {
        m.add_flat(
            Cylinder::new(radius, height).mesh().resolution(8),
            STONE,
            Transform::from_xyz(0.0, knoll + height * 0.5, 0.0),
        );
    }

    for hurdle in HURDLES {
        let (at, onward) = along(path_radius, hurdle);
        let frame = Transform::from_translation(on_ground(at)).with_rotation(facing_z(onward));
        for side in [-0.28, 0.28] {
            m.add(
                Cuboid::new(0.045, HURDLE_HEIGHT, 0.045),
                WHITE,
                frame * Transform::from_xyz(side, HURDLE_HEIGHT * 0.5, 0.0),
            );
        }
        for part in 0..5 {
            let color = if part % 2 == 0 { SIGNAL_RED } else { WHITE };
            m.add(
                Cuboid::new(0.13, 0.075, 0.035),
                color,
                frame * Transform::from_xyz((part as f32 - 2.0) * 0.13, HURDLE_HEIGHT, 0.0),
            );
        }
    }

    // Lamp posts with wires between them. The bulbs are in `spawn_string_lights`.
    let posts = lamp_posts();
    for (index, &top) in posts.iter().enumerate() {
        m.add_stick(top - Vec3::Y * LAMP_HEIGHT, top, 0.028, DARK_WOOD);
        let next = posts[(index + 1) % posts.len()];
        let wire: Vec<Vec3> = hung(top, next, 9).collect();
        for ends in wire.windows(2) {
            m.add_stick(ends[0], ends[1], 0.006, DARK_WOOD);
        }
    }

    // Stripes on the back of the grandstand.
    let (stand, inward) = grandstand();
    let stand = Transform::from_translation(on_ground(stand))
        .with_rotation(facing_z(inward))
        .with_scale(Vec3::splat(GRANDSTAND_SCALE));
    for stripe in 0..9 {
        let color = if stripe % 2 == 0 { SIGNAL_RED } else { WHITE };
        let across = (stripe as f32 - 4.0) * 0.40;
        m.add(
            Cuboid::new(0.40, 1.30, 0.03),
            color,
            stand * Transform::from_xyz(across, 0.82, -0.75),
        );
    }

    for at in banner_poles() {
        let top = at.transform_point(Vec3::Y * BANNER_HEIGHT);
        m.add_stick(at.translation, top + Vec3::Y * 0.06, 0.035, DARK_WOOD);
    }

    // The green, and a ball that nearly made it to the hole.
    let (_, front) = windmill();
    let green = golf_green().middle;
    for (radius, height, color) in [
        (golf_green().radius, 0.03, Color::srgb(0.34, 0.68, 0.28)),
        (
            golf_green().radius - 0.14,
            0.05,
            Color::srgb(0.48, 0.82, 0.36),
        ),
    ] {
        m.add(
            Cylinder::new(radius, height).mesh().resolution(40),
            color,
            Transform::from_translation(on_ground(green) + Vec3::Y * height * 0.5),
        );
    }
    let ball = green + front * 0.95 + front.perp() * 0.02;
    m.add(
        Sphere::new(0.05).mesh().ico(2).unwrap(),
        WHITE,
        Transform::from_translation(on_ground(ball) + Vec3::Y * 0.10),
    );

    // The jetty.
    let (shore, out) = jetty();
    let planks = 15;
    let along_jetty = facing_z(out);
    for plank in 0..planks {
        let at = shore + out * (plank as f32 * 0.2 - 0.7);
        let wide = 0.62 + 0.05 * (plank as f32 * 2.3).sin();
        m.add(
            Cuboid::new(wide, 0.045, 0.17),
            WOOD.to_linear() * (0.9 + 0.12 * (plank as f32 * 1.7).sin()),
            Transform::from_xyz(at.x, JETTY_HEIGHT, at.y).with_rotation(along_jetty),
        );
        if plank % 4 == 2 {
            for side in [-0.28, 0.28] {
                let post = at + out.perp() * side;
                m.add_stick(
                    Vec3::new(post.x, -1.0, post.y),
                    Vec3::new(post.x, JETTY_HEIGHT + 0.14, post.y),
                    0.035,
                    DARK_WOOD,
                );
            }
        }
    }
    m
}

const JETTY_HEIGHT: f32 = -0.12;

/// Where the jetty starts, and which way it goes out to sea.
fn jetty() -> (Vec2, Vec2) {
    const ANGLE: f32 = 1.80;
    let out = Vec2::from_angle(ANGLE);
    (out * shore_radius(ANGLE), out)
}

/// A string of coloured bulbs around the road, from lamp post to lamp post.
fn spawn_string_lights(stage: &mut Stage) {
    let posts = lamp_posts();
    let colors = [
        Color::srgb(1.0, 0.80, 0.42),
        Color::srgb(1.0, 0.42, 0.38),
        Color::srgb(0.42, 0.90, 0.56),
        Color::srgb(0.45, 0.72, 1.0),
        Color::srgb(1.0, 0.56, 0.86),
    ];
    let mut bulbs = Model::default();
    let mut bulb = |at: Vec3, radius: f32, color: Color| {
        bulbs.add(
            Sphere::new(radius).mesh().ico(1).unwrap(),
            brighter(color, 2.8),
            Transform::from_translation(at),
        );
    };
    let mut color = colors.into_iter().cycle();
    for (index, &top) in posts.iter().enumerate() {
        bulb(top + Vec3::Y * 0.05, 0.075, colors[0]);
        let next = posts[(index + 1) % posts.len()];
        let wire = 7;
        for at in hung(top, next, wire).skip(1).take(wire - 2) {
            bulb(
                at - Vec3::Y * 0.045,
                0.042,
                color.next().unwrap_or_default(),
            );
        }
    }
    let bulbs = Mesh3d(stage.meshes.add(bulbs.build()));
    stage.spawn((
        bulbs,
        MeshMaterial3d(stage.shining.clone()),
        NotShadowCaster,
        Transform::IDENTITY,
    ));
}

/// Fires in the braziers, which light the arena.
fn spawn_flames(stage: &mut Stage) {
    let mut flame = Model::default();
    flame.add(
        Cone::new(0.30, 0.95).mesh().resolution(7),
        brighter(FLAME_COLOR, 4.5),
        Transform::from_xyz(0.0, 0.42, 0.0),
    );
    flame.add(
        Cone::new(0.17, 0.60).mesh().resolution(6),
        brighter(Color::srgb(1.0, 0.82, 0.36), 7.0),
        Transform::from_xyz(0.10, 0.34, 0.08),
    );
    let flame = stage.meshes.add(flame.build());
    for (index, at) in braziers().into_iter().enumerate() {
        let bowl = on_ground(at) + Vec3::Y * 1.62 * BRAZIER_SCALE;
        stage.spawn((
            Mesh3d(flame.clone()),
            MeshMaterial3d(stage.shining.clone()),
            NotShadowCaster,
            Motion::Flicker {
                at: Transform::from_translation(bowl).with_scale(Vec3::splat(BRAZIER_SCALE)),
                phase: index as f32 * 2.1,
            },
        ));
        stage.spawn((
            PointLight {
                color: Color::srgb(1.0, 0.62, 0.28),
                intensity: 60_000.0,
                range: 5.0,
                ..default()
            },
            Transform::from_translation(bowl + Vec3::Y * 0.5),
        ));
    }
}

/// The crowd on the grandstand. Everyone jumps up and down, but not all at the same time.
fn spawn_crowd(stage: &mut Stage) {
    let (stand, inward) = grandstand();
    let stand = Transform::from_translation(on_ground(stand))
        .with_rotation(facing_z(inward))
        .with_scale(Vec3::splat(GRANDSTAND_SCALE));
    let mut rng = StdRng::seed_from_u64(5);
    let mut groups = [const { Vec::new() }; 3];
    // The benches of `grandstand.glb`, from the front.
    for (row, (high, back)) in [(0.41, 0.52), (0.62, 0.20), (0.83, -0.12), (1.04, -0.44)]
        .into_iter()
        .enumerate()
    {
        for seat in 0..8 {
            let across = (seat as f32 - 3.5) * 0.42 + rng.random_range(-0.05..0.05);
            groups[(seat * 2 + row) % 3].push(Vec3::new(across, high, back));
        }
    }
    let skin = [
        Color::srgb(0.96, 0.78, 0.62),
        Color::srgb(0.78, 0.56, 0.40),
        Color::srgb(0.50, 0.34, 0.25),
    ];
    for (index, seats) in groups.into_iter().enumerate() {
        let mut crowd = Model::default();
        for at in seats {
            crowd.add(
                Capsule3d::new(0.11, 0.13).mesh().longitudes(8).latitudes(4),
                PLAYER_COLORS[rng.random_range(0..PLAYER_COLORS.len())],
                Transform::from_translation(at + Vec3::Y * 0.15),
            );
            crowd.add(
                Sphere::new(0.085).mesh().ico(1).unwrap(),
                skin[rng.random_range(0..skin.len())],
                Transform::from_translation(at + Vec3::Y * 0.39),
            );
        }
        let crowd = Mesh3d(stage.meshes.add(crowd.build()));
        stage.spawn((
            crowd,
            MeshMaterial3d(stage.solid.clone()),
            Motion::Cheer {
                at: stand,
                phase: index as f32 * TAU / 3.0,
            },
        ));
    }
}

/// The crystal in the middle, turning over its steps, with bits of it going around it.
fn spawn_crystal(stage: &mut Stage) {
    let mut crystal = Model::default();
    let glow = |times: f32| brighter(CRYSTAL_COLOR, times);
    crystal.add_flat(
        Cone::new(0.40, 1.15).mesh().resolution(6),
        glow(1.9),
        Transform::from_xyz(0.0, 0.575, 0.0),
    );
    crystal.add_flat(
        Cone::new(0.40, 0.62).mesh().resolution(6),
        glow(1.3),
        Transform::from_xyz(0.0, -0.31, 0.0).with_rotation(Quat::from_rotation_x(PI)),
    );
    for shard in 0..5 {
        let turn = Quat::from_rotation_y(shard as f32 / 5.0 * TAU);
        crystal.add_flat(
            Sphere::new(0.10).mesh().ico(0).unwrap(),
            glow(2.4),
            Transform::from_translation(turn * Vec3::new(0.72, 0.12 * (shard as f32).sin(), 0.0))
                .with_scale(Vec3::new(0.7, 1.5, 0.7)),
        );
    }
    // It isn't lit, so its sides would all look the same.
    crystal.light(|normal| {
        let shade = 0.75 + 0.45 * normal.dot(Vec3::new(0.6, 0.5, 0.6));
        LinearRgba::rgb(shade, shade, shade)
    });
    let crystal = Mesh3d(stage.meshes.add(crystal.build()));
    let middle = Vec3::Y * (ground_height(Vec2::ZERO) + 1.35);
    stage.spawn((
        crystal,
        MeshMaterial3d(stage.shining.clone()),
        NotShadowCaster,
        Motion::Spin {
            at: Transform::from_translation(middle),
            axis: Vec3::Y,
            speed: 0.55,
            bob: 0.09,
        },
    ));
    stage.spawn((
        PointLight {
            color: CRYSTAL_COLOR,
            intensity: 60_000.0,
            range: 5.0,
            ..default()
        },
        Transform::from_translation(middle + Vec3::Y * 0.4),
    ));
}

fn spawn_windmill_sails(stage: &mut Stage) {
    let (mill, front) = windmill();
    let mill = Transform::from_translation(on_ground(mill))
        .with_rotation(facing_z(front))
        .with_scale(Vec3::splat(WINDMILL_SCALE));
    // Where they are on the windmill in Minigolf, and bigger, to be seen from afar.
    let hub = mill * Transform::from_xyz(0.0, 2.35, 0.62).with_scale(Vec3::splat(1.35));
    for quarter in [0.0, FRAC_PI_2] {
        let at = hub * Transform::from_rotation(Quat::from_rotation_z(quarter));
        stage.model(
            SAILS_GLB,
            Motion::Spin {
                at,
                axis: Vec3::Z,
                speed: 0.7,
                bob: 0.0,
            },
        );
    }
}

const BANNER_SCALE: f32 = 0.46;
const BANNER_HEIGHT: f32 = 1.62;

/// The feet of the poles the arena's banners hang from, each turned the way its banner faces.
fn banner_poles() -> [Transform; 2] {
    [-1.0, 1.0].map(|side| {
        let at = ARENA.middle + Vec2::new(-0.75, side * 1.72);
        Transform::from_translation(on_ground(at)).with_rotation(facing_z(ARENA.middle - at))
    })
}

fn spawn_banners(stage: &mut Stage) {
    for (pole, color) in banner_poles()
        .into_iter()
        .zip([PLAYER_COLORS[0], PLAYER_COLORS[1]])
    {
        let at = pole
            * Transform::from_xyz(0.0, BANNER_HEIGHT, 0.0).with_scale(Vec3::splat(BANNER_SCALE));
        stage.model(
            BANNER_GLB,
            (
                at,
                TeamColorTint::new(color),
                WindSwayTarget(WindSway::banner()),
            ),
        );
    }
}

/// What's out at sea and in the sky.
fn spawn_far_away(stage: &mut Stage) {
    for (index, (angle, radius, height, scale)) in [
        (0.35, 33.0, 3.0, 0.60),
        (1.55, 44.0, 4.6, 0.70),
        (2.55, 32.0, 2.4, 0.56),
        (3.65, 42.0, 4.0, 0.72),
        (4.55, 31.0, 3.2, 0.54),
        (5.50, 47.0, 5.2, 0.76),
    ]
    .into_iter()
    .enumerate()
    {
        let at = Vec2::from_angle(angle) * radius;
        stage.model(
            BALLOON_GLB,
            (
                TeamColorTint::new(PLAYER_COLORS[(index * 3 + 1) % PLAYER_COLORS.len()])
                    .without_shadow(),
                Motion::Spin {
                    at: Transform::from_xyz(at.x, height, at.y).with_scale(Vec3::splat(scale)),
                    axis: Vec3::Y,
                    speed: 0.05 + 0.01 * index as f32,
                    bob: 0.5,
                },
            ),
        );
    }
    for (index, (angle, radius, height, scale)) in [
        (0.95, 46.0, 4.4, 1.0),
        (3.10, 52.0, 5.6, 1.25),
        (5.05, 47.0, 4.0, 1.1),
    ]
    .into_iter()
    .enumerate()
    {
        let at = Vec2::from_angle(angle) * radius;
        stage.model(
            FLOATING_ISLAND_GLB,
            (
                TeamColorTint::NONE.without_shadow(),
                Motion::Spin {
                    at: Transform::from_xyz(at.x, height, at.y).with_scale(Vec3::splat(scale)),
                    axis: Vec3::Y,
                    speed: 0.03 + 0.01 * index as f32,
                    bob: 0.4,
                },
            ),
        );
    }
    stage.model(
        BLIMP_GLB,
        (
            TeamColorTint::NONE.without_shadow(),
            Motion::Circle {
                radius: 38.0,
                height: 7.6,
                speed: -0.045,
                phase: 4.2,
                scale: 0.5,
            },
        ),
    );

    let boats = [SIGNAL_RED, PLAYER_COLORS[0], PLAYER_COLORS[3]]
        .map(|color| stage.meshes.add(sailboat(color).build()));
    let (shore, out) = jetty();
    let moored = shore + out * 1.6 + out.perp() * 0.85;
    stage.spawn((
        Mesh3d(boats[0].clone()),
        MeshMaterial3d(stage.solid.clone()),
        Motion::Float {
            at: Transform::from_xyz(moored.x, WATER_LEVEL, moored.y)
                .with_rotation(facing_z(out))
                .with_scale(Vec3::splat(0.85)),
            phase: 0.0,
        },
    ));
    for (boat, radius, speed, phase) in [(1, 26.0, 0.030, 3.4), (2, 33.0, -0.024, 0.9)] {
        stage.spawn((
            Mesh3d(boats[boat].clone()),
            MeshMaterial3d(stage.solid.clone()),
            Motion::Circle {
                radius,
                height: WATER_LEVEL - 0.1,
                speed,
                phase,
                scale: 1.5,
            },
        ));
    }
}

/// A sailing boat that faces `+Z`, with its waterline at 0.
fn sailboat(color: Color) -> Model {
    let mut m = Model::default();
    m.add(
        Rounded::new(Vec3::new(0.34, 0.34, 0.92), 0.7, 0.95),
        color,
        Transform::IDENTITY,
    );
    m.add(
        Rounded::new(Vec3::new(0.36, 0.16, 0.96), 0.12, 0.95),
        WHITE,
        Transform::from_xyz(0.0, 0.17, 0.0),
    );
    m.add(
        Rounded::new(Vec3::new(0.29, 0.03, 0.86), 0.12, 0.95),
        WOOD,
        Transform::from_xyz(0.0, 0.33, 0.0),
    );
    m.add_stick(
        Vec3::new(0.0, 0.3, 0.12),
        Vec3::new(0.0, 2.15, 0.12),
        0.024,
        DARK_WOOD,
    );
    let mut sail = |corners: [Vec2; 3], color: Color| {
        let [a, b, c] = corners;
        // Drawn in a plane that faces `+Z`, and turned to stand along the boat.
        m.add_flat(
            Extrusion::new(Triangle2d::new(a, b, c), 0.03),
            color,
            Transform::from_xyz(0.0, 0.0, 0.12)
                .with_rotation(Quat::from_rotation_y(-FRAC_PI_2 + 0.22)),
        );
    };
    sail(
        [
            Vec2::new(-0.04, 0.55),
            Vec2::new(-0.04, 2.1),
            Vec2::new(-0.85, 0.55),
        ],
        WHITE,
    );
    sail(
        [
            Vec2::new(0.05, 1.8),
            Vec2::new(0.05, 0.55),
            Vec2::new(0.62, 0.50),
        ],
        color,
    );
    m
}

fn spawn_fireflies(stage: &mut Stage) {
    let mut mote = Model::default();
    mote.add(
        Sphere::new(0.045).mesh().ico(1).unwrap(),
        brighter(Color::srgb(1.0, 0.85, 0.44), 5.0),
        Transform::IDENTITY,
    );
    let mote = stage.meshes.add(mote.build());
    for index in 0..FIREFLIES {
        let index = index as f32;
        stage.spawn((
            Mesh3d(mote.clone()),
            MeshMaterial3d(stage.shining.clone()),
            NotShadowCaster,
            Motion::Firefly {
                angle: (index * 2.399) % TAU,
                radius: 3.2 + index * 1.73 % 6.4,
                height: index * 0.93 % 4.6,
                rise: 0.16 + (index % 4.0) * 0.05,
                phase: index * 1.37,
            },
        ));
    }
}
