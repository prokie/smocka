//! Reading this player's Curve Fever steering into a [`CurveInput`] each tick.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::curve::CurveHead;
use crate::controls::{actions, fired};
use crate::minigames::mark_controlled;

/// What a player is doing with their curve this tick: turn left (`1`), turn right (`-1`), or go
/// straight (`0`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct CurveInput {
    /// `1` turns left (anticlockwise), `-1` turns right (clockwise), `0` goes straight.
    pub steer: i8,
}

impl MapEntities for CurveInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl CurveInput {
    /// Steering input for holding `left` and/or `right`. Holding both goes straight.
    pub fn from_actions(left: bool, right: bool) -> Self {
        Self {
            steer: i8::from(left) - i8::from(right),
        }
    }
}

/// Buffers this player's Curve Fever steering and wires Lightyear's native input plugin for
/// [`CurveInput`].
pub struct CurveInputPlugin;

impl Plugin for CurveInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_curve_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<CurveInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<CurveInput>,
            >,
        );
        app.add_observer(mark_controlled::<CurveHead, CurveInput>);
    }
}

fn buffer_curve_input(
    left: Single<&TriggerState, With<Action<actions::Left>>>,
    right: Single<&TriggerState, With<Action<actions::Right>>>,
    mut curve: Single<&mut ActionState<CurveInput>, With<InputMarker<CurveInput>>>,
) {
    curve.0 = CurveInput::from_actions(fired(&left), fired(&right));
}

#[cfg(test)]
mod tests {
    use super::CurveInput;

    #[test]
    fn steering_combines_left_and_right_cleanly() {
        assert_eq!(CurveInput::from_actions(true, false).steer, 1);
        assert_eq!(CurveInput::from_actions(false, true).steer, -1);
        assert_eq!(CurveInput::from_actions(false, false).steer, 0);
        assert_eq!(CurveInput::from_actions(true, true).steer, 0);
    }
}
