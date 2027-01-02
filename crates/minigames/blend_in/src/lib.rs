//! Blend In: a town square full of people who all look alike. Some of them are players, and nobody
//! knows which. Everyone has secret errands to run among the townsfolk, and each one rings a bell
//! where it's run. Whoever gives themselves away gets pounced on, but pounce on one of the townsfolk
//! and everyone knows who *you* are. Whoever is caught comes back as someone else a moment later.
//! First to enough points wins.
//!
//! Three things keep players hidden:
//! - They move by the same rules as the townsfolk, with the same eight directions and the same speed
//!   (see [`movement`]).
//! - What the host sends everyone about a player's figure is just what it sends about the townsfolk's
//!   (see [`figure`]). An errand is only sent to whoever has to run it.
//! - Emotes pop up in the corner, not over anyone's head.

pub mod arrivals;
pub mod blend_input;
pub mod bot;
pub mod config;
pub mod errands;
pub mod figure;
pub mod movement;
pub mod pounce;
pub mod round;
mod sounds;
pub mod square;
pub mod stroll;
pub mod townsfolk;
mod visuals;

pub use blend_input::BlendInput;
pub use visuals::BlendInVisualsPlugin;

use bevy::prelude::*;

use config::{
    CROWD_LABELS, DEFAULT_CROWD, DEFAULT_POINTS_TO_WIN, MAX_PLAYERS, MAX_POINTS_TO_WIN,
    MIN_POINTS_TO_WIN,
};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase Blend In is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::BlendIn);

/// What the session and the menus need to know about Blend In. Every player in the session plays at
/// once, up to [`MAX_PLAYERS`].
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Blend In",
    summary: "Run secret errands in a crowd of lookalikes, and pounce on whoever isn't one of them.",
    goal: "ACT NATURAL!",
    controls_hint: "WASD walk · Space pounce",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/blend_in/thumbnail.png",
    assets: &["minigames/blend_in"],
    settings: &[
        Setting {
            name: "Points to win",
            min: MIN_POINTS_TO_WIN,
            max: MAX_POINTS_TO_WIN,
            default: DEFAULT_POINTS_TO_WIN,
            labels: &[],
        },
        Setting {
            name: "Crowd",
            min: 0,
            max: (CROWD_LABELS.len() - 1) as u32,
            default: DEFAULT_CROWD,
            labels: CROWD_LABELS,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Walk up",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Walk down",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Walk left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Walk right",
        },
        ControlInfo {
            verb: Verb::Dash,
            name: "Pounce",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::BlendIn.register(INFO, |_| INFO.thumbnail);
}

/// How many points win, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const POINTS_SETTING: SettingId = SettingId::new(Minigame::BlendIn, 0);
/// How many townsfolk there are, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings) and [`crowd_size`](config::crowd_size)).
pub const CROWD_SETTING: SettingId = SettingId::new(Minigame::BlendIn, 1);

/// The order Blend In's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum BlendInSystems {
    /// Decide what the townsfolk do.
    Think,
    /// Walk, pounce and squeeze past each other.
    Move,
    /// Knock over whoever a pounce has reached.
    Catch,
    /// See who's running their errand, and who's done.
    Errands,
    /// Let newcomers in and townsfolk out.
    Arrive,
    /// Take away those who were knocked over, and end the round.
    Finish,
}

/// Registers Blend In's replicated components, input, movement, townsfolk and round logic.
pub struct BlendInPlugin;

impl Plugin for BlendInPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                BlendInSystems::Think,
                BlendInSystems::Move,
                BlendInSystems::Catch,
                BlendInSystems::Errands,
                BlendInSystems::Arrive,
                BlendInSystems::Finish,
            )
                .chain(),
        );
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            blend_input::BlendInputPlugin,
            figure::FigurePlugin,
            townsfolk::TownsfolkPlugin,
            movement::MovementPlugin,
            pounce::PouncePlugin,
            errands::ErrandsPlugin,
            arrivals::ArrivalsPlugin,
            round::RoundPlugin,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::config::crowd_size;
    use super::{CROWD_SETTING, POINTS_SETTING};

    #[test]
    fn settings_are_in_blend_ins_info() {
        crate::register();
        let points = POINTS_SETTING.setting();
        assert_eq!(points.name, "Points to win");
        assert_eq!(points.default, 10);

        let crowd = CROWD_SETTING.setting();
        assert_eq!(crowd.name, "Crowd");
        assert_eq!(crowd.label(crowd.default), "Medium");
        let sizes: Vec<usize> = (crowd.min..=crowd.max).map(crowd_size).collect();
        assert!(sizes.is_sorted_by(|a, b| a < b), "{sizes:?}");
    }
}
