//! 3D Shooter arena layouts and their static Avian3d colliders.
//!
//! Arenas are plain data ([`Block`]s, [`Ramp`]s and spawn points) so both the core plugin (which
//! spawns static physics colliders for headless simulation and tests) and
//! [`Shooter3dVisualsPlugin`](super::Shooter3dVisualsPlugin) (which spawns matching 3D meshes)
//! build from the exact same geometry. Only which one a round uses ([`ArenaId`]) is replicated.
//!
//! Each arena's lobby thumbnail (`assets/minigames/shooter3d/<name>_thumbnail.png`) is captured
//! from the real game by `thumbnails.py`.

use avian3d::prelude::*;
use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::prelude::*;
use lightyear::prelude::AppComponentExt;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT, WALL_THICKNESS};
use smocka_shared::physics::{pause_physics, unpause_physics};

/// Which arena layout a round is played on. The host picks it in the lobby or setup screen
/// ([`ARENA_SETTING`](super::ARENA_SETTING)) and puts it on the round's replicated entity next to
/// [`StartTick`](smocka_shared::minigames::countdown::StartTick), so every peer has the same floor
/// and cover before anyone can move.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArenaId {
    /// Two raised platforms facing each other over a block in the middle.
    #[default]
    Courtyard,
    /// A bridge across the middle, with room to walk under it.
    Bridge,
    /// A flat forest of tall pillars around a low stage.
    Pillars,
    /// A stepped hill in the middle: whoever holds the top sees everything.
    Pyramid,
}

impl ArenaId {
    /// Every arena layout, in the order the lobby's setting lists them.
    pub const ALL: [ArenaId; 4] = [
        ArenaId::Courtyard,
        ArenaId::Bridge,
        ArenaId::Pillars,
        ArenaId::Pyramid,
    ];

    /// What the lobby and setup screen call each arena, in [`ALL`](Self::ALL)'s order.
    pub const NAMES: [&'static str; 4] = ["Courtyard", "Bridge", "Pillars", "Pyramid"];

    /// The arena an [`ARENA_SETTING`](super::ARENA_SETTING) value picks: its index in
    /// [`ALL`](Self::ALL). Out-of-range values fall back to [`ArenaId::Courtyard`].
    pub fn from_setting(value: u32) -> Self {
        Self::ALL.get(value as usize).copied().unwrap_or_default()
    }

    /// Short display name for menus and logs.
    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// This arena's geometry, spawn points and thumbnail.
    pub const fn layout(self) -> &'static ArenaLayout {
        match self {
            ArenaId::Courtyard => &COURTYARD,
            ArenaId::Bridge => &BRIDGE,
            ArenaId::Pillars => &PILLARS,
            ArenaId::Pyramid => &PYRAMID,
        }
    }
}

/// What kind of surface a [`Block`] is, which decides what it looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Floor,
    Wall,
    Cover,
    Platform,
}

/// An axis-aligned solid box in the arena, spanning `min` to `max` (in metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub min: Vec3,
    pub max: Vec3,
    pub kind: BlockKind,
}

impl Block {
    pub const fn new(min: Vec3, max: Vec3, kind: BlockKind) -> Self {
        Self { min, max, kind }
    }

    /// World-space centre of the block.
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Full extents along X, Y and Z.
    pub fn size(self) -> Vec3 {
        self.max - self.min
    }

    /// The corners of each of the six sides, counter-clockwise seen from outside.
    pub fn faces(self) -> Vec<Vec<Vec3>> {
        let half = self.size() * 0.5;
        // Two directions along each side, so that `along` × `up` points out of it.
        [
            (Vec3::Y, Vec3::Z),
            (Vec3::Z, Vec3::Y),
            (Vec3::Z, Vec3::X),
            (Vec3::X, Vec3::Z),
            (Vec3::X, Vec3::Y),
            (Vec3::Y, Vec3::X),
        ]
        .into_iter()
        .map(|(along, up)| {
            [-along - up, along - up, along + up, -along + up]
                .map(|corner| self.center() + (along.cross(up) + corner) * half)
                .into()
        })
        .collect()
    }
}

/// Which way a flat face looks, given its corners counter-clockwise from the front, as
/// [`Block::faces`] and [`Ramp::faces`] have them.
pub fn face_normal(face: &[Vec3]) -> Vec3 {
    (face[1] - face[0]).cross(face[2] - face[0]).normalize()
}

/// Which horizontal axis a [`Ramp`] climbs toward its high edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampDirection {
    /// Low at `min.x`, high at `max.x`.
    PosX,
    /// Low at `max.x`, high at `min.x`.
    NegX,
    /// Low at `min.z`, high at `max.z`.
    PosZ,
    /// Low at `max.z`, high at `min.z`.
    NegZ,
}

/// A solid right-triangular prism rising from `min.y` at its low edge to `max.y` at its high edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    pub min: Vec3,
    pub max: Vec3,
    pub rise: RampDirection,
}

impl Ramp {
    pub const fn new(min: Vec3, max: Vec3, rise: RampDirection) -> Self {
        Self { min, max, rise }
    }

    /// The six corner vertices of this wedge, relative to its bounding-box centre ([`Self::center`]).
    ///
    /// Order:
    /// - `0`, `1`: low edge (bottom), right-to-left when facing up the slope
    /// - `2`, `3`: high edge (bottom), matching `0`, `1`
    /// - `4`, `5`: high edge (top), directly above `2`, `3`
    ///
    /// Both the Avian3d [`Collider::convex_hull`] and the 3D mesh (by way of [`Self::faces`]) are
    /// built from these exact vertices so visuals and physics match vertex-for-vertex.
    pub fn local_vertices(self) -> [Vec3; 6] {
        let half = (self.max - self.min) * 0.5;
        let (x, y, z) = (half.x, half.y, half.z);
        match self.rise {
            RampDirection::PosX => [
                Vec3::new(-x, -y, z),
                Vec3::new(-x, -y, -z),
                Vec3::new(x, -y, z),
                Vec3::new(x, -y, -z),
                Vec3::new(x, y, z),
                Vec3::new(x, y, -z),
            ],
            RampDirection::NegX => [
                Vec3::new(x, -y, -z),
                Vec3::new(x, -y, z),
                Vec3::new(-x, -y, -z),
                Vec3::new(-x, -y, z),
                Vec3::new(-x, y, -z),
                Vec3::new(-x, y, z),
            ],
            RampDirection::PosZ => [
                Vec3::new(-x, -y, -z),
                Vec3::new(x, -y, -z),
                Vec3::new(-x, -y, z),
                Vec3::new(x, -y, z),
                Vec3::new(-x, y, z),
                Vec3::new(x, y, z),
            ],
            RampDirection::NegZ => [
                Vec3::new(x, -y, z),
                Vec3::new(-x, -y, z),
                Vec3::new(x, -y, -z),
                Vec3::new(-x, -y, -z),
                Vec3::new(x, y, -z),
                Vec3::new(-x, y, -z),
            ],
        }
    }

    /// The corners of the slope, the back and the two sides, counter-clockwise seen from outside.
    /// The bottom is left out: it's always on the floor or a platform.
    pub fn faces(self) -> Vec<Vec<Vec3>> {
        let corners = self.local_vertices().map(|corner| self.center() + corner);
        [&[0, 4, 5, 1][..], &[2, 3, 5, 4], &[0, 2, 4], &[1, 5, 3]]
            .into_iter()
            .map(|face| face.iter().map(|&index| corners[index]).collect())
            .collect()
    }

    /// World-space centre of this ramp's bounding box.
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Avian3d convex hull collider matching [`Self::local_vertices`].
    pub fn collider(self) -> Collider {
        let verts = self.local_vertices();
        Collider::convex_hull(&verts).expect("ramp vertices form a valid convex prism")
    }
}

/// One complete arena layout: solid blocks, ramps, and 8 player spawn positions (feet coordinates).
/// Every arena is the same turned half way round, so no side has it better. After changing one,
/// re-capture the thumbnails with `uv run --project tools thumbnails --only shooter3d`.
pub struct ArenaLayout {
    /// 480×270 preview for the lobby tile and setup screen, under `assets/`.
    pub thumbnail: &'static str,
    /// What stands inside [`SHELL`]: see [`Self::blocks`].
    inner: &'static [Block],
    pub ramps: &'static [Ramp],
    pub spawns: &'static [Vec3; 8],
    /// Where weapons turn up (see [`pickups`](super::pickups)): the spots worth fighting over, on
    /// the high ground or out in the open.
    pub weapon_pads: &'static [Vec3],
}

impl ArenaLayout {
    /// Every solid block: the floor and outer walls all arenas share, and what stands inside them.
    pub fn blocks(&self) -> impl Iterator<Item = Block> {
        SHELL.iter().chain(self.inner).copied()
    }
}

/// A box `width` (along X) by `depth` (along Z) centred on (`x`, `z`), from `bottom` up to `top`.
const fn block(
    kind: BlockKind,
    (x, z): (f32, f32),
    (width, depth): (f32, f32),
    (bottom, top): (f32, f32),
) -> Block {
    Block::new(
        Vec3::new(x - width / 2.0, bottom, z - depth / 2.0),
        Vec3::new(x + width / 2.0, top, z + depth / 2.0),
        kind,
    )
}

/// A cover [`block`] standing on the floor.
const fn cover(x: f32, z: f32, width: f32, depth: f32, height: f32) -> Block {
    block(BlockKind::Cover, (x, z), (width, depth), (0.0, height))
}

/// A platform [`block`] standing on the floor.
const fn platform(x: f32, z: f32, width: f32, depth: f32, height: f32) -> Block {
    block(BlockKind::Platform, (x, z), (width, depth), (0.0, height))
}

/// The floor slab (top surface at y = 0) and four outer walls every arena shares.
const SHELL: [Block; 5] = [
    block(
        BlockKind::Floor,
        (0.0, 0.0),
        (2.0 * ARENA_HALF_X, 2.0 * ARENA_HALF_Z),
        (-WALL_THICKNESS, 0.0),
    ),
    // North and south, reaching round the corners.
    block(
        BlockKind::Wall,
        (0.0, -ARENA_HALF_Z - WALL_THICKNESS / 2.0),
        (2.0 * (ARENA_HALF_X + WALL_THICKNESS), WALL_THICKNESS),
        (0.0, WALL_HEIGHT),
    ),
    block(
        BlockKind::Wall,
        (0.0, ARENA_HALF_Z + WALL_THICKNESS / 2.0),
        (2.0 * (ARENA_HALF_X + WALL_THICKNESS), WALL_THICKNESS),
        (0.0, WALL_HEIGHT),
    ),
    // West and east.
    block(
        BlockKind::Wall,
        (-ARENA_HALF_X - WALL_THICKNESS / 2.0, 0.0),
        (WALL_THICKNESS, 2.0 * ARENA_HALF_Z),
        (0.0, WALL_HEIGHT),
    ),
    block(
        BlockKind::Wall,
        (ARENA_HALF_X + WALL_THICKNESS / 2.0, 0.0),
        (WALL_THICKNESS, 2.0 * ARENA_HALF_Z),
        (0.0, WALL_HEIGHT),
    ),
];

/// Spawn points round the outside, for arenas with their high ground in the middle: the corners,
/// then half way along each wall.
const OUTER_SPAWNS: [Vec3; 8] = [
    Vec3::new(-21.5, 0.0, -15.5),
    Vec3::new(21.5, 0.0, 15.5),
    Vec3::new(21.5, 0.0, -15.5),
    Vec3::new(-21.5, 0.0, 15.5),
    Vec3::new(0.0, 0.0, -16.5),
    Vec3::new(0.0, 0.0, 16.5),
    Vec3::new(-22.0, 0.0, 0.0),
    Vec3::new(22.0, 0.0, 0.0),
];

/// Two raised end forts with parapets and two side lookout balconies facing each other over a
/// cover-filled courtyard.
pub const COURTYARD: ArenaLayout = ArenaLayout {
    thumbnail: "minigames/shooter3d/courtyard_thumbnail.png",
    inner: &[
        // Raised west and east forts.
        platform(-18.0, 0.0, 6.0, 12.0, 2.0),
        platform(18.0, 0.0, 6.0, 12.0, 2.0),
        // Chest-high fort parapets on the wings.
        block(BlockKind::Cover, (-15.5, -4.5), (1.0, 3.0), (2.0, 3.0)),
        block(BlockKind::Cover, (-15.5, 4.5), (1.0, 3.0), (2.0, 3.0)),
        block(BlockKind::Cover, (15.5, -4.5), (1.0, 3.0), (2.0, 3.0)),
        block(BlockKind::Cover, (15.5, 4.5), (1.0, 3.0), (2.0, 3.0)),
        // North and south lookout balconies.
        platform(0.0, -13.5, 10.0, 4.0, 1.6),
        platform(0.0, 13.5, 10.0, 4.0, 1.6),
        // Central sightline breaker.
        cover(0.0, 0.0, 3.0, 5.0, 2.2),
        // Four inner tactical bunkers.
        cover(-6.5, -5.5, 3.0, 2.0, 1.8),
        cover(6.5, -5.5, 3.0, 2.0, 1.8),
        cover(-6.5, 5.5, 3.0, 2.0, 1.8),
        cover(6.5, 5.5, 3.0, 2.0, 1.8),
        // Four outer flank walls.
        cover(-14.0, -10.5, 4.0, 1.5, 2.2),
        cover(14.0, -10.5, 4.0, 1.5, 2.2),
        cover(-14.0, 10.5, 4.0, 1.5, 2.2),
        cover(14.0, 10.5, 4.0, 1.5, 2.2),
        // Four low mid-flank crates.
        cover(-12.0, -6.5, 2.0, 2.0, 1.2),
        cover(12.0, -6.5, 2.0, 2.0, 1.2),
        cover(-12.0, 6.5, 2.0, 2.0, 1.2),
        cover(12.0, 6.5, 2.0, 2.0, 1.2),
    ],
    ramps: &[
        // Up to the west and east forts.
        Ramp::new(
            Vec3::new(-15.0, 0.0, -2.0),
            Vec3::new(-10.0, 2.0, 2.0),
            RampDirection::NegX,
        ),
        Ramp::new(
            Vec3::new(10.0, 0.0, -2.0),
            Vec3::new(15.0, 2.0, 2.0),
            RampDirection::PosX,
        ),
        // Up to the north and south lookout balconies.
        Ramp::new(
            Vec3::new(-9.0, 0.0, -15.0),
            Vec3::new(-5.0, 1.6, -12.0),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(5.0, 0.0, 12.0),
            Vec3::new(9.0, 1.6, 15.0),
            RampDirection::NegX,
        ),
    ],
    spawns: &[
        Vec3::new(-20.5, 0.0, -14.5),
        Vec3::new(20.5, 0.0, 14.5),
        Vec3::new(20.5, 0.0, -14.5),
        Vec3::new(-20.5, 0.0, 14.5),
        Vec3::new(-5.5, 0.0, -16.5),
        Vec3::new(5.5, 0.0, 16.5),
        Vec3::new(-18.5, 2.0, 0.0),
        Vec3::new(18.5, 2.0, 0.0),
    ],
    // Two midfield flanks and two high-ground balconies.
    weapon_pads: &[
        Vec3::new(0.0, 0.0, -5.5),
        Vec3::new(0.0, 0.0, 5.5),
        Vec3::new(0.0, 1.6, -13.5),
        Vec3::new(0.0, 1.6, 13.5),
    ],
};

/// A three-arch viaduct across the middle with side overlooks and plenty of underpass cover.
pub const BRIDGE: ArenaLayout = ArenaLayout {
    thumbnail: "minigames/shooter3d/bridge_thumbnail.png",
    inner: &[
        // The bridge deck and two support piers (forming three open arches underneath).
        block(BlockKind::Platform, (0.0, 0.0), (18.0, 4.0), (2.1, 2.4)),
        cover(-4.0, 0.0, 1.6, 4.0, 2.1),
        cover(4.0, 0.0, 1.6, 4.0, 2.1),
        // Low parapet curbs along the bridge wings.
        block(BlockKind::Cover, (-6.5, -1.75), (3.0, 0.5), (2.4, 3.0)),
        block(BlockKind::Cover, (6.5, -1.75), (3.0, 0.5), (2.4, 3.0)),
        block(BlockKind::Cover, (-6.5, 1.75), (3.0, 0.5), (2.4, 3.0)),
        block(BlockKind::Cover, (6.5, 1.75), (3.0, 0.5), (2.4, 3.0)),
        // North and south side overlooks.
        platform(0.0, -11.5, 8.0, 4.0, 1.6),
        platform(0.0, 11.5, 8.0, 4.0, 1.6),
        // Low hop-walls flanking the bridge underpass.
        cover(0.0, -6.0, 6.0, 1.0, 1.2),
        cover(0.0, 6.0, 6.0, 1.0, 1.2),
        // Mid-field L-bunkers hiding the corners from the bridge.
        cover(-13.5, -7.5, 5.0, 1.2, 2.2),
        cover(13.5, -7.5, 5.0, 1.2, 2.2),
        cover(-13.5, 7.5, 5.0, 1.2, 2.2),
        cover(13.5, 7.5, 5.0, 1.2, 2.2),
        cover(-16.0, -11.0, 1.2, 4.0, 2.2),
        cover(16.0, -11.0, 1.2, 4.0, 2.2),
        cover(-16.0, 11.0, 1.2, 4.0, 2.2),
        cover(16.0, 11.0, 1.2, 4.0, 2.2),
        // Outer lane dividers.
        cover(-9.0, -14.5, 1.2, 4.0, 2.2),
        cover(9.0, -14.5, 1.2, 4.0, 2.2),
        cover(-9.0, 14.5, 1.2, 4.0, 2.2),
        cover(9.0, 14.5, 1.2, 4.0, 2.2),
        // Low crates near the bridge ends.
        cover(-19.5, -5.0, 2.5, 2.5, 1.4),
        cover(19.5, -5.0, 2.5, 2.5, 1.4),
        cover(-19.5, 5.0, 2.5, 2.5, 1.4),
        cover(19.5, 5.0, 2.5, 2.5, 1.4),
    ],
    ramps: &[
        Ramp::new(
            Vec3::new(-16.0, 0.0, -2.0),
            Vec3::new(-9.0, 2.4, 2.0),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(9.0, 0.0, -2.0),
            Vec3::new(16.0, 2.4, 2.0),
            RampDirection::NegX,
        ),
        Ramp::new(
            Vec3::new(-8.0, 0.0, -13.0),
            Vec3::new(-4.0, 1.6, -10.0),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(4.0, 0.0, 10.0),
            Vec3::new(8.0, 1.6, 13.0),
            RampDirection::NegX,
        ),
    ],
    spawns: &OUTER_SPAWNS,
    // Half way across the bridge and atop both side overlooks.
    weapon_pads: &[
        Vec3::new(0.0, 2.4, 0.0),
        Vec3::new(0.0, 1.6, -11.5),
        Vec3::new(0.0, 1.6, 11.5),
    ],
};

/// How wide each of [`PILLARS`]' pillars is.
pub const PILLAR: f32 = 1.8;

/// A grand hypostyle hall of staggered full-height pillars around a ramped central stage and two
/// side alcoves.
pub const PILLARS: ArenaLayout = ArenaLayout {
    thumbnail: "minigames/shooter3d/pillars_thumbnail.png",
    inner: &[
        platform(0.0, 0.0, 6.0, 6.0, 1.2),
        platform(-14.0, 0.0, 4.0, 6.0, 1.2),
        platform(14.0, 0.0, 4.0, 6.0, 1.2),
        // North and south outer rows.
        cover(-16.0, -12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-8.0, -12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(0.0, -12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(8.0, -12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(16.0, -12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-16.0, 12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-8.0, 12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(0.0, 12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(8.0, 12.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(16.0, 12.0, PILLAR, PILLAR, WALL_HEIGHT),
        // Inner colonnade rows.
        cover(-19.0, -6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-10.0, -6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-4.0, -6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(4.0, -6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(10.0, -6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(19.0, -6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-19.0, 6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-10.0, 6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(-4.0, 6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(4.0, 6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(10.0, 6.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(19.0, 6.0, PILLAR, PILLAR, WALL_HEIGHT),
        // Centre-axis pillars framing the approach.
        cover(-9.0, 0.0, PILLAR, PILLAR, WALL_HEIGHT),
        cover(9.0, 0.0, PILLAR, PILLAR, WALL_HEIGHT),
        // Waist-high cover plinths between outer pillars.
        cover(-12.0, -12.0, 3.0, 1.0, 1.2),
        cover(12.0, -12.0, 3.0, 1.0, 1.2),
        cover(-12.0, 12.0, 3.0, 1.0, 1.2),
        cover(12.0, 12.0, 3.0, 1.0, 1.2),
    ],
    ramps: &[
        Ramp::new(
            Vec3::new(-5.5, 0.0, -1.5),
            Vec3::new(-3.0, 1.2, 1.5),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(3.0, 0.0, -1.5),
            Vec3::new(5.5, 1.2, 1.5),
            RampDirection::NegX,
        ),
    ],
    spawns: &OUTER_SPAWNS,
    // On the central stage and both side alcoves.
    weapon_pads: &[
        Vec3::new(0.0, 1.2, 0.0),
        Vec3::new(-14.0, 1.2, 0.0),
        Vec3::new(14.0, 1.2, 0.0),
    ],
};

/// A grand stepped ziggurat in the middle with six walkable ramps, summit cover and perimeter
/// sanctuary walls.
pub const PYRAMID: ArenaLayout = ArenaLayout {
    thumbnail: "minigames/shooter3d/pyramid_thumbnail.png",
    inner: &[
        // Lower and upper ziggurat tiers.
        platform(0.0, 0.0, 20.0, 14.0, 1.2),
        block(BlockKind::Platform, (0.0, 0.0), (10.0, 6.0), (1.2, 2.4)),
        // Shelter on the four corners of the lower step.
        block(BlockKind::Cover, (-8.0, -5.0), (2.4, 1.2), (1.2, 2.4)),
        block(BlockKind::Cover, (8.0, -5.0), (2.4, 1.2), (1.2, 2.4)),
        block(BlockKind::Cover, (-8.0, 5.0), (2.4, 1.2), (1.2, 2.4)),
        block(BlockKind::Cover, (8.0, 5.0), (2.4, 1.2), (1.2, 2.4)),
        // Low cover altars on the summit.
        block(BlockKind::Cover, (0.0, -2.5), (3.0, 0.8), (2.4, 3.2)),
        block(BlockKind::Cover, (0.0, 2.5), (3.0, 0.8), (2.4, 3.2)),
        // Four corner obelisk bunkers.
        cover(-16.5, -11.0, 3.2, 3.2, 2.2),
        cover(16.5, -11.0, 3.2, 3.2, 2.2),
        cover(-16.5, 11.0, 3.2, 3.2, 2.2),
        cover(16.5, 11.0, 3.2, 3.2, 2.2),
        // West and east flank walls.
        cover(-17.5, -4.5, 1.2, 3.5, 2.2),
        cover(-17.5, 4.5, 1.2, 3.5, 2.2),
        cover(17.5, -4.5, 1.2, 3.5, 2.2),
        cover(17.5, 4.5, 1.2, 3.5, 2.2),
        // North and south sanctuary walls.
        cover(5.5, -12.5, 5.0, 1.2, 2.0),
        cover(-5.5, 12.5, 5.0, 1.2, 2.0),
        cover(-10.0, -13.0, 3.0, 1.2, 1.5),
        cover(10.0, 13.0, 3.0, 1.2, 1.5),
    ],
    ramps: &[
        // From the floor onto the lower step (four sides).
        Ramp::new(
            Vec3::new(-4.5, 0.0, -11.0),
            Vec3::new(-1.5, 1.2, -7.0),
            RampDirection::PosZ,
        ),
        Ramp::new(
            Vec3::new(1.5, 0.0, 7.0),
            Vec3::new(4.5, 1.2, 11.0),
            RampDirection::NegZ,
        ),
        Ramp::new(
            Vec3::new(-14.0, 0.0, -1.5),
            Vec3::new(-10.0, 1.2, 1.5),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(10.0, 0.0, -1.5),
            Vec3::new(14.0, 1.2, 1.5),
            RampDirection::NegX,
        ),
        // From the lower step to the summit.
        Ramp::new(
            Vec3::new(-9.0, 1.2, -1.5),
            Vec3::new(-5.0, 2.4, 1.5),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(5.0, 1.2, -1.5),
            Vec3::new(9.0, 2.4, 1.5),
            RampDirection::NegX,
        ),
    ],
    spawns: &OUTER_SPAWNS,
    // At the summit and in both forecourts.
    weapon_pads: &[
        Vec3::new(0.0, 2.4, 0.0),
        Vec3::new(-16.0, 0.0, 0.0),
        Vec3::new(16.0, 0.0, 0.0),
    ],
};

/// Avian3d collision layers separating static arena geometry from player capsules.
#[derive(PhysicsLayer, Clone, Copy, Debug, Default)]
pub enum ShooterLayer {
    /// Floors, walls, cover blocks, platforms and ramps.
    #[default]
    Arena,
    /// Player capsules.
    Player,
}

/// Marker for static arena collider entities spawned for the current 3D Shooter round.
#[derive(Component)]
pub struct ArenaCollider;

/// Spawns static Avian3d arena colliders while in [`PHASE`] and unpauses 3D physics for the round.
pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.component::<ArenaId>().replicate();
        app.add_systems(OnEnter(PHASE), unpause_physics);
        app.add_systems(OnExit(PHASE), pause_physics);
        // Before the frame's ticks, so nobody ever moves without a floor under them.
        app.add_systems(
            RunFixedMainLoop,
            spawn_arena_colliders
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop)
                .run_if(in_state(PHASE).and_then(not(any_with_component::<ArenaCollider>))),
        );
    }
}

/// Build the arena's colliders once its [`ArenaId`] is known: immediately on the host, and on a
/// joiner as soon as the round entity arrives.
fn spawn_arena_colliders(arena: Option<Single<&ArenaId>>, mut commands: Commands) {
    let Some(arena) = arena else {
        return;
    };
    debug!("Building the {} 3D Shooter arena", arena.name());
    spawn_layout_colliders(&mut commands, arena.layout());
}

/// Spawn static Avian3d colliders for every block and ramp in `layout`, despawned when leaving
/// [`PHASE`].
pub fn spawn_layout_colliders(commands: &mut Commands, layout: &ArenaLayout) {
    let arena_layers = CollisionLayers::new(ShooterLayer::Arena, LayerMask::ALL);
    for block in layout.blocks() {
        let size = block.size();
        commands.spawn((
            ArenaCollider,
            RigidBody::Static,
            Collider::cuboid(size.x, size.y, size.z),
            arena_layers,
            Position(block.center()),
            Rotation::IDENTITY,
            DespawnOnExit(PHASE),
        ));
    }
    for &ramp in layout.ramps {
        commands.spawn((
            ArenaCollider,
            RigidBody::Static,
            ramp.collider(),
            arena_layers,
            Position(ramp.center()),
            Rotation::IDENTITY,
            DespawnOnExit(PHASE),
        ));
    }
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::*;
    use bevy::ecs::system::SystemState;
    use bevy::prelude::*;

    use super::{
        ArenaCollider, ArenaId, Block, BlockKind, Ramp, RampDirection, spawn_layout_colliders,
    };
    use crate::config::{
        ARENA_HALF_X, ARENA_HALF_Z, GRAVITY, JUMP_SPEED, MAX_SLOPE_ANGLE, PLAYER_HEIGHT,
        PLAYER_RADIUS, WALL_HEIGHT,
    };
    use smocka_shared::network::NetworkPlugin;
    use smocka_shared::physics::PhysicsPlugin;

    #[test]
    fn arena_settings_match_the_arenas() {
        for (value, arena) in ArenaId::ALL.into_iter().enumerate() {
            assert_eq!(ArenaId::from_setting(value as u32), arena);
            assert_eq!(ArenaId::NAMES[value], format!("{arena:?}"));
        }
        assert_eq!(ArenaId::from_setting(99), ArenaId::default());
    }

    #[test]
    fn every_spawn_is_inside_the_arena_and_distinct() {
        for arena in ArenaId::ALL {
            let spawns = arena.layout().spawns;
            for (i, &spawn) in spawns.iter().enumerate() {
                assert!(
                    spawn.x.abs() + PLAYER_RADIUS < ARENA_HALF_X,
                    "{arena:?} spawn {i} too close to X wall: {spawn}"
                );
                assert!(
                    spawn.z.abs() + PLAYER_RADIUS < ARENA_HALF_Z,
                    "{arena:?} spawn {i} too close to Z wall: {spawn}"
                );
                assert!(spawn.y >= 0.0, "{arena:?} spawn {i} below floor: {spawn}");
                for (j, &other) in spawns.iter().enumerate().skip(i + 1) {
                    assert!(
                        spawn.distance(other) > PLAYER_RADIUS * 4.0,
                        "{arena:?} spawns {i} and {j} are too close: {spawn} vs {other}"
                    );
                }
            }
        }
    }

    #[test]
    fn nobody_starts_next_to_a_weapon_pad() {
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            assert!(!layout.weapon_pads.is_empty(), "{arena:?}");
            for &pad in layout.weapon_pads {
                for &spawn in layout.spawns {
                    let gap = pad.distance(spawn);
                    assert!(gap >= 5.0, "{arena:?}: {gap} m from {spawn} to {pad}");
                }
            }
        }
    }

    /// `point` once the arena is turned half way round.
    fn turned(point: Vec3) -> Vec3 {
        Vec3::new(-point.x, point.y, -point.z)
    }

    /// The box from `min` to `max` once the arena is turned half way round.
    fn turned_box(min: Vec3, max: Vec3) -> (Vec3, Vec3) {
        (turned(min).min(turned(max)), turned(min).max(turned(max)))
    }

    #[test]
    fn every_arena_is_the_same_turned_half_way_round() {
        let same = |a: Vec3, b: Vec3| a.abs_diff_eq(b, 1e-4);
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            for block in layout.blocks() {
                let (min, max) = turned_box(block.min, block.max);
                assert!(
                    layout.blocks().any(|other| same(other.min, min)
                        && same(other.max, max)
                        && other.kind == block.kind),
                    "{arena:?}: nothing opposite {block:?}"
                );
            }
            for &ramp in layout.ramps {
                let (min, max) = turned_box(ramp.min, ramp.max);
                let rise = match ramp.rise {
                    RampDirection::PosX => RampDirection::NegX,
                    RampDirection::NegX => RampDirection::PosX,
                    RampDirection::PosZ => RampDirection::NegZ,
                    RampDirection::NegZ => RampDirection::PosZ,
                };
                assert!(
                    layout.ramps.iter().any(|other| same(other.min, min)
                        && same(other.max, max)
                        && other.rise == rise),
                    "{arena:?}: nothing opposite {ramp:?}"
                );
            }
            for &spawn in layout.spawns {
                assert!(
                    layout
                        .spawns
                        .iter()
                        .any(|&other| same(other, turned(spawn))),
                    "{arena:?}: nothing opposite the spawn at {spawn}"
                );
            }
            for &pad in layout.weapon_pads {
                assert!(
                    layout
                        .weapon_pads
                        .iter()
                        .any(|&other| same(other, turned(pad))),
                    "{arena:?}: nothing opposite the weapon pad at {pad}"
                );
            }
        }
    }

    #[test]
    fn every_ramp_can_be_walked_up_onto_a_block() {
        for arena in ArenaId::ALL {
            for &Ramp { min, max, rise } in arena.layout().ramps {
                let center = (min + max) * 0.5;
                let (run, low, high) = match rise {
                    RampDirection::PosX => (max.x - min.x, min.with_z(center.z), Vec3::X),
                    RampDirection::NegX => (max.x - min.x, max.with_z(center.z), Vec3::NEG_X),
                    RampDirection::PosZ => (max.z - min.z, min.with_x(center.x), Vec3::Z),
                    RampDirection::NegZ => (max.z - min.z, max.with_x(center.x), Vec3::NEG_Z),
                };
                let slope = ((max.y - min.y) / run).atan();
                assert!(slope < MAX_SLOPE_ANGLE, "{arena:?}: too steep at {center}");

                // Just past either end there's something to stand on, at the ramp's own height.
                let before = low.with_y(min.y) - high * 0.1;
                let after = low.with_y(max.y) + high * (run + 0.1);
                for end in [before, after] {
                    let stands_on = |block: Block| {
                        (block.max.y - end.y).abs() < 1e-4
                            && (block.min.x..=block.max.x).contains(&end.x)
                            && (block.min.z..=block.max.z).contains(&end.z)
                    };
                    assert!(
                        arena.layout().blocks().any(stands_on),
                        "{arena:?}: the ramp at {center} leads nowhere at {end}"
                    );
                }
            }
        }
    }

    #[test]
    fn nobody_can_jump_over_the_outer_walls() {
        let jump = JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY);
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            // The highest place a player can stand, by jumping from one block to the next as if
            // they were all side by side.
            let mut highest = layout.ramps.iter().map(|r| r.max.y).fold(0.0, f32::max);
            while let Some(higher) = layout
                .blocks()
                .filter(|block| block.kind != BlockKind::Wall)
                .map(|block| block.max.y)
                .find(|&top| top > highest && top <= highest + jump)
            {
                highest = higher;
            }
            assert!(
                highest + jump + PLAYER_RADIUS < WALL_HEIGHT,
                "{arena:?}: a jump from {highest} m clears the walls"
            );
        }
    }

    /// A headless world with `arena`'s colliders, ready for spatial queries.
    fn arena_app(arena: ArenaId) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();

        // Unpause physics so Avian updates its spatial query acceleration tree.
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        spawn_layout_colliders(&mut app.world_mut().commands(), arena.layout());
        app.update();
        // Run one fixed physics tick so the spatial query BVH indexes every static collider.
        app.world_mut().run_schedule(FixedPostUpdate);
        app
    }

    #[test]
    fn spawns_and_weapon_pads_are_on_solid_ground_clear_of_any_arena_collider() {
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            let mut app = arena_app(arena);
            let collider_count = app
                .world_mut()
                .query_filtered::<(), With<ArenaCollider>>()
                .iter(app.world())
                .count();
            assert_eq!(collider_count, layout.blocks().count() + layout.ramps.len());

            let player_capsule =
                Collider::capsule(PLAYER_RADIUS, PLAYER_HEIGHT - 2.0 * PLAYER_RADIUS);
            let mut system_state = SystemState::<SpatialQuery>::new(app.world_mut());
            let query = system_state.get(app.world()).unwrap();

            let spots = layout.spawns.iter().chain(layout.weapon_pads);
            for (i, &spawn) in spots.enumerate() {
                // Stand just slightly above the surface (2 cm) so touching the floor isn't counted
                // as penetrating it.
                let center = spawn + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.02);
                let hits = query.shape_intersections(
                    &player_capsule,
                    center,
                    Quat::IDENTITY,
                    &SpatialQueryFilter::default(),
                );
                assert!(
                    hits.is_empty(),
                    "{arena:?} spot {i} at {spawn} overlaps arena colliders: {hits:?}"
                );

                // Ray straight down from knee height should hit the floor or platform right at
                // spawn.y.
                let ray_origin = spawn + Vec3::Y * 0.5;
                let ground = query.cast_ray(
                    ray_origin,
                    Dir3::NEG_Y,
                    1.0,
                    true,
                    &SpatialQueryFilter::default(),
                );
                let hit =
                    ground.unwrap_or_else(|| panic!("{arena:?} spot {i} at {spawn} has no ground"));
                assert!(
                    (hit.distance - 0.5).abs() < 0.02,
                    "{arena:?} spot {i} at {spawn} ground distance was {}",
                    hit.distance
                );
            }
        }
    }
}
