//! The arena layouts a shootout can be played on. Each is constant data, the same on every peer:
//! only which one a round uses ([`ArenaId`]) is replicated.
//!
//! Each arena has its own cover blocks, centre pickup spots, art (`assets/minigames/shootout/<name>.png`)
//! and lobby thumbnail (`<name>_thumbnail.png`), all generated from a matching copy in
//! `tools/make_art.py`. Press `F3` in a shootout to draw the cover and pickup spots over the art.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{COVER, PICKUP_SPOTS};

/// Which arena layout a shootout is played on. The host picks it in the lobby or setup screen
/// ([`ARENA_SETTING`](super::ARENA_SETTING)) and puts it on the round's replicated entity next to
/// [`StartTick`](crate::minigames::countdown::StartTick), so every peer simulates and draws the
/// same cover from the moment the round begins.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArenaId {
    /// Balanced warehouse with a solid centre block, mid bars and corner flanks.
    #[default]
    Classic,
    /// Open centre gallery dotted with square columns for fast dodging and diagonal bank shots.
    Pillars,
    /// Four fortified L-shaped corner bunkers facing twin central shield walls.
    Bunkers,
    /// Four corridor arms dividing the arena into quadrants around an open central intersection.
    Crossroads,
}

impl ArenaId {
    /// Every arena layout, in the order the lobby's setting lists them.
    pub const ALL: [ArenaId; 4] = [
        ArenaId::Classic,
        ArenaId::Pillars,
        ArenaId::Bunkers,
        ArenaId::Crossroads,
    ];

    /// What the lobby and setup screen call each arena, in [`ALL`](Self::ALL)'s order.
    pub const NAMES: [&'static str; 4] = ["Classic", "Pillars", "Bunkers", "Crossroads"];

    /// The arena an [`ARENA_SETTING`](super::ARENA_SETTING) value picks: its index in
    /// [`ALL`](Self::ALL). Out-of-range values fall back to [`ArenaId::Classic`].
    pub fn from_setting(value: u32) -> Self {
        Self::ALL.get(value as usize).copied().unwrap_or_default()
    }

    /// Short display name for menus and logs.
    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The constant geometry and art paths for this arena.
    pub const fn layout(self) -> &'static ArenaLayout {
        match self {
            ArenaId::Classic => &CLASSIC,
            ArenaId::Pillars => &PILLARS,
            ArenaId::Bunkers => &BUNKERS,
            ArenaId::Crossroads => &CROSSROADS,
        }
    }
}

/// Static geometry and art paths for one Shootout arena. Keep `tools/make_art.py`'s copy in step,
/// then redraw the art.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArenaLayout {
    /// Solid cover blocks inside the arena border wall.
    pub cover: &'static [Rect],
    /// Symmetric spots near the centre where pickups can appear.
    pub pickup_spots: &'static [Vec2],
    /// Full-arena art (`ARENA_WIDTH × ARENA_HEIGHT`), under `assets/`.
    pub image: &'static str,
    /// 480×270 preview for the lobby tile and setup screen, under `assets/`.
    pub thumbnail: &'static str,
}

/// A cover block `width` by `height`, centred on (`x`, `y`).
const fn block(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        min: Vec2::new(x - width / 2.0, y - height / 2.0),
        max: Vec2::new(x + width / 2.0, y + height / 2.0),
    }
}

/// Original Shootout warehouse layout.
pub const CLASSIC: ArenaLayout = ArenaLayout {
    cover: &COVER,
    pickup_spots: &PICKUP_SPOTS,
    image: "minigames/shootout/classic.png",
    thumbnail: "minigames/shootout/classic_thumbnail.png",
};

const PILLARS_COVER: [Rect; 12] = [
    // Four inner columns framing an open centre plaza.
    block(-92.0, 64.0, 34.0, 34.0),
    block(92.0, 64.0, 34.0, 34.0),
    block(-92.0, -64.0, 34.0, 34.0),
    block(92.0, -64.0, 34.0, 34.0),
    // Cardinal mid-lane pillars.
    block(-240.0, 0.0, 38.0, 38.0),
    block(240.0, 0.0, 38.0, 38.0),
    block(0.0, 150.0, 38.0, 38.0),
    block(0.0, -150.0, 38.0, 38.0),
    // Outer quadrant pillars.
    block(-295.0, 135.0, 40.0, 40.0),
    block(295.0, 135.0, 40.0, 40.0),
    block(-295.0, -135.0, 40.0, 40.0),
    block(295.0, -135.0, 40.0, 40.0),
];

const PILLARS_PICKUPS: [Vec2; 4] = [
    Vec2::new(0.0, 48.0),
    Vec2::new(0.0, -48.0),
    Vec2::new(-54.0, 0.0),
    Vec2::new(54.0, 0.0),
];

/// Open column gallery with an unobstructed central plaza.
pub const PILLARS: ArenaLayout = ArenaLayout {
    cover: &PILLARS_COVER,
    pickup_spots: &PILLARS_PICKUPS,
    image: "minigames/shootout/pillars.png",
    thumbnail: "minigames/shootout/pillars_thumbnail.png",
};

const BUNKERS_COVER: [Rect; 12] = [
    // Twin vertical central shield walls framing a north-south courtyard lane.
    block(-52.0, 0.0, 16.0, 76.0),
    block(52.0, 0.0, 16.0, 76.0),
    // Four L-shaped corner bunkers (horizontal + vertical legs meeting cleanly).
    block(-245.0, 130.0, 110.0, 16.0),
    block(245.0, 130.0, 110.0, 16.0),
    block(-245.0, -130.0, 110.0, 16.0),
    block(245.0, -130.0, 110.0, 16.0),
    block(-198.0, 90.0, 16.0, 80.0),
    block(198.0, 90.0, 16.0, 80.0),
    block(-198.0, -90.0, 16.0, 80.0),
    block(198.0, -90.0, 16.0, 80.0),
    // Far side shields ahead of the left/right mid spawns.
    block(-330.0, 0.0, 16.0, 72.0),
    block(330.0, 0.0, 16.0, 72.0),
];

const BUNKERS_PICKUPS: [Vec2; 4] = [
    Vec2::new(0.0, 44.0),
    Vec2::new(0.0, -44.0),
    Vec2::new(-84.0, 0.0),
    Vec2::new(84.0, 0.0),
];

/// Fortified corner L-bunkers around twin central shield walls.
pub const BUNKERS: ArenaLayout = ArenaLayout {
    cover: &BUNKERS_COVER,
    pickup_spots: &BUNKERS_PICKUPS,
    image: "minigames/shootout/bunkers.png",
    thumbnail: "minigames/shootout/bunkers_thumbnail.png",
};

const CROSSROADS_COVER: [Rect; 12] = [
    // Four corridor divider arms leaving a wide central intersection.
    block(-195.0, 0.0, 170.0, 18.0),
    block(195.0, 0.0, 170.0, 18.0),
    block(0.0, 125.0, 18.0, 90.0),
    block(0.0, -125.0, 18.0, 90.0),
    // Four quadrant islands breaking direct spawn-to-spawn sightlines.
    block(-245.0, 135.0, 68.0, 22.0),
    block(245.0, 135.0, 68.0, 22.0),
    block(-245.0, -135.0, 68.0, 22.0),
    block(245.0, -135.0, 68.0, 22.0),
    // Four outer flank posts sheltering perimeter approaches.
    block(-375.0, 110.0, 22.0, 64.0),
    block(375.0, 110.0, 22.0, 64.0),
    block(-375.0, -110.0, 22.0, 64.0),
    block(375.0, -110.0, 22.0, 64.0),
];

const CROSSROADS_PICKUPS: [Vec2; 4] = [
    Vec2::new(0.0, 44.0),
    Vec2::new(0.0, -44.0),
    Vec2::new(-58.0, 0.0),
    Vec2::new(58.0, 0.0),
];

/// Four-room corridor arena meeting at an open central crossroads.
pub const CROSSROADS: ArenaLayout = ArenaLayout {
    cover: &CROSSROADS_COVER,
    pickup_spots: &CROSSROADS_PICKUPS,
    image: "minigames/shootout/crossroads.png",
    thumbnail: "minigames/shootout/crossroads_thumbnail.png",
};

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bevy::math::{Rect, Vec2};

    use super::ArenaId;
    use crate::minigames::shootout::config::{
        ARENA_HALF_HEIGHT, ARENA_HALF_WIDTH, GUNNER_RADIUS, PICKUP_RADIUS,
        SAFE_ZONE_MIN_HALF_HEIGHT, SAFE_ZONE_MIN_HALF_WIDTH, SPAWNS,
    };

    #[test]
    fn arena_parses_from_setting_with_safe_default() {
        for (index, id) in ArenaId::ALL.into_iter().enumerate() {
            assert_eq!(ArenaId::from_setting(index as u32), id);
            assert!(!id.name().is_empty());
        }
        assert_eq!(ArenaId::from_setting(99), ArenaId::Classic);
    }

    #[test]
    fn every_arena_has_valid_cover_spawns_pickups_and_safe_zone_corridors() {
        let floor =
            Rect::from_center_half_size(Vec2::ZERO, Vec2::new(ARENA_HALF_WIDTH, ARENA_HALF_HEIGHT));
        let safe_zone = Rect::from_center_half_size(
            Vec2::ZERO,
            Vec2::new(SAFE_ZONE_MIN_HALF_WIDTH, SAFE_ZONE_MIN_HALF_HEIGHT),
        );
        let pickup_clearance = PICKUP_RADIUS + GUNNER_RADIUS;

        for id in ArenaId::ALL {
            let layout = id.layout();
            assert!(!layout.cover.is_empty(), "{id:?} has no cover");
            assert!(!layout.pickup_spots.is_empty(), "{id:?} has no pickups");

            // Every cover block sits strictly inside the playable floor.
            for &block in layout.cover {
                assert!(
                    floor.contains(block.min) && floor.contains(block.max),
                    "{id:?}: cover {block:?} reaches past the border wall"
                );
            }

            // Every layout is symmetric across both axes so no spawn or team is favoured.
            for &block in layout.cover {
                for flip in [Vec2::new(-1.0, 1.0), Vec2::new(1.0, -1.0)] {
                    let mirrored = Rect::from_corners(block.min * flip, block.max * flip);
                    assert!(
                        layout.cover.iter().any(|candidate| {
                            candidate.min.distance(mirrored.min) < 1e-3
                                && candidate.max.distance(mirrored.max) < 1e-3
                        }),
                        "{id:?}: cover {block:?} is missing its mirror {mirrored:?}"
                    );
                }
            }

            // Every spawn has room for a gunner without overlapping cover.
            for spawn in SPAWNS {
                assert!(
                    spawn.x.abs() + GUNNER_RADIUS <= ARENA_HALF_WIDTH
                        && spawn.y.abs() + GUNNER_RADIUS <= ARENA_HALF_HEIGHT,
                    "{id:?}: spawn {spawn} is outside the arena"
                );
                for &block in layout.cover {
                    assert!(
                        !block.inflate(GUNNER_RADIUS).contains(spawn),
                        "{id:?}: spawn {spawn} overlaps cover {block:?}"
                    );
                }
            }

            // Every pickup spot sits cleanly on open floor inside the final sudden-death zone.
            for &spot in layout.pickup_spots {
                assert!(
                    safe_zone.contains(spot),
                    "{id:?}: pickup spot {spot} lies outside minimum safe zone"
                );
                assert!(
                    spot.x.abs() + pickup_clearance <= ARENA_HALF_WIDTH
                        && spot.y.abs() + pickup_clearance <= ARENA_HALF_HEIGHT,
                    "{id:?}: pickup spot {spot} is too close to the border wall"
                );
                for &block in layout.cover {
                    assert!(
                        !block.inflate(pickup_clearance).contains(spot),
                        "{id:?}: pickup spot {spot} is too close to cover {block:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_arena_art_and_thumbnail_exists() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for id in ArenaId::ALL {
            let layout = id.layout();
            assert!(
                assets.join(layout.image).is_file(),
                "{} is missing",
                layout.image
            );
            assert!(
                assets.join(layout.thumbnail).is_file(),
                "{} is missing",
                layout.thumbnail
            );
        }
    }
}
