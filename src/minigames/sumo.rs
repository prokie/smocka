//! Sumo: racing's car-bump physics on a round platform that shrinks over time. Every player drives
//! a car and tries to shove the others off the edge; the last car still on the platform wins.

pub mod bumps;
pub mod car;
pub mod config;
pub mod round;
mod sounds;
pub mod sumo_input;
mod visuals;

pub use sumo_input::SumoInput;
pub use visuals::SumoVisualsPlugin;

use bevy::prelude::*;

use super::settings::{Setting, SettingId};
use super::{Minigame, MinigameInfo};
use crate::controls::{ControlInfo, Verb};
use crate::session::SessionPhase;
use config::{
    DEFAULT_ROUNDS, MAX_PLAYERS, MAX_ROUNDS, MIN_ROUNDS, SHRINK_DELAY_DEFAULT, SHRINK_DELAY_LABELS,
    SHRINK_SPEED_DEFAULT, SHRINK_SPEED_LABELS,
};

/// The phase a round of Sumo is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Sumo);

/// What the session and the menus need to know about Sumo. Every player in the session plays at
/// once, up to [`MAX_PLAYERS`].
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Sumo",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/sumo/thumbnail.png",
    settings: &[
        Setting {
            name: "Ring shrink",
            min: 0,
            max: (SHRINK_SPEED_LABELS.len() - 1) as u32,
            default: SHRINK_SPEED_DEFAULT,
            labels: SHRINK_SPEED_LABELS,
        },
        Setting {
            name: "Shrink delay",
            min: 0,
            max: (SHRINK_DELAY_LABELS.len() - 1) as u32,
            default: SHRINK_DELAY_DEFAULT,
            labels: SHRINK_DELAY_LABELS,
        },
        Setting {
            name: "Rounds",
            min: MIN_ROUNDS,
            max: MAX_ROUNDS,
            default: DEFAULT_ROUNDS,
            labels: &[],
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Throttle,
            name: "Accelerate",
        },
        ControlInfo {
            verb: Verb::Brake,
            name: "Brake/reverse",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Steer left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Steer right",
        },
        ControlInfo {
            verb: Verb::Dash,
            name: "Ram dash",
        },
    ],
};

/// How fast the platform shrinks, picked by the host (see [`settings`](super::settings)).
pub const SHRINK_SPEED_SETTING: SettingId = SettingId::new(Minigame::Sumo, 0);
/// How long the platform waits before it starts shrinking, picked by the host (see
/// [`settings`](super::settings)).
pub const SHRINK_DELAY_SETTING: SettingId = SettingId::new(Minigame::Sumo, 1);
/// How many rounds a game of Sumo plays, picked by the host (see [`settings`](super::settings)).
pub const ROUNDS_SETTING: SettingId = SettingId::new(Minigame::Sumo, 2);

/// The order Sumo's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum SumoSystems {
    /// Drive every car from this tick's input.
    Drive,
    /// Push touching cars apart and bounce them off each other.
    Bump,
    /// Shrink the platform, knock out cars beyond its edge, and end the round once at most one
    /// car remains.
    Finish,
}

/// Registers Sumo's replicated components, input, physics and round logic.
pub struct SumoPlugin;

impl Plugin for SumoPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (SumoSystems::Drive, SumoSystems::Bump, SumoSystems::Finish).chain(),
        );
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            sumo_input::SumoInputPlugin,
            car::SumoCarPlugin,
            bumps::SumoBumpPlugin,
            round::SumoRoundPlugin,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{ROUNDS_SETTING, SHRINK_DELAY_SETTING, SHRINK_SPEED_SETTING};

    #[test]
    fn settings_are_in_sumos_info() {
        let shrink = SHRINK_SPEED_SETTING.setting();
        assert_eq!(shrink.name, "Ring shrink");
        assert_eq!(shrink.label(shrink.default), "Normal");

        let delay = SHRINK_DELAY_SETTING.setting();
        assert_eq!(delay.name, "Shrink delay");
        assert_eq!(delay.label(delay.default), "15s");

        let rounds = ROUNDS_SETTING.setting();
        assert_eq!(rounds.name, "Rounds");
        assert_eq!(rounds.min, 1);
        assert!(rounds.default >= rounds.min && rounds.default <= rounds.max);
    }
}
