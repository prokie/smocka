//! Curve Fever: every player steers a continuously growing neon line leaving random gaps behind
//! it, grabbing power-ups and trying to box rivals into walls or trails. Every crash awards +1
//! point to every curve still alive; most points across the match wins.

pub mod bot;
pub mod config;
pub mod curve;
pub mod curve_input;
pub mod powerups;
pub mod round;
mod sounds;
pub mod trails;
mod visuals;

pub use curve_input::CurveInput;
pub use visuals::CurveFeverVisualsPlugin;

use bevy::prelude::*;

use config::{
    DEFAULT_ROUNDS, MAX_PLAYERS, MAX_ROUNDS, MIN_ROUNDS, POWERUPS_DEFAULT, POWERUPS_LABELS,
    ROUND_END_DEFAULT, ROUND_END_LABELS, SPEED_DEFAULT, SPEED_LABELS,
};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase a match of Curve Fever is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::CurveFever);

/// What the session and the menus need to know about Curve Fever. Every player in the session
/// plays at once, up to [`MAX_PLAYERS`].
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Curve Fever",
    summary: "Steer a glowing trail, grab power-ups, and outlast every crash.",
    goal: "DON'T CRASH!",
    controls_hint: "A / D or Left / Right steer",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/curvefever/thumbnail.png",
    assets: &["minigames/curvefever"],
    settings: &[
        Setting {
            name: "Speed",
            min: 0,
            max: (SPEED_LABELS.len() - 1) as u32,
            default: SPEED_DEFAULT,
            labels: SPEED_LABELS,
        },
        Setting {
            name: "Power-ups",
            min: 0,
            max: (POWERUPS_LABELS.len() - 1) as u32,
            default: POWERUPS_DEFAULT,
            labels: POWERUPS_LABELS,
        },
        Setting {
            name: "Rounds",
            min: MIN_ROUNDS,
            max: MAX_ROUNDS,
            default: DEFAULT_ROUNDS,
            labels: &[],
        },
        Setting {
            name: "Round end",
            min: 0,
            max: (ROUND_END_LABELS.len() - 1) as u32,
            default: ROUND_END_DEFAULT,
            labels: ROUND_END_LABELS,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Left,
            name: "Turn left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Turn right",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::CurveFever.register(INFO, |_| INFO.thumbnail);
}

/// Curve speed setting picked by the host (`Slow`, `Normal`, `Fast`).
pub const SPEED_SETTING: SettingId = SettingId::new(Minigame::CurveFever, 0);
/// Power-up frequency picked by the host (`Off`, `Normal`, `Chaos`).
pub const POWERUPS_SETTING: SettingId = SettingId::new(Minigame::CurveFever, 1);
/// How many rounds a game of Curve Fever plays, picked by the host.
pub const ROUNDS_SETTING: SettingId = SettingId::new(Minigame::CurveFever, 2);
/// Whether a round ends at the last alive curve (`Last alive`) or keeps going until every curve
/// crashes (`All crash`).
pub const ROUND_END_SETTING: SettingId = SettingId::new(Minigame::CurveFever, 3);

/// The order Curve Fever's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum CurveFeverSystems {
    /// Advance every alive curve forward along its steering input.
    Move,
    /// Spawn floor power-ups and let alive curves collect them.
    Powerups,
    /// Check wall, trail and head-on crashes, and record newly laid trail segments.
    TrailsAndHits,
    /// Award survival points for crashes, advance rounds, and end the match.
    Finish,
}

/// Registers Curve Fever's replicated components, input, trail channel, power-ups and round logic.
pub struct CurveFeverPlugin;

impl Plugin for CurveFeverPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                CurveFeverSystems::Move,
                CurveFeverSystems::Powerups,
                CurveFeverSystems::TrailsAndHits,
                CurveFeverSystems::Finish,
            )
                .chain(),
        );
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            curve_input::CurveInputPlugin,
            curve::CurvePlugin,
            powerups::PowerupsPlugin,
            trails::TrailsPlugin,
            round::CurveRoundPlugin,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{POWERUPS_SETTING, ROUND_END_SETTING, ROUNDS_SETTING, SPEED_SETTING};

    #[test]
    fn settings_are_in_curve_fevers_info() {
        crate::register();
        let speed = SPEED_SETTING.setting();
        assert_eq!(speed.name, "Speed");
        assert_eq!(speed.label(speed.default), "Normal");

        let powerups = POWERUPS_SETTING.setting();
        assert_eq!(powerups.name, "Power-ups");
        assert_eq!(powerups.label(powerups.default), "Normal");

        let rounds = ROUNDS_SETTING.setting();
        assert_eq!(rounds.name, "Rounds");
        assert_eq!(rounds.min, 1);
        assert!(rounds.default >= rounds.min && rounds.default <= rounds.max);

        let round_end = ROUND_END_SETTING.setting();
        assert_eq!(round_end.name, "Round end");
        assert_eq!(round_end.label(round_end.default), "Last alive");
        assert_eq!(round_end.label(1), "All crash");
    }
}
