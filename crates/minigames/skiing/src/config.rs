//! Skiing's slope, skiers, avalanche and rules. Sizes are in metres, speeds in metres per second,
//! accelerations in metres per second², angles in radians and times in seconds.

use std::time::Duration;

/// Most players who can ski a run at once.
pub const MAX_PLAYERS: usize = 8;

/// How far the snow drops for every metre down the slope.
pub const GRADE: f32 = 0.34;
/// How far the groomed snow reaches either side of the middle of the run.
pub const PISTE_HALF_WIDTH: f32 = 13.0;
/// How far the deep snow reaches past that, to where the forest is too thick to get through.
pub const POWDER_WIDTH: f32 = 9.0;
/// How much clear snow there is after the start before anything's in the way.
pub const RUN_UP: f32 = 45.0;
/// How far from the finish the last obstacle can be.
pub const LAST_STRETCH: f32 = 40.0;
/// How much snow there is past the finish to stop on.
pub const RUN_OUT: f32 = 90.0;
/// How far apart skiers stand on the start line.
pub const START_SPACING: f32 = 2.4;

/// Top speed standing up.
pub const CRUISE_SPEED: f32 = 20.0;
/// Top speed crouched in a tuck.
pub const TUCK_SPEED: f32 = 25.0;
/// Top speed after a gate or a ramp: the fastest anyone goes.
pub const BOOST_SPEED: f32 = 32.0;
/// Top speed in the deep snow beside the run.
pub const POWDER_SPEED: f32 = 9.0;
/// How slow braking gets a skier. They can't quite stop on the slope.
pub const BRAKE_SPEED: f32 = 4.0;
/// What share of their top speed a skier keeps going straight across the slope.
pub const ACROSS_SHARE: f32 = 0.45;
/// How fast skiers speed up, and while boosted.
pub const ACCELERATION: f32 = 7.5;
/// How fast boosted skiers speed up.
pub const BOOST_ACCELERATION: f32 = 28.0;
/// How fast a skier going faster than their top speed slows down to it.
pub const DRAG: f32 = 6.0;
/// The same in deep snow.
pub const POWDER_DRAG: f32 = 24.0;
/// How fast braking slows a skier down.
pub const BRAKING: f32 = 17.0;
/// How long a gate boosts a skier for.
pub const GATE_BOOST_TIME: f32 = 1.4;
/// How long a ramp boosts a skier for, once they're off it.
pub const RAMP_BOOST_TIME: f32 = 0.6;

/// How fast a skier turns.
pub const TURN_RATE: f32 = 2.6;
/// What share of that is left in a tuck.
pub const TUCK_TURN_SHARE: f32 = 0.55;
/// What share of that is left in the air.
pub const AIR_TURN_SHARE: f32 = 0.35;
/// How fast a skier who isn't steering turns back straight down the slope.
pub const STRAIGHTEN_RATE: f32 = 0.55;
/// How far from straight down the slope a skier can turn.
pub const MAX_HEADING: f32 = 1.15;

/// How fast skiers fall.
pub const GRAVITY: f32 = 15.0;
/// How fast a jump lifts a skier off the snow. With [`GRAVITY`], it lasts 0.8 s and is 1.2 m high.
pub const JUMP_SPEED: f32 = 6.0;

/// How close to an obstacle's edge the middle of a skier can get.
pub const SKIER_RADIUS: f32 = 0.35;
/// How tall a skier is.
pub const SKIER_HEIGHT: f32 = 1.7;
/// How long a skier who hit something tumbles for.
pub const TUMBLE_TIME: f32 = 1.1;
/// How fast hitting something throws a skier up.
pub const TUMBLE_HOP: f32 = 3.2;
/// How long a skier can't hit anything for once they're up again.
pub const SAFE_TIME: f32 = 1.3;

/// How close two skiers' middles get before they touch.
pub const BUMP_DISTANCE: f32 = 1.1;
/// How bouncy skiers are, from 0 to 1. Lively, so a shove sends someone off their line.
pub const BUMP_RESTITUTION: f32 = 0.8;
/// How fast a skier stops sliding sideways after a shove.
pub const SHOVE_DECELERATION: f32 = 11.0;

/// How wide a gate is from its middle to its flags.
pub const GATE_HALF_WIDTH: f32 = 2.7;
/// A ramp's length, from where it starts to its lip.
pub const RAMP_LENGTH: f32 = 7.0;
/// How far a ramp reaches either side of its middle.
pub const RAMP_HALF_WIDTH: f32 = 2.4;
/// How high a ramp's lip is over the snow.
pub const RAMP_HEIGHT: f32 = 1.5;

/// Peak height of a humpback snow roller above the base slope.
pub const HUMP_HEIGHT: f32 = 1.9;
/// Length of a humpback's gentle uphill approach to the crest (keeps total slope downhill).
pub const HUMP_UP_LENGTH: f32 = 19.0;
/// Length of a humpback's steeper backside drop from the crest back to the base slope.
pub const HUMP_DOWN_LENGTH: f32 = 11.5;
/// How far past a humpback's crest the run stays clear of obstacles for safe landings.
pub const HUMP_LANDING_CLEARANCE: f32 = 28.0;

/// Air time needed on flat snow (strictly longer than a standing jump) to earn a landing boost.
pub const LANDING_BIG_AIR_SECS: f32 = 1.15;
/// Minimum air time to earn a backside stomp boost or suffer a crooked-landing speed penalty.
pub const LANDING_HUMP_AIR_SECS: f32 = 0.32;
/// Maximum heading angle (radians) from straight down to earn a clean landing boost.
pub const CLEAN_LANDING_HEADING: f32 = 0.26;
/// Minimum heading angle (radians) from straight down to lose speed on a crooked landing.
pub const CROOKED_LANDING_HEADING: f32 = 0.48;
/// Boost duration after a clean big-air landing.
pub const LANDING_BOOST_TIME: f32 = 0.85;
/// Boost duration after stomping cleanly onto a humpback backside.
pub const STOMP_BOOST_TIME: f32 = 1.10;
/// Share of speed kept after a crooked landing.
pub const CROOKED_LANDING_SPEED_SHARE: f32 = 0.80;

/// How far behind the start line the avalanche is let loose.
pub const AVALANCHE_HEAD_START: f32 = 45.0;
/// How fast the avalanche goes at first.
pub const AVALANCHE_START_SPEED: f32 = 13.0;
/// How fast the avalanche goes once it's as fast as it gets: faster than a skier who never tucks,
/// slower than one who does.
pub const AVALANCHE_TOP_SPEED: f32 = 22.0;
/// How fast the avalanche speeds up.
pub const AVALANCHE_ACCELERATION: f32 = 0.3;
/// How far short of the finish the avalanche comes to rest.
pub const AVALANCHE_STOPS_SHORT: f32 = 8.0;

/// How long the run goes on after the first skier finishes, unless
/// [`RunRules`](super::run::RunRules) says otherwise.
pub const FINISH_GRACE: Duration = Duration::from_secs(15);

/// Lengths the host can pick, in the order of [`RunLength`].
pub const LENGTH_LABELS: &[&str] = &["Short", "Medium", "Long"];
/// How much is in the way, as the host can pick it, in the order of [`Obstacles`].
pub const OBSTACLE_LABELS: &[&str] = &["Few", "Some", "Many"];
/// Whether there's an avalanche, as the host can pick it.
pub const AVALANCHE_LABELS: &[&str] = &["Off", "On"];

/// How long a run is.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunLength {
    Short,
    #[default]
    Medium,
    Long,
}

impl RunLength {
    /// The length for `value` of the host's `Run` setting.
    pub fn from_setting(value: u32) -> Self {
        match value {
            0 => Self::Short,
            2 => Self::Long,
            _ => Self::Medium,
        }
    }

    /// From the start line to the finish.
    pub const fn metres(self) -> f32 {
        match self {
            Self::Short => 600.0,
            Self::Medium => 900.0,
            Self::Long => 1300.0,
        }
    }
}

/// How much is in the way on a run.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Obstacles {
    Few,
    #[default]
    Some,
    Many,
}

impl Obstacles {
    /// The amount for `value` of the host's `Obstacles` setting.
    pub fn from_setting(value: u32) -> Self {
        match value {
            0 => Self::Few,
            2 => Self::Many,
            _ => Self::Some,
        }
    }

    /// About how far apart rows of obstacles are down the slope.
    pub const fn spacing(self) -> f32 {
        match self {
            Self::Few => 24.0,
            Self::Some => 16.0,
            Self::Many => 11.0,
        }
    }
}

const _: () = assert!(CRUISE_SPEED < AVALANCHE_TOP_SPEED && AVALANCHE_TOP_SPEED < TUCK_SPEED);
// Everyone fits on the start line.
const _: () = assert!((MAX_PLAYERS - 1) as f32 * START_SPACING / 2.0 < PISTE_HALF_WIDTH);
// Nobody can go through someone else, or a tree, between two ticks.
const _: () = assert!(2.0 * BOOST_SPEED as f64 / smocka_shared::config::network::TICK_RATE < 0.8);

#[cfg(test)]
mod tests {
    use super::{LENGTH_LABELS, OBSTACLE_LABELS, Obstacles, RunLength};

    #[test]
    fn every_label_has_its_choice() {
        let lengths: Vec<String> = (0..LENGTH_LABELS.len() as u32)
            .map(|value| format!("{:?}", RunLength::from_setting(value)))
            .collect();
        assert_eq!(lengths, LENGTH_LABELS);
        let amounts: Vec<String> = (0..OBSTACLE_LABELS.len() as u32)
            .map(|value| format!("{:?}", Obstacles::from_setting(value)))
            .collect();
        assert_eq!(amounts, OBSTACLE_LABELS);
    }
}
