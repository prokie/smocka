use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use crate::controls::{actions, fired};
use crate::minigames::mark_controlled;
use crate::minigames::two_player_pong::paddles::Paddle;

/// The input a player sends each tick to control their paddle.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default, Reflect)]
pub enum PongInput {
    Up,
    Down,
    #[default]
    Idle,
}

impl MapEntities for PongInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl PongInput {
    /// The input for a player moving up, down, both or neither. Both at once stays still.
    pub fn from_actions(up: bool, down: bool) -> Self {
        match (up, down) {
            (true, false) => PongInput::Up,
            (false, true) => PongInput::Down,
            _ => PongInput::Idle,
        }
    }
}

/// Buffers this player's paddle input for the host.
pub struct PongInputPlugin;

impl Plugin for PongInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_pong_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<PongInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<PongInput>,
            >,
        );
        app.add_observer(mark_controlled::<Paddle, PongInput>);
    }
}

/// Only the locally controlled paddle has an [`InputMarker`]; spectators skip this system.
fn buffer_pong_input(
    up: Single<&TriggerState, With<Action<actions::Up>>>,
    down: Single<&TriggerState, With<Action<actions::Down>>>,
    mut paddle: Single<&mut ActionState<PongInput>, With<InputMarker<PongInput>>>,
) {
    paddle.0 = PongInput::from_actions(fired(&up), fired(&down));
}
