//! Reading this player's Sumo controls into a [`SumoInput`] each tick, and rebroadcasting every
//! player's input from the host so everyone predicts belly clashes identically.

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
use super::wrestler::SumoWrestler;
use crate::controls::{actions, fired};
use crate::minigames::mark_controlled;

/// What a player is doing with their Sumo wrestler this tick.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct SumoInput {
    /// Horizontal movement: `1` right, `-1` left, `0` neither.
    pub move_x: i8,
    /// Vertical movement: `1` up (away from the camera), `-1` down (toward the camera), `0`
    /// neither.
    pub move_y: i8,
    /// Triggers a forward Sumo Charge (*tachiai* / *tsuppari*) when off cooldown.
    pub dash: bool,
}

impl MapEntities for SumoInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl SumoInput {
    /// The input for a player holding these controls. Opposite directions cancel out.
    pub fn from_actions(up: bool, down: bool, left: bool, right: bool, dash: bool) -> Self {
        Self {
            move_x: i8::from(right) - i8::from(left),
            move_y: i8::from(up) - i8::from(down),
            dash,
        }
    }

    /// Desired movement direction in Sumo's 2D plane (`+y` is up/north on screen), length at most
    /// `1.0`.
    pub fn direction(self) -> Vec2 {
        Vec2::new(
            f32::from(self.move_x.signum()),
            f32::from(self.move_y.signum()),
        )
        .normalize_or_zero()
    }
}

/// Buffers this player's movement and charge, and has the host rebroadcast every player's input so
/// all participants predict clashes on the same timeline (see [`bumps`](super::bumps)).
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
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<SumoInput>,
            >,
        );
        app.add_observer(mark_controlled::<SumoWrestler, SumoInput>);
    }
}

fn buffer_sumo_input(
    up: Single<&TriggerState, With<Action<actions::Up>>>,
    down: Single<&TriggerState, With<Action<actions::Down>>>,
    left: Single<&TriggerState, With<Action<actions::Left>>>,
    right: Single<&TriggerState, With<Action<actions::Right>>>,
    dash: Single<&TriggerState, With<Action<actions::Dash>>>,
    mut wrestler: Single<&mut ActionState<SumoInput>, With<InputMarker<SumoInput>>>,
) {
    wrestler.0 = SumoInput::from_actions(
        fired(&up),
        fired(&down),
        fired(&left),
        fired(&right),
        fired(&dash),
    );
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::SumoInput;

    #[test]
    fn up_is_positive_y_and_right_is_positive_x() {
        let up = SumoInput::from_actions(true, false, false, false, false);
        assert_eq!(up.direction(), Vec2::Y);
        let right = SumoInput::from_actions(false, false, false, true, false);
        assert_eq!(right.direction(), Vec2::X);
    }

    #[test]
    fn opposites_cancel_and_diagonals_are_normalized() {
        let all = SumoInput::from_actions(true, true, true, true, false);
        assert_eq!(all.direction(), Vec2::ZERO);
        let diag = SumoInput::from_actions(true, false, false, true, false);
        assert!((diag.direction().length() - 1.0).abs() < 1e-5);
        let wild = SumoInput {
            move_x: 120,
            move_y: -120,
            dash: false,
        };
        assert!((wild.direction().length() - 1.0).abs() < 1e-5);
    }
}
