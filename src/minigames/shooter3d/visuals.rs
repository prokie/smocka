//! Local-only 3D visuals and HUD for 3D Shooter: first-person camera and gun, cursor grab,
//! lighting, sky, arena meshes, opponent capsules with visors, floating name tags, paint balls,
//! crosshair, hit marker, health bar, round clock, leader line, and hold-`Tab` scoreboard.

use std::f32::consts::FRAC_PI_4;

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::{Position, Rotation};
use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};

use super::PHASE;
use super::arena::{ArenaLayout, BlockKind, COURTYARD, Ramp};
use super::body::{Health, RespawnAt, Shooter, SpawnShield};
use super::config::{
    EYE_HEIGHT, MAX_HEALTH, PAINT_BALL_RADIUS, PLAYER_CAPSULE_LENGTH, PLAYER_HEIGHT, PLAYER_RADIUS,
};
use super::round::{RoundClock, Scoreboard, shooter3d_placements};
use super::shooter_input::{LookAngles, ShooterInput};
use super::shots::{LocalHitConfirmed, PaintBall, PaintBallPosition};
use crate::camera::{GameplayCamera, gameplay_camera_3d};
use crate::display::DisplaySettings;
use crate::menu::MenuOverlay;
use crate::minigames::countdown::StartTick;
use crate::minigames::outcome::ordinal;
use crate::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use crate::players::{local_peer_id, player_color};

const SKY_COLOR: Color = Color::srgb(0.50, 0.76, 0.95);
const FLOOR_COLOR: Color = Color::srgb(0.76, 0.79, 0.82);
const WALL_COLOR: Color = Color::srgb(0.47, 0.52, 0.59);
const COVER_COLOR: Color = Color::srgb(0.84, 0.56, 0.24);
const PLATFORM_COLOR: Color = Color::srgb(0.36, 0.62, 0.54);
const RAMP_COLOR: Color = Color::srgb(0.44, 0.70, 0.61);
const VISOR_COLOR: Color = Color::srgb(0.11, 0.14, 0.20);
const GUN_COLOR: Color = Color::srgb(0.18, 0.20, 0.24);
const HUD_BG: Color = Color::srgba(0.08, 0.10, 0.14, 0.72);
const SCOREBOARD_BG: Color = Color::srgba(0.08, 0.09, 0.13, 0.90);

const AMBIENT_BRIGHTNESS: f32 = 350.0;
const SUN_ILLUMINANCE: f32 = 12_000.0;
/// Offset from the capsule centre to the player's eye level.
const EYE_OFFSET_Y: f32 = EYE_HEIGHT - PLAYER_HEIGHT * 0.5;
/// Height above a player's capsule centre where their floating name tag is anchored.
const NAME_TAG_HEIGHT: f32 = PLAYER_HEIGHT * 0.5 + 0.35;
/// How long the HUD hit marker flashes after a confirmed hit (seconds).
const HIT_MARKER_DURATION: f32 = 0.18;

/// Marker on opponent [`Shooter`] entities once their 3D capsule mesh and visor have been attached.
#[derive(Component)]
struct ShooterVisual;

/// Marker on [`PaintBall`] entities once their 3D sphere mesh has been attached.
#[derive(Component)]
struct PaintBallVisual;

/// Floating UI name tag tracking a remote [`Shooter`] entity.
#[derive(Component)]
struct NameTag {
    target: Entity,
}

/// One segment of the HUD health bar (`index` from `0` to `MAX_HEALTH - 1`).
#[derive(Component)]
struct HealthPip(u32);

/// Marker on the HUD hit-marker ticks.
#[derive(Component)]
struct HitMarkerTick;

/// Top-centre round clock text (`M:SS`).
#[derive(Component)]
struct ClockText;

/// Top-centre your-knockouts text (`You: 4 / 10`).
#[derive(Component)]
struct ScoreText;

/// Top-centre leader text (`Leader: Ada 7`).
#[derive(Component)]
struct LeaderText;

/// Status banner above the health bar (respawn countdown or spawn shield).
#[derive(Component)]
struct StatusText;

/// Root container for the hold-`Tab` full scoreboard overlay.
#[derive(Component)]
struct ScoreboardOverlay;

/// Header caption inside [`ScoreboardOverlay`].
#[derive(Component)]
struct ScoreboardHeader;

/// Rows container inside [`ScoreboardOverlay`].
#[derive(Component)]
struct ScoreboardRows;

/// Local only: countdown timer for the HUD hit-marker flash.
#[derive(Resource, Default)]
struct HitMarkerState {
    remaining: f32,
    knockout: bool,
}

/// Spawns the 3D camera, directional sun with shadows, ambient light, arena meshes, opponent
/// capsules, paint balls, HUD, and manages cursor grab while in [`PHASE`]. Kept separate from
/// [`Shooter3dPlugin`](super::Shooter3dPlugin) so headless tests never touch rendering or windows.
pub struct Shooter3dVisualsPlugin;

impl Plugin for Shooter3dVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HitMarkerState>();
        app.add_observer(on_local_hit_confirmed);
        app.add_systems(OnEnter(PHASE), (spawn_arena_visuals, spawn_hud));
        app.add_systems(OnExit(PHASE), (release_cursor, reset_hit_marker));
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<PaintBallPosition>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                sync_cursor_grab,
                sync_display_settings.run_if(
                    resource_exists::<DisplaySettings>
                        .and_then(resource_changed::<DisplaySettings>),
                ),
                attach_opponent_visuals,
                sync_opponent_appearance,
                attach_paint_ball_visuals,
                sync_paint_ball_transforms,
                update_health_and_status_hud,
                update_round_hud,
                update_scoreboard_overlay,
                update_hit_marker,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_local_player_camera
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            update_name_tags
                .after(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn on_local_hit_confirmed(trigger: On<LocalHitConfirmed>, mut marker: ResMut<HitMarkerState>) {
    marker.remaining = HIT_MARKER_DURATION;
    marker.knockout = trigger.event().knockout;
}

fn reset_hit_marker(mut marker: ResMut<HitMarkerState>) {
    *marker = HitMarkerState::default();
}

/// Grab the cursor while actively playing in a focused window with no overlay menu open; release
/// it immediately on Esc/menu, focus loss, or leaving the phase.
fn sync_cursor_grab(
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    let should_grab = window.focused && overlays.is_empty();
    let target_mode = if should_grab {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    let target_visible = !should_grab;
    if cursor.grab_mode != target_mode {
        cursor.grab_mode = target_mode;
    }
    if cursor.visible != target_visible {
        cursor.visible = target_visible;
    }
}

fn release_cursor(mut cursor: Option<Single<&mut CursorOptions, With<PrimaryWindow>>>) {
    if let Some(ref mut cursor) = cursor {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

fn spawn_arena_visuals(
    mut commands: Commands,
    display: Option<Res<DisplaySettings>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let display = display.map(|display| *display).unwrap_or_default();
    let eye = COURTYARD.spawns[0] + Vec3::Y * EYE_HEIGHT;
    let look_at = Vec3::new(0.0, 1.2, 0.0);
    let gun_mesh = meshes.add(Cuboid::new(0.10, 0.12, 0.44));
    let gun_material = materials.add(StandardMaterial {
        base_color: GUN_COLOR,
        perceptual_roughness: 0.45,
        metallic: 0.2,
        ..default()
    });

    commands
        .spawn((
            gameplay_camera_3d(PHASE),
            Projection::Perspective(PerspectiveProjection {
                fov: display.fov_radians(),
                ..default()
            }),
            Camera {
                clear_color: ClearColorConfig::Custom(SKY_COLOR),
                ..default()
            },
            AmbientLight {
                color: Color::WHITE,
                brightness: AMBIENT_BRIGHTNESS,
                ..default()
            },
            Transform::from_translation(eye).looking_at(look_at, Vec3::Y),
        ))
        .with_children(|camera| {
            // Simple first-person paint marker box held on the right side of the view.
            camera.spawn((
                Mesh3d(gun_mesh),
                MeshMaterial3d(gun_material),
                Transform::from_xyz(0.26, -0.22, -0.46),
            ));
        });

    // Sun angled across the arena so cover blocks, platforms and ramps cast clear shadows.
    commands.spawn((
        DirectionalLight {
            illuminance: SUN_ILLUMINANCE,
            shadow_maps_enabled: display.shadows,
            ..default()
        },
        Transform::from_xyz(14.0, 22.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        DespawnOnExit(PHASE),
    ));

    spawn_layout_meshes(&mut commands, &mut meshes, &mut materials, &COURTYARD);
}

/// Apply live changes to [`DisplaySettings::fov_degrees`] and [`DisplaySettings::shadows`] while
/// playing 3D Shooter.
fn sync_display_settings(
    display: Res<DisplaySettings>,
    mut cameras: Query<&mut Projection, With<GameplayCamera>>,
    mut lights: Query<&mut DirectionalLight>,
) {
    let fov = display.fov_radians();
    for mut projection in &mut cameras {
        if let Projection::Perspective(ref mut perspective) = *projection
            && (perspective.fov - fov).abs() > 1e-5
        {
            perspective.fov = fov;
        }
    }
    for mut light in &mut lights {
        if light.shadow_maps_enabled != display.shadows {
            light.shadow_maps_enabled = display.shadows;
        }
    }
}

/// Spawn the FPS HUD: top-centre round clock / score / leader bar, centre crosshair + hit marker,
/// bottom-left health pips + status banner, and hidden hold-`Tab` scoreboard overlay.
fn spawn_hud(mut commands: Commands) {
    // Top-centre status strip: round clock, your knockouts, and current leader.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: px(14.0),
                width: percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            DespawnOnExit(PHASE),
        ))
        .with_children(|top| {
            top.spawn((
                Node {
                    column_gap: px(20.0),
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(px(18.0), px(8.0)),
                    border_radius: BorderRadius::all(px(8.0)),
                    ..default()
                },
                BackgroundColor(HUD_BG),
            ))
            .with_children(|bar| {
                bar.spawn((
                    ClockText,
                    Text::new("3:00"),
                    TextFont::from_font_size(22.0),
                    TextColor(Color::WHITE),
                ));
                bar.spawn((
                    ScoreText,
                    Text::new("You: 0"),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::srgb(0.86, 0.92, 1.0)),
                ));
                bar.spawn((
                    LeaderText,
                    Text::new(""),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::srgb(1.0, 0.88, 0.45)),
                ));
            });
        });

    // Full-screen centred overlay for crosshair + hit marker.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            DespawnOnExit(PHASE),
        ))
        .with_children(|center| {
            center
                .spawn(Node {
                    width: px(32.0),
                    height: px(32.0),
                    ..default()
                })
                .with_children(|reticle| {
                    // Four crosshair arms (left, right, top, bottom) around a 4 px centre gap.
                    for (left, top, width, height) in [
                        (4.0, 15.0, 8.0, 2.0),
                        (20.0, 15.0, 8.0, 2.0),
                        (15.0, 4.0, 2.0, 8.0),
                        (15.0, 20.0, 2.0, 8.0),
                    ] {
                        reticle.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: px(left),
                                top: px(top),
                                width: px(width),
                                height: px(height),
                                ..default()
                            },
                            BackgroundColor(Color::WHITE),
                            Outline::new(px(1.0), Val::ZERO, Color::srgba(0.0, 0.0, 0.0, 0.7)),
                        ));
                    }

                    // Diagonal X hit-marker ticks (hidden until `LocalHitConfirmed`).
                    for (left, top, angle) in [
                        (6.0, 6.0, FRAC_PI_4),
                        (18.0, 6.0, -FRAC_PI_4),
                        (6.0, 18.0, -FRAC_PI_4),
                        (18.0, 18.0, FRAC_PI_4),
                    ] {
                        reticle.spawn((
                            HitMarkerTick,
                            Node {
                                position_type: PositionType::Absolute,
                                left: px(left),
                                top: px(top),
                                width: px(8.0),
                                height: px(2.5),
                                ..default()
                            },
                            UiTransform::from_rotation(Rot2::radians(angle)),
                            BackgroundColor(Color::WHITE),
                            Visibility::Hidden,
                        ));
                    }
                });
        });

    // Bottom-left segmented health bar and respawn/shield status text (above "Esc: menu").
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(20.0),
                bottom: px(36.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..default()
            },
            DespawnOnExit(PHASE),
        ))
        .with_children(|corner| {
            corner.spawn((
                StatusText,
                Text::new(""),
                TextFont::from_font_size(16.0),
                TextColor(Color::WHITE),
                Visibility::Hidden,
            ));
            corner
                .spawn((
                    Node {
                        column_gap: px(6.0),
                        padding: UiRect::all(px(8.0)),
                        border_radius: BorderRadius::all(px(6.0)),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                ))
                .with_children(|bar| {
                    for index in 0..MAX_HEALTH {
                        bar.spawn((
                            HealthPip(index),
                            Node {
                                width: px(26.0),
                                height: px(12.0),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.28, 0.82, 0.45)),
                        ));
                    }
                });
        });

    // Hold-Tab full scoreboard overlay (hidden by default).
    commands
        .spawn((
            ScoreboardOverlay,
            GlobalZIndex(2),
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            DespawnOnExit(PHASE),
        ))
        .with_children(|screen| {
            screen
                .spawn((
                    BackgroundColor(SCOREBOARD_BG),
                    Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(10.0),
                        padding: UiRect::axes(px(32.0), px(24.0)),
                        border_radius: BorderRadius::all(px(10.0)),
                        min_width: px(360.0),
                        ..default()
                    },
                ))
                .with_children(|card| {
                    card.spawn((
                        Text::new("Scoreboard"),
                        TextFont::from_font_size(32.0),
                        TextColor(Color::WHITE),
                    ));
                    card.spawn((
                        ScoreboardHeader,
                        Text::new(""),
                        TextFont::from_font_size(16.0),
                        TextColor(Color::srgb(0.72, 0.76, 0.82)),
                    ));
                    card.spawn((
                        ScoreboardRows,
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(6.0),
                            width: percent(100.0),
                            ..default()
                        },
                    ));
                });
        });
}

type LocalStatusQuery<'w, 's> = Single<
    'w,
    's,
    (&'static Health, &'static RespawnAt, &'static SpawnShield),
    With<InputMarker<ShooterInput>>,
>;

fn update_health_and_status_hud(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    local_player: Option<LocalStatusQuery>,
    mut pips: Query<(&HealthPip, &mut BackgroundColor)>,
    mut status: Single<(&mut Text, &mut TextColor, &mut Visibility), With<StatusText>>,
) {
    let tick = timeline.tick();
    let Some(local_player) = local_player else {
        status.2.set_if_neq(Visibility::Hidden);
        return;
    };
    let (health, respawn_at, shield) = *local_player;
    let remaining = health.remaining;
    let fill = match remaining {
        0..=1 => Color::srgb(0.92, 0.28, 0.28),
        2 => Color::srgb(0.95, 0.72, 0.22),
        _ => Color::srgb(0.28, 0.82, 0.45),
    };
    let empty = Color::srgba(1.0, 1.0, 1.0, 0.16);
    for (pip, mut color) in &mut pips {
        color.0 = if pip.0 < remaining { fill } else { empty };
    }

    if !health.is_alive() {
        let secs = respawn_at.0.map_or(0.0, |at| {
            let ticks_left = (at - tick).max(0) as f32;
            ticks_left * fixed.timestep().as_secs_f32()
        });
        status.0.0 = format!("Knocked out — respawning in {secs:.1}s");
        status.1.0 = Color::srgb(1.0, 0.55, 0.55);
        status.2.set_if_neq(Visibility::Inherited);
    } else if shield.active(tick) {
        status.0.0 = "Spawn shield".into();
        status.1.0 = Color::srgb(0.45, 0.88, 1.0);
        status.2.set_if_neq(Visibility::Inherited);
    } else {
        status.2.set_if_neq(Visibility::Hidden);
    }
}

type ClockHudQuery<'w, 's> = Single<
    'w,
    's,
    (&'static mut Text, &'static mut TextColor),
    (With<ClockText>, Without<ScoreText>, Without<LeaderText>),
>;
type ScoreHudQuery<'w, 's> =
    Single<'w, 's, &'static mut Text, (With<ScoreText>, Without<ClockText>, Without<LeaderText>)>;
type LeaderHudQuery<'w, 's> =
    Single<'w, 's, &'static mut Text, (With<LeaderText>, Without<ClockText>, Without<ScoreText>)>;

#[derive(SystemParam)]
struct RoundHudTexts<'w, 's> {
    clock: ClockHudQuery<'w, 's>,
    score: ScoreHudQuery<'w, 's>,
    leader: LeaderHudQuery<'w, 's>,
}

fn update_round_hud(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    round: Option<Single<(&StartTick, &RoundClock, &Scoreboard)>>,
    mut texts: RoundHudTexts,
) {
    let Some(round) = round else {
        return;
    };
    let (start, clock, scoreboard) = *round;
    let remaining = clock.remaining_secs(timeline.tick(), start.0, fixed.timestep());
    texts.clock.0.0 = format_clock(remaining);
    texts.clock.1.0 = if remaining <= 15 {
        Color::srgb(1.0, 0.42, 0.36)
    } else {
        Color::WHITE
    };

    let you = local_peer_id(&local_client);
    let my_ko = you
        .and_then(|id| scoreboard.entry(id))
        .map_or(0, |entry| entry.knockouts);
    texts.score.0 = format!("You: {my_ko} / {}", clock.target_knockouts);

    let ranked = scoreboard.ranked();
    texts.leader.0 = match ranked.as_slice() {
        [] => String::new(),
        [first] => format!("Leader: {} {}", first.name, first.knockouts),
        [first, second, ..] if first.knockouts == second.knockouts => {
            format!("Tied: {}", first.knockouts)
        }
        [first, ..] => format!("Leader: {} {}", first.name, first.knockouts),
    };
}

/// Format whole seconds as `M:SS`.
fn format_clock(total_secs: u32) -> String {
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

#[derive(SystemParam)]
struct ScoreboardUi<'w, 's> {
    overlay: Single<'w, 's, &'static mut Visibility, With<ScoreboardOverlay>>,
    header: Single<'w, 's, &'static mut Text, With<ScoreboardHeader>>,
    rows: Single<'w, 's, Entity, With<ScoreboardRows>>,
    overlays: Query<'w, 's, (), MenuOverlay>,
}

fn update_scoreboard_overlay(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    round: Option<Single<(&RoundClock, &Scoreboard)>>,
    mut ui: ScoreboardUi,
    mut last_rendered: Local<Vec<(String, u8)>>,
    mut commands: Commands,
) {
    let held = keys.pressed(KeyCode::Tab)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.pressed(GamepadButton::Select));
    let visible = held && ui.overlays.is_empty() && round.is_some();
    ui.overlay.set_if_neq(if visible {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !visible {
        return;
    }
    let Some(round) = round else {
        return;
    };
    let (clock, scoreboard) = *round;
    ui.header.0 = format!("First to {} knockouts", clock.target_knockouts);

    let you = local_peer_id(&local_client);
    let placements = shooter3d_placements(&scoreboard.entries);
    let rows: Vec<(String, u8)> = placements
        .iter()
        .map(|placement| {
            let suffix = if Some(placement.player) == you {
                " (you)"
            } else {
                ""
            };
            (
                format!(
                    "{} {}{}  —  {}",
                    ordinal(placement.place),
                    placement.name,
                    suffix,
                    placement.note
                ),
                placement.color,
            )
        })
        .collect();
    if *last_rendered == rows {
        return;
    }
    *last_rendered = rows.clone();
    commands.entity(*ui.rows).despawn_children();
    commands.entity(*ui.rows).with_children(|list| {
        for (line, color) in rows {
            list.spawn((
                Text::new(line),
                TextFont::from_font_size(20.0),
                TextColor(player_color(color)),
            ));
        }
    });
}

fn update_hit_marker(
    time: Res<Time>,
    mut marker: ResMut<HitMarkerState>,
    mut ticks: Query<(&mut Visibility, &mut BackgroundColor), With<HitMarkerTick>>,
) {
    if marker.remaining > 0.0 {
        marker.remaining = (marker.remaining - time.delta_secs()).max(0.0);
    }
    let visible = marker.remaining > 0.0;
    let tint = if marker.knockout {
        Color::srgb(1.0, 0.30, 0.30)
    } else {
        Color::WHITE
    };
    for (mut visibility, mut color) in &mut ticks {
        *visibility = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        color.0 = tint;
    }
}

type LocalPlayerTransform<'w, 's> =
    Single<'w, 's, &'static Transform, (With<InputMarker<ShooterInput>>, Without<GameplayCamera>)>;

type ReadyOpponents<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Shooter),
    (With<Position>, With<Rotation>, Without<ShooterVisual>),
>;

/// Keep the first-person camera pinned to the local player's smoothed eye position, oriented by the
/// instant local [`LookAngles`] so rollback corrections never jerk the view.
fn follow_local_player_camera(
    look: Res<LookAngles>,
    local_player: Option<LocalPlayerTransform>,
    mut camera: Option<Single<&mut Transform, With<GameplayCamera>>>,
) {
    let (Some(player), Some(camera)) = (local_player, camera.as_deref_mut()) else {
        return;
    };
    camera.translation = player.translation + Vec3::Y * EYE_OFFSET_Y;
    if look.initialized {
        camera.rotation = look.rotation();
    }
}

/// Attach a coloured capsule, visor and floating name tag to every remote [`Shooter`] once both
/// `Position` and `Rotation` have arrived (avoiding a 1-frame flash at the origin on interpolated
/// peers). The local player's own body is not drawn.
fn attach_opponent_visuals(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    shooters: ReadyOpponents,
) {
    let local_owner = local_peer_id(&local_client);
    for (entity, shooter) in &shooters {
        if Some(shooter.owner) == local_owner {
            continue;
        }
        let body_color = player_color(shooter.color);
        let body_mesh = meshes.add(Capsule3d::new(PLAYER_RADIUS, PLAYER_CAPSULE_LENGTH));
        let body_mat = materials.add(StandardMaterial {
            base_color: body_color,
            perceptual_roughness: 0.6,
            ..default()
        });
        let visor_mesh = meshes.add(Cuboid::new(0.50, 0.16, 0.18));
        let visor_mat = materials.add(StandardMaterial {
            base_color: VISOR_COLOR,
            perceptual_roughness: 0.25,
            ..default()
        });

        commands
            .entity(entity)
            .insert((
                ShooterVisual,
                Mesh3d(body_mesh),
                MeshMaterial3d(body_mat),
                Visibility::default(),
            ))
            .with_children(|body| {
                // Visor on the `-Z` face (matching yaw = 0 forward).
                body.spawn((
                    Mesh3d(visor_mesh),
                    MeshMaterial3d(visor_mat),
                    Transform::from_xyz(0.0, EYE_OFFSET_Y, -(PLAYER_RADIUS * 0.82)),
                ));
            });

        commands.spawn((
            NameTag { target: entity },
            Text::new(shooter.name.clone()),
            TextFont::from_font_size(14.0),
            TextColor(Color::WHITE),
            BackgroundColor(Color::srgba(0.08, 0.10, 0.14, 0.65)),
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(px(6), px(2)),
                ..default()
            },
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
    }
}

/// Hide knocked-out opponents' capsules until they respawn, and give spawn-shielded opponents a
/// subtle cyan emissive glow so players can see spawn protection.
fn sync_opponent_appearance(
    timeline: Res<LocalTimeline>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut opponents: Query<
        (
            &Health,
            &SpawnShield,
            &MeshMaterial3d<StandardMaterial>,
            &mut Visibility,
        ),
        With<ShooterVisual>,
    >,
) {
    let tick = timeline.tick();
    for (health, shield, mat_handle, mut visibility) in &mut opponents {
        *visibility = if health.is_alive() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if let Some(mut material) = materials.get_mut(&mat_handle.0) {
            material.emissive = if shield.active(tick) {
                LinearRgba::new(0.15, 0.55, 0.75, 1.0)
            } else {
                LinearRgba::BLACK
            };
        }
    }
}

/// Attach a bright sphere mesh in the shooter's colour to every newly spawned [`PaintBall`].
fn attach_paint_ball_visuals(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    balls: Query<(Entity, &PaintBall, &PaintBallPosition), Without<PaintBallVisual>>,
) {
    for (entity, ball, position) in &balls {
        let color = player_color(ball.color);
        let mesh = meshes.add(Sphere::new(PAINT_BALL_RADIUS));
        let material = materials.add(StandardMaterial {
            base_color: color,
            unlit: true,
            ..default()
        });
        commands.entity(entity).insert((
            PaintBallVisual,
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform::from_translation(position.0),
        ));
    }
}

/// Smoothly interpolate each [`PaintBall`]'s rendered `Transform` between fixed ticks.
fn sync_paint_ball_transforms(
    fixed: Res<Time<Fixed>>,
    mut balls: Query<Smoothed<PaintBallPosition>, With<PaintBallVisual>>,
) {
    let overstep = fixed.overstep_fraction();
    for (current, previous, mut transform) in &mut balls {
        transform.translation = smoothed(current, previous, overstep).0;
    }
}

/// Project each alive opponent's head position into screen coordinates for its floating
/// [`NameTag`], hiding it when knocked out or behind the camera and despawning it once the
/// opponent leaves.
fn update_name_tags(
    mut commands: Commands,
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    targets: Query<(&GlobalTransform, &Health), With<Shooter>>,
    mut tags: Query<(Entity, &NameTag, &mut Node, &mut Visibility)>,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, camera_transform) = *camera;
    for (tag_entity, tag, mut node, mut visibility) in &mut tags {
        let Ok((target_transform, health)) = targets.get(tag.target) else {
            commands.entity(tag_entity).despawn();
            continue;
        };
        if !health.is_alive() {
            *visibility = Visibility::Hidden;
            continue;
        }
        let head = target_transform.translation() + Vec3::Y * NAME_TAG_HEIGHT;
        match camera.world_to_viewport(camera_transform, head) {
            Ok(screen_pos) => {
                node.left = px(screen_pos.x - 32.0);
                node.top = px(screen_pos.y - 12.0);
                *visibility = Visibility::Visible;
            }
            Err(_) => {
                *visibility = Visibility::Hidden;
            }
        }
    }
}

fn spawn_layout_meshes(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    layout: &ArenaLayout,
) {
    let floor_mat = materials.add(StandardMaterial {
        base_color: FLOOR_COLOR,
        perceptual_roughness: 0.9,
        ..default()
    });
    let wall_mat = materials.add(StandardMaterial {
        base_color: WALL_COLOR,
        perceptual_roughness: 0.85,
        ..default()
    });
    let cover_mat = materials.add(StandardMaterial {
        base_color: COVER_COLOR,
        perceptual_roughness: 0.75,
        ..default()
    });
    let platform_mat = materials.add(StandardMaterial {
        base_color: PLATFORM_COLOR,
        perceptual_roughness: 0.8,
        ..default()
    });
    let ramp_mat = materials.add(StandardMaterial {
        base_color: RAMP_COLOR,
        perceptual_roughness: 0.8,
        ..default()
    });

    for &block in layout.blocks {
        let size = block.size();
        let material = match block.kind {
            BlockKind::Floor => floor_mat.clone(),
            BlockKind::Wall => wall_mat.clone(),
            BlockKind::Cover => cover_mat.clone(),
            BlockKind::Platform => platform_mat.clone(),
        };
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(size.x, size.y, size.z))),
            MeshMaterial3d(material),
            Transform::from_translation(block.center()),
            DespawnOnExit(PHASE),
        ));
    }

    for &ramp in layout.ramps {
        commands.spawn((
            Mesh3d(meshes.add(ramp_mesh(ramp))),
            MeshMaterial3d(ramp_mat.clone()),
            Transform::from_translation(ramp.center()),
            DespawnOnExit(PHASE),
        ));
    }
}

/// Builds a flat-shaded triangular prism [`Mesh`] from [`Ramp::local_vertices`] so the rendered
/// ramp matches its Avian3d convex hull vertex-for-vertex.
fn ramp_mesh(ramp: Ramp) -> Mesh {
    let v = ramp.local_vertices();
    let faces: [[usize; 3]; 8] = [
        // Sloped top (2 triangles)
        [0, 4, 5],
        [0, 5, 1],
        // Vertical back (2 triangles)
        [2, 3, 5],
        [2, 5, 4],
        // Flat bottom (2 triangles)
        [0, 1, 3],
        [0, 3, 2],
        // Side triangles
        [0, 2, 4],
        [1, 5, 3],
    ];

    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(faces.len() * 3);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(faces.len() * 3);
    let mut indices: Vec<u32> = Vec::with_capacity(faces.len() * 3);

    for [a, b, c] in faces {
        let pa = v[a];
        let pb = v[b];
        let pc = v[c];
        let normal = (pb - pa).cross(pc - pa).normalize();
        let base = positions.len() as u32;
        positions.push(pa.to_array());
        positions.push(pb.to_array());
        positions.push(pc.to_array());
        normals.push(normal.to_array());
        normals.push(normal.to_array());
        normals.push(normal.to_array());
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use bevy::prelude::*;

    use super::{format_clock, ramp_mesh, sync_display_settings};
    use crate::camera::GameplayCamera;
    use crate::display::DisplaySettings;
    use crate::minigames::shooter3d::arena::{Ramp, RampDirection};

    #[test]
    fn sync_display_settings_updates_camera_fov_and_light_shadows() {
        let mut world = World::new();
        world.insert_resource(DisplaySettings {
            fov_degrees: 80,
            shadows: false,
            ..default()
        });
        let camera = world
            .spawn((
                GameplayCamera,
                Projection::Perspective(PerspectiveProjection::default()),
            ))
            .id();
        let light = world
            .spawn(DirectionalLight {
                shadow_maps_enabled: true,
                ..default()
            })
            .id();

        world.run_system_cached(sync_display_settings).unwrap();

        let Projection::Perspective(perspective) = world.get::<Projection>(camera).unwrap() else {
            panic!("expected perspective projection");
        };
        assert!((perspective.fov - 80.0_f32.to_radians()).abs() < 1e-5);
        assert!(
            !world
                .get::<DirectionalLight>(light)
                .unwrap()
                .shadow_maps_enabled
        );
    }

    #[test]
    fn clock_formats_minutes_and_zero_padded_seconds() {
        assert_eq!(format_clock(180), "3:00");
        assert_eq!(format_clock(65), "1:05");
        assert_eq!(format_clock(9), "0:09");
        assert_eq!(format_clock(0), "0:00");
    }

    #[test]
    fn ramp_mesh_has_outward_facing_normals_for_every_direction() {
        for rise in [
            RampDirection::PosX,
            RampDirection::NegX,
            RampDirection::PosZ,
            RampDirection::NegZ,
        ] {
            let ramp = Ramp::new(Vec3::new(-2.0, 0.0, -1.5), Vec3::new(2.0, 2.0, 1.5), rise);
            let centroid = ramp.local_vertices().into_iter().sum::<Vec3>() / 6.0;
            let mesh = ramp_mesh(ramp);
            let Some(VertexAttributeValues::Float32x3(positions)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("missing positions");
            };
            let Some(VertexAttributeValues::Float32x3(normals)) =
                mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
            else {
                panic!("missing normals");
            };
            for tri in 0..(positions.len() / 3) {
                let a = Vec3::from_array(positions[tri * 3]);
                let b = Vec3::from_array(positions[tri * 3 + 1]);
                let c = Vec3::from_array(positions[tri * 3 + 2]);
                let face_center = (a + b + c) / 3.0;
                let normal = Vec3::from_array(normals[tri * 3]);
                assert!(
                    normal.dot(face_center - centroid) > 0.0,
                    "{rise:?} triangle {tri} normal {normal} points inward"
                );
            }
        }
    }
}
