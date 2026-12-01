//! Reading this player's Sumo controls into a [`SumoInput`] each tick, and rebroadcasting every
//! driver's input from the host so all drivers predict car-to-car bumps identically.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::prelude::input::InputConfig;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::car::SumoCar;
use crate::controls::{actions, fired};
use crate::minigames::mark_controlled;

/// What a player is doing with their Sumo car this tick.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct SumoInput {
    pub throttle: bool,
    /// Slows down, then reverses once stopped.
    pub brake: bool,
    /// `1` steers left (anticlockwise), `-1` right, `0` straight.
    pub steer: i8,
    /// Fires a forward Ram Dash burst when off cooldown.
    pub dash: bool,
}

impl MapEntities for SumoInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl SumoInput {
    /// The input for a player doing these actions. Steering both ways at once goes straight.
    pub fn from_actions(throttle: bool, brake: bool, left: bool, right: bool, dash: bool) -> Self {
        Self {
            throttle,
            brake,
            steer: i8::from(left) - i8::from(right),
            dash,
        }
    }
}

/// Buffers this player's driving, and has the host rebroadcast every driver's input so drivers
/// predict every car on the same timeline (see [`bumps`](super::bumps)).
pub struct SumoInputPlugin;

impl Plugin for SumoInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_sumo_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<SumoInput> {
            config: InputConfig {
                rebroadcast_inputs: true,
                ..default()
            },
        });
        app.add_observer(mark_controlled::<SumoCar, SumoInput>);
    }
}

fn buffer_sumo_input(
    throttle: Single<&TriggerState, With<Action<actions::Throttle>>>,
    brake: Single<&TriggerState, With<Action<actions::Brake>>>,
    left: Single<&TriggerState, With<Action<actions::Left>>>,
    right: Single<&TriggerState, With<Action<actions::Right>>>,
    dash: Single<&TriggerState, With<Action<actions::Dash>>>,
    mut car: Single<&mut ActionState<SumoInput>, With<InputMarker<SumoInput>>>,
) {
    car.0 = SumoInput::from_actions(
        fired(&throttle),
        fired(&brake),
        fired(&left),
        fired(&right),
        fired(&dash),
    );
}
