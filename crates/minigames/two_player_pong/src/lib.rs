pub mod ball;
pub mod bot;
mod collisions;
pub mod config;
pub mod match_point;
pub mod paddles;
mod pong_input;
pub mod score;
pub mod sounds;
mod visuals;

pub use pong_input::PongInput;
pub use visuals::PongVisualsPlugin;

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;

use config::{GOALS_TO_WIN, MAX_GOALS_TO_WIN, MIN_GOALS_TO_WIN};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, has_started};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::network::is_host;
use smocka_shared::session::SessionPhase;

/// The phase a game of Pong is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::TwoPlayerPong);

/// What the session and the menus need to know about Pong. It seats two: with more players
/// here, it's played as a [`Tournament`](smocka_shared::tournament::Tournament).
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Pong",
    summary: "Classic 1v1 paddle duel — first to reach the goal limit wins.",
    goal: "SCORE GOALS!",
    controls_hint: "W / S or Up / Down move paddle",
    min_players: 2,
    max_players: 2,
    thumbnail: "minigames/two_player_pong/thumbnail.png",
    assets: &["minigames/two_player_pong"],
    settings: &[Setting {
        name: "Goals to win",
        min: MIN_GOALS_TO_WIN,
        max: MAX_GOALS_TO_WIN,
        default: GOALS_TO_WIN,
        labels: &[],
    }],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Move up",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Move down",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::TwoPlayerPong.register(INFO, |_| INFO.thumbnail);
}

/// How many goals win a game, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const GOALS_TO_WIN_SETTING: SettingId = SettingId::new(Minigame::TwoPlayerPong, 0);

/// Host only: how the next game of Pong is timed.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PongRules {
    /// How long the paddles and the ball wait before play starts. Defaults to
    /// [`START_COUNTDOWN`]; tests shorten it.
    pub countdown: Duration,
}

impl Default for PongRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
        }
    }
}

/// The order Pong's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum PongSystems {
    /// Move the paddles from this tick's input.
    MovePaddles,
    /// Move the ball and bounce it off the walls and this tick's paddle positions.
    MoveBall,
    /// Count a goal if the ball has left the arena, and serve it again.
    Score,
}

/// Registers two-player Pong's replicated components, input and game logic.
pub struct TwoPlayerPongPlugin;

impl Plugin for TwoPlayerPongPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                PongSystems::MovePaddles,
                PongSystems::MoveBall,
                PongSystems::Score,
            )
                .chain(),
        );
        // Neither the paddles nor the ball move until the countdown is over. Every game counts
        // down, so each match of a tournament does too.
        app.configure_sets(
            FixedUpdate,
            (PongSystems::MovePaddles, PongSystems::MoveBall).distributive_run_if(has_started),
        );
        app.init_resource::<PongRules>();
        app.add_systems(OnEnter(PHASE), start_game.run_if(is_host));

        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            paddles::PaddlePlugin,
            ball::BallPlugin,
            score::ScorePlugin,
            pong_input::PongInputPlugin,
        ));
    }
}

/// Host only: count down to the start of the game (see
/// [`countdown`](smocka_shared::minigames::countdown)).
fn start_game(
    rules: Res<PongRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Pong starts in {} s, on tick {}",
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}
