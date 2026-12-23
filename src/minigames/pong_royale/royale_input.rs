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
use super::arena::Side;
use super::paddles::Paddle;
use crate::controls::{actions, fired};
use crate::minigames::mark_controlled;

/// Which way a player is pushing, each -1, 0 or 1: `x` right, `y` up. A paddle on the left or
/// right moves with `y`, one on the bottom or top with `x`, so players use whichever keys go
/// along their side.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct RoyaleInput {
    pub x: i8,
    pub y: i8,
}

impl MapEntities for RoyaleInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl RoyaleInput {
    /// The input for a player holding up, down, left and right (or not). Opposite ways at once
    /// cancel out.
    pub fn from_actions(up: bool, down: bool, left: bool, right: bool) -> Self {
        let axis = |positive: bool, negative: bool| i8::from(positive) - i8::from(negative);
        Self {
            x: axis(right, left),
            y: axis(up, down),
        }
    }

    /// Which way to move a paddle on `side`: along its [`tangent`](Side::tangent).
    pub fn along(self, side: Side) -> f32 {
        let along = match side {
            Side::Left | Side::Right => self.y,
            Side::Bottom | Side::Top => self.x,
        };
        f32::from(along.clamp(-1, 1))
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
    up: Single<&TriggerState, With<Action<actions::Up>>>,
    down: Single<&TriggerState, With<Action<actions::Down>>>,
    left: Single<&TriggerState, With<Action<actions::Left>>>,
    right: Single<&TriggerState, With<Action<actions::Right>>>,
    mut paddle: Single<&mut ActionState<RoyaleInput>, With<InputMarker<RoyaleInput>>>,
) {
    paddle.0 = RoyaleInput::from_actions(fired(&up), fired(&down), fired(&left), fired(&right));
}

#[cfg(test)]
mod tests {
    use super::RoyaleInput;
    use crate::minigames::pong_royale::arena::Side;

    #[test]
    fn opposite_ways_at_once_cancel_out() {
        assert_eq!(
            RoyaleInput::from_actions(true, true, true, false),
            RoyaleInput { x: -1, y: 0 }
        );
    }

    #[test]
    fn side_paddles_move_up_and_down_and_end_paddles_left_and_right() {
        let up_right = RoyaleInput::from_actions(true, false, false, true);
        let up = RoyaleInput::from_actions(true, false, false, false);
        for side in [Side::Left, Side::Right] {
            assert_eq!(up.along(side), 1.0);
        }
        for side in [Side::Bottom, Side::Top] {
            assert_eq!(up.along(side), 0.0);
            assert_eq!(up_right.along(side), 1.0);
        }
    }
}
