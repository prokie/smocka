//! What a 3D Shooter arena looks like: its blocks and ramps covered in [`Tiles`], the sky over it,
//! its sun and its haze. Each arena has its own colours and time of day ([`ArenaLook`]).
//!
//! Everything solid is drawn exactly where [`arena`](crate::minigames::shooter3d::arena) says it
//! is, so nobody shoots at something that isn't there. Its lines and stripes are cut out of the
//! blocks' own sides rather than stuck onto them.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::details::spawn_arena_details;
use super::tiles::{Tile, Tiles, TilesPlugin, tiles_ready};
use crate::camera::GameplayCamera;
use crate::minigames::lighting::{fill_light, shadows, sunlight};
use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::arena::{
    ArenaId, ArenaLayout, Block, BlockKind, Ramp, face_normal,
};
use crate::minigames::surroundings::{Surroundings, SurroundingsSystems};

/// How tall the glowing line along the top of the outer walls is, and of platforms (metres).
const WALL_TRIM: f32 = 0.10;
const PLATFORM_TRIM: f32 = 0.07;
/// How tall the warning stripes along the top of cover are (metres).
const COVER_STRIPES: f32 = 0.2;
/// How brightly the glowing lines shine.
const TRIM_GLOW: f32 = 2.2;
/// How dark sides are at the bottom, where less light would reach. 1 is as light as the top.
const BASE_SHADE: f32 = 0.62;

/// How much haze there is: this per metre away, squared. Across the whole arena (60 m) that hides
/// about an eighth, so it never helps anyone hide.
const HAZE_DENSITY: f32 = 0.0075;
/// How bright the sky and the haze are, as a multiple of their colours: drawing them on the screen
/// dulls them.
pub(super) const SKY_BRIGHTNESS: f32 = 1.7;
/// How far away the sky and the sun are (metres). Anything well past the arena looks the same.
const SKY_DISTANCE: f32 = 400.0;
const SUN_DISTANCE: f32 = 380.0;
/// How many pieces the sky is made of, around and from bottom to top.
const SKY_SECTORS: u32 = 64;
const SKY_STACKS: u32 = 48;
/// How bright the sun's disc is. Past 1 it's white in the middle and glows.
const SUN_BRIGHTNESS: f32 = 8.0;
/// Shadows reach right across the arena, and are sharpest this near the camera (metres).
const SHADOW_DISTANCE: f32 = 68.0;
const SHARP_SHADOW_DISTANCE: f32 = 12.0;
/// How brightly the light opposite the sun shines, in lux for each unit of the light in the shade.
/// It gives what's in the shade its shape.
const FILL: f32 = 1.5;
/// How high that light is, as a share of how high the sun is.
const FILL_HEIGHT: f32 = 0.4;

/// How high up the outer walls reach as seen from the middle of the arena, from 0 to 1.
const WALLS_SEEN: f32 = 0.17;
/// How much of the sky's light is the colour of the light in the shade, rather than the sky's own.
/// Enough that the shade keeps its colour.
const SKY_SHADE: f32 = 0.7;

/// An arena's colours and light. `tools/make_art.py` has about the same colours for its thumbnail.
pub(super) struct ArenaLook {
    /// The sky overhead, and at the horizon. The haze is the horizon's colour.
    zenith: Color,
    horizon: Color,
    sun: Color,
    /// Which way the sun is.
    sun_toward: Vec3,
    /// How wide the sun's disc is (metres, at [`SUN_DISTANCE`]).
    sun_radius: f32,
    /// How brightly it lights the arena (lux).
    sunlight: f32,
    /// The light in the shade, and how bright it is.
    shade: Color,
    shade_brightness: f32,
    floor: Color,
    pub(super) wall: Color,
    cover: Color,
    stripes: Color,
    platform: Color,
    ramp: Color,
    /// The glowing lines along the tops of walls and platforms.
    pub(super) trim: Color,
}

/// A bright midday.
const COURTYARD_LOOK: ArenaLook = ArenaLook {
    zenith: Color::srgb(0.10, 0.42, 0.88),
    horizon: Color::srgb(0.66, 0.85, 0.98),
    sun: Color::srgb(1.0, 0.95, 0.84),
    sun_toward: Vec3::new(14.0, 22.0, 10.0),
    sun_radius: 11.0,
    sunlight: 8_800.0,
    shade: Color::srgb(0.80, 0.90, 1.0),
    shade_brightness: 890.0,
    floor: Color::srgb(0.74, 0.77, 0.80),
    wall: Color::srgb(0.50, 0.57, 0.67),
    cover: Color::srgb(0.80, 0.52, 0.24),
    stripes: Color::srgb(1.0, 0.86, 0.40),
    platform: Color::srgb(0.32, 0.64, 0.55),
    ramp: Color::srgb(0.42, 0.74, 0.64),
    trim: Color::srgb(0.45, 0.95, 1.0),
};

/// The sun going down.
const BRIDGE_LOOK: ArenaLook = ArenaLook {
    zenith: Color::srgb(0.27, 0.24, 0.52),
    horizon: Color::srgb(1.0, 0.62, 0.42),
    sun: Color::srgb(1.0, 0.72, 0.46),
    sun_toward: Vec3::new(20.0, 11.0, -13.0),
    sun_radius: 20.0,
    sunlight: 8_800.0,
    shade: Color::srgb(0.78, 0.72, 1.0),
    shade_brightness: 935.0,
    floor: Color::srgb(0.76, 0.68, 0.64),
    wall: Color::srgb(0.54, 0.44, 0.52),
    cover: Color::srgb(0.46, 0.30, 0.34),
    stripes: Color::srgb(1.00, 0.76, 0.42),
    platform: Color::srgb(0.38, 0.42, 0.62),
    ramp: Color::srgb(0.50, 0.54, 0.76),
    trim: Color::srgb(1.0, 0.62, 0.25),
};

/// A clear night with a full moon.
const PILLARS_LOOK: ArenaLook = ArenaLook {
    zenith: Color::srgb(0.04, 0.05, 0.16),
    horizon: Color::srgb(0.24, 0.24, 0.50),
    sun: Color::srgb(0.80, 0.87, 1.00),
    sun_toward: Vec3::new(-14.0, 20.0, 12.0),
    sun_radius: 16.0,
    sunlight: 4_300.0,
    shade: Color::srgb(0.74, 0.77, 1.00),
    shade_brightness: 890.0,
    floor: Color::srgb(0.42, 0.45, 0.55),
    wall: Color::srgb(0.32, 0.34, 0.48),
    cover: Color::srgb(0.30, 0.35, 0.44),
    stripes: Color::srgb(0.62, 0.95, 1.0),
    platform: Color::srgb(0.42, 0.36, 0.56),
    ramp: Color::srgb(0.52, 0.46, 0.66),
    trim: Color::srgb(0.85, 0.35, 1.0),
};

/// A hot afternoon in the desert.
const PYRAMID_LOOK: ArenaLook = ArenaLook {
    zenith: Color::srgb(0.12, 0.46, 0.80),
    horizon: Color::srgb(1.00, 0.84, 0.64),
    sun: Color::srgb(1.0, 0.88, 0.64),
    sun_toward: Vec3::new(-16.0, 20.0, -9.0),
    sun_radius: 13.0,
    sunlight: 9_200.0,
    shade: Color::srgb(1.0, 0.92, 0.84),
    shade_brightness: 870.0,
    floor: Color::srgb(0.80, 0.69, 0.51),
    wall: Color::srgb(0.68, 0.49, 0.34),
    cover: Color::srgb(0.26, 0.46, 0.47),
    stripes: Color::srgb(0.98, 0.90, 0.70),
    platform: Color::srgb(0.74, 0.57, 0.38),
    ramp: Color::srgb(0.82, 0.67, 0.47),
    trim: Color::srgb(0.30, 0.95, 0.85),
};

pub(super) const fn look(arena: ArenaId) -> &'static ArenaLook {
    match arena {
        ArenaId::Courtyard => &COURTYARD_LOOK,
        ArenaId::Bridge => &BRIDGE_LOOK,
        ArenaId::Pillars => &PILLARS_LOOK,
        ArenaId::Pyramid => &PYRAMID_LOOK,
    }
}

impl ArenaLook {
    /// How much light falls on something in the open that looks towards `normal`, as the arena's
    /// lights have it: the sun, the one opposite it and the light in the shade. For drawing things
    /// without them.
    pub(super) fn light_on(&self, normal: Vec3) -> LinearRgba {
        let from = |toward: Vec3, lux: f32| normal.dot(toward.normalize()).max(0.0) * lux / PI;
        let sun = from(self.sun_toward, self.sunlight);
        let shade = self.shade_brightness + from(self.fill_toward(), self.fill());
        let light = self.sun.to_linear() * sun + self.shade.to_linear() * shade;
        light * Exposure::default().exposure()
    }

    /// What lights the arena from all around, and shows in the paint guns' metal.
    fn surroundings(&self) -> Surroundings {
        Surroundings {
            sky: self.zenith.mix(&self.shade, SKY_SHADE),
            horizon: self.horizon.mix(&self.shade, SKY_SHADE),
            walls: self.wall,
            ground: self.floor,
            wall_height: WALLS_SEEN,
            sun_glow: self.sun,
            toward_sun: self.sun_toward,
        }
    }

    /// Which way the light opposite the sun is, and how bright (lux).
    fn fill_toward(&self) -> Vec3 {
        self.sun_toward * Vec3::new(-1.0, FILL_HEIGHT, -1.0)
    }

    fn fill(&self) -> f32 {
        self.shade_brightness * FILL
    }
}

/// Marker on the meshes of the round's arena.
#[derive(Component)]
struct ArenaMesh;

/// Draws the arena, its sky and its light. Expects the round's [`GameplayCamera`].
pub(super) struct SceneryPlugin;

impl Plugin for SceneryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TilesPlugin);
        app.add_systems(
            Update,
            build_scenery.before(SurroundingsSystems).run_if(
                in_state(PHASE)
                    .and_then(tiles_ready)
                    .and_then(not(any_with_component::<ArenaMesh>)),
            ),
        );
    }
}

/// Draw the arena once its [`ArenaId`] is known: immediately on the host, and on a joiner as soon
/// as the round entity arrives.
fn build_scenery(
    arena: Option<Single<&ArenaId>>,
    camera: Option<Single<Entity, With<GameplayCamera>>>,
    tiles: Res<Tiles>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (Some(arena), Some(camera)) = (arena, camera) else {
        return;
    };
    let look = look(**arena);
    let toward_sun = look.sun_toward.normalize();

    for (surface, shape) in arena_shapes(arena.layout()) {
        commands.spawn((
            ArenaMesh,
            Mesh3d(meshes.add(shape.build())),
            MeshMaterial3d(materials.add(surface.material(look, &tiles))),
            DespawnOnExit(PHASE),
        ));
    }
    spawn_arena_details(&mut commands, &mut meshes, &mut materials, **arena, look);

    commands.spawn((
        sunlight(
            look.sun,
            look.sunlight,
            look.sun_toward,
            shadows(SHARP_SHADOW_DISTANCE, SHADOW_DISTANCE),
        ),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(look.shade, look.fill(), look.fill_toward()),
        DespawnOnExit(PHASE),
    ));
    commands.entity(*camera).insert((
        AmbientLight {
            color: look.shade,
            brightness: look.shade_brightness,
            ..default()
        },
        look.surroundings(),
        haze(look),
    ));

    let mut sky = |mesh: Mesh, color: Color, at: Vec3| {
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: color,
                unlit: true,
                fog_enabled: false,
                ..default()
            })),
            Transform::from_translation(at),
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ));
    };
    let sky_light = LinearRgba::WHITE * SKY_BRIGHTNESS;
    sky(sky_mesh(look), sky_light.into(), Vec3::ZERO);
    sky(
        Sphere::new(look.sun_radius).mesh().uv(32, 16),
        (look.sun.to_linear() * SUN_BRIGHTNESS).into(),
        toward_sun * SUN_DISTANCE,
    );
}

/// Haze that turns everything into the horizon in the distance.
fn haze(look: &ArenaLook) -> DistanceFog {
    let color = look.horizon.to_linear() * SKY_BRIGHTNESS;
    DistanceFog {
        // Multiplying a colour also multiplies its alpha, which is how much the haze can hide.
        color: color.with_alpha(1.0).into(),
        falloff: FogFalloff::ExponentialSquared {
            density: HAZE_DENSITY,
        },
        ..default()
    }
}

/// The colour of `look`'s sky towards `direction` (of length 1).
fn sky_color(look: &ArenaLook, direction: Vec3) -> LinearRgba {
    let up = direction.y.max(0.0).powf(0.55);
    let sky = look.horizon.to_linear().mix(&look.zenith.to_linear(), up);
    // Brighter around the sun.
    let near_sun = direction.dot(look.sun_toward.normalize()).max(0.0);
    let halo = 0.30 * near_sun.powi(8) + 0.45 * near_sun.powi(90);
    sky.mix(&look.sun.to_linear(), halo)
}

/// A ball around the arena, seen from the inside. Coloured at its corners rather than by a texture,
/// so it's perfectly smooth.
fn sky_mesh(look: &ArenaLook) -> Mesh {
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for stack in 0..=SKY_STACKS {
        let (height, across) = (PI * (stack as f32 / SKY_STACKS as f32 - 0.5)).sin_cos();
        for sector in 0..=SKY_SECTORS {
            let (z, x) = (TAU * sector as f32 / SKY_SECTORS as f32).sin_cos();
            let direction = Vec3::new(x * across, height, z * across);
            positions.push(direction * SKY_DISTANCE);
            colors.push(sky_color(look, direction).to_f32_array());
        }
    }
    let row = SKY_SECTORS + 1;
    let indices = (0..SKY_STACKS)
        .flat_map(|stack| (0..SKY_SECTORS).map(move |sector| stack * row + sector))
        .flat_map(|corner| {
            let above = corner + row;
            [corner, corner + 1, above, corner + 1, above + 1, above]
        })
        .collect();
    let normals: Vec<Vec3> = positions.iter().map(|at| -at.normalize()).collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

/// What a part of the arena is covered in. All parts with the same one are drawn as one mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Surface {
    Floor,
    Wall,
    Cover,
    Stripes,
    Platform,
    Ramp,
    Trim,
}

impl Surface {
    const ALL: [Surface; 7] = [
        Surface::Floor,
        Surface::Wall,
        Surface::Cover,
        Surface::Stripes,
        Surface::Platform,
        Surface::Ramp,
        Surface::Trim,
    ];

    const fn tile(self) -> Option<Tile> {
        match self {
            Surface::Floor => Some(Tile::Floor),
            Surface::Wall => Some(Tile::Wall),
            Surface::Cover => Some(Tile::Crate),
            Surface::Stripes => Some(Tile::Stripes),
            Surface::Platform => Some(Tile::Plate),
            Surface::Ramp => Some(Tile::Chevrons),
            Surface::Trim => None,
        }
    }

    fn material(self, look: &ArenaLook, tiles: &Tiles) -> StandardMaterial {
        let (color, roughness) = match self {
            Surface::Floor => (look.floor, 0.85),
            Surface::Wall => (look.wall, 0.85),
            Surface::Cover => (look.cover, 0.75),
            Surface::Stripes => (look.stripes, 0.7),
            Surface::Platform => (look.platform, 0.65),
            Surface::Ramp => (look.ramp, 0.7),
            Surface::Trim => (look.trim, 0.5),
        };
        let (metallic, clearcoat, clearcoat_perceptual_roughness) = match self {
            Surface::Platform | Surface::Trim => (0.35, 0.25, 0.24),
            _ => (0.0, 0.0, 0.1),
        };
        StandardMaterial {
            base_color: color,
            base_color_texture: self.tile().and_then(|tile| tiles.image(tile)),
            perceptual_roughness: roughness,
            metallic,
            clearcoat,
            clearcoat_perceptual_roughness,
            emissive: if self == Surface::Trim {
                color.to_linear() * TRIM_GLOW
            } else {
                LinearRgba::BLACK
            },
            ..default()
        }
    }
}

/// Every part of `layout` with the same [`Surface`], as one shape. In world space.
fn arena_shapes(layout: &ArenaLayout) -> impl Iterator<Item = (Surface, Shape)> {
    let mut shapes = Surface::ALL.map(|surface| (surface, Shape::default()));
    let mut add = |surface: Surface, face: &[Vec3], shade: &dyn Fn(Vec3) -> f32| {
        shapes[surface as usize]
            .1
            .add_face(face, surface.tile(), shade);
    };
    for block in layout.blocks() {
        add_block(block, &mut add);
    }
    for &ramp in layout.ramps {
        add_ramp(ramp, &mut add);
    }
    shapes
        .into_iter()
        .filter(|(_, shape)| !shape.positions.is_empty())
}

/// Takes a face (its corners counter-clockwise from the front), what it's covered in, and how light
/// it is at each corner, from 0 to 1.
type AddFace<'a> = dyn FnMut(Surface, &[Vec3], &dyn Fn(Vec3) -> f32) + 'a;

/// How light a side that goes from `bottom` to `top` is at `corner`.
fn side_shade(corner: Vec3, bottom: f32, top: f32) -> f32 {
    BASE_SHADE.lerp(1.0, (corner.y - bottom) / (top - bottom))
}

fn add_block(block: Block, add: &mut AddFace) {
    let (surface, band, band_height) = match block.kind {
        BlockKind::Floor => {
            for face in block.faces() {
                add(Surface::Floor, &face, &|_| 1.0);
            }
            return;
        }
        BlockKind::Wall => (Surface::Wall, Surface::Trim, WALL_TRIM),
        BlockKind::Cover => (Surface::Cover, Surface::Stripes, COVER_STRIPES),
        BlockKind::Platform => (Surface::Platform, Surface::Trim, PLATFORM_TRIM),
    };
    // Cut the block in two, to cover the sides of the upper part in something else.
    let (bottom, cut) = (block.min.y, block.max.y - band_height);
    let lower = Block::new(block.min, block.max.with_y(cut), block.kind);
    let upper = Block::new(block.min.with_y(cut), block.max, block.kind);
    for face in lower.faces() {
        // Not where it was cut.
        if face_normal(&face).y < 0.5 {
            add(surface, &face, &|corner| side_shade(corner, bottom, cut));
        }
    }
    for face in upper.faces() {
        let up = face_normal(&face).y;
        if up > 0.5 {
            add(surface, &face, &|_| 1.0);
        } else if up > -0.5 {
            add(band, &face, &|_| 1.0);
        }
    }
}

fn add_ramp(ramp: Ramp, add: &mut AddFace) {
    for face in ramp.faces() {
        if face_normal(&face).y > 0.1 {
            add(Surface::Ramp, &face, &|_| 1.0);
        } else {
            add(Surface::Platform, &face, &|corner| {
                side_shade(corner, ramp.min.y, ramp.max.y)
            });
        }
    }
}

/// Flat faces to draw as one mesh.
#[derive(Default)]
struct Shape {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Shape {
    /// Add a flat face with `tile` on it the right way up, repeated a whole number of times, so
    /// it's never cut off at an edge.
    fn add_face(&mut self, face: &[Vec3], tile: Option<Tile>, shade: &dyn Fn(Vec3) -> f32) {
        let normal = face_normal(face);
        // The picture's right and up, on this face. On a slope, up is uphill.
        let right = Vec3::Y.cross(normal).try_normalize().unwrap_or(Vec3::X);
        let up = normal.cross(right);
        let on_face = |corner: Vec3| Vec2::new(corner.dot(right), corner.dot(up));
        let low = face.iter().copied().map(on_face).reduce(Vec2::min);
        let high = face.iter().copied().map(on_face).reduce(Vec2::max);
        let (Some(low), Some(high)) = (low, high) else {
            return;
        };
        let size = high - low;
        let repeats = tile.map_or(Vec2::ONE, |tile| {
            (size / tile.size()).round().max(Vec2::ONE)
        });

        let first = self.positions.len() as u32;
        for &corner in face {
            let at = (on_face(corner) - low) / size;
            self.positions.push(corner);
            self.normals.push(normal);
            // The top of a picture is 0.
            self.uvs.push(Vec2::new(at.x, 1.0 - at.y) * repeats);
            let light = shade(corner);
            self.colors.push([light, light, light, 1.0]);
        }
        for corner in 2..face.len() as u32 {
            self.indices
                .extend([first, first + corner - 1, first + corner]);
        }
    }

    fn build(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{SKY_BRIGHTNESS, Shape, Surface, arena_shapes, haze, look, sky_color};
    use crate::minigames::shooter3d::arena::{ArenaId, face_normal};

    /// The corners of each triangle of `shape`, as indexes.
    fn triangles(shape: &Shape) -> impl Iterator<Item = [usize; 3]> {
        shape
            .indices
            .chunks(3)
            .map(|corners| [0, 1, 2].map(|corner| corners[corner] as usize))
    }

    fn area([a, b, c]: [Vec3; 3]) -> f32 {
        (b - a).cross(c - a).length() / 2.0
    }

    #[test]
    fn what_is_drawn_is_what_is_solid() {
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            let blocks = layout.blocks().flat_map(|block| block.faces());
            let ramps = layout.ramps.iter().flat_map(|ramp| ramp.faces());
            let faces: Vec<Vec<Vec3>> = blocks.chain(ramps).collect();
            let solid: f32 = faces
                .iter()
                .flat_map(|face| (2..face.len()).map(|c| area([face[0], face[c - 1], face[c]])))
                .sum();

            let mut drawn = 0.0;
            for (surface, shape) in arena_shapes(layout) {
                for corners in triangles(&shape) {
                    let points = corners.map(|corner| shape.positions[corner]);
                    drawn += area(points);
                    let normal = shape.normals[corners[0]];
                    assert!(face_normal(&points).distance(normal) < 1e-3);
                    // On a solid face, looking the same way.
                    let middle = (points[0] + points[1] + points[2]) / 3.0;
                    assert!(
                        faces.iter().any(|face| {
                            face_normal(face).distance(normal) < 1e-3
                                && (middle - face[0]).dot(normal).abs() < 1e-3
                        }),
                        "{arena:?}'s {surface:?} at {middle} isn't on anything solid"
                    );
                }
            }
            assert!((drawn - solid).abs() < 0.1, "{arena:?}: {drawn} of {solid}");
        }
    }

    #[test]
    fn tiles_repeat_a_whole_number_of_times() {
        for arena in ArenaId::ALL {
            for (surface, shape) in arena_shapes(arena.layout()) {
                // Only slanted edges, on the sides of ramps, end part way.
                for uv in &shape.uvs {
                    assert!(
                        uv.distance(uv.round()) < 1e-3,
                        "{arena:?}'s {surface:?} ends at {uv}"
                    );
                }
            }
        }
    }

    #[test]
    fn chevrons_point_uphill() {
        for arena in ArenaId::ALL {
            for (_, shape) in
                arena_shapes(arena.layout()).filter(|(surface, _)| *surface == Surface::Ramp)
            {
                for [a, b, c] in triangles(&shape) {
                    for (from, to) in [(a, b), (b, c), (c, a)] {
                        let climb = shape.positions[to].y - shape.positions[from].y;
                        let up = shape.uvs[from].y - shape.uvs[to].y;
                        assert!(climb * up >= 0.0, "{arena:?} has one pointing down");
                    }
                }
            }
        }
    }

    #[test]
    fn the_haze_meets_the_sky_at_the_horizon() {
        for arena in ArenaId::ALL {
            let look = look(arena);
            // Away from the sun, which lights up the sky around it.
            let away = -look.sun_toward.with_y(0.0).normalize();
            let sky = sky_color(look, away).to_vec3() * SKY_BRIGHTNESS;
            let haze = haze(look).color.to_linear();
            assert!(sky.distance(haze.to_vec3()) < 1e-3);
            assert!((haze.alpha - 1.0).abs() < 1e-6);
        }
    }
}
