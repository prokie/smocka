//! Walking somewhere the way a person with four keys does: along the eight directions, letting go of
//! a key once they're far enough that way, and going round things. The townsfolk walk like this, and
//! so do bots, who otherwise wouldn't blend in with either.

use bevy::prelude::*;
use rand::{Rng, RngExt};

use super::blend_input::BlendInput;
use super::config::WALK_SPEED;
use super::square::{is_way_clear, way_round};

/// How far off someone has to be along an axis to press its key, and to let go of it again.
const PRESS: f32 = 0.32;
const LET_GO: f32 = 0.06;
/// How much further off along one axis someone who walks straight first has to be to only use that.
const MUCH_FURTHER: f32 = 0.4;
/// How often someone checks that they're getting anywhere, in seconds, and how much of the way they
/// should have made by then.
const CHECK_EVERY: f32 = 0.5;
const GETTING_ANYWHERE: f32 = 0.35;
/// How long someone who's stuck walks some other way, in seconds.
const SIDESTEP: std::ops::Range<f32> = 0.25..0.6;
/// How often someone gets stuck before they stay where they are.
const PATIENCE: u32 = 5;

/// Someone on their way somewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroll {
    to: Vec2,
    /// Where they walk first, to get round something.
    via: Option<Vec2>,
    /// The keys they hold: along x, and along z.
    keys: [i8; 2],
    /// Whether they walk straight first and then diagonally, or the other way round. Whichever of
    /// the two isn't in the way of something.
    straight_first: bool,
    /// Where they were a while ago, and how long ago that was.
    checked: (Vec2, f32),
    /// Which way they walk instead while they're stuck, and for how long.
    sidestep: Option<(Vec2, f32)>,
    times_stuck: u32,
    there: bool,
}

impl Stroll {
    pub fn to(to: Vec2, rng: &mut impl Rng) -> Self {
        Self {
            to,
            via: None,
            keys: [0; 2],
            straight_first: rng.random_bool(0.4),
            checked: (Vec2::INFINITY, 0.0),
            sidestep: None,
            times_stuck: 0,
            there: false,
        }
    }

    /// Where they're going.
    pub fn goal(&self) -> Vec2 {
        self.to
    }

    /// Change where they're going, without stopping.
    pub fn head_for(&mut self, to: Vec2) {
        self.to = to;
        self.via = None;
        self.there = false;
    }

    /// Whether they've got there, or as near as they could.
    pub fn is_there(&self) -> bool {
        self.there
    }

    /// Which keys to hold for the next `dt` seconds for someone who's at `at`.
    pub fn walk(&mut self, at: Vec2, dt: f32, rng: &mut impl Rng) -> BlendInput {
        if self.there {
            return BlendInput::default();
        }
        if let Some((way, left)) = &mut self.sidestep {
            *left -= dt;
            let way = *way;
            if *left <= 0.0 {
                self.sidestep = None;
                self.via = None;
                self.checked = (at, 0.0);
            }
            return BlendInput::walking(way);
        }
        if self.is_stuck(at, dt) {
            self.times_stuck += 1;
            if self.times_stuck > PATIENCE {
                self.there = true;
                return BlendInput::default();
            }
            let to_side = Vec2::new(f32::from(self.keys[0]), f32::from(self.keys[1])).perp();
            let way = if rng.random_bool(0.5) {
                to_side
            } else {
                -to_side
            };
            self.sidestep = Some((way, rng.random_range(SIDESTEP)));
            return BlendInput::walking(way);
        }

        let via = if let Some(via) = self.via {
            via
        } else {
            let via = way_round(at, self.to);
            self.straight_first = straight_first(at, via, self.straight_first);
            *self.via.insert(via)
        };
        if !self.press_keys(via - at) {
            if via == self.to {
                self.there = true;
            } else {
                self.via = None;
            }
        }
        BlendInput {
            x: self.keys[0],
            z: self.keys[1],
            ..default()
        }
    }

    /// Press and let go of keys to get `off` further. Returns whether any are still held.
    fn press_keys(&mut self, off: Vec2) -> bool {
        for (key, off) in self.keys.iter_mut().zip(off.to_array()) {
            let far_enough = if *key == 0 { PRESS } else { LET_GO };
            // Too far that way already also lets go.
            let wanted = if off.abs() > far_enough {
                off.signum() as i8
            } else {
                0
            };
            *key = if *key != 0 && wanted == -*key && off.abs() < PRESS {
                0
            } else {
                wanted
            };
        }
        if self.straight_first && self.keys.iter().all(|key| *key != 0) {
            let further = off.x.abs() - off.y.abs();
            if further > MUCH_FURTHER {
                self.keys[1] = 0;
            } else if further < -MUCH_FURTHER {
                self.keys[0] = 0;
            }
        }
        self.keys != [0; 2]
    }

    /// Whether they've hardly moved since a while ago.
    fn is_stuck(&mut self, at: Vec2, dt: f32) -> bool {
        self.checked.1 += dt;
        if self.checked.0.is_finite() && self.checked.1 < CHECK_EVERY {
            return false;
        }
        let expected = WALK_SPEED * self.checked.1 * GETTING_ANYWHERE;
        let stuck = self.checked.0.distance(at) < expected;
        self.checked = (at, 0.0);
        stuck
    }
}

/// Whether to walk straight first and then diagonally from `from` to `to`, rather than the other
/// way round: as they would `rather`, unless there's something in the way like that.
fn straight_first(from: Vec2, to: Vec2, rather: bool) -> bool {
    let off = to - from;
    let diagonal = off.signum() * off.abs().min_element();
    let is_clear = |straight_first: bool| {
        let turn = if straight_first {
            to - diagonal
        } else {
            from + diagonal
        };
        is_way_clear(from, turn) && is_way_clear(turn, to)
    };
    if is_clear(rather) || !is_clear(!rather) {
        rather
    } else {
        !rather
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;
    use lightyear::prelude::Tick;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::Stroll;
    use crate::config::WALK_SPEED;
    use crate::figure::FigureState;
    use crate::movement::step;
    use crate::square::{GATES, Stop, random_spot};

    const TIMESTEP: Duration = Duration::from_micros(7_812);

    /// How many seconds it takes to walk from `from` to `to`, and how far from there it ends.
    fn walk(from: Vec2, to: Vec2, rng: &mut StdRng) -> (f32, f32) {
        let mut state = FigureState::standing_at(from, Vec2::Y);
        let mut stroll = Stroll::to(to, rng);
        let dt = TIMESTEP.as_secs_f32();
        for tick in 0..128 * 60 {
            let input = stroll.walk(state.position, dt, rng);
            if stroll.is_there() {
                return (tick as f32 * dt, state.position.distance(to));
            }
            state = step(state, input, |_| None, Tick(tick), TIMESTEP);
        }
        panic!("still walking from {from} to {to}, at {}", state.position);
    }

    #[test]
    fn gets_everywhere_without_dawdling() {
        let mut rng = StdRng::seed_from_u64(5);
        let mut late = 0;
        for round in 0..600 {
            let from = random_spot(&mut rng);
            let to = match round % 3 {
                0 => random_spot(&mut rng),
                1 => Stop::ALL[round / 3 % Stop::ALL.len()].random_spot(&mut rng),
                _ => GATES[round / 3 % GATES.len()].threshold(),
            };
            let (seconds, off) = walk(from, to, &mut rng);
            assert!(off < 0.6, "{off} m short of {to} from {from}");
            // The eight directions take a little longer than a straight line.
            if seconds > 2.5 + 1.35 * from.distance(to) / WALK_SPEED {
                late += 1;
            }
        }
        assert!(late < 30, "{late} of 600 took a long way round");
    }

    #[test]
    fn comes_in_from_the_gates() {
        let mut rng = StdRng::seed_from_u64(6);
        for gate in GATES {
            for stop in Stop::ALL {
                let to = stop.random_spot(&mut rng);
                let (_, off) = walk(gate.threshold(), to, &mut rng);
                assert!(off < 0.6, "{off} m short of the {}", stop.name());
            }
        }
    }

    #[test]
    fn a_new_goal_is_walked_to_as_well() {
        let mut rng = StdRng::seed_from_u64(7);
        let start = Vec2::new(-2.0, 3.0);
        let mut stroll = Stroll::to(start, &mut rng);
        assert_eq!(stroll.walk(start, 0.01, &mut rng).direction(), Vec2::ZERO);
        assert!(stroll.is_there());
        stroll.head_for(start + Vec2::X * 3.0);
        assert!(!stroll.is_there());
        assert_eq!(stroll.walk(start, 0.01, &mut rng).direction(), Vec2::X);
    }
}
