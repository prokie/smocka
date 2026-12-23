use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::InputConfig;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::car::Car;
use crate::controls::{actions, fired};
use crate::minigames::mark_controlled;

/// What a player is doing with their car this tick.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct RacingInput {
    pub throttle: bool,
    /// Slows down, then reverses once stopped.
    pub brake: bool,
    /// `1` steers left (anticlockwise), `-1` right, `0` straight. Anything else counts as the
    /// nearest of those.
    pub steer: i8,
}

impl MapEntities for RacingInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl RacingInput {
    /// The input for a player doing these actions. Steering both ways at once goes straight.
    pub fn from_actions(throttle: bool, brake: bool, left: bool, right: bool) -> Self {
        Self {
            throttle,
            brake,
            steer: i8::from(left) - i8::from(right),
        }
    }
}

/// Buffers this player's driving, and has the host pass every driver's input on to the others, who
/// predict every car (see [`bumps`](super::bumps)).
pub struct RacingInputPlugin;

impl Plugin for RacingInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_racing_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<RacingInput> {
            config: InputConfig {
                rebroadcast_inputs: true,
                ..default()
            },
        });
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<RacingInput>,
            >,
        );
        app.add_observer(mark_controlled::<Car, RacingInput>);
    }
}

/// Only the locally controlled car has an [`InputMarker`]; without one this system is skipped.
fn buffer_racing_input(
    throttle: Single<&TriggerState, With<Action<actions::Throttle>>>,
    brake: Single<&TriggerState, With<Action<actions::Brake>>>,
    left: Single<&TriggerState, With<Action<actions::Left>>>,
    right: Single<&TriggerState, With<Action<actions::Right>>>,
    mut car: Single<&mut ActionState<RacingInput>, With<InputMarker<RacingInput>>>,
) {
    car.0 = RacingInput::from_actions(fired(&throttle), fired(&brake), fired(&left), fired(&right));
}
