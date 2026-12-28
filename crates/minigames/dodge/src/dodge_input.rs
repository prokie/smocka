//! Reading this player's Dodge controls into a [`DodgeInput`] each tick, for the host.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::cannoneer::Cannoneer;
use super::dodger::Dodger;
use smocka_shared::controls::{AnalogAxis, actions, analog_vec2, fired, strength};
use smocka_shared::minigames::mark_controlled;

/// What a player is doing with their dodger this tick, or with their cannon once they're out (see
/// [`cannoneer`](super::cannoneer)).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct DodgeInput {
    /// Which way to run: `+1.0` right, `-1.0` left, `0.0` neither.
    pub run_x: AnalogAxis,
    /// `+1.0` up the screen (away from the camera), `-1.0` down, `0.0` neither.
    pub run_y: AnalogAxis,
    /// Whether the Jump control is held. It fires cannons.
    pub jump: bool,
}

impl MapEntities for DodgeInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl DodgeInput {
    /// The input for a player holding these controls. Opposite directions at once cancel out.
    pub fn from_actions(up: bool, down: bool, left: bool, right: bool, jump: bool) -> Self {
        Self {
            run_x: AnalogAxis::from_actions(right, left),
            run_y: AnalogAxis::from_actions(up, down),
            jump,
        }
    }

    /// Build an input from analog directional strengths in `[0.0, 1.0]` and jump.
    pub fn from_analog(up: f32, down: f32, left: f32, right: f32, jump: bool) -> Self {
        Self {
            run_x: AnalogAxis::from_strengths(right, left),
            run_y: AnalogAxis::from_strengths(up, down),
            jump,
        }
    }

    /// Which way to run over the floor (x, z), no longer than 1. Up the screen is `-z`.
    pub fn direction(self) -> Vec2 {
        let dir = analog_vec2(self.run_x, self.run_y);
        Vec2::new(dir.x, -dir.y)
    }
}

/// Buffers this player's running and jumping.
pub struct DodgeInputPlugin;

impl Plugin for DodgeInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_dodge_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<DodgeInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<DodgeInput>,
            >,
        );
        app.add_observer(mark_controlled::<Dodger, DodgeInput>);
        app.add_observer(mark_controlled::<Cannoneer, DodgeInput>);
    }
}

#[derive(SystemParam)]
struct DodgeActions<'w, 's> {
    up: Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>,
    down: Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>,
    left: Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>,
    right: Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>,
    jump: Single<'w, 's, &'static TriggerState, With<Action<actions::Jump>>>,
}

fn buffer_dodge_input(
    actions: DodgeActions,
    mut own: Query<&mut ActionState<DodgeInput>, With<InputMarker<DodgeInput>>>,
) {
    let input = DodgeInput::from_analog(
        strength(actions.up.0, actions.up.1),
        strength(actions.down.0, actions.down.1),
        strength(actions.left.0, actions.left.1),
        strength(actions.right.0, actions.right.1),
        fired(&actions.jump),
    );
    // A dodger or a cannon, and for a moment both as one makes way for the other.
    for mut state in &mut own {
        state.0 = input;
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::DodgeInput;
    use smocka_shared::controls::AnalogAxis;

    #[test]
    fn up_the_screen_is_away_from_the_camera() {
        let up = DodgeInput::from_actions(true, false, false, false, false);
        assert_eq!(up.direction(), Vec2::NEG_Y);
        let right = DodgeInput::from_actions(false, false, false, true, false);
        assert_eq!(right.direction(), Vec2::X);
    }

    #[test]
    fn opposite_directions_cancel_and_diagonals_are_no_faster() {
        let both = DodgeInput::from_actions(true, true, true, true, false);
        assert_eq!(both.direction(), Vec2::ZERO);
        let diagonal = DodgeInput::from_actions(true, false, true, false, false);
        assert!((diagonal.direction().length() - 1.0).abs() < 1e-5);
        // Whatever a modified client sends.
        let wild = DodgeInput {
            run_x: AnalogAxis::FULL,
            run_y: AnalogAxis::NEG_FULL,
            jump: false,
        };
        assert!((wild.direction().length() - 1.0).abs() < 1e-5);
        let half = DodgeInput::from_analog(0.5, 0.0, 0.0, 0.0, false);
        assert!((half.direction().y + 0.5).abs() < 0.02);
    }
}
