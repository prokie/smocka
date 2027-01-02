//! The keep as it's seen: walls laid stone by stone over [`BLOCKS`](crate::fortress::BLOCKS), the
//! frozen falls it's built into, the cliffs, and the lake. The gate and the Great Bell move.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::world_serialization::{WorldAssetRoot, WorldInstanceReady};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::flames::Fire;
use crate::PHASE;
use crate::body::Hero;
use crate::fortress::{
    BELL, GATE_HALF_WIDTH, GATE_HEIGHT, HALF_X, HALF_Z, HEARTFIRE, LADDERS, PARAPET_BACK,
    PARAPET_TOP, RAMPS, RampDirection, TERRACE_TOP, WALL_BACK, WALL_FRONT, WALL_TOP,
};
use crate::happenings::{Happened, Happening};
use crate::round::Siege;
use smocka_shared::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use smocka_shared::minigames::wind_sway::{WindSway, WindSwayTarget};
use smocka_shared::players::player_color;

const MORTAR: Color = Color::srgb(0.30, 0.33, 0.40);
/// Stones, from the most common on.
const STONES: [Color; 5] = [
    Color::srgb(0.62, 0.64, 0.69),
    Color::srgb(0.56, 0.59, 0.66),
    Color::srgb(0.67, 0.68, 0.71),
    Color::srgb(0.49, 0.52, 0.60),
    Color::srgb(0.58, 0.64, 0.74),
];
const SNOW: Color = Color::srgb(0.88, 0.93, 1.0);
const PACKED_SNOW: Color = Color::srgb(0.70, 0.77, 0.88);
const ROCK: Color = Color::srgb(0.30, 0.34, 0.43);
const BLUE_ICE: Color = Color::srgb(0.38, 0.62, 0.84);
const TIMBER: Color = Color::srgb(0.50, 0.33, 0.19);
const IRON: Color = Color::srgb(0.20, 0.22, 0.27);
/// How high the first tier of the falls reaches, and how high the second is over it.
const FALLS_TOP: f32 = TERRACE_TOP + 24.0;
/// Where the upper tier of the falls comes down.
const UPPER_FALLS: f32 = 55.0;

const HALL: &str = "minigames/icefall/hall.glb";
const TOWER: &str = "minigames/icefall/tower.glb";
const FALLS: &str = "minigames/icefall/ice_curtain.glb";
const MERLON: &str = "minigames/icefall/merlon.glb";
const BEACON: &str = "minigames/icefall/beacon.glb";
const PINE: &str = "minigames/icefall/snow_pine.glb";
const HEARTFIRE_BOWL: &str = "minigames/icefall/heartfire.glb";
const GREAT_BELL: &str = "minigames/icefall/great_bell.glb";
const GATE_DOOR: &str = "minigames/icefall/gate_door.glb";
const BANNER: &str = "minigames/icefall/banner.glb";

/// Where beacons stand (their foot), and whether each lights up what's around it.
const BEACONS: [(Vec3, bool); 12] = [
    // On both sides of the gate, inside and out.
    (Vec3::new(-4.5, 0.0, -2.7), true),
    (Vec3::new(4.5, 0.0, -2.7), true),
    (Vec3::new(-4.5, 0.0, 2.7), false),
    (Vec3::new(4.5, 0.0, 2.7), false),
    // Along the wall.
    (Vec3::new(-8.0, WALL_TOP, 1.6), true),
    (Vec3::new(8.0, WALL_TOP, 1.6), true),
    (Vec3::new(-18.5, WALL_TOP, 1.6), true),
    (Vec3::new(18.5, WALL_TOP, 1.6), true),
    // At the foot of the ramps, and at the top of the stairs.
    (Vec3::new(-10.4, 0.0, 10.4), true),
    (Vec3::new(10.4, 0.0, 10.4), true),
    (Vec3::new(-4.2, TERRACE_TOP, 20.6), true),
    (Vec3::new(4.2, TERRACE_TOP, 20.6), true),
];

/// Where banners hang, and which way they look: down on the courtyard from the terrace and from
/// the inside of the wall.
const BANNERS: [(Vec3, f32); 8] = [
    (Vec3::new(-7.0, 4.7, WALL_BACK), 0.0),
    (Vec3::new(7.0, 4.7, WALL_BACK), 0.0),
    (Vec3::new(-18.0, 4.7, WALL_BACK), 0.0),
    (Vec3::new(18.0, 4.7, WALL_BACK), 0.0),
    (Vec3::new(-7.4, 11.2, 31.7), PI),
    (Vec3::new(7.4, 11.2, 31.7), PI),
    (Vec3::new(-2.4, 11.6, 31.7), PI),
    (Vec3::new(2.4, 11.6, 31.7), PI),
];

/// One of the gate's doors, and how it's hung.
#[derive(Component)]
struct Door {
    /// -1 for the left one seen from the courtyard's middle towards the lake, 1 for the right one.
    side: f32,
    /// From 0 (shut) to 1 (torn open).
    open: f32,
    /// How much it still shakes from the last blow.
    jolt: f32,
}

#[derive(Component)]
struct GreatBell;

/// The part of the Great Bell that swings, and how long ago it was rung, in seconds.
#[derive(Component)]
struct Swinging(f32);

/// The light that comes on over the Great Bell when it can be rung.
#[derive(Component)]
struct BellGlow;

#[derive(Component)]
struct HangingBanner;

pub(super) struct KeepPlugin;

impl Plugin for KeepPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), (build_keep, furnish_keep));
        app.add_observer(find_the_bell);
        app.add_observer(shake_and_swing);
        app.add_systems(
            Update,
            (hang_banners, move_doors, swing_bell, glow_over_bell)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// Turns something that looks towards `+Z` so that it looks `out`.
fn facing(out: Vec3) -> Quat {
    Quat::from_mat3(&Mat3::from_cols(Vec3::Y.cross(out), Vec3::Y, out))
}

/// Which stone comes next.
fn stone(rng: &mut StdRng) -> LinearRgba {
    let pick = rng.random_range(0.0_f32..1.0).powi(2) * STONES.len() as f32;
    let shade = rng.random_range(0.86..1.08);
    (STONES[(pick as usize).min(STONES.len() - 1)].to_linear() * shade).with_alpha(1.0)
}

/// Lay a face of a wall: courses of stones, some of which stand out a little. `low` is its lower
/// corner on the left seen from the front, and `out` where the front looks.
fn lay_stones(model: &mut Model, rng: &mut StdRng, low: Vec3, out: Vec3, size: Vec2) {
    const COURSE: f32 = 0.52;
    let across = Vec3::Y.cross(out);
    let courses = (size.y / COURSE).round().max(1.0);
    let height = size.y / courses;
    for course in 0..courses as u32 {
        let mut at = 0.0;
        // Staggered, as every other course starts with half a stone.
        let mut width = if course % 2 == 0 { 0.55 } else { 1.05 };
        while at < size.x - 0.01 {
            // No slivers at the end.
            let left = size.x - at;
            if left - width < 0.35 {
                width = left;
            }
            let proud = rng.random_range(0.0_f32..1.0).powi(2) * 0.075;
            let depth = 0.24;
            let middle = low
                + across * (at + width / 2.0)
                + Vec3::Y * (course as f32 + 0.5) * height
                + out * (proud - depth / 2.0);
            // Rime creeps up from the ground.
            let rime = (0.5 - course as f32 * 0.16).max(0.0) * rng.random_range(0.2..1.0);
            let color = stone(rng).mix(&PACKED_SNOW.to_linear(), rime);
            model.add(
                Cuboid::new(width - 0.035, height - 0.035, depth),
                color,
                Transform::from_translation(middle).with_rotation(facing(out)),
            );
            at += width;
            width = rng.random_range(0.75..1.5);
        }
    }
}

/// Pave a level stretch from `low` to `high` (`x` and `z`), its top at height `top`. Some flagstones
/// are left under the snow.
fn pave(model: &mut Model, rng: &mut StdRng, low: Vec2, high: Vec2, top: f32, snowed: f32) {
    const FLAG: f32 = 1.35;
    let size = high - low;
    let count = (size / FLAG).round().max(Vec2::ONE);
    let flag = size / count;
    for row in 0..count.y as u32 {
        for col in 0..count.x as u32 {
            if rng.random_range(0.0..1.0) < snowed {
                continue;
            }
            let at = low + flag * (Vec2::new(col as f32, row as f32) + 0.5);
            let lift = rng.random_range(-0.012..0.012);
            let color = stone(rng).mix(&PACKED_SNOW.to_linear(), rng.random_range(0.0..0.35));
            model.add(
                Cuboid::new(flag.x - 0.05, 0.10, flag.y - 0.05),
                color,
                Transform::from_xyz(at.x, top - 0.045 + lift, at.y),
            );
        }
    }
}

/// A drift of snow lying at `at`, `radius` wide and `height` high.
fn drift(model: &mut Model, rng: &mut StdRng, at: Vec3, radius: Vec2, height: f32) {
    const SIDES: usize = 11;
    let outline: Vec<Vec3> = (0..SIDES)
        .map(|side| {
            let way = Vec2::from_angle(side as f32 / SIDES as f32 * TAU);
            let out = way * radius * rng.random_range(0.72..1.12);
            Vec3::new(out.x, 0.0, out.y)
        })
        .collect();
    let mut positions = vec![Vec3::Y * height];
    positions.extend(
        outline
            .iter()
            .map(|out| *out * 0.55 + Vec3::Y * height * 0.72),
    );
    positions.extend(&outline);
    let ring = |first: usize, side: usize| (first + side % SIDES) as u32;
    let mut indices = Vec::new();
    for side in 0..SIDES {
        let (inner, next) = (ring(1, side), ring(1, side + 1));
        let (outer, after) = (ring(1 + SIDES, side), ring(1 + SIDES, side + 1));
        indices.extend([0, next, inner, inner, next, outer, next, after, outer]);
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U32(indices));
    mesh.compute_smooth_normals();
    model.add(mesh, SNOW, Transform::from_translation(at));
}

/// Everything laid out of stone.
fn masonry() -> Model {
    let mut rng = StdRng::seed_from_u64(0x57_0E);
    let mut model = Model::default();
    let mut core = |min: Vec3, max: Vec3| {
        model.add(
            Cuboid::from_size(max - min),
            MORTAR,
            Transform::from_translation((min + max) / 2.0),
        );
    };
    // What the stones are set in: a little behind their faces.
    let inset = 0.05;
    for side in [-1.0_f32, 1.0] {
        let (near, far) = (side * (GATE_HALF_WIDTH + inset), side * (HALF_X + 1.0));
        core(
            Vec3::new(near.min(far), 0.0, WALL_FRONT + inset),
            Vec3::new(near.max(far), WALL_TOP - inset, WALL_BACK - inset),
        );
    }
    core(
        Vec3::new(
            -GATE_HALF_WIDTH - 0.1,
            GATE_HEIGHT + inset,
            WALL_FRONT + inset,
        ),
        Vec3::new(GATE_HALF_WIDTH + 0.1, WALL_TOP - inset, WALL_BACK - inset),
    );
    core(
        Vec3::new(-HALF_X - 1.0, 0.0, 20.0 + inset),
        Vec3::new(HALF_X + 1.0, TERRACE_TOP - inset, HALF_Z + 4.0),
    );
    // The parapet between the merlons.
    core(
        Vec3::new(-HALF_X, WALL_TOP - inset, WALL_FRONT + 0.04),
        Vec3::new(HALF_X, WALL_TOP + 0.36, WALL_FRONT + 0.38),
    );

    let wing = HALF_X - GATE_HALF_WIDTH;
    for x in [-HALF_X, GATE_HALF_WIDTH] {
        // Seen from the lake, left is towards +X.
        let front = Vec3::new(x + wing, 0.0, WALL_FRONT);
        lay_stones(
            &mut model,
            &mut rng,
            front,
            Vec3::NEG_Z,
            Vec2::new(wing, WALL_TOP),
        );
        let back = Vec3::new(x, 0.0, WALL_BACK);
        lay_stones(
            &mut model,
            &mut rng,
            back,
            Vec3::Z,
            Vec2::new(wing, WALL_TOP),
        );
    }
    let over_gate = Vec2::new(GATE_HALF_WIDTH * 2.0, WALL_TOP - GATE_HEIGHT);
    let above = |x: f32, z: f32| Vec3::new(x, GATE_HEIGHT, z);
    lay_stones(
        &mut model,
        &mut rng,
        above(GATE_HALF_WIDTH, WALL_FRONT),
        Vec3::NEG_Z,
        over_gate,
    );
    lay_stones(
        &mut model,
        &mut rng,
        above(-GATE_HALF_WIDTH, WALL_BACK),
        Vec3::Z,
        over_gate,
    );
    // Inside the gateway.
    let depth = Vec2::new(WALL_BACK - WALL_FRONT, GATE_HEIGHT);
    let left = Vec3::new(-GATE_HALF_WIDTH, 0.0, WALL_BACK);
    lay_stones(&mut model, &mut rng, left, Vec3::X, depth);
    let right = Vec3::new(GATE_HALF_WIDTH, 0.0, WALL_FRONT);
    lay_stones(&mut model, &mut rng, right, Vec3::NEG_X, depth);
    // The parapet, seen from both sides.
    let low = Vec2::new(HALF_X * 2.0, 0.40);
    let outside = Vec3::new(HALF_X, WALL_TOP, WALL_FRONT);
    lay_stones(&mut model, &mut rng, outside, Vec3::NEG_Z, low);
    let inside = Vec3::new(-HALF_X, WALL_TOP, WALL_FRONT + 0.4);
    lay_stones(&mut model, &mut rng, inside, Vec3::Z, low);
    // The terrace's front, on both sides of the stairs.
    let beside = HALF_X - 3.5;
    for x in [-3.5, HALF_X] {
        let at = Vec3::new(x, 0.0, 20.0);
        lay_stones(
            &mut model,
            &mut rng,
            at,
            Vec3::NEG_Z,
            Vec2::new(beside, TERRACE_TOP),
        );
    }

    // An arch of larger stones around the gateway, with a keystone.
    for z in [WALL_FRONT - 0.10, WALL_BACK + 0.10] {
        for side in [-1.0, 1.0] {
            for i in 0..5 {
                let wide = if i % 2 == 0 { 0.95 } else { 0.70 };
                let x = side * (GATE_HALF_WIDTH + wide / 2.0 - 0.02);
                let place = Transform::from_xyz(x, 0.42 + 0.80 * i as f32, z);
                model.add(Cuboid::new(wide, 0.76, 0.34), STONES[3], place);
            }
        }
        for i in -3..=3 {
            let tall = if i == 0 { 1.05 } else { 0.78 };
            let place = Transform::from_xyz(i as f32 * 0.95, GATE_HEIGHT + 0.02 + tall / 2.0, z);
            model.add(
                Cuboid::new(0.90, tall, 0.34),
                STONES[if i == 0 { 2 } else { 3 }],
                place,
            );
        }
    }

    // Steps up every ramp, each standing on the ground.
    for ramp in RAMPS {
        let size = ramp.max - ramp.min;
        let steps = (size.y / 0.25).round();
        let tread = size.z / steps;
        for step in 0..steps as u32 {
            let top = size.y * (step as f32 + 1.0) / steps;
            let along = (step as f32 + 0.5) * tread;
            let z = match ramp.rise {
                RampDirection::NegZ => ramp.max.z - along,
                _ => ramp.min.z + along,
            };
            let color = stone(&mut rng).mix(&PACKED_SNOW.to_linear(), 0.25);
            model.add(
                Cuboid::new(size.x, top, tread + 0.015),
                color,
                Transform::from_xyz(ramp.min.x + size.x / 2.0, top / 2.0 - 0.02, z),
            );
        }
    }

    let (left, right) = (-HALF_X, HALF_X);
    let at = Vec2::new;
    let walkway = (at(left, WALL_FRONT + 0.4), at(right, WALL_BACK));
    pave(&mut model, &mut rng, walkway.0, walkway.1, WALL_TOP, 0.06);
    pave(
        &mut model,
        &mut rng,
        at(left, WALL_BACK),
        at(right, 20.0),
        0.0,
        0.30,
    );
    pave(
        &mut model,
        &mut rng,
        at(-3.0, WALL_FRONT),
        at(3.0, WALL_BACK),
        0.0,
        0.05,
    );
    pave(
        &mut model,
        &mut rng,
        at(left, 20.0),
        at(right, HALF_Z),
        TERRACE_TOP,
        0.16,
    );
    model
}

/// The ladders on the outside of the wall: each hooked over the parapet, and wide enough to fill
/// the gap between two merlons.
fn ladders() -> Model {
    const HALF_WIDTH: f32 = 0.34;
    const RUNG_GAP: f32 = 0.36;
    let mut rng = StdRng::seed_from_u64(0x1ADD);
    let mut model = Model::default();
    let timber = |rng: &mut StdRng| TIMBER.to_linear() * rng.random_range(0.80..1.15);
    for ladder in LADDERS {
        // Clear of the stones that stand out.
        let at = |x: f32, y: f32, out: f32| ladder + Vec3::new(x, y, -0.15 - out);
        for side in [-HALF_WIDTH, HALF_WIDTH] {
            let height = PARAPET_TOP + 0.30;
            model.add(
                Cuboid::new(0.10, height, 0.09),
                timber(&mut rng),
                Transform::from_translation(at(side, height / 2.0, 0.0)),
            );
            // Over the parapet, and down behind it.
            let over = PARAPET_BACK - WALL_FRONT + 0.22;
            model.add(
                Cuboid::new(0.07, 0.05, over),
                IRON,
                Transform::from_translation(at(side, PARAPET_TOP + 0.05, -over / 2.0)),
            );
            model.add(
                Cuboid::new(0.07, 0.30, 0.05),
                IRON,
                Transform::from_translation(at(side, PARAPET_TOP - 0.08, -over)),
            );
        }
        let rungs = (PARAPET_TOP / RUNG_GAP) as u32;
        for rung in 1..=rungs {
            let y = rung as f32 * RUNG_GAP;
            let tilt = rng.random_range(-0.02..0.02);
            model.add_stick(
                at(-HALF_WIDTH - 0.07, y - tilt, 0.02),
                at(HALF_WIDTH + 0.07, y + tilt, 0.02),
                0.034,
                timber(&mut rng),
            );
            // Trodden snow lies on most of them.
            if rng.random_range(0.0..1.0) < 0.7 {
                let wide = rng.random_range(0.16..0.5);
                let x = rng.random_range(-0.1..0.1);
                model.add(
                    Cuboid::new(wide, 0.03, 0.06),
                    SNOW,
                    Transform::from_translation(at(x, y + 0.04, 0.02)),
                );
            }
        }
    }
    model
}

/// Snow that lies about in the keep, out on the lake, and on top of the falls.
fn snow() -> Model {
    let mut rng = StdRng::seed_from_u64(0x5_0FF);
    let mut model = Model::default();
    let mut slab = |min: Vec3, max: Vec3, color: Color| {
        model.add(
            Cuboid::from_size(max - min),
            color,
            Transform::from_translation((min + max) / 2.0),
        );
    };
    // Trodden into the courtyard and the terrace, under the flagstones.
    slab(
        Vec3::new(-HALF_X - 1.0, -0.3, WALL_FRONT - 0.3),
        Vec3::new(HALF_X + 1.0, -0.018, 20.2),
        PACKED_SNOW,
    );
    slab(
        Vec3::new(-HALF_X - 1.0, TERRACE_TOP - 0.2, 20.12),
        Vec3::new(HALF_X + 1.0, TERRACE_TOP - 0.018, HALF_Z + 4.0),
        PACKED_SNOW,
    );
    slab(
        Vec3::new(-HALF_X, WALL_TOP - 0.2, WALL_FRONT + 0.2),
        Vec3::new(HALF_X, WALL_TOP - 0.018, WALL_BACK - 0.1),
        PACKED_SNOW,
    );
    // Between the terrace and the falls, and the levels they come down from.
    slab(
        Vec3::new(-30.0, TERRACE_TOP - 1.0, 31.4),
        Vec3::new(30.0, TERRACE_TOP - 0.05, 43.0),
        SNOW,
    );
    slab(
        Vec3::new(-60.0, FALLS_TOP - 3.0, falls_at(0.0) + 1.2),
        Vec3::new(60.0, FALLS_TOP, UPPER_FALLS + 2.0),
        SNOW,
    );
    slab(
        Vec3::new(-41.0, FALLS_TOP + 20.0, UPPER_FALLS + 0.6),
        Vec3::new(41.0, FALLS_TOP + 24.0, UPPER_FALLS + 24.0),
        SNOW,
    );
    for tier in 0..2 {
        for i in -14..=14 {
            let x = i as f32 * 2.6;
            let y = FALLS_TOP + 24.0 * tier as f32;
            let z = if tier == 0 { falls_at(x) } else { UPPER_FALLS };
            let at = Vec3::new(x, y - 0.4, z + rng.random_range(-0.3..0.9));
            let size = Vec2::new(rng.random_range(1.8..2.8), rng.random_range(1.2..2.0));
            let height = rng.random_range(0.7..1.5);
            drift(&mut model, &mut rng, at, size, height);
        }
    }
    // Swept against the walls, where nobody walks through it.
    let mut along = |from: Vec3, to: Vec3, count: u32, wide: f32, height: f32, rng: &mut StdRng| {
        for _ in 0..count {
            let at = from.lerp(to, rng.random_range(0.0..1.0));
            let size = Vec2::new(rng.random_range(0.7..1.5), rng.random_range(0.6..1.2)) * wide;
            let height = height * rng.random_range(0.5..1.0);
            drift(&mut model, rng, at, size, height);
        }
    };
    for side in [-1.0, 1.0] {
        let x = side * (HALF_X - 0.2);
        along(
            Vec3::new(x, 0.0, 3.0),
            Vec3::new(x, 0.0, 19.0),
            9,
            1.2,
            0.55,
            &mut rng,
        );
        along(
            Vec3::new(x, 0.0, -3.0),
            Vec3::new(x, 0.0, -31.0),
            14,
            1.5,
            0.7,
            &mut rng,
        );
        let foot = |x: f32, y: f32, z: f32| Vec3::new(side * x, y, z);
        along(
            foot(5.5, 0.0, 19.9),
            foot(21.0, 0.0, 19.9),
            9,
            1.0,
            0.42,
            &mut rng,
        );
        along(
            foot(6.0, 0.0, -2.2),
            foot(21.0, 0.0, -2.2),
            9,
            1.1,
            0.42,
            &mut rng,
        );
        along(
            foot(16.5, 0.0, 2.3),
            foot(21.5, 0.0, 2.3),
            4,
            1.0,
            0.42,
            &mut rng,
        );
        let terrace = TERRACE_TOP;
        along(
            foot(12.0, terrace, 31.6),
            foot(21.5, terrace, 31.6),
            7,
            1.5,
            0.8,
            &mut rng,
        );
    }
    // Blown over the lake in thin sheets.
    for i in 0..90 {
        let near = i < 46;
        let at = Vec3::new(
            rng.random_range(if near { -21.0..21.0 } else { -90.0..90.0 }),
            0.0,
            if near {
                rng.random_range(-31.0..-3.5)
            } else {
                rng.random_range(-150.0..-34.0)
            },
        );
        let wide = rng.random_range(0.8..2.6) * if near { 1.0 } else { 3.2 };
        let size = Vec2::new(wide * rng.random_range(1.2..2.4), wide);
        let height = rng.random_range(0.02..0.05);
        drift(&mut model, &mut rng, at, size, height);
    }
    model
}

/// How high the cliffs are beside `z`.
fn cliff_height(z: f32) -> f32 {
    let toward_falls = ((z - 8.0) / 20.0).clamp(0.0, 1.0);
    let rise = toward_falls * toward_falls * (3.0 - 2.0 * toward_falls);
    // Low beside the wall, for its towers to stand out.
    let ridge = 11.5 + 2.4 * (z * 0.21).sin() + 1.5 * (z * 0.47 + 1.0).cos();
    let gap = 1.0 - 0.45 * (-(z * z) / 60.0).exp();
    (ridge * gap).lerp(FALLS_TOP + 2.0, rise)
}

/// Where the lower tier of the falls comes down at `x`: in a wide bay around the hall.
fn falls_at(x: f32) -> f32 {
    40.4 - 5.0 * (x / 26.0).powi(4).min(1.0)
}

/// Rock on `side` of the upper tier of the falls, reaching out around the keep.
fn shoulder(side: f32) -> Model {
    let mut rng = StdRng::seed_from_u64(if side < 0.0 { 0x5100 } else { 0x5101 });
    const ROWS: usize = 6;
    const COLUMNS: usize = 16;
    let grid: Vec<Vec<Vec3>> = (0..=COLUMNS)
        .map(|i| {
            let t = i as f32 / COLUMNS as f32;
            // From behind the last of the ice, out and forward.
            let foot = Vec2::new(33.0, UPPER_FALLS + 3.0).lerp(Vec2::new(92.0, 14.0), t);
            let away = Vec2::new(0.55, 0.84);
            let height = 27.0 - 13.0 * t + 4.5 * (t * 13.0).sin() + rng.random_range(-1.5..1.5);
            let mut column: Vec<Vec3> = (0..=ROWS)
                .map(|row| {
                    let up = row as f32 / ROWS as f32;
                    let ledge = if row % 2 == 0 { 0.0 } else { 1.4 };
                    let back = up * height * 0.32 + ledge + rng.random_range(0.0..3.0);
                    let at = foot + away * back;
                    let y = FALLS_TOP - 5.0 + up * (height + 5.0);
                    Vec3::new(side * at.x, y, at.y)
                })
                .collect();
            let top = column[ROWS];
            let out = Vec3::new(side * away.x, 0.0, away.y);
            column.push(top + out * 14.0 + Vec3::Y * rng.random_range(2.0..6.0));
            column.push(top + out * 60.0 + Vec3::Y * rng.random_range(-6.0..6.0));
            column
        })
        .collect();
    // They look at the keep, and up.
    let turned_away = |at: Vec3, normal: Vec3| normal.dot(Vec3::new(0.0, 90.0, 0.0) - at) < 0.0;
    rock_face(&grid, side, turned_away, &mut rng)
}

/// The cliffs on `side` of the keep and the lake, which they open out from.
fn cliffs(side: f32) -> Model {
    let mut rng = StdRng::seed_from_u64(if side < 0.0 { 0xC11F } else { 0xC11E });
    const ROWS: usize = 7;
    let columns: Vec<f32> = (0..=64).map(|i| 38.0 - 2.4 * i as f32).collect();
    let grid: Vec<Vec<Vec3>> = columns
        .iter()
        .map(|&z| {
            let height = cliff_height(z);
            let flare = ((-z - 33.0) / 60.0).max(0.0).powf(1.3) * 46.0;
            let mut column: Vec<Vec3> = (0..=ROWS)
                .map(|row| {
                    let up = row as f32 / ROWS as f32;
                    let ledge = if row % 2 == 0 { 0.0 } else { 0.55 };
                    let rough = if row == 0 { 0.3 } else { 1.7 };
                    let back = 0.25
                        + up * height * 0.17
                        + ledge
                        + rng.random_range(0.0..1.0) * rough
                        + flare;
                    Vec3::new(
                        side * (HALF_X + back),
                        up * height + if row == 0 { -0.4 } else { 0.0 },
                        z + rng.random_range(-0.8..0.8),
                    )
                })
                .collect();
            // Level on top, and away.
            let top = column[ROWS];
            column.push(top + Vec3::new(side * 9.0, rng.random_range(0.0..1.6), 0.0));
            column.push(top + Vec3::new(side * 46.0, rng.random_range(2.0..9.0), 0.0));
            column
        })
        .collect();
    // They look at the keep, and up.
    let turned_away = |_, normal: Vec3| normal.x * side > 0.35 || normal.y < -0.6;
    rock_face(&grid, side, turned_away, &mut rng)
}

/// Jagged rock through all the corners in `grid`, with ice in it, and snow where that would lie.
/// Triangles that are `turned_away` with their first corner and their normal are turned around.
fn rock_face(
    grid: &[Vec<Vec3>],
    side: f32,
    turned_away: impl Fn(Vec3, Vec3) -> bool,
    rng: &mut StdRng,
) -> Model {
    let mut model = Model::default();
    for (first, second) in grid.iter().zip(&grid[1..]) {
        for row in 0..first.len() - 1 {
            let quad = [first[row], second[row], second[row + 1], first[row + 1]];
            for corners in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                let [a, mut b, mut c] = corners;
                let mut normal = (b - a).cross(c - a).normalize_or_zero();
                if turned_away(a, normal) {
                    (b, c) = (c, b);
                    normal = -normal;
                }
                let icy = (0.5 + 0.5 * (a.z * 0.33 + side).sin()).powi(3);
                let face = ROCK.to_linear().mix(&BLUE_ICE.to_linear(), icy * 0.55)
                    * rng.random_range(0.78..1.15);
                let lies = ((normal.y - 0.28) / 0.22).clamp(0.0, 1.0);
                let color = face.mix(&SNOW.to_linear(), lies).with_alpha(1.0);
                let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all())
                    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![a, b, c])
                    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![normal; 3])
                    .with_inserted_indices(Indices::U32(vec![0, 1, 2]));
                model.add(mesh, color, Transform::IDENTITY);
            }
        }
    }
    model
}

/// Slabs of ice pushed up where the lake is out of reach, and the odd one along the shore.
fn broken_ice() -> Model {
    let mut rng = StdRng::seed_from_u64(0x1CE);
    let mut model = Model::default();
    let mut shard = |at: Vec3, size: f32, rng: &mut StdRng| {
        let lean = Quat::from_euler(
            EulerRot::YXZ,
            rng.random_range(-PI..PI),
            rng.random_range(-0.55..0.55),
            rng.random_range(-0.55..0.55),
        );
        let shape = Vec3::new(
            rng.random_range(0.5..1.2),
            rng.random_range(1.0..2.1),
            rng.random_range(0.18..0.45),
        );
        let deep = Color::srgb(0.18, 0.38, 0.62).to_linear();
        let color = BLUE_ICE.to_linear().mix(&deep, rng.random_range(0.0..0.8));
        model.add_flat(
            Cone::new(0.9, 1.6).mesh().resolution(5),
            color,
            Transform {
                translation: at,
                rotation: lean,
                scale: shape * size,
            },
        );
    };
    for i in 0..86 {
        let x = -26.0 + 52.0 * i as f32 / 85.0;
        let at = Vec3::new(x, 0.1, -33.4 - rng.random_range(0.0_f32..1.0).powi(2) * 5.0);
        let size = rng.random_range(0.45..1.35);
        shard(at, size, &mut rng);
    }
    for _ in 0..70 {
        let away = rng.random_range(0.0_f32..1.0);
        let at = Vec3::new(rng.random_range(-80.0..80.0), 0.0, -42.0 - away * 90.0);
        let size = rng.random_range(0.6..2.2);
        shard(at, size, &mut rng);
    }
    for side in [-1.0, 1.0] {
        for _ in 0..16 {
            let at = Vec3::new(
                side * rng.random_range(21.5..23.0),
                0.0,
                rng.random_range(-32.0..-4.0),
            );
            let size = rng.random_range(0.35..0.9);
            shard(at, size, &mut rng);
        }
    }
    model
}

/// The lake: dark and clear in places, and milky in others.
fn lake() -> Mesh {
    const COLS: u32 = 90;
    const ROWS: u32 = 90;
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    let clear = Color::srgb(0.045, 0.150, 0.260).to_linear();
    let milky = Color::srgb(0.330, 0.530, 0.700).to_linear();
    for row in 0..=ROWS {
        // Finer near the keep.
        let z = WALL_FRONT + 0.4 - (row as f32 / ROWS as f32).powi(2) * 330.0 - row as f32 * 0.25;
        for col in 0..=COLS {
            let across = col as f32 / COLS as f32 * 2.0 - 1.0;
            let x = across * 30.0 + across.powi(3) * 220.0;
            let cloud = (x * 0.31 + (z * 0.23).sin() * 1.7).sin()
                + (z * 0.37 - (x * 0.19).cos() * 2.1).sin()
                + 0.6 * ((x + z) * 0.83).sin();
            let amount = (0.30 + 0.24 * cloud).clamp(0.0, 0.85);
            positions.push(Vec3::new(x, -0.004, z));
            colors.push(clear.mix(&milky, amount).to_f32_array());
        }
    }
    let width = COLS + 1;
    for row in 0..ROWS {
        for col in 0..COLS {
            let a = row * width + col;
            let (b, c, d) = (a + 1, a + width, a + width + 1);
            indices.extend([a, b, c, b, d, c]);
        }
    }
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

/// Pale cracks that run through the lake and fork.
fn cracks() -> Mesh {
    let mut rng = StdRng::seed_from_u64(0xC4AC);
    let mut lines: Vec<(Vec2, f32, f32)> = (0..20)
        .map(|_| {
            let at = Vec2::new(rng.random_range(-20.0..20.0), rng.random_range(-32.0..-4.0));
            (
                at,
                rng.random_range(0.0..TAU),
                rng.random_range(0.030..0.060),
            )
        })
        .collect();
    let (mut positions, mut indices) = (Vec::<Vec3>::new(), Vec::new());
    while let Some((mut at, mut way, mut width)) = lines.pop() {
        while width > 0.008 {
            way += rng.random_range(-0.45..0.45);
            let along = Vec2::from_angle(way);
            let next = at + along * rng.random_range(0.6..1.9);
            let narrower = width * rng.random_range(0.80..0.94);
            let side = along.perp();
            let first = positions.len() as u32;
            for corner in [
                at - side * width,
                at + side * width,
                next - side * narrower,
                next + side * narrower,
            ] {
                positions.push(Vec3::new(corner.x, 0.004, corner.y.min(WALL_FRONT - 0.1)));
            }
            indices.extend([first, first + 1, first + 2, first + 1, first + 3, first + 2]);
            if width > 0.02 && rng.random_range(0.0..1.0) < 0.22 {
                let turn = if rng.random_range(0..2) == 0 {
                    0.8
                } else {
                    -0.8
                };
                lines.push((next, way + turn, narrower * 0.7));
            }
            (at, width) = (next, narrower);
        }
    }
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_indices(Indices::U32(indices))
}

fn build_keep(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grained: ResMut<Assets<SurfaceGrainMaterial>>,
) {
    let mut rough = |extension: SurfaceGrain, roughness: f32| {
        grained.add(SurfaceGrainMaterial {
            base: StandardMaterial {
                perceptual_roughness: roughness,
                reflectance: 0.3,
                ..default()
            },
            extension,
        })
    };
    let stone = rough(SurfaceGrain::wall().with_relief(8.0, 0.25), 0.90);
    let snowy = rough(SurfaceGrain::snow().with_relief(5.0, 0.12), 0.95);
    let craggy = rough(SurfaceGrain::stone().with_relief(3.5, 0.30), 0.86);
    for (model, material) in [
        (masonry(), &stone),
        (ladders(), &craggy),
        (snow(), &snowy),
        (cliffs(-1.0), &craggy),
        (cliffs(1.0), &craggy),
        (shoulder(-1.0), &craggy),
        (shoulder(1.0), &craggy),
    ] {
        commands.spawn((
            Mesh3d(meshes.add(model.build())),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            DespawnOnExit(PHASE),
        ));
    }
    commands.spawn((
        Mesh3d(meshes.add(broken_ice().build())),
        MeshMaterial3d(materials.add(StandardMaterial {
            perceptual_roughness: 0.18,
            reflectance: 0.6,
            emissive: LinearRgba::rgb(0.006, 0.025, 0.055),
            ..default()
        })),
        Transform::default(),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        Mesh3d(meshes.add(lake())),
        MeshMaterial3d(materials.add(StandardMaterial {
            perceptual_roughness: 0.20,
            reflectance: 0.55,
            ..default()
        })),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        Mesh3d(meshes.add(cracks())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.72, 0.90, 1.0, 0.55),
            perceptual_roughness: 0.5,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));
}

/// Where each model goes that stands still, in the order of its file.
fn furniture() -> Vec<(&'static str, Transform)> {
    let mut rng = StdRng::seed_from_u64(0xF02);
    let mut all = vec![
        (HALL, Transform::from_xyz(0.0, TERRACE_TOP, 34.4)),
        (HEARTFIRE_BOWL, Transform::from_translation(HEARTFIRE)),
    ];
    let spire = |x: f32, y: f32, z: f32, size: f32, turn: f32| {
        Transform::from_xyz(x, y, z)
            .with_rotation(Quat::from_rotation_y(turn))
            .with_scale(Vec3::splat(size))
    };
    for side in [-1.0, 1.0] {
        // At the wall's ends, beside the hall, and up on the falls.
        for (x, y, z, size, turn) in [
            (25.0, 0.0, 0.0, 1.0, 0.0),
            (15.2, TERRACE_TOP - 0.1, 35.4, 0.86, 0.5),
            (23.4, TERRACE_TOP - 0.1, 37.0, 1.28, 1.2),
            (10.6, FALLS_TOP - 0.4, 45.0, 0.85, 0.9),
        ] {
            all.push((TOWER, spire(side * x, y, z, size, side * turn)));
        }
    }
    all.push((TOWER, spire(0.0, FALLS_TOP - 0.4, 48.0, 1.35, 0.4)));
    // Two tiers of the falls.
    for i in 0..9 {
        let x = -26.4 + 6.6 * i as f32;
        let y = TERRACE_TOP - 0.3;
        let z = falls_at(x) + 0.2 + rng.random_range(-0.5..0.5);
        let mirrored = if i % 2 == 0 { 0.0 } else { PI };
        all.push((FALLS, spire(x, y, z, 1.0, mirrored)));
    }
    for i in 0..11 {
        let x = -36.0 + 7.2 * i as f32;
        let z = UPPER_FALLS + rng.random_range(-0.8..0.8);
        let mirrored = if i % 2 == 0 { PI } else { 0.0 };
        all.push((FALLS, spire(x, FALLS_TOP - 0.3, z, 1.02, mirrored)));
    }
    for i in 0..20 {
        let x = -HALF_X + 1.1 + (HALF_X * 2.0 - 2.2) * i as f32 / 19.0;
        all.push((MERLON, Transform::from_xyz(x, WALL_TOP, WALL_FRONT + 0.2)));
    }
    for (at, _) in BEACONS {
        let turn = Quat::from_rotation_y(rng.random_range(0.0..TAU));
        all.push((BEACON, Transform::from_translation(at).with_rotation(turn)));
    }
    // Pines on the cliffs.
    for i in 0..34 {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let z = rng.random_range(-60.0..26.0);
        let flare = ((-z - 33.0_f32) / 60.0).max(0.0).powf(1.3) * 46.0;
        let x = HALF_X + cliff_height(z) * 0.17 + 4.6 + flare + rng.random_range(0.0..6.0);
        let y = cliff_height(z) - 0.7;
        let turn = rng.random_range(0.0..TAU);
        all.push((
            PINE,
            spire(side * x, y, z, rng.random_range(0.75..1.45), turn),
        ));
    }
    all
}

fn furnish_keep(assets: Res<AssetServer>, mut commands: Commands) {
    for (file, place) in furniture() {
        if let Some(scene) = load_glb_scene(&assets, file) {
            commands.spawn((WorldAssetRoot(scene), place, DespawnOnExit(PHASE)));
        }
    }
    for (at, shines) in BEACONS {
        commands.spawn((
            Fire {
                size: 0.42,
                shines,
                heartfire: false,
            },
            Transform::from_translation(at + Vec3::Y * 1.66),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ));
    }
    if let Some(scene) = load_glb_scene(&assets, GREAT_BELL) {
        commands.spawn((
            GreatBell,
            WorldAssetRoot(scene),
            Transform::from_translation(BELL).with_rotation(Quat::from_rotation_y(FRAC_PI_2)),
            DespawnOnExit(PHASE),
        ));
    }
    commands.spawn((
        BellGlow,
        PointLight {
            color: Color::srgb(1.0, 0.80, 0.42),
            intensity: 0.0,
            range: 13.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_translation(BELL + Vec3::Y * 2.0),
        DespawnOnExit(PHASE),
    ));
    if let Some(scene) = load_glb_scene(&assets, GATE_DOOR) {
        for side in [-1.0, 1.0] {
            commands.spawn((
                Door {
                    side,
                    open: 0.0,
                    jolt: 0.0,
                },
                WorldAssetRoot(scene.clone()),
                door_place(side, 0.0, 0.0),
                DespawnOnExit(PHASE),
            ));
        }
    }
    // Light from the hall's windows, and out of the ice.
    for (at, color, intensity, range) in [
        (
            Vec3::new(-5.2, 6.4, 30.4),
            Color::srgb(1.0, 0.70, 0.36),
            130_000.0,
            16.0,
        ),
        (
            Vec3::new(5.2, 6.4, 30.4),
            Color::srgb(1.0, 0.70, 0.36),
            130_000.0,
            16.0,
        ),
        (
            Vec3::new(0.0, 14.0, 30.6),
            Color::srgb(1.0, 0.74, 0.42),
            110_000.0,
            16.0,
        ),
        (
            Vec3::new(-15.0, 13.0, 30.0),
            Color::srgb(0.28, 0.66, 1.0),
            420_000.0,
            28.0,
        ),
        (
            Vec3::new(15.0, 13.0, 30.0),
            Color::srgb(0.28, 0.66, 1.0),
            420_000.0,
            28.0,
        ),
        (
            Vec3::new(0.0, FALLS_TOP + 13.0, UPPER_FALLS - 6.4),
            Color::srgb(0.30, 0.68, 1.0),
            900_000.0,
            42.0,
        ),
    ] {
        commands.spawn((
            PointLight {
                color,
                intensity,
                range,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(at),
            DespawnOnExit(PHASE),
        ));
    }
}

/// The banners carry the colours of whoever defends the keep.
fn hang_banners(
    assets: Res<AssetServer>,
    heroes: Query<&Hero>,
    hanging: Query<(), With<HangingBanner>>,
    mut commands: Commands,
) {
    if heroes.is_empty() || !hanging.is_empty() {
        return;
    }
    let Some(scene) = load_glb_scene(&assets, BANNER) else {
        return;
    };
    let mut colors: Vec<_> = heroes.iter().map(|hero| (hero.owner, hero.color)).collect();
    colors.sort_by_key(|(owner, _)| *owner);
    for ((at, turn), (_, color)) in BANNERS.into_iter().zip(colors.iter().cycle()) {
        // The model looks towards -Z.
        let turn = Quat::from_rotation_y(turn + PI);
        commands.spawn((
            HangingBanner,
            WorldAssetRoot(scene.clone()),
            TeamColorTint::new(player_color(*color)),
            WindSwayTarget(WindSway::banner()),
            // Clear of the stones that stick out the furthest.
            Transform::from_translation(at + turn * Vec3::NEG_Z * 0.2).with_rotation(turn),
            DespawnOnExit(PHASE),
        ));
    }
}

fn find_the_bell(
    trigger: On<WorldInstanceReady>,
    bells: Query<(), With<GreatBell>>,
    children: Query<&Children>,
    names: Query<&Name>,
    mut commands: Commands,
) {
    if !bells.contains(trigger.entity) {
        return;
    }
    let swinging = children
        .iter_descendants(trigger.entity)
        .find(|part| names.get(*part).is_ok_and(|name| name.as_str() == "Bell"));
    if let Some(part) = swinging {
        commands.entity(part).insert(Swinging(f32::INFINITY));
    }
}

fn shake_and_swing(
    trigger: On<Happened>,
    mut doors: Query<&mut Door>,
    mut bells: Query<&mut Swinging>,
) {
    match trigger.event().0 {
        Happening::GateHit | Happening::GateBroke => {
            for mut door in &mut doors {
                door.jolt = 1.0;
            }
        }
        Happening::BellRang { .. } => {
            for mut bell in &mut bells {
                bell.0 = 0.0;
            }
        }
        _ => {}
    }
}

/// How the door on `side` hangs when it's `open` (0 to 1), and `lean` over inwards.
fn door_place(side: f32, open: f32, lean: f32) -> Transform {
    let hinge = Vec3::new(side * GATE_HALF_WIDTH, 0.0, 0.0);
    // The model is the left door seen from the lake's far side: its hinge at the origin and the rest
    // of it towards +X.
    let shut = if side < 0.0 { 0.0 } else { PI };
    let swing = side * 1.85 * open;
    // Torn half off its hinges.
    let sag = Quat::from_rotation_z(-0.16 * open) * Quat::from_rotation_x(lean);
    Transform::from_translation(hinge + Vec3::Y * 0.10 * open)
        .with_rotation(Quat::from_rotation_y(shut + swing) * sag)
}

fn move_doors(
    time: Res<Time>,
    siege: Option<Single<&Siege>>,
    mut doors: Query<(&mut Door, &mut Transform)>,
) {
    let Some(siege) = siege else {
        return;
    };
    let dt = time.delta_secs();
    let health = siege.gate / siege.gate_max;
    for (mut door, mut place) in &mut doors {
        let wanted = if siege.gate_stands() { 0.0 } else { 1.0 };
        // Bursts open, and is heaved shut again.
        let pace = if wanted > door.open { 11.0 } else { 4.0 };
        door.open += (wanted - door.open) * (1.0 - (-pace * dt).exp());
        door.jolt *= (-7.0 * dt).exp();
        let shake = (time.elapsed_secs() * 58.0 + door.side).sin() * 0.045 * door.jolt;
        // It gives way inwards the worse it gets.
        let give = (1.0 - health) * 0.05 * (1.0 - door.open);
        let inwards = if door.side < 0.0 { 1.0 } else { -1.0 };
        *place = door_place(door.side, door.open, (give + shake) * inwards);
    }
}

fn swing_bell(time: Res<Time>, mut bells: Query<(&mut Swinging, &mut Transform)>) {
    for (mut bell, mut place) in &mut bells {
        bell.0 += time.delta_secs();
        let swing = if bell.0 < 9.0 {
            0.62 * (-0.42 * bell.0).exp() * (bell.0 * 4.1).sin()
        } else {
            // The wind barely moves it.
            0.012 * (time.elapsed_secs() * 0.9).sin()
        };
        place.rotation = Quat::from_rotation_x(swing);
    }
}

fn glow_over_bell(
    time: Res<Time>,
    siege: Option<Single<&Siege>>,
    mut glow: Single<&mut PointLight, With<BellGlow>>,
) {
    let ready = siege.is_some_and(|siege| siege.bell >= 1.0);
    let wanted = if ready {
        190_000.0 * (0.75 + 0.25 * (time.elapsed_secs() * 3.4).sin())
    } else {
        0.0
    };
    let step = 1.0 - (-6.0 * time.delta_secs()).exp();
    glow.intensity += (wanted - glow.intensity) * step;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_doors_meet_in_the_middle_when_shut_and_leave_the_way_free_when_open() {
        // The model's free edge, at half its height.
        let edge = Vec3::new(GATE_HALF_WIDTH, 2.0, 0.0);
        for side in [-1.0, 1.0] {
            let shut = door_place(side, 0.0, 0.0).transform_point(edge);
            assert!(shut.x.abs() < 1e-3 && shut.z.abs() < 1e-3, "{shut}");
            let open = door_place(side, 1.0, 0.0).transform_point(edge);
            assert!(open.x * side > 2.0, "in the way: {open}");
            assert!(open.z > 0.0, "it bursts inwards: {open}");
        }
    }

    #[test]
    fn stones_look_the_way_their_wall_does() {
        for out in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            assert!((facing(out) * Vec3::Z).distance(out) < 1e-5);
            assert!((facing(out) * Vec3::Y).distance(Vec3::Y) < 1e-5);
        }
    }

    #[test]
    fn every_ladder_is_between_two_merlons_and_out_of_the_way() {
        for ladder in LADDERS {
            let merlons = furniture()
                .into_iter()
                .filter(|(file, _)| *file == MERLON)
                .map(|(_, place)| (place.translation.x - ladder.x).abs());
            // They're 1.3 m wide.
            let nearest = merlons.fold(f32::INFINITY, f32::min) - 0.65;
            assert!(nearest > 0.40, "{nearest} beside {ladder}");
        }
        for at in &ladders().positions {
            assert!(at.y >= -1e-3 && at.z > WALL_FRONT - 0.3, "{at}");
            // Nobody trips over the hooks.
            assert!(at.z < PARAPET_BACK + 0.15, "{at}");
        }
    }

    #[test]
    fn nothing_grows_into_the_field_from_the_cliffs() {
        for side in [-1.0, 1.0] {
            let model = cliffs(side);
            let nearest = model
                .positions
                .iter()
                .map(|at| at.x * side)
                .fold(f32::INFINITY, f32::min);
            assert!(nearest >= HALF_X, "{nearest}");
        }
    }
}
