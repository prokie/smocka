//! Each player's curve head: replicated identity, predicted/interpolated kinematics, active
//! power-up effects, deterministic random gap scheduling, and host-authoritative alive status.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    BASE_SPEED, BASE_TURN_RATE, CurveArena, GAP_DURATION_SECONDS, GAP_INTERVAL_MAX,
    GAP_INTERVAL_MIN, GHOST_TICKS, HEAD_RADIUS, INVERT_TICKS, SLOW_DOWN_FACTOR, SLOW_DOWN_TICKS,
    SPAWN_GRACE_SECONDS, SPAWN_WALL_MARGIN, SPEED_UP_FACTOR, SPEED_UP_TICKS, SPEED_UP_TURN_FACTOR,
    THICK_TICKS, THICK_TRAIL_RADIUS, TRAIL_RADIUS, WRAP_TICKS,
};
use super::curve_input::CurveInput;
use super::round::CurveFeverBoard;
use super::trails::LocalTrailStore;
use super::{CurveFeverSystems, PHASE};
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::network::{Simulated, is_host};
use smocka_shared::players::{Player, local_peer_id};

/// Distance threshold above which [`CurveState`] interpolation snaps instead of lerping across the
/// arena (for Wall Wrap teleports and between-round respawns).
pub const SNAP_DISTANCE: f32 = 40.0;

/// Who drives this curve. Set once at spawn so it survives if its player leaves.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CurveHead {
    pub owner: PeerId,
    pub name: String,
    /// Index into [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
}

/// Host-authoritative alive flag for a curve, replicated to every peer (never predicted: only the
/// host decides wall and trail crashes).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurveAlive(pub bool);

/// Replicated, predicted kinematics and deterministic gap state of a curve.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CurveState {
    /// Centre of the curve head, in world units.
    pub position: Vec2,
    /// Heading in radians anticlockwise from facing right (`+x`), in `-π..π`.
    pub heading: f32,
    /// Remaining seconds of launch grace during which no trail is drawn.
    pub grace_remaining: f32,
    /// Seconds until the next random trail gap begins.
    pub gap_countdown: f32,
    /// Remaining seconds of an active random trail gap (`0.0` when drawing normally).
    pub gap_remaining: f32,
    /// Tiny deterministic xorshift32 state for gap intervals so host and predicted client stay
    /// locked in step across rollbacks.
    pub rng_state: u32,
    /// Total path distance traveled this round, in world units (used for self-collision neck skip).
    pub distance: f32,
}

impl CurveState {
    /// A fresh curve positioned at `(position, heading)` with a deterministic gap seed.
    pub fn spawned(position: Vec2, heading: f32, seed: u32) -> Self {
        let mut rng = if seed == 0 { 0x9E37_79B9 } else { seed };
        let gap_countdown = next_gap_interval(&mut rng);
        Self {
            position,
            heading: wrap_angle(heading),
            grace_remaining: SPAWN_GRACE_SECONDS,
            gap_countdown,
            gap_remaining: 0.0,
            rng_state: rng,
            distance: 0.0,
        }
    }

    /// Whether this curve is currently laying solid trail (ignoring Ghost power-up).
    pub fn is_drawing(self) -> bool {
        self.grace_remaining <= 0.0 && self.gap_remaining <= 0.0
    }
}

impl Ease for CurveState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        let snap = start.position.distance(end.position) > SNAP_DISTANCE;
        FunctionCurve::new(Interval::UNIT, move |t| {
            if snap {
                return if t < 0.5 { start } else { end };
            }
            CurveState {
                position: if start.position == end.position {
                    start.position
                } else {
                    start.position.lerp(end.position, t)
                },
                heading: lerp_angle(start.heading, end.heading, t),
                grace_remaining: start.grace_remaining.lerp(end.grace_remaining, t),
                gap_countdown: start.gap_countdown.lerp(end.gap_countdown, t),
                gap_remaining: start.gap_remaining.lerp(end.gap_remaining, t),
                rng_state: end.rng_state,
                distance: start.distance.lerp(end.distance, t),
            }
        })
    }
}

/// Replicated timed power-up effects active on a curve, stored as expiry [`Tick`]s (exclusive) so
/// effects replicate once on collection with zero per-tick traffic and evaluate deterministically
/// on both host and predicted clients.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurveEffects {
    pub speed_up_until: Option<Tick>,
    pub slow_down_until: Option<Tick>,
    pub ghost_until: Option<Tick>,
    pub wrap_until: Option<Tick>,
    pub thick_until: Option<Tick>,
    pub invert_until: Option<Tick>,
}

impl CurveEffects {
    /// Clear every active effect (used when starting a fresh round).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether Speed Up is active on `tick`.
    pub fn is_fast(self, tick: Tick) -> bool {
        self.speed_up_until.is_some_and(|until| tick < until)
    }

    /// Whether Slow Down is active on `tick`.
    pub fn is_slow(self, tick: Tick) -> bool {
        self.slow_down_until.is_some_and(|until| tick < until)
    }

    /// Whether Ghost (phase through all trails & leave no trail) is active on `tick`.
    pub fn is_ghost(self, tick: Tick) -> bool {
        self.ghost_until.is_some_and(|until| tick < until)
    }

    /// Whether Wall Wrap is active on `tick`.
    pub fn can_wrap(self, tick: Tick) -> bool {
        self.wrap_until.is_some_and(|until| tick < until)
    }

    /// Whether Thick Trail is active on `tick`.
    pub fn is_thick(self, tick: Tick) -> bool {
        self.thick_until.is_some_and(|until| tick < until)
    }

    /// Whether Invert Controls is active on `tick`.
    pub fn is_inverted(self, tick: Tick) -> bool {
        self.invert_until.is_some_and(|until| tick < until)
    }

    /// Combined speed multiplier on `tick`.
    pub fn speed_multiplier(self, tick: Tick) -> f32 {
        let mut factor = 1.0;
        if self.is_fast(tick) {
            factor *= SPEED_UP_FACTOR;
        }
        if self.is_slow(tick) {
            factor *= SLOW_DOWN_FACTOR;
        }
        factor
    }

    /// Combined turning-rate multiplier on `tick`.
    pub fn turn_multiplier(self, tick: Tick) -> f32 {
        if self.is_fast(tick) && !self.is_slow(tick) {
            SPEED_UP_TURN_FACTOR
        } else {
            1.0
        }
    }

    /// Trail radius laid by this curve on `tick`.
    pub fn trail_radius(self, tick: Tick) -> f32 {
        if self.is_thick(tick) {
            THICK_TRAIL_RADIUS
        } else {
            TRAIL_RADIUS
        }
    }

    /// Grant Speed Up starting on `tick`.
    pub fn grant_speed_up(&mut self, tick: Tick) {
        self.speed_up_until = Some(tick + SPEED_UP_TICKS as i32);
    }

    /// Grant Slow Down starting on `tick`.
    pub fn grant_slow_down(&mut self, tick: Tick) {
        self.slow_down_until = Some(tick + SLOW_DOWN_TICKS as i32);
    }

    /// Grant Ghost starting on `tick`.
    pub fn grant_ghost(&mut self, tick: Tick) {
        self.ghost_until = Some(tick + GHOST_TICKS as i32);
    }

    /// Grant Wall Wrap starting on `tick`.
    pub fn grant_wrap(&mut self, tick: Tick) {
        self.wrap_until = Some(tick + WRAP_TICKS as i32);
    }

    /// Grant Thick Trail starting on `tick`.
    pub fn grant_thick(&mut self, tick: Tick) {
        self.thick_until = Some(tick + THICK_TICKS as i32);
    }

    /// Grant Invert Controls starting on `tick`.
    pub fn grant_invert(&mut self, tick: Tick) {
        self.invert_until = Some(tick + INVERT_TICKS as i32);
    }
}

/// Host-only per-tick snapshot of where each alive curve was right before [`step_curve`] moved
/// it, and whether it wrapped across an arena wall on this tick.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CurveStep {
    pub prev_position: Vec2,
    pub wrapped: bool,
    pub stepped: bool,
}

/// Local only: triggered once on every peer when a curve crashes mid-round, so visuals and sounds
/// can react with a burst and crash SFX.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct CurveCrashed {
    pub position: Vec2,
    pub color: u8,
}

/// Local-only tracker on joiners so we trigger [`CurveCrashed`] exactly once when a curve's
/// replicated [`CurveAlive`] transitions from `true` to `false`.
#[derive(Component, Clone, Copy, Debug)]
struct ObservedAlive(bool);

/// Registers Curve Fever's curve components, spawns curves at round start, and advances them each
/// fixed tick.
pub struct CurvePlugin;

impl Plugin for CurvePlugin {
    fn build(&self, app: &mut App) {
        app.component::<CurveHead>().replicate();
        app.component::<CurveState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<CurveAlive>().replicate();
        app.component::<CurveEffects>().replicate();

        app.add_systems(OnEnter(PHASE), spawn_curves.run_if(is_host));
        app.add_systems(
            FixedUpdate,
            step_curves
                .in_set(CurveFeverSystems::Move)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            detect_client_crashes.run_if(in_state(PHASE).and_then(not(is_host))),
        );
    }
}

type UntrackedCurve = (With<CurveHead>, Without<ObservedAlive>);

fn detect_client_crashes(
    timeline: Option<Res<LocalTimeline>>,
    local_trails: Option<Res<LocalTrailStore>>,
    mut tracked: Query<(
        &CurveHead,
        &CurveState,
        &CurveAlive,
        &mut ObservedAlive,
        Has<Predicted>,
    )>,
    untracked: Query<(Entity, &CurveAlive), UntrackedCurve>,
    mut commands: Commands,
) {
    for (entity, alive) in &untracked {
        commands.entity(entity).insert(ObservedAlive(alive.0));
    }
    let tick = timeline.map_or(0, |t| t.tick().0);
    let (trail_round, trail_count) = local_trails
        .as_deref()
        .map_or((0, 0), |t| (t.round, t.segments.len()));
    for (head, state, alive, mut observed, predicted) in &mut tracked {
        if observed.0 && !alive.0 {
            info!(
                "Client saw {} ({:?}) crash in Curve Fever (predicted={predicted}, tick={tick}, local_pos=({:.1},{:.1}), local_dist={:.1}, local_trails=R{trail_round}:{trail_count})",
                head.name, head.owner, state.position.x, state.position.y, state.distance,
            );
            commands.trigger(CurveCrashed {
                position: state.position,
                color: head.color,
            });
        }
        observed.0 = alive.0;
    }
}

/// Safe, well-spaced starting `(position, heading)` for `slot` out of `total` on round `round`
/// inside `arena`. Curves spawn on an ellipse inset cleanly from the arena walls and face
/// generally inward (with a gentle round-dependent swirl so every round plays differently and
/// nobody launches into a wall).
pub fn spawn_pose(slot: usize, total: usize, round: u32, arena: CurveArena) -> (Vec2, f32) {
    let count = total.max(1);
    let center = arena.center();
    let rx = (arena.width() * 0.5 - SPAWN_WALL_MARGIN - 30.0).max(40.0);
    let ry = (arena.height() * 0.5 - SPAWN_WALL_MARGIN - 12.0).max(32.0);
    // Rotate the ring each round so players get fresh angles and neighbours.
    let round_angle = (round.saturating_sub(1) as f32) * 0.85;
    let angle = round_angle + TAU * (slot as f32) / (count as f32);
    let position = Vec2::new(center.x + angle.cos() * rx, center.y + angle.sin() * ry);
    let inward = (center - position).to_angle();
    // Slight deterministic offset (±0.36 rad) so curves don't all collide head-on at the exact centre.
    let swirl = if slot.is_multiple_of(2) { 0.36 } else { -0.36 };
    let heading = wrap_angle(inward + swirl);
    (position, heading)
}

/// Deterministic gap seed for player slot `slot` on `round`.
pub fn curve_seed(slot: usize, round: u32) -> u32 {
    let raw = ((round.wrapping_mul(2654435761)) ^ ((slot as u32 + 1).wrapping_mul(2246822519)))
        .wrapping_add(0x1234_5678);
    if raw == 0 { 0xA5A5_5A5A } else { raw }
}

/// Spawn a replicated curve for `player` at `(position, heading)`. The owning client predicts it;
/// every other remote peer interpolates it.
pub fn spawn_curve_for(
    commands: &mut Commands,
    player: &Player,
    link: &ControlledBy,
    host: Option<PeerId>,
    position: Vec2,
    heading: f32,
    seed: u32,
) {
    let owner = player.id;
    commands.spawn((
        CurveHead {
            owner,
            name: player.name.clone(),
            color: player.color,
        },
        CurveState::spawned(position, heading, seed),
        CurveAlive(true),
        CurveEffects::default(),
        CurveStep {
            prev_position: position,
            wrapped: false,
            stepped: false,
        },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
        PredictionTarget::to_clients(NetworkTarget::Single(owner)),
        InterpolationTarget::to_clients(NetworkTarget::from_exclude(
            [Some(owner), host].into_iter().flatten(),
        )),
        ControlledBy {
            owner: link.owner,
            lifetime: Lifetime::default(),
        },
    ));
}

fn spawn_curves(
    mut commands: Commands,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
) {
    let host_id = local_peer_id(&host);
    let active: Vec<(&Player, &ControlledBy)> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    let total = active.len();

    debug!(
        "Spawning {total} Curve Fever heads: {:?}",
        active
            .iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>()
    );

    let arena = CurveArena::for_players(total);
    for (slot, (player, link)) in active.into_iter().enumerate() {
        let (position, heading) = spawn_pose(slot, total, 1, arena);
        let seed = curve_seed(slot, 1);
        spawn_curve_for(
            &mut commands,
            player,
            link,
            host_id,
            position,
            heading,
            seed,
        );
    }
}

type SimulatedCurve<'w> = (
    &'w mut CurveState,
    &'w CurveAlive,
    &'w CurveEffects,
    Option<&'w mut CurveStep>,
    Option<&'w ActionState<CurveInput>>,
);

fn step_curves(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    start: Option<Single<&StartTick>>,
    board: Option<Single<&CurveFeverBoard>>,
    mut curves: Query<SimulatedCurve, (With<CurveHead>, Simulated)>,
) {
    let Some(start) = start else {
        return;
    };
    let tick = timeline.tick();
    let paused = board.as_ref().is_some_and(|b| b.round_note.is_some());
    let may_move = start.has_started(tick) && !paused;
    let speed_scale = board.as_ref().map_or(1.0, |b| b.speed_scale);
    let arena = board.map_or_else(CurveArena::default, |b| b.arena());
    let dt = time.delta_secs();

    for (mut state, alive, effects, step, input) in &mut curves {
        if !may_move || !alive.0 {
            if let Some(mut step) = step {
                step.prev_position = state.position;
                step.wrapped = false;
                step.stepped = false;
            }
            continue;
        }
        let prev = state.position;
        let input = input.map_or(CurveInput::default(), |i| i.0);
        let (next, wrapped) = step_curve(*state, input, *effects, speed_scale, arena, tick, dt);
        state.set_if_neq(next);
        if let Some(mut step) = step {
            step.prev_position = prev;
            step.wrapped = wrapped;
            step.stepped = true;
        }
    }
}

/// Advance one curve by `dt` seconds with `input`, `effects`, `speed_scale`, and `arena`. Returns
/// the next [`CurveState`] and whether the curve wrapped across an arena wall this tick.
pub fn step_curve(
    mut state: CurveState,
    input: CurveInput,
    effects: CurveEffects,
    speed_scale: f32,
    arena: CurveArena,
    tick: Tick,
    dt: f32,
) -> (CurveState, bool) {
    let raw_steer = input.steer.as_f32();
    let steer = if effects.is_inverted(tick) {
        -raw_steer
    } else {
        raw_steer
    };

    let speed = BASE_SPEED * speed_scale * effects.speed_multiplier(tick);
    let turn_rate = BASE_TURN_RATE * speed_scale.sqrt() * effects.turn_multiplier(tick);
    state.heading = wrap_angle(state.heading + steer * turn_rate * dt);

    let step_dist = speed * dt;
    let delta = Vec2::from_angle(state.heading) * step_dist;
    state.position += delta;
    state.distance += step_dist;

    let mut wrapped = false;
    if effects.can_wrap(tick) {
        let min_x = arena.left + HEAD_RADIUS;
        let max_x = arena.right - HEAD_RADIUS;
        let min_y = arena.bottom + HEAD_RADIUS;
        let max_y = arena.top - HEAD_RADIUS;
        const WRAP_EPS: f32 = 0.05;
        if state.position.x <= min_x {
            let overshoot = (min_x - state.position.x)
                .max(WRAP_EPS)
                .min(arena.width() * 0.5);
            state.position.x = max_x - overshoot;
            wrapped = true;
        } else if state.position.x >= max_x {
            let overshoot = (state.position.x - max_x)
                .max(WRAP_EPS)
                .min(arena.width() * 0.5);
            state.position.x = min_x + overshoot;
            wrapped = true;
        }
        if state.position.y <= min_y {
            let overshoot = (min_y - state.position.y)
                .max(WRAP_EPS)
                .min(arena.height() * 0.5);
            state.position.y = max_y - overshoot;
            wrapped = true;
        } else if state.position.y >= max_y {
            let overshoot = (state.position.y - max_y)
                .max(WRAP_EPS)
                .min(arena.height() * 0.5);
            state.position.y = min_y + overshoot;
            wrapped = true;
        }
    }

    // Advance launch grace and random trail gap timers.
    if state.grace_remaining > 0.0 {
        state.grace_remaining = (state.grace_remaining - dt).max(0.0);
    } else if state.gap_remaining > 0.0 {
        state.gap_remaining = (state.gap_remaining - dt).max(0.0);
    } else {
        state.gap_countdown -= dt;
        if state.gap_countdown <= 0.0 {
            state.gap_remaining = GAP_DURATION_SECONDS;
            state.gap_countdown = next_gap_interval(&mut state.rng_state);
        }
    }

    (state, wrapped)
}

/// Whether `position` hits any outer wall of `arena`.
pub fn hits_wall(position: Vec2, arena: CurveArena) -> bool {
    position.x - HEAD_RADIUS <= arena.left
        || position.x + HEAD_RADIUS >= arena.right
        || position.y - HEAD_RADIUS <= arena.bottom
        || position.y + HEAD_RADIUS >= arena.top
}

/// Deterministic xorshift32 step returning a float in `[0.0, 1.0)`.
pub fn xorshift32_unit(state: &mut u32) -> f32 {
    let mut x = if *state == 0 { 0x9E37_79B9 } else { *state };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

fn next_gap_interval(rng: &mut u32) -> f32 {
    let t = xorshift32_unit(rng);
    GAP_INTERVAL_MIN + (GAP_INTERVAL_MAX - GAP_INTERVAL_MIN) * t
}

/// Wrap `angle` into `-π..π`.
pub fn wrap_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Interpolate from `start` to `end` the short way round.
pub fn lerp_angle(start: f32, end: f32, t: f32) -> f32 {
    let delta = wrap_angle(end - start);
    wrap_angle(start + delta * t)
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;
    use lightyear::prelude::Tick;

    use super::{CurveEffects, CurveState, hits_wall, spawn_pose, step_curve};
    use crate::config::{
        BASE_SPEED, CurveArena, GAP_DURATION_SECONDS, GAP_INTERVAL_MAX, HEAD_RADIUS,
        SPAWN_GRACE_SECONDS, SPAWN_WALL_MARGIN,
    };
    use crate::curve_input::CurveInput;

    #[test]
    fn spawns_are_safely_inside_the_arena_for_up_to_eight_players() {
        for total in 2..=8 {
            let arena = CurveArena::for_players(total);
            for round in 1..=3 {
                for slot in 0..total {
                    let (pos, _) = spawn_pose(slot, total, round, arena);
                    assert!(pos.x >= arena.left + SPAWN_WALL_MARGIN - 1.0);
                    assert!(pos.x <= arena.right - SPAWN_WALL_MARGIN + 1.0);
                    assert!(pos.y >= arena.bottom + SPAWN_WALL_MARGIN - 1.0);
                    assert!(pos.y <= arena.top - SPAWN_WALL_MARGIN + 1.0);
                    assert!(!hits_wall(pos, arena));
                }
            }
        }
    }

    #[test]
    fn steering_turns_and_invert_reverses_direction() {
        let arena = CurveArena::default();
        let state = CurveState::spawned(Vec2::ZERO, 0.0, 42);
        let left = CurveInput {
            steer: smocka_shared::controls::AnalogAxis::FULL,
        };
        let (normal, _) = step_curve(
            state,
            left,
            CurveEffects::default(),
            1.0,
            arena,
            Tick(10),
            0.1,
        );
        assert!(normal.heading > 0.0);
        assert!(normal.position.x > 0.0);

        let half = CurveInput {
            steer: smocka_shared::controls::AnalogAxis::from_f32(0.5),
        };
        let (gentle, _) = step_curve(
            state,
            half,
            CurveEffects::default(),
            1.0,
            arena,
            Tick(10),
            0.1,
        );
        assert!(gentle.heading > 0.0 && (gentle.heading - normal.heading * 0.5).abs() < 1e-2);

        let mut inverted = CurveEffects::default();
        inverted.grant_invert(Tick(10));
        let (flipped, _) = step_curve(state, left, inverted, 1.0, arena, Tick(10), 0.1);
        assert!(flipped.heading < 0.0);
    }

    #[test]
    fn wall_wrap_teleports_to_opposite_side_without_hitting_wall() {
        for players in [2, 5, 8] {
            let arena = CurveArena::for_players(players);
            let mut effects = CurveEffects::default();
            effects.grant_wrap(Tick(10));
            let edge = CurveState::spawned(Vec2::new(arena.right - HEAD_RADIUS - 0.5, 0.0), 0.0, 7);
            let (next, wrapped) = step_curve(
                edge,
                CurveInput::default(),
                effects,
                1.0,
                arena,
                Tick(10),
                0.1,
            );
            assert!(wrapped);
            assert!(next.position.x < arena.left + 30.0);
            assert!(!hits_wall(next.position, arena));
        }
    }

    #[test]
    fn wall_wrap_on_exact_boundary_wraps_strictly_inside_arena() {
        let arena = CurveArena::default();
        let mut effects = CurveEffects::default();
        effects.grant_wrap(Tick(10));
        // Travelling straight up along the exact right wall boundary: x == arena.right - HEAD_RADIUS.
        let on_edge = CurveState::spawned(
            Vec2::new(arena.right - HEAD_RADIUS, 0.0),
            std::f32::consts::FRAC_PI_2,
            7,
        );
        let (next, wrapped) = step_curve(
            on_edge,
            CurveInput::default(),
            effects,
            1.0,
            arena,
            Tick(10),
            1.0 / 128.0,
        );
        assert!(wrapped);
        assert!(!hits_wall(next.position, arena));
    }

    #[test]
    fn grace_ends_then_curve_draws_and_opens_a_gap() {
        let arena = CurveArena::default();
        let mut state = CurveState::spawned(Vec2::ZERO, 0.0, 123);
        assert!(!state.is_drawing());
        let dt = 1.0 / 64.0;
        let grace_steps = (SPAWN_GRACE_SECONDS / dt).ceil() as usize + 2;
        for i in 0..grace_steps {
            (state, _) = step_curve(
                state,
                CurveInput::default(),
                CurveEffects::default(),
                1.0,
                arena,
                Tick(i as u32),
                dt,
            );
        }
        assert!(state.is_drawing());

        // Advance up to GAP_INTERVAL_MAX + margin and confirm we hit a gap and resume drawing.
        let mut saw_gap = false;
        let mut resumed_after_gap = false;
        let max_steps = ((GAP_INTERVAL_MAX + GAP_DURATION_SECONDS + 0.5) / dt) as usize;
        for i in 0..max_steps {
            (state, _) = step_curve(
                state,
                CurveInput::default(),
                CurveEffects::default(),
                1.0,
                arena,
                Tick(100 + i as u32),
                dt,
            );
            if !state.is_drawing() {
                saw_gap = true;
            } else if saw_gap {
                resumed_after_gap = true;
                break;
            }
        }
        assert!(saw_gap, "curve should open a random gap");
        assert!(resumed_after_gap, "curve should resume drawing after gap");
        assert!(state.distance > BASE_SPEED * 0.5);
    }
}
