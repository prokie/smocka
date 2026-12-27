//! Tuning constants and setting helpers for Adventure Minigolf.

use std::time::Duration;

/// Maximum players seated simultaneously on the course.
pub const MAX_PLAYERS: usize = 8;

/// Total handcrafted holes available in the course.
pub const MAX_HOLES: u8 = 9;
/// Default holes played in a match.
pub const DEFAULT_HOLES: u8 = 3;

/// Labels for [`super::COLLISIONS_SETTING`].
pub const BUMPS_LABELS: [&str; 2] = ["Off", "On"];

/// Labels for [`super::TIME_LIMIT_SETTING`].
pub const TIME_LIMIT_LABELS: [&str; 3] = ["30 s", "60 s", "90 s"];
const TIME_LIMIT_SECS: [u64; 3] = [30, 60, 90];

/// Convert [`super::TIME_LIMIT_SETTING`] to a per-hole duration.
pub fn hole_time_limit(setting: u32) -> Duration {
    let idx = (setting as usize).min(TIME_LIMIT_SECS.len() - 1);
    Duration::from_secs(TIME_LIMIT_SECS[idx])
}

/// Radius of a golf ball in metres (slightly oversized for clear arcade readability).
pub const BALL_RADIUS: f32 = 0.085;
/// Radius of the sunken cup opening in metres.
pub const CUP_RADIUS: f32 = 0.19;
/// Maximum horizontal speed (m/s) at which a ball drops cleanly into the cup rather than lipping out.
pub const CUP_CAPTURE_SPEED: f32 = 2.6;

/// Downward gravity acceleration in m/s².
pub const GRAVITY: f32 = 14.5;
/// Number of physics substeps per 128 Hz fixed tick (512 Hz effective collision step).
pub const PHYSICS_SUBSTEPS: usize = 4;

/// Minimum launch speed (m/s) for a tiny tap putt.
pub const MIN_PUTT_SPEED: f32 = 0.9;
/// Maximum launch speed (m/s) for a 100% power drive.
pub const MAX_PUTT_SPEED: f32 = 13.5;
/// Hard speed cap (m/s) after boost pads or bumper kicks.
pub const MAX_BALL_SPEED: f32 = 18.0;

/// Power meter sweep speed (charge units per second; 0 → 1 in ~1.09 s, then bounces back).
pub const CHARGE_RATE: f32 = 0.92;
/// Minimum charge required to count as a stroke on release (avoids accidental micro-taps).
pub const MIN_CHARGE: f32 = 0.04;

/// Surface viscous drag (1/s) and linear rolling resistance (m/s²).
pub const TURF_DRAG: f32 = 0.42;
pub const TURF_ROLL_DECEL: f32 = 0.55;

pub const GREEN_DRAG: f32 = 0.34;
pub const GREEN_ROLL_DECEL: f32 = 0.44;

pub const WOOD_DRAG: f32 = 0.28;
pub const WOOD_ROLL_DECEL: f32 = 0.36;

pub const SAND_DRAG: f32 = 3.8;
pub const SAND_ROLL_DECEL: f32 = 4.6;

/// Restitution (bounciness) against walls, floors, and other balls.
pub const WALL_RESTITUTION: f32 = 0.78;
pub const FLOOR_RESTITUTION: f32 = 0.42;
pub const BALL_RESTITUTION: f32 = 0.88;

/// Speed below which a grounded ball on gentle terrain begins settling to rest.
pub const SETTLE_SPEED: f32 = 0.09;
/// How long a ball must stay below [`SETTLE_SPEED`] before transitioning back to `Aiming`.
pub const SETTLE_DELAY: f32 = 0.18;

/// Pause (seconds) after splashing into water or falling out of bounds before resetting to `last_safe_pos`.
pub const OOB_RESET_DELAY: f32 = 0.65;

/// Maximum strokes allowed on a single hole before automatically finishing it.
pub const MAX_STROKES_PER_HOLE: u8 = 10;

/// Pause between holes to display the hole summary and standings.
pub const HOLE_PAUSE: Duration = Duration::from_secs(3);
/// Short countdown before starting holes 2..N.
pub const HOLE_COUNTDOWN: Duration = Duration::from_secs(1);
/// Grace countdown started once the first player sinks the ball on a hole.
pub const FINISH_GRACE: Duration = Duration::from_secs(15);

/// Mouse horizontal/vertical orbit sensitivity (radians per logical pixel).
pub const MOUSE_SENSITIVITY: f32 = 0.0032;
/// Gamepad right-stick orbit speed (radians per second at full deflection).
pub const STICK_LOOK_SPEED: f32 = 2.4;
/// Deadzone for gamepad right-stick camera orbit.
pub const STICK_LOOK_DEADZONE: f32 = 0.15;
/// Keyboard / left-stick aim rotation speed (radians per second).
pub const KEY_AIM_SPEED: f32 = 1.75;
/// Keyboard / left-stick camera pitch tilt speed (radians per second).
pub const KEY_PITCH_SPEED: f32 = 1.2;

/// Default camera elevation pitch (radians, negative looks downward from behind the ball).
pub const DEFAULT_PITCH: f32 = -0.44;
/// Steepest downward look pitch (radians).
pub const MIN_PITCH: f32 = -1.28;
/// Lowest green-reading look pitch (radians).
pub const MAX_PITCH: f32 = -0.14;
/// Camera elevation pitch in Course Overview mode.
pub const OVERVIEW_PITCH: f32 = -1.02;
