//! Quantized analog movement axes and active input-device tracking (`KeyboardMouse` vs `Gamepad`).

use bevy::input::mouse::MouseMotion;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// How far a gamepad trigger must be pressed, or a stick pushed, to count. Keys are either fully
/// pressed or not.
pub const ACTUATION: f32 = 0.5;
/// Deadzone applied to analog stick movement and steering bindings, remapped smoothly from
/// `[STICK_DEADZONE, 1.0]` to `[0.0, 1.0]`.
pub const STICK_DEADZONE: f32 = 0.15;

/// Stick deflection needed to switch [`InputDevice`] to [`InputDevice::Gamepad`] (above typical
/// drift).
const DEVICE_STICK_THRESHOLD: f32 = 0.35;
/// Squared mouse motion delta (in logical pixels) needed to switch [`InputDevice`] back to
/// [`InputDevice::KeyboardMouse`].
const DEVICE_MOUSE_MOTION_SQ: f32 = 4.0;

/// One quantized analog movement/steering axis in `[-1.0, 1.0]`, packed into a single `i8`
/// (`-127..=127`) for compact, deterministic, `NaN`-free network replication.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
#[serde(transparent)]
pub struct AnalogAxis(i8);

impl AnalogAxis {
    pub const ZERO: Self = Self(0);
    pub const FULL: Self = Self(127);
    pub const NEG_FULL: Self = Self(-127);

    /// Quantize a float in `[-1.0, 1.0]`; non-finite values become [`Self::ZERO`].
    pub fn from_f32(value: f32) -> Self {
        if !value.is_finite() {
            return Self::ZERO;
        }
        Self((value.clamp(-1.0, 1.0) * 127.0).round() as i8)
    }

    /// Quantize opposite digital buttons into `-1.0`, `0.0`, or `1.0`.
    pub fn from_actions(positive: bool, negative: bool) -> Self {
        Self((i8::from(positive) - i8::from(negative)) * 127)
    }

    /// Combine opposite analog strengths in `[0.0, 1.0]` into one signed axis.
    pub fn from_strengths(positive: f32, negative: f32) -> Self {
        Self::from_f32(positive.clamp(0.0, 1.0) - negative.clamp(0.0, 1.0))
    }

    /// Unpack to `[-1.0, 1.0]`, clamping `-128` to `-1.0`.
    pub fn as_f32(self) -> f32 {
        f32::from(self.0.clamp(-127, 127)) / 127.0
    }

    /// Whether the quantized axis is exactly zero.
    pub fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// Combine two [`AnalogAxis`] values into a movement vector clamped to length `<= 1.0`.
/// Preserves partial stick deflection and full 360° angles while keeping keyboard diagonals unit
/// length.
pub fn analog_vec2(x: AnalogAxis, y: AnalogAxis) -> Vec2 {
    Vec2::new(x.as_f32(), y.as_f32()).clamp_length_max(1.0)
}

/// Whether the player most recently used keyboard/mouse or a gamepad, used for context-sensitive
/// HUD hints and gating controller rumble.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum InputDevice {
    #[default]
    KeyboardMouse,
    Gamepad,
}

/// Switches [`InputDevice`] based on the most recent keyboard, mouse, or gamepad activity.
pub(super) fn track_input_device(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse_buttons: Option<Res<ButtonInput<MouseButton>>>,
    mouse_motion: Option<MessageReader<MouseMotion>>,
    gamepads: Query<&Gamepad>,
    mut device: ResMut<InputDevice>,
) {
    let gamepad_active = gamepads.iter().any(|gamepad| {
        gamepad.get_just_pressed().next().is_some()
            || [
                GamepadAxis::LeftStickX,
                GamepadAxis::LeftStickY,
                GamepadAxis::RightStickX,
                GamepadAxis::RightStickY,
            ]
            .into_iter()
            .any(|axis| {
                gamepad
                    .get(axis)
                    .is_some_and(|value| value.abs() > DEVICE_STICK_THRESHOLD)
            })
    });
    // Always drain MouseMotion so stale movement doesn't trigger a flip on a later frame.
    let mouse_moved = mouse_motion.is_some_and(|mut reader| {
        reader
            .read()
            .any(|m| m.delta.length_squared() > DEVICE_MOUSE_MOTION_SQ)
    });
    let kbm_active = keys.is_some_and(|keys| keys.get_just_pressed().next().is_some())
        || mouse_buttons.is_some_and(|mouse| mouse.get_just_pressed().next().is_some())
        || mouse_moved;

    if gamepad_active {
        device.set_if_neq(InputDevice::Gamepad);
    } else if kbm_active {
        device.set_if_neq(InputDevice::KeyboardMouse);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input::mouse::MouseMotion;
    use bevy::prelude::*;

    use super::{AnalogAxis, InputDevice, analog_vec2, track_input_device};

    #[test]
    fn track_input_device_switches_between_keyboard_mouse_and_gamepad() {
        let mut app = App::new();
        app.init_resource::<InputDevice>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.init_resource::<ButtonInput<MouseButton>>();
        app.add_message::<MouseMotion>();

        let pad = app.world_mut().spawn(Gamepad::default()).id();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );

        // Small stick drift does not switch to gamepad.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickX, 0.2);
        app.world_mut().run_system_once(track_input_device).unwrap();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );

        // Strong stick deflection switches to gamepad.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickX, 0.8);
        app.world_mut().run_system_once(track_input_device).unwrap();
        assert_eq!(*app.world().resource::<InputDevice>(), InputDevice::Gamepad);

        // Center stick and press a key -> switches back to keyboard/mouse.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickX, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.world_mut().run_system_once(track_input_device).unwrap();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();

        // Gamepad button press switches to gamepad.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::South);
        app.world_mut().run_system_once(track_input_device).unwrap();
        assert_eq!(*app.world().resource::<InputDevice>(), InputDevice::Gamepad);
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();

        // Mouse motion switches back to keyboard/mouse.
        app.world_mut()
            .resource_mut::<Messages<MouseMotion>>()
            .write(MouseMotion {
                delta: Vec2::new(5.0, 0.0),
            });
        app.world_mut().run_system_once(track_input_device).unwrap();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );
    }

    #[test]
    fn analog_axis_quantizes_clamps_and_preserves_partial_vectors() {
        assert_eq!(AnalogAxis::from_f32(0.0), AnalogAxis::ZERO);
        assert_eq!(AnalogAxis::from_f32(1.0), AnalogAxis::FULL);
        assert_eq!(AnalogAxis::from_f32(-1.0), AnalogAxis::NEG_FULL);
        assert_eq!(AnalogAxis::from_f32(f32::NAN), AnalogAxis::ZERO);
        assert_eq!(AnalogAxis::from_f32(2.5), AnalogAxis::FULL);
        assert_eq!(AnalogAxis::from_f32(-2.5), AnalogAxis::NEG_FULL);
        assert_eq!(AnalogAxis::from_actions(true, true), AnalogAxis::ZERO);
        assert_eq!(AnalogAxis::from_actions(true, false), AnalogAxis::FULL);
        assert_eq!(AnalogAxis::from_actions(false, true), AnalogAxis::NEG_FULL);

        // Full diagonal is clamped to unit length; partial stick preserves magnitude.
        let diag = analog_vec2(AnalogAxis::FULL, AnalogAxis::FULL);
        assert!((diag.length() - 1.0).abs() < 1e-4);
        let half = analog_vec2(AnalogAxis::from_f32(0.5), AnalogAxis::ZERO);
        assert!((half.x - 0.5).abs() < 0.01);
        assert!(half.y.abs() < 1e-4);

        // Deserializing out-of-range -128 clamps cleanly to -1.0.
        let neg_min: AnalogAxis = serde_json::from_str("-128").unwrap();
        assert!((neg_min.as_f32() + 1.0).abs() < 1e-5);
    }
}
