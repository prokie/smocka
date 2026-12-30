//! This player's controls: which keys, gamepad buttons and stick directions do what in each
//! minigame.
//!
//! They're read with [`bevy_enhanced_input`] on this machine only. Each minigame turns its actions
//! into its own small input (`PongInput`, `RacingInput`, `ShootoutInput`, `RoyaleInput`,
//! `SumoInput`, `CurveInput`, `DodgeInput`, `SkiInput`, `MeleeInput`, `MinigolfInput`,
//! `CourseInput`, `BlendInput`, `KeepInput`) and sends that to the host, so the network never sees
//! which controls anyone uses.
//!
//! Players change them on the main menu's Controls screen, and they're remembered between launches
//! (see `Controls::load`).

mod aim;
mod analog;
mod bindings;
mod plugin;

pub use aim::{
    AimControl, AimSettings, ChangeAimSensitivity, DEFAULT_SENSITIVITY_PERCENT,
    MAX_SENSITIVITY_PERCENT, MIN_SENSITIVITY_PERCENT, SENSITIVITY_STEP_PERCENT, ToggleInvertY,
    apply_mouse_look, apply_stick_look, sensitivity_label, strongest_right_stick,
};
pub use analog::{ACTUATION, AnalogAxis, InputDevice, STICK_DEADZONE, analog_vec2};
pub use bindings::{
    BindingColumn, Control, ControlAction, ControlInfo, Controls, RESERVED_KEY, Verb, legacy_action,
};
pub use plugin::{ControlsPlugin, MinigameControls, actions, axis_value, fired, strength};
