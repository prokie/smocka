//! Local-only visuals for Curve Fever: dark synth-arcade arena backdrop, single-draw-call rounded
//! capsule trail meshes (glow + crisp core + live prediction neck bridge), glowing curve heads
//! with aim chevrons, active-effect halos, countdown name tags, bobbing power-up orbs with
//! floating callouts, crash starbursts and camera shakes, a Clear Trails arena flash, and a sleek top-bar scoreboard.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::sprite_render::AlphaMode2d;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline};

use super::PHASE;
use super::config::{
    ARENA_CENTER_X, ARENA_CENTER_Y, ARENA_HEIGHT, ARENA_WIDTH, HEAD_RADIUS, POWERUP_RADIUS,
};
use super::curve::{CurveAlive, CurveCrashed, CurveEffects, CurveHead, CurveState, SNAP_DISTANCE};
use super::curve_input::CurveInput;
use super::powerups::{Powerup, PowerupKind, PowerupPickedUp};
use super::round::CurveFeverBoard;
use super::sounds::CurveSoundsPlugin;
use super::trails::{LocalTrailStore, NetTrailSegment};
use crate::camera::gameplay_camera_2d;
use crate::config::display::{ART_SCALE, VIEW_HEIGHT, VIEW_WIDTH};
use crate::minigames::countdown::StartTick;
use crate::minigames::impact::{Impact, ShakyCamera, shake_margin, unfrozen};
use crate::minigames::smoothing::{PreviousTick, Smoothed, remember_previous_tick, smoothed};
use crate::players::player_color;

const BACKDROP_IMAGE: &str = "minigames/curvefever/backdrop.png";
const HEAD_IMAGE: &str = "minigames/curvefever/head.png";
const AIM_ARROW_IMAGE: &str = "minigames/curvefever/aim_arrow.png";
const CRASH_BURST_IMAGE: &str = "minigames/curvefever/crash_burst.png";
const POWERUP_SPEED_IMAGE: &str = "minigames/curvefever/powerup_speed.png";
const POWERUP_SLOW_IMAGE: &str = "minigames/curvefever/powerup_slow.png";
const POWERUP_GHOST_IMAGE: &str = "minigames/curvefever/powerup_ghost.png";
const POWERUP_WRAP_IMAGE: &str = "minigames/curvefever/powerup_wrap.png";
const POWERUP_THICK_IMAGE: &str = "minigames/curvefever/powerup_thick.png";
const POWERUP_INVERT_IMAGE: &str = "minigames/curvefever/powerup_invert.png";
const POWERUP_CLEAR_IMAGE: &str = "minigames/curvefever/powerup_clear.png";

const BACKDROP_Z: f32 = 0.0;
const CLEAR_FLASH_Z: f32 = 0.8;
const TRAIL_GLOW_Z: f32 = 1.2;
const TRAIL_CORE_Z: f32 = 1.4;
const LIVE_NECK_Z: f32 = 1.45;
const POWERUP_Z: f32 = 1.8;
const HEAD_Z: f32 = 2.2;
const CRASH_Z: f32 = 2.8;
const LABEL_Z: f32 = 3.2;

const HEAD_SPRITE_SIZE: f32 = HEAD_RADIUS * 2.0 + 1.4;
const HALO_SPRITE_SIZE: f32 = HEAD_RADIUS * 2.0 + 8.5;
const AIM_COUNTDOWN_SIZE: Vec2 = Vec2::new(11.0, 9.0);
const AIM_PLAY_SIZE: Vec2 = Vec2::new(6.0, 5.5);
const AIM_COUNTDOWN_OFFSET_X: f32 = HEAD_RADIUS + 7.5;
const AIM_PLAY_OFFSET_X: f32 = HEAD_RADIUS + 2.8;

const TRAIL_GLOW_EXTRA_RADIUS: f32 = 2.2;
const TRAIL_GLOW_ALPHA: f32 = 0.28;
const CAPSULE_CAP_STEPS: usize = 6;
const LIVE_NECK_MAX_DIST: f32 = 22.0;

const NAME_FONT_SIZE: f32 = 8.5;
const NAME_OFFSET_Y: f32 = 12.5;
const NAME_FADE_END_DIST: f32 = 115.0;
const NAME_FADE_START_DIST: f32 = 55.0;

const POWERUP_BOB_HEIGHT: f32 = 1.4;
const POWERUP_BOB_SPEED: f32 = 3.8;
const CALLOUT_DURATION: f32 = 0.95;
const CALLOUT_RISE_SPEED: f32 = 22.0;
const CALLOUT_FONT_SIZE: f32 = 10.0;

const CRASH_BURST_SIZE: f32 = 22.0;
const CRASH_BURST_DURATION: f32 = 0.42;
const CRASH_SPARK_COUNT: usize = 7;
const CRASH_SPARK_SIZE: f32 = 2.8;
const CRASH_SPARK_SPEED: f32 = 58.0;
const CRASH_SHAKE: f32 = 0.5;
const CLEAR_FLASH_DURATION: f32 = 0.35;

const ROUND_HUD_FONT_SIZE: f32 = 18.0;
const SCORE_HUD_FONT_SIZE: f32 = 17.0;
const ROUND_NOTE_FONT_SIZE: f32 = 34.0;
const ROUND_NOTE_TOP_MARGIN: f32 = 64.0;
const ROUND_NOTE_COLOR: Color = Color::srgba(1.0, 0.9, 0.38, 0.98);

const EFFECT_GHOST_COLOR: Color = Color::srgba(0.55, 0.96, 1.0, 0.78);
const EFFECT_WRAP_COLOR: Color = Color::srgba(0.35, 0.72, 1.0, 0.78);
const EFFECT_SPEED_COLOR: Color = Color::srgba(1.0, 0.85, 0.25, 0.78);
const EFFECT_SLOW_COLOR: Color = Color::srgba(0.42, 0.95, 0.55, 0.78);
const EFFECT_DEBUFF_COLOR: Color = Color::srgba(1.0, 0.32, 0.48, 0.85);

#[derive(Component)]
struct AimArrowSprite;

#[derive(Component)]
struct EffectHaloSprite;

#[derive(Component)]
struct HeadNameLabel {
    head: Entity,
    base_color: Color,
}

#[derive(Component)]
struct TrailGlowMeshMarker;

#[derive(Component)]
struct TrailCoreMeshMarker;

#[derive(Component)]
struct LiveNeckMeshMarker;

#[derive(Component)]
struct ClearFlash {
    timer: Timer,
}

#[derive(Component)]
struct CrashBurst {
    timer: Timer,
    base_color: Color,
    spin: f32,
}

#[derive(Component)]
struct CrashSpark {
    timer: Timer,
    velocity: Vec2,
    base_color: Color,
}

#[derive(Component)]
struct PowerupCallout {
    timer: Timer,
    base_color: Color,
}

#[derive(Component)]
struct RoundHud;

#[derive(Component)]
struct ScoreStrip;

#[derive(Component)]
struct RoundBanner;

/// Local mesh buffers backing the single-draw-call trail renderer.
#[derive(Resource)]
struct TrailRenderState {
    rendered_generation: u64,
    rendered_count: usize,
    glow_mesh: Handle<Mesh>,
    core_mesh: Handle<Mesh>,
    neck_mesh: Handle<Mesh>,
    glow_positions: Vec<[f32; 3]>,
    glow_colors: Vec<[f32; 4]>,
    glow_indices: Vec<u32>,
    core_positions: Vec<[f32; 3]>,
    core_colors: Vec<[f32; 4]>,
    core_indices: Vec<u32>,
}

/// Cached scoreboard signature so we only rebuild the top score strip when scores change.
#[derive(Resource, Default)]
struct ShownScores(Vec<(String, u8, u32)>);

/// Local-only sprites, single-draw-call trail meshes, HUD and sounds for Curve Fever.
pub struct CurveFeverVisualsPlugin;

impl Plugin for CurveFeverVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CurveSoundsPlugin);
        app.add_systems(
            OnEnter(PHASE),
            (spawn_camera, spawn_arena_and_meshes, spawn_hud),
        );
        app.add_systems(OnExit(PHASE), cleanup_visual_resources);
        app.add_observer(add_head_visuals);
        app.add_observer(add_powerup_sprite);
        app.add_observer(spawn_crash_vfx);
        app.add_observer(spawn_powerup_vfx);
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<CurveState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                sync_trail_meshes,
                sync_live_neck_mesh,
                update_head_visuals,
                animate_powerups,
                animate_crash_bursts,
                animate_crash_sparks,
                animate_powerup_callouts,
                animate_clear_flash,
            )
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
        app.add_systems(Update, update_hud.run_if(in_state(PHASE)));
        app.add_systems(
            PostUpdate,
            (sync_head_transform, sync_name_labels)
                .chain()
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn cleanup_visual_resources(mut commands: Commands) {
    commands.remove_resource::<TrailRenderState>();
    commands.remove_resource::<ShownScores>();
}

fn spawn_camera(mut commands: Commands) {
    debug!("Spawning the Curve Fever camera");
    commands.spawn((
        gameplay_camera_2d(PHASE, VIEW_WIDTH, VIEW_HEIGHT),
        ShakyCamera::in_2d(),
    ));
}

fn empty_mesh() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new());
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, Vec::<[f32; 4]>::new());
    mesh.insert_indices(Indices::U32(Vec::new()));
    mesh
}

fn spawn_arena_and_meshes(
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    let backdrop = assets.load(BACKDROP_IMAGE);
    let size = Vec2::new(VIEW_WIDTH, VIEW_HEIGHT);
    commands.spawn((
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(size),
            ..Sprite::from_image(backdrop.clone())
        },
        Transform::from_xyz(0.0, 0.0, BACKDROP_Z),
        children![shake_margin(backdrop, size)],
    ));

    let mut flash_timer = Timer::from_seconds(CLEAR_FLASH_DURATION, TimerMode::Once);
    flash_timer.set_elapsed(flash_timer.duration());
    commands.spawn((
        ClearFlash { timer: flash_timer },
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Sprite::from_color(
            Color::srgba(0.55, 0.88, 1.0, 0.0),
            Vec2::new(ARENA_WIDTH, ARENA_HEIGHT),
        ),
        Transform::from_xyz(ARENA_CENTER_X, ARENA_CENTER_Y, CLEAR_FLASH_Z),
    ));

    let glow_mesh = meshes.add(empty_mesh());
    let core_mesh = meshes.add(empty_mesh());
    let neck_mesh = meshes.add(empty_mesh());

    let glow_mat = materials.add(ColorMaterial {
        color: Color::WHITE,
        alpha_mode: AlphaMode2d::Blend,
        ..default()
    });
    let core_mat = materials.add(ColorMaterial {
        color: Color::WHITE,
        alpha_mode: AlphaMode2d::Opaque,
        ..default()
    });

    commands.spawn((
        TrailGlowMeshMarker,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Mesh2d(glow_mesh.clone()),
        MeshMaterial2d(glow_mat),
        Transform::from_xyz(0.0, 0.0, TRAIL_GLOW_Z),
    ));
    commands.spawn((
        TrailCoreMeshMarker,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Mesh2d(core_mesh.clone()),
        MeshMaterial2d(core_mat.clone()),
        Transform::from_xyz(0.0, 0.0, TRAIL_CORE_Z),
    ));
    commands.spawn((
        LiveNeckMeshMarker,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Mesh2d(neck_mesh.clone()),
        MeshMaterial2d(core_mat),
        Transform::from_xyz(0.0, 0.0, LIVE_NECK_Z),
    ));

    commands.insert_resource(TrailRenderState {
        rendered_generation: u64::MAX,
        rendered_count: 0,
        glow_mesh,
        core_mesh,
        neck_mesh,
        glow_positions: Vec::new(),
        glow_colors: Vec::new(),
        glow_indices: Vec::new(),
        core_positions: Vec::new(),
        core_colors: Vec::new(),
        core_indices: Vec::new(),
    });
    commands.insert_resource(ShownScores::default());
}

fn spawn_hud(mut commands: Commands) {
    // Sleek top header bar sitting inside the reserved 32u top strip above ARENA_TOP.
    commands
        .spawn((
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                top: px(6.0),
                left: px(16.0),
                right: px(16.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(16.0),
                ..default()
            },
        ))
        .with_children(|bar| {
            bar.spawn((
                RoundHud,
                Pickable::IGNORE,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(ROUND_HUD_FONT_SIZE),
                    ..default()
                },
                TextColor(Color::srgba(0.86, 0.9, 0.98, 0.92)),
            ));
            bar.spawn((
                ScoreStrip,
                Pickable::IGNORE,
                Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(16.0),
                    ..default()
                },
            ));
        });

    commands.spawn((
        RoundBanner,
        DespawnOnExit(PHASE),
        Pickable::IGNORE,
        Visibility::Hidden,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(ROUND_NOTE_FONT_SIZE),
            ..default()
        },
        TextColor(ROUND_NOTE_COLOR),
        Node {
            position_type: PositionType::Absolute,
            top: px(ROUND_NOTE_TOP_MARGIN),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
    ));
}

fn add_head_visuals(
    trigger: On<Add<CurveHead>>,
    heads: Query<(&CurveHead, &CurveState)>,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let Ok((head, state)) = heads.get(trigger.entity) else {
        return;
    };
    let color = player_color(head.color);
    let head_image = assets.load(HEAD_IMAGE);

    commands
        .entity(trigger.entity)
        .insert((
            Sprite {
                color,
                custom_size: Some(Vec2::splat(HEAD_SPRITE_SIZE)),
                ..Sprite::from_image(head_image.clone())
            },
            Transform::from_xyz(state.position.x, state.position.y, HEAD_Z)
                .with_rotation(Quat::from_rotation_z(state.heading)),
        ))
        .with_children(|parent| {
            parent.spawn((
                EffectHaloSprite,
                DisableReplicateHierarchy,
                Visibility::Hidden,
                Sprite {
                    color: EFFECT_GHOST_COLOR,
                    custom_size: Some(Vec2::splat(HALO_SPRITE_SIZE)),
                    ..Sprite::from_image(head_image)
                },
                Transform::from_xyz(0.0, 0.0, -0.08),
            ));
            parent.spawn((
                AimArrowSprite,
                DisableReplicateHierarchy,
                Sprite {
                    color,
                    custom_size: Some(AIM_COUNTDOWN_SIZE),
                    ..Sprite::from_image(assets.load(AIM_ARROW_IMAGE))
                },
                Transform::from_xyz(AIM_COUNTDOWN_OFFSET_X, 0.0, 0.05),
            ));
        });

    commands.spawn((
        HeadNameLabel {
            head: trigger.entity,
            base_color: color,
        },
        DespawnOnExit(PHASE),
        Text2d::new(head.name.clone()),
        TextFont {
            font_size: FontSize::Px(NAME_FONT_SIZE * ART_SCALE),
            ..default()
        },
        TextLayout::justify(Justify::Center),
        TextColor(color),
        Transform::from_xyz(state.position.x, state.position.y + NAME_OFFSET_Y, LABEL_Z)
            .with_scale(Vec3::splat(1.0 / ART_SCALE)),
    ));
}

fn add_powerup_sprite(
    trigger: On<Add<Powerup>>,
    pickups: Query<&Powerup>,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let Ok(pickup) = pickups.get(trigger.entity) else {
        return;
    };
    let image = match pickup.kind {
        PowerupKind::SpeedUp => POWERUP_SPEED_IMAGE,
        PowerupKind::SlowDown => POWERUP_SLOW_IMAGE,
        PowerupKind::Ghost => POWERUP_GHOST_IMAGE,
        PowerupKind::WallWrap => POWERUP_WRAP_IMAGE,
        PowerupKind::ThickRivals => POWERUP_THICK_IMAGE,
        PowerupKind::InvertRivals => POWERUP_INVERT_IMAGE,
        PowerupKind::ClearTrails => POWERUP_CLEAR_IMAGE,
    };
    commands.entity(trigger.entity).insert((
        Sprite {
            custom_size: Some(Vec2::splat(2.0 * POWERUP_RADIUS)),
            ..Sprite::from_image(assets.load(image))
        },
        Transform::from_xyz(pickup.position.x, pickup.position.y, POWERUP_Z),
    ));
}

fn shown_curve_state(
    state: CurveState,
    previous: Option<&PreviousTick<CurveState>>,
    overstep: f32,
) -> CurveState {
    let previous = previous
        .filter(|PreviousTick(prev)| prev.position.distance(state.position) <= SNAP_DISTANCE);
    smoothed(&state, previous, overstep)
}

fn sync_head_transform(
    time: Res<Time<Fixed>>,
    mut curves: Query<Smoothed<CurveState>, With<CurveHead>>,
) {
    for (state, previous, mut transform) in &mut curves {
        let shown = shown_curve_state(*state, previous, time.overstep_fraction());
        transform.translation.x = shown.position.x;
        transform.translation.y = shown.position.y;
        transform.rotation = Quat::from_rotation_z(shown.heading);
    }
}

fn sync_name_labels(
    heads: Query<(&Transform, &CurveState, &CurveAlive), With<CurveHead>>,
    mut labels: Query<(Entity, &HeadNameLabel, &mut Transform, &mut TextColor), Without<CurveHead>>,
    mut commands: Commands,
) {
    for (entity, label, mut transform, mut text_color) in &mut labels {
        let Ok((head_transform, state, alive)) = heads.get(label.head) else {
            commands.entity(entity).despawn();
            continue;
        };
        transform.translation.x = head_transform.translation.x;
        transform.translation.y = head_transform.translation.y + NAME_OFFSET_Y;

        // Keep name bright during countdown/launch, then fade out gently so it never obscures trails.
        let alpha = if !alive.0 {
            0.0
        } else if state.distance <= NAME_FADE_START_DIST {
            0.95
        } else {
            let t = ((state.distance - NAME_FADE_START_DIST)
                / (NAME_FADE_END_DIST - NAME_FADE_START_DIST))
                .clamp(0.0, 1.0);
            0.95 * (1.0 - t)
        };
        text_color.0 = label.base_color.with_alpha(alpha);
    }
}

type HeadVisualParts<'w> = (
    &'w CurveHead,
    &'w CurveState,
    &'w CurveAlive,
    &'w CurveEffects,
    &'w mut Sprite,
    &'w Children,
);

type AimArrowParts<'w> = (&'w mut Sprite, &'w mut Transform, &'w mut Visibility);
type AimArrowFilter = (
    With<AimArrowSprite>,
    Without<CurveHead>,
    Without<EffectHaloSprite>,
);
type HaloParts<'w> = (&'w mut Sprite, &'w mut Transform, &'w mut Visibility);
type HaloFilter = (
    With<EffectHaloSprite>,
    Without<CurveHead>,
    Without<AimArrowSprite>,
);

fn update_head_visuals(
    time: Res<Time>,
    timeline: Option<Res<LocalTimeline>>,
    start: Option<Single<&StartTick>>,
    mut heads: Query<HeadVisualParts, (Without<AimArrowSprite>, Without<EffectHaloSprite>)>,
    mut arrows: Query<AimArrowParts, AimArrowFilter>,
    mut halos: Query<HaloParts, HaloFilter>,
) {
    let tick = timeline.map_or(lightyear::prelude::Tick(0), |t| t.tick());
    let started = start.is_some_and(|s| s.has_started(tick));
    let elapsed = time.elapsed_secs();
    let countdown_pulse = 1.0 + 0.14 * (elapsed * 6.0).sin();
    let halo_pulse = 1.0 + 0.12 * (elapsed * 8.0).sin();

    for (head, state, alive, effects, mut sprite, children) in &mut heads {
        let base = player_color(head.color);
        let ghost = effects.is_ghost(tick);
        let head_alpha = if !alive.0 {
            0.35
        } else if ghost || !state.is_drawing() {
            0.48
        } else {
            1.0
        };
        sprite.color = base.with_alpha(head_alpha);

        let halo_color = if !alive.0 {
            None
        } else if effects.is_inverted(tick) || effects.is_thick(tick) {
            Some(EFFECT_DEBUFF_COLOR)
        } else if ghost {
            Some(EFFECT_GHOST_COLOR)
        } else if effects.can_wrap(tick) {
            Some(EFFECT_WRAP_COLOR)
        } else if effects.is_fast(tick) {
            Some(EFFECT_SPEED_COLOR)
        } else if effects.is_slow(tick) {
            Some(EFFECT_SLOW_COLOR)
        } else {
            None
        };

        for child in children.iter() {
            if let Ok((mut arrow_sprite, mut arrow_tf, mut arrow_vis)) = arrows.get_mut(child) {
                if !alive.0 {
                    arrow_vis.set_if_neq(Visibility::Hidden);
                } else {
                    arrow_vis.set_if_neq(Visibility::Inherited);
                    if started {
                        arrow_sprite.custom_size = Some(AIM_PLAY_SIZE);
                        arrow_sprite.color = base.with_alpha(head_alpha);
                        arrow_tf.translation.x = AIM_PLAY_OFFSET_X;
                        arrow_tf.scale = Vec3::ONE;
                    } else {
                        arrow_sprite.custom_size = Some(AIM_COUNTDOWN_SIZE);
                        arrow_sprite.color = Color::WHITE.with_alpha(0.95);
                        arrow_tf.translation.x = AIM_COUNTDOWN_OFFSET_X;
                        arrow_tf.scale = Vec3::splat(countdown_pulse);
                    }
                }
            } else if let Ok((mut halo_sprite, mut halo_tf, mut halo_vis)) = halos.get_mut(child) {
                match halo_color {
                    Some(color) => {
                        halo_vis.set_if_neq(Visibility::Inherited);
                        halo_sprite.color = color;
                        halo_tf.scale = Vec3::splat(halo_pulse);
                    }
                    None => {
                        halo_vis.set_if_neq(Visibility::Hidden);
                    }
                }
            }
        }
    }
}

/// Append a rounded capsule between `seg.from` and `seg.to` into a triangle-list mesh buffer.
fn append_capsule(
    from: Vec2,
    to: Vec2,
    radius: f32,
    rgba: [f32; 4],
    positions: &mut Vec<[f32; 3]>,
    colors: &mut Vec<[f32; 4]>,
    indices: &mut Vec<u32>,
) {
    let dir = to - from;
    let len = dir.length();
    let base_angle = if len > 1e-4 { dir.to_angle() } else { 0.0 };

    // Semicircular fan at `from` (from base_angle + π/2 to base_angle + 3π/2)
    // and semicircular fan at `to` (from base_angle - π/2 to base_angle + π/2),
    // joined cleanly across the body so every corner bends seamlessly.
    let center_idx = positions.len() as u32;
    let mid = (from + to) * 0.5;
    positions.push([mid.x, mid.y, 0.0]);
    colors.push(rgba);

    let ring_start = positions.len() as u32;
    for i in 0..=CAPSULE_CAP_STEPS {
        let t = i as f32 / CAPSULE_CAP_STEPS as f32;
        let angle = base_angle - PI * 0.5 + PI * t;
        let pt = to + Vec2::from_angle(angle) * radius;
        positions.push([pt.x, pt.y, 0.0]);
        colors.push(rgba);
    }
    for i in 0..=CAPSULE_CAP_STEPS {
        let t = i as f32 / CAPSULE_CAP_STEPS as f32;
        let angle = base_angle + PI * 0.5 + PI * t;
        let pt = from + Vec2::from_angle(angle) * radius;
        positions.push([pt.x, pt.y, 0.0]);
        colors.push(rgba);
    }

    let ring_len = 2 * (CAPSULE_CAP_STEPS as u32 + 1);
    for i in 0..ring_len {
        let next = (i + 1) % ring_len;
        indices.push(center_idx);
        indices.push(ring_start + i);
        indices.push(ring_start + next);
    }
}

fn upload_mesh(mesh: &mut Mesh, positions: &[[f32; 3]], colors: &[[f32; 4]], indices: &[u32]) {
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.to_vec());
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors.to_vec());
    mesh.insert_indices(Indices::U32(indices.to_vec()));
}

type GlowVis = (With<TrailGlowMeshMarker>, Without<TrailCoreMeshMarker>);
type CoreVis = (With<TrailCoreMeshMarker>, Without<TrailGlowMeshMarker>);

fn sync_trail_meshes(
    local_trails: Res<LocalTrailStore>,
    mut render: ResMut<TrailRenderState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut glow_vis: Single<&mut Visibility, GlowVis>,
    mut core_vis: Single<&mut Visibility, CoreVis>,
) {
    let mut dirty = false;
    if render.rendered_generation != local_trails.generation {
        render.rendered_generation = local_trails.generation;
        render.rendered_count = 0;
        render.glow_positions.clear();
        render.glow_colors.clear();
        render.glow_indices.clear();
        render.core_positions.clear();
        render.core_colors.clear();
        render.core_indices.clear();
        dirty = true;
    }

    if local_trails.segments.len() > render.rendered_count {
        for seg in &local_trails.segments[render.rendered_count..] {
            push_segment_geometry(seg, &mut render);
        }
        render.rendered_count = local_trails.segments.len();
        dirty = true;
    }

    if !dirty {
        return;
    }

    if render.core_indices.is_empty() {
        glow_vis.set_if_neq(Visibility::Hidden);
        core_vis.set_if_neq(Visibility::Hidden);
    } else {
        glow_vis.set_if_neq(Visibility::Inherited);
        core_vis.set_if_neq(Visibility::Inherited);
        if let Some(mut mesh) = meshes.get_mut(&render.glow_mesh) {
            upload_mesh(
                &mut mesh,
                &render.glow_positions,
                &render.glow_colors,
                &render.glow_indices,
            );
        }
        if let Some(mut mesh) = meshes.get_mut(&render.core_mesh) {
            upload_mesh(
                &mut mesh,
                &render.core_positions,
                &render.core_colors,
                &render.core_indices,
            );
        }
    }
}

fn push_segment_geometry(seg: &NetTrailSegment, render: &mut TrailRenderState) {
    let base = player_color(seg.color);
    let core_rgba = LinearRgba::from(base).to_f32_array();
    let glow_rgba = LinearRgba::from(base.with_alpha(TRAIL_GLOW_ALPHA)).to_f32_array();
    append_capsule(
        seg.from,
        seg.to,
        seg.radius + TRAIL_GLOW_EXTRA_RADIUS,
        glow_rgba,
        &mut render.glow_positions,
        &mut render.glow_colors,
        &mut render.glow_indices,
    );
    append_capsule(
        seg.from,
        seg.to,
        seg.radius,
        core_rgba,
        &mut render.core_positions,
        &mut render.core_colors,
        &mut render.core_indices,
    );
}

type LocalCurveNeck<'w> = (
    &'w CurveHead,
    &'w CurveState,
    &'w CurveAlive,
    &'w CurveEffects,
    &'w Transform,
);

/// Bridges the tiny prediction gap between the host's last confirmed trail endpoint and the local
/// player's smoothed head so your own trail feels welded directly to your nose.
fn sync_live_neck_mesh(
    timeline: Option<Res<LocalTimeline>>,
    local_trails: Res<LocalTrailStore>,
    render: Res<TrailRenderState>,
    mut meshes: ResMut<Assets<Mesh>>,
    own_curve: Query<LocalCurveNeck, With<InputMarker<CurveInput>>>,
    mut neck_vis: Single<&mut Visibility, With<LiveNeckMeshMarker>>,
) {
    let tick = timeline.map_or(lightyear::prelude::Tick(0), |t| t.tick());
    let Ok((head, state, alive, effects, transform)) = own_curve.single() else {
        neck_vis.set_if_neq(Visibility::Hidden);
        return;
    };
    if !alive.0 || !state.is_drawing() || effects.is_ghost(tick) {
        neck_vis.set_if_neq(Visibility::Hidden);
        return;
    }
    let Some(&(last_pt, radius)) = local_trails.last_endpoint.get(&head.owner) else {
        neck_vis.set_if_neq(Visibility::Hidden);
        return;
    };
    let head_pos = transform.translation.truncate();
    let dist = head_pos.distance(last_pt);
    if dist < 0.35 || dist > LIVE_NECK_MAX_DIST {
        neck_vis.set_if_neq(Visibility::Hidden);
        return;
    }

    let mut positions = Vec::with_capacity(16);
    let mut colors = Vec::with_capacity(16);
    let mut indices = Vec::with_capacity(48);
    let rgba = LinearRgba::from(player_color(head.color)).to_f32_array();
    append_capsule(
        last_pt,
        head_pos,
        radius,
        rgba,
        &mut positions,
        &mut colors,
        &mut indices,
    );
    if let Some(mut mesh) = meshes.get_mut(&render.neck_mesh) {
        upload_mesh(&mut mesh, &positions, &colors, &indices);
    }
    neck_vis.set_if_neq(Visibility::Inherited);
}

fn animate_powerups(time: Res<Time>, mut pickups: Query<(&Powerup, &mut Transform)>) {
    let elapsed = time.elapsed_secs();
    for (pickup, mut transform) in &mut pickups {
        let phase = (elapsed * POWERUP_BOB_SPEED + pickup.position.x * 0.05).sin();
        transform.translation.x = pickup.position.x;
        transform.translation.y = pickup.position.y + phase * POWERUP_BOB_HEIGHT;
        transform.scale = Vec3::splat(1.0 + 0.08 * phase);
    }
}

fn spawn_crash_vfx(
    trigger: On<CurveCrashed>,
    assets: Res<AssetServer>,
    mut impact: ResMut<Impact>,
    mut commands: Commands,
) {
    impact.knockout(CRASH_SHAKE);
    let base_color = player_color(trigger.color);
    commands.spawn((
        CrashBurst {
            timer: Timer::from_seconds(CRASH_BURST_DURATION, TimerMode::Once),
            base_color,
            spin: if trigger.position.x >= 0.0 { 5.0 } else { -5.0 },
        },
        DespawnOnExit(PHASE),
        Sprite {
            color: base_color,
            custom_size: Some(Vec2::splat(CRASH_BURST_SIZE)),
            ..Sprite::from_image(assets.load(CRASH_BURST_IMAGE))
        },
        Transform::from_xyz(trigger.position.x, trigger.position.y, CRASH_Z)
            .with_scale(Vec3::splat(0.35)),
    ));

    let head_img = assets.load(HEAD_IMAGE);
    for i in 0..CRASH_SPARK_COUNT {
        let angle = TAU * (i as f32) / (CRASH_SPARK_COUNT as f32) + trigger.position.y * 0.03;
        let speed = CRASH_SPARK_SPEED * (0.7 + 0.45 * ((i % 3) as f32 / 2.0));
        commands.spawn((
            CrashSpark {
                timer: Timer::from_seconds(CRASH_BURST_DURATION * 1.15, TimerMode::Once),
                velocity: Vec2::from_angle(angle) * speed,
                base_color,
            },
            DespawnOnExit(PHASE),
            Sprite {
                color: base_color,
                custom_size: Some(Vec2::splat(CRASH_SPARK_SIZE)),
                ..Sprite::from_image(head_img.clone())
            },
            Transform::from_xyz(trigger.position.x, trigger.position.y, CRASH_Z + 0.05),
        ));
    }
}

fn spawn_powerup_vfx(
    trigger: On<PowerupPickedUp>,
    mut flashes: Query<(&mut ClearFlash, &mut Visibility)>,
    mut commands: Commands,
) {
    let color = if trigger.kind.is_global() {
        Color::srgb(0.48, 0.9, 1.0)
    } else if trigger.kind.affects_rivals() {
        Color::srgb(1.0, 0.42, 0.46)
    } else {
        Color::srgb(0.45, 0.96, 0.56)
    };

    commands.spawn((
        PowerupCallout {
            timer: Timer::from_seconds(CALLOUT_DURATION, TimerMode::Once),
            base_color: color,
        },
        DespawnOnExit(PHASE),
        Text2d::new(trigger.kind.callout()),
        TextFont {
            font_size: FontSize::Px(CALLOUT_FONT_SIZE * ART_SCALE),
            ..default()
        },
        TextLayout::justify(Justify::Center),
        TextColor(color),
        Transform::from_xyz(trigger.position.x, trigger.position.y + 8.0, LABEL_Z)
            .with_scale(Vec3::splat(1.0 / ART_SCALE)),
    ));

    if trigger.kind == PowerupKind::ClearTrails {
        for (mut flash, mut vis) in &mut flashes {
            flash.timer.reset();
            vis.set_if_neq(Visibility::Inherited);
        }
    }
}

type CrashBurstParts<'w> = (
    Entity,
    &'w mut CrashBurst,
    &'w mut Transform,
    &'w mut Sprite,
);

fn animate_crash_bursts(
    time: Res<Time>,
    mut bursts: Query<CrashBurstParts>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut burst, mut transform, mut sprite) in &mut bursts {
        burst.timer.tick(time.delta());
        if burst.timer.is_finished() {
            commands.entity(entity).despawn();
            continue;
        }
        let t = burst.timer.fraction();
        let scale = 0.35 + 1.25 * (1.0 - (1.0 - t) * (1.0 - t));
        transform.scale = Vec3::splat(scale);
        transform.rotate_z(burst.spin * dt);
        sprite.color = burst.base_color.with_alpha((1.0 - t).max(0.0));
    }
}

type CrashSparkParts<'w> = (
    Entity,
    &'w mut CrashSpark,
    &'w mut Transform,
    &'w mut Sprite,
);

fn animate_crash_sparks(
    time: Res<Time>,
    mut sparks: Query<CrashSparkParts>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut spark, mut transform, mut sprite) in &mut sparks {
        spark.timer.tick(time.delta());
        if spark.timer.is_finished() {
            commands.entity(entity).despawn();
            continue;
        }
        let t = spark.timer.fraction();
        let drag = (1.0 - 2.6 * dt).max(0.0);
        spark.velocity *= drag;
        transform.translation.x += spark.velocity.x * dt;
        transform.translation.y += spark.velocity.y * dt;
        let rem = (1.0 - t).max(0.0);
        transform.scale = Vec3::splat(0.3 + 0.7 * rem);
        sprite.color = spark.base_color.with_alpha(rem);
    }
}

fn animate_powerup_callouts(
    time: Res<Time>,
    mut callouts: Query<(Entity, &mut PowerupCallout, &mut Transform, &mut TextColor)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut callout, mut transform, mut color) in &mut callouts {
        callout.timer.tick(time.delta());
        if callout.timer.is_finished() {
            commands.entity(entity).despawn();
            continue;
        }
        let t = callout.timer.fraction();
        transform.translation.y += CALLOUT_RISE_SPEED * dt * (1.0 - 0.5 * t);
        let alpha = if t < 0.65 {
            1.0
        } else {
            ((1.0 - t) / 0.35).clamp(0.0, 1.0)
        };
        color.0 = callout.base_color.with_alpha(alpha);
    }
}

fn animate_clear_flash(
    time: Res<Time>,
    mut flashes: Query<(&mut ClearFlash, &mut Sprite, &mut Visibility)>,
) {
    for (mut flash, mut sprite, mut vis) in &mut flashes {
        if flash.timer.is_finished() {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        flash.timer.tick(time.delta());
        let alpha = 0.28 * flash.timer.fraction_remaining();
        sprite.color = Color::srgba(0.55, 0.9, 1.0, alpha);
        if flash.timer.is_finished() {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

type RoundHudFilter = (With<RoundHud>, Without<RoundBanner>);
type RoundBannerFilter = (With<RoundBanner>, Without<RoundHud>);

fn update_hud(
    board: Option<Single<&CurveFeverBoard>>,
    mut round_text: Single<&mut Text, RoundHudFilter>,
    mut banner: Single<(&mut Text, &mut Visibility), RoundBannerFilter>,
    score_strip: Single<(Entity, Option<&Children>), With<ScoreStrip>>,
    mut shown: ResMut<ShownScores>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };

    let round_label = if board.total_rounds > 1 {
        format!("Round {} / {}", board.round, board.total_rounds)
    } else {
        "Curve Fever".into()
    };
    if round_text.0 != round_label {
        round_text.0 = round_label;
    }

    match &board.round_note {
        Some(note) => {
            if banner.0.0 != *note {
                banner.0.0.clone_from(note);
            }
            banner.1.set_if_neq(Visibility::Inherited);
        }
        None => {
            banner.1.set_if_neq(Visibility::Hidden);
        }
    }

    let mut ordered: Vec<(String, u8, u32)> = board
        .scores
        .iter()
        .map(|s| (s.name.clone(), s.color, s.points))
        .collect();
    ordered.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    if shown.0 != ordered {
        shown.0.clone_from(&ordered);
        let (strip_entity, children) = *score_strip;
        if let Some(children) = children {
            for child in children.iter() {
                commands.entity(child).despawn();
            }
        }
        commands.entity(strip_entity).with_children(|strip| {
            for (name, color_idx, pts) in &ordered {
                let accent = player_color(*color_idx);
                strip.spawn((
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: px(6.0),
                        ..default()
                    },
                    children![
                        (
                            Pickable::IGNORE,
                            Node {
                                width: px(10.0),
                                height: px(10.0),
                                border_radius: BorderRadius::MAX,
                                ..default()
                            },
                            BackgroundColor(accent),
                        ),
                        (
                            Pickable::IGNORE,
                            Text::new(format!("{name} {pts}")),
                            TextFont {
                                font_size: FontSize::Px(SCORE_HUD_FONT_SIZE),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ),
                    ],
                ));
            }
        });
    }
}
