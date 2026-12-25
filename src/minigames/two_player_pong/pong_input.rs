use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use crate::controls::{AnalogAxis, actions, strength};
use crate::minigames::mark_controlled;
use crate::minigames::two_player_pong::paddles::Paddle;

/// The input a player sends each tick to control their paddle (`+1.0` up, `-1.0` down).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct PongInput {
    pub y: AnalogAxis,
}

impl MapEntities for PongInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl PongInput {
    pub const UP: Self = Self {
        y: AnalogAxis::FULL,
    };
    pub const DOWN: Self = Self {
        y: AnalogAxis::NEG_FULL,
    };
    pub const IDLE: Self = Self {
        y: AnalogAxis::ZERO,
    };

    /// The input for a player moving up, down, both or neither. Both at once stays still.
    pub fn from_actions(up: bool, down: bool) -> Self {
        Self {
            y: AnalogAxis::from_actions(up, down),
        }
    }

    /// Build an input from analog up/down strengths in `[0.0, 1.0]`.
    pub fn from_analog(up: f32, down: f32) -> Self {
        Self {
            y: AnalogAxis::from_strengths(up, down),
        }
    }

    /// Vertical movement factor in `[-1.0, 1.0]`.
    pub fn direction(self) -> f32 {
        self.y.as_f32()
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
    up: Single<(&Action<actions::Up>, &TriggerState)>,
    down: Single<(&Action<actions::Down>, &TriggerState)>,
    mut paddle: Single<&mut ActionState<PongInput>, With<InputMarker<PongInput>>>,
) {
    paddle.0 = PongInput::from_analog(strength(up.0, up.1), strength(down.0, down.1));
}
