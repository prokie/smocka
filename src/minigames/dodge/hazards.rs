//! What there is to dodge: [`Lasers`] sweeping round from the hub, [`Cannonball`]s and [`Bomb`]s.
//!
//! The host decides on each one (see [`launcher`](super::launcher)) and replicates it once, with
//! the tick it fires or lands on. Where it is on any tick is worked out from that, so nothing more
//! is sent, and every peer agrees. Cannonballs and bombs are marked on the floor well before they
//! can hurt anyone, which leaves time for them to reach every joiner.

use std::f32::consts::TAU;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    ARENA_RADIUS, BALL_FALL_LENGTH, BALL_FORGIVENESS, BALL_HEIGHT, BALL_RADIUS, BLAST_RADIUS,
    BLAST_TIME, BOMB_FALL_SPEED, BOMB_RADIUS, CANNON_COUNT, CANNON_RING, GRAVITY, HARDEST_AFTER,
    HUB_RADIUS, KNOCK_SPEED, KNOCK_UP_SPEED, LASER_ARMS, LASER_CHARGE_TIME, LASER_HEIGHT,
    LASER_RADIUS, LASER_START_SPEED, LASER_TOP_SPEED, PLAYER_HEIGHT, PLAYER_RADIUS,
};
use super::dodger::on_floor;

/// How many seconds after tick `start` tick `now` is, with ticks `timestep` apart. Negative before
/// it.
pub fn seconds_since(start: Tick, now: Tick, timestep: Duration) -> f32 {
    (now - start) as f32 * timestep.as_secs_f32()
}

/// How hard a round is `elapsed` seconds in, from 0 at the start to 1 at its hardest.
pub fn difficulty(elapsed: f32) -> f32 {
    (elapsed / HARDEST_AFTER).clamp(0.0, 1.0)
}

/// The velocity a hit throws a dodger at, away along `direction` (x, z).
fn knock(direction: Vec2) -> Vec3 {
    on_floor(direction.normalize_or(Vec2::X) * KNOCK_SPEED) + Vec3::Y * KNOCK_UP_SPEED
}

/// The laser arms: beams reaching from the hub to the rim just above the floor, turning round the
/// hub together, faster and faster. New ones join in as the round goes on. On the round's entity,
/// next to its [`StartTick`](crate::minigames::countdown::StartTick), if it has lasers.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Lasers {
    /// Which way the first arm points at the start, in radians from `+x` towards `+z`.
    pub angle: f32,
    /// Which way they turn: from `+z` towards `+x` rather than from `+x` towards `+z`.
    pub reversed: bool,
    /// How fast it gets harder (see [`HazardChoice::pace`](super::config::HazardChoice::pace)).
    pub pace: f32,
}

/// One laser arm at some moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaserArm {
    /// Which way it points, in radians from `+x` towards `+z`.
    pub angle: f32,
    /// How far it is through showing up, from 0 to 1. It burns from 1 on.
    pub charge: f32,
}

impl Lasers {
    /// Arm `index`, `elapsed` seconds after the start, or `None` before it shows up.
    pub fn arm(self, index: usize, elapsed: f32) -> Option<LaserArm> {
        let (burns_at, offset) = *LASER_ARMS.get(index)?;
        let until = burns_at / self.pace - elapsed;
        if until >= LASER_CHARGE_TIME {
            return None;
        }
        let turned = if self.reversed {
            -self.turned(elapsed)
        } else {
            self.turned(elapsed)
        };
        Some(LaserArm {
            angle: (self.angle + offset + turned).rem_euclid(TAU),
            charge: (1.0 - until / LASER_CHARGE_TIME).min(1.0),
        })
    }

    /// The arms showing `elapsed` seconds after the start.
    pub fn arms(self, elapsed: f32) -> impl Iterator<Item = LaserArm> {
        (0..LASER_ARMS.len()).filter_map(move |index| self.arm(index, elapsed))
    }

    /// How far the arms have turned `elapsed` seconds after the start, speeding up steadily until
    /// the round is at its hardest.
    fn turned(self, elapsed: f32) -> f32 {
        let speeding_up = HARDEST_AFTER / self.pace;
        let elapsed = elapsed.max(0.0);
        let ramp = elapsed.min(speeding_up);
        let gain = (LASER_TOP_SPEED - LASER_START_SPEED) / speeding_up;
        LASER_START_SPEED * ramp
            + 0.5 * gain * ramp * ramp
            + LASER_TOP_SPEED * (elapsed - ramp).max(0.0)
    }

    /// The velocity it throws a dodger with its feet at `feet` at, if an arm touches it `elapsed`
    /// seconds after the start.
    pub fn hit(self, elapsed: f32, feet: Vec3) -> Option<Vec3> {
        if feet.y >= LASER_HEIGHT + LASER_RADIUS {
            return None;
        }
        self.arms(elapsed)
            .filter(|arm| arm.charge >= 1.0)
            .find_map(|arm| {
                let along = Vec2::from_angle(arm.angle);
                let beside = along.perp_dot(feet.xz());
                let touches =
                    along.dot(feet.xz()) > 0.0 && beside.abs() < PLAYER_RADIUS + LASER_RADIUS;
                let turning = if self.reversed {
                    -along.perp()
                } else {
                    along.perp()
                };
                touches.then(|| knock(turning))
            })
    }
}

/// Where cannon `index` stands (x, z), just outside the rim.
pub fn cannon_position(index: u8) -> Vec2 {
    let angle = TAU * (f32::from(index) + 0.5) / f32::from(CANNON_COUNT);
    Vec2::from_angle(angle) * CANNON_RING
}

/// A cannonball flying straight across the arena, just above the floor. It carries on through
/// everyone it hits, stops at the hub, and falls off past the far rim. Its lane is marked until it
/// fires.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Cannonball {
    /// The cannon it's fired from: see [`cannon_position`].
    pub cannon: u8,
    /// Which way it flies, in radians from `+x` towards `+z`.
    pub direction: f32,
    pub speed: f32,
    pub fires_at: Tick,
    /// The knocked-out player who fired it (see [`Cannoneer`](super::cannoneer::Cannoneer)).
    /// `None` if the cannon fires by itself.
    pub fired_by: Option<PeerId>,
}

/// The stretch of the arena a [`Cannonball`] crosses, in metres from its cannon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lane {
    /// Where it comes in over the rim.
    pub enters: f32,
    /// Where it hits the hub, or passes the far rim.
    pub ends: f32,
    pub hits_hub: bool,
}

impl Cannonball {
    /// The stretch of the arena it crosses.
    pub fn lane(self) -> Lane {
        let from = cannon_position(self.cannon);
        let along = Vec2::from_angle(self.direction);
        // How far along the lane it's closest to the middle, and how close that is.
        let nearest = -from.dot(along);
        let miss = along.perp_dot(from).abs();
        let half_chord = (ARENA_RADIUS * ARENA_RADIUS - miss * miss).max(0.0).sqrt();
        let hub = HUB_RADIUS + BALL_RADIUS;
        let hits_hub = nearest > 0.0 && miss < hub;
        Lane {
            enters: nearest - half_chord,
            ends: if hits_hub {
                nearest - (hub * hub - miss * miss).sqrt()
            } else {
                nearest + half_chord
            },
            hits_hub,
        }
    }

    /// How long after firing it's gone.
    pub fn lasts(self) -> f32 {
        let lane = self.lane();
        let fall = if lane.hits_hub { 0.0 } else { BALL_FALL_LENGTH };
        (lane.ends + fall) / self.speed
    }

    /// The middle of it, `since` seconds after it fired. `None` before, and once it's gone.
    pub fn position(self, since: f32) -> Option<Vec3> {
        if since < 0.0 || since >= self.lasts() {
            return None;
        }
        let flown = self.speed * since;
        let ground = cannon_position(self.cannon) + Vec2::from_angle(self.direction) * flown;
        let falling = (flown - self.lane().ends).max(0.0) / self.speed;
        Some(on_floor(ground) + Vec3::Y * (BALL_HEIGHT - 0.5 * GRAVITY * falling * falling))
    }

    /// The velocity it throws a dodger with its feet at `feet` at, if it touches it `since`
    /// seconds after it fired.
    pub fn hit(self, since: f32, feet: Vec3) -> Option<Vec3> {
        let ball = self.position(since)?;
        let nearest = ball.y.clamp(
            feet.y + PLAYER_RADIUS,
            feet.y + PLAYER_HEIGHT - PLAYER_RADIUS,
        );
        let gap = Vec3::new(feet.x, nearest, feet.z).distance(ball);
        (gap < PLAYER_RADIUS + BALL_RADIUS - BALL_FORGIVENESS)
            .then(|| knock(Vec2::from_angle(self.direction)))
    }
}

/// A bomb falling from the sky onto a marked circle, where it goes off as it lands.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Bomb {
    /// Where on the floor it lands (x, z).
    pub target: Vec2,
    pub lands_at: Tick,
}

impl Bomb {
    /// The middle of it, `since` seconds after it lands (so negative while it falls). `None` once
    /// it has gone off.
    pub fn position(self, since: f32) -> Option<Vec3> {
        (since < 0.0)
            .then(|| on_floor(self.target) + Vec3::Y * (BOMB_RADIUS - since * BOMB_FALL_SPEED))
    }

    /// The velocity its blast throws a dodger with its feet at `feet` at, if it reaches it `since`
    /// seconds after it lands.
    pub fn hit(self, since: f32, feet: Vec3) -> Option<Vec3> {
        if !(0.0..BLAST_TIME).contains(&since) {
            return None;
        }
        let away = feet - on_floor(self.target);
        (away.length() < BLAST_RADIUS).then(|| knock(away.xz()))
    }
}

/// Registers the replicated hazards.
pub struct HazardsPlugin;

impl Plugin for HazardsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Lasers>().replicate();
        app.component::<Cannonball>().replicate();
        app.component::<Bomb>().replicate();
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};
    use std::time::Duration;

    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{Bomb, Cannonball, Lasers, cannon_position, difficulty, seconds_since};
    use crate::minigames::dodge::config::{
        ARENA_RADIUS, BALL_RADIUS, BLAST_RADIUS, CANNON_COUNT, GRAVITY, HARDEST_AFTER, HUB_RADIUS,
        JUMP_SPEED, LASER_ARMS, LASER_HEIGHT, LASER_RADIUS, LASER_START_SPEED, LASER_TOP_SPEED,
        PLAYER_RADIUS, SOLO_PACE,
    };

    const DT: f32 = 1.0 / 128.0;

    fn lasers(reversed: bool) -> Lasers {
        Lasers {
            angle: 0.0,
            reversed,
            pace: 1.0,
        }
    }

    /// A ball fired straight at the middle of the arena by cannon 0, plus `aside` radians.
    fn ball(aside: f32) -> Cannonball {
        Cannonball {
            cannon: 0,
            direction: (-cannon_position(0)).to_angle() + aside,
            speed: 8.0,
            fires_at: Tick(0),
            fired_by: None,
        }
    }

    #[test]
    fn time_counts_from_the_start_tick() {
        let tick = Duration::from_millis(10);
        assert!((seconds_since(Tick(100), Tick(150), tick) - 0.5).abs() < 1e-5);
        assert!((seconds_since(Tick(100), Tick(50), tick) + 0.5).abs() < 1e-5);
        assert!(difficulty(0.0) <= 0.0 && difficulty(1000.0) >= 1.0);
    }

    #[test]
    fn arms_show_up_one_by_one_and_charge_before_they_burn() {
        assert_eq!(lasers(false).arms(0.0).count(), 0);
        let charging = lasers(false).arm(0, 1.0).unwrap();
        assert!((0.1..0.9).contains(&charging.charge), "{charging:?}");
        for (index, (burns_at, _)) in LASER_ARMS.into_iter().enumerate() {
            assert_eq!(lasers(false).arms(burns_at).count(), index + 1);
            assert!(lasers(false).arm(index, burns_at).unwrap().charge >= 1.0);
        }
        // Alone, they come sooner.
        let alone = Lasers {
            pace: SOLO_PACE,
            ..lasers(false)
        };
        assert_eq!(alone.arms(LASER_ARMS[1].0 / SOLO_PACE).count(), 2);
    }

    #[test]
    fn arms_speed_up_until_the_round_is_at_its_hardest() {
        let speed = |elapsed: f32| {
            let lasers = lasers(false);
            (lasers.turned(elapsed + 0.1) - lasers.turned(elapsed)) / 0.1
        };
        assert!((speed(0.0) - LASER_START_SPEED).abs() < 0.02);
        assert!(speed(HARDEST_AFTER / 2.0) > LASER_START_SPEED + 0.3);
        assert!((speed(HARDEST_AFTER + 5.0) - LASER_TOP_SPEED).abs() < 0.02);
        // Without a jump as it reaches full speed.
        assert!((speed(HARDEST_AFTER - 0.05) - LASER_TOP_SPEED).abs() < 0.02);
    }

    #[test]
    fn an_arm_hits_whoever_it_touches_and_throws_them_the_way_it_turns() {
        for reversed in [false, true] {
            let lasers = lasers(reversed);
            let angle = lasers.arm(0, 10.0).unwrap().angle;
            let under = Vec2::from_angle(angle) * 5.0;
            let feet = Vec3::new(under.x, 0.0, under.y);
            let thrown = lasers.hit(10.0, feet).expect("the arm is right there");
            let turning = Vec2::from_angle(lasers.arm(0, 10.05).unwrap().angle) * 5.0 - under;
            assert!(thrown.xz().dot(turning) > 0.0, "reversed: {reversed}");
            assert!(thrown.y > 0.0);

            // Behind the hub, in the air, or before it burns, there's nothing to hit.
            assert_eq!(lasers.hit(10.0, -feet), None);
            let jumping = feet + Vec3::Y * (LASER_HEIGHT + LASER_RADIUS);
            assert_eq!(lasers.hit(10.0, jumping), None);
            assert_eq!(lasers.hit(1.0, feet), None);
        }
    }

    /// Even beside the hub, where an arm takes longest to pass, and even at its slowest, a jump
    /// clears it.
    #[test]
    fn a_jump_clears_an_arm_anywhere_in_the_arena() {
        let clear = LASER_HEIGHT + LASER_RADIUS;
        let in_air = 2.0 * (JUMP_SPEED * JUMP_SPEED - 2.0 * GRAVITY * clear).sqrt() / GRAVITY;
        let nearest = HUB_RADIUS + PLAYER_RADIUS;
        let half_width = ((PLAYER_RADIUS + LASER_RADIUS) / nearest).asin();
        let passing = 2.0 * half_width / LASER_START_SPEED;
        assert!(
            passing < in_air,
            "{passing} s passing, {in_air} s in the air"
        );
    }

    #[test]
    fn cannons_stand_outside_the_rim() {
        for cannon in 0..CANNON_COUNT {
            assert!(cannon_position(cannon).length() > ARENA_RADIUS + BALL_RADIUS);
        }
    }

    #[test]
    fn a_ball_stops_at_the_hub_or_falls_off_the_far_side() {
        let into_hub = ball(0.0).lane();
        assert!(into_hub.hits_hub);
        // Straight at the middle, it comes in over the rim right in front of its cannon.
        let to_rim = cannon_position(0).length() - ARENA_RADIUS;
        assert!((into_hub.enters - to_rim).abs() < 1e-3);
        let end = ball(0.0).position(ball(0.0).lasts() - DT).unwrap();
        assert!((end.xz().length() - HUB_RADIUS - BALL_RADIUS).abs() < 0.1);

        let past_hub = ball(0.4).lane();
        assert!(!past_hub.hits_hub && past_hub.ends > into_hub.ends);
        let on_rim = ball(0.4).position(past_hub.ends / 8.0).unwrap();
        assert!((on_rim.xz().length() - ARENA_RADIUS).abs() < 0.01);
        assert!(ball(0.4).position(ball(0.4).lasts() - DT).unwrap().y < 0.0);
        assert_eq!(ball(0.4).position(ball(0.4).lasts()), None);
        assert_eq!(ball(0.4).position(-DT), None, "still in the cannon");
    }

    #[test]
    fn a_ball_hits_what_is_in_its_lane_unless_they_jump() {
        let ball = ball(0.4);
        let middle = ball.position(1.0).unwrap();
        let feet = Vec3::new(middle.x, 0.0, middle.z);
        let thrown = ball.hit(1.0, feet).expect("right on top of it");
        assert!(thrown.xz().dot(Vec2::from_angle(ball.direction)) > 0.0);
        let aside = Vec2::from_angle(ball.direction).perp() * (PLAYER_RADIUS + BALL_RADIUS);
        assert_eq!(ball.hit(1.0, feet + Vec3::new(aside.x, 0.0, aside.y)), None);
        assert_eq!(ball.hit(1.0, feet + Vec3::Y * 1.0), None, "jumped over it");
        assert_eq!(ball.hit(-0.1, feet), None, "not fired yet");
    }

    #[test]
    fn a_bomb_falls_onto_its_target_and_hits_around_it_once() {
        let bomb = Bomb {
            target: Vec2::new(3.0, 1.0),
            lands_at: Tick(0),
        };
        assert!(bomb.position(-1.0).unwrap().y > 10.0);
        assert!(bomb.position(-DT).unwrap().y < 1.0);
        assert_eq!(bomb.position(0.0), None);

        let near = Vec3::new(3.0 + 0.8 * BLAST_RADIUS, 0.0, 1.0);
        let thrown = bomb.hit(0.0, near).expect("in the blast");
        assert!(thrown.x > 0.0 && thrown.y > 0.0);
        assert_eq!(bomb.hit(-DT, near), None, "still falling");
        assert_eq!(bomb.hit(1.0, near), None, "long gone");
        assert_eq!(bomb.hit(0.0, near + Vec3::X * BLAST_RADIUS), None);
        assert!(bomb.hit(0.0, Vec3::new(3.0, 0.0, 1.0)).is_some(), "on it");
    }

    #[test]
    fn a_turn_of_the_first_arm_reaches_every_direction() {
        let mut quarters = [false; 4];
        for step in 0..1000 {
            if let Some(arm) = lasers(false).arm(0, step as f32 * 0.01) {
                quarters[((arm.angle / FRAC_PI_2) as usize).min(3)] = true;
            }
        }
        assert_eq!(quarters, [true; 4]);
        assert!(lasers(false).turned(10.0) > PI);
    }
}
