//! How bots race: follow the middle of the road, and slow down in time for the bends.

use std::ops::Range;

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use rand::RngExt;

use super::brain::play;
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::racing::RacingInput;
use crate::minigames::racing::car::CarState;
use crate::minigames::racing::config::{BRAKE_DECELERATION, TURN_RATE};
use crate::minigames::racing::progress::RaceProgress;
use crate::minigames::racing::track::{Track, TrackId};

/// Space between the points of a [`RacingLine`], in world units.
const STEP: f32 = 8.0;
/// A bot steers for the road this far ahead, in world units...
const LOOK_AHEAD: f32 = 22.0;
/// ...plus this many seconds of driving at its speed.
const LOOK_AHEAD_SECONDS: f32 = 0.16;
/// How far ahead a bot looks for bends, in points of the line.
const BENDS_AHEAD: usize = 20;
/// How many points of the line its bend is measured over.
const BEND_POINTS: usize = 4;
/// A bot takes bends at some share of the speed the car can just make them at: its pace, which it
/// keeps up for the whole race. So bots spread out, and a good driver can beat them.
const PACES: Range<f32> = 0.75..0.95;
/// Bots keep to a lane of their own up to this share of the way from the middle of the road to
/// its edge, and pick another at each checkpoint.
const LANES: f32 = 0.4;
/// Once it's been past a checkpoint that doesn't count it for this long, in seconds, a bot turns
/// back for it.
const MISSED_AFTER: f32 = 0.5;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::Racing, race);
}

/// The middle of the road all the way round a track.
#[derive(Debug)]
struct RacingLine {
    points: Vec<Vec2>,
    /// Which of [`points`](Self::points) each of the track's checkpoints is at.
    checkpoints: Vec<usize>,
}

impl RacingLine {
    fn new(track: &Track) -> Self {
        let mut points = track.outline(0.0, STEP);
        // The last repeats the first.
        points.pop();
        let checkpoints = track
            .checkpoints()
            .iter()
            .map(|checkpoint| nearest(&points, 0, points.len(), checkpoint.center()))
            .collect();
        Self {
            points,
            checkpoints,
        }
    }

    fn point(&self, index: usize) -> Vec2 {
        self.points[index % self.points.len()]
    }

    /// How sharply the line bends at `index`, in radians per world unit.
    fn bend(&self, index: usize) -> f32 {
        let (from, middle, to) = (
            self.point(index),
            self.point(index + BEND_POINTS),
            self.point(index + 2 * BEND_POINTS),
        );
        let (before, after) = (middle - from, to - middle);
        before.angle_to(after).abs() / before.length().max(1.0)
    }

    /// Where a car at `position` is on the way to checkpoint `next`, as an index in
    /// [`points`](Self::points) that keeps counting past the end, and that of the checkpoint.
    ///
    /// Only looks between the last checkpoint and the next, so where the track crosses itself, a
    /// car stays on the road it's on.
    fn locate(&self, position: Vec2, next: usize) -> (usize, usize) {
        let count = self.checkpoints.len();
        let from = self.checkpoints[(next + count - 1) % count];
        let mut to = self.checkpoints[next % count];
        if to <= from {
            to += self.points.len();
        }
        (nearest(&self.points, from, to + 1, position), to)
    }
}

/// Which of `points` in `from..to` is nearest `position`. Indexes past the end start over.
fn nearest(points: &[Vec2], from: usize, to: usize, position: Vec2) -> usize {
    (from..to)
        .min_by_key(|&index| FloatOrd(points[index % points.len()].distance_squared(position)))
        .unwrap_or(from)
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    /// The car it drives: another one each race.
    car: Option<Entity>,
    /// See [`PACES`].
    pace: f32,
    line: Option<(TrackId, RacingLine)>,
    /// The checkpoint it's on its way to.
    next: usize,
    /// How far left of the middle of the road it drives, in world units.
    lane: f32,
    /// How long it's been past its next checkpoint without getting it, in seconds.
    missed: f32,
}

type Me<'w> = (
    Entity,
    &'w CarState,
    &'w RaceProgress,
    &'w mut ActionState<RacingInput>,
);

fn race(
    time: Res<Time>,
    track: Option<Single<&TrackId>>,
    car: Single<Me, With<InputMarker<RacingInput>>>,
    mut mind: Local<Mind>,
) {
    let Some(id) = track.map(|track| **track) else {
        return;
    };
    let (car, state, progress, mut input) = car.into_inner();
    if mind.car != Some(car) || mind.line.as_ref().is_none_or(|(line, _)| *line != id) {
        *mind = Mind {
            car: Some(car),
            pace: rand::rng().random_range(PACES),
            line: Some((id, RacingLine::new(id.track()))),
            next: usize::MAX,
            ..default()
        };
    }
    if mind.next != progress.next_checkpoint {
        mind.next = progress.next_checkpoint;
        mind.missed = 0.0;
        let widest = LANES * id.layout().road_half_width;
        mind.lane = rand::rng().random_range(-widest..=widest);
    }
    let Mind {
        line: Some((_, line)),
        lane,
        pace,
        missed,
        ..
    } = &mut *mind
    else {
        return;
    };
    input.0 = drive_along(
        line,
        *state,
        progress.next_checkpoint,
        *lane,
        *pace,
        missed,
        time.delta_secs(),
    );
}

/// The input that keeps a car in `state` on `line`, `lane` to the left of it, at `pace` (see
/// [`PACES`]), on its way to checkpoint `next`. `missed` counts how long it's been past it.
fn drive_along(
    line: &RacingLine,
    state: CarState,
    next: usize,
    lane: f32,
    pace: f32,
    missed: &mut f32,
    dt: f32,
) -> RacingInput {
    let (at, checkpoint) = line.locate(state.position, next);
    *missed = if at == checkpoint { *missed + dt } else { 0.0 };

    let ahead = LOOK_AHEAD + state.speed.max(0.0) * LOOK_AHEAD_SECONDS;
    let target = if *missed > MISSED_AFTER {
        line.point(checkpoint)
    } else {
        let index = at + (ahead / STEP) as usize;
        let along = line.point(index + 1) - line.point(index);
        line.point(index) + along.normalize_or_zero().perp() * lane
    };
    let off = Vec2::from_angle(state.heading).angle_to(target - state.position);

    // As fast as the car can go here and still have slowed down by the time it gets to each bend.
    let fastest = (0..BENDS_AHEAD)
        .map(|index| {
            let bend = line.bend(at + index).max(1e-3);
            let in_bend = pace * TURN_RATE / bend;
            (in_bend.powi(2) + 2.0 * BRAKE_DECELERATION * STEP * index as f32).sqrt()
        })
        .fold(f32::INFINITY, f32::min);
    let too_fast = state.speed > fastest || (off.abs() > 1.2 && state.speed > 90.0);
    RacingInput {
        throttle: !too_fast,
        brake: too_fast,
        steer: AnalogAxis::from_f32(off * 4.0),
    }
}

#[cfg(test)]
mod tests {
    use super::{PACES, RacingLine, drive_along};
    use crate::config::network::TICK_RATE;
    use crate::minigames::racing::car::{CarState, drive};
    use crate::minigames::racing::progress::RaceProgress;
    use crate::minigames::racing::track::{Surface, TrackId};

    /// How long a bot takes for `laps` laps of `track` from grid slot `slot` in `lane`, in
    /// seconds, and how much of that it spent on the grass.
    fn race(track: TrackId, slot: usize, lane: f32, laps: u32) -> (f32, f32) {
        let layout = track.layout();
        let track = track.track();
        let line = RacingLine::new(track);
        let mut car = CarState::parked(track.grid_position(slot), layout.start_heading);
        let mut progress = RaceProgress::on_grid();
        let dt = 1.0 / TICK_RATE as f32;
        let (mut elapsed, mut grass, mut missed) = (0.0, 0.0, 0.0);
        while progress.laps < laps {
            let input = drive_along(
                &line,
                car,
                progress.next_checkpoint,
                lane,
                PACES.end,
                &mut missed,
                dt,
            );
            let surface = track.surface_at(car.position);
            if surface == Surface::Grass {
                grass += dt;
            }
            let on_pad = track.boost_pad_at(car.position).is_some();
            car = drive(
                car.boosted(on_pad, false),
                input,
                surface,
                track.car_bounds(),
                dt,
            );
            progress = progress.advance(track.checkpoint_at(car.position), track);
            elapsed += dt;
            assert!(
                elapsed < 60.0 * laps as f32,
                "stuck at {car:?}, {progress:?}"
            );
        }
        (elapsed, grass)
    }

    #[test]
    fn bots_get_round_every_track_from_every_place_on_the_grid_without_mowing_the_grass() {
        for track in TrackId::ALL {
            for slot in 0..8 {
                for lane in [-0.4, 0.0, 0.4] {
                    let lane = lane * track.layout().road_half_width;
                    let (elapsed, grass) = race(track, slot, lane, 2);
                    assert!(
                        grass < 0.05 * elapsed,
                        "{grass} s of {elapsed} s on the grass"
                    );
                }
            }
        }
    }
}
