//! Sumo's screen-space HUD: projected name and Sumo Charge bars over every 3D wrestler, the
//! `"RING SHRINKING!"` banner, the multi-round HUD, names over those beside the ring, and how to
//! throw cushions for one of them.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::cushion_visuals::Sitter;
use super::{CAMERA_EYE, WRESTLER_TOP_HEIGHT, WrestlerVisual};
use crate::PHASE;
use crate::cushions::CushionThrower;
use crate::round::SumoPlatform;
use crate::sumo_input::SumoInput;
use crate::wrestler::{SumoWrestler, SumoWrestlerState};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::controls::{Controls, Verb};
use smocka_shared::minigames::Minigame;
use smocka_shared::players::player_color;
use smocka_shared::ui::hud::{
    HUD_BOTTOM_SAFE, HUD_EDGE_MARGIN, HUD_PANEL_BG, HUD_PANEL_RADIUS, HUD_SHADOW,
};
use smocka_shared::ui::scale::world_to_ui;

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

/// How to throw cushions, shown to a player beside the ring.
#[derive(Component)]
struct ThrowHint;

/// The name over a wrestler, with how soon they can charge again, or over a cushion thrower.
#[derive(Component)]
struct WrestlerTag {
    wrestler: Entity,
    charge_fill: Option<Entity>,
}

#[derive(Component)]
struct Tagged;

#[derive(Component)]
struct ChargeFill;

/// Local-only HUD plugin added by [`SumoVisualsPlugin`](super::SumoVisualsPlugin).
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(PHASE),
            (spawn_shrink_banner, spawn_round_hud, spawn_throw_hint),
        );
        app.add_systems(
            Update,
            (
                attach_wrestler_tags,
                attach_thrower_tags,
                update_shrink_banner,
                update_round_hud,
                show_throw_hint,
            )
                .run_if(in_state(PHASE)),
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
        spawn_tag(
            &mut commands,
            entity,
            &wrestler.name,
            wrestler.color,
            Some(charge_fill),
        );
    }
}

type NewThrowers<'w, 's> =
    Query<'w, 's, (Entity, &'static CushionThrower), (With<Sitter>, Without<Tagged>)>;

/// Put a name over everyone who sits down beside the ring.
fn attach_thrower_tags(throwers: NewThrowers, mut commands: Commands) {
    for (entity, thrower) in &throwers {
        spawn_tag(&mut commands, entity, &thrower.name, thrower.color, None);
    }
}

/// Put `name` over `wrestler`, and under it the bar with `charge_fill` in it, if any.
fn spawn_tag(
    commands: &mut Commands,
    wrestler: Entity,
    name: &str,
    color: u8,
    charge_fill: Option<Entity>,
) {
    commands.entity(wrestler).insert(Tagged);
    commands
        .spawn((
            WrestlerTag {
                wrestler,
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
                    Text::new(name),
                    TextFont {
                        font_size: FontSize::Px(13.0),
                        ..default()
                    },
                    TextColor(player_color(color)),
                ));
                if let Some(charge_fill) = charge_fill {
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
                }
            });
        });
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
    ui_scale: Res<UiScale>,
    wrestlers: Query<(&GlobalTransform, Option<&SumoWrestlerState>)>,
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
        let head = pos + Vec3::Y * TAG_HEIGHT;
        let Some(at) = world_to_ui(camera, camera_transform, &ui_scale, head) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        node.left = px(at.x - TAG_WIDTH * 0.5);
        node.top = px(at.y - 34.0);
        visibility.set_if_neq(Visibility::Inherited);
        z_index.set_if_neq(ZIndex(-(CAMERA_EYE.distance(pos) * 10.0) as i32));

        if let (Some(state), Some(fill)) = (state, tag.charge_fill)
            && let Ok((mut fill_node, mut fill_color)) = fills.get_mut(fill)
        {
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

fn spawn_throw_hint(mut commands: Commands) {
    commands.spawn((
        ThrowHint,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Pickable::IGNORE,
        Text::default(),
        TextLayout::no_wrap(),
        TextFont::from_font_size(18.0),
        TextColor(Color::srgb(0.88, 0.90, 1.0)),
        Node {
            position_type: PositionType::Absolute,
            // In the corner over "Esc: menu", clear of the ring.
            left: px(HUD_MARGIN),
            bottom: px(HUD_BOTTOM_SAFE),
            padding: UiRect::axes(px(14), px(8)),
            border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
            ..default()
        },
        BackgroundColor(HUD_PANEL_BG),
    ));
}

/// Tell this player how to throw cushions for as long as they sit beside the ring.
fn show_throw_hint(
    controls: Res<Controls>,
    own: Query<(), (With<CushionThrower>, With<InputMarker<SumoInput>>)>,
    hint: Single<(&mut Text, &mut Visibility), With<ThrowHint>>,
) {
    let (mut text, mut visibility) = hint.into_inner();
    if own.is_empty() {
        visibility.set_if_neq(Visibility::Hidden);
    } else if *visibility == Visibility::Hidden || controls.is_changed() {
        text.0 = throw_hint(&controls);
        *visibility = Visibility::Inherited;
    }
}

/// How to aim and throw a cushion, with the first control bound to each.
fn throw_hint(controls: &Controls) -> String {
    controls.hint(
        Minigame::Sumo,
        "You're out, but you have cushions!",
        &[
            (&[Verb::Up, Verb::Left, Verb::Down, Verb::Right], "aim"),
            (&[Verb::Dash], "throw"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::throw_hint;
    use smocka_shared::controls::Controls;
    use smocka_shared::minigames::Minigame;

    #[test]
    fn the_hint_beside_the_ring_names_the_bound_controls() {
        crate::register();
        let controls = Controls::defaults_for([Minigame::Sumo]);
        let hint = throw_hint(&controls);
        assert_eq!(
            hint.lines().last(),
            Some("W / A / S / D: aim    Space: throw")
        );
    }
}
