//! The island behind the menus: where its road, footpath and shore run, how high the ground is
//! anywhere on it, and the mesh made from those.
//!
//! Everything on the island is put at [`ground_height`], and the mesh is made from it too, so
//! nothing sinks into the ground or floats over it.
//!
//! Places are seen from above, as `x` and `z` in a [`Vec2`]. The road, the footpath and the shore
//! each go once around the middle, so an angle around it says where along them something is.

use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

/// How high the sea is. The meadow is at 0.
pub(super) const WATER_LEVEL: f32 = -0.42;
/// How far down the beach goes, under water.
const SEABED: f32 = -0.85;

const ROAD_HALF_WIDTH: f32 = 0.8;
const KERB_WIDTH: f32 = 0.16;
const KERB_HEIGHT: f32 = 0.035;
/// From the middle of the road to the outside of its kerbs.
const ROADSIDE: f32 = ROAD_HALF_WIDTH + KERB_WIDTH;
/// How far inside the road's middle the footpath's middle is.
const PATH_INSET: f32 = 1.65;
const PATH_HALF_WIDTH: f32 = 0.32;

/// Where on the road the start line is, under its arch.
pub(super) const START_LINE: f32 = -0.42;
/// Which way from the middle each headland is.
const HILL_ANGLE: f32 = -2.1;
const GOLF_ANGLE: f32 = 0.95;
pub(super) const PALM_ANGLE: f32 = 2.5;

/// How high the snowy hill is, and how far from its middle its flat top and its foot are.
const HILL_HEIGHT: f32 = 1.25;
const HILL_TOP: f32 = 2.0;
const HILL_FOOT: f32 = 3.5;

/// How high the knoll in the middle is, and how far out its flat top and its foot are.
const KNOLL_HEIGHT: f32 = 0.35;
const KNOLL_TOP: f32 = 0.95;
const KNOLL_FOOT: f32 = 1.55;

/// A round place on the island that's kept level.
#[derive(Clone, Copy)]
pub(super) struct Site {
    pub(super) middle: Vec2,
    pub(super) radius: f32,
}

/// Where the sumo wrestlers meet.
pub(super) const DOHYO: Site = Site {
    middle: Vec2::new(3.3, 0.0),
    radius: 1.45,
};
/// Where the knights meet.
pub(super) const ARENA: Site = Site {
    middle: Vec2::new(-3.15, 0.0),
    radius: 1.45,
};

/// Where the cabin and its pines are.
pub(super) fn hill() -> Site {
    Site {
        middle: Vec2::from_angle(HILL_ANGLE) * (track_radius(HILL_ANGLE) + ROADSIDE + 2.9),
        radius: HILL_TOP,
    }
}

/// The minigolf green, with the windmill next to it.
pub(super) fn golf_green() -> Site {
    Site {
        middle: Vec2::from_angle(GOLF_ANGLE) * (track_radius(GOLF_ANGLE) + ROADSIDE + 2.1),
        radius: 1.5,
    }
}

/// How far from the middle of the island the middle of the road is.
pub(super) fn track_radius(angle: f32) -> f32 {
    6.7 + 0.75 * (2.0 * angle).cos() + 0.25 * (3.0 * angle + 0.7).sin()
}

/// How far from the middle of the island the middle of the footpath is.
pub(super) fn path_radius(angle: f32) -> f32 {
    track_radius(angle) - PATH_INSET
}

/// How far from the middle of the island the outside of the road's outer kerb is.
pub(super) fn roadside_radius(angle: f32) -> f32 {
    track_radius(angle) + ROADSIDE
}

/// 1 at `angle`s near `middle`, 0 away from it, and `width` wide.
fn bulge(angle: f32, middle: f32, width: f32) -> f32 {
    let away = (angle - middle + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0;
    (-(away / width).powi(2)).exp()
}

/// How far from the middle of the island the meadow turns into beach.
pub(super) fn meadow_radius(angle: f32) -> f32 {
    let ragged = 0.16 * (5.0 * angle + 1.0).sin() + 0.11 * (11.0 * angle).cos();
    let headlands = 5.2 * bulge(angle, HILL_ANGLE, 0.50)
        + 3.6 * bulge(angle, GOLF_ANGLE, 0.46)
        + 1.5 * bulge(angle, START_LINE + 0.36, 0.42);
    roadside_radius(angle) + 1.05 + ragged + headlands
}

/// How wide the beach is, with the part of it under water.
fn beach_width(angle: f32) -> f32 {
    1.7 + 0.15 * (7.0 * angle).sin() + 1.9 * bulge(angle, PALM_ANGLE, 0.36)
}

/// How far from the middle of the island the sea starts.
pub(super) fn shore_radius(angle: f32) -> f32 {
    let share = (WATER_LEVEL / SEABED).powf(1.0 / BEACH_CURVE);
    meadow_radius(angle) + beach_width(angle) * share
}

/// How much flatter the beach is at the top than under water: 1 would be an even slope.
const BEACH_CURVE: f32 = 1.5;

/// 0 up to `from`, 1 past `to`, and a smooth curve in between.
fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let share = ((at - from) / (to - from)).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// Gentle hills and hollows from -1 to 1, about 5 metres across.
fn rolling(at: Vec2) -> f32 {
    0.6 * (1.3 * at.x + 0.7).sin() * (1.1 * at.y - 0.4).cos()
        + 0.4 * (2.3 * at.x - 1.7 * at.y + 1.3).sin()
}

/// How far `at` is from the road and the footpath, or 0 on them and between them.
fn off_road(at: Vec2) -> f32 {
    let (radius, track) = (at.length(), track_radius(at.to_angle()));
    let inside = track - PATH_INSET - PATH_HALF_WIDTH - radius;
    let outside = radius - track - ROADSIDE;
    inside.max(outside).max(0.0)
}

/// How high the ground is at `at`. Under water around the island.
pub(super) fn ground_height(at: Vec2) -> f32 {
    let (radius, angle) = (at.length(), at.to_angle());
    let from_beach = meadow_radius(angle) - radius;
    if from_beach < 0.0 {
        let share = (-from_beach / beach_width(angle)).min(1.0);
        return SEABED * share.powf(BEACH_CURVE);
    }

    let off_road = off_road(at);
    let level = [DOHYO, ARENA, golf_green()]
        .into_iter()
        .map(|site| {
            let away = at.distance(site.middle) - site.radius;
            smooth(0.0, 0.6, away)
        })
        .fold(1.0, f32::min);
    let free = smooth(0.0, 0.9, off_road) * smooth(0.0, 0.9, from_beach) * level;
    let meadow = 0.13 * (rolling(at) + 0.5).max(0.0) * free;

    let knoll = KNOLL_HEIGHT * (1.0 - smooth(KNOLL_TOP, KNOLL_FOOT, radius));
    let from_hill = at.distance(hill().middle);
    let hill = HILL_HEIGHT
        * (1.0 - smooth(HILL_TOP, HILL_FOOT, from_hill))
        * smooth(0.0, 0.7, off_road)
        * smooth(0.0, 0.5, from_beach);
    meadow.max(knoll).max(hill)
}

/// `at` on the ground.
pub(super) fn on_ground(at: Vec2) -> Vec3 {
    Vec3::new(at.x, ground_height(at), at.y)
}

/// Whether grass and flowers can grow at `at`: on the meadow, but not on anything that's on it.
pub(super) fn is_meadow(at: Vec2) -> bool {
    let from_beach = meadow_radius(at.to_angle()) - at.length();
    off_road(at) > 0.08
        && from_beach > 0.1
        && at.length() > KNOLL_FOOT
        && at.distance(hill().middle) > HILL_FOOT
        && [DOHYO, ARENA, golf_green()]
            .into_iter()
            .all(|site| at.distance(site.middle) > site.radius + 0.12)
}

/// Where something is that's on the line `radius` away from the middle at every angle, `angle`
/// around it, and which way it goes from there as the angle grows, as a unit vector.
pub(super) fn along(radius: impl Fn(f32) -> f32, angle: f32) -> (Vec2, Vec2) {
    const STEP: f32 = 0.01;
    let at = |angle: f32| Vec2::from_angle(angle) * radius(angle);
    let onward = at(angle + STEP) - at(angle - STEP);
    (at(angle), onward.normalize_or_zero())
}

const GRASS: Color = Color::srgb(0.27, 0.55, 0.27);
const DRY_GRASS: Color = Color::srgb(0.42, 0.61, 0.30);
const SNOW: Color = Color::srgb(0.90, 0.94, 1.0);
const ROCK: Color = Color::srgb(0.42, 0.38, 0.40);
const SAND: Color = Color::srgb(0.93, 0.80, 0.56);
const WET_SAND: Color = Color::srgb(0.66, 0.54, 0.38);
const DIRT: Color = Color::srgb(0.70, 0.54, 0.35);
const ASPHALT: Color = Color::srgb(0.24, 0.25, 0.30);
const PAINT: Color = Color::srgb(0.94, 0.94, 0.92);
const KERB_RED: Color = Color::srgb(0.86, 0.20, 0.18);

/// How many pieces the island is cut into around the middle.
const SECTORS: usize = 144;
/// How many of them the start line's squares go over.
const START_SECTORS: usize = 3;

/// A part of the island between two rings, which each go once around the middle.
#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Meadow,
    Path,
    Kerb,
    /// The road, and which part of it, counted from the inside.
    Road(usize),
    Beach,
}

/// How far from the middle of the road its parts end, from the inside out. The narrow one in the
/// middle is for the painted line.
const LANES: [f32; 10] = [-0.8, -0.6, -0.4, -0.2, -0.03, 0.03, 0.2, 0.4, 0.6, 0.8];
const MIDDLE_LANE: usize = 4;

/// The rings the island is made of, from the middle out: how far from the middle it is at an angle,
/// how high above the ground, and what's between it and the one before.
type Ring = (Box<dyn Fn(f32) -> f32>, f32, Ground);

fn rings() -> Vec<Ring> {
    fn ring(radius: impl Fn(f32) -> f32 + 'static, lift: f32, ground: Ground) -> Ring {
        (Box::new(radius), lift, ground)
    }
    let mut rings = vec![ring(|_| 0.0, 0.0, Ground::Meadow)];
    let inner = 10;
    for step in 1..=inner {
        let share = step as f32 / inner as f32;
        let radius = move |angle| (path_radius(angle) - PATH_HALF_WIDTH) * share;
        rings.push(ring(radius, 0.0, Ground::Meadow));
    }
    let from_track = |offset: f32| move |angle| track_radius(angle) + offset;
    let kerb = |from: f32, to: f32| {
        let bevel = 0.03;
        [
            ring(from_track(from + bevel), KERB_HEIGHT, Ground::Kerb),
            ring(from_track(to - bevel), KERB_HEIGHT, Ground::Kerb),
            ring(from_track(to), 0.0, Ground::Kerb),
        ]
    };
    rings.push(ring(
        from_track(PATH_HALF_WIDTH - PATH_INSET),
        0.0,
        Ground::Path,
    ));
    rings.push(ring(from_track(-ROADSIDE), 0.0, Ground::Meadow));
    rings.extend(kerb(-ROADSIDE, -ROAD_HALF_WIDTH));
    for (lane, offset) in LANES.into_iter().skip(1).enumerate() {
        rings.push(ring(from_track(offset), 0.0, Ground::Road(lane)));
    }
    rings.extend(kerb(ROAD_HALF_WIDTH, ROADSIDE));
    let outer = 12;
    for step in 1..=outer {
        let share = step as f32 / outer as f32;
        let radius = move |angle: f32| roadside_radius(angle).lerp(meadow_radius(angle), share);
        rings.push(ring(radius, 0.0, Ground::Meadow));
    }
    let beach = 9;
    for step in 1..=beach {
        let share = step as f32 / beach as f32;
        let radius = move |angle| meadow_radius(angle) + beach_width(angle) * share;
        rings.push(ring(radius, 0.0, Ground::Beach));
    }
    rings
}

/// Triangles with a colour each, and flat shading.
#[derive(Default)]
struct Facets {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    colors: Vec<[f32; 4]>,
}

impl Facets {
    /// `color` says what colour something is at a place that faces a way. It's asked for each corner
    /// if it's `blended`, and once for the whole triangle if not.
    fn add(&mut self, corners: [Vec3; 3], blended: bool, color: impl Fn(Vec3, Vec3) -> LinearRgba) {
        let [a, b, c] = corners;
        let normal = (b - a).cross(c - a);
        // Two corners are the same, in the middle of the island.
        if normal.length_squared() < 1e-12 {
            return;
        }
        let normal = normal.normalize();
        let middle = (a + b + c) / 3.0;
        let colors = corners.map(|corner| {
            let at = if blended { corner } else { middle };
            color(at, normal).to_f32_array()
        });
        self.positions.extend(corners);
        self.normals.extend([normal; 3]);
        self.colors.extend(colors);
    }

    fn build(self) -> Mesh {
        let corners = self.positions.len() as u32;
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32((0..corners).collect()))
    }
}

/// The colour of `ground` in the `sector`th piece around the middle, at `at`, where it faces
/// `normal`. `shade`, from 0 to 1, is different for every triangle.
fn color(ground: Ground, sector: usize, at: Vec3, normal: Vec3, shade: f32) -> LinearRgba {
    let place = at.xz();
    let linear = |color: Color| color.to_linear();
    let (color, uneven) = match ground {
        Ground::Meadow if at.y > 0.62 + 0.2 * (shade - 0.5) && normal.y > 0.8 => {
            (linear(SNOW), 0.04)
        }
        Ground::Meadow if normal.y < 0.86 && place.distance(hill().middle) < HILL_FOOT + 0.5 => {
            (linear(ROCK), 0.14)
        }
        Ground::Meadow => {
            let dry = (0.5 + 0.5 * rolling(place * 0.8 + Vec2::splat(3.0))) * 0.7;
            (linear(GRASS).mix(&linear(DRY_GRASS), dry), 0.12)
        }
        Ground::Path => (linear(DIRT), 0.10),
        Ground::Kerb if (sector / 2).is_multiple_of(2) => (linear(KERB_RED), 0.0),
        Ground::Kerb => (linear(PAINT), 0.0),
        Ground::Road(lane) => {
            let start = (START_LINE.rem_euclid(TAU) / TAU * SECTORS as f32) as usize;
            let from_start = sector.wrapping_sub(start - START_SECTORS / 2);
            let square = lane - usize::from(lane > MIDDLE_LANE);
            let painted = if from_start < START_SECTORS {
                (square + from_start).is_multiple_of(2)
            } else {
                lane == MIDDLE_LANE && sector % 6 < 3
            };
            if painted {
                (linear(PAINT), 0.0)
            } else {
                (linear(ASPHALT), 0.05)
            }
        }
        Ground::Beach => {
            let dry = smooth(WATER_LEVEL, WATER_LEVEL + 0.2, at.y);
            (linear(WET_SAND).mix(&linear(SAND), dry), 0.04)
        }
    };
    (color * (1.0 + uneven * (shade - 0.5) * 2.0)).with_alpha(1.0)
}

/// The ground, from the middle of the island to the bottom of the sea around it.
pub(super) fn island_mesh() -> Mesh {
    let mut rng = StdRng::seed_from_u64(7);
    let rings: Vec<(Vec<Vec3>, Ground)> = rings()
        .into_iter()
        .map(|(radius, lift, ground)| {
            let corners = (0..SECTORS)
                .map(|sector| {
                    let angle = sector as f32 / SECTORS as f32 * TAU;
                    on_ground(Vec2::from_angle(angle) * radius(angle)) + Vec3::Y * lift
                })
                .collect();
            (corners, ground)
        })
        .collect();
    let mut facets = Facets::default();
    for pair in rings.windows(2) {
        let ((inner, _), (outer, ground)) = (&pair[0], &pair[1]);
        for sector in 0..SECTORS {
            let next = (sector + 1) % SECTORS;
            let (a, b) = (inner[sector], inner[next]);
            let (c, d) = (outer[sector], outer[next]);
            for corners in [[a, b, c], [b, d, c]] {
                let shade = rng.random_range(0.0..1.0);
                // The wet sand would have a jagged edge otherwise.
                let blended = *ground == Ground::Beach;
                facets.add(corners, blended, |at, normal| {
                    color(*ground, sector, at, normal, shade)
                });
            }
        }
    }
    facets.build()
}

/// A band of see-through colour lying on the sea along the shore. `across` is how far out from
/// where the sea starts each of its rings is, and how solid it is there.
pub(super) fn shore_band(color: Color, across: &[(f32, f32)]) -> Mesh {
    let corners = across.iter().flat_map(|&(out, alpha)| {
        (0..=SECTORS).map(move |sector| {
            let angle = sector as f32 / SECTORS as f32 * TAU;
            // Uneven, so that it looks washed up instead of drawn.
            let uneven = 1.0 + 0.35 * (9.0 * angle).sin() * (4.0 * angle + 1.0).cos();
            let place = Vec2::from_angle(angle) * (shore_radius(angle) + out * uneven);
            (Vec3::new(place.x, 0.0, place.y), alpha)
        })
    });
    let (positions, colors): (Vec<Vec3>, Vec<[f32; 4]>) = corners
        .map(|(at, alpha)| (at, color.to_linear().with_alpha(alpha).to_f32_array()))
        .unzip();
    let row = SECTORS as u32 + 1;
    let indices = (0..across.len() as u32 - 1)
        .flat_map(|ring| (0..row - 1).map(move |sector| ring * row + sector))
        .flat_map(|corner| {
            let out = corner + row;
            [corner, corner + 1, out, corner + 1, out + 1, out]
        })
        .collect();
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}
