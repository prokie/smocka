//! The 24-tile branching floating-island board graph: tile positions, tile types, directed edges,
//! and Power Battery Station candidate tiles.

use bevy::math::Vec2;
use serde::{Deserialize, Serialize};

/// Total number of tiles on the island board.
pub const TILE_COUNT: usize = 24;

/// What happens when a player lands on a tile at the end of their roll.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    /// Start plaza: safe space that awards a small bolt bonus and heals HP when landed on.
    Start,
    /// Safe path or junction tile with no bonus or penalty.
    Neutral,
    /// Awards bonus bolts.
    BonusBolts,
    /// Deducts bolts (clamped at zero).
    LoseBolts,
    /// Grants a random board item (or bonus bolts if the player's bag is full).
    Item,
    /// Deals HP damage, knocking the player out if their HP reaches zero.
    Damage,
    /// Triggers a random mystery event (jackpot, pickpocket, bolt rain, or heist).
    Mystery,
}

/// One space on the 3D island board.
#[derive(Clone, Copy, Debug)]
pub struct Tile {
    /// Index in [`all_tiles`], `0..TILE_COUNT`.
    pub id: u8,
    /// Horizontal `(x, z)` coordinates on the island plateau, in metres.
    pub position: Vec2,
    /// What happens when a player ends their movement here.
    pub kind: TileKind,
    /// Directed outgoing edges. A junction has 2 entries ordered screen-left (`-X`) first,
    /// screen-right (`+X`) second.
    pub next: &'static [u8],
    /// Short display labels for each outgoing edge at a junction (empty for 1-edge tiles).
    pub branch_labels: &'static [&'static str],
}

/// Tiles where the Power Battery Station may spawn (spread across the outer ring and both
/// shortcuts, never on tile `0`).
pub const BATTERY_TILES: &[u8] = &[5, 7, 9, 13, 15, 19, 22];

/// The 24-tile floating island: an 18-tile outer ring (`0..18`) plus two 3-tile inner shortcuts
/// (`18..21` from junction `3` to `9`, and `21..24` from junction `12` to `0`).
const ISLAND_TILES: [Tile; TILE_COUNT] = [
    // Outer ring (18 tiles, clockwise from South around an ellipse rx=11.5, rz=9.0).
    Tile {
        id: 0,
        position: Vec2::new(0.0, 9.0),
        kind: TileKind::Start,
        next: &[1],
        branch_labels: &[],
    },
    Tile {
        id: 1,
        position: Vec2::new(-3.93, 8.46),
        kind: TileKind::BonusBolts,
        next: &[2],
        branch_labels: &[],
    },
    Tile {
        id: 2,
        position: Vec2::new(-7.39, 6.89),
        kind: TileKind::Item,
        next: &[3],
        branch_labels: &[],
    },
    Tile {
        id: 3,
        position: Vec2::new(-9.96, 4.50),
        kind: TileKind::Neutral,
        next: &[4, 18],
        branch_labels: &["Outer", "Shortcut"],
    },
    Tile {
        id: 4,
        position: Vec2::new(-11.33, 1.56),
        kind: TileKind::Damage,
        next: &[5],
        branch_labels: &[],
    },
    Tile {
        id: 5,
        position: Vec2::new(-11.33, -1.56),
        kind: TileKind::BonusBolts,
        next: &[6],
        branch_labels: &[],
    },
    Tile {
        id: 6,
        position: Vec2::new(-9.96, -4.50),
        kind: TileKind::Mystery,
        next: &[7],
        branch_labels: &[],
    },
    Tile {
        id: 7,
        position: Vec2::new(-7.39, -6.89),
        kind: TileKind::Item,
        next: &[8],
        branch_labels: &[],
    },
    Tile {
        id: 8,
        position: Vec2::new(-3.93, -8.46),
        kind: TileKind::Neutral,
        next: &[9],
        branch_labels: &[],
    },
    Tile {
        id: 9,
        position: Vec2::new(0.0, -9.0),
        kind: TileKind::BonusBolts,
        next: &[10],
        branch_labels: &[],
    },
    Tile {
        id: 10,
        position: Vec2::new(3.93, -8.46),
        kind: TileKind::Item,
        next: &[11],
        branch_labels: &[],
    },
    Tile {
        id: 11,
        position: Vec2::new(7.39, -6.89),
        kind: TileKind::LoseBolts,
        next: &[12],
        branch_labels: &[],
    },
    Tile {
        id: 12,
        position: Vec2::new(9.96, -4.50),
        kind: TileKind::Neutral,
        next: &[21, 13],
        branch_labels: &["Shortcut", "Outer"],
    },
    Tile {
        id: 13,
        position: Vec2::new(11.33, -1.56),
        kind: TileKind::BonusBolts,
        next: &[14],
        branch_labels: &[],
    },
    Tile {
        id: 14,
        position: Vec2::new(11.33, 1.56),
        kind: TileKind::Damage,
        next: &[15],
        branch_labels: &[],
    },
    Tile {
        id: 15,
        position: Vec2::new(9.96, 4.50),
        kind: TileKind::Item,
        next: &[16],
        branch_labels: &[],
    },
    Tile {
        id: 16,
        position: Vec2::new(7.39, 6.89),
        kind: TileKind::Neutral,
        next: &[17],
        branch_labels: &[],
    },
    Tile {
        id: 17,
        position: Vec2::new(3.93, 8.46),
        kind: TileKind::BonusBolts,
        next: &[0],
        branch_labels: &[],
    },
    // Shortcut A (3 tiles, cutting from tile 3 across the NW interior to tile 9).
    Tile {
        id: 18,
        position: Vec2::new(-7.2, 1.4),
        kind: TileKind::BonusBolts,
        next: &[19],
        branch_labels: &[],
    },
    Tile {
        id: 19,
        position: Vec2::new(-4.8, -2.0),
        kind: TileKind::Mystery,
        next: &[20],
        branch_labels: &[],
    },
    Tile {
        id: 20,
        position: Vec2::new(-2.5, -5.5),
        kind: TileKind::Damage,
        next: &[9],
        branch_labels: &[],
    },
    // Shortcut B (3 tiles, cutting from tile 12 across the SE interior to tile 0).
    Tile {
        id: 21,
        position: Vec2::new(7.2, -1.4),
        kind: TileKind::BonusBolts,
        next: &[22],
        branch_labels: &[],
    },
    Tile {
        id: 22,
        position: Vec2::new(4.8, 2.0),
        kind: TileKind::Mystery,
        next: &[23],
        branch_labels: &[],
    },
    Tile {
        id: 23,
        position: Vec2::new(2.5, 5.5),
        kind: TileKind::Damage,
        next: &[0],
        branch_labels: &[],
    },
];

/// Every tile on the board, indexed by [`Tile::id`].
pub fn all_tiles() -> &'static [Tile; TILE_COUNT] {
    &ISLAND_TILES
}

/// Look up tile `id` (clamped modulo [`TILE_COUNT`]).
pub fn tile(id: u8) -> &'static Tile {
    &ISLAND_TILES[usize::from(id) % TILE_COUNT]
}

/// Find a tile whose outgoing edges lead directly into `target` (preferring lower-indexed
/// outer-ring tiles when multiple paths merge).
pub fn tile_before(target: u8) -> u8 {
    ISLAND_TILES
        .iter()
        .find(|entry| entry.next.contains(&target))
        .map_or(0, |entry| entry.id)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::{BATTERY_TILES, TILE_COUNT, all_tiles, tile, tile_before};

    #[test]
    fn every_tile_has_valid_id_edges_and_branch_labels() {
        for (index, entry) in all_tiles().iter().enumerate() {
            assert_eq!(usize::from(entry.id), index);
            assert!(
                (1..=2).contains(&entry.next.len()),
                "tile {} has {} outgoing edges",
                entry.id,
                entry.next.len()
            );
            for &next_id in entry.next {
                assert!(usize::from(next_id) < TILE_COUNT);
                assert_ne!(next_id, entry.id, "tile {} self-loops", entry.id);
            }
            if entry.next.len() > 1 {
                assert_eq!(entry.branch_labels.len(), entry.next.len());
                // Branch 0 is physically to the left (-X) of branch 1 (+X).
                let left = tile(entry.next[0]).position.x;
                let right = tile(entry.next[1]).position.x;
                assert!(
                    left < right,
                    "junction {} branch 0 (x={left}) should be left of branch 1 (x={right})",
                    entry.id
                );
            }
        }
    }

    #[test]
    fn the_board_graph_is_strongly_connected() {
        for start in 0..TILE_COUNT as u8 {
            let mut visited = [false; TILE_COUNT];
            let mut queue = VecDeque::from([start]);
            visited[usize::from(start)] = true;
            while let Some(current) = queue.pop_front() {
                for &next_id in tile(current).next {
                    if !visited[usize::from(next_id)] {
                        visited[usize::from(next_id)] = true;
                        queue.push_back(next_id);
                    }
                }
            }
            assert!(
                visited.iter().all(|&seen| seen),
                "tile {start} cannot reach every other tile"
            );
        }
    }

    #[test]
    fn tiles_are_well_spaced_and_battery_candidates_are_valid() {
        let tiles = all_tiles();
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                let dist = a.position.distance(b.position);
                assert!(
                    dist >= 2.8,
                    "tiles {} and {} are too close ({dist:.2}m)",
                    a.id,
                    b.id
                );
            }
        }
        assert!(!BATTERY_TILES.is_empty());
        for &id in BATTERY_TILES {
            assert!(usize::from(id) < TILE_COUNT);
            assert_ne!(id, 0, "battery station should not spawn on Start");
        }
    }

    #[test]
    fn every_tile_has_a_valid_predecessor() {
        for id in 0..TILE_COUNT as u8 {
            let prev = tile_before(id);
            assert!(
                tile(prev).next.contains(&id),
                "tile_before({id}) = {prev} does not lead into {id}"
            );
        }
    }
}
