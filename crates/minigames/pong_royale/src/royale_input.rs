//! Reading this player's Pong Royale controls into a [`RoyaleInput`] each tick, for the host.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::paddles::Paddle;
use smocka_shared::controls::{AnalogAxis, actions, strength};
use smocka_shared::minigames::mark_controlled;

/// Which way a player is pushing along their side, in `[-1.0, 1.0]`: `-1.0` left on their
/// screen, `+1.0` right on their screen. Each player sees their own side at the bottom of the
/// table, where `+tangent` always points screen-right.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct RoyaleInput {
    pub x: AnalogAxis,
}

impl MapEntities for RoyaleInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl RoyaleInput {
    /// The input for a player holding left and right (or not). Both at once cancel out.
    pub fn from_actions(left: bool, right: bool) -> Self {
        Self {
            x: AnalogAxis::from_actions(right, left),
        }
    }

    /// Build an input from analog left/right strengths in `[0.0, 1.0]`.
    pub fn from_analog(left: f32, right: f32) -> Self {
        Self {
            x: AnalogAxis::from_strengths(right, left),
        }
    }

    /// Which way and how fast to move a paddle along its
    /// [`seat_tangent`](super::arena::ArenaLayout::seat_tangent).
    pub fn along(self) -> f32 {
        self.x.as_f32()
    }
}

/// Buffers this player's paddle input for the host.
pub struct RoyaleInputPlugin;

impl Plugin for RoyaleInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_royale_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<RoyaleInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<RoyaleInput>,
            >,
        );
        app.add_observer(mark_controlled::<Paddle, RoyaleInput>);
    }
}

/// Only this player's own paddle has an [`InputMarker`]; spectators skip this system.
fn buffer_royale_input(
    left: Single<(&Action<actions::Left>, &TriggerState)>,
    right: Single<(&Action<actions::Right>, &TriggerState)>,
    mut paddle: Single<&mut ActionState<RoyaleInput>, With<InputMarker<RoyaleInput>>>,
) {
    paddle.0 = RoyaleInput::from_analog(strength(left.0, left.1), strength(right.0, right.1));
}

#[cfg(test)]
mod tests {
    use super::RoyaleInput;
    use smocka_shared::controls::AnalogAxis;

    #[test]
    fn opposite_ways_at_once_cancel_out() {
        assert_eq!(
            RoyaleInput::from_actions(true, true),
            RoyaleInput {
                x: AnalogAxis::ZERO,
            }
        );
        assert_eq!(
            RoyaleInput::from_actions(true, false),
            RoyaleInput {
                x: AnalogAxis::NEG_FULL,
            }
        );
    }

    #[test]
    fn screen_right_maps_positively_along_every_seats_tangent() {
        let right = RoyaleInput::from_actions(false, true);
        assert!((right.along() - 1.0).abs() < 1e-6);
        let left = RoyaleInput::from_actions(true, false);
        assert!((left.along() + 1.0).abs() < 1e-6);
        let half_right = RoyaleInput::from_analog(0.0, 0.5);
        assert!((half_right.along() - 0.5).abs() < 0.02);
    }
}
