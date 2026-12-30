//! The Blender models in and around the arenas: brackets on the corners of cover, frames round
//! pillars, floodlights and what stands on and behind the walls, each arena its own. Any that are
//! missing are left out.
//!
//! `tools/make_shooter3d_models.py` makes them. Paint doesn't notice them, so inside the walls none
//! sticks out of the block it's on by more than a few centimetres, and everything else is out of
//! reach. The simpler shapes on the walls are in [`details`](super::details).

use std::f32::consts::FRAC_PI_2;

use bevy::gltf::GltfAssetLabel;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;

use crate::PHASE;
use crate::arena::{ArenaId, Block, BlockKind, PILLAR};
use crate::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT, WALL_THICKNESS};
use smocka_shared::minigames::gltf_models::{TeamColorTint, asset_exists, load_glb_scene};
use smocka_shared::minigames::wind_sway::{WindSway, WindSwayTarget};

const FLOODLIGHT_GLB: &str = "minigames/shooter3d/floodlight.glb";
const PARK_TREE_GLB: &str = "minigames/shooter3d/park_tree.glb";
const PERGOLA_GLB: &str = "minigames/shooter3d/pergola.glb";
const PLANTER_GLB: &str = "minigames/shooter3d/planter.glb";
const HARBOUR_CRANE_GLB: &str = "minigames/shooter3d/harbour_crane.glb";
const CONTAINER_STACK_GLB: &str = "minigames/shooter3d/container_stack.glb";
const HARBOUR_LAMP_GLB: &str = "minigames/shooter3d/harbour_lamp.glb";
const NEON_SIGN_GLB: &str = "minigames/shooter3d/neon_sign.glb";
const WATER_TOWER_GLB: &str = "minigames/shooter3d/water_tower.glb";
const JACKAL_STATUE_GLB: &str = "minigames/shooter3d/jackal_statue.glb";
const OBELISK_GLB: &str = "minigames/shooter3d/obelisk.glb";
const PALM_GLB: &str = "minigames/shooter3d/palm.glb";
const FIRE_BOWL_GLB: &str = "minigames/shooter3d/fire_bowl.glb";

/// How high the corner towers are, and how far past the walls' insides their middle is (metres).
pub(super) const TOWER_TOP: f32 = WALL_HEIGHT + 2.72;
pub(super) const TOWER_OUT: f32 = 0.75;
/// How high the ground behind the walls is (metres).
const GROUND: f32 = -0.5;
/// How long the plinth of `jackal_statue.glb` is, and how much bigger it's drawn.
const STATUE_LENGTH: f32 = 3.6;
const STATUE_SCALE: f32 = 1.15;
/// How far along the walls from a corner a fire burns: between two battlements (metres).
pub(super) const FIRE_FROM_CORNER: f32 = 3.7;

/// A model that's drawn many times in an arena. Its parts are drawn by themselves instead of as a
/// scene, which all of them together need far fewer entities for.
struct Dressing {
    glb: &'static str,
    /// How many materials it has. Each is a part of its own.
    parts: usize,
}

const CORNER_STEEL: Dressing = Dressing {
    glb: "minigames/shooter3d/corner_steel.glb",
    parts: 1,
};
const CORNER_NEON: Dressing = Dressing {
    glb: "minigames/shooter3d/corner_neon.glb",
    parts: 2,
};
const CORNER_GOLD: Dressing = Dressing {
    glb: "minigames/shooter3d/corner_gold.glb",
    parts: 1,
};
const PILLAR_FRAME: Dressing = Dressing {
    glb: "minigames/shooter3d/pillar_frame.glb",
    parts: 3,
};
/// How far the longest corner reaches along its block, with a gap to the next one (metres).
const CORNER_REACH: f32 = 0.40;

impl Dressing {
    /// The corners that `arena`'s cover has.
    const fn corner(arena: ArenaId) -> &'static Self {
        match arena {
            ArenaId::Courtyard | ArenaId::Bridge => &CORNER_STEEL,
            ArenaId::Pillars => &CORNER_NEON,
            ArenaId::Pyramid => &CORNER_GOLD,
        }
    }

    /// Its parts, or none if it isn't there.
    fn load(&self, assets: &AssetServer) -> Vec<(Handle<Mesh>, Handle<StandardMaterial>)> {
        if !asset_exists(self.glb) {
            return Vec::new();
        }
        (0..self.parts)
            .map(|index| {
                let mesh = GltfAssetLabel::Primitive {
                    mesh: 0,
                    primitive: index,
                };
                let material = GltfAssetLabel::Material {
                    index,
                    is_scale_inverted: false,
                };
                (
                    assets.load(mesh.from_asset(self.glb)),
                    // Where Bevy puts what it makes of the file's own material.
                    assets.load(format!("{}#{material}/std", self.glb)),
                )
            })
            .collect()
    }
}

/// Whether `block` is one of the pillars that `pillar_frame.glb` fits round.
fn is_pillar(block: Block) -> bool {
    let size = Vec3::new(PILLAR, WALL_HEIGHT, PILLAR);
    block.size().abs_diff_eq(size, 1e-3)
}

/// Where all of an arena's `dressing` goes on its `blocks`.
fn dressed(
    arena: ArenaId,
    blocks: impl Iterator<Item = Block>,
) -> Vec<(&'static Dressing, Transform)> {
    let mut placed = Vec::new();
    for block in blocks.filter(|block| block.kind == BlockKind::Cover) {
        if is_pillar(block) {
            let foot = block.center().with_y(block.min.y);
            placed.push((&PILLAR_FRAME, Transform::from_translation(foot)));
        } else {
            let corners = corners(block).map(|corner| (Dressing::corner(arena), corner));
            placed.extend(corners);
        }
    }
    placed
}

/// The model's corner is at its origin, and the block it goes on towards `-X`, `-Y` and `+Z`. It's
/// the same from every side of that corner, so turning it makes all eight.
fn corners(block: Block) -> [Transform; 8] {
    let shortest = block.size().min_element();
    let scale = (shortest / (2.0 * CORNER_REACH)).min(1.0);
    std::array::from_fn(|index| {
        let (quarter, top) = (index % 4, index < 4);
        let turn = Quat::from_rotation_y(quarter as f32 * FRAC_PI_2);
        let tip = if top {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_x(-FRAC_PI_2)
        };
        let rotation = turn * tip;
        let toward = rotation * Vec3::new(1.0, 1.0, -1.0);
        Transform {
            translation: block.center() + toward * block.size() / 2.0,
            rotation,
            scale: Vec3::splat(scale),
        }
    })
}

/// A model on or behind the walls.
#[derive(Debug, Clone, Copy)]
struct Prop {
    glb: &'static str,
    place: Transform,
    /// Whether it moves in the wind.
    sways: bool,
}

impl Prop {
    /// Looks towards `front`.
    fn new(glb: &'static str, at: Vec3, front: Vec3) -> Self {
        Self {
            glb,
            place: Transform::from_translation(at).looking_to(front, Vec3::Y),
            sways: false,
        }
    }

    /// A tree behind the walls at (`x`, `z`), `turn`ed round so that no two look the same.
    fn tree(glb: &'static str, (x, z): (f32, f32), turn: f32, size: f32) -> Self {
        let front = Quat::from_rotation_y(turn) * Vec3::NEG_Z;
        Self {
            sways: true,
            ..Self::new(glb, Vec3::new(x, GROUND, z), front).sized(size)
        }
    }

    fn sized(mut self, size: f32) -> Self {
        self.place.scale = Vec3::splat(size);
        self
    }

    /// The same on the other side of the arena.
    fn half_turned(mut self) -> Self {
        self.place
            .rotate_around(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::PI));
        self
    }
}

/// The middle of the top of the east wall, `z` along it, and of the north wall, `x` along it.
const fn on_east_wall(z: f32) -> Vec3 {
    Vec3::new(ARENA_HALF_X + WALL_THICKNESS / 2.0, WALL_HEIGHT, z)
}

const fn on_north_wall(x: f32) -> Vec3 {
    Vec3::new(x, WALL_HEIGHT, -ARENA_HALF_Z - WALL_THICKNESS / 2.0)
}

/// Everything on and behind an arena's walls. Every arena is the same turned half way round, and so
/// is this: only one half of it is listed.
fn props(arena: ArenaId) -> Vec<Prop> {
    // From the walls towards the middle.
    let (from_east, from_north) = (Vec3::NEG_X, Vec3::Z);
    let mut half = Vec::new();
    let on_towers = match arena {
        ArenaId::Pyramid => OBELISK_GLB,
        _ => FLOODLIGHT_GLB,
    };
    for side in [-1.0, 1.0] {
        let at = Vec3::new(
            ARENA_HALF_X + TOWER_OUT,
            TOWER_TOP,
            side * (ARENA_HALF_Z + TOWER_OUT),
        );
        let front = match arena {
            ArenaId::Pyramid => from_east,
            _ => -at.with_y(0.0),
        };
        half.push(Prop::new(on_towers, at, front));
    }
    match arena {
        ArenaId::Courtyard => {
            half.push(Prop::new(PERGOLA_GLB, on_north_wall(0.0), from_north));
            for x in [-20.0, -12.0, 12.0, 20.0] {
                half.push(Prop::new(PLANTER_GLB, on_north_wall(x), from_north));
            }
            for z in [-8.0, 0.0, 8.0] {
                half.push(Prop::new(PLANTER_GLB, on_east_wall(z), from_east));
            }
            for (at, turn, size) in [
                ((31.5, -13.0), 0.4, 1.25),
                ((30.0, -2.5), 2.6, 1.05),
                ((32.0, 9.0), 4.1, 1.35),
                ((17.0, -25.0), 1.3, 1.30),
                ((4.0, -27.0), 5.2, 1.20),
                ((-10.5, -24.0), 3.4, 1.10),
                ((-20.0, -26.5), 0.9, 1.40),
            ] {
                half.push(Prop::tree(PARK_TREE_GLB, at, turn, size));
            }
        }
        ArenaId::Bridge => {
            for x in [-20.0, -12.0, -4.0, 4.0, 12.0, 20.0] {
                half.push(Prop::new(HARBOUR_LAMP_GLB, on_north_wall(x), from_north));
            }
            let behind = |x: f32, z: f32| Vec3::new(x, GROUND, z);
            half.extend([
                Prop::new(HARBOUR_CRANE_GLB, behind(35.0, -10.0), from_east),
                Prop::new(CONTAINER_STACK_GLB, behind(28.5, 9.0), from_east),
                Prop::new(CONTAINER_STACK_GLB, behind(11.0, -22.5), from_north),
                Prop::new(CONTAINER_STACK_GLB, behind(-14.0, -23.0), -from_north),
            ]);
        }
        ArenaId::Pillars => {
            // Its front is in line with the wall's inside.
            let sign =
                |wall: Vec3, front: Vec3| Prop::new(NEON_SIGN_GLB, wall + front * 0.3, front);
            half.extend([
                sign(on_north_wall(-6.0), from_north),
                sign(on_east_wall(0.0), from_east),
            ]);
            for (x, z) in [(31.0, -11.0), (30.0, 12.0), (9.0, -24.0)] {
                let at = Vec3::new(x, GROUND, z);
                half.push(Prop::new(WATER_TOWER_GLB, at, -at.with_y(0.0)));
            }
        }
        ArenaId::Pyramid => {
            for (wall, front) in [
                (on_east_wall(0.0), from_east),
                (on_north_wall(0.0), from_north),
            ] {
                half.push(statue(wall, front));
            }
            for side in [-1.0, 1.0] {
                let z = side * (ARENA_HALF_Z - FIRE_FROM_CORNER);
                half.push(Prop::new(FIRE_BOWL_GLB, on_east_wall(z), from_east));
            }
            for (at, turn, size) in [
                ((29.5, -9.0), 2.9, 1.25),
                ((32.0, -13.5), 0.6, 1.45),
                ((30.0, 8.0), 4.4, 1.35),
                ((11.0, -23.5), 1.8, 1.30),
                ((15.5, -25.5), 3.9, 1.50),
                ((-12.0, -24.0), 5.5, 1.35),
            ] {
                half.push(Prop::tree(PALM_GLB, at, turn, size));
            }
        }
    }
    let other_half: Vec<Prop> = half.iter().map(|prop| prop.half_turned()).collect();
    half.extend(other_half);
    half
}

/// A statue on a `wall` it's much too long for: its front is in line with the wall's inside, and the
/// rest reaches out behind it. `details` has what holds it up there.
fn statue(wall: Vec3, front: Vec3) -> Prop {
    let back = STATUE_LENGTH * STATUE_SCALE / 2.0 - WALL_THICKNESS / 2.0;
    Prop::new(JACKAL_STATUE_GLB, wall - front * back, front).sized(STATUE_SCALE)
}

/// Marker on the models of the round's arena.
#[derive(Component)]
struct ArenaProp;

/// Draws the models in and around the arena.
pub(super) struct PropsPlugin;

impl Plugin for PropsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            build_props.run_if(in_state(PHASE).and_then(not(any_with_component::<ArenaProp>))),
        );
    }
}

/// Put every model where it goes once the round's [`ArenaId`] is known.
fn build_props(
    arena: Option<Single<&ArenaId>>,
    assets: Option<Res<AssetServer>>,
    mut commands: Commands,
) {
    let (Some(arena), Some(assets)) = (arena, assets) else {
        return;
    };
    let arena = **arena;
    let [corner, pillar] = [Dressing::corner(arena), &PILLAR_FRAME];
    let loaded = [corner, pillar].map(|dressing| (dressing.glb, dressing.load(&assets)));
    for (dressing, place) in dressed(arena, arena.layout().blocks()) {
        let parts = loaded.iter().find(|(glb, _)| *glb == dressing.glb);
        for (mesh, material) in parts.into_iter().flat_map(|(_, parts)| parts) {
            commands.spawn((
                ArenaProp,
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                place,
                NotShadowCaster,
                DespawnOnExit(PHASE),
            ));
        }
    }
    for prop in props(arena) {
        let mut entity = commands.spawn((
            ArenaProp,
            prop.place,
            Visibility::default(),
            DespawnOnExit(PHASE),
        ));
        if let Some(scene) = load_glb_scene(&assets, prop.glb) {
            entity.insert((WorldAssetRoot(scene), TeamColorTint::NONE.without_shadow()));
        }
        if prop.sways {
            entity.insert(WindSwayTarget(WindSway::tree()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use bevy::prelude::*;
    use serde_json::Value;

    use super::{
        CORNER_GOLD, CORNER_NEON, CORNER_STEEL, Dressing, PILLAR_FRAME, corners, dressed, props,
    };
    use crate::arena::{ArenaId, BlockKind};
    use crate::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};

    /// The furthest anything may stick out of the block it's on (metres).
    const STICKS_OUT: f32 = 0.06;

    /// What's in a `.glb`: its JSON, and the data that describes.
    fn read_glb(glb: &str) -> (Value, Vec<u8>) {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets");
        let bytes = std::fs::read(assets.join(glb)).expect(glb);
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let (json, data) = bytes[20..].split_at(length);
        (serde_json::from_slice(json).expect(glb), data[8..].to_vec())
    }

    /// Every corner of everything in a `.glb`.
    fn points(glb: &str) -> Vec<Vec3> {
        let (file, data) = read_glb(glb);
        let number = |value: &Value| value.as_u64().unwrap_or(0) as usize;
        let parts = file["meshes"][0]["primitives"].as_array().unwrap();
        let mut points = Vec::new();
        for part in parts {
            let accessor = &file["accessors"][number(&part["attributes"]["POSITION"])];
            let view = &file["bufferViews"][number(&accessor["bufferView"])];
            assert!(view["byteStride"].is_null(), "{glb}: nothing between them");
            let start = number(&view["byteOffset"]) + number(&accessor["byteOffset"]);
            let end = start + number(&accessor["count"]) * size_of::<Vec3>();
            let numbers: Vec<f32> = data[start..end]
                .as_chunks()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect();
            points.extend(numbers.as_chunks().0.iter().copied().map(Vec3::from_array));
        }
        assert!(!points.is_empty(), "{glb}");
        points
    }

    /// Whether `point` is in the box from `min` to `max`.
    fn within(point: Vec3, min: Vec3, max: Vec3) -> bool {
        point.cmpge(min).all() && point.cmple(max).all()
    }

    #[test]
    fn nobody_can_reach_what_stands_on_and_behind_the_walls() {
        let edge = Vec3::new(ARENA_HALF_X, WALL_HEIGHT, ARENA_HALF_Z) - 0.01;
        let mut shapes = HashMap::new();
        for arena in ArenaId::ALL {
            for prop in props(arena) {
                let shape = shapes.entry(prop.glb).or_insert_with(|| points(prop.glb));
                for &point in shape.iter() {
                    let at = prop.place.transform_point(point);
                    let reachable = within(at, -edge, edge);
                    assert!(!reachable, "{arena:?}: {} at {at}", prop.glb);
                }
            }
        }
    }

    #[test]
    fn what_is_on_cover_hardly_sticks_out_of_it() {
        for arena in ArenaId::ALL {
            let cover = arena
                .layout()
                .blocks()
                .filter(|block| block.kind == BlockKind::Cover);
            for block in cover {
                let (min, max) = (block.min - STICKS_OUT, block.max + STICKS_OUT);
                let on_it = dressed(arena, std::iter::once(block));
                assert!(!on_it.is_empty());
                for (dressing, place) in on_it {
                    for point in points(dressing.glb) {
                        let at = place.transform_point(point);
                        assert!(within(at, min, max), "{} at {at}", dressing.glb);
                    }
                }
            }
        }
    }

    #[test]
    fn every_corner_of_a_block_gets_a_bracket_that_lies_on_it() {
        let block = ArenaId::Courtyard
            .layout()
            .blocks()
            .find(|block| block.kind == BlockKind::Cover)
            .unwrap();
        let mut seen = Vec::new();
        for corner in corners(block) {
            let from_middle = (corner.translation - block.center()) / (block.size() / 2.0);
            assert!((from_middle.abs() - Vec3::ONE).length() < 1e-4);
            // The block it goes on is on the other side of the corner.
            let into_block = corner.rotation * Vec3::new(-1.0, -1.0, 1.0);
            assert!((into_block + from_middle).length() < 1e-4);
            assert!(!seen.contains(&from_middle.round()));
            seen.push(from_middle.round());
        }
    }

    #[test]
    fn frames_are_only_round_pillars() {
        let frames = |arena: ArenaId| {
            dressed(arena, arena.layout().blocks())
                .into_iter()
                .filter(|(dressing, _)| dressing.glb == PILLAR_FRAME.glb)
                .count()
        };
        let pillars = ArenaId::Pillars
            .layout()
            .blocks()
            .filter(|block| block.kind == BlockKind::Cover && block.max.y == WALL_HEIGHT)
            .count();
        assert_eq!(frames(ArenaId::Pillars), pillars);
        assert_eq!(frames(ArenaId::Courtyard), 0);
    }

    #[test]
    fn every_part_of_what_is_on_cover_gets_drawn() {
        for Dressing { glb, parts } in [CORNER_STEEL, CORNER_NEON, CORNER_GOLD, PILLAR_FRAME] {
            let (file, _) = read_glb(glb);
            assert_eq!(file["meshes"].as_array().unwrap().len(), 1, "{glb}");
            let primitives = file["meshes"][0]["primitives"].as_array().unwrap();
            assert_eq!(primitives.len(), parts, "{glb}");
            for (index, primitive) in primitives.iter().enumerate() {
                assert_eq!(primitive["material"].as_u64(), Some(index as u64), "{glb}");
            }
        }
    }
}
