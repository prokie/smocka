//! Adventure Minigolf: simultaneous 3D miniature golf for 2–8 players across a handcrafted 9-hole
//! adventure course with ramps, banked doglegs, spinning windmills, jump-ramp ponds, sliding
//! gates, pinball bumpers, sand traps, and a castle courtyard. Fewest total strokes wins.

pub mod ball;
pub mod bot;
pub mod config;
pub mod course;
pub mod minigolf_input;
pub mod physics;
pub mod round;
pub mod sounds;
pub mod spectate;
mod visuals;

pub use minigolf_input::{GolfCamera, MinigolfInput};
pub use visuals::MinigolfVisualsPlugin;

use bevy::prelude::*;

use config::{BUMPS_LABELS, DEFAULT_HOLES, MAX_HOLES, MAX_PLAYERS, TIME_LIMIT_LABELS};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase Adventure Minigolf is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Minigolf);

/// What the session and the menus need to know about Adventure Minigolf.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Adventure Minigolf",
    summary: "Simultaneous 3D minigolf across handcrafted courses — fewest strokes wins.",
    goal: "FEWEST PUTTS WINS!",
    controls_hint: "Mouse aim · Hold Left Click to putt · Space overview",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/minigolf/thumbnail.png",
    settings: &[
        Setting {
            name: "Holes",
            min: 1,
            max: MAX_HOLES as u32,
            default: DEFAULT_HOLES as u32,
            labels: &[],
        },
        Setting {
            name: "Ball bumps",
            min: 0,
            max: BUMPS_LABELS.len() as u32 - 1,
            default: 1,
            labels: &BUMPS_LABELS,
        },
        Setting {
            name: "Hole timer",
            min: 0,
            max: TIME_LIMIT_LABELS.len() as u32 - 1,
            default: 1,
            labels: &TIME_LIMIT_LABELS,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Left,
            name: "Aim left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Aim right",
        },
        ControlInfo {
            verb: Verb::Up,
            name: "Tilt camera up",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Tilt camera down",
        },
        ControlInfo {
            verb: Verb::Fire,
            name: "Hold & release to putt",
        },
        ControlInfo {
            verb: Verb::Block,
            name: "Cancel shot",
        },
        ControlInfo {
            verb: Verb::Jump,
            name: "Course overview",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Minigolf.register(INFO, |_| INFO.thumbnail);
}

/// How many holes to play (`1..=9`), picked by the host.
pub const HOLES_SETTING: SettingId = SettingId::new(Minigame::Minigolf, 0);

/// Whether players' balls collide with each other (`0` = Off, `1` = On).
pub const COLLISIONS_SETTING: SettingId = SettingId::new(Minigame::Minigolf, 1);

/// Time limit per hole preset (`0` = 30 s, `1` = 60 s, `2` = 90 s).
pub const TIME_LIMIT_SETTING: SettingId = SettingId::new(Minigame::Minigolf, 2);

/// The order Adventure Minigolf's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum MinigolfSystems {
    /// Charge putts, launch balls, and step 3D course physics.
    Move,
    /// Resolve deterministic ball-to-ball collisions when `Ball bumps` is enabled.
    Bump,
    /// Host only: record hole completions, advance holes, and end the match.
    Finish,
}

/// Registers Adventure Minigolf's replicated components, input, physics and match logic.
pub struct MinigolfPlugin;

impl Plugin for MinigolfPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                MinigolfSystems::Move,
                MinigolfSystems::Bump,
                MinigolfSystems::Finish,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );

        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            round::RoundPlugin,
            ball::BallPlugin,
            minigolf_input::MinigolfInputPlugin,
            physics::PhysicsPlugin,
            spectate::SpectatePlugin,
        ));
    }
}
