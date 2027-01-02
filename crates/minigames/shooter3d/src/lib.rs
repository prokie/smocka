//! 3D Shooter: a first-person free-for-all or team paint-ball arena with raised platforms, ramps
//! and cover, and better guns to fight over.

pub mod arena;
pub mod body;
pub mod bot;
pub mod config;
pub mod movement;
pub mod pickups;
pub mod round;
pub mod shooter_input;
pub mod shots;
pub mod sounds;
pub mod spectate;
pub mod team;
mod visuals;

pub use shooter_input::{LookAngles, ShooterInput};
pub use visuals::Shooter3dVisualsPlugin;

use bevy::prelude::*;

use arena::ArenaId;
use config::{
    KNOCKOUTS_TO_WIN, MAX_KNOCKOUTS_TO_WIN, MAX_TIME_LIMIT_MINUTES, MIN_KNOCKOUTS_TO_WIN,
    MIN_TIME_LIMIT_MINUTES, TIME_LIMIT_LABELS, TIME_LIMIT_MINUTES,
};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::countdown::has_started;
use smocka_shared::minigames::settings::{Setting, SettingId, SettingValues};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;
use team::Shooter3dMode;

/// The phase 3D Shooter is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Shooter3d);

/// What the session and the menus need to know about 3D Shooter. Everyone plays, up to one player
/// per spawn point.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "3D Shooter",
    summary: "First-person 3D paintball arena — first to the knockout goal wins.",
    goal: "SPLAT THEM ALL!",
    controls_hint: "WASD move · Space jump · Mouse aim & shoot",
    min_players: 2,
    max_players: arena::COURTYARD.spawns.len(),
    // The default arena's: see `thumbnail`.
    thumbnail: arena::COURTYARD.thumbnail,
    assets: &["minigames/shooter3d", "minigames/shootout"],
    settings: &[
        Setting {
            name: "Knockouts to win",
            min: MIN_KNOCKOUTS_TO_WIN,
            max: MAX_KNOCKOUTS_TO_WIN,
            default: KNOCKOUTS_TO_WIN,
            labels: &[],
        },
        Setting {
            name: "Time limit",
            min: MIN_TIME_LIMIT_MINUTES,
            max: MAX_TIME_LIMIT_MINUTES,
            default: TIME_LIMIT_MINUTES,
            labels: &TIME_LIMIT_LABELS,
        },
        Setting {
            name: "Mode",
            min: 0,
            max: Shooter3dMode::ALL.len() as u32 - 1,
            default: Shooter3dMode::FreeForAll as u32,
            labels: &Shooter3dMode::NAMES,
        },
        Setting {
            name: "Arena",
            min: 0,
            max: ArenaId::ALL.len() as u32 - 1,
            default: ArenaId::Courtyard as u32,
            labels: &ArenaId::NAMES,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Move forward",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Move back",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Strafe left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Strafe right",
        },
        ControlInfo {
            verb: Verb::Jump,
            name: "Jump",
        },
        ControlInfo {
            verb: Verb::Fire,
            name: "Fire",
        },
    ],
};

/// Registers this minigame's [`INFO`] and [`thumbnail`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Shooter3d.register(INFO, thumbnail);
}

/// How many knockouts win a round, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const KNOCKOUTS_TO_WIN_SETTING: SettingId = SettingId::new(Minigame::Shooter3d, 0);

/// Round time limit in minutes, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const TIME_LIMIT_SETTING: SettingId = SettingId::new(Minigame::Shooter3d, 1);

/// Whether 3D Shooter is free-for-all or team mode, picked by the host (see
/// [`Shooter3dMode::from_setting`]).
pub const MODE_SETTING: SettingId = SettingId::new(Minigame::Shooter3d, 2);

/// Which arena the round is played on, picked by the host: an index in [`ArenaId::ALL`] (see
/// [`ArenaId::from_setting`]).
pub const ARENA_SETTING: SettingId = SettingId::new(Minigame::Shooter3d, 3);

/// 3D Shooter's picture on its lobby tile and setup screen with `settings` picked: the picked
/// arena's preview.
pub fn thumbnail(settings: &SettingValues) -> &'static str {
    ArenaId::from_setting(settings.get(ARENA_SETTING))
        .layout()
        .thumbnail
}

/// The order 3D Shooter's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum Shooter3dSystems {
    /// Walk, jump and slide players from this tick's input.
    Move,
    /// Stock the weapon pads, and hand their weapons to whoever stands on them.
    Pickups,
    /// Spawn paint balls for players firing this tick.
    Fire,
    /// Step paint balls and resolve wall and player hits.
    MoveBalls,
    /// Take knocked-out players' weapons, and respawn them once their delay is up.
    Respawn,
    /// End the round on target knockouts, clock expiry, or abandonment.
    Finish,
}

/// Registers 3D Shooter's arena colliders, replicated player bodies, input, movement, round
/// lifecycle and who spectators watch.
pub struct Shooter3dPlugin;

impl Plugin for Shooter3dPlugin {
    fn build(&self, app: &mut App) {
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            arena::ArenaPlugin,
            team::Shooter3dTeamPlugin,
            body::BodyPlugin,
            shooter_input::ShooterInputPlugin,
            movement::MovementPlugin,
            shots::ShotsPlugin,
            pickups::PickupsPlugin,
            round::RoundPlugin,
            spectate::SpectatePlugin,
        ));
        app.configure_sets(
            FixedUpdate,
            (
                Shooter3dSystems::Move,
                Shooter3dSystems::Pickups,
                Shooter3dSystems::Fire,
                Shooter3dSystems::MoveBalls,
                Shooter3dSystems::Respawn,
                Shooter3dSystems::Finish,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.configure_sets(
            FixedUpdate,
            (
                Shooter3dSystems::Move,
                Shooter3dSystems::Pickups,
                Shooter3dSystems::Fire,
            )
                .distributive_run_if(has_started),
        );
    }
}
