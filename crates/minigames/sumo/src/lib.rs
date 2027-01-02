//! Sumo: real sumo wrestling on a shrinking *dohyō*. Players move in any direction, clash belly to
//! belly, and unleash committed Sumo Charges to shove rivals out of the ring; the last wrestler
//! inside wins. Whoever is out throws cushions at those who aren't.

pub mod bot;
pub mod bumps;
pub mod config;
pub mod cushions;
pub mod round;
mod sounds;
pub mod sumo_input;
mod visuals;
pub mod wrestler;

pub use sumo_input::SumoInput;
pub use visuals::SumoVisualsPlugin;

use bevy::prelude::*;

use config::{
    DEFAULT_ROUNDS, MAX_PLAYERS, MAX_ROUNDS, MIN_ROUNDS, SHRINK_DELAY_DEFAULT, SHRINK_DELAY_LABELS,
    SHRINK_SPEED_DEFAULT, SHRINK_SPEED_LABELS,
};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase a round of Sumo is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Sumo);

/// What the session and the menus need to know about Sumo. Every player in the session plays at
/// once, up to [`MAX_PLAYERS`].
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Sumo",
    summary: "Knock rivals off the shrinking ring — those who are out throw cushions.",
    goal: "SHOVE THEM OUT!",
    controls_hint: "WASD move · Space charge bash",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/sumo/thumbnail.png",
    assets: &["minigames/sumo"],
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
            verb: Verb::Up,
            name: "Move up",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Move down",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Move left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Move right",
        },
        ControlInfo {
            verb: Verb::Dash,
            name: "Sumo charge",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Sumo.register(INFO, |_| INFO.thumbnail);
}

/// How fast the platform shrinks, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const SHRINK_SPEED_SETTING: SettingId = SettingId::new(Minigame::Sumo, 0);
/// How long the platform waits before it starts shrinking, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const SHRINK_DELAY_SETTING: SettingId = SettingId::new(Minigame::Sumo, 1);
/// How many rounds a game of Sumo plays, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const ROUNDS_SETTING: SettingId = SettingId::new(Minigame::Sumo, 2);

/// The order Sumo's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum SumoSystems {
    /// Move every wrestler from this tick's input.
    Move,
    /// Throw cushions from beside the ring, and shove the wrestlers near those that land.
    Throw,
    /// Separate touching wrestlers and shove them apart on impact.
    Bump,
    /// Shrink the ring, eliminate wrestlers forced outside the edge, and end the round once at
    /// most one remains, or seat those who went out beside the ring.
    Finish,
}

/// Registers Sumo's replicated components, input, physics and round logic.
pub struct SumoPlugin;

impl Plugin for SumoPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                SumoSystems::Move,
                SumoSystems::Throw,
                SumoSystems::Bump,
                SumoSystems::Finish,
            )
                .chain(),
        );
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            sumo_input::SumoInputPlugin,
            wrestler::SumoWrestlerPlugin,
            bumps::SumoBumpPlugin,
            round::SumoRoundPlugin,
            cushions::CushionPlugin,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{ROUNDS_SETTING, SHRINK_DELAY_SETTING, SHRINK_SPEED_SETTING};

    #[test]
    fn settings_are_in_sumos_info() {
        crate::register();
        let shrink = SHRINK_SPEED_SETTING.setting();
        assert_eq!(shrink.name, "Ring shrink");
        assert_eq!(shrink.label(shrink.default), "Normal");

        let delay = SHRINK_DELAY_SETTING.setting();
        assert_eq!(delay.name, "Shrink delay");
        assert_eq!(delay.label(delay.default), "15 s");

        let rounds = ROUNDS_SETTING.setting();
        assert_eq!(rounds.name, "Rounds");
        assert_eq!(rounds.min, 1);
        assert!(rounds.default >= rounds.min && rounds.default <= rounds.max);
    }
}
