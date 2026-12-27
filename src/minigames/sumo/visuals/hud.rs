//! Sumo's screen-space HUD: projected name and Sumo Charge bars over every 3D wrestler, the
//! `"RING SHRINKING!"` banner, and the multi-round HUD.

use bevy::picking::Pickable;
use bevy::prelude::*;

use super::{CAMERA_EYE, WRESTLER_TOP_HEIGHT, WrestlerVisual};
use crate::camera::GameplayCamera;
use crate::menu::hud::{HUD_EDGE_MARGIN, HUD_SHADOW};
use crate::minigames::sumo::PHASE;
use crate::minigames::sumo::round::SumoPlatform;
use crate::minigames::sumo::wrestler::{SumoWrestler, SumoWrestlerState};
use crate::players::player_color;

const HUD_MARGIN: f32 = HUD_EDGE_MARGIN;
const ROUND_HUD_FONT_SIZE: f32 = 22.0;
const SCORE_HUD_FONT_SIZE: f32 = 16.0;

const SHRINK_BANNER_SECONDS: f32 = 2.5;
const SHRINK_BANNER_FONT_SIZE: f32 = 32.0;
const SHRINK_BANNER_TOP_MARGIN: f32 = 20.0;
const SHRINK_BANNER_COLOR: Color = Color::srgba(1.0, 0.45, 0.25, 0.95);

const ROUND_NOTE_FONT_SIZE: f32 = 34.0;
const ROUND_NOTE_TOP_MARGIN: f32 = 58.0;
const ROUND_NOTE_COLOR: Color = Color::srgba(1.0, 0.88, 0.35, 0.98);

const TAG_HEIGHT: f32 = WRESTLER_TOP_HEIGHT + 0.34;
const TAG_WIDTH: f32 = 160.0;
const TAG_BACKGROUND: Color = Color::srgba(0.06, 0.07, 0.13, 0.62);
const CHARGE_BAR_WIDTH: f32 = 44.0;
const CHARGE_BAR_HEIGHT: f32 = 4.0;
const CHARGE_BAR_BACK_COLOR: Color = Color::srgba(0.08, 0.09, 0.14, 0.85);
const CHARGE_BAR_READY_COLOR: Color = Color::srgb(1.0, 0.86, 0.32);
const CHARGE_BAR_CHARGING_COLOR: Color = Color::srgb(0.62, 0.66, 0.76);
const CHARGE_BAR_ACTIVE_COLOR: Color = Color::srgb(1.0, 0.52, 0.20);

#[derive(Component)]
struct ShrinkBanner {
    announced: bool,
    timer: Timer,
}

#[derive(Component)]
struct RoundBanner;

#[derive(Component)]
struct RoundHud;

#[derive(Component)]
struct ScoresHud;

#[derive(Component)]
struct WrestlerTag {
    wrestler: Entity,
    charge_fill: Entity,
}

#[derive(Component)]
struct Tagged;

#[derive(Component)]
struct ChargeFill;

/// Local-only HUD plugin added by [`SumoVisualsPlugin`](super::SumoVisualsPlugin).
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), (spawn_shrink_banner, spawn_round_hud));
        app.add_systems(
            Update,
            (attach_wrestler_tags, update_shrink_banner, update_round_hud).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_wrestlers
                .after(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_shrink_banner(mut commands: Commands) {
    commands.spawn((
        ShrinkBanner {
            announced: false,
            timer: Timer::from_seconds(SHRINK_BANNER_SECONDS, TimerMode::Once),
        },
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Pickable::IGNORE,
        Text::new("RING SHRINKING!"),
        TextFont {
            font_size: FontSize::Px(SHRINK_BANNER_FONT_SIZE),
            ..default()
        },
        TextColor(SHRINK_BANNER_COLOR),
        HUD_SHADOW,
        Node {
            position_type: PositionType::Absolute,
            top: px(SHRINK_BANNER_TOP_MARGIN),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
    ));
}

fn spawn_round_hud(mut commands: Commands) {
    commands
        .spawn((
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                top: px(HUD_MARGIN),
                left: px(HUD_MARGIN),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.0),
                ..default()
            },
        ))
        .with_children(|column| {
            column.spawn((
                RoundHud,
                Pickable::IGNORE,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(ROUND_HUD_FONT_SIZE),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));
            column.spawn((
                ScoresHud,
                Pickable::IGNORE,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(SCORE_HUD_FONT_SIZE),
                    ..default()
                },
                TextColor(Color::srgba(0.9, 0.9, 0.95, 0.85)),
            ));
        });

    commands.spawn((
        RoundBanner,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Pickable::IGNORE,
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

type NewWrestlers<'w, 's> =
    Query<'w, 's, (Entity, &'static SumoWrestler), (With<WrestlerVisual>, Without<Tagged>)>;

fn attach_wrestler_tags(wrestlers: NewWrestlers, mut commands: Commands) {
    for (entity, wrestler) in &wrestlers {
        commands.entity(entity).insert(Tagged);
        let charge_fill = commands
            .spawn((
                ChargeFill,
                Pickable::IGNORE,
                Node {
                    width: percent(100.0),
                    height: percent(100.0),
                    border_radius: BorderRadius::all(px(2.0)),
                    ..default()
                },
                BackgroundColor(CHARGE_BAR_READY_COLOR),
            ))
            .id();

        commands
            .spawn((
                WrestlerTag {
                    wrestler: entity,
                    charge_fill,
                },
                DespawnOnExit(PHASE),
                Visibility::Hidden,
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    width: px(TAG_WIDTH),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ))
            .with_children(|tag| {
                tag.spawn((
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(3.0),
                        padding: UiRect::axes(px(7.0), px(3.0)),
                        border_radius: BorderRadius::all(px(6.0)),
                        ..default()
                    },
                    BackgroundColor(TAG_BACKGROUND),
                ))
                .with_children(|pill| {
                    pill.spawn((
                        Pickable::IGNORE,
                        Text::new(wrestler.name.clone()),
                        TextFont {
                            font_size: FontSize::Px(13.0),
                            ..default()
                        },
                        TextColor(player_color(wrestler.color)),
                    ));
                    pill.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: px(CHARGE_BAR_WIDTH),
                            height: px(CHARGE_BAR_HEIGHT),
                            border_radius: BorderRadius::all(px(2.0)),
                            ..default()
                        },
                        BackgroundColor(CHARGE_BAR_BACK_COLOR),
                    ))
                    .add_child(charge_fill);
                });
            });
    }
}

type WrestlerTagParts = (
    Entity,
    &'static WrestlerTag,
    &'static mut Node,
    &'static mut Visibility,
    &'static mut ZIndex,
);
type ChargeFillParts = (&'static mut Node, &'static mut BackgroundColor);
type ChargeFillFilter = (With<ChargeFill>, Without<WrestlerTag>);

fn follow_wrestlers(
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    wrestlers: Query<(&GlobalTransform, &SumoWrestlerState), With<SumoWrestler>>,
    mut tags: Query<WrestlerTagParts>,
    mut fills: Query<ChargeFillParts, ChargeFillFilter>,
    mut commands: Commands,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, camera_transform) = *camera;
    for (entity, tag, mut node, mut visibility, mut z_index) in &mut tags {
        let Ok((wrestler_transform, state)) = wrestlers.get(tag.wrestler) else {
            commands.entity(entity).despawn();
            continue;
        };
        let pos = wrestler_transform.translation();
        let Ok(viewport) = camera.world_to_viewport(camera_transform, pos + Vec3::Y * TAG_HEIGHT)
        else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        node.left = px(viewport.x - TAG_WIDTH * 0.5);
        node.top = px(viewport.y - 34.0);
        visibility.set_if_neq(Visibility::Inherited);
        z_index.set_if_neq(ZIndex(-(CAMERA_EYE.distance(pos) * 10.0) as i32));

        if let Ok((mut fill_node, mut fill_color)) = fills.get_mut(tag.charge_fill) {
            let fraction = if state.is_charging() {
                1.0
            } else {
                state.charge_ready_fraction()
            };
            fill_node.width = percent((fraction * 100.0).clamp(0.0, 100.0));
            let color = if state.is_charging() {
                CHARGE_BAR_ACTIVE_COLOR
            } else if state.charge_cooldown <= 0.0 {
                CHARGE_BAR_READY_COLOR
            } else {
                CHARGE_BAR_CHARGING_COLOR
            };
            fill_color.set_if_neq(BackgroundColor(color));
        }
    }
}

type BannerParts = (&'static mut ShrinkBanner, &'static mut Visibility);

fn update_shrink_banner(
    time: Res<Time>,
    platform: Option<Single<&SumoPlatform>>,
    mut banner: Single<BannerParts>,
) {
    let shrinking = platform.is_some_and(|platform| platform.shrinking);
    if !shrinking {
        banner.0.announced = false;
        banner.1.set_if_neq(Visibility::Hidden);
        return;
    }
    if !banner.0.announced {
        banner.0.announced = true;
        banner.0.timer.reset();
        banner.1.set_if_neq(Visibility::Inherited);
    }
    if !banner.0.timer.is_finished() {
        banner.0.timer.tick(time.delta());
        if banner.0.timer.is_finished() {
            banner.1.set_if_neq(Visibility::Hidden);
        }
    }
}

type RoundBannerParts = (&'static mut Text, &'static mut Visibility);
type RoundHudFilter = (With<RoundHud>, Without<ScoresHud>, Without<RoundBanner>);
type ScoresHudFilter = (With<ScoresHud>, Without<RoundHud>, Without<RoundBanner>);
type RoundBannerFilter = (With<RoundBanner>, Without<RoundHud>, Without<ScoresHud>);

fn update_round_hud(
    platform: Option<Single<&SumoPlatform>>,
    mut round_text: Single<&mut Text, RoundHudFilter>,
    mut scores_text: Single<&mut Text, ScoresHudFilter>,
    mut banner: Single<RoundBannerParts, RoundBannerFilter>,
) {
    let Some(platform) = platform else {
        return;
    };
    let round_label = if platform.total_rounds > 1 {
        format!("Round {} / {}", platform.round, platform.total_rounds)
    } else {
        String::new()
    };
    if round_text.0 != round_label {
        round_text.0 = round_label;
    }

    let scores_label = if platform.total_rounds > 1 {
        platform
            .scores
            .iter()
            .map(|entry| format!("{}: {}", entry.name, entry.wins))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };
    if scores_text.0 != scores_label {
        scores_text.0 = scores_label;
    }

    match &platform.round_note {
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
}
