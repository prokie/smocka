//! 3D Shooter: a first-person paint-ball arena with raised platforms, ramps and cover.

pub mod arena;
pub mod body;
pub mod config;
pub mod movement;
pub mod round;
pub mod shooter_input;
pub mod shots;
mod visuals;

pub use shooter_input::{LookAngles, ShooterInput};
pub use visuals::Shooter3dVisualsPlugin;

use bevy::prelude::*;

use super::countdown::has_started;
use super::{Minigame, MinigameInfo};
use crate::controls::{ControlInfo, Verb};
use crate::session::SessionPhase;

/// The phase 3D Shooter is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Shooter3d);

/// What the session and the menus need to know about 3D Shooter. Everyone plays, up to one player
/// per spawn point.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "3D Shooter",
    min_players: 2,
    max_players: arena::COURTYARD.spawns.len(),
    thumbnail: arena::COURTYARD.thumbnail,
    settings: &[],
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

/// The order 3D Shooter's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum Shooter3dSystems {
    /// Walk, jump and slide players from this tick's input.
    Move,
    /// Spawn paint balls for players firing this tick.
    Fire,
    /// Step paint balls and resolve wall and player hits.
    MoveBalls,
    /// Respawn knocked-out players once their delay is up.
    Respawn,
    /// End the round on target knockouts, clock expiry, or abandonment.
    Finish,
}

/// Registers 3D Shooter's arena colliders, replicated player bodies, input, movement and round
/// lifecycle.
pub struct Shooter3dPlugin;

impl Plugin for Shooter3dPlugin {
    fn build(&self, app: &mut App) {
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            arena::ArenaPlugin,
            body::BodyPlugin,
            shooter_input::ShooterInputPlugin,
            movement::MovementPlugin,
            shots::ShotsPlugin,
            round::RoundPlugin,
        ));
        app.configure_sets(
            FixedUpdate,
            (
                Shooter3dSystems::Move,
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
            (Shooter3dSystems::Move, Shooter3dSystems::Fire).distributive_run_if(has_started),
        );
    }
}
