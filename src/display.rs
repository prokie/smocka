//! Local display and 3D graphics preferences: fullscreen, `VSync`, live FPS counter, 3D field of
//! view, 3D shadows, and 3D glow.
//!
//! Like [`VolumeSettings`](crate::sound::VolumeSettings) and [`Controls`](crate::controls::Controls),
//! [`DisplaySettings`] defaults to safe values in headless tests; only the real game loads and
//! saves it via [`MenuPlugin`](crate::menu::MenuPlugin).

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
use serde::{Deserialize, Serialize};

/// Narrowest allowed vertical field of view in 3D minigames (degrees).
pub const MIN_FOV_DEGREES: u16 = 45;
/// Widest allowed vertical field of view in 3D minigames (degrees).
pub const MAX_FOV_DEGREES: u16 = 90;
/// Default vertical field of view in 3D minigames (degrees; ~91° horizontal on 16:9).
pub const DEFAULT_FOV_DEGREES: u16 = 60;
/// Degrees changed per "-" / "+" click on the Display screen.
pub const FOV_STEP_DEGREES: i32 = 5;

/// One on/off display preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayToggle {
    /// Borderless fullscreen on the current monitor.
    Fullscreen,
    /// Synchronize frames with the display refresh rate.
    Vsync,
    /// Show the live frames-per-second readout in the top-right corner.
    ShowFps,
    /// Cast real-time directional shadows in 3D minigames.
    Shadows,
    /// Let bright things glow in 3D minigames.
    Glow,
    /// Enable SSAO, contact shadows, screen-space reflections, SMAA, CAS, and atmosphere in 3D
    /// minigames.
    HighQuality,
}

impl DisplayToggle {
    /// The label shown on the Display screen and in logs.
    pub fn name(self) -> &'static str {
        match self {
            DisplayToggle::Fullscreen => "Fullscreen",
            DisplayToggle::Vsync => "VSync",
            DisplayToggle::ShowFps => "Show FPS",
            DisplayToggle::Shadows => "3D Shadows",
            DisplayToggle::Glow => "3D Glow",
            DisplayToggle::HighQuality => "3D High quality",
        }
    }
}

/// Local display and 3D graphics settings, remembered between launches in `settings.toml`.
#[derive(Resource, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct DisplaySettings {
    /// Borderless fullscreen on the current monitor when `true`, or a normal window when `false`.
    pub fullscreen: bool,
    /// Synchronize presentation with the display's refresh rate.
    pub vsync: bool,
    /// Show the live FPS counter overlay in the top-right corner.
    pub show_fps: bool,
    /// Vertical field of view for 3D minigames, in degrees (`45..=90`, default `60`).
    pub fov_degrees: u16,
    /// Render directional shadow maps in 3D minigames.
    pub shadows: bool,
    /// Blur light around bright things (bloom) in 3D minigames.
    pub glow: bool,
    /// Enable high-quality 3D effects (SSAO, contact shadows, screen-space reflections, SMAA, CAS,
    /// procedural atmosphere). Off by default so laptops stay fast.
    pub high_quality: bool,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            vsync: true,
            show_fps: false,
            fov_degrees: DEFAULT_FOV_DEGREES,
            shadows: true,
            glow: true,
            high_quality: false,
        }
    }
}

impl DisplaySettings {
    /// Current state of `toggle`.
    pub fn get_toggle(self, toggle: DisplayToggle) -> bool {
        match toggle {
            DisplayToggle::Fullscreen => self.fullscreen,
            DisplayToggle::Vsync => self.vsync,
            DisplayToggle::ShowFps => self.show_fps,
            DisplayToggle::Shadows => self.shadows,
            DisplayToggle::Glow => self.glow,
            DisplayToggle::HighQuality => self.high_quality,
        }
    }

    fn get_toggle_mut(&mut self, toggle: DisplayToggle) -> &mut bool {
        match toggle {
            DisplayToggle::Fullscreen => &mut self.fullscreen,
            DisplayToggle::Vsync => &mut self.vsync,
            DisplayToggle::ShowFps => &mut self.show_fps,
            DisplayToggle::Shadows => &mut self.shadows,
            DisplayToggle::Glow => &mut self.glow,
            DisplayToggle::HighQuality => &mut self.high_quality,
        }
    }

    /// Vertical field of view in radians, clamped to the supported range.
    pub fn fov_radians(self) -> f32 {
        f32::from(self.fov_degrees.clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES)).to_radians()
    }

    /// Bevy [`WindowMode`] matching [`Self::fullscreen`].
    pub fn window_mode(self) -> WindowMode {
        if self.fullscreen {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        } else {
            WindowMode::Windowed
        }
    }

    /// Bevy [`PresentMode`] matching [`Self::vsync`].
    pub fn present_mode(self) -> PresentMode {
        if self.vsync {
            PresentMode::AutoVsync
        } else {
            PresentMode::AutoNoVsync
        }
    }

    /// Clamp out-of-range values that may have been edited by hand in `settings.toml`.
    pub fn sanitized(self) -> Self {
        Self {
            fov_degrees: self.fov_degrees.clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES),
            ..self
        }
    }
}

/// How a toggle value reads on screen: `"On"` or `"Off"`.
pub fn toggle_label(enabled: bool) -> &'static str {
    if enabled { "On" } else { "Off" }
}

/// How [`DisplaySettings::fov_degrees`] reads on screen, e.g. `"60°"`.
pub fn fov_label(degrees: u16) -> String {
    format!("{degrees}°")
}

/// Command: flip one boolean [`DisplayToggle`] in [`DisplaySettings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleDisplay(pub DisplayToggle);

impl Command for ToggleDisplay {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<DisplaySettings>() else {
            error!(
                "Can't change {}: there are no display settings",
                self.0.name()
            );
            return;
        };
        let value = settings.get_toggle_mut(self.0);
        let before = *value;
        *value = !before;
        info!(
            "{} {} -> {}",
            self.0.name(),
            toggle_label(before),
            toggle_label(!before)
        );
    }
}

/// Command: step the 3D vertical field of view by `steps * FOV_STEP_DEGREES`, clamped to
/// `MIN_FOV_DEGREES..=MAX_FOV_DEGREES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeFov(pub i32);

impl Command for ChangeFov {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<DisplaySettings>() else {
            error!("Can't change 3D field of view: there are no display settings");
            return;
        };
        let before = settings.fov_degrees;
        let delta = self.0.saturating_mul(FOV_STEP_DEGREES);
        let after = i32::from(before)
            .saturating_add(delta)
            .clamp(i32::from(MIN_FOV_DEGREES), i32::from(MAX_FOV_DEGREES))
            as u16;
        if after == before {
            debug!("3D Field of view stays at {}", fov_label(before));
            return;
        }
        info!(
            "3D Field of view {} -> {}",
            fov_label(before),
            fov_label(after)
        );
        settings.fov_degrees = after;
    }
}

/// Command: restore [`DisplaySettings`] to their defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetDisplaySettings;

impl Command for ResetDisplaySettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<DisplaySettings>() else {
            return;
        };
        let defaults = DisplaySettings::default();
        if *settings == defaults {
            debug!("Not resetting display settings: they're already the defaults");
            return;
        }
        *settings = defaults;
        info!("Display settings reset to the defaults");
    }
}

/// Keeps the primary window's fullscreen and `VSync` mode in sync with [`DisplaySettings`].
pub struct DisplayPlugin;

impl Plugin for DisplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DisplaySettings>();
        app.add_systems(
            Update,
            apply_window_settings.run_if(resource_changed::<DisplaySettings>),
        );
    }
}

/// Apply [`DisplaySettings::fullscreen`] and [`DisplaySettings::vsync`] to the primary window when
/// they differ from its current state.
fn apply_window_settings(
    settings: Res<DisplaySettings>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let Ok(mut window) = windows.single_mut() else {
        return;
    };
    let target_mode = settings.window_mode();
    if window.mode != target_mode {
        window.mode = target_mode;
    }
    let target_present = settings.present_mode();
    if window.present_mode != target_present {
        window.present_mode = target_present;
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};

    use super::{
        ChangeFov, DEFAULT_FOV_DEGREES, DisplayPlugin, DisplaySettings, DisplayToggle,
        FOV_STEP_DEGREES, MAX_FOV_DEGREES, MIN_FOV_DEGREES, ResetDisplaySettings, ToggleDisplay,
        fov_label, toggle_label,
    };

    #[test]
    fn edited_display_settings_are_made_safe() {
        let low = DisplaySettings {
            fov_degrees: 10,
            ..default()
        };
        assert_eq!(low.sanitized().fov_degrees, MIN_FOV_DEGREES);
        let high = DisplaySettings {
            fov_degrees: 180,
            ..default()
        };
        assert_eq!(high.sanitized().fov_degrees, MAX_FOV_DEGREES);
    }

    #[test]
    fn missing_display_fields_load_as_defaults() {
        let loaded: DisplaySettings = toml::from_str("show_fps = true\n").unwrap();
        assert_eq!(
            loaded,
            DisplaySettings {
                show_fps: true,
                ..DisplaySettings::default()
            }
        );
    }

    #[test]
    fn commands_toggle_step_clamp_and_reset_display_settings() {
        let mut world = World::new();
        world.init_resource::<DisplaySettings>();

        world
            .commands()
            .queue(ToggleDisplay(DisplayToggle::ShowFps));
        world
            .commands()
            .queue(ToggleDisplay(DisplayToggle::Shadows));
        world
            .commands()
            .queue(ToggleDisplay(DisplayToggle::HighQuality));
        world.commands().queue(ChangeFov(2));
        world.flush();
        let settings = *world.resource::<DisplaySettings>();
        assert!(settings.show_fps);
        assert!(!settings.shadows);
        assert!(settings.high_quality);
        assert_eq!(
            settings.fov_degrees,
            DEFAULT_FOV_DEGREES + (2 * FOV_STEP_DEGREES) as u16
        );

        world.commands().queue(ChangeFov(100));
        world.flush();
        assert_eq!(
            world.resource::<DisplaySettings>().fov_degrees,
            MAX_FOV_DEGREES
        );

        world.commands().queue(ChangeFov(-100));
        world.flush();
        assert_eq!(
            world.resource::<DisplaySettings>().fov_degrees,
            MIN_FOV_DEGREES
        );

        world.commands().queue(ResetDisplaySettings);
        world.flush();
        assert_eq!(
            *world.resource::<DisplaySettings>(),
            DisplaySettings::default()
        );
    }

    #[test]
    fn labels_format_toggles_and_fov() {
        assert_eq!(toggle_label(true), "On");
        assert_eq!(toggle_label(false), "Off");
        assert_eq!(fov_label(60), "60°");
    }

    #[test]
    fn plugin_applies_fullscreen_and_vsync_to_primary_window() {
        let mut app = App::new();
        app.add_plugins(DisplayPlugin);
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();

        app.update();
        assert_eq!(
            app.world().get::<Window>(window).unwrap().mode,
            WindowMode::Windowed
        );
        assert_eq!(
            app.world().get::<Window>(window).unwrap().present_mode,
            PresentMode::AutoVsync
        );

        app.world_mut()
            .commands()
            .queue(ToggleDisplay(DisplayToggle::Fullscreen));
        app.world_mut()
            .commands()
            .queue(ToggleDisplay(DisplayToggle::Vsync));
        app.update();
        assert_eq!(
            app.world().get::<Window>(window).unwrap().mode,
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        );
        assert_eq!(
            app.world().get::<Window>(window).unwrap().present_mode,
            PresentMode::AutoNoVsync
        );
    }
}
