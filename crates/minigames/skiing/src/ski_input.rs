//! Reading this player's skiing controls into a [`SkiInput`] each tick, for the host.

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
use super::skier::Skier;
use smocka_shared::controls::{AnalogAxis, actions, fired, strength};
use smocka_shared::minigames::mark_controlled;

/// What a player is doing with their skier this tick.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct SkiInput {
    /// Analog steering: `+1.0` turns right going down the slope, `-1.0` left, `0.0` neither.
    pub steer: AnalogAxis,
    /// Crouch: faster, but turns less.
    pub tuck: bool,
    pub brake: bool,
    pub jump: bool,
}

impl MapEntities for SkiInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl SkiInput {
    /// The input for a player holding these controls. Steering both ways at once goes straight,
    /// and braking wins over tucking.
    pub fn from_actions(left: bool, right: bool, tuck: bool, brake: bool, jump: bool) -> Self {
        Self {
            steer: AnalogAxis::from_actions(right, left),
            tuck: tuck && !brake,
            brake,
            jump,
        }
    }

    /// Build an input from analog left/right strengths in `[0.0, 1.0]` and boolean actions.
    pub fn from_analog(left: f32, right: f32, tuck: bool, brake: bool, jump: bool) -> Self {
        Self {
            steer: AnalogAxis::from_strengths(right, left),
            tuck: tuck && !brake,
            brake,
            jump,
        }
    }
}

/// Buffers this player's skiing, and has the host pass everyone's input on to the others, who
/// predict every skier (see [`bumps`](super::bumps)).
pub struct SkiInputPlugin;

impl Plugin for SkiInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_ski_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<SkiInput> {
            config: InputConfig {
                rebroadcast_inputs: true,
                ..default()
            },
        });
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<SkiInput>,
            >,
        );
        app.add_observer(mark_controlled::<Skier, SkiInput>);
    }
}

/// Only this player's own skier has an [`InputMarker`]; without one this system is skipped.
fn buffer_ski_input(
    left: Single<(&Action<actions::Left>, &TriggerState)>,
    right: Single<(&Action<actions::Right>, &TriggerState)>,
    tuck: Single<&TriggerState, With<Action<actions::Throttle>>>,
    brake: Single<&TriggerState, With<Action<actions::Brake>>>,
    jump: Single<&TriggerState, With<Action<actions::Jump>>>,
    mut skier: Single<&mut ActionState<SkiInput>, With<InputMarker<SkiInput>>>,
) {
    skier.0 = SkiInput::from_analog(
        strength(left.0, left.1),
        strength(right.0, right.1),
        fired(&tuck),
        fired(&brake),
        fired(&jump),
    );
}

#[cfg(test)]
mod tests {
    use super::SkiInput;
    use smocka_shared::controls::AnalogAxis;

    #[test]
    fn steering_both_ways_goes_straight_and_braking_beats_tucking() {
        let input = SkiInput::from_actions(true, true, true, true, false);
        assert_eq!(
            input,
            SkiInput {
                brake: true,
                ..Default::default()
            }
        );
        assert_eq!(
            SkiInput::from_actions(true, false, false, false, false).steer,
            AnalogAxis::NEG_FULL
        );
    }
}
