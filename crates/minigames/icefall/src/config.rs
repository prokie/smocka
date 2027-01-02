//! Icefall Keep's numbers. Distances are in metres, speeds in metres per second and angles in
//! radians.

use std::time::Duration;

pub const PLAYER_RADIUS: f32 = 0.4;
pub const PLAYER_HEIGHT: f32 = 1.8;
pub const PLAYER_CAPSULE_LENGTH: f32 = PLAYER_HEIGHT - 2.0 * PLAYER_RADIUS;

pub const WALK_SPEED: f32 = 6.0;
pub const GROUND_ACCELERATION: f32 = WALK_SPEED / 0.14;
pub const GROUND_BRAKING: f32 = WALK_SPEED / 0.10;
pub const AIR_ACCELERATION: f32 = 16.0;
pub const JUMP_SPEED: f32 = 7.6;
/// How fast heroes go up a ladder. They hop over the parapet with what's left of it at the top.
pub const CLIMB_SPEED: f32 = 3.6;
/// Share of their speed heroes have to push against the wall with to go up a ladder there.
pub const CLIMB_PUSH: f32 = 0.5;
/// How fast a ladder pulls whoever is on it to its middle, in metres per second for every metre.
pub const LADDER_PULL: f32 = 8.0;
pub const GRAVITY: f32 = 20.0;
pub const MAX_SLOPE_ANGLE: f32 = 45.0_f32.to_radians();
pub const GROUND_PROBE_DISTANCE: f32 = 0.25;
pub const RAMP_SNAP_DISTANCE: f32 = 0.45;
pub const KNOCKBACK_DECAY: f32 = 9.0;
/// Share of the walking speed kept while attacking, and while mending or reviving.
pub const ATTACK_MOVE_SHARE: f32 = 0.62;

pub const MIN_PITCH: f32 = -60.0_f32.to_radians();
pub const MAX_PITCH: f32 = 40.0_f32.to_radians();
pub const DEFAULT_PITCH: f32 = -8.0_f32.to_radians();
pub const MOUSE_SENSITIVITY: f32 = 0.0024;
pub const STICK_LOOK_SPEED: f32 = 2.6;
pub const STICK_LOOK_DEADZONE: f32 = 0.15;

/// Where shots start, from the middle of a hero's body: over the right shoulder. The camera looks
/// straight through it, so shots go where the crosshair points.
pub const AIM_RIGHT: f32 = 0.55;
pub const AIM_UP: f32 = 0.72;

/// How long a night lasts, for the host's Night setting.
pub const NIGHT_LENGTHS: [Duration; 3] = [
    Duration::from_secs(180),
    Duration::from_secs(300),
    Duration::from_secs(480),
];
pub const NIGHT_LABELS: [&str; 3] = ["Short (3 min)", "Normal (5 min)", "Long (8 min)"];
/// How tough the horde is, for the host's Horde setting.
pub const HORDE_STRENGTHS: [f32; 3] = [0.7, 1.0, 1.35];
pub const HORDE_LABELS: [&str; 3] = ["Small", "Normal", "Huge"];

/// How many waves come in a night. The last brings the Colossus.
pub const WAVES: u32 = 8;
/// The most monsters about at once against `heroes` heroes: more wait on the lake until some are
/// gone.
pub const fn most_foes(heroes: usize) -> usize {
    let most = 26 + 6 * heroes;
    if most < 66 { most } else { 66 }
}

/// How much bigger, tougher and stronger a champion is than others of its kind, and how many times
/// the points it's worth.
pub const CHAMPION_SIZE: f32 = 1.4;
pub const CHAMPION_HEALTH: f32 = 3.0;
pub const CHAMPION_DAMAGE: f32 = 1.4;
pub const CHAMPION_WORTH: f32 = 3.0;
/// How many times as fast as usual the horde is while it hears a Chanter, and in a blizzard.
pub const HURRY: f32 = 1.4;
pub const TAILWIND: f32 = 1.15;

/// How many times as hard a hero strikes who picked up a Blaze, and for how long, in seconds.
pub const BLAZE_MIGHT: f32 = 2.0;
pub const BLAZE_SECS: f32 = 10.0;
/// How much health a Warmth gives everyone within this many metres, and the Heartfire.
pub const WARMTH_HEALTH: f32 = 60.0;
pub const WARMTH_RANGE: f32 = 12.0;
pub const WARMTH_HEARTFIRE: f32 = 50.0;

pub const GATE_HEALTH: f32 = 700.0;
pub const HEARTFIRE_HEALTH: f32 = 1000.0;
/// How much of its health a broken gate needs back before it stands again.
pub const RAISED_SHARE: f32 = 0.25;
/// How much of the gate one hero mends in a second.
pub const MEND_PER_SEC: f32 = 28.0;
/// How close to the gate a hero has to be to mend it.
pub const MEND_RANGE: f32 = 3.2;

/// How long a friend takes to get someone up, and how close they have to be.
pub const REVIVE_SECS: f32 = 2.0;
pub const REVIVE_RANGE: f32 = 2.2;
/// How long someone knocked out takes to come back alone.
pub const RETURN_SECS: f32 = 14.0;
/// Share of their health someone who was revived gets back.
pub const REVIVED_HEALTH: f32 = 0.6;
/// How long someone who just came back can't be hurt.
pub const SAFE_SECS: f32 = 2.0;
/// A hero who hasn't been hurt for this long heals this much a second.
pub const HEAL_DELAY_SECS: f32 = 6.0;
pub const HEAL_PER_SEC: f32 = 7.0;

/// Points for getting a friend up, for each percent of the gate mended, and for each point of
/// health a rally gives a friend.
pub const REVIVE_POINTS: u32 = 40;
pub const MEND_POINTS: f32 = 3.0;
pub const RALLY_POINTS: f32 = 0.4;
/// How many times the points of a shot a blow from up close earns: there are fewer to reach, and
/// they hit back.
pub const CLOSE_SHARE: f32 = 1.35;
/// A splash and a thunderclap earn the points of at most this many foes, divided by the number of
/// heroes, however many they catch: the more heroes, the denser the horde, and with eight of them
/// Tempest would always win.
pub const SPLASH_FOES: f32 = 18.0;
pub const THUNDER_FOES: f32 = 28.0;
