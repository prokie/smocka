//! Curve Fever's arena, steering, trail, gap, power-up and round constants. Sizes are in world
//! units, speeds in world units per second, and angles in radians.

use std::time::Duration;

use bevy::math::Vec2;

use smocka_shared::config::network::TICK_RATE;

/// Base 2-player left edge of the enclosed playfield, in world units.
pub const ARENA_LEFT: f32 = -320.0;
/// Base 2-player right edge of the enclosed playfield, in world units.
pub const ARENA_RIGHT: f32 = 320.0;
/// Base 2-player bottom edge of the enclosed playfield, in world units.
pub const ARENA_BOTTOM: f32 = -180.0;
/// Base 2-player top edge of the enclosed playfield, leaving a clean top header strip.
pub const ARENA_TOP: f32 = 156.0;

/// 8-player maximum arena bounds, in world units (`980 × 516`).
const MAX_ARENA_HALF_WIDTH: f32 = 490.0;
const MAX_ARENA_BOTTOM: f32 = -274.0;
const MAX_ARENA_TOP: f32 = 242.0;

/// Centre of the base 2-player playfield.
pub const ARENA_CENTER_X: f32 = (ARENA_LEFT + ARENA_RIGHT) * 0.5;
pub const ARENA_CENTER_Y: f32 = (ARENA_BOTTOM + ARENA_TOP) * 0.5;
/// Width of the base 2-player playfield, in world units.
pub const ARENA_WIDTH: f32 = ARENA_RIGHT - ARENA_LEFT;
/// Height of the base 2-player playfield, in world units.
pub const ARENA_HEIGHT: f32 = ARENA_TOP - ARENA_BOTTOM;

/// Arena bounds scaled to the match's player count (`2..=8`), from `640 × 336` for 2 players
/// up to `980 × 516` for 8 players.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveArena {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub top: f32,
    players: u8,
}

impl Default for CurveArena {
    fn default() -> Self {
        Self::for_players(2)
    }
}

impl CurveArena {
    /// Arena dimensions scaled for `players` participants (clamped to `2..=MAX_PLAYERS`).
    pub fn for_players(players: usize) -> Self {
        let clamped = players.clamp(2, MAX_PLAYERS);
        let t = (clamped - 2) as f32 / (MAX_PLAYERS - 2) as f32;
        let half_w = ARENA_RIGHT + (MAX_ARENA_HALF_WIDTH - ARENA_RIGHT) * t;
        let bottom = ARENA_BOTTOM + (MAX_ARENA_BOTTOM - ARENA_BOTTOM) * t;
        let top = ARENA_TOP + (MAX_ARENA_TOP - ARENA_TOP) * t;
        Self {
            left: -half_w,
            right: half_w,
            bottom,
            top,
            players: clamped as u8,
        }
    }

    pub fn width(self) -> f32 {
        self.right - self.left
    }

    pub fn height(self) -> f32 {
        self.top - self.bottom
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(
            (self.left + self.right) * 0.5,
            (self.bottom + self.top) * 0.5,
        )
    }

    /// Number of floor grid squares across and along, keeping cells roughly constant in size.
    pub fn grid(self) -> (u32, u32) {
        let extra = (self.players.saturating_sub(2)) as u32;
        (16 + extra * 8 / 6, 8 + extra * 4 / 6)
    }

    /// Camera zoom factor (`0.63..=1.0`) so smaller arenas fill the screen just as tightly as
    /// the 8-player arena.
    pub fn camera_zoom(self) -> f32 {
        let t = (self.players.saturating_sub(2)) as f32 / (MAX_PLAYERS - 2) as f32;
        0.63 + 0.37 * t
    }
}

/// Radius of each curve's glowing head, in world units.
pub const HEAD_RADIUS: f32 = 2.8;
/// Default half-width (radius) of a solid trail, in world units.
pub const TRAIL_RADIUS: f32 = 2.2;
/// Trail radius while affected by the Thick Trail rival debuff.
pub const THICK_TRAIL_RADIUS: f32 = 4.2;

/// Minimum travel distance between emitted trail segments, keeping network traffic tiny while
/// keeping curves smooth.
pub const TRAIL_SAMPLE_DIST: f32 = 3.2;
/// Extra arc-length margin behind a curve's own head excluded from self-collision so tight turns
/// (including while slowed or thick) never falsely self-kill.
pub const SELF_SAFE_EXTRA_ARC: f32 = 5.0;
/// Spatial hash cell size used by the host's trail collision grid, in world units.
pub const TRAIL_GRID_CELL: f32 = 24.0;

/// Base forward speed at `Normal` speed setting, in world units per second.
pub const BASE_SPEED: f32 = 84.0;
/// Base turning rate at `Normal` speed setting, in radians per second (`R ≈ 26` world units).
pub const BASE_TURN_RATE: f32 = 3.2;

/// Forward speed multiplier while affected by Speed Up.
pub const SPEED_UP_FACTOR: f32 = 1.45;
/// Turning rate multiplier while affected by Speed Up so fast curves stay controllable.
pub const SPEED_UP_TURN_FACTOR: f32 = 1.25;
/// Forward speed multiplier while affected by Slow Down.
pub const SLOW_DOWN_FACTOR: f32 = 0.65;

/// Brief grace window right after launch where no trail is left, giving everyone a clean start.
pub const SPAWN_GRACE_SECONDS: f32 = 0.35;
/// Minimum seconds of solid trail between random gaps.
pub const GAP_INTERVAL_MIN: f32 = 2.1;
/// Maximum seconds of solid trail between random gaps.
pub const GAP_INTERVAL_MAX: f32 = 3.7;
/// Duration of each gap in seconds (roughly 20 world units at normal speed — threadable!).
pub const GAP_DURATION_SECONDS: f32 = 0.24;

/// Distance inset from every wall when placing spawns so nobody starts aimed straight into a wall.
pub const SPAWN_WALL_MARGIN: f32 = 58.0;
/// Minimum distance between any two starting positions, in world units.
pub const SPAWN_MIN_SEPARATION: f32 = 70.0;

/// Visual and collision radius of a floor power-up orb, in world units.
pub const POWERUP_RADIUS: f32 = 9.0;
/// Minimum margin from arena walls when spawning power-ups.
pub const POWERUP_WALL_MARGIN: f32 = 28.0;
/// Minimum distance from any alive curve head when spawning a fresh power-up.
pub const POWERUP_HEAD_CLEARANCE: f32 = 42.0;
/// Minimum distance between two floor power-ups.
pub const POWERUP_SEPARATION: f32 = 48.0;

/// Convert a duration in seconds to fixed ticks at [`TICK_RATE`].
pub const fn secs_to_ticks(seconds: f32) -> u32 {
    (seconds * TICK_RATE as f32) as u32
}

/// Duration of Speed Up in fixed ticks (4.5 s).
pub const SPEED_UP_TICKS: u32 = secs_to_ticks(4.5);
/// Duration of Slow Down in fixed ticks (5.0 s).
pub const SLOW_DOWN_TICKS: u32 = secs_to_ticks(5.0);
/// Duration of Ghost (phase through trails) in fixed ticks (3.5 s).
pub const GHOST_TICKS: u32 = secs_to_ticks(3.5);
/// Duration of Wall Wrap in fixed ticks (7.5 s).
pub const WRAP_TICKS: u32 = secs_to_ticks(7.5);
/// Duration of Thick Trail (rivals) in fixed ticks (5.0 s).
pub const THICK_TICKS: u32 = secs_to_ticks(5.0);
/// Duration of Invert Controls (rivals) in fixed ticks (3.5 s).
pub const INVERT_TICKS: u32 = secs_to_ticks(3.5);

/// Initial delay before the first power-up appears in `Normal` mode.
pub const POWERUP_FIRST_DELAY_NORMAL: Duration = Duration::from_secs(3);
/// Interval between power-up spawns in `Normal` mode.
pub const POWERUP_INTERVAL_NORMAL: Duration = Duration::from_secs(5);
/// Maximum simultaneous power-ups on the floor in `Normal` mode.
pub const POWERUP_MAX_NORMAL: usize = 4;

/// Initial delay before the first power-up appears in `Chaos` mode.
pub const POWERUP_FIRST_DELAY_CHAOS: Duration = Duration::from_millis(1500);
/// Interval between power-up spawns in `Chaos` mode.
pub const POWERUP_INTERVAL_CHAOS: Duration = Duration::from_millis(2400);
/// Maximum simultaneous power-ups on the floor in `Chaos` mode.
pub const POWERUP_MAX_CHAOS: usize = 8;

/// Most players a game of Curve Fever can seat at once.
pub const MAX_PLAYERS: usize = 8;

/// Rounds played in a game of Curve Fever unless the host picks another number in the lobby.
pub const DEFAULT_ROUNDS: u32 = 3;
/// Fewest rounds the host can pick.
pub const MIN_ROUNDS: u32 = 1;
/// Most rounds the host can pick.
pub const MAX_ROUNDS: u32 = 10;
/// Pause after a round ends before clearing trails and starting the next round.
pub const ROUND_PAUSE: Duration = Duration::from_millis(1600);
/// Countdown before subsequent rounds (round 1 uses
/// [`START_COUNTDOWN`](smocka_shared::minigames::countdown::START_COUNTDOWN)).
pub const ROUND_COUNTDOWN: Duration = Duration::from_secs(2);

/// Choices for the host's `Speed` setting.
pub const SPEED_LABELS: &[&str] = &["Slow", "Normal", "Fast"];
/// Default choice index (`Normal`).
pub const SPEED_DEFAULT: u32 = 1;
/// Speed multipliers matching [`SPEED_LABELS`].
pub const SPEED_SCALES: [f32; 3] = [0.78, 1.0, 1.28];

/// Choices for the host's `Power-ups` setting.
pub const POWERUPS_LABELS: &[&str] = &["Off", "Normal", "Chaos"];
/// Default choice index (`Normal`).
pub const POWERUPS_DEFAULT: u32 = 1;

/// Choices for the host's `Round end` setting (`Last alive` ends the round as soon as at most
/// one curve remains; `All crash` lets the last survivor keep playing until they crash too).
pub const ROUND_END_LABELS: &[&str] = &["Last alive", "All crash"];
/// Default choice index (`Last alive`).
pub const ROUND_END_DEFAULT: u32 = 0;

/// Speed scale for the host's `Speed` setting (`0` = Slow, `1` = Normal, `2` = Fast).
pub fn speed_scale(setting: u32) -> f32 {
    SPEED_SCALES
        .get(setting as usize)
        .copied()
        .unwrap_or(SPEED_SCALES[SPEED_DEFAULT as usize])
}

/// Whether a round keeps going with a single survivor until every curve crashes.
pub const fn play_until_all_crash(setting: u32) -> bool {
    setting != 0
}

#[cfg(test)]
mod tests {
    use super::{
        ARENA_BOTTOM, ARENA_LEFT, ARENA_RIGHT, ARENA_TOP, CurveArena, MAX_PLAYERS,
        POWERUP_WALL_MARGIN, POWERUPS_LABELS, ROUND_END_LABELS, SPAWN_WALL_MARGIN, SPEED_LABELS,
        SPEED_SCALES, play_until_all_crash, speed_scale,
    };

    #[test]
    fn arena_scales_monotonically_for_two_to_eight_players() {
        let two = CurveArena::for_players(2);
        assert!((two.left - ARENA_LEFT).abs() < 1e-4);
        assert!((two.right - ARENA_RIGHT).abs() < 1e-4);
        assert!((two.bottom - ARENA_BOTTOM).abs() < 1e-4);
        assert!((two.top - ARENA_TOP).abs() < 1e-4);

        let mut prev = two;
        for players in 2..=MAX_PLAYERS {
            let arena = CurveArena::for_players(players);
            assert!(arena.center().y < 0.0, "{players}p top header space");
            assert!(arena.width() > 4.0 * SPAWN_WALL_MARGIN);
            assert!(arena.height() > 4.0 * SPAWN_WALL_MARGIN);
            assert!(arena.width() > 4.0 * POWERUP_WALL_MARGIN);
            assert!(arena.height() > 4.0 * POWERUP_WALL_MARGIN);
            if players > 2 {
                assert!(arena.width() > prev.width());
                assert!(arena.height() > prev.height());
                assert!(arena.camera_zoom() > prev.camera_zoom());
            }
            prev = arena;
        }
    }

    #[test]
    fn speed_and_powerup_settings_match_their_tables() {
        assert_eq!(SPEED_LABELS.len(), SPEED_SCALES.len());
        assert_eq!(POWERUPS_LABELS.len(), 3);
        assert_eq!(ROUND_END_LABELS.len(), 2);
        assert!(speed_scale(0) < speed_scale(1));
        assert!(speed_scale(1) < speed_scale(2));
        assert!((speed_scale(99) - speed_scale(1)).abs() < 1e-6);
        assert!(!play_until_all_crash(0));
        assert!(play_until_all_crash(1));
    }
}
