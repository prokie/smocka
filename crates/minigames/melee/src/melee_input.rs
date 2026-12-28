//! Reading this player's Medieval Melee controls into a [`MeleeInput`] each tick, plus local mouse
//! and right-stick look angles with pointer lock.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::body::{
    Fighter, FighterState, Health, clamp_pitch, clamp_wizard_pitch, look_rotation, normalize_angle,
};
use super::config::{MOUSE_SENSITIVITY, STICK_LOOK_DEADZONE, STICK_LOOK_SPEED};
use smocka_shared::controls::{AimSettings, AnalogAxis, actions, fired, strength};
use smocka_shared::minigames::mark_controlled;
use smocka_shared::ui::MenuOverlay;

/// One tick of a player's Medieval Melee controls.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default, Reflect)]
pub struct MeleeInput {
    pub move_x: AnalogAxis,
    pub move_z: AnalogAxis,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub strike: bool,
    pub block: bool,
    pub interact: bool,
}

impl MapEntities for MeleeInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl MeleeInput {
    /// Validated horizontal yaw angle wrapped to `(-π, π]`.
    pub fn yaw_angle(self) -> Option<f32> {
        self.yaw.is_finite().then(|| normalize_angle(self.yaw))
    }

    /// Validated vertical pitch angle clamped to `[MIN_PITCH, MAX_PITCH]`.
    pub fn pitch_angle(self) -> Option<f32> {
        self.pitch.is_finite().then(|| clamp_pitch(self.pitch))
    }

    /// Validated vertical pitch angle for a floating wizard (`[WIZARD_MIN_PITCH, WIZARD_MAX_PITCH]`).
    pub fn wizard_pitch_angle(self) -> Option<f32> {
        self.pitch
            .is_finite()
            .then(|| clamp_wizard_pitch(self.pitch))
    }
}

/// Local only: instant camera look angles unaffected by Lightyear rollbacks.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct LookAngles {
    pub yaw: f32,
    pub pitch: f32,
    pub initialized: bool,
}

impl LookAngles {
    pub fn set(&mut self, yaw: f32, pitch: f32) {
        self.yaw = normalize_angle(yaw);
        self.pitch = clamp_pitch(pitch);
        self.initialized = true;
    }

    pub fn apply_mouse_delta(&mut self, delta: Vec2, aim: AimSettings, wizard: bool) {
        let scale = MOUSE_SENSITIVITY * aim.mouse_scale();
        let y_sign = if aim.invert_y { 1.0 } else { -1.0 };
        self.yaw = normalize_angle(self.yaw - delta.x * scale);
        let next_pitch = self.pitch + y_sign * delta.y * scale;
        self.pitch = if wizard {
            clamp_wizard_pitch(next_pitch)
        } else {
            clamp_pitch(next_pitch)
        };
        self.initialized = true;
    }

    pub fn apply_stick(&mut self, stick: Vec2, dt: f32, aim: AimSettings, wizard: bool) {
        if stick.length() < STICK_LOOK_DEADZONE {
            return;
        }
        let speed = STICK_LOOK_SPEED * aim.gamepad_scale();
        let y_sign = if aim.invert_y { -1.0 } else { 1.0 };
        self.yaw = normalize_angle(self.yaw - stick.x * speed * dt);
        let next_pitch = self.pitch + y_sign * stick.y * speed * dt;
        self.pitch = if wizard {
            clamp_wizard_pitch(next_pitch)
        } else {
            clamp_pitch(next_pitch)
        };
        self.initialized = true;
    }

    pub fn rotation(self) -> Quat {
        look_rotation(self.yaw, self.pitch)
    }
}

/// Buffers this player's input for the host and updates local look angles.
pub struct MeleeInputPlugin;

impl Plugin for MeleeInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LookAngles>();
        app.add_systems(OnExit(PHASE), reset_look_angles);
        app.add_systems(
            Update,
            (seed_look_angles, update_look_angles)
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            FixedPreUpdate,
            buffer_melee_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<MeleeInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<MeleeInput>,
            >,
        );
        app.add_observer(mark_controlled::<Fighter, MeleeInput>);
    }
}

fn reset_look_angles(mut look: ResMut<LookAngles>) {
    *look = LookAngles::default();
}

fn seed_look_angles(
    own: Query<&FighterState, With<InputMarker<MeleeInput>>>,
    mut look: ResMut<LookAngles>,
) {
    if !look.initialized
        && let Some(state) = own.iter().next()
    {
        look.set(state.yaw, state.pitch);
    }
}

#[allow(clippy::too_many_arguments)]
fn update_look_angles(
    time: Res<Time>,
    aim: Option<Res<AimSettings>>,
    motion: Res<AccumulatedMouseMotion>,
    gamepads: Query<&Gamepad>,
    cursor: Query<&CursorOptions, With<PrimaryWindow>>,
    overlays: Query<(), MenuOverlay>,
    own: Query<&Health, With<InputMarker<MeleeInput>>>,
    mut look: ResMut<LookAngles>,
) {
    if !overlays.is_empty() {
        return;
    }
    let wizard = own.iter().any(|h| !h.is_alive());
    let aim = aim.as_deref().copied().unwrap_or_default();
    let grabbed = cursor
        .iter()
        .next()
        .is_some_and(|opts| opts.grab_mode != CursorGrabMode::None);
    if grabbed && motion.delta != Vec2::ZERO {
        look.apply_mouse_delta(motion.delta, aim, wizard);
    }
    for gamepad in &gamepads {
        let stick = Vec2::new(
            gamepad.get(GamepadAxis::RightStickX).unwrap_or(0.0),
            gamepad.get(GamepadAxis::RightStickY).unwrap_or(0.0),
        );
        look.apply_stick(stick, time.delta_secs(), aim, wizard);
    }
}

#[derive(SystemParam)]
struct MeleeActions<'w, 's> {
    up: Option<Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>>,
    down: Option<Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>>,
    left: Option<Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>>,
    right: Option<Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>>,
    jump: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Jump>>>>,
    fire: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Fire>>>>,
    block: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Block>>>>,
    interact: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Interact>>>>,
}

fn buffer_melee_input(
    actions: MeleeActions,
    look: Res<LookAngles>,
    overlays: Query<(), MenuOverlay>,
    mut fighters: Query<
        (&FighterState, &mut ActionState<MeleeInput>),
        With<InputMarker<MeleeInput>>,
    >,
) {
    let menu_open = !overlays.is_empty();
    let held = |state: Option<&TriggerState>| !menu_open && state.is_some_and(fired);
    let axis = |pos: Option<(&Action<actions::Right>, &TriggerState)>,
                neg: Option<(&Action<actions::Left>, &TriggerState)>| {
        if menu_open {
            AnalogAxis::ZERO
        } else {
            AnalogAxis::from_strengths(
                pos.map_or(0.0, |(a, s)| strength(a, s)),
                neg.map_or(0.0, |(a, s)| strength(a, s)),
            )
        }
    };
    let move_x = axis(
        actions.right.as_deref().copied(),
        actions.left.as_deref().copied(),
    );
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
    let jump = held(actions.jump.as_deref().copied());
    let strike = held(actions.fire.as_deref().copied());
    let block = held(actions.block.as_deref().copied());
    let interact = held(actions.interact.as_deref().copied());

    for (state, mut action_state) in &mut fighters {
        let (yaw, pitch) = if look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        action_state.0 = MeleeInput {
            move_x,
            move_z,
            yaw,
            pitch,
            jump,
            strike,
            block,
            interact,
        };
    }
}
