//! How bots play Minigolf: try out putts in their head, then take the best one, a little off.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use super::brain::play;
use crate::minigames::Minigame;
use crate::minigames::countdown::StartTick;
use crate::minigames::minigolf::MinigolfInput;
use crate::minigames::minigolf::ball::{BallPhase, BallState};
use crate::minigames::minigolf::config::{BALL_RADIUS, CHARGE_RATE};
use crate::minigames::minigolf::course::{HoleLayout, SurfaceKind, hole_layout};
use crate::minigames::minigolf::physics::{hole_elapsed_seconds, step_ball};
use crate::minigames::minigolf::round::GolfMatch;

/// How many putts a bot tries out before each stroke, one each tick.
const PUTTS: u32 = 100;
/// How many of those are to find a way, before it improves on the best one.
const SCOUTING: u32 = 65;
/// How long each tick of a putt it tries out is, in seconds, and how many it follows the ball for.
const STEP: f32 = 1.0 / 64.0;
const STEPS: usize = 8 * 64;
/// How far off a bot's putts are at most: their direction in radians, and their charge.
const YAW_ERROR: f32 = 0.07;
const CHARGE_ERROR: f32 = 0.06;
/// The weakest and strongest putt a bot tries.
const CHARGES: std::ops::RangeInclusive<f32> = 0.07..=0.98;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::Minigolf, putt);
}

/// How far it is to the cup from everywhere on a hole, as a grid of squares: the way a ball could
/// roll, so round walls and water rather than across them.
#[derive(Debug)]
struct Green {
    corner: Vec2,
    columns: usize,
    rows: usize,
    to_cup: Vec<f32>,
}

impl Green {
    /// The size of a square, in metres.
    const SQUARE: f32 = 0.25;

    fn new(hole: &HoleLayout) -> Self {
        let (mut corner, mut far) = (hole.cup.xz(), hole.cup.xz());
        for surface in hole.surfaces {
            corner = corner.min(Vec2::new(surface.min_x, surface.min_z));
            far = far.max(Vec2::new(surface.max_x, surface.max_z));
        }
        let size = ((far - corner) / Self::SQUARE).ceil();
        let mut green = Self {
            corner,
            columns: size.x.max(1.0) as usize,
            rows: size.y.max(1.0) as usize,
            to_cup: Vec::new(),
        };
        let squares = green.columns * green.rows;
        let costs: Vec<f32> = (0..squares)
            .map(|index| cost(hole, green.middle(index)))
            .collect();
        // Dijkstra's algorithm, from the cup.
        green.to_cup = vec![f32::INFINITY; squares];
        let cup = green.index(hole.cup.xz());
        green.to_cup[cup] = 0.0;
        let mut queue = BinaryHeap::from([(Reverse(FloatOrd(0.0)), cup)]);
        while let Some((Reverse(FloatOrd(so_far)), at)) = queue.pop() {
            if so_far > green.to_cup[at] {
                continue;
            }
            let (column, row) = ((at % green.columns) as i32, (at / green.columns) as i32);
            for (x, y) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (column, row) = (column + x, row + y);
                if column < 0
                    || row < 0
                    || column >= green.columns as i32
                    || row >= green.rows as i32
                {
                    continue;
                }
                let next = row as usize * green.columns + column as usize;
                let length = Vec2::new(x as f32, y as f32).length() * Self::SQUARE;
                let total = so_far + length * 0.5 * (costs[at] + costs[next]);
                if total < green.to_cup[next] {
                    green.to_cup[next] = total;
                    queue.push((Reverse(FloatOrd(total)), next));
                }
            }
        }
        green
    }

    fn middle(&self, index: usize) -> Vec2 {
        let (column, row) = (index % self.columns, index / self.columns);
        self.corner + (Vec2::new(column as f32, row as f32) + 0.5) * Self::SQUARE
    }

    fn index(&self, position: Vec2) -> usize {
        let at = ((position - self.corner) / Self::SQUARE).max(Vec2::ZERO);
        let column = (at.x as usize).min(self.columns - 1);
        let row = (at.y as usize).min(self.rows - 1);
        row * self.columns + column
    }

    /// How far it is to the cup from `position`.
    fn distance(&self, position: Vec3) -> f32 {
        self.to_cup[self.index(position.xz())]
    }

    /// The yaw of the first stretch of the way to the cup from `position`.
    fn yaw(&self, position: Vec3) -> f32 {
        let here = position.xz();
        let ahead = (0..32)
            .map(|index| here + Vec2::from_angle(index as f32 / 32.0 * std::f32::consts::TAU))
            .min_by_key(|&point| FloatOrd(self.to_cup[self.index(point)]))
            .unwrap_or(here);
        let way = ahead - here;
        (-way.x).atan2(-way.y)
    }
}

/// How much harder it is for a ball to cross `at` than plain turf, where that's 1.
fn cost(hole: &HoleLayout, at: Vec2) -> f32 {
    let in_wall = hole.walls.iter().any(|wall| {
        let (a, b) = (wall.a.xz(), wall.b.xz());
        let along = (b - a).normalize_or_zero();
        let nearest = a + along * (at - a).dot(along).clamp(0.0, a.distance(b));
        nearest.distance(at) < wall.half_thickness + BALL_RADIUS
    });
    if in_wall {
        return 12.0;
    }
    match hole.surface_below(at.x, at.y, f32::INFINITY) {
        Some((surface, _)) if surface.kind == SurfaceKind::Sand => 2.0,
        Some(_) => 1.0,
        None => 8.0,
    }
}

/// One putt: where to aim, and how far to charge it.
#[derive(Debug, Clone, Copy, Default)]
struct Putt {
    yaw: f32,
    charge: f32,
}

impl Putt {
    /// How good it is from `ball`, if it starts charging at `hole_time`: the less far it leaves the
    /// ball from the cup, the better.
    fn judge(self, mut ball: BallState, green: &Green, hole: &HoleLayout, hole_time: f32) -> f32 {
        let from = green.distance(ball.position);
        ball.phase = BallPhase::Aiming {
            charge: self.charge,
            charge_dir: 1,
            canceled: false,
        };
        let input = MinigolfInput {
            aim_yaw: self.yaw,
            ..default()
        };
        let mut time = hole_time + self.charge / CHARGE_RATE;
        for _ in 0..STEPS {
            (ball, _) = step_ball(ball, input, hole, time, STEP);
            time += STEP;
            match ball.phase {
                BallPhase::Rolling { .. } => {}
                BallPhase::Sunk => return 10.0 - self.charge,
                // A stroke wasted, from where it was.
                BallPhase::OutOfBounds { .. } => return -from - 4.0,
                BallPhase::Aiming { .. } | BallPhase::StrokeLimit => break,
            }
        }
        -green.distance(ball.position)
    }
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    green: Option<(u8, Green)>,
    /// How many putts it has tried out for this stroke.
    tried: u32,
    /// The best of them so far, and how good it is.
    best: Option<(f32, Putt)>,
}

fn putt(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    round: Option<Single<(&StartTick, &GolfMatch)>>,
    ball: Single<(&BallState, &mut ActionState<MinigolfInput>), With<InputMarker<MinigolfInput>>>,
    mut mind: Local<Mind>,
) {
    let (ball, mut input) = ball.into_inner();
    let keep_aim = MinigolfInput {
        aim_yaw: ball.aim_yaw,
        ..default()
    };
    input.0 = keep_aim;
    let Some((start, golf_match)) = round.map(Single::into_inner) else {
        return;
    };
    let tick = timeline.tick();
    if golf_match.between_holes || ball.hole != golf_match.hole_index || tick - start.0 < 0 {
        return;
    }
    let hole_time = hole_elapsed_seconds(*start, tick, fixed.timestep());
    input.0 = mind.play(*ball, hole_time, fixed.timestep().as_secs_f32());
}

impl Mind {
    /// The input for `ball` this tick, `hole_time` seconds into its hole.
    fn play(&mut self, ball: BallState, hole_time: f32, dt: f32) -> MinigolfInput {
        let mut input = MinigolfInput {
            aim_yaw: ball.aim_yaw,
            ..default()
        };
        let BallPhase::Aiming {
            charge, canceled, ..
        } = ball.phase
        else {
            self.tried = 0;
            self.best = None;
            return input;
        };
        let hole = hole_layout(ball.hole);
        if self.green.as_ref().is_none_or(|(at, _)| *at != ball.hole) {
            self.green = Some((ball.hole, Green::new(hole)));
        }
        let Some((_, green)) = &self.green else {
            return input;
        };
        if self.tried < PUTTS {
            let putt = self.idea(ball, green);
            let starts_at = hole_time + (PUTTS - self.tried) as f32 * dt;
            let score = putt.judge(ball, green, hole, starts_at);
            if self.best.is_none_or(|(best, _)| score > best) {
                self.best = Some((score, putt));
            }
            self.tried += 1;
            if self.tried == PUTTS
                && let Some((_, putt)) = &mut self.best
            {
                let mut rng = rand::rng();
                putt.yaw += rng.random_range(-YAW_ERROR..=YAW_ERROR);
                putt.charge += rng.random_range(-CHARGE_ERROR..=CHARGE_ERROR);
            }
            return input;
        }
        let (_, putt) = self.best.unwrap_or_default();
        input.aim_yaw = putt.yaw;
        // Letting go putts.
        input.charging = !canceled && charge < putt.charge.clamp(*CHARGES.start(), *CHARGES.end());
        input
    }

    /// The next putt to try out.
    fn idea(&self, ball: BallState, green: &Green) -> Putt {
        let mut rng = rand::rng();
        let scouted = self.best.filter(|_| self.tried >= SCOUTING);
        let (yaw, charge) = match scouted {
            Some((_, best)) => {
                let left = 1.0 - (self.tried - SCOUTING) as f32 / (PUTTS - SCOUTING) as f32;
                let spread = 0.02 + 0.2 * left;
                (
                    best.yaw + rng.random_range(-spread..=spread),
                    best.charge + rng.random_range(-spread..=spread),
                )
            }
            None => {
                let spread = if rng.random_bool(0.6) { 0.5 } else { 3.1 };
                (
                    green.yaw(ball.position) + rng.random_range(-spread..=spread),
                    rng.random_range(CHARGES),
                )
            }
        };
        Putt {
            yaw,
            charge: charge.clamp(*CHARGES.start(), *CHARGES.end()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Mind;
    use crate::minigames::minigolf::ball::{BallPhase, BallState};
    use crate::minigames::minigolf::course::HOLES;
    use crate::minigames::minigolf::physics::step_ball;

    #[test]
    fn a_bot_plays_a_round_at_about_par() {
        let dt = 1.0 / 128.0;
        let (mut strokes, mut par, mut missed) = (0, 0, 0);
        for (index, hole) in (0..).zip(&HOLES).chain((0..).zip(&HOLES)) {
            let mut mind = Mind::default();
            let mut ball = BallState::at_tee(index, hole.tee, hole.tee_yaw);
            let mut time = 0.0;
            while !ball.is_hole_finished() {
                let input = mind.play(ball, time, dt);
                (ball, _) = step_ball(ball, input, hole, time, dt);
                time += dt;
                assert!(time < 200.0, "{}: still at {ball:?}", hole.name);
            }
            strokes += u32::from(ball.strokes);
            par += u32::from(hole.par);
            missed += usize::from(ball.phase != BallPhase::Sunk);
        }
        assert!(strokes < par + par / 2, "{strokes} strokes, par is {par}");
        assert!(missed <= 2, "gave up on {missed} holes");
    }
}
