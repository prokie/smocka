//! Dodge's arena, player movement and hazard constants. Sizes are in metres, speeds in metres per
//! second, accelerations in metres per second², angles in radians and times in seconds. The floor
//! is at height 0 with the middle of the arena at the origin.

use std::time::Duration;

/// Most players a round of Dodge can seat at once.
pub const MAX_PLAYERS: usize = 8;

/// Hits that knock a player out, unless the host picks another number in the lobby.
pub const DEFAULT_HEARTS: u32 = 3;
/// Fewest hearts the host can pick.
pub const MIN_HEARTS: u32 = 1;
/// Most hearts the host can pick.
pub const MAX_HEARTS: u32 = 5;

/// How long a round lasts at most. With several players left by then, those with the most hearts
/// win.
pub const TIME_LIMIT: Duration = Duration::from_secs(120);

/// Radius of the round platform. A low rim keeps players on it.
pub const ARENA_RADIUS: f32 = 8.0;
/// Radius of the hub in the middle, which players can't walk through or jump over.
pub const HUB_RADIUS: f32 = 1.2;
/// Height of the hub.
pub const HUB_HEIGHT: f32 = 2.0;
/// How far from the middle players start, evenly spread round the hub.
pub const SPAWN_RADIUS: f32 = 5.0;

/// Radius of a player's capsule.
pub const PLAYER_RADIUS: f32 = 0.45;
/// Height of a player's capsule, from feet to top.
pub const PLAYER_HEIGHT: f32 = 1.5;

/// Top running speed.
pub const RUN_SPEED: f32 = 5.5;
/// How fast a player on the ground reaches the speed they want, and stops.
pub const GROUND_ACCELERATION: f32 = 50.0;
/// The same in the air: enough to steer a jump, but a knock carries.
pub const AIR_ACCELERATION: f32 = 18.0;
/// Upward speed as a player jumps. With [`GRAVITY`], a jump lasts 0.76 s and is 1.44 m high.
pub const JUMP_SPEED: f32 = 7.6;
/// How fast players fall.
pub const GRAVITY: f32 = 20.0;
/// How fast a player turns to face where they run (radians per second).
pub const TURN_RATE: f32 = 14.0;

/// How long after a hit a player can't be hit again.
pub const SAFE_AFTER_HIT: Duration = Duration::from_millis(1500);
/// Speed a hit throws a player sideways at.
pub const KNOCK_SPEED: f32 = 6.5;
/// Speed a hit throws a player upwards at.
pub const KNOCK_UP_SPEED: f32 = 4.5;

/// Height of the laser beams above the floor.
pub const LASER_HEIGHT: f32 = 0.45;
/// Radius of a laser beam.
pub const LASER_RADIUS: f32 = 0.08;
/// When each laser arm starts to burn, and which way it points from the first one. The third
/// comes between the other two, for a change of rhythm.
pub const LASER_ARMS: [(f32, f32); 3] = [
    (2.0, 0.0),
    (28.0, std::f32::consts::PI),
    (60.0, std::f32::consts::FRAC_PI_2),
];
/// How long a new laser arm shows before it burns.
pub const LASER_CHARGE_TIME: f32 = 1.5;
/// How fast the lasers turn at first (radians per second).
pub const LASER_START_SPEED: f32 = 1.1;
/// How fast the lasers turn once a round is at its hardest (radians per second).
pub const LASER_TOP_SPEED: f32 = 2.1;

/// Number of cannons, evenly spread round the rim.
pub const CANNON_COUNT: u8 = 8;
/// How far from the middle the cannons stand, outside the rim.
pub const CANNON_RING: f32 = 9.6;
/// Radius of a cannonball.
pub const BALL_RADIUS: f32 = 0.45;
/// Height of a cannonball's middle above the floor. Low enough to jump over, just.
pub const BALL_HEIGHT: f32 = 0.5;
/// How much narrower than it looks a cannonball is, so a graze is let off.
pub const BALL_FORGIVENESS: f32 = 0.1;
/// Cannons closer to their target than this don't fire at it: there would be no time to react.
pub const CANNON_MIN_RANGE: f32 = 6.0;
/// How far past the rim a cannonball falls before it's gone.
pub const BALL_FALL_LENGTH: f32 = 4.0;

/// How far from its middle a bomb's blast reaches.
pub const BLAST_RADIUS: f32 = 1.7;
/// How long a blast can hit someone for.
pub const BLAST_TIME: f32 = 0.12;
/// Radius of a falling bomb.
pub const BOMB_RADIUS: f32 = 0.4;
/// How fast bombs fall.
pub const BOMB_FALL_SPEED: f32 = 13.0;

/// How long into a round it gets as hard as it will.
pub const HARDEST_AFTER: f32 = 80.0;
/// How much sooner everything happens when the host picks a single kind of hazard, to make up for
/// the others.
pub const SOLO_PACE: f32 = 1.8;

/// Hazards the host can pick, in the order of [`HazardChoice`].
pub const HAZARD_LABELS: &[&str] = &["Everything", "Lasers", "Cannons", "Bombs"];

/// Which hazards a round has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HazardChoice {
    #[default]
    Everything,
    Lasers,
    Cannons,
    Bombs,
}

impl HazardChoice {
    /// The choice for `value` of the host's `Hazards` setting.
    pub fn from_setting(value: u32) -> Self {
        match value {
            1 => Self::Lasers,
            2 => Self::Cannons,
            3 => Self::Bombs,
            _ => Self::Everything,
        }
    }

    /// The name the settings screen shows.
    pub fn name(self) -> &'static str {
        HAZARD_LABELS[self as usize]
    }

    /// Whether laser arms sweep the arena.
    pub fn lasers(self) -> bool {
        matches!(self, Self::Everything | Self::Lasers)
    }

    /// Whether cannons fire.
    pub fn cannons(self) -> bool {
        matches!(self, Self::Everything | Self::Cannons)
    }

    /// Whether bombs fall.
    pub fn bombs(self) -> bool {
        matches!(self, Self::Everything | Self::Bombs)
    }

    /// How fast a round with these hazards gets harder: 1, or [`SOLO_PACE`] with only one kind.
    pub fn pace(self) -> f32 {
        if self == Self::Everything {
            1.0
        } else {
            SOLO_PACE
        }
    }
}

/// How often one kind of hazard comes and how much warning it gives, at the start of a round and
/// at its hardest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Barrage {
    /// When the first ones come, if there are other hazards to start with.
    pub first_after: f32,
    /// Time between one lot and the next.
    pub interval: (f32, f32),
    /// How long before each one its target is marked.
    pub warning: (f32, f32),
    /// How many come at once, rounded down.
    pub count: (f32, f32),
}

/// When the first cannons fire, or bombs fall, if there's nothing else to dodge.
pub const SOLO_FIRST_AFTER: f32 = 1.0;
/// Time between the cannonballs, or bombs, that come at once.
pub const STAGGER: f32 = 0.22;

/// How the cannons fire.
pub const CANNONS: Barrage = Barrage {
    first_after: 7.0,
    interval: (2.8, 1.5),
    warning: (1.25, 0.85),
    count: (1.0, 3.6),
};
/// How fast cannonballs fly, at the start of a round and at its hardest.
pub const BALL_SPEED: (f32, f32) = (8.0, 12.5);

/// How fast a knocked-out player's mark moves over the floor: faster than those it's for.
pub const MARK_SPEED: f32 = 9.0;
/// How long a knocked-out player's cannon takes to load after each shot.
pub const CREW_RELOAD: Duration = Duration::from_millis(3500);
/// How long after going out they can fire for the first time: enough to see where they are.
pub const CREW_FIRST_SHOT_AFTER: Duration = Duration::from_millis(1500);

/// How long into a round the first heart to pick up may come, and how long after its time is up the
/// next may.
pub const HEART_FIRST_DELAY: Duration = Duration::from_secs(20);
pub const HEART_INTERVAL: Duration = Duration::from_secs(12);
/// How long a heart is there to pick up.
pub const HEART_LASTS: Duration = Duration::from_secs(8);
/// Radius of a heart to pick up.
pub const HEART_RADIUS: f32 = 0.4;
/// Feet above this pass over a heart.
pub const HEART_REACH_HEIGHT: f32 = 1.0;

/// How the bombs fall.
pub const BOMBS: Barrage = Barrage {
    first_after: 15.0,
    interval: (2.6, 1.4),
    warning: (1.5, 1.05),
    count: (1.0, 4.4),
};

#[cfg(test)]
mod tests {
    use super::{HAZARD_LABELS, HazardChoice};

    #[test]
    fn every_hazard_label_has_its_choice() {
        let names: Vec<&str> = (0..HAZARD_LABELS.len() as u32)
            .map(|value| HazardChoice::from_setting(value).name())
            .collect();
        assert_eq!(names, HAZARD_LABELS);
    }

    #[test]
    fn a_single_kind_of_hazard_is_the_only_one() {
        for (choice, expected) in [
            (HazardChoice::Everything, (true, true, true)),
            (HazardChoice::Lasers, (true, false, false)),
            (HazardChoice::Cannons, (false, true, false)),
            (HazardChoice::Bombs, (false, false, true)),
        ] {
            let has = (choice.lasers(), choice.cannons(), choice.bombs());
            assert_eq!(has, expected, "{choice:?}");
        }
    }
}
