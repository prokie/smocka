//! What the minigames' bots have in common: working the controls, moving about, and seeing what
//! goes on.
//!
//! Each minigame's bot is in its own crate. The game adds them all, and runs the bots.

pub mod look;
pub mod map;
pub mod senses;
pub mod terrain;

use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;

use crate::minigames::Minigame;
use crate::session::SessionPhase;

/// The systems that work a minigame's controls for a bot. After the minigame's own input systems,
/// so theirs don't overwrite it, and before Lightyear stores the input and sends it. Not while
/// replaying ticks: those reuse the inputs that were stored for them.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Playing;

/// Have `systems` work the controls of `game` on every tick it's played.
pub fn play<M>(
    app: &mut App,
    game: Minigame,
    systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
) {
    let systems: ScheduleConfigs<ScheduleSystem> = systems.into_configs();
    app.add_systems(
        FixedPreUpdate,
        systems
            .in_set(Playing)
            .run_if(in_state(SessionPhase::Playing(game))),
    );
}
