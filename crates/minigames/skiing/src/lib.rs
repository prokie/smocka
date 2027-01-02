//! The skiing minigame, in 3D: a race down a mountain between two or more players, on a slope
//! that's new every time. Skiers steer round trees and rocks, jump logs, take ramps, go through
//! gates for speed and shove each other off their line, with an avalanche coming down behind them.
//! First over the line wins; those who don't get there are placed by how far they got.
//!
//! The host picks only a seed (see [`slope`]), and every peer builds the same mountain from it. The
//! host simulates the skiers, and everyone in the run predicts all of them (see [`bumps`]). How
//! it's drawn and heard is local to each peer.

pub mod bot;
pub mod bumps;
pub mod config;
mod moments;
pub mod movement;
pub mod run;
mod ski_input;
pub mod skier;
pub mod slope;
mod sounds;
mod visuals;

pub use ski_input::SkiInput;
pub use visuals::SkiingVisualsPlugin;

use bevy::prelude::*;

use config::{AVALANCHE_LABELS, LENGTH_LABELS, MAX_PLAYERS, OBSTACLE_LABELS, Obstacles, RunLength};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase a run is skied in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Skiing);

/// What the session and the menus need to know about skiing.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Skiing",
    summary: "Carve downhill through the forest ahead of an avalanche — first down wins.",
    goal: "SKI TO THE BOTTOM!",
    controls_hint: "A / D carve · W tuck · S brake · Space jump",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/skiing/thumbnail.png",
    assets: &["minigames/skiing"],
    settings: &[
        Setting {
            name: "Run",
            min: 0,
            max: LENGTH_LABELS.len() as u32 - 1,
            default: RunLength::Medium as u32,
            labels: LENGTH_LABELS,
        },
        Setting {
            name: "Obstacles",
            min: 0,
            max: OBSTACLE_LABELS.len() as u32 - 1,
            default: Obstacles::Some as u32,
            labels: OBSTACLE_LABELS,
        },
        Setting {
            name: "Avalanche",
            min: 0,
            max: AVALANCHE_LABELS.len() as u32 - 1,
            default: 1,
            labels: AVALANCHE_LABELS,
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
        ControlInfo {
            verb: Verb::Throttle,
            name: "Tuck (faster)",
        },
        ControlInfo {
            verb: Verb::Brake,
            name: "Brake",
        },
        ControlInfo {
            verb: Verb::Jump,
            name: "Jump",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Skiing.register(INFO, |_| INFO.thumbnail);
}

/// How long the run is, picked by the host (see [`RunLength::from_setting`]).
pub const LENGTH_SETTING: SettingId = SettingId::new(Minigame::Skiing, 0);
/// How much is in the way, picked by the host (see [`Obstacles::from_setting`]).
pub const OBSTACLES_SETTING: SettingId = SettingId::new(Minigame::Skiing, 1);
/// Whether there's an avalanche, picked by the host: 0 for none.
pub const AVALANCHE_SETTING: SettingId = SettingId::new(Minigame::Skiing, 2);

/// The order skiing's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum SkiingSystems {
    /// Move the skiers from this tick's input.
    Move,
    /// Push touching skiers apart.
    Bump,
    /// Host only: who finished, and who the avalanche reached, from where they ended up.
    Judge,
    /// Host only: end the run when it's over.
    Finish,
}

/// Registers skiing's replicated components, input and game logic.
pub struct SkiingPlugin;

impl Plugin for SkiingPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                SkiingSystems::Move,
                SkiingSystems::Bump,
                SkiingSystems::Judge,
                SkiingSystems::Finish,
            )
                .chain(),
        );

        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            slope::SlopePlugin,
            skier::SkierPlugin,
            ski_input::SkiInputPlugin,
            run::RunPlugin,
            movement::MovementPlugin,
            bumps::BumpPlugin,
        ));
    }
}
