//! Sumo's arena, car handling, bumping and ring-shrinking constants. Sizes are in world units,
//! speeds in world units per second, accelerations in world units per second², and angles in
//! radians.

use std::time::Duration;

/// Rammer length (nose to tail) in world units. Matches `minigames/sumo/rammer.png`.
pub const CAR_LENGTH: f32 = 16.0;
/// Rammer width in world units. Matches `minigames/sumo/rammer.png`.
pub const CAR_WIDTH: f32 = 10.0;

/// Top speed going forwards.
pub const MAX_SPEED: f32 = 210.0;
/// Top speed in reverse.
pub const MAX_REVERSE_SPEED: f32 = 80.0;
/// How fast the throttle speeds the car up.
pub const ACCELERATION: f32 = 290.0;
/// How fast holding brake (or throttle while rolling backwards) slows the car down.
pub const BRAKE_DECELERATION: f32 = 540.0;
/// How fast brake speeds the car up backwards once it has stopped.
pub const REVERSE_ACCELERATION: f32 = 180.0;
/// How fast the car slows down with neither throttle nor brake held.
pub const COAST_DECELERATION: f32 = 160.0;

/// How fast the car turns with steering held once moving at least [`FULL_STEER_SPEED`].
pub const TURN_RATE: f32 = 4.2;
/// The speed (either way) at which steering reaches its full [`TURN_RATE`].
pub const FULL_STEER_SPEED: f32 = 45.0;

/// How bouncy car-to-car bumps are, from 0 to 1. Higher than Racing so rams shove rivals cleanly
/// toward the edge.
pub const BUMP_RESTITUTION: f32 = 0.85;
/// How fast a sideways shove wears off. Lower than Racing so a solid side-hit sends a rival
/// skidding across the ring.
pub const SLIDE_DECELERATION: f32 = 260.0;

/// How long a Ram Dash burst lasts, in seconds.
pub const DASH_DURATION: f32 = 0.20;
/// Recharge time between Ram Dashes, in seconds.
pub const DASH_COOLDOWN: f32 = 3.2;
/// Forward speed cap during an active Ram Dash.
pub const DASH_SPEED: f32 = 310.0;
/// Instant forward speed kick when Ram Dash fires.
pub const DASH_IMPULSE: f32 = 135.0;
/// Forward thrust keeping the rig near [`DASH_SPEED`] during the burst.
pub const DASH_ACCELERATION: f32 = 900.0;
/// How quickly excess dash speed settles back down to [`MAX_SPEED`] once the burst ends.
pub const DASH_DECAY_DECELERATION: f32 = 340.0;
/// Steering multiplier during a Ram Dash so charges feel committed and dodgeable.
pub const DASH_TURN_FACTOR: f32 = 0.45;
/// Effective mass of a dashing rammer during collisions (normal rammers have mass `1.0`), so
/// ramming into a rival deals more knockback and takes less recoil.
pub const DASH_MASS: f32 = 1.5;
/// Extra impulse multiplier when at least one colliding rammer is mid-dash.
pub const DASH_BUMP_BONUS: f32 = 1.12;

/// Starting radius of the round Sumo platform, in world units (nearly fills the `360`-unit-tall
/// view, leaving a thin strip of abyss above and below the rim).
pub const INITIAL_RADIUS: f32 = 172.0;
/// Smallest radius the platform shrinks down to, so the last cars are forced into contact.
pub const MIN_RADIUS: f32 = 30.0;
/// Distance from the centre where cars spawn, facing inward.
pub const SPAWN_RADIUS: f32 = 108.0;
/// Most players a round of Sumo can seat at once.
pub const MAX_PLAYERS: usize = 8;

/// Rounds played in a game of Sumo unless the host picks another number in the lobby.
pub const DEFAULT_ROUNDS: u32 = 3;
/// Fewest rounds the host can pick.
pub const MIN_ROUNDS: u32 = 1;
/// Most rounds the host can pick.
pub const MAX_ROUNDS: u32 = 10;
/// Pause after a round ends before resetting the platform for the next round.
pub const ROUND_PAUSE: Duration = Duration::from_millis(1500);
/// Countdown before subsequent rounds (round 1 uses [`START_COUNTDOWN`](crate::minigames::countdown::START_COUNTDOWN)).
pub const ROUND_COUNTDOWN: Duration = Duration::from_secs(2);

/// Choices for the host's `Shrink delay` setting: how long after play starts the platform waits
/// before it begins shrinking.
pub const SHRINK_DELAY_LABELS: &[&str] = &["5s", "10s", "15s", "20s", "30s"];
/// Default choice index (`15s`).
pub const SHRINK_DELAY_DEFAULT: u32 = 2;
/// The grace period for each `Shrink delay` choice, matching [`SHRINK_DELAY_LABELS`].
pub const SHRINK_DELAYS: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(15),
    Duration::from_secs(20),
    Duration::from_secs(30),
];
/// Choices for the host's `Ring shrink` setting (`Slow`, `Normal`, `Fast`).
pub const SHRINK_SPEED_LABELS: &[&str] = &["Slow", "Normal", "Fast"];
/// Default choice index (`Normal`).
pub const SHRINK_SPEED_DEFAULT: u32 = 1;
/// How long it takes the ring to shrink from [`INITIAL_RADIUS`] to [`MIN_RADIUS`] for each
/// `Ring shrink` setting (`Slow`, `Normal`, `Fast`).
pub const SHRINK_DURATIONS: [Duration; 3] = [
    Duration::from_secs(42),
    Duration::from_secs(26),
    Duration::from_secs(15),
];

/// Grace period before shrinking for `setting` (an index into [`SHRINK_DELAYS`]).
pub fn shrink_delay(setting: u32) -> Duration {
    SHRINK_DELAYS
        .get(setting as usize)
        .copied()
        .unwrap_or(SHRINK_DELAYS[SHRINK_DELAY_DEFAULT as usize])
}

/// Shrink duration for `setting` (`0` = Slow, `1` = Normal, `2` = Fast).
pub fn shrink_duration(setting: u32) -> Duration {
    SHRINK_DURATIONS
        .get(setting as usize)
        .copied()
        .unwrap_or(SHRINK_DURATIONS[SHRINK_SPEED_DEFAULT as usize])
}

#[cfg(test)]
mod tests {
    use super::{SHRINK_DELAY_LABELS, SHRINK_DELAYS};

    #[test]
    fn every_shrink_delay_label_has_a_matching_delay() {
        assert_eq!(SHRINK_DELAY_LABELS.len(), SHRINK_DELAYS.len());
        for (label, delay) in SHRINK_DELAY_LABELS.iter().zip(SHRINK_DELAYS) {
            assert_eq!(*label, format!("{}s", delay.as_secs()));
        }
    }
}
