//! Shared constants for Medieval Melee: arena dimensions, fighter body, movement, health presets,
//! combat timings, weapon racks and sudden death. Distances are in metres, speeds in metres per
//! second and angles in radians.

use std::time::Duration;

/// Half the arena width along X (32 m total).
pub const ARENA_HALF_X: f32 = 16.0;
/// Half the arena depth along Z (32 m total).
pub const ARENA_HALF_Z: f32 = 16.0;
/// Outer stone wall height (tall enough nobody can jump out from any platform).
pub const WALL_HEIGHT: f32 = 4.8;
/// Outer stone wall thickness.
pub const WALL_THICKNESS: f32 = 1.0;

/// Fighter capsule radius.
pub const PLAYER_RADIUS: f32 = 0.4;
/// Total fighter height (capsule cylinder + two hemisphere caps).
pub const PLAYER_HEIGHT: f32 = 1.8;
/// Cylindrical middle section height of the fighter capsule.
pub const PLAYER_CAPSULE_LENGTH: f32 = PLAYER_HEIGHT - 2.0 * PLAYER_RADIUS;
/// Camera eye height above the fighter's feet.
pub const EYE_HEIGHT: f32 = 1.55;

/// Base horizontal walking speed.
pub const WALK_SPEED: f32 = 5.6;
/// Horizontal acceleration on the ground (~150 ms to reach [`WALK_SPEED`], metres per second²).
pub const GROUND_ACCELERATION: f32 = WALK_SPEED / 0.15;
/// Horizontal braking deceleration on the ground (~100 ms to stop from [`WALK_SPEED`], metres per
/// second²).
pub const GROUND_BRAKING: f32 = WALK_SPEED / 0.10;
/// Horizontal steering acceleration while airborne (metres per second²).
pub const AIR_ACCELERATION: f32 = 15.0;
/// Speed multiplier while winding up a weapon swing.
pub const SWING_WINDUP_MOVE_SHARE: f32 = 0.72;
/// Speed multiplier during a swing's active strike frames.
pub const SWING_ACTIVE_MOVE_SHARE: f32 = 0.48;
/// Speed multiplier during a swing's recovery frames.
pub const SWING_RECOVERY_MOVE_SHARE: f32 = 0.55;
/// Speed multiplier while staggered after a parry or shield break.
pub const STAGGER_MOVE_SHARE: f32 = 0.35;
/// Initial upward speed when jumping.
pub const JUMP_SPEED: f32 = 7.4;
/// Downward acceleration while airborne.
pub const GRAVITY: f32 = 20.0;
/// Steepest slope a fighter can walk up.
pub const MAX_SLOPE_ANGLE: f32 = 45.0_f32.to_radians();
/// Downward ray distance used to stay grounded on flat ground.
pub const GROUND_PROBE_DISTANCE: f32 = 0.25;
/// Extra downward snap distance while walking down a ramp.
pub const RAMP_SNAP_DISTANCE: f32 = 0.45;
/// Exponential decay rate of horizontal knockback velocity (per second).
pub const KNOCKBACK_DECAY: f32 = 12.0;

/// Lowest vertical look pitch (radians): steep downward third-person orbit.
pub const MIN_PITCH: f32 = -55.0_f32.to_radians();
/// Highest vertical look pitch (radians): prevents camera diving below the floor.
pub const MAX_PITCH: f32 = 22.0_f32.to_radians();
/// Default behind-the-back elevated camera pitch (radians).
pub const DEFAULT_PITCH: f32 = -16.0_f32.to_radians();
/// Mouse look radians per logical pixel at 100% sensitivity.
pub const MOUSE_SENSITIVITY: f32 = 0.0024;
/// Gamepad right-stick look speed in radians per second at 100% sensitivity.
pub const STICK_LOOK_SPEED: f32 = 2.6;
/// Gamepad right-stick deadzone.
pub const STICK_LOOK_DEADZONE: f32 = 0.15;

/// Starting health presets for the host's Health setting.
pub const HEALTH_PRESETS: [u32; 4] = [60, 100, 140, 200];
/// Labels shown for the host's Health setting.
pub const HEALTH_LABELS: [&str; 4] = ["60", "100", "140", "200"];

/// Resolve a [`HEALTH_SETTING`](super::HEALTH_SETTING) index into starting HP.
pub fn health_from_setting(value: u32) -> u32 {
    HEALTH_PRESETS.get(value as usize).copied().unwrap_or(100)
}

/// Share of damage that gets through when blocking with a weapon (no shield).
pub const BLADE_GUARD_DAMAGE_SHARE: f32 = 0.5;
/// Half-angle (degrees) of the frontal cone in which blocking/parrying protects a fighter.
pub const BLOCK_ARC_HALF_DEG: f32 = 70.0;
/// Parry window (seconds) when guarding with a weapon instead of a shield.
pub const BLADE_PARRY_WINDOW_SECS: f32 = 0.12;
/// How long an attacker is staggered after being parried (seconds).
pub const PARRY_STAGGER_SECS: f32 = 0.75;
/// How long a defender is staggered after their shield breaks (seconds).
pub const SHIELD_BREAK_STAGGER_SECS: f32 = 0.90;
/// Knockback speed applied to an attacker when parried.
pub const PARRY_KNOCKBACK: f32 = 5.5;
/// Knockback speed applied when a strike is blocked on a shield.
pub const BLOCK_KNOCKBACK: f32 = 3.2;

/// Maximum fighter stamina in tenths of a point (`1000 == 100.0`).
pub const STAMINA_MAX: u16 = 1000;
/// Base stamina regenerated per second (in tenths) when not swinging or blocking.
pub const STAMINA_REGEN_PER_SEC: f32 = 280.0;
/// Share of base stamina regeneration kept while holding block.
pub const STAMINA_BLOCK_REGEN_SHARE: f32 = 0.25;
/// Pause (seconds) after spending stamina before regeneration resumes.
pub const STAMINA_REGEN_DELAY_SECS: f32 = 0.55;
/// Extra regeneration delay (seconds) added when a swing whiffs completely.
pub const WHIFF_REGEN_EXTRA_SECS: f32 = 0.30;
/// Stamina cost (in tenths) to jump.
pub const JUMP_STAMINA_COST: u16 = 140;
/// Stamina refunded (in tenths) to a defender on a successful timed parry.
pub const PARRY_STAMINA_REFUND: u16 = 250;
/// Stagger duration (seconds) when blocking drains a defender's stamina to zero.
pub const GUARD_BREAK_STAGGER_SECS: f32 = 0.70;
/// Input buffer window (seconds) for a fresh strike click during late recovery.
pub const STRIKE_BUFFER_SECS: f32 = 0.14;
/// Cooldown (seconds) after dropping block before raising block grants a fresh parry window.
pub const PARRY_COOLDOWN_SECS: f32 = 0.55;

/// Distance (metres) within which a fighter can pick up an item from a weapon rack.
pub const PICKUP_RANGE: f32 = 2.2;
/// Distance (metres) within which picking up ignores facing direction.
pub const PICKUP_CLOSE_RANGE: f32 = 1.6;
/// Seconds until an emptied weapon rack restocks.
pub const PICKUP_RESPAWN: Duration = Duration::from_secs(14);

/// Starting radius of the sudden-death fire ring (outside the square walls).
pub const FIRE_RING_START_RADIUS: f32 = ARENA_HALF_X * 1.15;
/// Minimum radius of the sudden-death fire ring.
pub const FIRE_RING_MIN_RADIUS: f32 = 3.5;
/// Seconds before sudden death begins.
pub const SUDDEN_DEATH_DELAY: Duration = Duration::from_secs(45);
/// Seconds it takes the fire ring to shrink to [`FIRE_RING_MIN_RADIUS`].
pub const SUDDEN_DEATH_SHRINK: Duration = Duration::from_secs(25);
/// Seconds between fire-ring damage ticks outside the safe circle.
pub const ZONE_DAMAGE_INTERVAL: Duration = Duration::from_secs(1);
/// HP lost each time a fighter takes fire-ring damage.
pub const ZONE_DAMAGE: u32 = 12;

/// Y coordinate below which a fallen fighter is rescued back to a safe spawn.
pub const FALL_RESCUE_Y: f32 = -5.0;

/// Horizontal flying speed for eliminated players transformed into arena wizards.
pub const WIZARD_FLY_SPEED: f32 = 12.0;
/// Vertical ascend speed when a wizard holds Jump.
pub const WIZARD_ASCEND_SPEED: f32 = 8.5;
/// Lowest floating height for a wizard above the arena floor.
pub const WIZARD_MIN_Y: f32 = 3.0;
/// Highest floating height for a wizard above the arena floor.
pub const WIZARD_MAX_Y: f32 = 13.5;
/// Initial hover height when a knocked-out fighter ascends into wizard form.
pub const WIZARD_START_Y: f32 = 6.5;
/// Extra margin beyond arena walls a wizard may hover over.
pub const WIZARD_BOUNDS_MARGIN: f32 = 2.0;
/// Lowest vertical look pitch (radians) for a hovering wizard looking down at the battlefield.
pub const WIZARD_MIN_PITCH: f32 = -78.0_f32.to_radians();
/// Highest vertical look pitch (radians) for a hovering wizard.
pub const WIZARD_MAX_PITCH: f32 = 30.0_f32.to_radians();
/// Maximum raycast targeting distance for wizard spells (metres).
pub const WIZARD_AIM_RANGE: f32 = 48.0;
/// How far above and to the right of a wizard its line of sight passes (metres): far enough for its
/// hat and staff not to cover what it aims at.
pub const WIZARD_AIM_LIFT_Y: f32 = 0.95;
pub const WIZARD_AIM_SHOULDER_X: f32 = 1.25;

/// Cooldown for Arcane Meteor (seconds).
pub const METEOR_COOLDOWN_SECS: f32 = 4.0;
/// Telegraph delay before the sky meteor slams into the arena (seconds).
pub const METEOR_IMPACT_DELAY_SECS: f32 = 0.55;
/// Blast radius of Arcane Meteor (metres).
pub const METEOR_RADIUS: f32 = 6.2;
/// Peak horizontal launch speed applied to fighters at the meteor epicenter.
pub const METEOR_KNOCKBACK_HORIZ: f32 = 18.0;
/// Peak upward launch speed applied to fighters at the meteor epicenter.
pub const METEOR_KNOCKBACK_UP: f32 = 10.5;
/// Stagger/stun duration applied by Arcane Meteor (seconds).
pub const METEOR_STUN_SECS: f32 = 1.15;

/// Cooldown for Gravity Vortex (seconds).
pub const VORTEX_COOLDOWN_SECS: f32 = 5.5;
/// Active duration of a Gravity Vortex cyclone (seconds).
pub const VORTEX_DURATION_SECS: f32 = 3.2;
/// Pull radius of Gravity Vortex (metres).
pub const VORTEX_RADIUS: f32 = 7.2;
/// Inward pull speed applied to fighters inside the vortex.
pub const VORTEX_PULL_SPEED: f32 = 7.5;
/// Swirling tangential speed applied to fighters inside the vortex.
pub const VORTEX_SWIRL_SPEED: f32 = 5.5;
/// Movement speed percentage kept while inside the vortex (e.g. `48` = 48% speed).
pub const VORTEX_SLOW_PCT: u8 = 48;
/// Horizontal outward pop when the vortex collapses.
pub const VORTEX_END_POP_HORIZ: f32 = 11.0;
/// Upward pop when the vortex collapses.
pub const VORTEX_END_POP_UP: f32 = 6.8;

/// Cooldown for Frostquake (seconds).
pub const FROSTQUAKE_COOLDOWN_SECS: f32 = 4.5;
/// Brief lightning-strike delay before Frostquake erupts (seconds).
pub const FROSTQUAKE_IMPACT_DELAY_SECS: f32 = 0.14;
/// Outer freeze/slow radius of Frostquake (metres).
pub const FROSTQUAKE_RADIUS: f32 = 6.6;
/// Inner stun radius of Frostquake (metres).
pub const FROSTQUAKE_STUN_RADIUS: f32 = 3.5;
/// Slow duration applied by Frostquake (seconds).
pub const FROSTQUAKE_SLOW_SECS: f32 = 3.0;
/// Movement speed percentage kept while frosted (e.g. `38` = 38% speed).
pub const FROSTQUAKE_SLOW_PCT: u8 = 38;
/// Stagger/stun duration applied at Frostquake's epicenter (seconds).
pub const FROSTQUAKE_STUN_SECS: f32 = 1.35;
/// Outward knockback speed from Frostquake's seismic eruption.
pub const FROSTQUAKE_KNOCKBACK_HORIZ: f32 = 11.0;
/// Upward hop applied by Frostquake's seismic eruption.
pub const FROSTQUAKE_KNOCKBACK_UP: f32 = 6.5;
