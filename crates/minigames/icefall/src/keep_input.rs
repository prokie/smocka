//! Reading this player's Icefall Keep controls into a [`KeepInput`] each tick, and turning the view
//! with the mouse or the right stick.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use bevy_enhanced_input::prelude::{Action, InputAction, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::body::{Hero, HeroState, look_rotation, normalize_angle};
use super::config::{
    MAX_PITCH, MIN_PITCH, MOUSE_SENSITIVITY, STICK_LOOK_DEADZONE, STICK_LOOK_SPEED,
};
use smocka_shared::controls::{
    AimSettings, AnalogAxis, actions, apply_mouse_look, apply_stick_look, fired, strength,
    strongest_right_stick,
};
use smocka_shared::minigames::mark_controlled;
use smocka_shared::ui::MenuOverlay;

/// One tick of a player's controls.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default, Reflect)]
pub struct KeepInput {
    pub move_x: AnalogAxis,
    pub move_z: AnalogAxis,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub attack: bool,
    pub special: bool,
    /// Mend the gate, or get a friend up.
    pub help: bool,
}

impl MapEntities for KeepInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl KeepInput {
    /// The yaw and pitch it asks for, or `state`'s if they make no sense.
    pub fn look(self, state: HeroState) -> (f32, f32) {
        let yaw = if self.yaw.is_finite() {
            normalize_angle(self.yaw)
        } else {
            state.yaw
        };
        let pitch = if self.pitch.is_finite() {
            self.pitch.clamp(MIN_PITCH, MAX_PITCH)
        } else {
            state.pitch
        };
        (yaw, pitch)
    }
}

/// Local only: where this player looks, which rollbacks don't touch.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct LookAngles {
    pub yaw: f32,
    pub pitch: f32,
    pub initialized: bool,
}

impl LookAngles {
    pub fn rotation(self) -> Quat {
        look_rotation(self.yaw, self.pitch)
    }
}

pub struct KeepInputPlugin;

impl Plugin for KeepInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LookAngles>();
        app.add_systems(OnExit(PHASE), |mut look: ResMut<LookAngles>| {
            *look = LookAngles::default();
        });
        app.add_systems(
            Update,
            (seed_look, turn_look).chain().run_if(in_state(PHASE)),
        );
        app.add_systems(
            FixedPreUpdate,
            buffer_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<KeepInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<KeepInput>,
            >,
        );
        app.add_observer(mark_controlled::<Hero, KeepInput>);
    }
}

fn seed_look(own: Query<&HeroState, With<InputMarker<KeepInput>>>, mut look: ResMut<LookAngles>) {
    if !look.initialized
        && let Some(state) = own.iter().next()
    {
        *look = LookAngles {
            yaw: state.yaw,
            pitch: state.pitch,
            initialized: true,
        };
    }
}

fn turn_look(
    time: Res<Time>,
    aim: Option<Res<AimSettings>>,
    motion: Res<AccumulatedMouseMotion>,
    gamepads: Query<&Gamepad>,
    cursor: Query<&CursorOptions, With<PrimaryWindow>>,
    overlays: Query<(), MenuOverlay>,
    mut look: ResMut<LookAngles>,
) {
    if !overlays.is_empty() || !look.initialized {
        return;
    }
    let aim = aim.as_deref().copied().unwrap_or_default();
    let range = (MIN_PITCH, MAX_PITCH);
    let LookAngles {
        mut yaw, mut pitch, ..
    } = *look;
    let grabbed = cursor
        .iter()
        .any(|options| options.grab_mode != CursorGrabMode::None);
    if grabbed && motion.delta != Vec2::ZERO {
        apply_mouse_look(
            &mut yaw,
            &mut pitch,
            motion.delta,
            MOUSE_SENSITIVITY,
            range,
            aim,
        );
    }
    let stick = strongest_right_stick(gamepads.iter());
    if stick != Vec2::ZERO {
        apply_stick_look(
            &mut yaw,
            &mut pitch,
            stick,
            time.delta_secs(),
            STICK_LOOK_SPEED,
            STICK_LOOK_DEADZONE,
            range,
            aim,
        );
    }
    look.set_if_neq(LookAngles {
        yaw,
        pitch,
        initialized: true,
    });
}

type Axis<'w, 's, A> = Option<Single<'w, 's, (&'static Action<A>, &'static TriggerState)>>;
type Press<'w, 's, A> = Option<Single<'w, 's, &'static TriggerState, With<Action<A>>>>;

#[derive(SystemParam)]
struct KeepActions<'w, 's> {
    up: Axis<'w, 's, actions::Up>,
    down: Axis<'w, 's, actions::Down>,
    left: Axis<'w, 's, actions::Left>,
    right: Axis<'w, 's, actions::Right>,
    jump: Press<'w, 's, actions::Jump>,
    fire: Press<'w, 's, actions::Fire>,
    block: Press<'w, 's, actions::Block>,
    interact: Press<'w, 's, actions::Interact>,
}

fn pushed<A: InputAction<Output = f32>>(axis: &Axis<A>) -> f32 {
    axis.as_deref()
        .map_or(0.0, |(action, state)| strength(action, state))
}

fn buffer_input(
    actions: KeepActions,
    look: Res<LookAngles>,
    overlays: Query<(), MenuOverlay>,
    mut heroes: Query<(&HeroState, &mut ActionState<KeepInput>), With<InputMarker<KeepInput>>>,
) {
    for (state, mut action) in &mut heroes {
        let (yaw, pitch) = if look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        let still = KeepInput {
            yaw,
            pitch,
            ..default()
        };
        action.0 = if overlays.is_empty() {
            KeepInput {
                move_x: AnalogAxis::from_strengths(pushed(&actions.right), pushed(&actions.left)),
                move_z: AnalogAxis::from_strengths(pushed(&actions.up), pushed(&actions.down)),
                jump: actions.jump.as_deref().is_some_and(|state| fired(state)),
                attack: actions.fire.as_deref().is_some_and(|state| fired(state)),
                special: actions.block.as_deref().is_some_and(|state| fired(state)),
                help: actions
                    .interact
                    .as_deref()
                    .is_some_and(|state| fired(state)),
                ..still
            }
        } else {
            still
        };
    }
}
