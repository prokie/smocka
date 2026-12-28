//! Reading Obstacle Course controls into [`CourseInput`] each tick, rebroadcast to all
//! predicting participants.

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
use super::runner::Runner;
use smocka_shared::controls::{AnalogAxis, actions, analog_vec2, fired, strength};
use smocka_shared::minigames::mark_controlled;
use smocka_shared::ui::MenuOverlay;

/// One tick of a player's Obstacle Course controls.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct CourseInput {
    /// Horizontal movement: `+1` right (`+X`), `-1` left (`-X`).
    pub move_x: AnalogAxis,
    /// Forward/back movement: `+1` forward (`-Z`), `-1` back (`+Z`).
    pub move_z: AnalogAxis,
    pub jump: bool,
    pub dive: bool,
}

impl MapEntities for CourseInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl CourseInput {
    /// Horizontal world direction in XZ (`x` = right, `y` = world `+Z`, so forward is `-Y`),
    /// clamped to length `<= 1.0`.
    pub fn world_move_xz(self) -> Vec2 {
        let v = analog_vec2(self.move_x, self.move_z);
        Vec2::new(v.x, -v.y)
    }
}

/// Buffers this player's Obstacle Course input and rebroadcasts it for deterministic prediction.
pub struct CourseInputPlugin;

impl Plugin for CourseInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_course_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<CourseInput> {
            config: InputConfig {
                rebroadcast_inputs: true,
                ..default()
            },
        });
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<CourseInput>,
            >,
        );
        app.add_observer(mark_controlled::<Runner, CourseInput>);
    }
}

#[derive(SystemParam)]
struct CourseActions<'w, 's> {
    up: Option<Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>>,
    down: Option<Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>>,
    left: Option<Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>>,
    right: Option<Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>>,
    jump: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Jump>>>>,
    interact: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Interact>>>>,
}

fn buffer_course_input(
    actions: CourseActions,
    overlays: Query<(), MenuOverlay>,
    mut runners: Query<&mut ActionState<CourseInput>, With<InputMarker<CourseInput>>>,
) {
    let menu_open = !overlays.is_empty();
    let move_x = if menu_open {
        AnalogAxis::ZERO
    } else {
        AnalogAxis::from_strengths(
            actions
                .right
                .as_deref()
                .copied()
                .map_or(0.0, |(a, s)| strength(a, s)),
            actions
                .left
                .as_deref()
                .copied()
                .map_or(0.0, |(a, s)| strength(a, s)),
        )
    };
    let move_z = if menu_open {
        AnalogAxis::ZERO
    } else {
        AnalogAxis::from_strengths(
            actions
                .up
                .as_deref()
                .copied()
                .map_or(0.0, |(a, s)| strength(a, s)),
            actions
                .down
                .as_deref()
                .copied()
                .map_or(0.0, |(a, s)| strength(a, s)),
        )
    };
    let jump = !menu_open && actions.jump.as_deref().copied().is_some_and(fired);
    let dive = !menu_open && actions.interact.as_deref().copied().is_some_and(fired);

    for mut action_state in &mut runners {
        action_state.0 = CourseInput {
            move_x,
            move_z,
            jump,
            dive,
        };
    }
}
