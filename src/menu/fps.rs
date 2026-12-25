//! Persistent live FPS counter badge in the top-right corner, toggled by
//! [`DisplaySettings::show_fps`], plus a developer performance overlay toggled with `F4`.

use bevy::ecs::entity::Entities;
use bevy::ecs::system::SystemParam;
use bevy::picking::Pickable;
use bevy::prelude::*;

use crate::display::DisplaySettings;

/// How often the displayed FPS number refreshes (seconds), keeping digits easy to read without
/// flickering every frame.
const FPS_REFRESH_INTERVAL: f32 = 0.25;
/// Key that toggles the developer performance overlay.
pub const PERF_OVERLAY_KEY: KeyCode = KeyCode::F4;
/// Number of refresh windows retained for the rolling maximum frame spike (~2 s at 0.25 s/window).
const PERF_SPIKE_WINDOWS: usize = 8;
/// Above all menus (including `DisplayScreen` at `GlobalZIndex(20)`) so toggling `Show FPS` gives
/// immediate visual confirmation.
const FPS_Z_INDEX: i32 = 100;
const FPS_BG: Color = Color::srgba(0.05, 0.07, 0.12, 0.72);
const FPS_HIGH_COLOR: Color = Color::srgb(0.84, 0.96, 0.84);
const FPS_MID_COLOR: Color = Color::srgb(1.0, 0.84, 0.42);
const FPS_LOW_COLOR: Color = Color::srgb(1.0, 0.48, 0.44);

/// Spawns and updates the top-right FPS readout whenever [`DisplaySettings::show_fps`] is enabled,
/// and the `F4`-toggled performance stats overlay underneath it.
pub(super) struct FpsOverlayPlugin;

impl Plugin for FpsOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PerfOverlayEnabled>();
        app.add_systems(Startup, (spawn_fps_overlay, spawn_perf_overlay));
        app.add_systems(
            Update,
            (
                update_fps_overlay.run_if(any_with_component::<FpsOverlay>),
                toggle_perf_overlay,
                update_perf_overlay
                    .after(toggle_perf_overlay)
                    .run_if(any_with_component::<PerfOverlay>),
            ),
        );
    }
}

/// Root pill container for the top-right FPS badge.
#[derive(Component)]
pub struct FpsOverlay;

/// The `"60 FPS"` text node inside [`FpsOverlay`].
#[derive(Component)]
pub struct FpsText;

/// Whether the `F4` performance stats overlay is visible (hidden by default).
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfOverlayEnabled(pub bool);

/// Root panel container for the `F4` performance stats overlay.
#[derive(Component)]
pub struct PerfOverlay;

/// The multi-line text node inside [`PerfOverlay`].
#[derive(Component)]
pub struct PerfText;

/// One sampled performance summary for [`PerfOverlay`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerfSnapshot {
    /// Rounded average frames per second for the latest window.
    pub fps: u32,
    /// Average frame duration in milliseconds for the latest window.
    pub avg_ms: f32,
    /// Worst single frame duration in milliseconds across the rolling ~2 s window.
    pub max_ms: f32,
}

/// Accumulates real frame deltas into a periodic readout of FPS, average frame time, and a
/// rolling ~2 s maximum frame spike (over [`PERF_SPIKE_WINDOWS`] refresh windows).
#[derive(Default, Debug, Clone, Copy)]
pub struct PerfSampler {
    frames: u32,
    elapsed: f32,
    window_max_ms: f32,
    recent_max_ms: [f32; PERF_SPIKE_WINDOWS],
    next_slot: usize,
    has_initial: bool,
}

impl PerfSampler {
    /// Record one frame of `dt_secs` wall-clock time; returns a fresh [`PerfSnapshot`] whenever
    /// the overlay should update.
    pub fn sample(&mut self, dt_secs: f32) -> Option<PerfSnapshot> {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return None;
        }
        let dt_ms = dt_secs * 1000.0;
        if !self.has_initial {
            self.has_initial = true;
            self.recent_max_ms[self.next_slot] = dt_ms;
            self.next_slot = (self.next_slot + 1) % PERF_SPIKE_WINDOWS;
            return Some(PerfSnapshot {
                fps: round_fps(1.0 / dt_secs),
                avg_ms: dt_ms,
                max_ms: dt_ms,
            });
        }
        self.frames = self.frames.saturating_add(1);
        self.elapsed += dt_secs;
        self.window_max_ms = self.window_max_ms.max(dt_ms);
        if self.elapsed >= FPS_REFRESH_INTERVAL {
            let fps = round_fps(self.frames as f32 / self.elapsed);
            let avg_ms = (self.elapsed * 1000.0) / self.frames as f32;
            self.recent_max_ms[self.next_slot] = self.window_max_ms;
            self.next_slot = (self.next_slot + 1) % PERF_SPIKE_WINDOWS;
            let max_ms = self.recent_max_ms.into_iter().fold(0.0_f32, f32::max);
            self.frames = 0;
            self.elapsed = 0.0;
            self.window_max_ms = 0.0;
            return Some(PerfSnapshot {
                fps,
                avg_ms,
                max_ms,
            });
        }
        None
    }
}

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

/// Format a [`PerfSnapshot`] with live entity, mesh, and material counts.
pub fn perf_label(
    snapshot: PerfSnapshot,
    entities: u32,
    meshes: usize,
    materials: usize,
) -> String {
    format!(
        "{} FPS · {:.1} ms (max {:.1} ms)\nEntities: {entities}\nMeshes: {meshes} · Mats: {materials}",
        snapshot.fps, snapshot.avg_ms, snapshot.max_ms
    )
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

#[derive(SystemParam)]
pub(super) struct AssetCounts<'w> {
    meshes: Option<Res<'w, Assets<Mesh>>>,
    materials: Option<Res<'w, Assets<StandardMaterial>>>,
}

impl AssetCounts<'_> {
    fn counts(&self) -> (usize, usize) {
        let meshes = self.meshes.as_ref().map_or(0, |assets| assets.len());
        let materials = self.materials.as_ref().map_or(0, |assets| assets.len());
        (meshes, materials)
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

pub(super) fn spawn_perf_overlay(mut commands: Commands) {
    commands
        .spawn((
            PerfOverlay,
            GlobalZIndex(FPS_Z_INDEX),
            Pickable::IGNORE,
            Visibility::Hidden,
            BackgroundColor(FPS_BG),
            Node {
                position_type: PositionType::Absolute,
                top: px(38),
                right: px(10),
                padding: UiRect::axes(px(10), px(6)),
                border_radius: BorderRadius::all(px(5)),
                ..default()
            },
        ))
        .with_children(|panel| {
            panel.spawn((
                PerfText,
                Pickable::IGNORE,
                Text::new("-- FPS · -- ms (max -- ms)\nEntities: --\nMeshes: -- · Mats: --"),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    ..default()
                },
                TextColor(FPS_HIGH_COLOR),
                TextLayout::no_wrap(),
            ));
        });
}

pub(super) fn toggle_perf_overlay(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut enabled: ResMut<PerfOverlayEnabled>,
) {
    if keys.is_some_and(|keys| keys.just_pressed(PERF_OVERLAY_KEY)) {
        enabled.0 = !enabled.0;
    }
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

pub(super) fn update_perf_overlay(
    enabled: Option<Res<PerfOverlayEnabled>>,
    time: Res<Time<Real>>,
    entities: &Entities,
    assets: AssetCounts,
    mut sampler: Local<PerfSampler>,
    mut overlay: Single<&mut Visibility, With<PerfOverlay>>,
    mut text: Single<(&mut Text, &mut TextColor), With<PerfText>>,
) {
    let show = enabled.is_some_and(|enabled| enabled.0);
    overlay.set_if_neq(if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !show {
        *sampler = PerfSampler::default();
        return;
    }
    if let Some(snapshot) = sampler.sample(time.delta_secs()) {
        let (meshes, materials) = assets.counts();
        let shown = perf_label(snapshot, entities.count_spawned(), meshes, materials);
        if text.0.0 != shown {
            text.0.0 = shown;
        }
        text.1.set_if_neq(TextColor(fps_color(snapshot.fps)));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;

    use super::{
        FPS_HIGH_COLOR, FPS_LOW_COLOR, FPS_MID_COLOR, FpsOverlay, FpsSampler, FpsText,
        PERF_OVERLAY_KEY, PERF_SPIKE_WINDOWS, PerfOverlay, PerfOverlayEnabled, PerfSampler,
        PerfSnapshot, PerfText, fps_color, fps_label, perf_label, spawn_fps_overlay,
        spawn_perf_overlay, toggle_perf_overlay, update_fps_overlay, update_perf_overlay,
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
    fn perf_sampler_tracks_average_and_rolling_spike_max() {
        let mut sampler = PerfSampler::default();
        assert_eq!(sampler.sample(0.0), None);
        assert_eq!(sampler.sample(f32::INFINITY), None);
        assert_eq!(sampler.sample(-0.01), None);

        // First valid frame emits immediately.
        let first = sampler.sample(0.016).expect("initial snapshot");
        assert_eq!(first.fps, 62);
        assert!((first.avg_ms - 16.0).abs() < 0.01);
        assert!((first.max_ms - 16.0).abs() < 0.01);

        // Window containing a 100 ms spike followed by steady 10 ms frames.
        assert_eq!(sampler.sample(0.100), None);
        let mut spiked = None;
        for _ in 0..20 {
            if let Some(snap) = sampler.sample(0.010) {
                spiked = Some(snap);
                break;
            }
        }
        let spiked = spiked.expect("window should complete");
        assert!((spiked.max_ms - 100.0).abs() < 0.01);
        assert!(spiked.avg_ms > 10.0 && spiked.avg_ms < 25.0);

        // After PERF_SPIKE_WINDOWS quiet windows at 10 ms, the 100 ms spike ages out.
        let mut latest = spiked;
        for _ in 0..PERF_SPIKE_WINDOWS {
            let mut emitted = None;
            for _ in 0..30 {
                if let Some(snap) = sampler.sample(0.010) {
                    emitted = Some(snap);
                    break;
                }
            }
            latest = emitted.expect("quiet window should complete");
        }
        assert_eq!(latest.fps, 100);
        assert!((latest.avg_ms - 10.0).abs() < 0.05);
        assert!((latest.max_ms - 10.0).abs() < 0.05);
    }

    #[test]
    fn perf_label_formats_metrics_clearly() {
        let snapshot = PerfSnapshot {
            fps: 60,
            avg_ms: 16.66,
            max_ms: 24.3,
        };
        assert_eq!(
            perf_label(snapshot, 42, 7, 12),
            "60 FPS · 16.7 ms (max 24.3 ms)\nEntities: 42\nMeshes: 7 · Mats: 12"
        );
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

    #[test]
    fn f4_toggles_perf_overlay_and_displays_entity_and_asset_counts() {
        let mut app = App::new();
        app.init_resource::<Time<Real>>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.init_resource::<PerfOverlayEnabled>();
        app.init_resource::<Assets<Mesh>>();
        app.init_resource::<Assets<StandardMaterial>>();
        app.add_systems(Startup, spawn_perf_overlay);
        app.add_systems(
            Update,
            (
                toggle_perf_overlay,
                update_perf_overlay.after(toggle_perf_overlay),
            ),
        );
        app.update();

        let vis = |app: &mut App| {
            *app.world_mut()
                .query_filtered::<&Visibility, With<PerfOverlay>>()
                .single(app.world())
                .unwrap()
        };
        assert_eq!(vis(&mut app), Visibility::Hidden);

        let _mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Mesh::from(Cuboid::default()));
        let _mat_a = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let _mat_b = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let expected_entities = app.world().entities().count_spawned();

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(PERF_OVERLAY_KEY);
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(1.0 / 60.0));
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear_just_pressed(PERF_OVERLAY_KEY);

        assert_eq!(vis(&mut app), Visibility::Inherited);
        let text = app
            .world_mut()
            .query_filtered::<&Text, With<PerfText>>()
            .single(app.world())
            .unwrap()
            .0
            .clone();
        assert!(text.contains("60 FPS"), "unexpected text: {text}");
        assert!(
            text.contains(&format!("Entities: {expected_entities}")),
            "expected {expected_entities} entities in: {text}"
        );
        assert!(
            text.contains("Meshes: 1 · Mats: 2"),
            "unexpected asset counts in: {text}"
        );

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(PERF_OVERLAY_KEY);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(PERF_OVERLAY_KEY);
        app.update();
        assert_eq!(vis(&mut app), Visibility::Hidden);
    }
}
