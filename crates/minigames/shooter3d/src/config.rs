//! Tunable constants for 3D Shooter (in metres, radians and seconds, Y-up).

use std::time::Duration;

/// Half the playable arena's width along X (metres).
pub const ARENA_HALF_X: f32 = 24.0;
/// Half the playable arena's depth along Z (metres).
pub const ARENA_HALF_Z: f32 = 18.0;
/// Height of the outer perimeter walls (metres).
pub const WALL_HEIGHT: f32 = 5.2;
/// Thickness of the outer perimeter walls and floor slab (metres).
pub const WALL_THICKNESS: f32 = 1.0;

/// Radius of a player's capsule collider (metres).
pub const PLAYER_RADIUS: f32 = 0.4;
/// Total standing height of a player's capsule (metres).
pub const PLAYER_HEIGHT: f32 = 1.8;
/// Cylinder length of a player's capsule (excluding both hemispherical caps, metres).
pub const PLAYER_CAPSULE_LENGTH: f32 = PLAYER_HEIGHT - 2.0 * PLAYER_RADIUS;
/// Eye height above the player's feet, used for the first-person camera (metres).
pub const EYE_HEIGHT: f32 = 1.55;

/// Horizontal walking speed (metres per second).
pub const WALK_SPEED: f32 = 7.5;
/// Horizontal acceleration on the ground (~150 ms to reach [`WALK_SPEED`], metres per second²).
pub const GROUND_ACCELERATION: f32 = WALK_SPEED / 0.15;
/// Horizontal braking deceleration on the ground (~100 ms to stop from [`WALK_SPEED`], metres per
/// second²).
pub const GROUND_BRAKING: f32 = WALK_SPEED / 0.10;
/// Horizontal steering acceleration while airborne (metres per second²).
pub const AIR_ACCELERATION: f32 = 20.0;
/// Upward velocity when jumping from the ground (metres per second).
pub const JUMP_SPEED: f32 = 8.0;
/// Downward acceleration while airborne (metres per second squared).
pub const GRAVITY: f32 = 22.0;
/// Steepest floor/ramp angle a player can stand on and climb (radians).
pub const MAX_SLOPE_ANGLE: f32 = 45.0_f32.to_radians();
/// Distance probed below a player's capsule to check ground contact (metres).
pub const GROUND_PROBE_DISTANCE: f32 = 0.08;
/// Maximum step-down snap distance when walking down a ramp while grounded (metres).
pub const RAMP_SNAP_DISTANCE: f32 = 0.20;

/// Maximum upward or downward look pitch (radians), short of straight vertical to avoid flipping.
pub const MAX_PITCH: f32 = 85.0_f32.to_radians();
/// Mouse look sensitivity (radians per logical pixel).
pub const MOUSE_SENSITIVITY: f32 = 0.0025;
/// Gamepad right-stick turn rate (radians per second at full deflection).
pub const STICK_LOOK_SPEED: f32 = 2.6;
/// Gamepad right-stick deadzone (0 to 1).
pub const STICK_LOOK_DEADZONE: f32 = 0.2;

/// Starting and maximum hits a player can take before being knocked out.
pub const MAX_HEALTH: u32 = 4;
/// Fixed ticks between consecutive shots (`32` ticks at 128 Hz = 0.25 s).
pub const FIRE_COOLDOWN_TICKS: u32 = 32;
/// Initial speed of a fired paint ball (metres per second).
pub const PAINT_BALL_SPEED: f32 = 42.0;
/// Downward gravity acting on paint balls in flight (metres per second squared).
pub const PAINT_BALL_GRAVITY: f32 = 9.0;
/// Radius of a paint ball for both swept hit tests and rendering (metres).
pub const PAINT_BALL_RADIUS: f32 = 0.10;
/// Maximum lifetime of a paint ball in fixed ticks (`384` ticks at 128 Hz = 3 s).
pub const PAINT_BALL_MAX_TICKS: u16 = 384;
/// Forward offset from the eye along the aim ray where a paint ball spawns when unobstructed.
pub const MUZZLE_FORWARD_OFFSET: f32 = 0.45;

/// Radius of a weapon pad (metres). Anyone touching it from above has its weapon.
pub const WEAPON_PAD_RADIUS: f32 = 0.7;
/// How far above or below a weapon pad a player's feet can be to reach it (metres): enough to hop
/// over it, but not to take it from under the bridge.
pub const WEAPON_REACH_HEIGHT: f32 = 1.2;
/// How long a weapon from a pad lasts.
pub const WEAPON_DURATION: Duration = Duration::from_secs(10);
/// How long into a round the first weapons turn up, and how long after one is taken the next does.
/// Longer than [`WEAPON_DURATION`], so nobody holds a pad and always has a weapon.
pub const WEAPON_FIRST_DELAY: Duration = Duration::from_secs(5);
pub const WEAPON_RESTOCK_DELAY: Duration = Duration::from_secs(14);
/// Fixed ticks between consecutive shots with [`BuffKind::RapidFire`].
///
/// [`BuffKind::RapidFire`]: smocka_shootout::pickups::BuffKind::RapidFire
pub const RAPID_FIRE_COOLDOWN_TICKS: u32 = FIRE_COOLDOWN_TICKS / 2;
/// How far to either side the outer two of [`BuffKind::Spread`]'s three paint balls fly (radians).
/// All three hit someone within about 7 m, and only one beyond.
///
/// [`BuffKind::Spread`]: smocka_shootout::pickups::BuffKind::Spread
pub const SPREAD_ANGLE: f32 = 4.0_f32.to_radians();

/// How long a knocked-out player waits before respawning.
pub const RESPAWN_DELAY: Duration = Duration::from_secs(2);
/// How long a freshly respawned player is protected from incoming paint-ball damage.
pub const SPAWN_SHIELD_DURATION: Duration = Duration::from_millis(1_500);

/// Default knockouts needed to win a round.
pub const KNOCKOUTS_TO_WIN: u32 = 10;
pub const MIN_KNOCKOUTS_TO_WIN: u32 = 5;
pub const MAX_KNOCKOUTS_TO_WIN: u32 = 20;

/// Default round time limit (minutes).
pub const TIME_LIMIT_MINUTES: u32 = 3;
pub const MIN_TIME_LIMIT_MINUTES: u32 = 2;
pub const MAX_TIME_LIMIT_MINUTES: u32 = 5;
/// Lobby picker labels for each time-limit value (`2..=5`).
pub const TIME_LIMIT_LABELS: [&str; 4] = ["2 min", "3 min", "4 min", "5 min"];

const _: () = assert!(WEAPON_RESTOCK_DELAY.as_millis() > WEAPON_DURATION.as_millis());
