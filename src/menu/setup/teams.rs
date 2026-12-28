//! Shootout and 3D Shooter team pickers and Medieval Melee loadout + team pickers on the setup
//! screen.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Button;
use lightyear::prelude::*;

use super::SETUP_THUMBNAIL_WIDTH;
use super::melee_preview::spawn_melee_preview_panel;
use super::paddles::SHAPE_CARD_WIDTH;
use crate::menu::MenuButton;
use crate::menu::lobby::Thumbnail;
use crate::menu::widgets::{BUTTON_COLOR, HINT_COLOR, ROW_FONT_SIZE, label, text_slot_width};
use crate::minigames::Minigame;
use crate::minigames::melee::MODE_SETTING as MELEE_MODE_SETTING;
use crate::minigames::melee::loadout::{Loadout, MeleeMode, PlayerMeleeLoadout, PlayerMeleeTeam};
use crate::minigames::settings::PublishedSettings;
use crate::minigames::shooter3d::MODE_SETTING as SHOOTER3D_MODE_SETTING;
use crate::minigames::shooter3d::team::{PlayerShooter3dTeam, Shooter3dMode};
use crate::minigames::shootout::MODE_SETTING;
use crate::minigames::shootout::team::{PlayerShootoutTeam, ShootoutMode};
use crate::minigames::teams::{Team, TeamPick};
use crate::players::{Player, local_peer_id};
use crate::session::SessionPhase;

const TEAM_CARD_HEIGHT: f32 = 54.0;
const TEAM_SWATCH_SIZE: f32 = 24.0;

/// Wrapper holding a team minigame's thumbnail on the setup screen (shown in free-for-all mode).
#[derive(Component, Debug)]
pub(super) struct TeamThumbnailSlot;

/// Wrapper holding Shootout's or 3D Shooter's team picker on the setup screen (shown in team mode).
#[derive(Component, Debug)]
pub(super) struct TeamPicker;

/// A clickable card picking a [`TeamPick`] on Shootout's or 3D Shooter's setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct TeamPickCard(pub TeamPick);

/// A clickable card picking a [`Loadout`] on Medieval Melee's setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct MeleeLoadoutCard(pub Loadout);

/// Active pill badge inside a [`MeleeLoadoutCard`], shown only on the currently picked loadout.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct MeleeLoadoutBadge(pub Loadout);

const LOADOUT_SELECTED_BORDER: Color = Color::srgb(1.0, 0.84, 0.36);
const LOADOUT_IDLE_BORDER: Color = Color::srgba(1.0, 1.0, 1.0, 0.14);
const LOADOUT_BADGE_BG: Color = Color::srgb(0.88, 0.68, 0.22);
const LOADOUT_BADGE_TEXT: Color = Color::srgb(0.08, 0.07, 0.06);

/// Wrapper holding Medieval Melee's team picker (shown when `Mode == Teams`).
#[derive(Component, Debug)]
pub(super) struct MeleeTeamPicker;

/// A clickable card picking a [`TeamPick`] on Medieval Melee's setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct MeleeTeamPickCard(pub TeamPick);

/// Whether `game` has a team mode where players pick a [`TeamPick`] on the setup screen.
pub fn has_team_pick(game: Minigame) -> bool {
    matches!(game, Minigame::Shootout | Minigame::Shooter3d)
}

/// Whether `game` lets every player pick a Medieval Melee [`Loadout`] on the setup screen.
pub fn has_melee_loadout_pick(game: Minigame) -> bool {
    matches!(game, Minigame::Melee)
}

/// Whether `game`'s team mode is currently selected in `settings`.
pub(super) fn team_picker_enabled(game: Minigame, settings: Option<&PublishedSettings>) -> bool {
    settings.is_some_and(|settings| match game {
        Minigame::Shootout => {
            ShootoutMode::from_setting(settings.get(MODE_SETTING)) == ShootoutMode::Teams
        }
        Minigame::Shooter3d => {
            Shooter3dMode::from_setting(settings.get(SHOOTER3D_MODE_SETTING))
                == Shooter3dMode::Teams
        }
        _ => false,
    })
}

/// Whether Medieval Melee's team mode is currently selected in `settings`.
pub(super) fn melee_teams_enabled(settings: Option<&PublishedSettings>) -> bool {
    settings.is_some_and(|settings| {
        MeleeMode::from_setting(settings.get(MELEE_MODE_SETTING)) == MeleeMode::Teams
    })
}

/// Width reserved for the Shootout team pick at the end of a setup player row so picking between
/// `"Auto"`, `"Blue"` and `"Red"` never shifts the screen's columns.
pub(super) fn team_pick_slot_width() -> f32 {
    let max_chars = TeamPick::ALL
        .iter()
        .map(|pick| pick.name().chars().count())
        .max()
        .unwrap_or(0);
    text_slot_width(max_chars, ROW_FONT_SIZE)
}

/// Spawn Shootout's or 3D Shooter's thumbnail slot and team picker into the setup screen's
/// right column.
pub(super) fn spawn_team_picker(
    right: Entity,
    game: Minigame,
    thumbnail_path: &'static str,
    image: &impl Fn(&'static str) -> Handle<Image>,
    commands: &mut Commands,
) {
    let thumb_slot = commands
        .spawn((
            TeamThumbnailSlot,
            Node::default(),
            children![(
                Thumbnail {
                    game,
                    shown: thumbnail_path,
                },
                ImageNode::new(image(thumbnail_path)),
                Node {
                    width: px(SETUP_THUMBNAIL_WIDTH),
                    height: px(SETUP_THUMBNAIL_WIDTH * 9.0 / 16.0),
                    border_radius: BorderRadius::all(px(8)),
                    ..default()
                },
            )],
        ))
        .id();
    let team_picker = commands
        .spawn((
            TeamPicker,
            Node {
                display: Display::None,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: px(10),
                width: px(SETUP_THUMBNAIL_WIDTH),
                ..default()
            },
            children![label("Your team", 20.0, HINT_COLOR)],
        ))
        .id();
    for pick in TeamPick::ALL {
        let button = match game {
            Minigame::Shooter3d => MenuButton::PickShooter3dTeam(pick),
            _ => MenuButton::PickShootoutTeam(pick),
        };
        let card = spawn_team_card_with(TeamPickCard(pick), button, pick, commands);
        commands.entity(team_picker).add_child(card);
    }
    commands
        .entity(right)
        .add_children(&[thumb_slot, team_picker]);
}

/// Spawn Medieval Melee's live 3D loadout showcase, starting loadout cards, and team picker into
/// the setup screen's right column.
pub(super) fn spawn_melee_pickers(right: Entity, commands: &mut Commands) {
    spawn_melee_preview_panel(right, commands);
    commands
        .entity(right)
        .with_child(label("Choose loadout", 18.0, HINT_COLOR));
    let grid = commands
        .spawn(Node {
            display: Display::Grid,
            grid_template_columns: RepeatedGridTrack::px(2, SHAPE_CARD_WIDTH),
            column_gap: px(12),
            row_gap: px(12),
            ..default()
        })
        .id();
    for loadout in Loadout::ALL {
        let card = commands
            .spawn((
                MeleeLoadoutCard(loadout),
                MenuButton::PickMeleeLoadout(loadout),
                Button,
                Hovered::default(),
                TabIndex(0),
                Node {
                    width: px(SHAPE_CARD_WIDTH),
                    height: px(68),
                    padding: UiRect::horizontal(px(14)),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::Center,
                    row_gap: px(4),
                    border: px(2).all(),
                    border_radius: BorderRadius::all(px(8)),
                    ..default()
                },
                BackgroundColor(BUTTON_COLOR),
                BorderColor::all(LOADOUT_IDLE_BORDER),
                children![
                    (
                        Node {
                            width: percent(100),
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            column_gap: px(6),
                            ..default()
                        },
                        children![
                            label(loadout.name(), 20.0, Color::WHITE),
                            (
                                MeleeLoadoutBadge(loadout),
                                Visibility::Hidden,
                                Node {
                                    padding: UiRect::axes(px(6), px(2)),
                                    border_radius: BorderRadius::all(px(4)),
                                    ..default()
                                },
                                BackgroundColor(LOADOUT_BADGE_BG),
                                children![label("ACTIVE", 10.0, LOADOUT_BADGE_TEXT)],
                            ),
                        ],
                    ),
                    label(loadout.summary(), 13.0, HINT_COLOR),
                ],
            ))
            .id();
        commands.entity(grid).add_child(card);
    }
    commands.entity(right).add_child(grid);

    let team_picker = commands
        .spawn((
            MeleeTeamPicker,
            Node {
                display: Display::None,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: px(8),
                margin: UiRect::top(px(4)),
                width: px(SHAPE_CARD_WIDTH * 2.0 + 12.0),
                ..default()
            },
            children![label("Your team", 18.0, HINT_COLOR)],
        ))
        .id();
    let team_row = commands
        .spawn(Node {
            display: Display::Flex,
            column_gap: px(10),
            width: percent(100),
            ..default()
        })
        .id();
    for pick in TeamPick::ALL {
        let card = spawn_compact_team_card(
            MeleeTeamPickCard(pick),
            MenuButton::PickMeleeTeam(pick),
            pick,
            commands,
        );
        commands.entity(team_row).add_child(card);
    }
    commands.entity(team_picker).add_child(team_row);
    commands.entity(right).add_child(team_picker);
}

fn spawn_compact_team_card(
    marker: impl Bundle,
    button: MenuButton,
    pick: TeamPick,
    commands: &mut Commands,
) -> Entity {
    let card = commands
        .spawn((
            marker,
            button,
            Button,
            Hovered::default(),
            InteractionDisabled,
            Node {
                flex_grow: 1.0,
                height: px(46),
                column_gap: px(10),
                padding: UiRect::horizontal(px(12)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: px(2).all(),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(BUTTON_COLOR),
            BorderColor::all(Color::NONE),
        ))
        .id();
    match pick.team() {
        Some(team) => {
            commands.entity(card).with_child((
                Node {
                    width: px(18),
                    height: px(18),
                    border_radius: BorderRadius::all(px(4)),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(team.color()),
            ));
        }
        None => {
            commands.entity(card).with_child((
                Node {
                    width: px(18),
                    height: px(18),
                    border_radius: BorderRadius::all(px(4)),
                    overflow: Overflow::clip(),
                    flex_shrink: 0.0,
                    ..default()
                },
                children![
                    (
                        Node {
                            width: px(9),
                            height: px(18),
                            ..default()
                        },
                        BackgroundColor(Team::Blue.color()),
                    ),
                    (
                        Node {
                            width: px(9),
                            height: px(18),
                            ..default()
                        },
                        BackgroundColor(Team::Red.color()),
                    ),
                ],
            ));
        }
    }
    commands
        .entity(card)
        .with_child(label(pick.name(), 17.0, Color::WHITE));
    card
}

fn spawn_team_card_with(
    marker: impl Bundle,
    button: MenuButton,
    pick: TeamPick,
    commands: &mut Commands,
) -> Entity {
    let card = commands
        .spawn((
            marker,
            button,
            Button,
            Hovered::default(),
            InteractionDisabled,
            Node {
                width: px(SETUP_THUMBNAIL_WIDTH),
                height: px(TEAM_CARD_HEIGHT),
                column_gap: px(14),
                padding: UiRect::horizontal(px(14)),
                align_items: AlignItems::Center,
                border: px(2).all(),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(BUTTON_COLOR),
            BorderColor::all(Color::NONE),
        ))
        .id();
    match pick.team() {
        Some(team) => {
            commands.entity(card).with_child((
                Node {
                    width: px(TEAM_SWATCH_SIZE),
                    height: px(TEAM_SWATCH_SIZE),
                    border_radius: BorderRadius::all(px(4)),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(team.color()),
            ));
        }
        None => {
            commands.entity(card).with_child((
                Node {
                    width: px(TEAM_SWATCH_SIZE),
                    height: px(TEAM_SWATCH_SIZE),
                    border_radius: BorderRadius::all(px(4)),
                    overflow: Overflow::clip(),
                    flex_shrink: 0.0,
                    ..default()
                },
                children![
                    (
                        Node {
                            width: px(TEAM_SWATCH_SIZE / 2.0),
                            height: px(TEAM_SWATCH_SIZE),
                            ..default()
                        },
                        BackgroundColor(Team::Blue.color()),
                    ),
                    (
                        Node {
                            width: px(TEAM_SWATCH_SIZE / 2.0),
                            height: px(TEAM_SWATCH_SIZE),
                            ..default()
                        },
                        BackgroundColor(Team::Red.color()),
                    ),
                ],
            ));
        }
    }
    commands.entity(card).with_child((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(2),
            ..default()
        },
        children![
            label(pick.name(), 20.0, Color::WHITE),
            label(pick.summary(), 13.0, HINT_COLOR),
        ],
    ));
    card
}

fn set_card_enabled(
    entity: Entity,
    enabled: bool,
    has_tab: bool,
    disabled: bool,
    focus: Option<&mut InputFocus>,
    commands: &mut Commands,
) {
    if enabled {
        if !has_tab {
            commands.entity(entity).insert(TabIndex(0));
        }
        if disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    } else {
        if has_tab {
            commands.entity(entity).remove::<TabIndex>();
        }
        if !disabled {
            commands.entity(entity).insert(InteractionDisabled);
        }
        if let Some(focus) = focus
            && focus.get() == Some(entity)
        {
            focus.clear();
        }
    }
}

type TeamCardRow<'a, C> = (
    Entity,
    &'a C,
    &'a mut BorderColor,
    Has<TabIndex>,
    Has<InteractionDisabled>,
);

#[derive(SystemParam)]
pub(super) struct TeamCardFocus<'w, 's> {
    focus: Option<ResMut<'w, InputFocus>>,
    commands: Commands<'w, 's>,
}

/// Show Shootout's or 3D Shooter's team picker instead of its thumbnail when team mode is
/// selected, and highlight this player's current [`TeamPick`].
#[allow(clippy::too_many_arguments)]
pub(super) fn update_team_cards(
    phase: Res<State<SessionPhase>>,
    settings: Option<Single<&PublishedSettings>>,
    players: Query<(
        &Player,
        Option<&PlayerShootoutTeam>,
        Option<&PlayerShooter3dTeam>,
    )>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut thumbnails: Query<&mut Node, (With<TeamThumbnailSlot>, Without<TeamPicker>)>,
    mut pickers: Query<&mut Node, (With<TeamPicker>, Without<TeamThumbnailSlot>)>,
    mut cards: Query<TeamCardRow<TeamPickCard>>,
    mut card_focus: TeamCardFocus,
) {
    let SessionPhase::Setup(game) = *phase.get() else {
        return;
    };
    if !has_team_pick(game) {
        return;
    }
    let teams_on = team_picker_enabled(game, settings.as_deref().copied());
    let thumb_display = if teams_on {
        Display::None
    } else {
        Display::Flex
    };
    let picker_display = if teams_on {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut thumbnails {
        if node.display != thumb_display {
            node.display = thumb_display;
        }
    }
    for mut node in &mut pickers {
        if node.display != picker_display {
            node.display = picker_display;
        }
    }

    let you = local_peer_id(&clients);
    let picked = you
        .and_then(|you| players.iter().find(|(player, ..)| player.id == you))
        .and_then(|(_, shootout, shooter3d)| match game {
            Minigame::Shooter3d => shooter3d.map(|team| team.0),
            _ => shootout.map(|team| team.0),
        })
        .unwrap_or_default();
    for (entity, TeamPickCard(choice), mut border, has_tab, disabled) in &mut cards {
        set_card_enabled(
            entity,
            teams_on,
            has_tab,
            disabled,
            card_focus.focus.as_deref_mut(),
            &mut card_focus.commands,
        );
        let outline = if *choice == picked {
            Color::WHITE
        } else {
            Color::NONE
        };
        border.set_if_neq(BorderColor::all(outline));
    }
}

/// Highlight the local player's picked Medieval Melee loadout and toggle its team picker when
/// `Mode == Teams`.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_melee_setup_cards(
    settings: Option<Single<&PublishedSettings>>,
    players: Query<(
        &Player,
        Option<&PlayerMeleeLoadout>,
        Option<&PlayerMeleeTeam>,
    )>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut pickers: Query<&mut Node, With<MeleeTeamPicker>>,
    mut loadout_cards: Query<(&MeleeLoadoutCard, &mut BorderColor), Without<MeleeTeamPickCard>>,
    mut loadout_badges: Query<(&MeleeLoadoutBadge, &mut Visibility)>,
    mut team_cards: Query<TeamCardRow<MeleeTeamPickCard>, Without<MeleeLoadoutCard>>,
    mut card_focus: TeamCardFocus,
) {
    let teams_on = melee_teams_enabled(settings.as_deref().copied());
    let display = if teams_on {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut pickers {
        if node.display != display {
            node.display = display;
        }
    }

    let you = local_peer_id(&clients);
    let me = you.and_then(|you| players.iter().find(|(p, ..)| p.id == you));
    let picked_loadout = me.and_then(|(_, l, _)| l.map(|l| l.0)).unwrap_or_default();
    let picked_team = me.and_then(|(_, _, t)| t.map(|t| t.0)).unwrap_or_default();

    for (MeleeLoadoutCard(choice), mut border) in &mut loadout_cards {
        let outline = if *choice == picked_loadout {
            LOADOUT_SELECTED_BORDER
        } else {
            LOADOUT_IDLE_BORDER
        };
        border.set_if_neq(BorderColor::all(outline));
    }
    for (MeleeLoadoutBadge(choice), mut vis) in &mut loadout_badges {
        let target = if *choice == picked_loadout {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *vis != target {
            *vis = target;
        }
    }
    for (entity, MeleeTeamPickCard(choice), mut border, has_tab, disabled) in &mut team_cards {
        set_card_enabled(
            entity,
            teams_on,
            has_tab,
            disabled,
            card_focus.focus.as_deref_mut(),
            &mut card_focus.commands,
        );
        let outline = if *choice == picked_team {
            Color::WHITE
        } else {
            Color::NONE
        };
        border.set_if_neq(BorderColor::all(outline));
    }
}
