//! How bots steer their curve: try out a few ways ahead, and take the one that stays alive longest
//! and ends up with the most room.

use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use super::brain::play;
use super::senses::Speeds;
use crate::config::network::TICK_RATE;
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::curvefever::CurveInput;
use crate::minigames::curvefever::config::{CurveArena, HEAD_RADIUS, POWERUP_RADIUS};
use crate::minigames::curvefever::curve::{
    CurveAlive, CurveEffects, CurveHead, CurveState, hits_wall, step_curve,
};
use crate::minigames::curvefever::powerups::Powerup;
use crate::minigames::curvefever::round::CurveFeverBoard;
use crate::minigames::curvefever::trails::{
    LocalTrailStore, NetTrailSegment, point_segment_distance_sq,
};

/// The size of the squares a bot remembers trails in, in world units.
const SQUARE: f32 = 3.0;
/// How far from a trail a bot stays at least, on top of what it takes not to hit it.
const MARGIN: f32 = 1.2;
/// A bot's own trail only counts once it's this far behind, or it would always be crashing into
/// it.
const NECK: f32 = 14.0;
/// How far apart the moments are that a bot looks at on each way ahead, in ticks.
const TICKS_PER_STEP: i32 = 4;
/// How many of those it looks ahead: 2 seconds.
const STEPS: usize = 64;
/// On which of those steps a way ahead can turn another way.
const TURNS: [usize; 2] = [8, 24];
/// How often a bot changes its mind, in ticks.
const THINK_EVERY: u32 = 8;
/// How close to another curve's head a bot dares go, in world units.
const RIVAL_MARGIN: f32 = 12.0;
/// How far a bot looks round itself for room at the end of a way ahead, in world units.
const ROOM: f32 = 70.0;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::CurveFever, steer);
}

/// Where the trails are.
#[derive(Debug)]
struct TrailGrid {
    arena: CurveArena,
    columns: usize,
    rows: usize,
    taken: Vec<bool>,
    /// [`LocalTrailStore::generation`], and how many of its segments are in here.
    generation: u64,
    seen: usize,
    /// The bot's own segments that are still too close behind it to count.
    neck: Vec<NetTrailSegment>,
}

impl TrailGrid {
    fn new(arena: CurveArena, generation: u64) -> Self {
        let columns = (arena.width() / SQUARE).ceil() as usize;
        let rows = (arena.height() / SQUARE).ceil() as usize;
        Self {
            arena,
            columns,
            rows,
            taken: vec![false; columns * rows],
            generation,
            seen: 0,
            neck: Vec::new(),
        }
    }

    /// Take in what's new in `trails`, for the curve of `owner` with its head at `head`.
    fn update(&mut self, trails: &LocalTrailStore, owner: PeerId, head: Vec2) {
        for segment in trails.segments.iter().skip(self.seen) {
            if segment.owner == owner {
                self.neck.push(*segment);
            } else {
                self.mark(*segment);
            }
        }
        self.seen = trails.segments.len();
        let (behind, neck): (Vec<_>, Vec<_>) = std::mem::take(&mut self.neck)
            .into_iter()
            .partition(|segment| segment.to.distance(head) > NECK);
        self.neck = neck;
        for segment in behind {
            self.mark(segment);
        }
    }

    fn mark(&mut self, segment: NetTrailSegment) {
        let reach = segment.radius + HEAD_RADIUS + MARGIN;
        let corner = Vec2::new(self.arena.left, self.arena.bottom);
        let low = (segment.from.min(segment.to) - reach - corner) / SQUARE;
        let high = (segment.from.max(segment.to) + reach - corner) / SQUARE;
        let squares = |low: f32, high: f32, count: usize| {
            low.max(0.0) as usize..(high.max(0.0) as usize + 1).min(count)
        };
        for row in squares(low.y, high.y, self.rows) {
            for column in squares(low.x, high.x, self.columns) {
                let middle = corner + (Vec2::new(column as f32, row as f32) + 0.5) * SQUARE;
                if point_segment_distance_sq(middle, segment.from, segment.to) < reach * reach {
                    self.taken[row * self.columns + column] = true;
                }
            }
        }
    }

    fn is_taken(&self, position: Vec2) -> bool {
        let at = (position - Vec2::new(self.arena.left, self.arena.bottom)) / SQUARE;
        if at.x < 0.0 || at.y < 0.0 {
            return true;
        }
        let (column, row) = (at.x as usize, at.y as usize);
        column >= self.columns || row >= self.rows || self.taken[row * self.columns + column]
    }
}

/// What a bot remembers between ticks.
#[derive(Default)]
struct Mind {
    grid: Option<TrailGrid>,
    speeds: Speeds,
    ticks: u32,
    steer: f32,
}

type Me<'w> = (
    &'w CurveHead,
    &'w CurveState,
    &'w CurveAlive,
    &'w CurveEffects,
    &'w mut ActionState<CurveInput>,
);

type Rival<'w> = (Entity, &'w CurveState, &'w CurveAlive);

#[allow(clippy::too_many_arguments)]
fn steer(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    board: Option<Single<&CurveFeverBoard>>,
    trails: Res<LocalTrailStore>,
    powerups: Query<&Powerup>,
    me: Single<Me, With<InputMarker<CurveInput>>>,
    rivals: Query<Rival, (With<CurveHead>, Without<InputMarker<CurveInput>>)>,
    mut mind: Local<Mind>,
) {
    let Some(board) = board else {
        return;
    };
    let (head, state, alive, effects, mut input) = me.into_inner();
    let dt = time.delta_secs();
    let mut heads = Vec::new();
    for (entity, rival, rival_alive) in &rivals {
        let at = rival.position;
        let velocity = mind.speeds.see(entity, at.extend(0.0), 40.0, dt).truncate();
        if rival_alive.0 {
            heads.push((at, velocity));
        }
    }
    if !alive.0 {
        return;
    }
    let mind = &mut *mind;
    let arena = board.arena();
    let grid = mind
        .grid
        .take_if(|grid| grid.arena == arena && grid.generation == trails.generation);
    let grid = mind
        .grid
        .insert(grid.unwrap_or_else(|| TrailGrid::new(arena, trails.generation)));
    grid.update(&trails, head.owner, state.position);

    mind.ticks = mind.ticks.wrapping_add(1);
    if mind.ticks.is_multiple_of(THINK_EVERY) {
        let view = View {
            grid,
            heads: &heads,
            powerups: &powerups.iter().map(|it| it.position).collect::<Vec<_>>(),
            effects: *effects,
            speed_scale: board.speed_scale,
            tick: timeline.tick(),
        };
        mind.steer = view.best_steer(*state);
    }
    input.0 = CurveInput {
        steer: AnalogAxis::from_f32(mind.steer),
    };
}

/// Everything a way ahead is judged by.
struct View<'a> {
    grid: &'a TrailGrid,
    /// Where the other curves' heads are and how fast they're going.
    heads: &'a [(Vec2, Vec2)],
    powerups: &'a [Vec2],
    effects: CurveEffects,
    speed_scale: f32,
    tick: Tick,
}

impl View<'_> {
    /// The steering that the best way ahead starts with.
    fn best_steer(&self, state: CurveState) -> f32 {
        const STEERS: [f32; 3] = [0.0, 1.0, -1.0];
        let mut best = (f32::NEG_INFINITY, 0.0);
        for first in STEERS {
            for second in STEERS {
                for third in STEERS {
                    let luck = rand::rng().random_range(0.0..0.4);
                    let score = self.judge(state, [first, second, third]) + luck;
                    if score > best.0 {
                        best = (score, first);
                    }
                }
            }
        }
        best.1
    }

    /// How good it is to steer `plan`'s three ways in turn, from `state`: how long it goes well,
    /// and if it does all the way, how much room there is at the end.
    fn judge(&self, mut state: CurveState, plan: [f32; 3]) -> f32 {
        let dt = TICKS_PER_STEP as f32 / TICK_RATE as f32;
        let mut treats = 0.0;
        for step in 0..STEPS {
            let steer = plan[TURNS.iter().filter(|&&turn| step >= turn).count()];
            let input = CurveInput {
                steer: AnalogAxis::from_f32(steer),
            };
            let tick = self.tick + step as i32 * TICKS_PER_STEP;
            (state, _) = step_curve(
                state,
                input,
                self.effects,
                self.speed_scale,
                self.grid.arena,
                tick,
                dt,
            );
            let elapsed = (step + 1) as f32 * dt;
            let at = state.position;
            let wall = !self.effects.can_wrap(tick) && hits_wall(at, self.grid.arena);
            let trail = !self.effects.is_ghost(tick)
                && (self.grid.is_taken(at)
                    || self.heads.iter().any(|&(head, velocity)| {
                        at.distance(head + velocity * elapsed) < RIVAL_MARGIN
                    }));
            if wall || trail {
                return 10.0 * elapsed;
            }
            if self
                .powerups
                .iter()
                .any(|powerup| at.distance(*powerup) < POWERUP_RADIUS + HEAD_RADIUS)
            {
                treats = 1.5;
            }
        }
        10.0 * STEPS as f32 * dt + 4.0 * self.room(state) + treats
    }

    /// How much of the way ahead and to the sides of a curve in `state` is free, up to [`ROOM`]:
    /// 1 if all of it is.
    fn room(&self, state: CurveState) -> f32 {
        const DIRECTIONS: [f32; 5] = [-1.6, -0.8, 0.0, 0.8, 1.6];
        let free: f32 = DIRECTIONS
            .into_iter()
            .map(|turn| {
                let direction = Vec2::from_angle(state.heading + turn);
                let mut far = 0.0;
                while far < ROOM && !self.grid.is_taken(state.position + direction * far) {
                    far += 2.0 * SQUARE;
                }
                far.min(ROOM) / ROOM
            })
            .sum();
        free / DIRECTIONS.len() as f32
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::{PeerId, Tick};

    use super::{THINK_EVERY, TrailGrid, View};
    use crate::controls::AnalogAxis;
    use crate::minigames::curvefever::CurveInput;
    use crate::minigames::curvefever::config::{CurveArena, TRAIL_RADIUS};
    use crate::minigames::curvefever::curve::{CurveEffects, CurveState, hits_wall, step_curve};
    use crate::minigames::curvefever::trails::{LocalTrailStore, NetTrailSegment};

    const ME: PeerId = PeerId::Netcode(1);

    /// A bot alone in the arena, filling it with its own trail without the gaps it would get:
    /// how long it lasts, in seconds.
    fn alone_for(seconds: f32) -> f32 {
        let arena = CurveArena::for_players(2);
        let mut trails = LocalTrailStore::default();
        let mut grid = TrailGrid::new(arena, 0);
        let mut state = CurveState::spawned(Vec2::new(-200.0, 0.0), 0.0, 7);
        let (dt, mut elapsed, mut steer, mut laid) = (1.0 / 128.0, 0.0, 0.0, state.position);
        for tick in 0..(seconds / dt) as u32 {
            grid.update(&trails, ME, state.position);
            if tick % THINK_EVERY == 0 {
                let view = View {
                    grid: &grid,
                    heads: &[],
                    powerups: &[],
                    effects: CurveEffects::default(),
                    speed_scale: 1.0,
                    tick: Tick(tick),
                };
                steer = view.best_steer(state);
            }
            let input = CurveInput {
                steer: AnalogAxis::from_f32(steer),
            };
            let effects = CurveEffects::default();
            (state, _) = step_curve(state, input, effects, 1.0, arena, Tick(tick), dt);
            elapsed += dt;
            if hits_wall(state.position, arena) || grid.is_taken(state.position) {
                break;
            }
            if laid.distance(state.position) > 3.2 {
                let segment = NetTrailSegment {
                    owner: ME,
                    color: 0,
                    from: laid,
                    to: state.position,
                    radius: TRAIL_RADIUS,
                };
                trails.push(0, segment);
                laid = state.position;
            }
        }
        elapsed
    }

    #[test]
    fn a_bot_steers_clear_of_walls_and_its_own_trail_for_a_good_while() {
        // It steers partly by luck, so now and then it crashes early. Judge it by its usual game.
        let mut lasted: Vec<f32> = (0..15).map(|_| alone_for(30.0)).collect();
        lasted.sort_by(f32::total_cmp);
        let usual = lasted[lasted.len() / 2];
        // Driving straight, it would hit the wall after 6 seconds.
        assert!(usual > 20.0, "usually only lasts {usual} s: {lasted:?}");
    }
}
