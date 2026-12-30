//! Small helpers used by more than one minigame.
//!
//! Some minigames have their own functions with the same names. Those may round differently, and
//! movement has to come out the same on every peer, so don't swap them for these.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use bevy::math::Vec2;

/// Wrap `angle` into `-π..π`.
pub fn normalize_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// From `start` to `end` the short way round, `t` of the way (0 to 1). In `-π..π`.
pub fn lerp_angle(start: f32, end: f32, t: f32) -> f32 {
    let turn = normalize_angle(end - start);
    normalize_angle(start + turn * t)
}

/// Step a horizontal `current` velocity toward `target` over `dt` without overshooting.
///
/// Uses `braking` when slowing down or reversing against current motion, and `acceleration` when
/// speeding up.
pub fn approach_velocity(
    current: Vec2,
    target: Vec2,
    acceleration: f32,
    braking: f32,
    dt: f32,
) -> Vec2 {
    let slowing = target.length_squared() < current.length_squared() || current.dot(target) < 0.0;
    let rate = if slowing { braking } else { acceleration };
    current.move_towards(target, rate * dt)
}

/// A lap time to the hundredth of a second: "7.42 s", or "1:02.35" from a minute up.
pub fn lap_time_label(time: Duration) -> String {
    let hundredths = (time.as_millis() + 5) / 10;
    let (minutes, seconds, hundredths) =
        (hundredths / 6000, hundredths / 100 % 60, hundredths % 100);
    if minutes == 0 {
        format!("{seconds}.{hundredths:02} s")
    } else {
        format!("{minutes}:{seconds:02}.{hundredths:02}")
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    use std::time::Duration;

    use bevy::math::Vec2;

    use super::{approach_velocity, lap_time_label, lerp_angle, normalize_angle};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn angles_wrap_into_range() {
        assert!(close(normalize_angle(0.0), 0.0));
        assert!(close(normalize_angle(TAU + FRAC_PI_2), FRAC_PI_2));
        assert!(close(normalize_angle(-TAU - FRAC_PI_2), -FRAC_PI_2));
        assert!(close(normalize_angle(PI), -PI));
    }

    #[test]
    fn angles_turn_the_short_way_round() {
        // From just below "left" to just above it: through left, not through right.
        let halfway = lerp_angle(PI - 0.1, -PI + 0.1, 0.5);
        assert!(close(halfway.abs(), PI), "{halfway}");
        assert!(close(lerp_angle(0.0, FRAC_PI_2, 0.5), FRAC_PI_2 / 2.0));
    }

    #[test]
    fn lap_times() {
        let shown: Vec<String> = [0, 7_423, 7_425, 59_994, 59_996, 62_350]
            .into_iter()
            .map(|ms| lap_time_label(Duration::from_millis(ms)))
            .collect();
        assert_eq!(
            shown,
            [
                "0.00 s", "7.42 s", "7.43 s", "59.99 s", "1:00.00", "1:02.35"
            ]
        );
    }

    #[test]
    fn approach_velocity_brakes_faster_than_it_accelerates_without_overshoot() {
        let max_speed = 7.5_f32;
        let accel = max_speed / 0.15;
        let brake = max_speed / 0.10;
        let dt = 1.0 / 128.0;

        // Reaches full speed in ~150 ms without overshooting.
        let mut vel = Vec2::ZERO;
        let mut accel_ticks = 0;
        while vel.x < max_speed - 1e-4 {
            vel = approach_velocity(vel, Vec2::X * max_speed, accel, brake, dt);
            assert!(vel.x <= max_speed + 1e-5);
            accel_ticks += 1;
        }
        let accel_time = accel_ticks as f32 * dt;
        assert!((0.14..=0.165).contains(&accel_time), "{accel_time}");

        // Stops in ~100 ms without overshooting past zero.
        let mut brake_ticks = 0;
        while vel != Vec2::ZERO {
            vel = approach_velocity(vel, Vec2::ZERO, accel, brake, dt);
            assert!(vel.x >= 0.0);
            brake_ticks += 1;
        }
        let brake_time = brake_ticks as f32 * dt;
        assert!((0.09..=0.115).contains(&brake_time), "{brake_time}");
        assert!(brake_time < accel_time);

        // Even a huge timestep lands exactly on target without overshooting.
        assert_eq!(
            approach_velocity(Vec2::ZERO, Vec2::X * max_speed, accel, brake, 10.0),
            Vec2::X * max_speed
        );
    }
}
