//! Finding the way about the 3D arenas, which have floors on top of each other, ramps, and ledges
//! to jump onto or drop from.
//!
//! The map is worked out from the arena's boxes and ramps alone, without the physics engine, so a
//! bot can make it as soon as it knows which arena it's in.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use bevy::math::FloatOrd;
use bevy::prelude::*;
use rand::RngExt;

/// The size of a square of the map, in metres.
const SQUARE: f32 = 0.5;
/// Everyone's size in the 3D minigames, in metres.
const BODY_RADIUS: f32 = 0.4;
const BODY_HEIGHT: f32 = 1.8;
/// Something this much higher than one's feet is a wall rather than more of the same ramp.
const STEP: f32 = 0.35;
/// A ledge this high can be walked up without a jump: the round bottom of a body slides over it.
const KERB: f32 = 0.1;
/// The highest ledge to jump onto, a little below what the weakest jump reaches.
const JUMP_HEIGHT: f32 = 1.22;
/// A jump takes as long as walking this much further, in metres. So ramps come first unless
/// they're a long way round.
const JUMP_COST: f32 = 2.5;
/// How far apart, in squares, both ends of a jump or a drop can be. One can't stand right next to
/// a ledge, so it takes more than one square.
const LEAP: i32 = 3;
/// How often a walker looks for the way again, in seconds.
const REPLAN: f32 = 0.25;
/// How long a walker that gets nowhere waits before it tries something else, in seconds.
const PATIENCE: f32 = 0.5;

/// A box in the arena, or a ramp: a box cut off along a slope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Solid {
    min: Vec3,
    max: Vec3,
    /// For a ramp: which way it climbs, as (x, z).
    climbs: Option<Vec2>,
}

impl Solid {
    pub(super) fn block(min: Vec3, max: Vec3) -> Self {
        Self {
            min,
            max,
            climbs: None,
        }
    }

    /// A ramp from `min.y` up to `max.y`, going up along `climbs`: one of the four directions
    /// along X and Z.
    pub(super) fn ramp(min: Vec3, max: Vec3, climbs: Vec2) -> Self {
        Self {
            min,
            max,
            climbs: Some(climbs),
        }
    }

    fn nearest(&self, at: Vec2) -> Vec2 {
        at.clamp(self.min.xz(), self.max.xz())
    }

    fn is_under(&self, at: Vec2) -> bool {
        self.nearest(at).distance_squared(at) < 1e-6
    }

    /// How high its top is at `at`. The slope goes on past the edges of a ramp.
    fn top(&self, at: Vec2) -> f32 {
        let Some(climbs) = self.climbs else {
            return self.max.y;
        };
        let middle = (self.min + self.max) * 0.5;
        let length = (self.max - self.min).xz().dot(climbs.abs());
        let share = (at - middle.xz()).dot(climbs) / length + 0.5;
        self.min.y + share * (self.max.y - self.min.y)
    }

    /// Whether the straight line from `from` to `to` goes through it.
    fn is_between(&self, from: Vec3, to: Vec3) -> bool {
        // The part of the line inside every side so far, as shares of its length.
        let (mut enters, mut leaves) = (0.0f32, 1.0f32);
        // Keeps the part of the line where a value that goes from `start` to `end` is negative.
        let mut keep_below_zero = |start: f32, end: f32| {
            if start > 0.0 && end > 0.0 {
                leaves = -1.0;
            } else if start > 0.0 {
                enters = enters.max(start / (start - end));
            } else if end > 0.0 {
                leaves = leaves.min(start / (start - end));
            }
        };
        for axis in 0..3 {
            keep_below_zero(self.min[axis] - from[axis], self.min[axis] - to[axis]);
            keep_below_zero(from[axis] - self.max[axis], to[axis] - self.max[axis]);
        }
        keep_below_zero(from.y - self.top(from.xz()), to.y - self.top(to.xz()));
        enters < leaves
    }
}

/// Somewhere to stand, and where one can go from there.
#[derive(Debug, Clone)]
struct Spot {
    feet: Vec3,
    links: Vec<Link>,
}

#[derive(Debug, Clone, Copy)]
struct Link {
    to: usize,
    cost: f32,
    how: Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    Walk,
    Jump,
    Drop,
}

/// Where to go next on the way somewhere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Step {
    /// Straight there, as a position of one's feet.
    pub(super) to: Vec3,
    /// Whether it takes a jump.
    pub(super) jump: bool,
}

/// A map of a 3D arena.
#[derive(Debug)]
pub(super) struct Terrain {
    solids: Vec<Solid>,
    /// Half the size of the arena along X and Z, which is centred on zero.
    half: Vec2,
    columns: usize,
    rows: usize,
    spots: Vec<Spot>,
    /// The spots in each square: the one at `squares[i]` up to the one before `squares[i + 1]`.
    squares: Vec<usize>,
}

impl Terrain {
    /// The map of an arena reaching `half` along X and Z from the middle.
    pub(super) fn new(half: Vec2, solids: Vec<Solid>) -> Self {
        let mut terrain = Self {
            solids,
            half,
            columns: (2.0 * half.x / SQUARE).ceil() as usize,
            rows: (2.0 * half.y / SQUARE).ceil() as usize,
            spots: Vec::new(),
            squares: vec![0],
        };
        for row in 0..terrain.rows {
            for column in 0..terrain.columns {
                let at = (Vec2::new(column as f32, row as f32) + 0.5) * SQUARE - half;
                let mut levels: Vec<f32> = terrain
                    .solids
                    .iter()
                    .filter(|solid| solid.is_under(at))
                    .map(|solid| solid.top(at))
                    .filter(|&level| terrain.has_room(at, level))
                    .collect();
                levels.sort_by_key(|&level| FloatOrd(level));
                levels.dedup_by(|a, b| (*a - *b).abs() < KERB);
                terrain.spots.extend(levels.into_iter().map(|level| Spot {
                    feet: Vec3::new(at.x, level, at.y),
                    links: Vec::new(),
                }));
                terrain.squares.push(terrain.spots.len());
            }
        }
        for index in 0..terrain.spots.len() {
            terrain.spots[index].links = terrain.links_from(index);
        }
        terrain
    }

    /// Whether a body with its feet at height `feet` fits at `at`.
    fn has_room(&self, at: Vec2, feet: f32) -> bool {
        self.solids.iter().all(|solid| {
            let nearest = solid.nearest(at);
            nearest.distance_squared(at) >= BODY_RADIUS * BODY_RADIUS
                || solid.min.y >= feet + BODY_HEIGHT
                || solid.top(nearest) <= feet + STEP
        })
    }

    /// How high the ground is at `at`, for someone whose feet are at height `feet`.
    fn ground(&self, at: Vec2, feet: f32) -> Option<f32> {
        self.solids
            .iter()
            .filter(|solid| solid.is_under(at))
            .map(|solid| solid.top(at))
            .filter(|&top| top <= feet + STEP)
            .max_by_key(|&top| FloatOrd(top))
    }

    /// Where one ends up by walking straight from `from` to `to` without a jump or a drop, if
    /// nothing is in the way.
    fn walk(&self, from: Vec3, to: Vec2) -> Option<Vec3> {
        let start = from.xz();
        let steps = (start.distance(to) / 0.1).ceil().max(1.0) as usize;
        let mut feet = from.y;
        for step in 1..=steps {
            let at = start.lerp(to, step as f32 / steps as f32);
            let ground = self.ground(at, feet)?;
            let rise = ground - feet;
            // The first step may be up onto where one stands already, as positions aren't exact.
            if (rise > KERB + 0.01 && step > 1) || rise < -STEP || !self.has_room(at, ground) {
                return None;
            }
            feet = ground;
        }
        Some(Vec3::new(to.x, feet, to.y))
    }

    /// Whether one can walk straight from `from` to `to`, as positions of one's feet.
    pub(super) fn is_walkable(&self, from: Vec3, to: Vec3) -> bool {
        self.walk(from, to.xz())
            .is_some_and(|end| (end.y - to.y).abs() < STEP)
    }

    /// Whether nothing is in the way of a look, or a shot, straight from `from` to `to`.
    pub(super) fn is_visible(&self, from: Vec3, to: Vec3) -> bool {
        !self.solids.iter().any(|solid| solid.is_between(from, to))
    }

    /// Whether `at` is inside the outer walls.
    fn is_inside(&self, at: Vec2) -> bool {
        at.abs().cmplt(self.half).all()
    }

    fn square(&self, at: Vec2) -> (i32, i32) {
        let square = ((at + self.half) / SQUARE).floor();
        (square.x as i32, square.y as i32)
    }

    fn spots_in(&self, (column, row): (i32, i32)) -> std::ops::Range<usize> {
        let inside = |value: i32, size: usize| usize::try_from(value).ok().filter(|&v| v < size);
        match (inside(column, self.columns), inside(row, self.rows)) {
            (Some(column), Some(row)) => {
                let square = row * self.columns + column;
                self.squares[square]..self.squares[square + 1]
            }
            _ => 0..0,
        }
    }

    fn links_from(&self, index: usize) -> Vec<Link> {
        let from = self.spots[index].feet;
        let (column, row) = self.square(from.xz());
        let mut links = Vec::new();
        for (x, z) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let next = Vec2::new((column + x) as f32, (row + z) as f32) * SQUARE + 0.5 * SQUARE
                - self.half;
            if !self.is_inside(next) {
                continue;
            }
            if let Some(end) = self.walk(from, next) {
                let walked = self
                    .spots_in((column + x, row + z))
                    .find(|&spot| (self.spots[spot].feet.y - end.y).abs() < KERB);
                if let Some(to) = walked {
                    links.push(Link {
                        to,
                        cost: from.distance(end),
                        how: Move::Walk,
                    });
                    continue;
                }
            }
            for squares in 1..=LEAP {
                let landings = self.spots_in((column + x * squares, row + z * squares));
                let leaps = landings.filter_map(|to| {
                    let end = self.spots[to].feet;
                    let rise = end.y - from.y;
                    let (how, extra) = if rise > KERB {
                        (Move::Jump, JUMP_COST)
                    } else {
                        (Move::Drop, 0.0)
                    };
                    let possible = rise <= JUMP_HEIGHT && rise.abs() > KERB;
                    (possible && self.is_open(from, end)).then_some(Link {
                        to,
                        cost: from.distance(end) + extra,
                        how,
                    })
                });
                links.extend(leaps);
            }
        }
        links
    }

    /// Whether there's room to get from `from` to `to` through the air above both.
    fn is_open(&self, from: Vec3, to: Vec3) -> bool {
        let height = from.y.max(to.y);
        (1..=10).all(|step| {
            let at = from.xz().lerp(to.xz(), step as f32 / 10.0);
            self.has_room(at, height)
        })
    }

    /// The spot someone whose feet are at `feet` is on, or the nearest one below them.
    fn spot(&self, feet: Vec3) -> Option<usize> {
        let (column, row) = self.square(feet.xz());
        (0..=LEAP).find_map(|reach| {
            let around = (-reach..=reach).flat_map(|x| (-reach..=reach).map(move |z| (x, z)));
            around
                .filter(|(x, z)| x.abs().max(z.abs()) == reach)
                .flat_map(|(x, z)| self.spots_in((column + x, row + z)))
                .filter(|&spot| self.spots[spot].feet.y <= feet.y + STEP)
                .min_by_key(|&spot| FloatOrd(self.spots[spot].feet.distance_squared(feet)))
        })
    }

    /// The spots on the way from one to the other, and how to get to each.
    fn path(&self, from: usize, to: usize) -> Option<Vec<(usize, Move)>> {
        let goal = self.spots[to].feet;
        let mut costs = vec![f32::INFINITY; self.spots.len()];
        let mut came: Vec<Option<(usize, Move)>> = vec![None; self.spots.len()];
        let mut open = BinaryHeap::from([(Reverse(FloatOrd(0.0)), from)]);
        costs[from] = 0.0;
        while let Some((_, spot)) = open.pop() {
            if spot == to {
                let mut path = Vec::new();
                let mut at = to;
                while let Some((before, how)) = came[at] {
                    path.push((at, how));
                    at = before;
                }
                path.reverse();
                return Some(path);
            }
            for link in &self.spots[spot].links {
                let cost = costs[spot] + link.cost;
                if cost < costs[link.to] {
                    costs[link.to] = cost;
                    came[link.to] = Some((spot, link.how));
                    let left = self.spots[link.to].feet.distance(goal);
                    open.push((Reverse(FloatOrd(cost + left)), link.to));
                }
            }
        }
        None
    }

    /// Where to go next to get from `from` to `to`, as positions of one's feet, if there's a way.
    pub(super) fn way(&self, from: Vec3, to: Vec3) -> Option<Step> {
        if self.is_walkable(from, to) {
            return Some(Step { to, jump: false });
        }
        let path = self.path(self.spot(from)?, self.spot(to)?)?;
        let Some(&(first, how)) = path.first() else {
            return Some(Step { to, jump: false });
        };
        let mut next = self.spots[first].feet;
        if how == Move::Walk {
            // Cut the corners the squares make.
            for &(spot, how) in path.iter().skip(1) {
                let feet = self.spots[spot].feet;
                if how != Move::Walk || !self.is_walkable(from, feet) {
                    break;
                }
                next = feet;
            }
        }
        Some(Step {
            to: next,
            jump: how == Move::Jump,
        })
    }
}

/// Walks a body about a [`Terrain`].
#[derive(Debug, Default)]
pub(super) struct Walker {
    step: Option<Step>,
    /// How long ago it last looked for the way, in seconds.
    since: f32,
    /// Where it was when it last got anywhere, and for how long it hasn't, in seconds.
    was: Vec3,
    stuck: f32,
    /// To get round whatever it's stuck behind: go this way for this long, in seconds.
    detour: Option<(Vec2, f32)>,
}

impl Walker {
    /// Which way to walk (as x and z, of length 1) from `feet` towards `goal`, and whether to jump.
    /// Not at all once it's there, or if there's no way.
    pub(super) fn walk(
        &mut self,
        terrain: &Terrain,
        feet: Vec3,
        grounded: bool,
        goal: Vec3,
        dt: f32,
    ) -> (Vec2, bool) {
        self.since += dt;
        let arrived = |step: Step| (step.to - feet).xz().length() < 0.3;
        if grounded && (self.since > REPLAN || self.step.is_none_or(arrived)) {
            self.since = 0.0;
            self.step = terrain.way(feet, goal);
        }
        let Some(step) = self.step else {
            return (Vec2::ZERO, false);
        };
        let ahead = (step.to - feet).xz();
        if ahead.length() < 0.15 {
            self.stuck = 0.0;
            return (Vec2::ZERO, false);
        }
        let ahead = ahead.normalize();
        if feet.distance(self.was) > 0.3 {
            (self.was, self.stuck) = (feet, 0.0);
        } else {
            self.stuck += dt;
        }
        if self.stuck > PATIENCE {
            let side = if rand::rng().random_bool(0.5) {
                1.0
            } else {
                -1.0
            };
            self.detour = Some((ahead.perp() * side, 0.3));
            self.stuck = 0.0;
        }
        if let Some((way, left)) = &mut self.detour {
            *left -= dt;
            let way = *way;
            if *left <= 0.0 {
                self.detour = None;
            }
            return (way, true);
        }
        (ahead, step.jump)
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{Solid, Terrain};

    /// A floor with a platform 2 m high that has a ramp on its west side, and a crate 1.2 m high.
    fn arena() -> Terrain {
        let at = Vec3::new;
        Terrain::new(
            Vec2::splat(10.0),
            vec![
                Solid::block(at(-10.0, -1.0, -10.0), at(10.0, 0.0, 10.0)),
                Solid::block(at(0.0, 0.0, -2.0), at(4.0, 2.0, 2.0)),
                Solid::ramp(at(-5.0, 0.0, -2.0), at(0.0, 2.0, 2.0), Vec2::X),
                Solid::block(at(-6.0, 0.0, 6.0), at(-4.0, 1.2, 8.0)),
            ],
        )
    }

    #[test]
    fn looks_and_shots_stop_at_boxes_and_ramps_but_go_over_them() {
        let terrain = arena();
        let sees = |from: [f32; 3], to: [f32; 3]| terrain.is_visible(from.into(), to.into());
        assert!(!sees([2.0, 1.0, -5.0], [2.0, 1.0, 5.0]), "the platform");
        assert!(sees([2.0, 2.5, -5.0], [2.0, 2.5, 5.0]), "over it");
        assert!(!sees([-2.5, 0.5, -5.0], [-2.5, 0.5, 5.0]), "the ramp");
        assert!(sees([-2.5, 1.5, -5.0], [-2.5, 1.5, 5.0]), "above the ramp");
        assert!(sees([-9.0, 0.5, -5.0], [-9.0, 0.5, 5.0]), "past both");
        assert!(sees([-6.0, 0.5, 0.0], [0.0, 2.5, 0.0]), "up along the ramp");
    }

    #[test]
    fn the_way_up_is_the_ramp_and_the_way_down_is_a_drop() {
        let terrain = arena();
        let top = Vec3::new(3.0, 2.0, 0.0);
        let behind = Vec3::new(6.0, 0.0, 0.0);
        let first = terrain.way(behind, top).unwrap();
        assert!(!first.jump && first.to.z.abs() > 2.0, "{first:?}");
        assert!(terrain.is_walkable(Vec3::new(-7.0, 0.0, 0.0), top));
        let down = terrain.way(top, behind).unwrap();
        assert!(!down.jump && down.to.x > 3.0, "{down:?}");
    }

    #[test]
    fn a_crate_takes_a_jump() {
        let terrain = arena();
        let mut feet = Vec3::new(-8.0, 0.0, 7.0);
        let top = Vec3::new(-5.0, 1.2, 7.0);
        assert!(!terrain.is_walkable(feet, top));
        let mut jumped = false;
        for _ in 0..10 {
            let step = terrain.way(feet, top).unwrap();
            jumped |= step.jump;
            feet = step.to;
        }
        assert!(jumped);
        assert!(feet.distance(top) < 0.5, "{feet}");
    }

    #[test]
    fn one_cannot_walk_onto_the_side_of_a_ramp() {
        let terrain = arena();
        let beside = Vec3::new(-1.0, 0.0, 4.0);
        assert!(!terrain.is_walkable(beside, Vec3::new(-1.0, 1.6, 0.0)));
    }
}
