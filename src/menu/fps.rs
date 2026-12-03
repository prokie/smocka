//! Persistent live FPS counter badge in the top-right corner, toggled by
//! [`DisplaySettings::show_fps`].

use bevy::picking::Pickable;
use bevy::prelude::*;

use crate::display::DisplaySettings;

/// How often the displayed FPS number refreshes (seconds), keeping digits easy to read without
/// flickering every frame.
const FPS_REFRESH_INTERVAL: f32 = 0.25;
/// Above all menus (including `DisplayScreen` at `GlobalZIndex(20)`) so toggling `Show FPS` gives
/// immediate visual confirmation.
const FPS_Z_INDEX: i32 = 100;
const FPS_BG: Color = Color::srgba(0.05, 0.07, 0.12, 0.72);
const FPS_HIGH_COLOR: Color = Color::srgb(0.84, 0.96, 0.84);
const FPS_MID_COLOR: Color = Color::srgb(1.0, 0.84, 0.42);
const FPS_LOW_COLOR: Color = Color::srgb(1.0, 0.48, 0.44);

/// Spawns and updates the top-right FPS readout whenever [`DisplaySettings::show_fps`] is enabled.
pub(super) struct FpsOverlayPlugin;

impl Plugin for FpsOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_fps_overlay);
        app.add_systems(
            Update,
            update_fps_overlay.run_if(any_with_component::<FpsOverlay>),
        );
    }
}

/// Root pill container for the top-right FPS badge.
#[derive(Component)]
pub struct FpsOverlay;

/// The `"60 FPS"` text node inside [`FpsOverlay`].
#[derive(Component)]
pub struct FpsText;

/// Accumulates real frame deltas into a smooth, low-jitter FPS reading refreshed every
/// [`FPS_REFRESH_INTERVAL`] seconds.
#[derive(Default, Debug, Clone, Copy)]
pub struct FpsSampler {
    frames: u32,
    elapsed: f32,
    has_initial: bool,
}

impl FpsSampler {
    /// Record one frame of `dt_secs` wall-clock time; returns a fresh rounded FPS value whenever
    /// the readout should update.
    pub fn sample(&mut self, dt_secs: f32) -> Option<u32> {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return None;
        }
        if !self.has_initial {
            self.has_initial = true;
            return Some(round_fps(1.0 / dt_secs));
        }
        self.frames = self.frames.saturating_add(1);
        self.elapsed += dt_secs;
        if self.elapsed >= FPS_REFRESH_INTERVAL {
            let fps = round_fps(self.frames as f32 / self.elapsed);
            self.frames = 0;
            self.elapsed = 0.0;
            return Some(fps);
        }
        None
    }
}

fn round_fps(fps: f32) -> u32 {
    fps.round().clamp(0.0, 9999.0) as u32
}

/// Format an FPS sample for display, e.g. `"60 FPS"`.
pub fn fps_label(fps: u32) -> String {
    format!("{fps} FPS")
}

/// Subtle readability tint for `fps`: calm pale green at 55+, amber at 30–54, soft red below 30.
pub fn fps_color(fps: u32) -> Color {
    if fps >= 55 {
        FPS_HIGH_COLOR
    } else if fps >= 30 {
        FPS_MID_COLOR
    } else {
        FPS_LOW_COLOR
    }
}

pub(super) fn spawn_fps_overlay(mut commands: Commands) {
    commands
        .spawn((
            FpsOverlay,
            GlobalZIndex(FPS_Z_INDEX),
            Pickable::IGNORE,
            Visibility::Hidden,
            BackgroundColor(FPS_BG),
            Node {
                position_type: PositionType::Absolute,
                top: px(8),
                right: px(10),
                padding: UiRect::axes(px(8), px(4)),
                border_radius: BorderRadius::all(px(5)),
                ..default()
            },
        ))
        .with_children(|badge| {
            badge.spawn((
                FpsText,
                Pickable::IGNORE,
                Text::new("-- FPS"),
                TextFont {
                    font_size: FontSize::Px(14.0),
                    ..default()
                },
                TextColor(FPS_HIGH_COLOR),
                TextLayout::no_wrap(),
            ));
        });
}

pub(super) fn update_fps_overlay(
    settings: Option<Res<DisplaySettings>>,
    time: Res<Time<Real>>,
    mut sampler: Local<FpsSampler>,
    mut overlay: Single<&mut Visibility, With<FpsOverlay>>,
    mut text: Single<(&mut Text, &mut TextColor), With<FpsText>>,
) {
    let show = settings.is_some_and(|settings| settings.show_fps);
    overlay.set_if_neq(if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !show {
        *sampler = FpsSampler::default();
        return;
    }
    if let Some(fps) = sampler.sample(time.delta_secs()) {
        let shown = fps_label(fps);
        if text.0.0 != shown {
            text.0.0 = shown;
        }
        text.1.set_if_neq(TextColor(fps_color(fps)));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;

    use super::{
        FPS_HIGH_COLOR, FPS_LOW_COLOR, FPS_MID_COLOR, FpsOverlay, FpsSampler, FpsText, fps_color,
        fps_label, spawn_fps_overlay, update_fps_overlay,
    };
    use crate::display::DisplaySettings;

    #[test]
    fn sampler_reports_first_frame_then_averages_each_window() {
        let mut sampler = FpsSampler::default();
        assert_eq!(sampler.sample(0.0), None);
        assert_eq!(sampler.sample(f32::NAN), None);
        assert_eq!(sampler.sample(1.0 / 60.0), Some(60));

        // 15 frames at 1/60s = 0.25s -> averaged 60 FPS on the 15th frame.
        let mut latest = None;
        for _ in 0..14 {
            assert_eq!(sampler.sample(1.0 / 60.0), None);
        }
        latest = sampler.sample(1.0 / 60.0).or(latest);
        assert_eq!(latest, Some(60));

        // Next window at 120 FPS (30 frames × 1/120s = 0.25s).
        for _ in 0..29 {
            assert_eq!(sampler.sample(1.0 / 120.0), None);
        }
        assert_eq!(sampler.sample(1.0 / 120.0), Some(120));
    }

    #[test]
    fn fps_color_and_label_classify_frame_rates() {
        assert_eq!(fps_label(144), "144 FPS");
        assert_eq!(fps_color(60), FPS_HIGH_COLOR);
        assert_eq!(fps_color(45), FPS_MID_COLOR);
        assert_eq!(fps_color(20), FPS_LOW_COLOR);
    }

    #[test]
    fn overlay_visibility_and_text_follow_display_settings() {
        let mut app = App::new();
        app.init_resource::<Time<Real>>();
        app.init_resource::<DisplaySettings>();
        app.add_systems(Startup, spawn_fps_overlay);
        app.add_systems(Update, update_fps_overlay);
        app.update();

        let vis = |app: &mut App| {
            *app.world_mut()
                .query_filtered::<&Visibility, With<FpsOverlay>>()
                .single(app.world())
                .unwrap()
        };
        assert_eq!(vis(&mut app), Visibility::Hidden);

        app.world_mut().resource_mut::<DisplaySettings>().show_fps = true;
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(1.0 / 60.0));
        app.update();
        assert_eq!(vis(&mut app), Visibility::Inherited);
        let text = app
            .world_mut()
            .query_filtered::<&Text, With<FpsText>>()
            .single(app.world())
            .unwrap()
            .0
            .clone();
        assert_eq!(text, "60 FPS");

        app.world_mut().resource_mut::<DisplaySettings>().show_fps = false;
        app.update();
        assert_eq!(vis(&mut app), Visibility::Hidden);
    }
}
