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
use smocka_shared::controls::{AnalogAxis, actions, fired, strength};
use smocka_shared::minigames::mark_controlled;

/// What a player is doing with their car this tick.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct RacingInput {
    pub throttle: bool,
    /// Slows down, then reverses once stopped.
    pub brake: bool,
    /// Analog steering: `+1.0` full left (anticlockwise), `-1.0` full right, `0.0` straight.
    pub steer: AnalogAxis,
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
            steer: AnalogAxis::from_actions(left, right),
        }
    }

    /// Build an input from digital throttle/brake and analog left/right strengths in `[0.0, 1.0]`.
    pub fn from_analog(throttle: bool, brake: bool, left: f32, right: f32) -> Self {
        Self {
            throttle,
            brake,
            steer: AnalogAxis::from_strengths(left, right),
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
    left: Single<(&Action<actions::Left>, &TriggerState)>,
    right: Single<(&Action<actions::Right>, &TriggerState)>,
    mut car: Single<&mut ActionState<RacingInput>, With<InputMarker<RacingInput>>>,
) {
    car.0 = RacingInput::from_analog(
        fired(&throttle),
        fired(&brake),
        strength(left.0, left.1),
        strength(right.0, right.1),
    );
}
