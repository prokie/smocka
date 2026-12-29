#[cfg(feature = "dev")]
pub mod balance;
pub mod bots;
pub mod logging;
pub mod menu;
pub mod minigames;
pub mod music;
#[cfg(feature = "dev")]
pub mod shots;
#[cfg(feature = "dev")]
pub mod speed;
#[cfg(feature = "dev")]
pub mod thumbnails;
pub mod window_icon;

#[cfg(not(feature = "dev"))]
pub use smocka_shared::embedded_assets;
pub use smocka_shared::{
    app_state, avatars, camera, config, controls, display, emotes, network, party, physics,
    players, profile, session, shuffle_bag, sound, standings, tournament, ui, updater,
};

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
