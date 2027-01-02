//! Mimic: everyone hears a sound (a siren, a rooster, a doorbell...), then everyone records
//! themselves copying it, all at once. The host scores each attempt for how close it sounds, and
//! everyone hears every attempt with its score. Points add up over the rounds.
//!
//! Played with a microphone and no controls. A player without one still plays along, scoring
//! nothing.

pub mod analysis;
pub mod audio;
pub mod bot;
pub mod config;
pub mod microphone;
mod panel;
pub mod picture;
mod resample;
pub mod round;
mod stage;
mod visuals;
pub mod voice;

pub use visuals::{MimicVisualsPlugin, headline};

use bevy::prelude::*;

use config::{DEFAULT_ROUNDS, MAX_PLAYERS, MAX_ROUNDS, MIN_ROUNDS};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase a game of Mimic is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Mimic);

/// What the session and the menus need to know about Mimic. Every player in the session plays at
/// once, up to [`MAX_PLAYERS`].
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Mimic",
    summary: "Listen to a mystery sound and mimic it — closest voice wins.",
    goal: "",
    controls_hint: "Microphone — listen, then record your best impression",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/mimic/thumbnail.png",
    assets: &["minigames/mimic", "avatars"],
    settings: &[Setting {
        name: "Rounds",
        min: MIN_ROUNDS,
        max: MAX_ROUNDS,
        default: DEFAULT_ROUNDS,
        labels: &[],
    }],
    controls: &[],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Mimic.register(INFO, |_| INFO.thumbnail);
}

/// How many rounds a game of Mimic plays, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const ROUNDS_SETTING: SettingId = SettingId::new(Minigame::Mimic, 0);

/// Registers Mimic's replicated round, messages and round logic.
pub struct MimicPlugin;

impl Plugin for MimicPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(round::MimicRoundPlugin);
    }
}

#[cfg(test)]
mod tests {
    use super::ROUNDS_SETTING;

    #[test]
    fn the_rounds_setting_is_in_mimics_info() {
        crate::register();
        let rounds = ROUNDS_SETTING.setting();
        assert_eq!(rounds.name, "Rounds");
        assert!(rounds.default >= rounds.min && rounds.default <= rounds.max);
    }
}
