//! Local mouse and gamepad aiming sensitivity settings, commands, and yaw/pitch look helpers.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::minigames::Minigame;
use crate::minigames::util::normalize_angle;

/// Lowest allowed mouse or gamepad look sensitivity (percentage of default).
pub const MIN_SENSITIVITY_PERCENT: u16 = 10;
/// Highest allowed mouse or gamepad look sensitivity (percentage of default).
pub const MAX_SENSITIVITY_PERCENT: u16 = 300;
/// Default look sensitivity (100% = 1.0× base turn rate).
pub const DEFAULT_SENSITIVITY_PERCENT: u16 = 100;
/// Percentage points changed per "-" / "+" click on the Controls screen.
pub const SENSITIVITY_STEP_PERCENT: i32 = 10;

/// Which look sensitivity slider is being adjusted on the Controls screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AimControl {
    /// Mouse look sensitivity.
    MouseSensitivity,
    /// Gamepad right-stick look sensitivity.
    GamepadSensitivity,
}

impl AimControl {
    pub const ALL: [AimControl; 2] = [AimControl::MouseSensitivity, AimControl::GamepadSensitivity];

    /// The label shown on the Controls screen and in logs.
    pub fn name(self) -> &'static str {
        match self {
            AimControl::MouseSensitivity => "Mouse sensitivity",
            AimControl::GamepadSensitivity => "Gamepad look",
        }
    }
}

/// Local aiming preferences, shared by [`AimSettings::GAMES`] (mouse and gamepad look speed, plus
/// vertical axis inversion). Saved between launches in `settings.toml`; headless tests keep
/// defaults.
#[derive(Resource, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct AimSettings {
    /// Mouse look sensitivity as a percentage of the default (`10..=300`, default `100`).
    pub mouse_sensitivity: u16,
    /// Gamepad right-stick look sensitivity as a percentage of the default (`10..=300`, default
    /// `100`).
    pub gamepad_sensitivity: u16,
    /// Invert vertical (pitch) look for both mouse and right stick.
    pub invert_y: bool,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: DEFAULT_SENSITIVITY_PERCENT,
            gamepad_sensitivity: DEFAULT_SENSITIVITY_PERCENT,
            invert_y: false,
        }
    }
}

impl AimSettings {
    /// The minigames with a camera the player aims, which all use these settings.
    pub const GAMES: [Minigame; 4] = [
        Minigame::Shooter3d,
        Minigame::Melee,
        Minigame::Minigolf,
        Minigame::IcefallKeep,
    ];

    /// Current percentage value of `control`.
    pub fn get(self, control: AimControl) -> u16 {
        match control {
            AimControl::MouseSensitivity => self.mouse_sensitivity,
            AimControl::GamepadSensitivity => self.gamepad_sensitivity,
        }
    }

    fn get_mut(&mut self, control: AimControl) -> &mut u16 {
        match control {
            AimControl::MouseSensitivity => &mut self.mouse_sensitivity,
            AimControl::GamepadSensitivity => &mut self.gamepad_sensitivity,
        }
    }

    /// Multiplier applied to base mouse look sensitivity (`0.1..=3.0`).
    pub fn mouse_scale(self) -> f32 {
        f32::from(
            self.mouse_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
        ) / 100.0
    }

    /// Multiplier applied to base gamepad right-stick look speed (`0.1..=3.0`).
    pub fn gamepad_scale(self) -> f32 {
        f32::from(
            self.gamepad_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
        ) / 100.0
    }

    /// Clamp out-of-range sensitivity values that may have been edited by hand in `settings.toml`.
    pub fn sanitized(self) -> Self {
        Self {
            mouse_sensitivity: self
                .mouse_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
            gamepad_sensitivity: self
                .gamepad_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
            invert_y: self.invert_y,
        }
    }
}

/// How a sensitivity percentage reads on the Controls screen, e.g. `"100%"`.
pub fn sensitivity_label(percent: u16) -> String {
    format!("{percent}%")
}

/// Apply a mouse motion delta in logical pixels to `(yaw, pitch)` using `sensitivity`, clamping
/// `pitch` to `pitch_range` and respecting [`AimSettings::mouse_scale`] and
/// [`AimSettings::invert_y`].
pub fn apply_mouse_look(
    yaw: &mut f32,
    pitch: &mut f32,
    delta: Vec2,
    sensitivity: f32,
    pitch_range: (f32, f32),
    aim: AimSettings,
) {
    let scale = sensitivity * aim.mouse_scale();
    let y_sign = if aim.invert_y { 1.0 } else { -1.0 };
    *yaw = normalize_angle(*yaw - delta.x * scale);
    *pitch = (*pitch + y_sign * delta.y * scale).clamp(pitch_range.0, pitch_range.1);
}

/// Apply gamepad right-stick deflection (`[-1, 1]` per axis) over `dt` seconds to `(yaw, pitch)`.
/// Returns `true` if `stick` exceeded `deadzone` and updated the angles.
#[allow(clippy::too_many_arguments)]
pub fn apply_stick_look(
    yaw: &mut f32,
    pitch: &mut f32,
    stick: Vec2,
    dt: f32,
    speed: f32,
    deadzone: f32,
    pitch_range: (f32, f32),
    aim: AimSettings,
) -> bool {
    if stick.length() < deadzone {
        return false;
    }
    let rate = speed * aim.gamepad_scale();
    let y_sign = if aim.invert_y { -1.0 } else { 1.0 };
    *yaw = normalize_angle(*yaw - stick.x * rate * dt);
    *pitch = (*pitch + y_sign * stick.y * rate * dt).clamp(pitch_range.0, pitch_range.1);
    true
}

/// The furthest-pushed right stick across `gamepads`, or `Vec2::ZERO` if none are connected.
pub fn strongest_right_stick<'a>(gamepads: impl IntoIterator<Item = &'a Gamepad>) -> Vec2 {
    gamepads
        .into_iter()
        .map(Gamepad::right_stick)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec2::ZERO)
}

/// Command: step one [`AimControl`] sensitivity by `steps * SENSITIVITY_STEP_PERCENT`, clamped to
/// `MIN_SENSITIVITY_PERCENT..=MAX_SENSITIVITY_PERCENT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeAimSensitivity {
    pub control: AimControl,
    pub steps: i32,
}

impl Command for ChangeAimSensitivity {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut aim) = world.get_resource_mut::<AimSettings>() else {
            error!(
                "Can't change {}: there are no aim settings",
                self.control.name()
            );
            return;
        };
        let value = aim.get_mut(self.control);
        let before = *value;
        let delta = self.steps.saturating_mul(SENSITIVITY_STEP_PERCENT);
        let after = i32::from(before).saturating_add(delta).clamp(
            i32::from(MIN_SENSITIVITY_PERCENT),
            i32::from(MAX_SENSITIVITY_PERCENT),
        ) as u16;
        if after == before {
            debug!(
                "{} stays at {}",
                self.control.name(),
                sensitivity_label(before)
            );
            return;
        }
        info!(
            "{} {} -> {}",
            self.control.name(),
            sensitivity_label(before),
            sensitivity_label(after)
        );
        *value = after;
    }
}

/// Command: flip [`AimSettings::invert_y`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleInvertY;

impl Command for ToggleInvertY {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut aim) = world.get_resource_mut::<AimSettings>() else {
            error!("Can't toggle Invert Y: there are no aim settings");
            return;
        };
        let before = aim.invert_y;
        aim.invert_y = !before;
        info!(
            "Invert Y {} -> {}",
            if before { "On" } else { "Off" },
            if aim.invert_y { "On" } else { "Off" }
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        AimControl, AimSettings, ChangeAimSensitivity, DEFAULT_SENSITIVITY_PERCENT,
        MAX_SENSITIVITY_PERCENT, MIN_SENSITIVITY_PERCENT, SENSITIVITY_STEP_PERCENT, ToggleInvertY,
        sensitivity_label,
    };

    #[test]
    fn aim_settings_sanitize_step_clamp_and_toggle_invert_y() {
        let edited = AimSettings {
            mouse_sensitivity: 0,
            gamepad_sensitivity: 999,
            invert_y: true,
        };
        assert_eq!(
            edited.sanitized(),
            AimSettings {
                mouse_sensitivity: MIN_SENSITIVITY_PERCENT,
                gamepad_sensitivity: MAX_SENSITIVITY_PERCENT,
                invert_y: true,
            }
        );
        assert!((AimSettings::default().mouse_scale() - 1.0).abs() < 1e-6);
        assert_eq!(sensitivity_label(150), "150%");

        let loaded: AimSettings = toml::from_str("mouse_sensitivity = 140\n").unwrap();
        assert_eq!(
            loaded,
            AimSettings {
                mouse_sensitivity: 140,
                ..AimSettings::default()
            }
        );

        let mut world = World::new();
        world.init_resource::<AimSettings>();
        world.commands().queue(ChangeAimSensitivity {
            control: AimControl::MouseSensitivity,
            steps: 3,
        });
        world.commands().queue(ChangeAimSensitivity {
            control: AimControl::GamepadSensitivity,
            steps: -100,
        });
        world.commands().queue(ToggleInvertY);
        world.flush();
        let aim = *world.resource::<AimSettings>();
        assert_eq!(
            aim.mouse_sensitivity,
            DEFAULT_SENSITIVITY_PERCENT + (3 * SENSITIVITY_STEP_PERCENT) as u16
        );
        assert_eq!(aim.gamepad_sensitivity, MIN_SENSITIVITY_PERCENT);
        assert!(aim.invert_y);

        world.commands().queue(ChangeAimSensitivity {
            control: AimControl::MouseSensitivity,
            steps: 100,
        });
        world.flush();
        assert_eq!(
            world.resource::<AimSettings>().mouse_sensitivity,
            MAX_SENSITIVITY_PERCENT
        );
    }
}
