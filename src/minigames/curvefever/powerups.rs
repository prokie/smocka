//! Floor power-ups: Speed Up, Slow Down, Ghost, Wall Wrap, Thick Trail (rivals), Swap Controls
//! (rivals), and Clear Trails (arena-wide).
//!
//! The host spawns power-ups at safe interior spots, collects them when an alive curve head
//! touches one, applies the effect (to the collector, every rival, or the whole trail map), and
//! notifies clients via [`CurveOutbox`] so visuals and audio react
//! with a burst and callout.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::config::{
    CurveArena, HEAD_RADIUS, POWERUP_FIRST_DELAY_CHAOS, POWERUP_FIRST_DELAY_NORMAL,
    POWERUP_HEAD_CLEARANCE, POWERUP_INTERVAL_CHAOS, POWERUP_INTERVAL_NORMAL, POWERUP_MAX_CHAOS,
    POWERUP_MAX_NORMAL, POWERUP_RADIUS, POWERUP_SEPARATION, POWERUP_WALL_MARGIN,
};
use super::curve::{CurveAlive, CurveEffects, CurveHead, CurveState};
use super::round::{CurveFeverBoard, CurveFeverRules};
use super::trails::{CurveOutbox, LocalTrailStore, TrailMap};
use super::{CurveFeverSystems, PHASE, POWERUPS_SETTING};
use crate::minigames::countdown::StartTick;
use crate::minigames::settings::MinigameSettings;
use crate::network::is_host;
use crate::party::PartyStats;
use crate::shuffle_bag::ShuffleBag;

/// Host's lobby choice for how often power-ups appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerupMode {
    Off,
    Normal,
    Chaos,
}

impl PowerupMode {
    pub fn from_setting(value: u32) -> Self {
        match value {
            0 => Self::Off,
            2 => Self::Chaos,
            _ => Self::Normal,
        }
    }

    pub fn first_delay(self) -> Option<Duration> {
        match self {
            Self::Off => None,
            Self::Normal => Some(POWERUP_FIRST_DELAY_NORMAL),
            Self::Chaos => Some(POWERUP_FIRST_DELAY_CHAOS),
        }
    }

    pub fn interval(self) -> Option<Duration> {
        match self {
            Self::Off => None,
            Self::Normal => Some(POWERUP_INTERVAL_NORMAL),
            Self::Chaos => Some(POWERUP_INTERVAL_CHAOS),
        }
    }

    pub fn max_on_floor(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Normal => POWERUP_MAX_NORMAL,
            Self::Chaos => POWERUP_MAX_CHAOS,
        }
    }
}

/// Which power-up a floor [`Powerup`] grants when collected.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerupKind {
    /// Collector moves faster for a short burst.
    SpeedUp,
    /// Collector slows down for tighter, easier weaving.
    SlowDown,
    /// Collector phases through all trails and leaves no trail.
    Ghost,
    /// Collector passes through arena walls and wraps to the opposite edge.
    WallWrap,
    /// Every rival leaves a double-width trail.
    ThickRivals,
    /// Every rival's Left and Right controls are swapped.
    InvertRivals,
    /// Instantly erases all trails currently on the arena.
    ClearTrails,
}

impl PowerupKind {
    /// Every power-up kind, for random selection.
    pub const ALL: [Self; 7] = [
        Self::SpeedUp,
        Self::SlowDown,
        Self::Ghost,
        Self::WallWrap,
        Self::ThickRivals,
        Self::InvertRivals,
        Self::ClearTrails,
    ];

    /// Short uppercase callout shown briefly above the pickup spot.
    pub const fn callout(self) -> &'static str {
        match self {
            Self::SpeedUp => "SPEED!",
            Self::SlowDown => "SLOW!",
            Self::Ghost => "GHOST!",
            Self::WallWrap => "WALL WRAP!",
            Self::ThickRivals => "THICK!",
            Self::InvertRivals => "FLIPPED!",
            Self::ClearTrails => "CLEAR!",
        }
    }

    /// Whether this power-up targets rivals (`true`), self/arena (`false`), for badge colour tint.
    pub const fn affects_rivals(self) -> bool {
        matches!(self, Self::ThickRivals | Self::InvertRivals)
    }

    /// Whether this power-up affects the entire arena.
    pub const fn is_global(self) -> bool {
        matches!(self, Self::ClearTrails)
    }
}

/// A power-up orb waiting on the arena floor. Spawned and collected by the host, replicated to
/// every peer.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Powerup {
    pub kind: PowerupKind,
    pub position: Vec2,
}

/// Local only: triggered on every peer when a power-up is collected, so visuals and sounds can
/// show a floating callout and play the chime/clear sound.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct PowerupPickedUp {
    pub kind: PowerupKind,
    pub position: Vec2,
    pub color: u8,
}

/// Host only: paces power-up spawns during a Curve Fever match.
#[derive(Resource, Debug)]
pub struct PowerupSpawner {
    pub mode: PowerupMode,
    pub timer: Timer,
    pub interval: Duration,
    pub max_on_floor: usize,
    bag: ShuffleBag<PowerupKind>,
}

impl PowerupSpawner {
    /// Reset the spawn timer at the start of a fresh round.
    pub fn reset_for_round(&mut self, first_delay: Duration) {
        self.timer = Timer::new(first_delay, TimerMode::Once);
    }
}

/// Registers [`Powerup`] replication and runs host spawning and collection.
pub struct PowerupsPlugin;

impl Plugin for PowerupsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Powerup>().replicate();

        app.add_systems(OnEnter(PHASE), start_spawner.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<PowerupSpawner>();
        });
        app.add_systems(
            FixedUpdate,
            (tick_powerup_spawner, collect_powerups)
                .chain()
                .in_set(CurveFeverSystems::Powerups)
                .run_if(is_host)
                .run_if(resource_exists::<PowerupSpawner>)
                .run_if(in_state(PHASE)),
        );
    }
}

fn start_spawner(
    rules: Res<CurveFeverRules>,
    settings: Res<MinigameSettings>,
    mut commands: Commands,
) {
    let mode = rules
        .powerup_mode_override
        .unwrap_or_else(|| PowerupMode::from_setting(settings.get(POWERUPS_SETTING)));
    let first_delay = rules
        .powerup_first_delay_override
        .or_else(|| mode.first_delay())
        .unwrap_or(Duration::from_secs(60));
    let interval = rules
        .powerup_interval_override
        .or_else(|| mode.interval())
        .unwrap_or(Duration::from_secs(60));
    commands.insert_resource(PowerupSpawner {
        mode,
        timer: Timer::new(first_delay, TimerMode::Once),
        interval,
        max_on_floor: mode.max_on_floor(),
        bag: ShuffleBag::new(PowerupKind::ALL.to_vec()),
    });
}

fn tick_powerup_spawner(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    round: Option<Single<(&StartTick, &CurveFeverBoard)>>,
    mut spawner: ResMut<PowerupSpawner>,
    existing: Query<&Powerup>,
    heads: Query<(&CurveState, &CurveAlive), With<CurveHead>>,
    mut commands: Commands,
) {
    if spawner.mode == PowerupMode::Off || spawner.max_on_floor == 0 {
        return;
    }
    let Some(round) = round else {
        return;
    };
    let (start, board) = *round;
    if board.round_note.is_some() || !start.has_started(timeline.tick()) {
        return;
    }
    if existing.iter().count() >= spawner.max_on_floor {
        return;
    }
    spawner.timer.tick(time.delta());
    if !spawner.timer.is_finished() {
        return;
    }

    let head_positions: Vec<Vec2> = heads
        .iter()
        .filter(|(_, alive)| alive.0)
        .map(|(state, _)| state.position)
        .collect();
    let existing_positions: Vec<Vec2> = existing.iter().map(|p| p.position).collect();

    let mut rng = rand::rng();
    let Some(position) = pick_spawn_position(
        board.arena(),
        &head_positions,
        &existing_positions,
        &mut rng,
    ) else {
        return;
    };
    let Some(kind) = spawner.bag.draw(&mut rng) else {
        return;
    };
    spawner.timer = Timer::new(spawner.interval, TimerMode::Once);

    debug!("Spawned Curve Fever {kind:?} power-up at {position}");
    commands.spawn((
        Powerup { kind, position },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

fn pick_spawn_position(
    arena: CurveArena,
    heads: &[Vec2],
    existing: &[Vec2],
    rng: &mut impl rand::Rng,
) -> Option<Vec2> {
    let min_x = arena.left + POWERUP_WALL_MARGIN;
    let max_x = arena.right - POWERUP_WALL_MARGIN;
    let min_y = arena.bottom + POWERUP_WALL_MARGIN;
    let max_y = arena.top - POWERUP_WALL_MARGIN;
    let head_sq = POWERUP_HEAD_CLEARANCE * POWERUP_HEAD_CLEARANCE;
    let sep_sq = POWERUP_SEPARATION * POWERUP_SEPARATION;

    for _ in 0..24 {
        let candidate = Vec2::new(
            rng.random_range(min_x..max_x),
            rng.random_range(min_y..max_y),
        );
        if heads
            .iter()
            .any(|p| p.distance_squared(candidate) < head_sq)
        {
            continue;
        }
        if existing
            .iter()
            .any(|p| p.distance_squared(candidate) < sep_sq)
        {
            continue;
        }
        return Some(candidate);
    }
    Some(Vec2::new(
        rng.random_range(min_x..max_x),
        rng.random_range(min_y..max_y),
    ))
}

#[allow(clippy::too_many_arguments)]
fn collect_powerups(
    timeline: Res<LocalTimeline>,
    board: Option<Single<&CurveFeverBoard>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut trail_map: ResMut<TrailMap>,
    mut local_trails: ResMut<LocalTrailStore>,
    mut outbox: ResMut<CurveOutbox>,
    pickups: Query<(Entity, &Powerup)>,
    mut curves: Query<(
        Entity,
        &CurveHead,
        &CurveState,
        &CurveAlive,
        &mut CurveEffects,
    )>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    if board.round_note.is_some() {
        return;
    }
    let tick = timeline.tick();
    let reach = HEAD_RADIUS + POWERUP_RADIUS;
    let reach_sq = reach * reach;

    for (pickup_entity, pickup) in &pickups {
        let collector = curves
            .iter()
            .filter_map(|(entity, head, state, alive, _)| {
                if !alive.0 {
                    return None;
                }
                let dist_sq = state.position.distance_squared(pickup.position);
                (dist_sq <= reach_sq).then_some((entity, dist_sq, head.owner, head.color))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.cmp(&b.2)));

        let Some((collector_entity, _, collector_owner, collector_color)) = collector else {
            continue;
        };

        let mut collector_name = String::new();
        for (entity, head, _, alive, mut effects) in &mut curves {
            if entity == collector_entity {
                collector_name.clone_from(&head.name);
                apply_self_powerup(pickup.kind, &mut effects, tick);
            } else if alive.0 {
                apply_rival_powerup(pickup.kind, &mut effects, tick);
            }
        }

        if pickup.kind == PowerupKind::ClearTrails {
            trail_map.clear();
            local_trails.clear(board.round);
            outbox.clear_trails(board.round);
        }

        if let Some(stats) = party_stats.as_deref_mut() {
            stats.record_pickup(collector_owner);
        }
        outbox.powerup_collected(pickup.kind, pickup.position, collector_color);
        commands.trigger(PowerupPickedUp {
            kind: pickup.kind,
            position: pickup.position,
            color: collector_color,
        });
        debug!(
            "{collector_name} ({collector_owner:?}) picked up Curve Fever {:?}",
            pickup.kind
        );
        commands.entity(pickup_entity).despawn();
    }
}

/// Apply a self-targeted power-up to the collector's [`CurveEffects`].
pub fn apply_self_powerup(kind: PowerupKind, effects: &mut CurveEffects, tick: Tick) {
    match kind {
        PowerupKind::SpeedUp => effects.grant_speed_up(tick),
        PowerupKind::SlowDown => effects.grant_slow_down(tick),
        PowerupKind::Ghost => effects.grant_ghost(tick),
        PowerupKind::WallWrap => effects.grant_wrap(tick),
        PowerupKind::ThickRivals | PowerupKind::InvertRivals | PowerupKind::ClearTrails => {}
    }
}

/// Apply a rival-targeted power-up to an opponent's [`CurveEffects`].
pub fn apply_rival_powerup(kind: PowerupKind, effects: &mut CurveEffects, tick: Tick) {
    match kind {
        PowerupKind::ThickRivals => effects.grant_thick(tick),
        PowerupKind::InvertRivals => effects.grant_invert(tick),
        PowerupKind::SpeedUp
        | PowerupKind::SlowDown
        | PowerupKind::Ghost
        | PowerupKind::WallWrap
        | PowerupKind::ClearTrails => {}
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::Tick;

    use super::{PowerupKind, apply_rival_powerup, apply_self_powerup};
    use crate::minigames::curvefever::config::{GHOST_TICKS, INVERT_TICKS, SPEED_UP_TICKS};
    use crate::minigames::curvefever::curve::CurveEffects;

    #[test]
    fn self_and_rival_powerups_activate_and_expire_on_tick() {
        let mut self_fx = CurveEffects::default();
        let mut rival_fx = CurveEffects::default();
        let start = Tick(50);

        apply_self_powerup(PowerupKind::SpeedUp, &mut self_fx, start);
        assert!(self_fx.is_fast(start));
        assert!(!self_fx.is_fast(start + SPEED_UP_TICKS as i32));

        apply_self_powerup(PowerupKind::Ghost, &mut self_fx, start);
        assert!(self_fx.is_ghost(start));
        assert!(!self_fx.is_ghost(start + GHOST_TICKS as i32));

        apply_rival_powerup(PowerupKind::InvertRivals, &mut rival_fx, start);
        assert!(rival_fx.is_inverted(start));
        assert!(!rival_fx.is_inverted(start + INVERT_TICKS as i32));
        assert!(!self_fx.is_inverted(start));
    }
}
