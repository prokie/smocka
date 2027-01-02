//! Local display and 3D graphics preferences: fullscreen, `VSync`, FPS cap / frame pacing, live
//! FPS counter, 3D field of view, 3D shadows, and 3D glow.
//!
//! Like [`VolumeSettings`](crate::sound::VolumeSettings) and
//! [`Controls`](crate::controls::Controls), [`DisplaySettings`] defaults to safe values in headless
//! tests; only the real game loads and saves it via `MenuPlugin`.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
use serde::{Deserialize, Serialize};
use wgpu_types::DeviceType;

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

/// Optional software frame-rate cap for low-latency frame pacing (especially useful when `VSync`
/// is off).
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FpsCap {
    /// Do not pace frames in software.
    Uncapped,
    Fps60,
    #[default]
    Fps120,
    Fps144,
    Fps240,
}

impl FpsCap {
    /// Every supported FPS cap in display order.
    pub const ALL: [Self; 5] = [
        Self::Uncapped,
        Self::Fps60,
        Self::Fps120,
        Self::Fps144,
        Self::Fps240,
    ];

    /// Label shown on the Display screen and in logs.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Uncapped => "Uncapped",
            Self::Fps60 => "60 FPS",
            Self::Fps120 => "120 FPS",
            Self::Fps144 => "144 FPS",
            Self::Fps240 => "240 FPS",
        }
    }

    /// Target frame interval for this cap, or `None` when uncapped.
    pub fn frame_duration(self) -> Option<Duration> {
        let hz: f64 = match self {
            Self::Uncapped => return None,
            Self::Fps60 => 60.0,
            Self::Fps120 => 120.0,
            Self::Fps144 => 144.0,
            Self::Fps240 => 240.0,
        };
        Some(Duration::from_secs_f64(1.0 / hz))
    }

    /// Step through [`Self::ALL`] by `delta`, clamped at both ends.
    pub fn step(self, delta: i32) -> Self {
        let index = Self::ALL.iter().position(|&cap| cap == self).unwrap_or(0) as i32;
        let next = index
            .saturating_add(delta)
            .clamp(0, (Self::ALL.len() - 1) as i32) as usize;
        Self::ALL[next]
    }

    /// Whether this is the lowest option (`Uncapped`).
    pub fn is_min(self) -> bool {
        self == Self::ALL[0]
    }

    /// Whether this is the highest option (`240 FPS`).
    pub fn is_max(self) -> bool {
        self == Self::ALL[Self::ALL.len() - 1]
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
    /// Optional low-latency software frame-rate cap.
    pub fps_cap: FpsCap,
    /// Show the live FPS counter overlay in the top-right corner.
    pub show_fps: bool,
    /// Vertical field of view for 3D minigames, in degrees (`45..=90`, default `60`).
    pub fov_degrees: u16,
    /// Render directional shadow maps in 3D minigames.
    pub shadows: bool,
    /// Blur light around bright things (bloom) in 3D minigames.
    pub glow: bool,
    /// Enable high-quality 3D effects (SSAO, contact shadows, screen-space reflections, SMAA, CAS,
    /// procedural atmosphere). Until the player chooses, [`DisplayPlugin`] turns it on with a separate
    /// graphics card. It's too much for the one in most laptops' processors.
    ///
    /// It isn't saved, but what they chose is.
    #[serde(skip_serializing)]
    pub high_quality: bool,
    /// What the player chose for [`Self::high_quality`], if they ever did.
    pub high_quality_chosen: Option<bool>,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            vsync: true,
            fps_cap: FpsCap::default(),
            show_fps: false,
            fov_degrees: DEFAULT_FOV_DEGREES,
            shadows: true,
            glow: true,
            high_quality: false,
            high_quality_chosen: None,
        }
    }
}

impl DisplaySettings {
    /// The defaults with this graphics card, or without any.
    fn defaults_with(card: Option<&RenderAdapterInfo>) -> Self {
        Self {
            high_quality: card.is_some_and(|card| card.device_type == DeviceType::DiscreteGpu),
            ..default()
        }
    }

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

    /// Clamp out-of-range values that may have been edited by hand in `settings.toml`, and work out
    /// whether the player chose [`Self::high_quality`].
    ///
    /// Versions up to 0.3.8 saved it whether they did or not. It was off by default then, so they
    /// must have if it's on. If it's off, they most likely never touched it.
    pub fn sanitized(self) -> Self {
        let chosen = self
            .high_quality_chosen
            .or(self.high_quality.then_some(true));
        Self {
            fov_degrees: self.fov_degrees.clamp(MIN_FOV_DEGREES, MAX_FOV_DEGREES),
            high_quality: chosen.unwrap_or_default(),
            high_quality_chosen: chosen,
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
        if self.0 == DisplayToggle::HighQuality {
            settings.high_quality_chosen = Some(!before);
        }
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

/// Command: step [`DisplaySettings::fps_cap`] by `self.0` options, clamped at both ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeFpsCap(pub i32);

impl Command for ChangeFpsCap {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<DisplaySettings>() else {
            error!("Can't change FPS cap: there are no display settings");
            return;
        };
        let before = settings.fps_cap;
        let after = before.step(self.0);
        if after == before {
            debug!("FPS cap stays at {}", before.label());
            return;
        }
        info!("FPS cap {} -> {}", before.label(), after.label());
        settings.fps_cap = after;
    }
}

/// Command: restore [`DisplaySettings`] to their defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetDisplaySettings;

impl Command for ResetDisplaySettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let defaults = DisplaySettings::defaults_with(world.get_resource());
        let Some(mut settings) = world.get_resource_mut::<DisplaySettings>() else {
            return;
        };
        if *settings == defaults {
            debug!("Not resetting display settings: they're already the defaults");
            return;
        }
        *settings = defaults;
        info!("Display settings reset to the defaults");
    }
}

/// Tracks the completion time of the previous frame for low-latency software frame pacing.
#[derive(Resource, Debug, Default)]
struct FramePacer {
    last_frame: Option<Instant>,
}

/// Margin subtracted before coarse `thread::sleep` so the final spin-wait hits the deadline
/// accurately without OS sleep overshoot.
const SLEEP_SPIN_MARGIN: Duration = Duration::from_micros(1500);
const MIN_SLEEP_THRESHOLD: Duration = Duration::from_millis(2);

/// Keeps the primary window's fullscreen and `VSync` mode in sync with [`DisplaySettings`], and
/// applies software frame pacing when [`DisplaySettings::fps_cap`] is enabled. Also decides on
/// [`DisplaySettings::high_quality`] for players who haven't.
pub struct DisplayPlugin;

impl Plugin for DisplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DisplaySettings>();
        app.init_resource::<FramePacer>();
        app.add_systems(
            Update,
            apply_window_settings.run_if(resource_changed::<DisplaySettings>),
        );
        app.add_systems(Last, pace_frames);
    }

    /// Bevy knows the graphics card by now, and nothing has been drawn yet.
    fn finish(&self, app: &mut App) {
        let world = app.world_mut();
        let Some(card) = world.get_resource::<RenderAdapterInfo>() else {
            return;
        };
        let (name, kind) = (card.name.clone(), card.device_type);
        let wanted = DisplaySettings::defaults_with(Some(card)).high_quality;
        let mut settings = world.resource_mut::<DisplaySettings>();
        if settings.high_quality_chosen.is_none() {
            settings.high_quality = wanted;
            info!(
                "3D High quality is {} by default with {name} ({kind:?})",
                toggle_label(wanted)
            );
        }
    }
}

/// Low-latency frame pacer: sleeps coarsely until shortly before the frame deadline, then
/// spin-waits for sub-millisecond accuracy. Skipped in headless tests without a [`PrimaryWindow`].
fn pace_frames(
    settings: Res<DisplaySettings>,
    windows: Query<(), With<PrimaryWindow>>,
    mut pacer: ResMut<FramePacer>,
) {
    let Some(target) = settings.fps_cap.frame_duration() else {
        pacer.last_frame = None;
        return;
    };
    if windows.is_empty() {
        pacer.last_frame = None;
        return;
    }
    if let Some(prev) = pacer.last_frame {
        let deadline = prev + target;
        let now = Instant::now();
        if let Some(remaining) = deadline.checked_duration_since(now) {
            if remaining > MIN_SLEEP_THRESHOLD
                && let Some(sleep_for) = remaining.checked_sub(SLEEP_SPIN_MARGIN)
            {
                std::thread::sleep(sleep_for);
            }
            while Instant::now() < deadline {
                std::hint::spin_loop();
            }
        }
    }
    pacer.last_frame = Some(Instant::now());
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
    use bevy::render::renderer::RenderAdapterInfo;
    use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
    use wgpu_types::{AdapterInfo, Backend, DeviceType};

    use super::{
        ChangeFov, ChangeFpsCap, DEFAULT_FOV_DEGREES, DisplayPlugin, DisplaySettings,
        DisplayToggle, FOV_STEP_DEGREES, FpsCap, MAX_FOV_DEGREES, MIN_FOV_DEGREES,
        ResetDisplaySettings, ToggleDisplay, fov_label, toggle_label,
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

    /// The settings after starting the game with this kind of graphics card.
    fn started_with(kind: DeviceType, saved: &str) -> App {
        let loaded: DisplaySettings = toml::from_str(saved).unwrap();
        let card = AdapterInfo::new(kind, Backend::Vulkan);
        let mut app = App::new();
        app.insert_resource(loaded.sanitized())
            .insert_resource(RenderAdapterInfo::new(card))
            .add_plugins(DisplayPlugin);
        app.finish();
        app
    }

    #[test]
    fn the_graphics_card_decides_on_high_quality_until_the_player_does() {
        use DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};

        let on = |app: &App| app.world().resource::<DisplaySettings>().high_quality;
        for kind in [DiscreteGpu, IntegratedGpu, VirtualGpu, Cpu, Other] {
            let separate = kind == DiscreteGpu;
            assert_eq!(on(&started_with(kind, "")), separate, "{kind:?}");
            // From before this was saved separately: off was the default, so on was chosen.
            assert_eq!(on(&started_with(kind, "high_quality = false")), separate);
            assert!(on(&started_with(kind, "high_quality = true")));
            assert!(on(&started_with(kind, "high_quality_chosen = true")));
            assert!(!on(&started_with(kind, "high_quality_chosen = false")));
        }
    }

    #[test]
    fn only_a_choice_of_high_quality_is_saved_and_a_reset_forgets_it() {
        let mut app = started_with(DeviceType::DiscreteGpu, "");
        let saved = |app: &App| toml::to_string(app.world().resource::<DisplaySettings>()).unwrap();
        assert!(!saved(&app).contains("high_quality"), "nobody chose it");

        let world = app.world_mut();
        world
            .commands()
            .queue(ToggleDisplay(DisplayToggle::HighQuality));
        world.flush();
        assert!(!world.resource::<DisplaySettings>().high_quality);
        let after = started_with(DeviceType::DiscreteGpu, &saved(&app));
        assert!(!after.world().resource::<DisplaySettings>().high_quality);

        let world = app.world_mut();
        world.commands().queue(ResetDisplaySettings);
        world.flush();
        assert!(world.resource::<DisplaySettings>().high_quality);
        assert!(!saved(&app).contains("high_quality"));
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
    fn fps_cap_steps_clamps_formats_and_resets() {
        assert_eq!(FpsCap::Uncapped.frame_duration(), None);
        assert!(FpsCap::Fps60.frame_duration().is_some());
        assert!(FpsCap::Fps240.frame_duration() < FpsCap::Fps60.frame_duration());
        assert!(FpsCap::Uncapped.is_min());
        assert!(FpsCap::Fps240.is_max());
        assert_eq!(FpsCap::Uncapped.step(-5), FpsCap::Uncapped);
        assert_eq!(FpsCap::Uncapped.step(1), FpsCap::Fps60);
        assert_eq!(FpsCap::Fps60.step(10), FpsCap::Fps240);
        assert_eq!(FpsCap::Fps144.label(), "144 FPS");

        let mut world = World::new();
        world.init_resource::<DisplaySettings>();
        assert_eq!(world.resource::<DisplaySettings>().fps_cap, FpsCap::Fps120);
        world.commands().queue(ChangeFpsCap(-2));
        world.flush();
        assert_eq!(
            world.resource::<DisplaySettings>().fps_cap,
            FpsCap::Uncapped
        );

        world.commands().queue(ResetDisplaySettings);
        world.flush();
        assert_eq!(world.resource::<DisplaySettings>().fps_cap, FpsCap::Fps120);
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
