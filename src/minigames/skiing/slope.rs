//! The slope: where the run bends and rolls, and what's on it. The host picks a [`Slope`], little
//! more than a seed, and every peer builds the same [`Course`] from it. So nothing on the slope is
//! ever sent, and the host and everyone predicting ahead of it hit the same trees.
//!
//! Places on the slope are given as `x`, across it (to the right as seen going down), and `down`,
//! how far down from the start line. In the world, down the slope is `-z`.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use serde::{Deserialize, Serialize};

use super::config::{
    AVALANCHE_ACCELERATION, AVALANCHE_HEAD_START, AVALANCHE_START_SPEED, AVALANCHE_STOPS_SHORT,
    AVALANCHE_TOP_SPEED, GATE_HALF_WIDTH, GRADE, HUMP_DOWN_LENGTH, HUMP_HEIGHT,
    HUMP_LANDING_CLEARANCE, HUMP_UP_LENGTH, LAST_STRETCH, Obstacles, PISTE_HALF_WIDTH,
    POWDER_WIDTH, RAMP_HALF_WIDTH, RAMP_HEIGHT, RAMP_LENGTH, RUN_UP, RunLength, SKIER_RADIUS,
};

/// How far down it takes for the run to start bending as much as it will.
const STRAIGHT_START: f32 = 90.0;
/// How much of a ramp's width, at either edge, slopes down to the snow.
const RAMP_EDGE: f32 = 0.5;
/// How far before a ramp, and past its lip, nothing's in the way of those who take it.
const RAMP_APPROACH: f32 = 16.0;
const RAMP_LANDING: f32 = 30.0;
/// How far before and after a gate nothing's in the way.
const GATE_CLEARANCE: f32 = 11.0;
/// How far apart trees are along the forest on each side.
const FOREST_SPACING: f32 = 4.5;

/// The run the host picked. Replicated next to its
/// [`StartTick`](crate::minigames::countdown::StartTick).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slope {
    pub seed: u64,
    pub length: RunLength,
    pub obstacles: Obstacles,
    /// Whether an avalanche comes down behind the skiers.
    pub avalanche: bool,
}

impl Slope {
    /// How far down the avalanche has got, `seconds` after the start. Everything it has passed is
    /// buried.
    pub fn avalanche_front(self, seconds: f32) -> f32 {
        const SPEEDS_UP_FOR: f32 =
            (AVALANCHE_TOP_SPEED - AVALANCHE_START_SPEED) / AVALANCHE_ACCELERATION;
        if !self.avalanche {
            return f32::NEG_INFINITY;
        }
        let seconds = seconds.max(0.0);
        let speeding_up = seconds.min(SPEEDS_UP_FOR);
        let travelled = AVALANCHE_START_SPEED * speeding_up
            + 0.5 * AVALANCHE_ACCELERATION * speeding_up * speeding_up
            + AVALANCHE_TOP_SPEED * (seconds - speeding_up);
        (travelled - AVALANCHE_HEAD_START).min(self.length.metres() - AVALANCHE_STOPS_SHORT)
    }
}

/// A gentle wave along the slope.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Wave {
    height: f32,
    length: f32,
    shift: f32,
}

impl Wave {
    fn random(rng: &mut StdRng, height: f32, length: f32) -> Self {
        Self {
            height,
            length: length * rng.random_range(0.9..1.15),
            shift: rng.random_range(0.0..TAU),
        }
    }

    fn at(self, down: f32) -> f32 {
        (TAU * down / self.length + self.shift).sin() * self.height
    }
}

/// Something to run into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObstacleKind {
    /// Too tall to jump.
    Tree,
    Rock,
    /// Lies across the slope: too wide to always get round, but low.
    Log,
}

/// Something in the way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    pub kind: ObstacleKind,
    pub x: f32,
    pub down: f32,
    /// How big it is, next to others of its kind.
    pub scale: f32,
}

impl Obstacle {
    /// How far it reaches along the slope, and round its ends.
    pub fn radius(self) -> f32 {
        self.scale
            * match self.kind {
                ObstacleKind::Tree => 0.45,
                ObstacleKind::Rock => 0.95,
                ObstacleKind::Log => 0.3,
            }
    }

    /// Half the length of the line down its middle, across the slope.
    pub fn half_length(self) -> f32 {
        match self.kind {
            ObstacleKind::Log => 2.9 * self.scale,
            ObstacleKind::Tree | ObstacleKind::Rock => 0.0,
        }
    }

    /// How high it is over the snow.
    pub fn height(self) -> f32 {
        self.scale
            * match self.kind {
                ObstacleKind::Tree => 4.6,
                ObstacleKind::Rock => 0.8,
                ObstacleKind::Log => 0.55,
            }
    }

    /// The way (x, down) from the nearest point on the line down its middle to a place.
    fn gap(self, x: f32, down: f32) -> Vec2 {
        let along = (x - self.x).clamp(-self.half_length(), self.half_length());
        Vec2::new(x - self.x - along, down - self.down)
    }

    /// The nearest place (x, down) to one that touches it where a skier no longer does.
    pub fn pushed_out(self, x: f32, down: f32) -> Vec2 {
        let gap = self.gap(x, down);
        let apart = self.radius() + SKIER_RADIUS;
        // From right on top of it, back up the slope.
        let away = gap.try_normalize().unwrap_or(Vec2::NEG_Y);
        Vec2::new(x, down) - gap + away * apart
    }
}

/// Two flags to ski between, for a boost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    pub x: f32,
    pub down: f32,
}

/// A wedge of snow to take off from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    pub x: f32,
    /// Where it starts. Its lip is [`RAMP_LENGTH`] further down.
    pub down: f32,
}

impl Ramp {
    /// How high it is over the snow at a place: 0 beside it.
    pub fn height(self, x: f32, down: f32) -> f32 {
        let along = (down - self.down) / RAMP_LENGTH;
        if !(0.0..=1.0).contains(&along) {
            return 0.0;
        }
        let from_edge = RAMP_HALF_WIDTH - (x - self.x).abs();
        RAMP_HEIGHT * along * (from_edge / RAMP_EDGE).clamp(0.0, 1.0)
    }
}

/// The character of one stretch down the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// Wide carving stretch with sparser obstacles and extra boost gates.
    OpenPiste,
    /// Rhythmic humpback rollers that launch tucked and boosted skiers into the air.
    HumpbackRidge,
    /// Tighter tree and rock slalom that rewards carving.
    TreeSlalom,
    /// Jumpable logs, rocks, and ramps that reward timing jumps.
    JumpLine,
}

impl SectionKind {
    const ALL: [Self; 4] = [
        Self::OpenPiste,
        Self::HumpbackRidge,
        Self::TreeSlalom,
        Self::JumpLine,
    ];
}

/// One typed stretch of the run from `start` to `end` metres down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    pub kind: SectionKind,
    pub start: f32,
    pub end: f32,
}

/// A broad groomed snow roller across the piste: gentle enough uphill to keep the mountain
/// strictly downhill, with a steeper backside that lifts tucked or boosted skiers into the air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Humpback {
    /// Where the approach starts (`down` in metres).
    pub down: f32,
    /// Length of the uphill approach to the crest.
    pub up_len: f32,
    /// Length of the steeper backside drop from the crest back to the base slope.
    pub down_len: f32,
    /// Peak height above the base slope at the crest.
    pub height: f32,
}

impl Humpback {
    /// Where the crest sits along the run (`down` in metres).
    pub fn crest(self) -> f32 {
        self.down + self.up_len
    }

    /// Where the backside meets the base slope again (`down` in metres).
    pub fn end(self) -> f32 {
        self.down + self.up_len + self.down_len
    }

    /// Smooth C¹ elevation above the base slope at `down` metres.
    pub fn elevation(self, down: f32) -> f32 {
        let s = down - self.down;
        if s <= 0.0 || s >= self.up_len + self.down_len {
            0.0
        } else if s <= self.up_len {
            0.5 * self.height * (1.0 - (PI * s / self.up_len).cos())
        } else {
            let u = s - self.up_len;
            0.5 * self.height * (1.0 + (PI * u / self.down_len).cos())
        }
    }

    /// Whether `down` lies on the downward-sloping landing backside (or landing run-out) of this
    /// humpback.
    pub fn is_backside(self, down: f32) -> bool {
        let s = down - self.down;
        s > self.up_len + 1.0 && s < self.up_len + self.down_len + 14.0
    }
}

/// Everything on a [`Slope`]. Local to each peer, on the same entity.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct Course {
    slope: Slope,
    /// Which way the run bends.
    bends: [Wave; 2],
    /// How the snow rises and falls on its way down.
    rolls: [Wave; 2],
    /// Typed stretches down the run.
    sections: Vec<Section>,
    /// Groomed snow rollers built inside [`SectionKind::HumpbackRidge`] sections.
    humpbacks: Vec<Humpback>,
    /// From the top down.
    obstacles: Vec<Obstacle>,
    gates: Vec<Gate>,
    ramps: Vec<Ramp>,
}

/// Builds the [`Course`] on every peer as a [`Slope`] arrives.
pub struct SlopePlugin;

impl Plugin for SlopePlugin {
    fn build(&self, app: &mut App) {
        app.component::<Slope>().replicate();
        app.add_observer(build_course);
    }
}

fn build_course(slope: On<Add<Slope>>, slopes: Query<&Slope>, mut commands: Commands) {
    let Ok(&slope_picked) = slopes.get(slope.entity) else {
        return;
    };
    let course = Course::new(slope_picked);
    debug!(
        "Built the ski run {slope_picked:?}: {} obstacles, {} gates and {} ramps",
        course.obstacles.len(),
        course.gates.len(),
        course.ramps.len()
    );
    commands.entity(slope.entity).insert(course);
}

impl Course {
    /// The course on `slope`: the same for the same slope.
    pub fn new(slope: Slope) -> Self {
        let mut rng = StdRng::seed_from_u64(slope.seed);
        let mut course = Self {
            slope,
            bends: [
                Wave::random(&mut rng, 13.0, 270.0),
                Wave::random(&mut rng, 4.5, 125.0),
            ],
            rolls: [
                Wave::random(&mut rng, 1.3, 72.0),
                Wave::random(&mut rng, 0.3, 37.0),
            ],
            sections: Vec::new(),
            humpbacks: Vec::new(),
            obstacles: Vec::new(),
            gates: Vec::new(),
            ramps: Vec::new(),
        };
        course.add_sections(&mut rng);
        course.add_humpbacks(&mut rng);
        course.add_ramps(&mut rng);
        course.add_gates(&mut rng);
        course.add_obstacles(&mut rng);
        course.add_forest(&mut rng);
        course.obstacles.sort_by(|a, b| a.down.total_cmp(&b.down));
        course
    }

    /// Partition the playable run into non-repeating typed sections so every seed feels distinct.
    fn add_sections(&mut self, rng: &mut StdRng) {
        let end_limit = self.length() - LAST_STRETCH;
        let mut cursor = RUN_UP;
        let mut prev: Option<SectionKind> = None;

        while cursor < end_limit {
            let span = rng.random_range(130.0..175.0);
            let next = if end_limit - (cursor + span) < 95.0 {
                end_limit
            } else {
                cursor + span
            };
            let choices: Vec<SectionKind> = SectionKind::ALL
                .into_iter()
                .filter(|&kind| Some(kind) != prev)
                .collect();
            let kind = choices[rng.random_range(0..choices.len())];
            self.sections.push(Section {
                kind,
                start: cursor,
                end: next,
            });
            prev = Some(kind);
            cursor = next;
        }

        // Guarantee at least one HumpbackRidge on every run while keeping adjacent sections varied.
        if !self
            .sections
            .iter()
            .any(|s| s.kind == SectionKind::HumpbackRidge)
            && !self.sections.is_empty()
        {
            let idx = (self.sections.len() / 2).min(self.sections.len() - 1);
            self.sections[idx].kind = SectionKind::HumpbackRidge;
        }
        // Guarantee at least one TreeSlalom or JumpLine when there are multiple sections.
        if self.sections.len() >= 2
            && !self
                .sections
                .iter()
                .any(|s| matches!(s.kind, SectionKind::TreeSlalom | SectionKind::JumpLine))
            && let Some(slot) = self
                .sections
                .iter_mut()
                .find(|s| s.kind != SectionKind::HumpbackRidge)
        {
            slot.kind = SectionKind::TreeSlalom;
        }
    }

    /// Place rhythmic non-overlapping humpbacks inside every [`SectionKind::HumpbackRidge`].
    fn add_humpbacks(&mut self, rng: &mut StdRng) {
        let total = HUMP_UP_LENGTH + HUMP_DOWN_LENGTH;
        for section in &self.sections {
            if section.kind != SectionKind::HumpbackRidge {
                continue;
            }
            let mut down = section.start + 12.0;
            while down + total <= section.end - 8.0 {
                self.humpbacks.push(Humpback {
                    down,
                    up_len: HUMP_UP_LENGTH,
                    down_len: HUMP_DOWN_LENGTH,
                    height: HUMP_HEIGHT * rng.random_range(0.94..1.0),
                });
                down += total + rng.random_range(20.0..30.0);
            }
        }
    }

    /// Ramps where the run is straight enough, avoiding humpback spans.
    fn add_ramps(&mut self, rng: &mut StdRng) {
        let mut down = rng.random_range(90.0..140.0);
        while down < self.length() - LAST_STRETCH - RAMP_LANDING {
            let (from, to) = (down - RAMP_APPROACH, down + RAMP_LENGTH + RAMP_LANDING);
            if let Some(hump) = self
                .humpbacks
                .iter()
                .find(|h| to > h.down - 6.0 && from < h.end() + 12.0)
            {
                down = (hump.end() + RAMP_APPROACH + 13.0).max(down + 5.0);
                continue;
            }
            let Some((left, right)) = self.straight_part(from, to, RAMP_HALF_WIDTH) else {
                down += 5.0;
                continue;
            };
            let x = rng.random_range(left..right);
            self.ramps.push(Ramp { x, down });
            let step = match self.section_at(down) {
                Some(SectionKind::JumpLine) => rng.random_range(80.0..115.0),
                _ => rng.random_range(95.0..135.0),
            };
            down += step;
        }
    }

    /// Gates between the ramps and humpback crests, modulated by section type.
    fn add_gates(&mut self, rng: &mut StdRng) {
        let mut down = rng.random_range(55.0..75.0);
        while down < self.length() - LAST_STRETCH {
            if let Some(ramp) = self.ramps.iter().find(|ramp| {
                (ramp.down - GATE_CLEARANCE..ramp.down + RAMP_LENGTH + RAMP_LANDING).contains(&down)
            }) {
                down = ramp.down + RAMP_LENGTH + RAMP_LANDING;
                continue;
            }
            if let Some(hump) = self
                .humpbacks
                .iter()
                .find(|h| (h.crest() - 4.0..h.end() + 14.0).contains(&down))
            {
                down = (hump.end() + 15.0).max(down + 5.0);
                continue;
            }
            let (from, to) = (down - GATE_CLEARANCE, down + GATE_CLEARANCE);
            let Some((left, right)) = self.straight_part(from, to, GATE_HALF_WIDTH) else {
                down += 5.0;
                continue;
            };
            let x = rng.random_range(left..right);
            self.gates.push(Gate { x, down });
            let step = match self.section_at(down) {
                Some(SectionKind::OpenPiste) => rng.random_range(50.0..75.0),
                Some(SectionKind::TreeSlalom) => rng.random_range(55.0..82.0),
                _ => rng.random_range(65.0..92.0),
            };
            down += step;
        }
    }

    /// From where to where across the slope (`x`) something `half_width` wide can be, with groomed
    /// snow straight before and after it all the way between `from` and `to`. `None` if there's
    /// hardly anywhere.
    fn straight_part(&self, from: f32, to: f32, half_width: f32) -> Option<(f32, f32)> {
        const STEPS: u8 = 10;
        let reach = PISTE_HALF_WIDTH - half_width - 0.5;
        let (left, right) = (0..=STEPS)
            .map(|step| self.middle(from.lerp(to, f32::from(step) / f32::from(STEPS))))
            .fold(
                (f32::NEG_INFINITY, f32::INFINITY),
                |(left, right), middle| (left.max(middle - reach), right.min(middle + reach)),
            );
        (right - left > 1.0).then_some((left, right))
    }

    /// Rows of trees, rocks or a log across the run, shaped by the active [`SectionKind`].
    fn add_obstacles(&mut self, rng: &mut StdRng) {
        let base_spacing = self.slope.obstacles.spacing();
        let mut down = RUN_UP;
        while down < self.length() - LAST_STRETCH {
            let section = self.section_at(down);
            let (spacing_scale, tree_cut, rock_cut) = match section {
                Some(SectionKind::OpenPiste) => (1.30, 45, 80),
                Some(SectionKind::HumpbackRidge) => (1.20, 45, 80),
                Some(SectionKind::TreeSlalom) => (0.80, 68, 92),
                Some(SectionKind::JumpLine) => (0.92, 22, 55),
                None => (1.0, 50, 75),
            };
            let roll = rng.random_range(0..100);
            let (kind, count) = if roll < tree_cut {
                (ObstacleKind::Tree, rng.random_range(2..=4))
            } else if roll < rock_cut {
                (ObstacleKind::Rock, rng.random_range(2..=3))
            } else {
                (ObstacleKind::Log, 1)
            };
            // Each somewhere in its own part of the row, so there's always a way between them.
            let part = 2.0 * (PISTE_HALF_WIDTH - 1.0) / count as f32;
            for index in 0..count {
                let jitter = rng.random_range(-0.35..0.35);
                let place = (index as f32 + 0.5 + jitter) * part - (PISTE_HALF_WIDTH - 1.0);
                let down = down + rng.random_range(-2.0..2.0);
                let obstacle = Obstacle {
                    kind,
                    x: self.middle(down) + place,
                    down,
                    scale: rng.random_range(0.85..1.2),
                };
                if self.is_out_of_the_way(obstacle) {
                    self.obstacles.push(obstacle);
                }
            }
            down += base_spacing * spacing_scale * rng.random_range(0.8..1.2);
        }
    }

    /// Trees in the deep snow on both sides, all the way down.
    fn add_forest(&mut self, rng: &mut StdRng) {
        let mut down = -10.0;
        while down < self.length() - 5.0 {
            for side in [-1.0, 1.0] {
                let down = down + rng.random_range(-1.5..1.5);
                let out = PISTE_HALF_WIDTH + rng.random_range(2.0..POWDER_WIDTH);
                self.obstacles.push(Obstacle {
                    kind: ObstacleKind::Tree,
                    x: self.middle(down) + side * out,
                    down,
                    scale: rng.random_range(0.9..1.5),
                });
            }
            down += FOREST_SPACING;
        }
    }

    /// Whether `obstacle` is clear of every gate, ramp, and humpback landing zone.
    fn is_out_of_the_way(&self, obstacle: Obstacle) -> bool {
        let pad = obstacle.radius() + SKIER_RADIUS;
        let reach = obstacle.half_length() + obstacle.radius() + 2.0 * SKIER_RADIUS;
        let by_ramp = self.ramps.iter().any(|ramp| {
            let along =
                ramp.down - RAMP_APPROACH - pad..ramp.down + RAMP_LENGTH + RAMP_LANDING + pad;
            along.contains(&obstacle.down) && (obstacle.x - ramp.x).abs() < RAMP_HALF_WIDTH + reach
        });
        let by_gate = self.gates.iter().any(|gate| {
            (obstacle.down - gate.down).abs() < GATE_CLEARANCE + pad
                && (obstacle.x - gate.x).abs() < GATE_HALF_WIDTH + reach
        });
        let by_hump = self.humpbacks.iter().any(|hump| {
            (hump.crest() - 4.0..hump.crest() + HUMP_LANDING_CLEARANCE).contains(&obstacle.down)
        });
        !by_ramp && !by_gate && !by_hump
    }

    /// The slope it's on.
    pub fn slope(&self) -> Slope {
        self.slope
    }

    /// How far down the finish is.
    pub fn length(&self) -> f32 {
        self.slope.length.metres()
    }

    /// Everything in the way, from the top down.
    pub fn obstacles(&self) -> &[Obstacle] {
        &self.obstacles
    }

    pub fn gates(&self) -> &[Gate] {
        &self.gates
    }

    pub fn ramps(&self) -> &[Ramp] {
        &self.ramps
    }

    /// Typed stretches along the run, from top to bottom.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The [`SectionKind`] covering `down` metres down the run, if inside the playable zone.
    pub fn section_at(&self, down: f32) -> Option<SectionKind> {
        self.sections
            .iter()
            .find(|section| down >= section.start && down < section.end)
            .map(|section| section.kind)
    }

    /// Groomed snow rollers along the run.
    pub fn humpbacks(&self) -> &[Humpback] {
        &self.humpbacks
    }

    /// Whether `down` lies on the downward-sloping landing backside of any humpback.
    pub fn is_hump_backside(&self, down: f32) -> bool {
        self.humpbacks.iter().any(|hump| hump.is_backside(down))
    }

    /// The middle of the run (`x`) at `down`. The start is straight ahead of it.
    pub fn middle(&self, down: f32) -> f32 {
        let far = (down / STRAIGHT_START).clamp(0.0, 1.0);
        let bend: f32 = self.bends.iter().map(|wave| wave.at(down)).sum();
        bend * far * far * (3.0 - 2.0 * far)
    }

    /// How high the snow is at a place, without any ramps.
    pub fn snow(&self, x: f32, down: f32) -> f32 {
        let roll: f32 = self.rolls.iter().map(|wave| wave.at(down)).sum();
        let hump: f32 = self.humpbacks.iter().map(|h| h.elevation(down)).sum();
        // It rises to the forest on both sides, less steeply further out.
        let out = ((x - self.middle(down)).abs() - PISTE_HALF_WIDTH).max(0.0);
        let near = out.min(10.0);
        let bank = 0.02 * near * near + 0.4 * (out - near);
        -GRADE * down + roll + hump + bank
    }

    /// How high what a skier stands on is at a place: the snow, or a ramp.
    pub fn surface(&self, x: f32, down: f32) -> f32 {
        let ramp: f32 = self.ramps.iter().map(|ramp| ramp.height(x, down)).sum();
        self.snow(x, down) + ramp
    }

    /// The point in the world on the surface at a place.
    pub fn on_surface(&self, x: f32, down: f32) -> Vec3 {
        Vec3::new(x, self.surface(x, down), -down)
    }

    /// Whether a place is in the deep snow beside the run.
    pub fn is_powder(&self, x: f32, down: f32) -> bool {
        (x - self.middle(down)).abs() > PISTE_HALF_WIDTH
    }

    /// The nearest `x` at `down` that isn't in the thick of the forest.
    pub fn keep_out_of_forest(&self, x: f32, down: f32) -> f32 {
        let reach = PISTE_HALF_WIDTH + POWDER_WIDTH;
        let middle = self.middle(down);
        x.clamp(middle - reach, middle + reach)
    }

    /// Whether a place is on a ramp.
    pub fn is_on_ramp(&self, x: f32, down: f32) -> bool {
        self.ramps.iter().any(|ramp| ramp.height(x, down) > 0.0)
    }

    /// Whether going from `before` to `now` down the slope, at `x`, goes through a gate.
    pub fn goes_through_gate(&self, x: f32, before: f32, now: f32) -> bool {
        self.gates.iter().any(|gate| {
            before < gate.down && gate.down <= now && (x - gate.x).abs() < GATE_HALF_WIDTH
        })
    }

    /// What a skier whose feet are at `position` runs into, if anything.
    pub fn hit(&self, position: Vec3) -> Option<Obstacle> {
        // The biggest rock there can be.
        const FURTHEST: f32 = 1.2 + SKIER_RADIUS;
        let (x, down) = (position.x, -position.z);
        let first = self
            .obstacles
            .partition_point(|obstacle| obstacle.down < down - FURTHEST);
        self.obstacles[first..]
            .iter()
            .take_while(|obstacle| obstacle.down < down + FURTHEST)
            .find(|obstacle| {
                let apart = obstacle.radius() + SKIER_RADIUS;
                obstacle.gap(x, down).length_squared() < apart * apart
                    && position.y - self.snow(obstacle.x, obstacle.down) < obstacle.height()
            })
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::{Vec2, Vec3};

    use super::{Course, Obstacle, ObstacleKind, Slope};
    use crate::minigames::skiing::config::{
        AVALANCHE_HEAD_START, AVALANCHE_STOPS_SHORT, GATE_HALF_WIDTH, LAST_STRETCH, Obstacles,
        PISTE_HALF_WIDTH, RAMP_HEIGHT, RAMP_LENGTH, RUN_UP, RunLength, SKIER_RADIUS,
    };

    const SLOPE: Slope = Slope {
        seed: 7,
        length: RunLength::Medium,
        obstacles: Obstacles::Many,
        avalanche: true,
    };

    fn slopes() -> impl Iterator<Item = Slope> {
        (0..20).map(|seed| Slope { seed, ..SLOPE })
    }

    #[test]
    fn the_same_slope_is_the_same_course_and_another_seed_another() {
        assert_eq!(Course::new(SLOPE), Course::new(SLOPE));
        let other = Course::new(Slope { seed: 8, ..SLOPE });
        assert_ne!(Course::new(SLOPE).obstacles(), other.obstacles());
    }

    #[test]
    fn nothing_is_in_the_way_at_the_start_and_the_finish() {
        for course in slopes().map(Course::new) {
            for obstacle in course.obstacles() {
                let on_piste = (obstacle.x - course.middle(obstacle.down)).abs() < PISTE_HALF_WIDTH;
                if on_piste {
                    assert!(obstacle.down >= RUN_UP - 2.0, "{obstacle:?}");
                    assert!(obstacle.down <= course.length() - LAST_STRETCH + 2.0);
                }
            }
        }
    }

    #[test]
    fn every_course_has_gates_and_ramps_with_nothing_in_front_of_them() {
        for course in slopes().map(Course::new) {
            assert!(course.gates().len() >= 6, "{}", course.gates().len());
            assert!(course.ramps().len() >= 4, "{}", course.ramps().len());
            for gate in course.gates() {
                for x in [-1.0, 0.0, 1.0].map(|side| gate.x + side * GATE_HALF_WIDTH) {
                    for step in 0..40 {
                        let down = gate.down - 10.0 + step as f32 * 0.5;
                        assert_eq!(course.hit(course.on_surface(x, down)), None);
                    }
                }
            }
            for ramp in course.ramps() {
                assert!(!course.is_powder(ramp.x, ramp.down));
                for step in 0..90 {
                    let down = ramp.down - 15.0 + step as f32 * 0.5;
                    assert_eq!(course.hit(course.on_surface(ramp.x, down)), None);
                }
            }
        }
    }

    #[test]
    fn more_obstacles_means_more_obstacles() {
        let count = |obstacles| {
            let course = Course::new(Slope { obstacles, ..SLOPE });
            course.obstacles().len()
        };
        assert!(count(Obstacles::Few) < count(Obstacles::Some));
        assert!(count(Obstacles::Some) < count(Obstacles::Many));
    }

    #[test]
    fn a_ramp_rises_to_its_lip() {
        let course = Course::new(SLOPE);
        let ramp = course.ramps()[0];
        let over_snow = |x: f32, down: f32| course.surface(x, down) - course.snow(x, down);
        assert!(over_snow(ramp.x, ramp.down - 0.1).abs() < 1e-3);
        assert!((over_snow(ramp.x, ramp.down + RAMP_LENGTH - 0.01) - RAMP_HEIGHT).abs() < 0.01);
        assert!(over_snow(ramp.x, ramp.down + RAMP_LENGTH + 0.01).abs() < 1e-3);
        assert!(over_snow(ramp.x + 5.0, ramp.down + 3.0).abs() < 1e-3);
    }

    #[test]
    fn the_snow_always_goes_down_the_run() {
        for course in slopes().map(Course::new) {
            for step in 0..1800 {
                let down = step as f32 * 0.5;
                let x = course.middle(down);
                assert!(
                    course.snow(x, down + 0.5) < course.snow(x, down),
                    "at {down}"
                );
            }
        }
    }

    #[test]
    fn a_skier_hits_what_they_touch_unless_they_jump_it() {
        let course = Course::new(SLOPE);
        let find = |kind| {
            *course
                .obstacles()
                .iter()
                .find(|obstacle| obstacle.kind == kind)
                .unwrap()
        };
        for kind in [ObstacleKind::Tree, ObstacleKind::Rock, ObstacleKind::Log] {
            let obstacle = find(kind);
            let above = |height: f32| {
                Vec3::new(
                    obstacle.x,
                    course.snow(obstacle.x, obstacle.down) + height,
                    -obstacle.down,
                )
            };
            assert_eq!(course.hit(above(0.0)), Some(obstacle));
            assert_ne!(course.hit(above(obstacle.height() + 0.01)), Some(obstacle));
            let clears = obstacle.height() < 1.0;
            assert_eq!(clears, kind != ObstacleKind::Tree);
        }
    }

    #[test]
    fn being_pushed_out_only_just_clears_it() {
        let log = Obstacle {
            kind: ObstacleKind::Log,
            x: 3.0,
            down: 100.0,
            scale: 1.0,
        };
        let apart = log.radius() + SKIER_RADIUS;
        // Head on, somewhere along it.
        let out = log.pushed_out(4.0, 99.9);
        assert!(out.distance(Vec2::new(4.0, 100.0 - apart)) < 1e-4, "{out}");
        // Round its end.
        let end = 3.0 + log.half_length();
        let out = log.pushed_out(end + 0.1, 100.0);
        assert!(out.distance(Vec2::new(end + apart, 100.0)) < 1e-4, "{out}");
        // Right on it.
        let out = log.pushed_out(3.0, 100.0);
        assert!(out.distance(Vec2::new(3.0, 100.0 - apart)) < 1e-4, "{out}");
    }

    #[test]
    fn the_avalanche_waits_for_the_start_and_stops_before_the_finish() {
        for length in [RunLength::Short, RunLength::Medium, RunLength::Long] {
            let slope = Slope { length, ..SLOPE };
            let front = |seconds: f32| slope.avalanche_front(seconds);
            assert!((front(-5.0) + AVALANCHE_HEAD_START).abs() < 1e-4);
            assert!((front(0.0) + AVALANCHE_HEAD_START).abs() < 1e-4);
            for second in 0..100 {
                assert!(front(second as f32 + 1.0) >= front(second as f32));
            }
            assert!((front(500.0) - (length.metres() - AVALANCHE_STOPS_SHORT)).abs() < 1e-3);
        }
        let without = Slope {
            avalanche: false,
            ..SLOPE
        };
        assert!(without.avalanche_front(100.0) < -1e9);
    }

    #[test]
    fn every_course_has_varied_sections_and_humpbacks_with_clear_landings() {
        use super::SectionKind;
        use crate::minigames::skiing::config::HUMP_LANDING_CLEARANCE;

        for course in slopes().map(Course::new) {
            assert!(
                course.sections().len() >= 3,
                "expected >= 3 sections, got {}",
                course.sections().len()
            );
            for pair in course.sections().windows(2) {
                assert_ne!(
                    pair[0].kind, pair[1].kind,
                    "adjacent sections should differ: {pair:?}"
                );
            }
            assert!(
                course
                    .sections()
                    .iter()
                    .any(|s| s.kind == SectionKind::HumpbackRidge),
                "every course should include a HumpbackRidge section"
            );
            assert!(
                course.humpbacks().len() >= 2,
                "expected >= 2 humpbacks, got {}",
                course.humpbacks().len()
            );
            for hump in course.humpbacks() {
                for obstacle in course.obstacles() {
                    let on_piste =
                        (obstacle.x - course.middle(obstacle.down)).abs() < PISTE_HALF_WIDTH;
                    if on_piste {
                        assert!(
                            !(hump.crest() - 4.0..hump.crest() + HUMP_LANDING_CLEARANCE)
                                .contains(&obstacle.down),
                            "obstacle {obstacle:?} inside humpback landing zone {hump:?}"
                        );
                    }
                }
            }
        }
    }
}
