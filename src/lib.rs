pub mod app_state;
pub mod avatars;
pub mod bots;
pub mod camera;
pub mod config;
pub mod controls;
pub mod display;
#[cfg(not(feature = "dev"))]
pub mod embedded_assets;
pub mod emotes;
pub mod logging;
pub mod menu;
pub mod minigames;
pub mod music;
pub mod network;
pub mod party;
pub mod physics;
pub mod players;
pub mod profile;
pub mod session;
pub mod shuffle_bag;
pub mod sound;
pub mod standings;
pub mod tournament;
pub mod ui;
pub mod updater;
pub mod window_icon;

use bevy::prelude::*;

pub struct SmockaPlugin;

impl Plugin for SmockaPlugin {
    fn build(&self, app: &mut App) {
        // For apps built without `main`, such as the tests' and each bot's own. It must come before
        // the plugins, which read it.
        minigames::register_all();
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            network::NetworkPlugin,
            physics::PhysicsPlugin,
            app_state::AppStatePlugin,
            players::PlayersPlugin,
            session::SessionPlugin,
            standings::StandingsPlugin,
            tournament::TournamentPlugin,
            party::PartyPlugin,
            // Before the minigames, which read its input actions.
            controls::ControlsPlugin,
            minigames::MinigamesPlugin,
            emotes::EmotesPlugin,
            bots::CrewPlugin,
        ));
    }
}
