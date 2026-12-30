//! Sumo's arena, wrestler footwork, belly clashes, sumo charge and ring-shrinking constants.
//! Sizes are in 2D world units, speeds in world units per second, accelerations in world units per
//! second², and angles in radians.

use std::time::Duration;

/// Wrestler collision radius in 2D world units (diameter `22.0` = `1.10 m` in 3D).
pub const WRESTLER_RADIUS: f32 = 11.0;

/// Top walking speed in any direction.
pub const MAX_SPEED: f32 = 145.0;
/// How fast holding a movement direction builds up walking speed.
pub const ACCELERATION: f32 = 420.0;
/// How fast a wrestler slows to a halt with no direction held.
pub const FRICTION: f32 = 380.0;
/// How fast a wrestler turns to face their movement direction, in radians per second.
pub const TURN_RATE: f32 = 12.0;

/// How bouncy belly-to-belly clashes are, from 0 to 1.
pub const BUMP_RESTITUTION: f32 = 0.92;
/// How fast knockback from a clash wears off (lower than footwork friction so solid shoves send
/// rivals sliding cleanly toward the *tawara* edge).
pub const KNOCKBACK_DECELERATION: f32 = 250.0;

/// How long an active Sumo Charge (*tachiai* / *tsuppari*) lasts, in seconds.
pub const CHARGE_DURATION: f32 = 0.24;
/// Recharge time between Sumo Charges, in seconds.
pub const CHARGE_COOLDOWN: f32 = 2.4;
/// Forward rush speed during an active Sumo Charge.
pub const CHARGE_SPEED: f32 = 295.0;
/// How quickly excess charge speed settles back to [`MAX_SPEED`] once the charge finishes.
pub const CHARGE_DECAY: f32 = 360.0;
/// Turn-rate multiplier during a Sumo Charge so charges feel committed and sidesteppable.
pub const CHARGE_TURN_FACTOR: f32 = 0.25;
/// Effective mass of a charging wrestler during clashes (normal wrestlers have mass `1.0`).
pub const CHARGE_MASS: f32 = 1.65;
/// Extra shove impulse multiplier when at least one clashing wrestler is mid-charge.
pub const CHARGE_SHOVE_BONUS: f32 = 1.25;

/// How long after a shove going out of the ring still counts as that wrestler's doing.
pub const SHOVE_CREDIT: Duration = Duration::from_secs(2);

/// How fast the mark of someone throwing cushions from beside the ring moves: faster than those
/// it's for.
pub const MARK_SPEED: f32 = 230.0;
/// How long a cushion is in the air: enough to walk out from under it.
pub const CUSHION_FLIGHT: Duration = Duration::from_millis(1000);
/// How long it takes to get hold of another cushion.
pub const CUSHION_RELOAD: Duration = Duration::from_millis(4000);
/// How long after going out they can throw for the first time: enough to see where they are.
pub const FIRST_CUSHION_AFTER: Duration = Duration::from_millis(1500);
/// How far from where a cushion lands it shoves wrestlers, to their centre.
pub const CUSHION_REACH: f32 = 34.0;
/// How fast it shoves those it lands on, and those it only just reaches. Far weaker than a clash.
pub const CUSHION_SHOVE: (f32, f32) = (110.0, 45.0);
/// How long a cushion lies there after landing. A joiner may replay ticks it was still in the air
/// on, and one who only watches sees it later than the host.
pub const CUSHION_KEPT_FOR: Duration = Duration::from_millis(1000);
/// How far to the left and right of the ring's centre the seats are, between the braziers, and how
/// far up or down each row of them is.
pub const SEAT_SIDE: f32 = 216.0;
pub const SEAT_ROWS: [f32; 4] = [30.0, -30.0, 90.0, -90.0];

/// Starting radius of the round Sumo *dohyō*, in world units.
pub const INITIAL_RADIUS: f32 = 172.0;
/// Smallest radius the ring shrinks down to, forcing close-quarters clashes.
pub const MIN_RADIUS: f32 = 30.0;
/// Distance from the centre where wrestlers spawn, facing inward.
pub const SPAWN_RADIUS: f32 = 108.0;
/// Most players a round of Sumo can seat at once.
pub const MAX_PLAYERS: usize = 8;

/// Rounds played in a game of Sumo unless the host picks another number in the lobby.
pub const DEFAULT_ROUNDS: u32 = 3;
/// Fewest rounds the host can pick.
pub const MIN_ROUNDS: u32 = 1;
/// Most rounds the host can pick.
pub const MAX_ROUNDS: u32 = 10;
/// Pause after a round ends before resetting the ring for the next round.
pub const ROUND_PAUSE: Duration = Duration::from_millis(1500);
/// Countdown before subsequent rounds (round 1 uses
/// [`START_COUNTDOWN`](smocka_shared::minigames::countdown::START_COUNTDOWN)).
pub const ROUND_COUNTDOWN: Duration = Duration::from_secs(2);

/// Choices for the host's `Shrink delay` setting: how long after play starts the ring waits
/// before it begins shrinking.
pub const SHRINK_DELAY_LABELS: &[&str] = &["5 s", "10 s", "15 s", "20 s", "30 s"];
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
            assert_eq!(*label, format!("{} s", delay.as_secs()));
        }
    }
}
