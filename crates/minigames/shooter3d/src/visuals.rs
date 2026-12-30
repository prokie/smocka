//! Local-only 3D visuals and HUD for 3D Shooter: first-person camera, cursor grab, floating name
//! tags, crosshair, hit marker, health bar, round clock, leader line, and hold-`Tab` scoreboard.
//! The arena with its sky and light, what's beyond its walls, opponents, guns, weapon pads, flying
//! paint and its splats, camera kicks and flashes, being knocked out, and the kill feed have their
//! own files in `visuals/`.
//!
//! Spectators get the same view and HUD through the eyes of the player they watch (see
//! [`spectate`](super::spectate)), and that player's name.

mod backdrop;
mod characters;
mod details;
mod feel;
mod gun;
mod kill_feed;
mod knockout;
mod paint;
mod props;
mod scenery;
mod splats;
mod tiles;
mod weapons;

use std::f32::consts::FRAC_PI_4;

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline, PeerId};

use super::PHASE;
use super::arena::ShooterLayer;
use super::body::{Health, Shooter, ShooterState, SpawnShield, look_rotation};
use super::config::{ARENA_HALF_X, ARENA_HALF_Z, EYE_HEIGHT, MAX_HEALTH, PLAYER_HEIGHT};
use super::round::{RoundClock, Scoreboard, shooter3d_placements, team_shooter3d_placements};
use super::shooter_input::{LookAngles, ShooterInput};
use super::shots::LocalHitConfirmed;
use super::sounds::Shooter3dSoundsPlugin;
use super::spectate::Watched;
use super::team::{Shooter3dMode, Team};
use backdrop::BackdropPlugin;
use characters::{Character, CharactersPlugin};
use feel::{Feel, FeelPlugin};
use gun::{ViewGunPlugin, view_gun};
use kill_feed::KillFeedPlugin;
use knockout::{Down, KnockoutPlugin};
use paint::PaintPlugin;
use props::PropsPlugin;
use scenery::SceneryPlugin;
use smocka_shared::camera::{GameplayCamera, gameplay_camera_3d};
use smocka_shared::controls::{ControlAction, Controls, InputDevice, Verb};
use smocka_shared::display::DisplaySettings;
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera, unfrozen};
use smocka_shared::minigames::lighting::{Glow, color_grading};
use smocka_shared::minigames::outcome::ordinal;
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::MenuOverlay;
use splats::PaintSplatsPlugin;
use weapons::{WeaponPadsPlugin, WeaponsInHand, weapon_color};

/// Behind everything until the arena is known, and with it the sky.
const SKY_COLOR: Color = Color::srgb(0.50, 0.76, 0.95);
const HUD_BG: Color = Color::srgba(0.08, 0.10, 0.14, 0.72);
const SCOREBOARD_BG: Color = Color::srgba(0.08, 0.09, 0.13, 0.90);

/// The glow around bright things. Only what's brighter than anything in plain sunlight gets one, so
/// the rest stays sharp.
const GLOW: Glow = Glow {
    above: 2.6,
    strength: 0.35,
};
/// Makes up for the colour that tonemapping takes away.
const SATURATION: f32 = 1.45;
/// How far a full shake turns the camera (radians).
const SHAKE_ANGLE: f32 = 4.5_f32.to_radians();
/// Offset from the capsule centre to the player's eye level.
const EYE_OFFSET_Y: f32 = EYE_HEIGHT - PLAYER_HEIGHT * 0.5;
/// Height above a player's capsule centre where their floating name tag is anchored.
const NAME_TAG_HEIGHT: f32 = PLAYER_HEIGHT * 0.5 + 0.35;
/// Where the camera waits until there's a player to see through: up in a corner, over every
/// arena's walls and blocks.
const WAITING_VIEW: Vec3 = Vec3::new(-ARENA_HALF_X, 13.0, -ARENA_HALF_Z);
/// How long the HUD hit marker flashes after a confirmed hit (seconds).
const HIT_MARKER_DURATION: f32 = 0.18;

/// Floating UI name tag tracking a remote [`Shooter`] entity.
#[derive(Component)]
struct NameTag {
    target: Entity,
}

/// One segment of the HUD health bar (`index` from `0` to `MAX_HEALTH - 1`).
#[derive(Component)]
struct HealthPip(u32);

/// The crosshair, with the hit marker in it.
#[derive(Component)]
struct Crosshair;

/// Marker on the HUD hit-marker ticks.
#[derive(Component)]
struct HitMarkerTick;

/// Top-centre round clock text (`M:SS`).
#[derive(Component)]
struct ClockText;

/// Top-centre knockouts text for the player whose eyes this peer sees through (`You: 4 / 10`).
#[derive(Component)]
struct ScoreText;

/// Top-centre leader text (`Leader: Ada 7`).
#[derive(Component)]
struct LeaderText;

/// Status banner above the health bar (spawn shield).
#[derive(Component)]
struct StatusText;

/// Panel beside the health bar with the weapon in hand and its seconds left. Hidden with just the
/// ordinary gun.
#[derive(Component)]
struct WeaponPanel;

/// The text inside [`WeaponPanel`].
#[derive(Component)]
struct WeaponText;

/// Bottom-centre lines naming the player a spectator watches, and how to switch. Hidden while
/// playing.
#[derive(Component)]
struct WatchedPanel;

/// The watched player's name inside [`WatchedPanel`], in their colour.
#[derive(Component)]
struct WatchedName;

/// The line inside [`WatchedPanel`] saying which controls switch players.
#[derive(Component)]
struct WatchedHint;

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

/// Spawns the 3D camera, the arena with its sky and light, opponents, paint balls, HUD, and
/// manages cursor grab while in [`PHASE`]. Kept separate from
/// [`Shooter3dPlugin`](super::Shooter3dPlugin) so headless tests never touch rendering or windows.
pub struct Shooter3dVisualsPlugin;

impl Plugin for Shooter3dVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            Shooter3dSoundsPlugin,
            FeelPlugin,
            KillFeedPlugin,
            KnockoutPlugin,
            CharactersPlugin,
            ViewGunPlugin,
            WeaponPadsPlugin,
            PaintPlugin,
            PaintSplatsPlugin,
            SceneryPlugin,
            PropsPlugin,
            BackdropPlugin,
        ));
        app.init_resource::<HitMarkerState>();
        app.add_observer(on_local_hit_confirmed);
        app.add_systems(OnEnter(PHASE), (spawn_camera, spawn_hud));
        app.add_systems(OnExit(PHASE), (release_cursor, reset_hit_marker));
        app.add_systems(
            Update,
            (
                sync_cursor_grab,
                sync_fov.run_if(
                    resource_exists::<DisplaySettings>
                        .and_then(resource_changed::<DisplaySettings>),
                ),
                attach_name_tags,
                update_health_and_status_hud,
                update_weapon_hud,
                update_round_hud,
                update_watched_panel,
                update_scoreboard_overlay,
                update_hit_marker,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_viewed_player
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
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
/// it immediately on Esc/menu, focus loss, or leaving the phase. Spectators, who don't aim, keep
/// theirs.
fn sync_cursor_grab(
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
    own_player: Query<(), With<InputMarker<ShooterInput>>>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    let should_grab = window.focused && overlays.is_empty() && !own_player.is_empty();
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

fn spawn_camera(mut commands: Commands, display: Option<Res<DisplaySettings>>) {
    let display = display.map(|display| *display).unwrap_or_default();
    let mut camera = commands.spawn((
        gameplay_camera_3d(PHASE),
        ShakyCamera::turning(SHAKE_ANGLE),
        GLOW,
        color_grading(0.0, SATURATION, 1.06),
        Projection::Perspective(PerspectiveProjection {
            fov: display.fov_radians(),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        Transform::from_translation(WAITING_VIEW).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    camera.with_child(view_gun());
}

/// Apply live changes to [`DisplaySettings::fov_degrees`] while playing 3D Shooter.
fn sync_fov(
    display: Res<DisplaySettings>,
    mut cameras: Query<&mut Projection, With<GameplayCamera>>,
) {
    let fov = display.fov_radians();
    for mut projection in &mut cameras {
        if let Projection::Perspective(ref mut perspective) = *projection
            && (perspective.fov - fov).abs() > 1e-5
        {
            perspective.fov = fov;
        }
    }
}

/// Spawn the FPS HUD: top-centre round clock / score / leader bar, centre crosshair + hit marker,
/// bottom-left health pips + weapon + status banner, bottom-centre watched player (for spectators), and
/// hidden hold-`Tab` scoreboard overlay.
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
                .spawn((
                    Crosshair,
                    Node {
                        width: px(32.0),
                        height: px(32.0),
                        ..default()
                    },
                ))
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

    // Bottom-left segmented health bar and spawn shield text (above "Esc: menu").
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(20.0),
                bottom: px(36.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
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
                .spawn(Node {
                    column_gap: px(8.0),
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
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
                    row.spawn((
                        WeaponPanel,
                        Visibility::Hidden,
                        Node {
                            padding: UiRect::axes(px(10.0), px(4.0)),
                            border_radius: BorderRadius::all(px(6.0)),
                            ..default()
                        },
                        BackgroundColor(HUD_BG),
                    ))
                    .with_child((
                        WeaponText,
                        Text::new(""),
                        TextFont::from_font_size(16.0),
                        TextColor(Color::WHITE),
                    ));
                });
        });

    // Bottom-centre watched player, above the "Watching" line every minigame shows.
    commands
        .spawn((
            WatchedPanel,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(48.0),
                width: percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            DespawnOnExit(PHASE),
        ))
        .with_children(|bottom| {
            bottom
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        padding: UiRect::axes(px(16.0), px(6.0)),
                        border_radius: BorderRadius::all(px(8.0)),
                        ..default()
                    },
                    BackgroundColor(SCOREBOARD_BG),
                ))
                .with_children(|panel| {
                    panel.spawn((
                        WatchedName,
                        Text::new(""),
                        TextFont::from_font_size(22.0),
                        TextColor(Color::WHITE),
                    ));
                    panel.spawn((
                        WatchedHint,
                        Text::new(""),
                        TextFont::from_font_size(14.0),
                        TextColor(Color::srgb(0.72, 0.76, 0.82)),
                    ));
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

/// Every player's status, and whether it's this peer's own.
type PlayerStatus = (
    &'static Shooter,
    &'static Health,
    &'static SpawnShield,
    Has<InputMarker<ShooterInput>>,
);

/// Show the health and spawn shield of the player whose eyes this peer sees through. What there is
/// to say once they're knocked out is in [`knockout`].
fn update_health_and_status_hud(
    timeline: Res<LocalTimeline>,
    watched: Res<Watched>,
    players: Query<PlayerStatus>,
    mut pips: Query<(&HealthPip, &mut BackgroundColor)>,
    mut status: Single<(&mut Text, &mut TextColor, &mut Visibility), With<StatusText>>,
) {
    let Some((_, health, shield, _)) = players
        .iter()
        .find(|(shooter, _, _, own)| watched.sees_through(shooter, *own))
    else {
        status.2.set_if_neq(Visibility::Hidden);
        return;
    };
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

    if health.is_alive() && shield.active(timeline.tick()) {
        status.0.0 = "Spawn shield".into();
        status.1.0 = Color::srgb(0.45, 0.88, 1.0);
        status.2.set_if_neq(Visibility::Inherited);
    } else {
        status.2.set_if_neq(Visibility::Hidden);
    }
}

/// Show the weapon that the player whose eyes this peer sees through has, and for how much longer.
fn update_weapon_hud(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    weapons: WeaponsInHand,
    mut panel: Single<&mut Visibility, With<WeaponPanel>>,
    text: Single<(&mut Text, &mut TextColor), With<WeaponText>>,
) {
    let Some((weapon, until)) = weapons.of(None) else {
        panel.set_if_neq(Visibility::Hidden);
        return;
    };
    panel.set_if_neq(Visibility::Inherited);
    let (mut text, mut color) = text.into_inner();
    let left = (until - timeline.tick()).max(0) as f32 * fixed.timestep().as_secs_f32();
    text.set_if_neq(Text(format!("{} {:.0}s", weapon.name(), left.ceil())));
    color.set_if_neq(TextColor(weapon_color(weapon)));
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
    watched: Res<Watched>,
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
    match scoreboard.mode {
        Shooter3dMode::FreeForAll => {
            texts.score.0 = score_line(scoreboard, you, *watched, clock.target_knockouts);
            let ranked = scoreboard.ranked();
            texts.leader.0 = match ranked.as_slice() {
                [] => String::new(),
                [first, second, ..] if first.knockouts == second.knockouts => {
                    format!("Tied: {}", first.knockouts)
                }
                [first, ..] => format!("Leader: {} {}", first.name, first.knockouts),
            };
        }
        Shooter3dMode::Teams => {
            texts.score.0 = team_score_line(scoreboard, clock.target_knockouts);
            texts.leader.0 = personal_ko_line(scoreboard, you, *watched);
        }
    }
}

/// Knockouts of the player whose eyes this peer sees through, out of the `target` that wins:
/// "You: 4 / 10" while playing, "Ada: 4 / 10" while watching Ada. Empty with nobody to show.
fn score_line(
    scoreboard: &Scoreboard,
    you: Option<PeerId>,
    watched: Watched,
    target: u32,
) -> String {
    let Some(entry) = watched.0.or(you).and_then(|id| scoreboard.entry(id)) else {
        return String::new();
    };
    let name = if watched.0.is_some() {
        entry.name.as_str()
    } else {
        "You"
    };
    format!("{name}: {} / {target}", entry.knockouts)
}

/// Team score banner for [`Shooter3dMode::Teams`]: `"Blue 4 – 2 Red (to 10)"`.
fn team_score_line(scoreboard: &Scoreboard, target: u32) -> String {
    format!(
        "Blue {} – {} Red (to {target})",
        scoreboard.team_knockouts(Team::Blue),
        scoreboard.team_knockouts(Team::Red)
    )
}

/// Personal knockout count shown beside the team score: `"You: 3 KO"` or `"Ada: 3 KO"`.
fn personal_ko_line(scoreboard: &Scoreboard, you: Option<PeerId>, watched: Watched) -> String {
    let Some(entry) = watched.0.or(you).and_then(|id| scoreboard.entry(id)) else {
        return String::new();
    };
    let name = if watched.0.is_some() {
        entry.name.as_str()
    } else {
        "You"
    };
    format!("{name}: {} KO", entry.knockouts)
}

type WatchedNameQuery<'w, 's> = Single<
    'w,
    's,
    (&'static mut Text, &'static mut TextColor),
    (With<WatchedName>, Without<WatchedHint>),
>;

#[derive(SystemParam)]
struct WatchedPanelUi<'w, 's> {
    panel: Single<'w, 's, &'static mut Visibility, With<WatchedPanel>>,
    name: WatchedNameQuery<'w, 's>,
    hint: Single<'w, 's, &'static mut Text, (With<WatchedHint>, Without<WatchedName>)>,
}

/// Name the player a spectator watches, and the controls that switch to another.
fn update_watched_panel(
    watched: Res<Watched>,
    controls: Res<Controls>,
    device: Option<Res<InputDevice>>,
    shooters: Query<&Shooter>,
    mut ui: WatchedPanelUi,
) {
    let active_device = device.as_deref().copied().unwrap_or_default();
    if !watched.is_changed()
        && !controls.is_changed()
        && !device.as_ref().is_some_and(Res::is_changed)
    {
        return;
    }
    let Some(shooter) = shooters
        .iter()
        .find(|shooter| watched.sees_through(shooter, false))
    else {
        ui.panel.set_if_neq(Visibility::Hidden);
        return;
    };
    ui.panel.set_if_neq(Visibility::Inherited);
    ui.name.0.0.clone_from(&shooter.name);
    ui.name.1.0 = player_color(shooter.color);
    ui.hint.0 = match active_device {
        InputDevice::Gamepad => "LB / RB: switch player".into(),
        InputDevice::KeyboardMouse => switch_hint(&controls),
    };
}

/// "A / D: switch player", with the first control bound to each of Strafe left and right. Just
/// one of them if the other is unbound, and empty if both are.
fn switch_hint(controls: &Controls) -> String {
    let bound: Vec<String> = [Verb::Left, Verb::Right]
        .into_iter()
        .filter_map(|verb| {
            controls
                .get(ControlAction::new(Minigame::Shooter3d, verb))
                .first()
        })
        .map(|control| control.name())
        .collect();
    if bound.is_empty() {
        return String::new();
    }
    format!("{}: switch player", bound.join(" / "))
}

/// Format whole seconds as `M:SS`.
fn format_clock(total_secs: u32) -> String {
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

#[derive(SystemParam)]
struct ScoreboardUi<'w, 's> {
    overlay: Single<'w, 's, &'static mut Visibility, With<ScoreboardOverlay>>,
    header: Single<'w, 's, &'static mut Text, With<ScoreboardHeader>>,
    rows: Single<'w, 's, (Entity, Option<&'static Children>), With<ScoreboardRows>>,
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
    let you = local_peer_id(&local_client);
    let placements = match scoreboard.mode {
        Shooter3dMode::FreeForAll => {
            ui.header.0 = format!("First to {} knockouts", clock.target_knockouts);
            shooter3d_placements(&scoreboard.entries)
        }
        Shooter3dMode::Teams => {
            ui.header.0 = format!(
                "Teams · Blue {} – {} Red (first to {})",
                scoreboard.team_knockouts(Team::Blue),
                scoreboard.team_knockouts(Team::Red),
                clock.target_knockouts
            );
            team_shooter3d_placements(&scoreboard.entries)
        }
    };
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
    let (rows_entity, children) = *ui.rows;
    if *last_rendered == rows && children.is_some_and(|c| !c.is_empty()) {
        return;
    }
    (*last_rendered).clone_from(&rows);
    commands.entity(rows_entity).despawn_children();
    commands.entity(rows_entity).with_children(|list| {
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

/// Every player's drawn position and look angles, and whether it's this peer's own.
type PlayerView = (
    &'static Shooter,
    &'static ShooterState,
    &'static Transform,
    Has<InputMarker<ShooterInput>>,
);

/// Keep the first-person camera pinned to a player's smoothed eye position. For the local player
/// it's oriented by the instant local [`LookAngles`], so rollback corrections never jerk the view;
/// for a player a spectator watches, by where they look. [`Feel`] kicks it on top of that, and
/// [`Down`] lays it on the floor once they're knocked out.
fn follow_viewed_player(
    feel: Res<Feel>,
    down: Res<Down>,
    look: Res<LookAngles>,
    watched: Res<Watched>,
    players: Query<PlayerView, Without<GameplayCamera>>,
    mut camera: Option<Single<&mut Transform, With<GameplayCamera>>>,
) {
    let viewed = players
        .iter()
        .find(|(shooter, _, _, own)| watched.sees_through(shooter, *own));
    let (Some((_, state, player, own)), Some(camera)) = (viewed, camera.as_deref_mut()) else {
        return;
    };
    let eyes = player.translation + Vec3::Y * EYE_OFFSET_Y;
    let looking = if own && look.initialized {
        look.rotation()
    } else {
        look_rotation(state.yaw, state.pitch)
    };
    let standing = Transform::from_translation(eyes).with_rotation(looking * feel.turn());
    **camera = down.view(standing);
}

/// Give every opponent a floating name tag along with their [`Character`].
fn attach_name_tags(
    mut commands: Commands,
    characters: Query<(Entity, &Shooter), Added<Character>>,
) {
    for (entity, shooter) in &characters {
        commands.spawn((
            NameTag { target: entity },
            Text::new(shooter.name.clone()),
            TextFont::from_font_size(14.0),
            TextColor(shooter.team.map_or(Color::WHITE, Team::color)),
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

/// Whether `from` (the camera) has an unobstructed line of sight to a player centred at
/// `target_center` — checking both eye level and chest centre against static arena geometry so
/// cover blocks hide tags while peeking over low walls or under overhangs still shows them.
fn has_line_of_sight(spatial_query: &SpatialQuery, from: Vec3, target_center: Vec3) -> bool {
    let arena_filter = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
    [target_center + Vec3::Y * EYE_OFFSET_Y, target_center]
        .into_iter()
        .any(|point| {
            let Ok((dir, dist)) = Dir3::new_and_length(point - from) else {
                return true;
            };
            spatial_query
                .cast_ray(from, dir, dist, true, &arena_filter)
                .is_none()
        })
}

/// Project each alive opponent's head position into screen coordinates for its floating
/// [`NameTag`], hiding it when knocked out, behind the camera, occluded by arena geometry, or
/// being watched through, and despawning it once the opponent leaves.
fn update_name_tags(
    mut commands: Commands,
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    watched: Res<Watched>,
    spatial_query: SpatialQuery,
    targets: Query<(&GlobalTransform, &Health, &Shooter)>,
    mut tags: Query<(Entity, &NameTag, &mut Node, &mut Visibility)>,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, camera_transform) = *camera;
    let camera_pos = camera_transform.translation();
    for (tag_entity, tag, mut node, mut visibility) in &mut tags {
        let Ok((target_transform, health, shooter)) = targets.get(tag.target) else {
            commands.entity(tag_entity).despawn();
            continue;
        };
        let target_center = target_transform.translation();
        if !health.is_alive()
            || watched.sees_through(shooter, false)
            || !has_line_of_sight(&spatial_query, camera_pos, target_center)
        {
            *visibility = Visibility::Hidden;
            continue;
        }
        let head = target_center + Vec3::Y * NAME_TAG_HEIGHT;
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

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{
        Down, EYE_OFFSET_Y, Feel, follow_viewed_player, format_clock, personal_ko_line, score_line,
        switch_hint, sync_fov, team_score_line,
    };
    use crate::body::{Shooter, ShooterState, look_rotation};
    use crate::round::{ScoreEntry, Scoreboard};
    use crate::spectate::Watched;
    use crate::team::{Shooter3dMode, Team};
    use crate::{LookAngles, ShooterInput};
    use smocka_shared::camera::GameplayCamera;
    use smocka_shared::controls::{BindingColumn, Control, ControlAction, Controls, Verb};
    use smocka_shared::display::DisplaySettings;
    use smocka_shared::minigames::Minigame;

    const ADA: PeerId = PeerId::Netcode(1);
    const BO: PeerId = PeerId::Netcode(2);

    fn spawn_player(world: &mut World, owner: PeerId, at: Vec3, yaw: f32) -> Entity {
        world
            .spawn((
                Shooter {
                    owner,
                    name: String::new(),
                    color: 0,
                    team: None,
                },
                ShooterState {
                    yaw,
                    pitch: 0.2,
                    grounded: true,
                    life: 0,
                },
                Transform::from_translation(at),
            ))
            .id()
    }

    fn camera_after_following(world: &mut World) -> Transform {
        world.run_system_cached(follow_viewed_player).unwrap();
        *world
            .query_filtered::<&Transform, With<GameplayCamera>>()
            .single(world)
            .unwrap()
    }

    #[test]
    fn camera_sees_through_your_own_eyes_or_the_watched_players() {
        let eye = Vec3::Y * EYE_OFFSET_Y;
        let mut world = World::new();
        world.init_resource::<Feel>();
        world.init_resource::<Down>();
        world.init_resource::<LookAngles>();
        world.init_resource::<Watched>();
        world.spawn((GameplayCamera, Transform::from_xyz(9.0, 9.0, 9.0)));
        let ada = spawn_player(&mut world, ADA, Vec3::new(1.0, 0.9, 2.0), 0.5);
        spawn_player(&mut world, BO, Vec3::new(-3.0, 0.9, 4.0), -1.0);

        // Nobody to look through yet: the camera stays put.
        let camera = camera_after_following(&mut world);
        assert_eq!(camera.translation, Vec3::splat(9.0));

        // Watching Bo: from Bo's eyes, looking where Bo does.
        world.resource_mut::<Watched>().0 = Some(BO);
        let camera = camera_after_following(&mut world);
        assert_eq!(camera.translation, Vec3::new(-3.0, 0.9, 4.0) + eye);
        assert!(camera.rotation.angle_between(look_rotation(-1.0, 0.2)) < 1e-3);

        // Playing as Ada: from Ada's eyes, looking along this peer's own look angles.
        world.resource_mut::<Watched>().0 = None;
        world
            .entity_mut(ada)
            .insert(InputMarker::<ShooterInput>::default());
        world.resource_mut::<LookAngles>().set(1.5, -0.3);
        let camera = camera_after_following(&mut world);
        assert_eq!(camera.translation, Vec3::new(1.0, 0.9, 2.0) + eye);
        assert!(camera.rotation.angle_between(look_rotation(1.5, -0.3)) < 1e-3);
    }

    #[test]
    fn score_line_is_yours_or_the_watched_players() {
        let entry = |player, name: &str, knockouts| ScoreEntry {
            player,
            name: name.into(),
            color: 0,
            team: None,
            knockouts,
            deaths: 0,
            knocked_out_by: None,
        };
        let board = Scoreboard {
            mode: Shooter3dMode::FreeForAll,
            entries: vec![entry(ADA, "Ada", 4), entry(BO, "Bo", 7)],
        };
        let spectator = PeerId::Netcode(3);
        assert_eq!(
            score_line(&board, Some(ADA), Watched(None), 10),
            "You: 4 / 10"
        );
        assert_eq!(
            score_line(&board, Some(spectator), Watched(Some(BO)), 10),
            "Bo: 7 / 10"
        );
        assert_eq!(score_line(&board, Some(spectator), Watched(None), 10), "");
    }

    #[test]
    fn team_score_line_sums_team_knockouts_and_shows_personal_count() {
        let team_entry = |player, name: &str, team: Team, knockouts| ScoreEntry {
            player,
            name: name.into(),
            color: team.color_index(),
            team: Some(team),
            knockouts,
            deaths: 0,
            knocked_out_by: None,
        };
        let board = Scoreboard {
            mode: Shooter3dMode::Teams,
            entries: vec![
                team_entry(ADA, "Ada", Team::Blue, 4),
                team_entry(BO, "Bo", Team::Blue, 3),
                team_entry(PeerId::Netcode(3), "Cy", Team::Red, 5),
            ],
        };
        assert_eq!(team_score_line(&board, 10), "Blue 7 – 5 Red (to 10)");
        assert_eq!(
            personal_ko_line(&board, Some(ADA), Watched(None)),
            "You: 4 KO"
        );
        assert_eq!(
            personal_ko_line(&board, Some(ADA), Watched(Some(BO))),
            "Bo: 3 KO"
        );
    }

    #[test]
    fn switch_hint_names_the_bound_controls() {
        crate::register();
        let left = ControlAction::new(Minigame::Shooter3d, Verb::Left);
        let right = ControlAction::new(Minigame::Shooter3d, Verb::Right);
        let mut controls = Controls::defaults_for([Minigame::Shooter3d]);
        assert_eq!(switch_hint(&controls), "A / D: switch player");

        controls.bind(right, BindingColumn::Primary, Control::Key(KeyCode::KeyK));
        // The last first: clearing the primary key moves the other one up.
        for column in BindingColumn::ALL.into_iter().rev() {
            controls.clear(left, column);
        }
        assert_eq!(switch_hint(&controls), "K: switch player");

        for column in BindingColumn::ALL.into_iter().rev() {
            controls.clear(right, column);
        }
        assert_eq!(switch_hint(&controls), "");
    }

    #[test]
    fn the_camera_sees_as_wide_as_the_display_settings_say() {
        let mut world = World::new();
        world.insert_resource(DisplaySettings {
            fov_degrees: 80,
            ..default()
        });
        let camera = world
            .spawn((
                GameplayCamera,
                Projection::Perspective(PerspectiveProjection::default()),
            ))
            .id();

        world.run_system_cached(sync_fov).unwrap();

        let Projection::Perspective(perspective) = world.get::<Projection>(camera).unwrap() else {
            panic!("expected perspective projection");
        };
        assert!((perspective.fov - 80.0_f32.to_radians()).abs() < 1e-5);
    }

    #[test]
    fn clock_formats_minutes_and_zero_padded_seconds() {
        assert_eq!(format_clock(180), "3:00");
        assert_eq!(format_clock(65), "1:05");
        assert_eq!(format_clock(9), "0:09");
        assert_eq!(format_clock(0), "0:00");
    }

    #[test]
    fn rematch_scoreboard_populates_even_when_rows_match_previous_match() {
        use super::{
            RoundClock, ScoreboardHeader, ScoreboardOverlay, ScoreboardRows,
            update_scoreboard_overlay,
        };

        let mut app = App::new();
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::Tab);
        app.insert_resource(keys);
        app.add_systems(Update, update_scoreboard_overlay);

        let world = app.world_mut();
        world.spawn((
            RoundClock {
                end_tick: lightyear::prelude::Tick(1000),
                target_knockouts: 10,
            },
            Scoreboard {
                mode: Shooter3dMode::FreeForAll,
                entries: vec![ScoreEntry {
                    player: ADA,
                    name: "Ada".into(),
                    color: 0,
                    team: None,
                    knockouts: 0,
                    deaths: 0,
                    knocked_out_by: None,
                }],
            },
        ));
        world.spawn((ScoreboardOverlay, Visibility::Hidden));
        world.spawn((ScoreboardHeader, Text::default()));
        let first_rows = world.spawn(ScoreboardRows).id();
        app.update();
        assert_eq!(
            app.world().get::<Children>(first_rows).unwrap().len(),
            1,
            "first match scoreboard should populate"
        );

        // Simulate rematch: previous rows node despawned and a fresh empty one spawned.
        app.world_mut().despawn(first_rows);
        let rematch_rows = app.world_mut().spawn(ScoreboardRows).id();
        app.update();
        assert_eq!(
            app.world().get::<Children>(rematch_rows).unwrap().len(),
            1,
            "rematch scoreboard must populate even with identical initial scores"
        );
    }

    #[test]
    fn name_tag_line_of_sight_is_blocked_by_cover_and_clear_in_the_open() {
        use avian3d::prelude::{Physics, PhysicsTime, SpatialQuery};
        use bevy::ecs::system::SystemState;

        use super::has_line_of_sight;
        use crate::arena::{COURTYARD, spawn_layout_colliders};
        use crate::body::{body_center_from_feet, eye_position};
        use smocka_shared::network::NetworkPlugin;
        use smocka_shared::physics::PhysicsPlugin;

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        spawn_layout_colliders(&mut app.world_mut().commands(), &COURTYARD);
        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);

        let mut sys = SystemState::<SpatialQuery>::new(app.world_mut());
        let query = sys.get(app.world()).unwrap();

        // Central 2.2 m cover block sits at x in [-1.5, 1.5], z in [-2.5, 2.5].
        let cam = eye_position(body_center_from_feet(Vec3::new(-4.0, 0.0, 0.0)));
        assert!(
            !has_line_of_sight(&query, cam, body_center_from_feet(Vec3::new(4.0, 0.0, 0.0))),
            "central cover block must hide name tag"
        );

        // Inner 1.8 m bunker sits at x in [-8.0, -5.0], z in [-6.5, -4.5].
        let cam_near_quad = eye_position(body_center_from_feet(Vec3::new(-6.5, 0.0, -3.0)));
        assert!(
            !has_line_of_sight(
                &query,
                cam_near_quad,
                body_center_from_feet(Vec3::new(-6.5, 0.0, -8.5))
            ),
            "1.8 m quadrant cover must hide name tag even though the tag floats above 1.8 m"
        );

        // Clear sightline down the west lane.
        assert!(
            has_line_of_sight(
                &query,
                cam,
                body_center_from_feet(Vec3::new(-4.0, 0.0, -5.0))
            ),
            "unobstructed opponent must keep name tag visible"
        );
    }
}
