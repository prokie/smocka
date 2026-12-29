//! Blend In's rules, sizes and timings. Sizes are in metres, speeds in metres per second, angles in
//! radians. Where everything on the square is, is in [`square`](super::square).

use std::time::Duration;

/// Most players a round of Blend In can seat at once.
pub const MAX_PLAYERS: usize = 8;

/// Points that win a round, unless the host picks another number in the lobby.
pub const DEFAULT_POINTS_TO_WIN: u32 = 10;
/// Fewest points the host can pick.
pub const MIN_POINTS_TO_WIN: u32 = 3;
/// Most points the host can pick.
pub const MAX_POINTS_TO_WIN: u32 = 20;

/// Crowds the host can pick, and how many townsfolk each has.
pub const CROWD_LABELS: &[&str] = &["Small", "Medium", "Large"];
const CROWD_SIZES: [usize; 3] = [14, 22, 32];
/// The crowd unless the host picks another: medium.
pub const DEFAULT_CROWD: u32 = 1;

/// How many townsfolk are about for `value` of the host's `Crowd` setting.
pub fn crowd_size(value: u32) -> usize {
    CROWD_SIZES[(value as usize).min(CROWD_SIZES.len() - 1)]
}

/// How long a round lasts at most. Whoever has the most points by then wins.
pub const TIME_LIMIT: Duration = Duration::from_secs(150);

/// Points for an errand, and for catching another player.
pub const ERRAND_POINTS: u32 = 1;
pub const CATCH_POINTS: u32 = 2;
/// Points lost for knocking over someone who only lives here.
pub const BLUNDER_POINTS: u32 = 1;

/// Radius and height of everyone on the square.
pub const FIGURE_RADIUS: f32 = 0.38;
pub const FIGURE_HEIGHT: f32 = 1.8;

/// How fast everyone walks. There's no other speed, or it would tell players from townsfolk.
pub const WALK_SPEED: f32 = 2.5;
/// How fast everyone turns to face where they walk (radians per second).
pub const TURN_RATE: f32 = 11.0;
/// How much of an overlap between two people is undone each tick. Little, so they squeeze past each
/// other instead of bouncing off.
pub const SQUEEZE: f32 = 0.12;

/// How long someone has to stand still at a stop to run their errand there.
pub const ERRAND_TIME: Duration = Duration::from_millis(1500);

/// How far away someone can be marked, to pounce on them.
pub const POUNCE_RANGE: f32 = 2.4;
/// How much further away than that they may be for the host, which sees them a little later.
pub const POUNCE_SLACK: f32 = 1.2;
/// How far to the side someone can be marked, from straight ahead.
pub const MARK_ANGLE: f32 = 1.0;
/// How long a pounce lasts, and how fast it goes.
pub const POUNCE_TIME: Duration = Duration::from_millis(350);
pub const POUNCE_SPEED: f32 = 9.0;
/// How near a pounce has to come to whoever it's for to knock them over.
pub const CATCH_REACH: f32 = 0.95;
/// How long someone stands there after a pounce that caught nobody, and after one that caught a
/// player.
pub const MISS_RECOVERY: Duration = Duration::from_millis(900);
pub const CATCH_RECOVERY: Duration = Duration::from_millis(400);
/// How long they're dazed after knocking over one of the townsfolk, for everyone to see.
pub const DAZED_TIME: Duration = Duration::from_millis(2200);

/// How long someone who was knocked over stays known, before they're gone.
pub const UNMASKED_TIME: Duration = Duration::from_millis(1200);
/// How long a player who was caught stays away at least.
pub const OUT_TIME: Duration = Duration::from_millis(2500);
/// How often newcomers walk in through the gates.
pub const ARRIVAL_INTERVAL: Duration = Duration::from_millis(3500);
/// How many come at once, at least: enough for a player coming back not to stand out.
pub const ARRIVALS_AT_ONCE: usize = 2;
