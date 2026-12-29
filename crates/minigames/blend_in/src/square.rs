//! The town square everyone walks about on: how large it is, what's in the way, where errands are
//! run, where newcomers arrive, and which trees hide who's under them.
//!
//! Points are over the ground, as (x, z) with the middle of the square at the origin. `+z` is down
//! the screen, towards the camera.

use std::sync::LazyLock;

use bevy::prelude::*;
use rand::{Rng, RngExt};
use serde::{Deserialize, Serialize};

use super::config::{FIGURE_HEIGHT, FIGURE_RADIUS};

/// Half the size of the square.
pub const HALF_SIZE: Vec2 = Vec2::new(10.5, 6.5);

/// Where everyone sees the square from. It never moves, so it decides what the trees hide.
pub const CAMERA_EYE: Vec3 = Vec3::new(0.0, 15.5, 14.2);

/// How far beyond an obstacle people plan to walk round it.
const BERTH: f32 = 0.16;
/// How near to an obstacle's edge the ways they plan come at most.
const PLANNED_REACH: f32 = FIGURE_RADIUS + BERTH * 0.25;
/// How often a walkable spot is looked for before giving up on one with room around it.
const TRIES: usize = 60;

/// Something people can't walk through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Obstacle {
    Round { at: Vec2, radius: f32 },
    Block { at: Vec2, half: Vec2 },
}

impl Obstacle {
    /// The nearest point to `at` that's at least `reach` from it. What stands right by the edge of
    /// the square is a [`Block`](Self::Block), as nobody is pushed out over the edge by one.
    fn push_out(self, at: Vec2, reach: f32) -> Vec2 {
        match self {
            Self::Round { at: middle, radius } => {
                let (off, near) = (at - middle, radius + reach);
                if off.length_squared() >= near * near {
                    return at;
                }
                middle + off.try_normalize().unwrap_or(Vec2::Y) * near
            }
            Self::Block { at: middle, half } => {
                let (off, near) = (at - middle, half + reach);
                if (near - off.abs()).min_element() <= 0.0 {
                    return at;
                }
                let sides = [
                    Vec2::new(middle.x - near.x, at.y),
                    Vec2::new(middle.x + near.x, at.y),
                    Vec2::new(at.x, middle.y - near.y),
                    Vec2::new(at.x, middle.y + near.y),
                ];
                let inside = HALF_SIZE - FIGURE_RADIUS;
                sides
                    .into_iter()
                    .filter(|side| side.abs().cmple(inside).all())
                    .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
                    .unwrap_or(at)
            }
        }
    }

    /// The most that `at` is out of reach by: see [`push_out`](Self::push_out). Negative inside.
    fn gap(self, at: Vec2) -> f32 {
        match self {
            Self::Round { at: middle, radius } => at.distance(middle) - radius,
            Self::Block { at: middle, half } => ((at - middle).abs() - half).max_element(),
        }
    }

    /// Whether walking straight from `from` to `to` comes nearer to it than `reach`.
    fn blocks(self, from: Vec2, to: Vec2, reach: f32) -> bool {
        let way = to - from;
        match self {
            Self::Round { at, radius } => {
                let share = ((at - from).dot(way) / way.length_squared().max(1e-6)).clamp(0.0, 1.0);
                (from + way * share).distance(at) < radius + reach
            }
            Self::Block { at, half } => {
                let (near, start) = (half + reach, from - at);
                // Where the line is inside, along each axis.
                let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
                for (start, way, near) in [(start.x, way.x, near.x), (start.y, way.y, near.y)] {
                    if way.abs() < 1e-6 {
                        if start.abs() >= near {
                            return false;
                        }
                        continue;
                    }
                    let (a, b) = ((-near - start) / way, (near - start) / way);
                    enter = enter.max(a.min(b));
                    leave = leave.min(a.max(b));
                }
                enter < leave
            }
        }
    }

    /// Points around it, `reach` away, that together lead all the way round.
    fn corners(self, reach: f32) -> Vec<Vec2> {
        match self {
            Self::Round { at, radius } => {
                const SIDES: u32 = 8;
                let turn = std::f32::consts::TAU / SIDES as f32;
                // Far enough out for the straight lines between them to stay clear of it.
                let out = (radius + reach) / (turn * 0.5).cos();
                (0..SIDES)
                    .map(|side| at + Vec2::from_angle(side as f32 * turn) * out)
                    .collect()
            }
            Self::Block { at, half } => [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|side| at + Vec2::from(side) * (half + reach))
                .to_vec(),
        }
    }
}

/// A tree on the square. Its crown hides whoever is behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tree {
    pub at: Vec2,
    /// Half the size of its crown, and how high up its middle is.
    pub crown: Vec3,
    pub crown_height: f32,
}

const CROWN: Vec3 = Vec3::new(1.5, 0.95, 1.5);
const CROWN_HEIGHT: f32 = 3.0;
/// Radius of a tree's trunk.
pub const TRUNK_RADIUS: f32 = 0.22;

const fn tree(x: f32, z: f32) -> Tree {
    Tree {
        at: Vec2::new(x, z),
        crown: CROWN,
        crown_height: CROWN_HEIGHT,
    }
}

pub const TREES: [Tree; 4] = [
    tree(-4.5, 3.7),
    tree(4.3, 4.3),
    tree(-3.7, -1.0),
    tree(3.8, -1.3),
];

/// What else stands on the square.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FurnitureKind {
    Bench,
    CafeTable,
    FruitCart,
    Lamp,
}

/// Something on the square that's only in the way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Furniture {
    pub kind: FurnitureKind,
    pub at: Vec2,
    /// Which way it faces. One of the four directions along the axes.
    pub faces: Vec2,
}

const fn furniture(kind: FurnitureKind, x: f32, z: f32, faces: Vec2) -> Furniture {
    Furniture {
        kind,
        at: Vec2::new(x, z),
        faces,
    }
}

pub const FURNITURE: [Furniture; 10] = [
    furniture(FurnitureKind::Bench, 0.0, -5.95, Vec2::Y),
    furniture(FurnitureKind::Bench, -10.05, 4.8, Vec2::X),
    furniture(FurnitureKind::CafeTable, -7.4, 5.4, Vec2::Y),
    furniture(FurnitureKind::CafeTable, 6.9, 5.5, Vec2::Y),
    furniture(FurnitureKind::FruitCart, 9.9, 5.1, Vec2::NEG_X),
    furniture(FurnitureKind::Lamp, -4.7, -6.2, Vec2::Y),
    furniture(FurnitureKind::Lamp, 4.7, -6.2, Vec2::Y),
    furniture(FurnitureKind::Lamp, -6.2, 0.9, Vec2::Y),
    furniture(FurnitureKind::Lamp, 5.5, 0.9, Vec2::Y),
    furniture(FurnitureKind::Lamp, 2.6, 6.2, Vec2::Y),
];

impl FurnitureKind {
    /// Half its size, across the way it faces and along it.
    pub const fn half(self) -> Vec2 {
        match self {
            Self::Bench => Vec2::new(0.9, 0.3),
            Self::CafeTable => Vec2::new(0.8, 0.55),
            Self::FruitCart => Vec2::new(0.95, 0.5),
            Self::Lamp => Vec2::new(0.12, 0.12),
        }
    }
}

impl Furniture {
    /// The room it takes up.
    pub fn obstacle(self) -> Obstacle {
        let half = self.kind.half();
        Obstacle::Block {
            at: self.at,
            half: if self.faces.x.abs() > 0.5 {
                half.yx()
            } else {
                half
            },
        }
    }
}

/// Radius of the fountain's basin.
pub const FOUNTAIN_RADIUS: f32 = 1.4;
/// Half the size of the bakery's and the flower stall's counters.
pub const STALL_HALF: Vec2 = Vec2::new(1.5, 0.6);
/// Half the size of the notice board, which faces the square from the left.
pub const BOARD_HALF: Vec2 = Vec2::new(0.12, 1.05);
/// Radius of the statue's plinth.
pub const PLINTH_RADIUS: f32 = 0.8;
/// Half the size of the postbox.
pub const POSTBOX_HALF: f32 = 0.32;

/// Somewhere to run an errand.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stop {
    Fountain,
    Bakery,
    Flowers,
    NoticeBoard,
    Statue,
    Postbox,
}

impl Stop {
    pub const ALL: [Self; 6] = [
        Self::Fountain,
        Self::Bakery,
        Self::Flowers,
        Self::NoticeBoard,
        Self::Statue,
        Self::Postbox,
    ];

    /// What's there, for "at the …".
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fountain => "fountain",
            Self::Bakery => "bakery",
            Self::Flowers => "flower stall",
            Self::NoticeBoard => "notice board",
            Self::Statue => "statue",
            Self::Postbox => "postbox",
        }
    }

    /// What someone goes there for.
    pub const fn errand(self) -> &'static str {
        match self {
            Self::Fountain => "Make a wish at the fountain",
            Self::Bakery => "Buy bread at the bakery",
            Self::Flowers => "Smell the flowers at the stall",
            Self::NoticeBoard => "Read the notice board",
            Self::Statue => "Admire the statue",
            Self::Postbox => "Post a letter in the postbox",
        }
    }

    /// The thing itself, which is in the way.
    pub const fn obstacle(self) -> Obstacle {
        match self {
            Self::Fountain => Obstacle::Round {
                at: Vec2::new(0.0, -0.4),
                radius: FOUNTAIN_RADIUS,
            },
            Self::Bakery => Obstacle::Block {
                at: Vec2::new(-7.2, -5.6),
                half: STALL_HALF,
            },
            Self::Flowers => Obstacle::Block {
                at: Vec2::new(7.2, -5.6),
                half: STALL_HALF,
            },
            Self::NoticeBoard => Obstacle::Block {
                at: Vec2::new(-9.9, 1.9),
                half: BOARD_HALF,
            },
            Self::Statue => Obstacle::Round {
                at: Vec2::new(8.2, 1.9),
                radius: PLINTH_RADIUS,
            },
            Self::Postbox => Obstacle::Block {
                at: Vec2::new(0.0, 5.7),
                half: Vec2::splat(POSTBOX_HALF),
            },
        }
    }

    /// Where the thing itself is.
    pub const fn landmark(self) -> Vec2 {
        match self.obstacle() {
            Obstacle::Round { at, .. } | Obstacle::Block { at, .. } => at,
        }
    }

    /// The circle to stand in to run an errand here: its middle and radius.
    pub const fn spot(self) -> (Vec2, f32) {
        match self {
            Self::Fountain => (self.landmark(), 2.7),
            Self::Bakery => (Vec2::new(-7.2, -4.1), 1.5),
            Self::Flowers => (Vec2::new(7.2, -4.1), 1.5),
            Self::NoticeBoard => (Vec2::new(-8.6, 1.9), 1.4),
            Self::Statue => (self.landmark(), 2.1),
            Self::Postbox => (Vec2::new(0.0, 5.0), 1.4),
        }
    }

    /// Whether someone at `at` can run an errand here.
    pub fn is_at(self, at: Vec2) -> bool {
        let (middle, radius) = self.spot();
        at.distance_squared(middle) <= radius * radius
    }

    /// The stop someone at `at` can run an errand at, if any.
    pub fn around(at: Vec2) -> Option<Self> {
        Self::ALL.into_iter().find(|stop| stop.is_at(at))
    }

    /// Somewhere to stand to run an errand here, not right at the edge.
    pub fn random_spot(self, rng: &mut impl Rng) -> Vec2 {
        let (middle, radius) = self.spot();
        for _ in 0..TRIES {
            let out = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU))
                * (radius - 0.4)
                * rng.random_range(0.0_f32..1.0).sqrt();
            if is_walkable(middle + out) {
                return middle + out;
            }
        }
        keep_walkable(middle)
    }
}

/// An archway in the wall round the square, which newcomers walk in through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    /// The middle of the archway, on the edge of the square.
    pub at: Vec2,
    /// Which way it leads out.
    pub out: Vec2,
}

/// Half the width of an archway, and how deep it is.
pub const GATE_HALF_WIDTH: f32 = 0.95;
pub const GATE_DEPTH: f32 = 1.9;

pub const GATES: [Gate; 4] = [
    Gate {
        at: Vec2::new(-HALF_SIZE.x, -2.1),
        out: Vec2::NEG_X,
    },
    Gate {
        at: Vec2::new(-3.0, -HALF_SIZE.y),
        out: Vec2::NEG_Y,
    },
    Gate {
        at: Vec2::new(3.0, -HALF_SIZE.y),
        out: Vec2::NEG_Y,
    },
    Gate {
        at: Vec2::new(HALF_SIZE.x, -2.1),
        out: Vec2::X,
    },
];

impl Gate {
    /// Where newcomers start, out of sight in the archway.
    pub fn threshold(self) -> Vec2 {
        self.at + self.out * (GATE_DEPTH - FIGURE_RADIUS)
    }

    /// Where people line up to walk out, and walk to first when they come in.
    fn front(self) -> Vec2 {
        self.at - self.out * (2.0 * FIGURE_RADIUS)
    }

    /// Whether `at` is in the archway rather than on the square.
    fn holds(self, at: Vec2) -> bool {
        let off = at - self.at;
        off.dot(self.out) > -FIGURE_RADIUS && off.dot(self.out.perp()).abs() < GATE_HALF_WIDTH
    }

    /// Whether someone at `at` can walk straight into the archway.
    fn is_lined_up(self, at: Vec2) -> bool {
        (at - self.at).dot(self.out.perp()).abs() < (GATE_HALF_WIDTH - FIGURE_RADIUS) * 0.75
    }

    /// The nearest place to `at` in the archway where someone fits.
    fn nearest(self, at: Vec2) -> Vec2 {
        let (off, side) = (at - self.at, self.out.perp());
        // From a little way into the square.
        let along = off
            .dot(self.out)
            .clamp(-FIGURE_RADIUS, GATE_DEPTH - FIGURE_RADIUS);
        let room = GATE_HALF_WIDTH - FIGURE_RADIUS;
        self.at + self.out * along + side * off.dot(side).clamp(-room, room)
    }
}

/// Everything in the way on the square.
pub fn obstacles() -> impl Iterator<Item = Obstacle> {
    Stop::ALL
        .into_iter()
        .map(Stop::obstacle)
        .chain(TREES.into_iter().map(|tree| Obstacle::Round {
            at: tree.at,
            radius: TRUNK_RADIUS,
        }))
        .chain(FURNITURE.into_iter().map(Furniture::obstacle))
}

/// The nearest place to `at` that's on the square or in an archway.
fn keep_inside(at: Vec2) -> Vec2 {
    let half = HALF_SIZE - FIGURE_RADIUS;
    let on_square = at.clamp(-half, half);
    GATES
        .into_iter()
        .map(|gate| gate.nearest(at))
        .fold(on_square, |best, nearest| {
            if nearest.distance_squared(at) < best.distance_squared(at) {
                nearest
            } else {
                best
            }
        })
}

/// The nearest place to `at` where someone fits. A pure function of `at`, so every peer keeps them
/// in the same place.
pub fn keep_walkable(at: Vec2) -> Vec2 {
    let clear = obstacles().fold(keep_inside(at), |at, obstacle| {
        obstacle.push_out(at, FIGURE_RADIUS)
    });
    keep_inside(clear)
}

/// Whether someone fits at `at`.
pub fn is_walkable(at: Vec2) -> bool {
    keep_walkable(at).distance_squared(at) < 1e-6
}

/// Whether someone can walk straight from `from` to `to` without coming nearer to anything than
/// `reach`, or than they are or will be anyway.
fn is_clear(from: Vec2, to: Vec2, reach: f32) -> bool {
    !obstacles().any(|obstacle| {
        let anyway = obstacle.gap(from).min(obstacle.gap(to)) - 0.01;
        obstacle.blocks(from, to, reach.min(anyway))
    })
}

/// Whether nothing is in the way of someone walking straight from `from` to `to`.
pub fn is_way_clear(from: Vec2, to: Vec2) -> bool {
    is_clear(from, to, PLANNED_REACH)
}

/// The corners of everything on the square, and how far it is from each to each other one on foot.
/// Nothing on it ever moves, so this is only worked out once.
struct Paths {
    corners: Vec<Vec2>,
    /// By the index of one corner and then of the other. Infinite if there's no way.
    distances: Vec<Vec<f32>>,
}

static PATHS: LazyLock<Paths> = LazyLock::new(|| {
    let corners: Vec<Vec2> = obstacles()
        .flat_map(|obstacle| obstacle.corners(FIGURE_RADIUS + BERTH))
        .filter(|corner| is_walkable(*corner))
        .collect();
    let mut distances: Vec<Vec<f32>> = corners
        .iter()
        .map(|from| {
            let straight = |to: &Vec2| {
                if is_way_clear(*from, *to) {
                    from.distance(*to)
                } else {
                    f32::INFINITY
                }
            };
            corners.iter().map(straight).collect()
        })
        .collect();
    for via in 0..corners.len() {
        let onward = distances[via].clone();
        for row in &mut distances {
            let there = row[via];
            for (distance, onward) in row.iter_mut().zip(&onward) {
                *distance = distance.min(there + onward);
            }
        }
    }
    Paths { corners, distances }
});

/// Where to walk first from `from` to get to `to`: straight there, or to the first corner of the
/// shortest way round what's between them. In and out of an archway, that's straight through it.
pub fn way_round(from: Vec2, to: Vec2) -> Vec2 {
    let gate_of = |at: Vec2| GATES.into_iter().find(|gate| gate.holds(at));
    match (gate_of(from), gate_of(to)) {
        (Some(gate), other) if other != Some(gate) => gate.front(),
        (None, Some(gate)) if !gate.is_lined_up(from) => way_over_square(from, gate.front()),
        _ => way_over_square(from, to),
    }
}

/// The same between two places on the square.
fn way_over_square(from: Vec2, to: Vec2) -> Vec2 {
    /// Corners nearer than this are where they already are.
    const HERE: f32 = 0.46;
    if is_way_clear(from, to) {
        return to;
    }
    let Paths { corners, distances } = &*PATHS;
    let last: Vec<(usize, f32)> = corners
        .iter()
        .enumerate()
        .filter(|(_, corner)| is_way_clear(**corner, to))
        .map(|(index, corner)| (index, corner.distance(to)))
        .collect();
    corners
        .iter()
        .zip(distances)
        .filter(|(corner, _)| from.distance(**corner) > HERE && is_way_clear(from, **corner))
        .map(|(corner, onward)| {
            let rest = last
                .iter()
                .map(|(index, left)| onward[*index] + left)
                .fold(f32::INFINITY, f32::min);
            (*corner, from.distance(*corner) + rest)
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map_or(to, |(corner, _)| corner)
}

/// A random place on the square where someone fits.
pub fn random_spot(rng: &mut impl Rng) -> Vec2 {
    let half = HALF_SIZE - 0.8;
    for _ in 0..TRIES {
        let at = Vec2::new(
            rng.random_range(-half.x..half.x),
            rng.random_range(-half.y..half.y),
        );
        if is_walkable(at) {
            return at;
        }
    }
    keep_walkable(Vec2::new(0.0, 3.0))
}

/// `count` random places to start, with room between them as long as there is any.
pub fn random_spots(count: usize, rng: &mut impl Rng) -> Vec<Vec2> {
    const ROOM: f32 = 1.15;
    let mut spots: Vec<Vec2> = Vec::with_capacity(count);
    for _ in 0..count {
        let mut spot = random_spot(rng);
        for _ in 0..TRIES {
            if spots.iter().all(|other| other.distance(spot) >= ROOM) {
                break;
            }
            spot = random_spot(rng);
        }
        spots.push(spot);
    }
    spots
}

/// Whether a tree's crown is between the camera and someone at `at`, so nobody sees them.
pub fn is_hidden(at: Vec2) -> bool {
    let chest = Vec3::new(at.x, FIGURE_HEIGHT * 0.6, at.y);
    TREES.into_iter().any(|tree| {
        // In a space where the crown is a ball of radius 1 around the origin.
        let middle = Vec3::new(tree.at.x, tree.crown_height, tree.at.y);
        let (from, to) = (
            (chest - middle) / tree.crown,
            (CAMERA_EYE - middle) / tree.crown,
        );
        let way = to - from;
        let share = (-from.dot(way) / way.length_squared()).clamp(0.0, 1.0);
        (from + way * share).length_squared() < 1.0
    })
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::{
        CAMERA_EYE, FIGURE_RADIUS, GATES, HALF_SIZE, Obstacle, Stop, TREES, is_clear, is_hidden,
        is_walkable, keep_walkable, obstacles, random_spot, random_spots, way_round,
    };

    #[test]
    fn everywhere_someone_is_kept_is_walkable() {
        for x in -60..=60 {
            for z in -45..=45 {
                let kept = keep_walkable(Vec2::new(x as f32, z as f32) * 0.25);
                assert!(is_walkable(kept), "{x}, {z} -> {kept}");
                for obstacle in obstacles() {
                    let out = obstacle.push_out(kept, FIGURE_RADIUS - 1e-3);
                    assert_eq!(out, kept, "{kept} is inside {obstacle:?}");
                }
            }
        }
    }

    #[test]
    fn nobody_leaves_the_square_but_through_an_archway() {
        assert!(keep_walkable(Vec2::new(0.0, 99.0)).y < HALF_SIZE.y);
        assert!(keep_walkable(Vec2::new(-12.0, 0.8)).x > -HALF_SIZE.x);
        for gate in GATES {
            assert!(is_walkable(gate.threshold()), "{gate:?}");
            assert!(is_walkable(gate.at), "{gate:?}");
            assert!(gate.threshold().abs().cmpgt(HALF_SIZE).any());
            // And there's a wall beside it.
            assert!(!is_walkable(gate.at + gate.out.perp() * 1.5));
        }
    }

    #[test]
    fn stops_have_room_to_stand_and_do_not_overlap() {
        let mut rng = StdRng::seed_from_u64(1);
        for stop in Stop::ALL {
            for _ in 0..200 {
                let spot = stop.random_spot(&mut rng);
                assert!(is_walkable(spot) && stop.is_at(spot), "{stop:?} {spot}");
                assert_eq!(Stop::around(spot), Some(stop));
            }
            for other in Stop::ALL {
                let ((a, near), (b, far)) = (stop.spot(), other.spot());
                assert!(
                    stop == other || a.distance(b) > near + far,
                    "{stop:?} {other:?}"
                );
            }
        }
    }

    #[test]
    fn lines_know_what_they_cross() {
        let round = Obstacle::Round {
            at: Vec2::ZERO,
            radius: 1.0,
        };
        let block = Obstacle::Block {
            at: Vec2::ZERO,
            half: Vec2::ONE,
        };
        for obstacle in [round, block] {
            let line = |z: f32| (Vec2::new(-5.0, z), Vec2::new(5.0, z));
            let (from, to) = line(0.0);
            assert!(obstacle.blocks(from, to, 0.0));
            assert!(!obstacle.blocks(from, from + Vec2::X, 0.0), "stops short");
            let (from, to) = line(1.2);
            assert!(!obstacle.blocks(from, to, 0.1));
            assert!(obstacle.blocks(from, to, 0.3));
        }
    }

    #[test]
    fn there_is_a_way_from_anywhere_to_anywhere() {
        let mut rng = StdRng::seed_from_u64(2);
        for _ in 0..2_000 {
            let (from, to) = (random_spot(&mut rng), random_spot(&mut rng));
            let (mut at, mut legs) = (from, 0);
            while at != to {
                at = way_round(at, to);
                assert!(is_walkable(at));
                legs += 1;
                assert!(legs < 10, "going in circles from {from} to {to}");
            }
        }
        // Straight if nothing is in the way, and not if the fountain is.
        assert!(is_clear(Vec2::new(-2.0, 3.0), Vec2::new(2.0, 3.0), 0.4));
        let (left, right) = (Vec2::new(-3.0, -0.4), Vec2::new(3.0, -0.4));
        assert_ne!(way_round(left, right), right);
    }

    #[test]
    fn people_start_apart_from_each_other() {
        let spots = random_spots(40, &mut StdRng::seed_from_u64(3));
        for (index, spot) in spots.iter().enumerate() {
            assert!(is_walkable(*spot));
            for other in &spots[index + 1..] {
                assert!(spot.distance(*other) > 2.0 * FIGURE_RADIUS);
            }
        }
    }

    #[test]
    fn trees_hide_whoever_is_behind_them_but_no_whole_stop() {
        for tree in TREES {
            // The camera looks down over their crowns, so that's a few steps further away from it.
            let away = (tree.at - CAMERA_EYE.xz()).normalize();
            assert!(is_hidden(tree.at + away * 2.2), "{tree:?}");
            assert!(!is_hidden(tree.at - away * 0.6), "{tree:?}");
        }
        let mut rng = StdRng::seed_from_u64(4);
        for stop in Stop::ALL {
            let hidden = (0..300)
                .filter(|_| is_hidden(stop.random_spot(&mut rng)))
                .count();
            assert!(hidden < 60, "{stop:?}: {hidden} of 300");
        }
    }
}
