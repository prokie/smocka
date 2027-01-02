//! Pong Royale: Pong for 2 to 8 players in a shrinking polygon arena, one player defending each
//! side. Letting the ball into your goal costs a life; lose them all and your side is removed as
//! the arena collapses to the remaining players (down to a 2-goal square for the final 1v1). The
//! last player with lives left wins.
//!
//! Like Pong, the host simulates the ball, and each player predicts their own paddle.

pub mod arena;
pub mod bot;
pub mod config;
pub mod paddles;
pub mod play;
mod royale_input;
pub mod sounds;
mod visuals;

pub use royale_input::RoyaleInput;
pub use visuals::{RoyaleVisualsPlugin, ViewerView};
/// For the menu's tests of where emotes go.
#[doc(hidden)]
pub use visuals::{VIEW_HALF_HEIGHT, paddle_emote_offset};

use std::time::Duration;

use bevy::prelude::*;

use config::{LIVES, MAX_LIVES, MAX_PLAYERS, MIN_LIVES, MIN_PLAYERS, RESHAPE_PAUSE};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, has_started};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase a game of Pong Royale is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::PongRoyale);

/// What the session and the menus need to know about Pong Royale. Up to [`MAX_PLAYERS`] play at
/// once; with more here, the rest watch.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Pong Royale",
    summary: "Defend your wall in a shrinking polygon arena — last survivor wins.",
    goal: "GUARD YOUR WALL!",
    controls_hint: "A / D or Left / Right slide paddle",
    min_players: MIN_PLAYERS,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/pong_royale/thumbnail.png",
    assets: &["minigames/pong_royale", "minigames/two_player_pong"],
    settings: &[Setting {
        name: "Lives",
        min: MIN_LIVES,
        max: MAX_LIVES,
        default: LIVES,
        labels: &[],
    }],
    controls: &[
        ControlInfo {
            verb: Verb::Left,
            name: "Move left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Move right",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::PongRoyale.register(INFO, |_| INFO.thumbnail);
}

/// How many lives each player starts with, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const LIVES_SETTING: SettingId = SettingId::new(Minigame::PongRoyale, 0);

/// Host only: how the next game is timed.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoyaleRules {
    /// How long the paddles and the ball wait before play starts. Defaults to
    /// [`START_COUNTDOWN`]; tests shorten it.
    pub countdown: Duration,
    /// How long play pauses when the polygon shrinks after a knockout or disconnect. Defaults to
    /// [`RESHAPE_PAUSE`]; tests shorten it.
    pub reshape_pause: Duration,
}

impl Default for RoyaleRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            reshape_pause: RESHAPE_PAUSE,
        }
    }
}

/// The order Pong Royale's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum RoyaleSystems {
    /// Move the paddles from this tick's input.
    MovePaddles,
    /// Host only: move the ball, and take a life from whoever let it into their goal.
    MoveBall,
    /// Host only: shrink the arena if a player disconnected, and end the game once one player is
    /// left.
    Finish,
}

/// Registers Pong Royale's replicated components, input and game logic.
pub struct PongRoyalePlugin;

impl Plugin for PongRoyalePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                RoyaleSystems::MovePaddles,
                RoyaleSystems::MoveBall,
                RoyaleSystems::Finish,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        // Neither the paddles nor the ball move until the countdown (and any arena reshape pause)
        // is over.
        app.configure_sets(
            FixedUpdate,
            (RoyaleSystems::MovePaddles, RoyaleSystems::MoveBall)
                .distributive_run_if(has_started)
                .distributive_run_if(play::arena_active),
        );
        app.init_resource::<RoyaleRules>();

        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            paddles::PaddlePlugin,
            play::PlayPlugin,
            royale_input::RoyaleInputPlugin,
        ));
    }
}
