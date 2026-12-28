//! Finding the way round walls, for the minigames with an arena to walk about in.

use std::collections::VecDeque;

use bevy::prelude::*;

/// Which parts of an arena one can walk on, as a grid of squares.
#[derive(Debug)]
pub(super) struct WalkMap {
    /// The corner of the arena with the lowest coordinates.
    corner: Vec2,
    /// The size of a square, in world units.
    square: f32,
    columns: usize,
    rows: usize,
    blocked: Vec<bool>,
}

impl WalkMap {
    /// The map of `area` in squares of `square` world units, `blocked` where that says so for the
    /// middle of a square.
    pub(super) fn new(area: Rect, square: f32, blocked: impl Fn(Vec2) -> bool) -> Self {
        let columns = (area.width() / square).ceil().max(1.0) as usize;
        let rows = (area.height() / square).ceil().max(1.0) as usize;
        let mut map = Self {
            corner: area.min,
            square,
            columns,
            rows,
            blocked: Vec::new(),
        };
        map.blocked = (0..columns * rows)
            .map(|index| blocked(map.middle(index)))
            .collect();
        map
    }

    fn middle(&self, index: usize) -> Vec2 {
        let (column, row) = (index % self.columns, index / self.columns);
        self.corner + (Vec2::new(column as f32, row as f32) + 0.5) * self.square
    }

    /// The square `position` is in, or the nearest one if it's outside the map.
    fn index(&self, position: Vec2) -> usize {
        let at = ((position - self.corner) / self.square).max(Vec2::ZERO);
        let column = (at.x as usize).min(self.columns - 1);
        let row = (at.y as usize).min(self.rows - 1);
        row * self.columns + column
    }

    /// The squares next to `index` one can walk to from it: also diagonally, unless that cuts a
    /// blocked corner.
    fn neighbours(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let (column, row) = ((index % self.columns) as i32, (index / self.columns) as i32);
        let open = move |x: i32, y: i32| {
            let inside = x >= 0 && y >= 0 && x < self.columns as i32 && y < self.rows as i32;
            let index = (y.max(0) as usize) * self.columns + x.max(0) as usize;
            (inside && !self.blocked[index]).then_some(index)
        };
        // Straight before diagonal, so paths don't zigzag for nothing.
        [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ]
        .into_iter()
        .filter_map(move |(x, y)| {
            let corners_open = open(column + x, row).is_some() && open(column, row + y).is_some();
            let straight = x == 0 || y == 0;
            open(column + x, row + y).filter(|_| straight || corners_open)
        })
    }

    /// Whether nothing is in the way straight from `from` to `to`.
    pub(super) fn is_clear(&self, from: Vec2, to: Vec2) -> bool {
        let steps = (from.distance(to) / (0.5 * self.square)).ceil().max(1.0) as usize;
        (1..=steps).all(|step| {
            let point = from.lerp(to, step as f32 / steps as f32);
            !self.blocked[self.index(point)]
        })
    }

    /// Where to walk to from `from` to get to `to`: a point one can walk to in a straight line.
    /// `None` if there's no way.
    pub(super) fn way(&self, from: Vec2, to: Vec2) -> Option<Vec2> {
        if self.is_clear(from, to) {
            return Some(to);
        }
        let (start, goal) = (self.index(from), self.index(to));
        // Search from the goal, so each square ends up knowing the next one on the way there.
        let mut next = vec![usize::MAX; self.blocked.len()];
        next[goal] = goal;
        let mut queue = VecDeque::from([goal]);
        // Someone pushed up against a wall can be in a blocked square, so any square next to it
        // will do as well.
        let mut reached = None;
        while let Some(at) = queue.pop_front() {
            if at == start || (self.blocked[start] && self.are_close(at, start)) {
                reached = Some(at);
                break;
            }
            for neighbour in self.neighbours(at) {
                if next[neighbour] == usize::MAX {
                    next[neighbour] = at;
                    queue.push_back(neighbour);
                }
            }
        }
        let mut at = reached?;
        if self.blocked[start] {
            return Some(self.middle(at));
        }
        // Skip ahead to the last point that's in sight.
        let mut target = self.middle(next[at]);
        while at != goal {
            at = next[at];
            if !self.is_clear(from, self.middle(at)) {
                break;
            }
            target = self.middle(at);
        }
        Some(target)
    }

    fn are_close(&self, a: usize, b: usize) -> bool {
        self.middle(a).distance(self.middle(b)) < 2.5 * self.square
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::WalkMap;

    /// A 20 by 20 room with a wall across it that's open at one end.
    fn room() -> WalkMap {
        let area = Rect::from_center_size(Vec2::ZERO, Vec2::splat(20.0));
        WalkMap::new(area, 1.0, |at| at.y.abs() < 1.0 && at.x < 7.0)
    }

    #[test]
    fn the_way_goes_round_the_wall_and_never_through_it() {
        let map = room();
        let mut at = Vec2::new(-5.0, -5.0);
        let goal = Vec2::new(-5.0, 5.0);
        assert!(!map.is_clear(at, goal));
        for _ in 0..20 {
            let next = map.way(at, goal).unwrap();
            assert!(map.is_clear(at, next), "{at} to {next}");
            at = next;
            if at == goal {
                return;
            }
        }
        panic!("still at {at}");
    }

    #[test]
    fn one_pushed_into_a_wall_finds_the_way_out_and_a_closed_room_has_none() {
        let map = room();
        assert!(map.way(Vec2::new(0.0, 0.5), Vec2::new(-5.0, 5.0)).is_some());
        let closed = WalkMap::new(
            Rect::from_center_size(Vec2::ZERO, Vec2::splat(20.0)),
            1.0,
            |at| at.y.abs() < 1.0,
        );
        let (below, above) = (Vec2::new(0.0, -5.0), Vec2::new(0.0, 5.0));
        assert_eq!(closed.way(below, above), None);
    }
}
