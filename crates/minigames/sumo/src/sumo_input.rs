//! Reading this player's Sumo controls into a [`SumoInput`] each tick, and rebroadcasting every
//! player's input from the host so everyone predicts belly clashes identically.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::InputConfig;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::cushions::CushionThrower;
use super::wrestler::SumoWrestler;
use smocka_shared::controls::{AnalogAxis, actions, analog_vec2, fired, strength};
use smocka_shared::minigames::mark_controlled;

/// What a player is doing with their Sumo wrestler this tick, or with their cushions once they're
/// out (see [`cushions`](super::cushions)).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct SumoInput {
    /// Horizontal movement: `+1.0` right, `-1.0` left, `0.0` neither.
    pub move_x: AnalogAxis,
    /// Vertical movement: `+1.0` up (away from the camera), `-1.0` down (toward the camera).
    pub move_y: AnalogAxis,
    /// Triggers a forward Sumo Charge (*tachiai* / *tsuppari*) when off cooldown. It throws
    /// cushions.
    pub dash: bool,
}

impl MapEntities for SumoInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl SumoInput {
    /// The input for a player holding these controls. Opposite directions cancel out.
    pub fn from_actions(up: bool, down: bool, left: bool, right: bool, dash: bool) -> Self {
        Self {
            move_x: AnalogAxis::from_actions(right, left),
            move_y: AnalogAxis::from_actions(up, down),
            dash,
        }
    }

    /// Build an input from analog directional strengths in `[0.0, 1.0]` and dash.
    pub fn from_analog(up: f32, down: f32, left: f32, right: f32, dash: bool) -> Self {
        Self {
            move_x: AnalogAxis::from_strengths(right, left),
            move_y: AnalogAxis::from_strengths(up, down),
            dash,
        }
    }

    /// Desired movement vector in Sumo's 2D plane (`+y` is up/north on screen), length at most
    /// `1.0`. Preserves partial stick deflection and arbitrary angles.
    pub fn direction(self) -> Vec2 {
        analog_vec2(self.move_x, self.move_y)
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
        app.add_observer(mark_controlled::<CushionThrower, SumoInput>);
    }
}

#[derive(SystemParam)]
struct SumoActions<'w, 's> {
    up: Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>,
    down: Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>,
    left: Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>,
    right: Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>,
    dash: Single<'w, 's, &'static TriggerState, With<Action<actions::Dash>>>,
}

fn buffer_sumo_input(
    actions: SumoActions,
    mut own: Query<&mut ActionState<SumoInput>, With<InputMarker<SumoInput>>>,
) {
    let input = SumoInput::from_analog(
        strength(actions.up.0, actions.up.1),
        strength(actions.down.0, actions.down.1),
        strength(actions.left.0, actions.left.1),
        strength(actions.right.0, actions.right.1),
        fired(&actions.dash),
    );
    // A wrestler or a seat, and for a moment both as one makes way for the other.
    for mut state in &mut own {
        state.0 = input;
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::SumoInput;
    use smocka_shared::controls::AnalogAxis;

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
            move_x: AnalogAxis::FULL,
            move_y: AnalogAxis::NEG_FULL,
            dash: false,
        };
        assert!((wild.direction().length() - 1.0).abs() < 1e-5);
        let partial = SumoInput::from_analog(0.3, 0.0, 0.0, 0.4, false);
        assert!((partial.direction().length() - 0.5).abs() < 0.02);
    }
}
