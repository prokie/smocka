//! Per-character animated callout text (`Wave`, `Shake`, `PopWave`) and crisp 3D-projected
//! floating world popups (`+3 Bolts!`, `BIRDIE!`, `KO!`, `PARRY!`, `RING OUT!`).
//!
//! All animations advance on [`Time<Real>`] so callouts stay lively during hit-stop freezes, and
//! all entities are pure Bevy UI nodes carrying [`DespawnOnExit`] so rounds clean up with zero
//! asset or entity leaks.

use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::text::LineBreak;

use crate::camera::GameplayCamera;
use crate::session::SessionPhase;
use crate::ui::hud::HUD_SHADOW;
use crate::ui::scale::world_to_ui;

const POPUP_BG_ALPHA: f32 = 0.78;
const POPUP_BORDER_ALPHA: f32 = 0.75;
const POPUP_BG: Color = Color::srgba(0.05, 0.07, 0.12, POPUP_BG_ALPHA);
const POPUP_POP_SECS: f32 = 0.22;
const POPUP_START_SCALE: f32 = 0.45;
const SCREEN_CALLOUT_Z: i32 = 250;
const WORLD_POPUP_BASE_Z: i32 = 150;

/// Per-character animation style applied to a [`PrettyText`] node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextEffect {
    /// Static single [`Text`] child with zero per-glyph overhead.
    None,
    /// Smooth sinusoidal vertical wave with subtle character tilt.
    Wave {
        amplitude: f32,
        speed: f32,
        stagger: f32,
        tilt: f32,
    },
    /// Energetic high-frequency per-character impact jitter with optional decay.
    Shake {
        amplitude: f32,
        speed: f32,
        decay: f32,
    },
    /// Staggered `BackOut` pop-in per character transitioning into a lively gentle wave.
    PopWave {
        pop_duration: f32,
        stagger: f32,
        wave_amp: f32,
        wave_speed: f32,
    },
}

impl TextEffect {
    /// Energetic golden wave for Pong `MATCH POINT`.
    pub const fn match_point() -> Self {
        Self::Wave {
            amplitude: 4.0,
            speed: 5.5,
            stagger: 0.45,
            tilt: 0.06,
        }
    }

    /// Gentle celebratory wave for Party Award titles and anticipation prompts.
    pub const fn award() -> Self {
        Self::Wave {
            amplitude: 2.2,
            speed: 3.4,
            stagger: 0.35,
            tilt: 0.03,
        }
    }

    /// Punchy impact shake for `PARRY!`, `SHIELD BREAK!`, `KO!`, and `RING OUT!`.
    pub const fn impact_shake() -> Self {
        Self::Shake {
            amplitude: 4.5,
            speed: 52.0,
            decay: 0.45,
        }
    }

    /// Staggered pop-in and wave for `MIMIC IT NOW!`, `BIRDIE!`, `BATTERY!`, and `+3 Bolts!`.
    pub const fn pop_wave() -> Self {
        Self::PopWave {
            pop_duration: 0.28,
            stagger: 0.035,
            wave_amp: 3.5,
            wave_speed: 6.2,
        }
    }
}

/// UI container whose text is automatically split into animated [`PrettyGlyph`] children whenever
/// its content, color, or [`TextEffect`] changes.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct PrettyText {
    pub content: String,
    pub font_size: f32,
    pub color: Color,
    pub effect: TextEffect,
    pub shadow: bool,
}

impl PrettyText {
    /// Create a new [`PrettyText`] with the standard HUD drop shadow enabled.
    pub fn new(
        content: impl Into<String>,
        font_size: f32,
        color: Color,
        effect: TextEffect,
    ) -> Self {
        Self {
            content: content.into(),
            font_size,
            color,
            effect,
            shadow: true,
        }
    }
}

/// Standard flex-row centered layout [`Node`] for a [`PrettyText`] container.
pub fn pretty_text_node() -> Node {
    Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        flex_shrink: 0.0,
        ..default()
    }
}

/// One animated character child belonging to a [`PrettyText`] container.
#[derive(Component, Debug, Clone, Copy)]
#[require(UiTransform)]
pub struct PrettyGlyph {
    pub index: usize,
    pub effect: TextEffect,
    pub elapsed: f32,
    pub base_color: Color,
}

/// Static text child spawned when a [`PrettyText`] uses [`TextEffect::None`].
#[derive(Component, Debug, Clone, Copy)]
struct PrettyStaticText {
    base_color: Color,
}

/// Evaluate `(translation_px, rotation_rad, scale)` for a single glyph at `elapsed` seconds.
pub fn evaluate_glyph(effect: TextEffect, index: usize, elapsed: f32) -> (Vec2, f32, f32) {
    match effect {
        TextEffect::None => (Vec2::ZERO, 0.0, 1.0),
        TextEffect::Wave {
            amplitude,
            speed,
            stagger,
            tilt,
        } => {
            let phase = elapsed * speed - index as f32 * stagger;
            (
                Vec2::new(0.0, -phase.sin() * amplitude),
                phase.cos() * tilt,
                1.0,
            )
        }
        TextEffect::Shake {
            amplitude,
            speed,
            decay,
        } => {
            let env = if decay > 0.0 {
                (1.0 - elapsed / decay).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let t = elapsed * speed + index as f32 * 1.73;
            let offset = Vec2::new(
                (t * 1.37).sin() * amplitude * env,
                (t * 1.91 + 0.7).cos() * amplitude * env,
            );
            let rot = (t * 1.13).sin() * 0.09 * env;
            let scale = if elapsed < 0.18 {
                EasingCurve::new(1.38, 1.0, EaseFunction::CubicOut)
                    .sample_clamped((elapsed / 0.18).clamp(0.0, 1.0))
            } else {
                1.0
            };
            (offset, rot, scale)
        }
        TextEffect::PopWave {
            pop_duration,
            stagger,
            wave_amp,
            wave_speed,
        } => {
            let local = (elapsed - index as f32 * stagger).max(0.0);
            let t = if pop_duration > 0.0 {
                (local / pop_duration).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let scale = EasingCurve::new(0.0, 1.0, EaseFunction::BackOut).sample_clamped(t);
            let phase = elapsed * wave_speed - index as f32 * 0.42;
            (
                Vec2::new(0.0, -phase.sin() * wave_amp * t),
                phase.cos() * 0.04 * t,
                scale,
            )
        }
    }
}

/// Alpha multiplier (`0.0..=1.0`) for a transient callout that fades out over its final `fade_out`
/// seconds.
pub fn fade_alpha(elapsed: f32, duration: f32, fade_out: f32) -> f32 {
    if duration <= 0.0 || elapsed >= duration {
        return 0.0;
    }
    let fade_start = (duration - fade_out.max(0.0)).max(0.0);
    if elapsed <= fade_start || fade_out <= 0.0 {
        1.0
    } else {
        (1.0 - (elapsed - fade_start) / fade_out).clamp(0.0, 1.0)
    }
}

/// Transient centered screen callout (e.g. `PARRY!`, `SHIELD BREAK!`) that fades out and despawns
/// automatically.
#[derive(Component, Debug, Clone, Copy)]
pub struct ScreenCallout {
    pub elapsed: f32,
    pub duration: f32,
    pub fade_out: f32,
}

/// Spawn a transient centered screen callout tagged with `marker` and [`DespawnOnExit`] for
/// `phase`.
#[allow(clippy::too_many_arguments)]
pub fn spawn_screen_callout<M: Component>(
    commands: &mut Commands,
    phase: SessionPhase,
    marker: M,
    text: impl Into<String>,
    font_size: f32,
    color: Color,
    effect: TextEffect,
    duration: f32,
    top_percent: f32,
) -> Entity {
    let duration = duration.max(0.05);
    let fade_out = (duration * 0.30).min(0.35);
    commands
        .spawn((
            marker,
            ScreenCallout {
                elapsed: 0.0,
                duration,
                fade_out,
            },
            Node {
                position_type: PositionType::Absolute,
                top: percent(top_percent),
                width: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ZIndex(SCREEN_CALLOUT_Z),
            Pickable::IGNORE,
            DespawnOnExit(phase),
            children![(
                pretty_text_node(),
                PrettyText::new(text, font_size, color, effect),
                Pickable::IGNORE,
            )],
        ))
        .id()
}

/// Configuration for a crisp 3D-projected floating world popup.
#[derive(Debug, Clone)]
pub struct WorldPopupSpec {
    pub text: String,
    pub world_pos: Vec3,
    pub color: Color,
    pub font_size: f32,
    pub rise_speed: f32,
    pub duration: f32,
    pub effect: TextEffect,
}

impl WorldPopupSpec {
    /// Start a popup spec at `world_pos` with sensible defaults (`20 px`, `1.45 u/s`, `1.25 s`).
    pub fn new(text: impl Into<String>, world_pos: Vec3, color: Color) -> Self {
        Self {
            text: text.into(),
            world_pos,
            color,
            font_size: 20.0,
            rise_speed: 1.45,
            duration: 1.25,
            effect: TextEffect::None,
        }
    }

    /// Override the popup font size in logical pixels.
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Override the upward world-space rise speed in units per second.
    pub fn with_rise_speed(mut self, rise_speed: f32) -> Self {
        self.rise_speed = rise_speed;
        self
    }

    /// Override the total lifetime in seconds.
    pub fn with_duration(mut self, duration: f32) -> Self {
        self.duration = duration;
        self
    }

    /// Override the per-character [`TextEffect`] inside the popup pill.
    pub fn with_effect(mut self, effect: TextEffect) -> Self {
        self.effect = effect;
        self
    }
}

/// A 3D-anchored UI badge that rises in world space, pops in with `BackOut` scale, projects
/// through the active [`GameplayCamera`], and despawns when its lifetime ends.
#[derive(Component, Debug, Clone)]
pub struct WorldPopup {
    pub world_pos: Vec3,
    pub rise_speed: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub fade_out: f32,
    pub pill: Entity,
    pub accent: Color,
}

#[derive(Component, Debug, Clone, Copy)]
#[require(UiTransform)]
struct WorldPopupPill;

/// Spawn a floating 3D world popup that cleans up automatically on expiry or exiting `phase`.
pub fn spawn_world_popup(
    commands: &mut Commands,
    phase: SessionPhase,
    spec: WorldPopupSpec,
) -> Entity {
    let duration = spec.duration.max(0.05);
    let fade_out = (duration * 0.32).min(0.45);
    let accent = spec.color;

    let pill = commands
        .spawn((
            WorldPopupPill,
            Node {
                padding: UiRect::axes(px(9), px(3)),
                border: UiRect::all(px(1.5)),
                border_radius: BorderRadius::all(px(6)),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(POPUP_BG),
            BorderColor::all(accent.with_alpha(POPUP_BORDER_ALPHA)),
            UiTransform::from_scale(Vec2::splat(POPUP_START_SCALE)),
            Pickable::IGNORE,
            children![(
                pretty_text_node(),
                PrettyText::new(spec.text, spec.font_size, accent, spec.effect),
                Pickable::IGNORE,
            )],
        ))
        .id();

    commands
        .spawn((
            WorldPopup {
                world_pos: spec.world_pos,
                rise_speed: spec.rise_speed,
                elapsed: 0.0,
                duration,
                fade_out,
                pill,
                accent,
            },
            Node {
                position_type: PositionType::Absolute,
                width: px(0),
                height: px(0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::visible(),
                ..default()
            },
            // Starts hidden until `project_world_popups` positions it in `PostUpdate`.
            Visibility::Hidden,
            ZIndex(WORLD_POPUP_BASE_Z),
            Pickable::IGNORE,
            DespawnOnExit(phase),
        ))
        .add_child(pill)
        .id()
}

/// Drives [`PrettyText`] glyph population, per-character animation, [`ScreenCallout`] lifetimes,
/// and [`WorldPopup`] motion and 3D projection.
pub struct CalloutsPlugin;

impl Plugin for CalloutsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiScale>();
        app.add_systems(
            Update,
            (
                populate_pretty_texts,
                animate_pretty_glyphs,
                tick_screen_callouts,
                tick_world_popups,
            )
                .chain(),
        );
        app.add_systems(
            PostUpdate,
            project_world_popups.after(TransformSystems::Propagate),
        );
    }
}

fn glyph_transform(effect: TextEffect, index: usize, elapsed: f32) -> UiTransform {
    let (offset, rotation, scale) = evaluate_glyph(effect, index, elapsed);
    UiTransform {
        translation: Val2::px(offset.x, offset.y),
        rotation: Rot2::radians(rotation),
        scale: Vec2::splat(scale),
    }
}

fn populate_pretty_texts(
    changed: Query<(Entity, &PrettyText), Changed<PrettyText>>,
    mut commands: Commands,
) {
    for (entity, pretty) in &changed {
        commands.entity(entity).despawn_children();
        if pretty.content.is_empty() {
            continue;
        }
        let font = TextFont {
            font_size: FontSize::Px(pretty.font_size),
            ..default()
        };
        let layout = TextLayout::new(Justify::Center, LineBreak::NoWrap);

        commands.entity(entity).with_children(|parent| {
            if matches!(pretty.effect, TextEffect::None) {
                let mut child = parent.spawn((
                    PrettyStaticText {
                        base_color: pretty.color,
                    },
                    Text::new(pretty.content.clone()),
                    font.clone(),
                    TextColor(pretty.color),
                    layout,
                    Pickable::IGNORE,
                ));
                if pretty.shadow {
                    child.insert(HUD_SHADOW);
                }
            } else {
                for (index, ch) in pretty.content.chars().enumerate() {
                    let mut child = parent.spawn((
                        PrettyGlyph {
                            index,
                            effect: pretty.effect,
                            elapsed: 0.0,
                            base_color: pretty.color,
                        },
                        glyph_transform(pretty.effect, index, 0.0),
                        Text::new(ch.to_string()),
                        font.clone(),
                        TextColor(pretty.color),
                        layout,
                        Pickable::IGNORE,
                    ));
                    if pretty.shadow {
                        child.insert(HUD_SHADOW);
                    }
                }
            }
        });
    }
}

fn animate_pretty_glyphs(
    time: Option<Res<Time<Real>>>,
    mut glyphs: Query<(&mut PrettyGlyph, &mut UiTransform)>,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    for (mut glyph, mut transform) in &mut glyphs {
        glyph.elapsed += dt;
        *transform = glyph_transform(glyph.effect, glyph.index, glyph.elapsed);
    }
}

type GlyphColorQuery<'w, 's> =
    Query<'w, 's, (&'static PrettyGlyph, &'static mut TextColor), Without<PrettyStaticText>>;
type StaticColorQuery<'w, 's> =
    Query<'w, 's, (&'static PrettyStaticText, &'static mut TextColor), Without<PrettyGlyph>>;

fn set_subtree_text_alpha(
    root: Entity,
    alpha: f32,
    children_q: &Query<&Children>,
    glyphs: &mut GlyphColorQuery,
    statics: &mut StaticColorQuery,
) {
    let Ok(children) = children_q.get(root) else {
        return;
    };
    for child in children.iter() {
        if let Ok((glyph, mut color)) = glyphs.get_mut(child) {
            color.0 = glyph
                .base_color
                .with_alpha(glyph.base_color.alpha() * alpha);
        } else if let Ok((static_text, mut color)) = statics.get_mut(child) {
            color.0 = static_text
                .base_color
                .with_alpha(static_text.base_color.alpha() * alpha);
        } else {
            set_subtree_text_alpha(child, alpha, children_q, glyphs, statics);
        }
    }
}

fn tick_screen_callouts(
    time: Option<Res<Time<Real>>>,
    mut callouts: Query<(Entity, &mut ScreenCallout)>,
    children_q: Query<&Children>,
    mut glyphs: GlyphColorQuery,
    mut statics: StaticColorQuery,
    mut commands: Commands,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    for (entity, mut callout) in &mut callouts {
        callout.elapsed += dt;
        if callout.elapsed >= callout.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let alpha = fade_alpha(callout.elapsed, callout.duration, callout.fade_out);
        if alpha < 1.0 {
            set_subtree_text_alpha(entity, alpha, &children_q, &mut glyphs, &mut statics);
        }
    }
}

type PillStyleQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut UiTransform,
        &'static mut BackgroundColor,
        &'static mut BorderColor,
    ),
    With<WorldPopupPill>,
>;

#[allow(clippy::too_many_arguments)]
fn tick_world_popups(
    time: Option<Res<Time<Real>>>,
    mut popups: Query<(Entity, &mut WorldPopup)>,
    mut pills: PillStyleQuery,
    children_q: Query<&Children>,
    mut glyphs: GlyphColorQuery,
    mut statics: StaticColorQuery,
    mut commands: Commands,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    for (entity, mut popup) in &mut popups {
        popup.elapsed += dt;
        if popup.elapsed >= popup.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = (popup.elapsed / popup.duration).clamp(0.0, 1.0);
        popup.world_pos.y += popup.rise_speed * (1.0 - 0.55 * progress) * dt;

        let alpha = fade_alpha(popup.elapsed, popup.duration, popup.fade_out);
        let pop_t = (popup.elapsed / POPUP_POP_SECS).clamp(0.0, 1.0);
        let scale =
            EasingCurve::new(POPUP_START_SCALE, 1.0, EaseFunction::BackOut).sample_clamped(pop_t);

        if let Ok((mut tf, mut bg, mut border)) = pills.get_mut(popup.pill) {
            tf.scale = Vec2::splat(scale);
            bg.0 = POPUP_BG.with_alpha(POPUP_BG_ALPHA * alpha);
            *border = BorderColor::all(popup.accent.with_alpha(POPUP_BORDER_ALPHA * alpha));
        }
        if alpha < 1.0 {
            set_subtree_text_alpha(popup.pill, alpha, &children_q, &mut glyphs, &mut statics);
        }
    }
}

type WorldPopupProjectionQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static WorldPopup,
        &'static mut Node,
        &'static mut Visibility,
        &'static mut ZIndex,
    ),
>;

fn project_world_popups(
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    ui_scale: Res<UiScale>,
    mut popups: WorldPopupProjectionQuery,
) {
    let Some(camera) = camera else {
        for (_, _, mut visibility, _) in &mut popups {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    let (camera, camera_transform) = *camera;
    let cam_pos = camera_transform.translation();

    for (popup, mut node, mut visibility, mut z_index) in &mut popups {
        let Some(at) = world_to_ui(camera, camera_transform, &ui_scale, popup.world_pos) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        node.left = px(at.x);
        node.top = px(at.y);
        visibility.set_if_neq(Visibility::Inherited);
        let dist = cam_pos.distance(popup.world_pos);
        let depth_z = (200 - (dist * 4.0).clamp(0.0, 180.0) as i32).max(10);
        z_index.set_if_neq(ZIndex(depth_z));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;

    use super::{
        CalloutsPlugin, PrettyGlyph, PrettyStaticText, PrettyText, ScreenCallout, TextEffect,
        WorldPopup, WorldPopupPill, WorldPopupSpec, evaluate_glyph, fade_alpha, pretty_text_node,
        spawn_screen_callout, spawn_world_popup,
    };
    use crate::session::SessionPhase;

    #[derive(Component)]
    struct TestCallout;

    #[test]
    fn evaluate_glyph_wave_shake_and_pop_wave_behave_as_expected() {
        let (wave_offset, wave_rot, wave_scale) =
            evaluate_glyph(TextEffect::match_point(), 2, 0.35);
        assert!(wave_offset.y.abs() <= 4.0 + 1e-4);
        assert!(wave_rot.abs() <= 0.06 + 1e-4);
        assert!((wave_scale - 1.0).abs() < 1e-5);

        let (shake_start, _, shake_scale_start) =
            evaluate_glyph(TextEffect::impact_shake(), 1, 0.02);
        assert!(shake_start.is_finite());
        assert!(shake_scale_start > 1.0);
        let (shake_end, shake_rot_end, shake_scale_end) =
            evaluate_glyph(TextEffect::impact_shake(), 1, 0.60);
        assert!(shake_end.length() < 1e-4);
        assert!(shake_rot_end.abs() < 1e-4);
        assert!((shake_scale_end - 1.0).abs() < 1e-5);

        let (_, _, pop_before) = evaluate_glyph(TextEffect::pop_wave(), 4, 0.0);
        assert!(pop_before.abs() < 1e-4);
        let (pop_after_offset, _, pop_after_scale) = evaluate_glyph(TextEffect::pop_wave(), 4, 1.0);
        assert!(pop_after_offset.is_finite());
        assert!((pop_after_scale - 1.0).abs() < 1e-4);

        assert!((fade_alpha(0.0, 1.0, 0.3) - 1.0).abs() < 1e-5);
        assert!((fade_alpha(0.85, 1.0, 0.3) - 0.5).abs() < 1e-4);
        assert!(fade_alpha(1.0, 1.0, 0.3).abs() < 1e-5);
    }

    #[test]
    fn pretty_text_populates_glyphs_and_rebuilds_on_change() {
        let mut app = App::new();
        app.insert_resource(Time::<Real>::default());
        app.add_plugins(CalloutsPlugin);

        let entity = app
            .world_mut()
            .spawn((
                pretty_text_node(),
                PrettyText::new("PARRY!", 32.0, Color::WHITE, TextEffect::impact_shake()),
            ))
            .id();

        app.update();
        let glyph_count = app
            .world_mut()
            .query::<&PrettyGlyph>()
            .iter(app.world())
            .count();
        assert_eq!(glyph_count, 6);

        // Switching to `TextEffect::None` replaces glyphs with a single static `Text` child.
        app.world_mut()
            .entity_mut(entity)
            .get_mut::<PrettyText>()
            .unwrap()
            .effect = TextEffect::None;
        app.update();

        let glyph_count = app
            .world_mut()
            .query::<&PrettyGlyph>()
            .iter(app.world())
            .count();
        let static_count = app
            .world_mut()
            .query::<&PrettyStaticText>()
            .iter(app.world())
            .count();
        assert_eq!(glyph_count, 0);
        assert_eq!(static_count, 1);
    }

    #[test]
    fn screen_callout_fades_and_despawns_after_duration() {
        let mut app = App::new();
        app.insert_resource(Time::<Real>::default());
        app.add_plugins(CalloutsPlugin);

        let entity = {
            let mut commands = app.world_mut().commands();
            spawn_screen_callout(
                &mut commands,
                SessionPhase::Board,
                TestCallout,
                "PARRY!",
                42.0,
                Color::srgb(1.0, 0.9, 0.2),
                TextEffect::impact_shake(),
                1.0,
                24.0,
            )
        };
        app.update();
        assert!(app.world().get::<ScreenCallout>(entity).is_some());

        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_millis(500));
        app.update();
        assert!(app.world().get::<ScreenCallout>(entity).is_some());

        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_millis(600));
        app.update();
        assert!(app.world().get_entity(entity).is_err());
    }

    #[test]
    fn world_popup_rises_pops_and_despawns_after_duration() {
        let mut app = App::new();
        app.insert_resource(Time::<Real>::default());
        app.add_plugins(CalloutsPlugin);

        let entity = {
            let mut commands = app.world_mut().commands();
            spawn_world_popup(
                &mut commands,
                SessionPhase::Board,
                WorldPopupSpec::new("+3 Bolts!", Vec3::new(1.0, 2.0, 3.0), Color::WHITE)
                    .with_duration(1.0)
                    .with_rise_speed(2.0),
            )
        };
        app.update();

        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_millis(250));
        app.update();

        let popup = app.world().get::<WorldPopup>(entity).unwrap();
        assert!(popup.world_pos.y > 2.0, "popup should rise in world space");
        let pill_tf = app.world().get::<UiTransform>(popup.pill).unwrap();
        assert!(pill_tf.scale.x > 0.9, "pill should pop in to full scale");
        assert!(app.world().get::<WorldPopupPill>(popup.pill).is_some());

        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_millis(900));
        app.update();
        assert!(app.world().get_entity(entity).is_err());
    }
}
