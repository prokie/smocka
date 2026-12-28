//! Reading this player's 3D Shooter controls into a [`ShooterInput`] each tick, plus local mouse
//! and right-stick look angles.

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
use super::body::{Shooter, ShooterState, clamp_pitch, look_rotation, normalize_angle};
use super::config::{MOUSE_SENSITIVITY, STICK_LOOK_DEADZONE, STICK_LOOK_SPEED};
use smocka_shared::controls::{AimSettings, AnalogAxis, actions, fired, strength};
use smocka_shared::minigames::mark_controlled;
use smocka_shared::ui::MenuOverlay;

/// What a player is doing in 3D Shooter this tick.
///
/// `yaw` and `pitch` are sent as absolute angles rather than mouse deltas so a lost or repeated
/// packet never accumulates drift and rollback replays identically.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default, Reflect)]
pub struct ShooterInput {
    /// Strafe: `+1.0` right, `-1.0` left, `0.0` neither.
    pub move_x: AnalogAxis,
    /// Walk: `+1.0` forward, `-1.0` back, `0.0` neither.
    pub move_z: AnalogAxis,
    /// Horizontal look angle in radians, CCW around +Y from `-Z`. Non-finite values keep the
    /// body's current yaw.
    pub yaw: f32,
    /// Vertical look angle in radians, positive looking up. Non-finite values keep the current
    /// pitch.
    pub pitch: f32,
    /// Whether the Jump control is held this tick.
    pub jump: bool,
    /// Whether the Fire control is held this tick.
    pub fire: bool,
}

impl MapEntities for ShooterInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl ShooterInput {
    /// Build an input from held directional buttons, look angles, jump and fire. Opposite
    /// directions cancel out.
    #[allow(clippy::too_many_arguments)]
    pub fn from_actions(
        forward: bool,
        back: bool,
        left: bool,
        right: bool,
        yaw: f32,
        pitch: f32,
        jump: bool,
        fire: bool,
    ) -> Self {
        Self {
            move_x: AnalogAxis::from_actions(right, left),
            move_z: AnalogAxis::from_actions(forward, back),
            yaw,
            pitch,
            jump,
            fire,
        }
    }

    /// Build an input from analog directional strengths in `[0.0, 1.0]`, look angles, jump and
    /// fire.
    #[allow(clippy::too_many_arguments)]
    pub fn from_analog(
        forward: f32,
        back: f32,
        left: f32,
        right: f32,
        yaw: f32,
        pitch: f32,
        jump: bool,
        fire: bool,
    ) -> Self {
        Self {
            move_x: AnalogAxis::from_strengths(right, left),
            move_z: AnalogAxis::from_strengths(forward, back),
            yaw,
            pitch,
            jump,
            fire,
        }
    }

    /// Validated horizontal look angle wrapped into `-π..π`, or `None` if non-finite.
    pub fn yaw_angle(self) -> Option<f32> {
        self.yaw.is_finite().then(|| normalize_angle(self.yaw))
    }

    /// Validated vertical look angle clamped to `[-MAX_PITCH, MAX_PITCH]`, or `None` if
    /// non-finite.
    pub fn pitch_angle(self) -> Option<f32> {
        self.pitch.is_finite().then(|| clamp_pitch(self.pitch))
    }
}

/// Local only: this peer's instant camera look angles.
///
/// The local camera reads this directly rather than [`ShooterState`] so Lightyear rollbacks only
/// correct body position and never tug the player's view. Seeded from the player's initial spawn
/// facing when the round starts; tests can call [`Self::set`] directly to aim.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct LookAngles {
    pub yaw: f32,
    pub pitch: f32,
    /// Whether `yaw`/`pitch` have been seeded from the spawn state or set explicitly.
    pub initialized: bool,
}

impl LookAngles {
    /// Set look angles directly (wrapping yaw and clamping pitch) and mark them initialized.
    pub fn set(&mut self, yaw: f32, pitch: f32) {
        self.yaw = normalize_angle(yaw);
        self.pitch = clamp_pitch(pitch);
        self.initialized = true;
    }

    /// Apply a mouse motion delta in logical pixels (moving right turns clockwise; moving up looks
    /// up unless `aim.invert_y` is enabled).
    pub fn apply_mouse_delta(&mut self, delta: Vec2, aim: AimSettings) {
        let scale = MOUSE_SENSITIVITY * aim.mouse_scale();
        let y_sign = if aim.invert_y { 1.0 } else { -1.0 };
        self.yaw = normalize_angle(self.yaw - delta.x * scale);
        self.pitch = clamp_pitch(self.pitch + y_sign * delta.y * scale);
        self.initialized = true;
    }

    /// Apply gamepad right-stick deflection (`[-1, 1]` per axis) over `dt` seconds.
    pub fn apply_stick(&mut self, stick: Vec2, dt: f32, aim: AimSettings) {
        if stick.length() < STICK_LOOK_DEADZONE {
            return;
        }
        let speed = STICK_LOOK_SPEED * aim.gamepad_scale();
        let y_sign = if aim.invert_y { -1.0 } else { 1.0 };
        self.yaw = normalize_angle(self.yaw - stick.x * speed * dt);
        self.pitch = clamp_pitch(self.pitch + y_sign * stick.y * speed * dt);
        self.initialized = true;
    }

    /// Camera orientation quaternion matching `(yaw, pitch)`.
    pub fn rotation(self) -> Quat {
        look_rotation(self.yaw, self.pitch)
    }
}

/// Buffers this player's 3D Shooter input for the host and tracks local look angles.
pub struct ShooterInputPlugin;

impl Plugin for ShooterInputPlugin {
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
            buffer_shooter_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<ShooterInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<ShooterInput>,
            >,
        );
        app.add_observer(mark_controlled::<Shooter, ShooterInput>);
    }
}

fn reset_look_angles(mut look: ResMut<LookAngles>) {
    *look = LookAngles::default();
}

/// Initialize [`LookAngles`] from the local player's spawn facing as soon as their entity arrives.
fn seed_look_angles(
    mut look: ResMut<LookAngles>,
    player: Option<Single<&ShooterState, With<InputMarker<ShooterInput>>>>,
) {
    if look.initialized {
        return;
    }
    if let Some(state) = player {
        look.set(state.yaw, state.pitch);
    }
}

/// Update [`LookAngles`] in `Update` for instant local camera responsiveness: mouse motion when
/// the cursor is grabbed, and connected gamepads' right sticks. Neither turns the view while a menu
/// is open.
fn update_look_angles(
    mut look: ResMut<LookAngles>,
    time: Res<Time>,
    aim: Option<Res<AimSettings>>,
    mouse_motion: Option<Res<AccumulatedMouseMotion>>,
    cursor: Option<Single<&CursorOptions, With<PrimaryWindow>>>,
    gamepads: Query<&Gamepad>,
    menus: Query<(), MenuOverlay>,
) {
    if !menus.is_empty() {
        return;
    }
    let aim = aim.map(|aim| *aim).unwrap_or_default();
    let grabbed = cursor.is_some_and(|cursor| cursor.grab_mode != CursorGrabMode::None);
    if grabbed
        && let Some(motion) = mouse_motion
        && motion.delta != Vec2::ZERO
    {
        look.apply_mouse_delta(motion.delta, aim);
    }
    let stick = strongest_right_stick(gamepads.iter());
    if stick != Vec2::ZERO {
        look.apply_stick(stick, time.delta_secs(), aim);
    }
}

/// The furthest-pushed right stick across `gamepads`, or `Vec2::ZERO` if none are connected.
fn strongest_right_stick<'a>(gamepads: impl IntoIterator<Item = &'a Gamepad>) -> Vec2 {
    gamepads
        .into_iter()
        .map(Gamepad::right_stick)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec2::ZERO)
}

#[derive(SystemParam)]
struct ShooterActions<'w, 's> {
    up: Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>,
    down: Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>,
    left: Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>,
    right: Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>,
    jump: Single<'w, 's, &'static TriggerState, With<Action<actions::Jump>>>,
    fire: Single<'w, 's, &'static TriggerState, With<Action<actions::Fire>>>,
}

/// Only the locally controlled shooter has an [`InputMarker`]; spectators skip this system.
fn buffer_shooter_input(
    actions: ShooterActions,
    mut look: ResMut<LookAngles>,
    mut shooter: Single<
        (&ShooterState, &mut ActionState<ShooterInput>),
        With<InputMarker<ShooterInput>>,
    >,
) {
    let (state, ref mut input) = *shooter;
    if !look.initialized {
        look.set(state.yaw, state.pitch);
    }
    input.0 = ShooterInput::from_analog(
        strength(actions.up.0, actions.up.1),
        strength(actions.down.0, actions.down.1),
        strength(actions.left.0, actions.left.1),
        strength(actions.right.0, actions.right.1),
        look.yaw,
        look.pitch,
        fired(&actions.jump),
        fired(&actions.fire),
    );
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};

    use bevy::prelude::*;

    use super::{LookAngles, ShooterInput};
    use crate::config::MAX_PITCH;
    use smocka_shared::controls::AimSettings;

    #[test]
    fn opposite_movement_keys_cancel_out_and_angles_sanitize() {
        let input =
            ShooterInput::from_actions(true, true, false, true, TAU + FRAC_PI_2, 5.0, true, false);
        assert_eq!(input.move_z, smocka_shared::controls::AnalogAxis::ZERO);
        assert_eq!(input.move_x, smocka_shared::controls::AnalogAxis::FULL);
        assert!((input.yaw_angle().unwrap() - FRAC_PI_2).abs() < 1e-5);
        assert!((input.pitch_angle().unwrap() - MAX_PITCH).abs() < 1e-5);

        let bad = ShooterInput {
            yaw: f32::NAN,
            pitch: f32::INFINITY,
            ..default()
        };
        assert_eq!(bad.yaw_angle(), None);
        assert_eq!(bad.pitch_angle(), None);
    }

    #[test]
    fn mouse_motion_turns_and_clamps_pitch() {
        let aim = AimSettings::default();
        let mut look = LookAngles::default();
        look.set(0.0, 0.0);
        look.apply_mouse_delta(Vec2::new(100.0, -50.0), aim);
        assert!(look.yaw < 0.0, "moving mouse right turns clockwise");
        assert!(look.pitch > 0.0, "moving mouse up looks up");

        look.apply_mouse_delta(Vec2::new(0.0, -100_000.0), aim);
        assert!((look.pitch - MAX_PITCH).abs() < 1e-5);
        look.apply_mouse_delta(Vec2::new(0.0, 100_000.0), aim);
        assert!((look.pitch + MAX_PITCH).abs() < 1e-5);

        look.set(PI + 0.2, 0.0);
        assert!(look.yaw < 0.0, "yaw wraps into -π..π");
    }

    #[test]
    fn sensitivity_scales_turns_and_invert_y_flips_pitch_for_mouse_and_stick() {
        let normal = AimSettings::default();
        let double = AimSettings {
            mouse_sensitivity: 200,
            gamepad_sensitivity: 200,
            invert_y: false,
        };
        let inverted = AimSettings {
            invert_y: true,
            ..normal
        };

        let mut look_normal = LookAngles::default();
        look_normal.set(0.0, 0.0);
        look_normal.apply_mouse_delta(Vec2::new(40.0, -20.0), normal);

        let mut look_double = LookAngles::default();
        look_double.set(0.0, 0.0);
        look_double.apply_mouse_delta(Vec2::new(40.0, -20.0), double);
        assert!((look_double.yaw - look_normal.yaw * 2.0).abs() < 1e-5);
        assert!((look_double.pitch - look_normal.pitch * 2.0).abs() < 1e-5);

        let mut look_inverted = LookAngles::default();
        look_inverted.set(0.0, 0.0);
        look_inverted.apply_mouse_delta(Vec2::new(40.0, -20.0), inverted);
        assert!((look_inverted.yaw - look_normal.yaw).abs() < 1e-5);
        assert!((look_inverted.pitch + look_normal.pitch).abs() < 1e-5);

        let mut stick_normal = LookAngles::default();
        stick_normal.set(0.0, 0.0);
        stick_normal.apply_stick(Vec2::new(0.5, 0.6), 0.1, normal);

        let mut stick_double = LookAngles::default();
        stick_double.set(0.0, 0.0);
        stick_double.apply_stick(Vec2::new(0.5, 0.6), 0.1, double);
        assert!((stick_double.yaw - stick_normal.yaw * 2.0).abs() < 1e-5);
        assert!((stick_double.pitch - stick_normal.pitch * 2.0).abs() < 1e-5);

        let mut stick_inverted = LookAngles::default();
        stick_inverted.set(0.0, 0.0);
        stick_inverted.apply_stick(Vec2::new(0.5, 0.6), 0.1, inverted);
        assert!((stick_inverted.yaw - stick_normal.yaw).abs() < 1e-5);
        assert!((stick_inverted.pitch + stick_normal.pitch).abs() < 1e-5);
    }
}
