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
use smocka_shared::controls::{AnalogAxis, actions, strength};
use smocka_shared::minigames::mark_controlled;

/// What a player is doing with their curve this tick: analog steering from `-1.0` (right) to
/// `+1.0` (left).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct CurveInput {
    /// `+1.0` turns left (anticlockwise), `-1.0` turns right (clockwise), `0.0` goes straight.
    pub steer: AnalogAxis,
}

impl MapEntities for CurveInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl CurveInput {
    /// Steering input for holding `left` and/or `right`. Holding both goes straight.
    pub fn from_actions(left: bool, right: bool) -> Self {
        Self {
            steer: AnalogAxis::from_actions(left, right),
        }
    }

    /// Steering input from analog left/right strengths in `[0.0, 1.0]`.
    pub fn from_analog(left: f32, right: f32) -> Self {
        Self {
            steer: AnalogAxis::from_strengths(left, right),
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
    left: Single<(&Action<actions::Left>, &TriggerState)>,
    right: Single<(&Action<actions::Right>, &TriggerState)>,
    mut curve: Single<&mut ActionState<CurveInput>, With<InputMarker<CurveInput>>>,
) {
    curve.0 = CurveInput::from_analog(strength(left.0, left.1), strength(right.0, right.1));
}

#[cfg(test)]
mod tests {
    use super::CurveInput;
    use smocka_shared::controls::AnalogAxis;

    #[test]
    fn steering_combines_left_and_right_cleanly() {
        assert_eq!(
            CurveInput::from_actions(true, false).steer,
            AnalogAxis::FULL
        );
        assert_eq!(
            CurveInput::from_actions(false, true).steer,
            AnalogAxis::NEG_FULL
        );
        assert_eq!(
            CurveInput::from_actions(false, false).steer,
            AnalogAxis::ZERO
        );
        assert_eq!(CurveInput::from_actions(true, true).steer, AnalogAxis::ZERO);
    }
}
