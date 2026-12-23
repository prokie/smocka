//! The pre-game setup screen shown after the host picks a minigame in the lobby and before they
//! click "Start game".
//!
//! Every minigame gets this screen: the host can tweak its settings here (with joiners seeing the
//! live values), everyone sees who is in the session, for Pong and Pong Royale every player picks
//! their [`PaddleShape`] and [`PaddleSkin`], and for Shootout in team mode every player picks their
//! [`TeamPick`].

use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Button;
use lightyear::prelude::*;

use super::MenuButton;
use super::lobby::{Thumbnail, picker, player_label, setting_name_width, show_pick};
use super::widgets::{
    BUTTON_COLOR, HINT_COLOR, ROW_FONT_SIZE, ShownRows, label, menu_button, player_row,
    player_row_ending, player_row_ending_colored, screen, show_rows_with, status_line,
    text_slot_width, wide_menu_button,
};
use crate::minigames::Minigame;
use crate::minigames::melee::MODE_SETTING as MELEE_MODE_SETTING;
use crate::minigames::melee::loadout::{Loadout, MeleeMode, PlayerMeleeLoadout, PlayerMeleeTeam};
use crate::minigames::paddle_skin::{PaddleSkin, PlayerPaddleSkin};
use crate::minigames::pong_paddle::{
    PADDLE_SPRITE_HEIGHT, PADDLE_SPRITE_WIDTH, PaddleShape, PlayerPaddleShape,
};
use crate::minigames::settings::{PublishedSettings, SettingId};
use crate::minigames::shootout::MODE_SETTING;
use crate::minigames::shootout::team::{
    PlayerShootoutTeam, ShootoutMode, Team, TeamPick, all_picked_same_team,
};
use crate::network::Hosting;
use crate::players::{Player, local_peer_id, player_color};
use crate::session::SessionPhase;

/// Pre-game setup screen shown before starting a minigame from the lobby.
pub(super) struct SetupMenuPlugin;

impl Plugin for SetupMenuPlugin {
    fn build(&self, app: &mut App) {
        for game in Minigame::ALL {
            app.add_systems(OnEnter(SessionPhase::Setup(game)), spawn_setup_screen);
        }
        app.add_systems(
            Update,
            (
                update_setup_settings,
                update_setup_players,
                update_paddle_cards,
                update_shootout_team_cards,
                update_melee_setup_cards,
                update_setup_hint,
                super::lobby::update_thumbnails,
            )
                .run_if(in_setup),
        );
    }
}

/// Width and height of one paddle shape or skin choice card, in pixels.
const SHAPE_CARD_WIDTH: f32 = 216.0;
const SHAPE_CARD_HEIGHT: f32 = 96.0;
const SHAPE_PREVIEW_SCALE: f32 = 1.3;
const SETUP_THUMBNAIL_WIDTH: f32 = 320.0;
const TEAM_CARD_HEIGHT: f32 = 54.0;
const TEAM_SWATCH_SIZE: f32 = 24.0;

/// Shows the value of one minigame setting on the setup screen.
#[derive(Component, Debug)]
pub(super) struct SetupSettingValue(pub SettingId);

/// The list of players on the setup screen, rebuilt when anyone joins, leaves, or changes pick.
#[derive(Component)]
pub(super) struct SetupPlayerList;

/// A clickable card picking a [`PaddleShape`] on the setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddleShapeCard(pub PaddleShape);

/// A clickable card picking a [`PaddleSkin`] on the setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddleSkinCard(pub PaddleSkin);

/// A paddle drawn on a [`PaddleShapeCard`] or [`PaddleSkinCard`] in this player's colour: the
/// [colour layer](PaddleSkin::color_layer) on this node, and the skin's art, if any, on a
/// [`PaddlePreviewArt`] child in front of it. A `None` shape or skin follows this player's pick,
/// so shape cards show the picked skin and skin cards the picked shape.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddlePreview {
    shape: Option<PaddleShape>,
    skin: Option<PaddleSkin>,
    /// The shape and skin the images show now; `None` until [`update_paddle_cards`] loads them.
    shown: Option<(PaddleShape, PaddleSkin)>,
}

/// The skin art layer of a [`PaddlePreview`]. Hidden for skins without art.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddlePreviewArt;

/// Wrapper holding Shootout's thumbnail on the setup screen (shown in free-for-all mode).
#[derive(Component, Debug)]
pub(super) struct ShootoutThumbnailSlot;

/// Wrapper holding Shootout's team picker on the setup screen (shown in team mode).
#[derive(Component, Debug)]
pub(super) struct ShootoutTeamPicker;

/// A clickable card picking a [`TeamPick`] on Shootout's setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct TeamPickCard(pub TeamPick);

/// A clickable card picking a [`Loadout`] on Medieval Melee's setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct MeleeLoadoutCard(pub Loadout);

/// Wrapper holding Medieval Melee's team picker (shown when `Mode == Teams`).
#[derive(Component, Debug)]
pub(super) struct MeleeTeamPicker;

/// A clickable card picking a [`TeamPick`] on Medieval Melee's setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct MeleeTeamPickCard(pub TeamPick);

/// Status line below the setup screen's action buttons.
#[derive(Component)]
pub(super) struct SetupHint;

/// Run condition: true while the session is on any minigame's [`SessionPhase::Setup`] screen.
pub(super) fn in_setup(phase: Option<Res<State<SessionPhase>>>) -> bool {
    phase.is_some_and(|phase| matches!(*phase.get(), SessionPhase::Setup(_)))
}

/// Whether `game` lets every player pick a [`PaddleShape`] on the setup screen.
pub fn has_paddle_pick(game: Minigame) -> bool {
    matches!(game, Minigame::TwoPlayerPong | Minigame::PongRoyale)
}

/// Whether `game` has a team mode where players pick a [`TeamPick`] on the setup screen.
pub fn has_team_pick(game: Minigame) -> bool {
    matches!(game, Minigame::Shootout)
}

/// Whether `game` lets every player pick a Medieval Melee [`Loadout`] on the setup screen.
pub fn has_melee_loadout_pick(game: Minigame) -> bool {
    matches!(game, Minigame::Melee)
}

/// Whether Shootout's team mode is currently selected in `settings`.
fn shootout_teams_enabled(settings: Option<&PublishedSettings>) -> bool {
    settings.is_some_and(|settings| {
        ShootoutMode::from_setting(settings.get(MODE_SETTING)) == ShootoutMode::Teams
    })
}

/// Whether Medieval Melee's team mode is currently selected in `settings`.
fn melee_teams_enabled(settings: Option<&PublishedSettings>) -> bool {
    settings.is_some_and(|settings| {
        MeleeMode::from_setting(settings.get(MELEE_MODE_SETTING)) == MeleeMode::Teams
    })
}

/// One player's row on the setup screen: their name (marking host and you) plus their paddle
/// shape for games that use one.
pub fn setup_player_row(
    game: Minigame,
    player: &Player,
    you: Option<PeerId>,
    shape: Option<PaddleShape>,
) -> (String, Option<&'static str>) {
    let base = player_label(player, you);
    if has_paddle_pick(game) {
        (base, Some(shape.unwrap_or_default().name()))
    } else {
        (base, None)
    }
}

/// Width reserved for the paddle shape name at the end of a setup player row so picking between
/// `"Classic"`, `"Bumper"`, `"Wedge"` and `"Split"` never shifts the screen's columns.
fn paddle_shape_slot_width() -> f32 {
    let max_chars = PaddleShape::ALL
        .iter()
        .map(|shape| shape.name().chars().count())
        .max()
        .unwrap_or(0);
    text_slot_width(max_chars, ROW_FONT_SIZE)
}

/// Width reserved for the Shootout team pick at the end of a setup player row so picking between
/// `"Auto"`, `"Blue"` and `"Red"` never shifts the screen's columns.
fn team_pick_slot_width() -> f32 {
    let max_chars = TeamPick::ALL
        .iter()
        .map(|pick| pick.name().chars().count())
        .max()
        .unwrap_or(0);
    text_slot_width(max_chars, ROW_FONT_SIZE)
}

/// Trailing tag on one row in [`SetupPlayerList`].
#[derive(PartialEq, Eq)]
enum SetupRowEnding {
    PaddleShape(&'static str),
    ShootoutTeam(TeamPick),
    MeleeLoadout {
        loadout: &'static str,
        team: Option<TeamPick>,
    },
}

/// One entry rendered in [`SetupPlayerList`].
#[derive(PartialEq, Eq)]
pub(super) struct SetupRow {
    base: String,
    ending: Option<SetupRowEnding>,
    color: u8,
}

/// The hint under the setup screen's controls.
pub fn setup_hint(hosting: bool, startable: bool) -> &'static str {
    match (hosting, startable) {
        (true, true) => "",
        (true, false) => "Waiting for at least one more player.",
        (false, _) => "Waiting for the host to start.",
    }
}

/// Spawn the pre-game setup screen for whichever minigame is in [`SessionPhase::Setup`].
pub(super) fn spawn_setup_screen(
    phase: Res<State<SessionPhase>>,
    hosting: Hosting,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let SessionPhase::Setup(game) = *phase.get() else {
        return;
    };
    spawn_setup_screen_for(
        game,
        hosting.is_hosting(),
        &|path| assets.load(path),
        &mut commands,
    );
}

fn spawn_setup_screen_for(
    game: Minigame,
    is_hosting: bool,
    image: &impl Fn(&'static str) -> Handle<Image>,
    commands: &mut Commands,
) {
    let info = game.info();

    let root = commands
        .spawn((
            screen(SessionPhase::Setup(game)),
            children![label(info.name, 48.0, Color::WHITE)],
        ))
        .id();

    let columns = commands
        .spawn(Node {
            column_gap: px(48),
            align_items: AlignItems::FlexStart,
            ..default()
        })
        .id();
    commands.entity(root).add_child(columns);

    // Left column: minigame settings (editable on the host, live read-only on joiners) + players.
    let left = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexStart,
            row_gap: px(12),
            ..default()
        })
        .id();
    if !info.settings.is_empty() {
        commands
            .entity(left)
            .with_child(label("Settings", 20.0, HINT_COLOR));
        let name_width = setting_name_width(game);
        for id in SettingId::all_of(game) {
            let setting = id.setting();
            let change = is_hosting.then_some(move |by| MenuButton::ChangeSetting(id, by));
            let row = picker(
                setting.name,
                Some(name_width),
                SetupSettingValue(id),
                setting.step_labels(),
                setting.max_label_chars(),
                change,
                commands,
            );
            commands.entity(left).add_child(row);
        }
    }
    commands.entity(left).with_children(|column| {
        column.spawn((
            label("Players", 20.0, HINT_COLOR),
            Node {
                margin: UiRect::top(px(8)),
                ..default()
            },
        ));
        column.spawn((
            SetupPlayerList,
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(6),
                ..default()
            },
        ));
    });

    // Right column: per-player paddle shape picker for Pong / Pong Royale, team picker (when in
    // Teams mode) or live preview for Shootout, and a live preview for other games.
    let right = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexStart,
            row_gap: px(12),
            ..default()
        })
        .id();
    if has_paddle_pick(game) {
        commands
            .entity(right)
            .with_child(label("Your paddle", 20.0, HINT_COLOR));
        let grid = commands.spawn(paddle_card_grid()).id();
        for shape in PaddleShape::ALL {
            let card = spawn_paddle_card(
                (PaddleShapeCard(shape), MenuButton::PickPaddleShape(shape)),
                paddle_preview(Some(shape), None, image(shape.image())),
                (shape.name(), shape.summary()),
                commands,
            );
            commands.entity(grid).add_child(card);
        }
        commands.entity(right).add_child(grid);
        commands
            .entity(right)
            .with_child(label("Style", 20.0, HINT_COLOR));
        let skins = commands.spawn(paddle_card_grid()).id();
        for skin in PaddleSkin::ALL {
            let card = spawn_paddle_card(
                (PaddleSkinCard(skin), MenuButton::PickPaddleSkin(skin)),
                // update_paddle_cards swaps in this player's shape.
                paddle_preview(None, Some(skin), image(PaddleShape::default().image())),
                (skin.name(), skin.summary()),
                commands,
            );
            commands.entity(skins).add_child(card);
        }
        commands.entity(right).add_child(skins);
    } else if has_team_pick(game) {
        let thumb_slot = commands
            .spawn((
                ShootoutThumbnailSlot,
                Node::default(),
                children![(
                    Thumbnail {
                        game,
                        shown: info.thumbnail,
                    },
                    ImageNode::new(image(info.thumbnail)),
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
                ShootoutTeamPicker,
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
            let card = spawn_team_card(pick, commands);
            commands.entity(team_picker).add_child(card);
        }
        commands
            .entity(right)
            .add_children(&[thumb_slot, team_picker]);
    } else if has_melee_loadout_pick(game) {
        commands
            .entity(right)
            .with_child(label("Your loadout", 20.0, HINT_COLOR));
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
                        height: px(76),
                        padding: UiRect::horizontal(px(14)),
                        flex_direction: FlexDirection::Column,
                        justify_content: JustifyContent::Center,
                        row_gap: px(4),
                        border: px(2).all(),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(BUTTON_COLOR),
                    BorderColor::all(Color::NONE),
                    children![
                        label(loadout.name(), 20.0, Color::WHITE),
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
                    row_gap: px(10),
                    margin: UiRect::top(px(8)),
                    width: px(SETUP_THUMBNAIL_WIDTH),
                    ..default()
                },
                children![label("Your team", 20.0, HINT_COLOR)],
            ))
            .id();
        for pick in TeamPick::ALL {
            let card = spawn_team_card_with(
                MeleeTeamPickCard(pick),
                MenuButton::PickMeleeTeam(pick),
                pick,
                commands,
            );
            commands.entity(team_picker).add_child(card);
        }
        commands.entity(right).add_child(team_picker);
    } else {
        commands.entity(right).with_child((
            Thumbnail {
                game,
                shown: info.thumbnail,
            },
            ImageNode::new(image(info.thumbnail)),
            Node {
                width: px(SETUP_THUMBNAIL_WIDTH),
                height: px(SETUP_THUMBNAIL_WIDTH * 9.0 / 16.0),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
        ));
    }

    commands.entity(columns).add_children(&[left, right]);

    // Bottom bar: Start + Back for the host, status line for everyone.
    if is_hosting {
        commands.entity(root).with_child((
            Node {
                column_gap: px(16),
                margin: UiRect::top(px(12)),
                ..default()
            },
            children![
                menu_button(MenuButton::ReturnToLobby, "Back"),
                (
                    wide_menu_button(MenuButton::Start(game), "Start game"),
                    AutoFocus,
                ),
            ],
        ));
    }
    commands
        .entity(root)
        .with_child((SetupHint, status_line("", HINT_COLOR)));
}

/// Two columns of paddle cards.
fn paddle_card_grid() -> Node {
    Node {
        display: Display::Grid,
        grid_template_columns: RepeatedGridTrack::px(2, SHAPE_CARD_WIDTH),
        column_gap: px(12),
        row_gap: px(12),
        ..default()
    }
}

/// A paddle drawn on a setup screen card (see [`PaddlePreview`]), starting out as `image` until
/// [`update_paddle_cards`] loads the right layers.
fn paddle_preview(
    shape: Option<PaddleShape>,
    skin: Option<PaddleSkin>,
    image: Handle<Image>,
) -> impl Bundle {
    (
        PaddlePreview {
            shape,
            skin,
            shown: None,
        },
        ImageNode::new(image),
        Node {
            width: px(PADDLE_SPRITE_WIDTH * SHAPE_PREVIEW_SCALE),
            height: px(PADDLE_SPRITE_HEIGHT * SHAPE_PREVIEW_SCALE),
            flex_shrink: 0.0,
            ..default()
        },
        children![(
            PaddlePreviewArt,
            ImageNode::default(),
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
        )],
    )
}

/// A clickable card with a paddle `preview`, a name and a one-line summary. `card` holds the
/// card's marker and the [`MenuButton`] it presses.
fn spawn_paddle_card(
    card: impl Bundle,
    preview: impl Bundle,
    (name, summary): (&'static str, &'static str),
    commands: &mut Commands,
) -> Entity {
    commands
        .spawn((
            card,
            Button,
            Hovered::default(),
            TabIndex(0),
            Node {
                width: px(SHAPE_CARD_WIDTH),
                height: px(SHAPE_CARD_HEIGHT),
                column_gap: px(14),
                padding: UiRect::horizontal(px(14)),
                align_items: AlignItems::Center,
                border: px(2).all(),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(BUTTON_COLOR),
            BorderColor::all(Color::NONE),
            children![
                preview,
                (
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(4),
                        ..default()
                    },
                    children![
                        label(name, 20.0, Color::WHITE),
                        label(summary, 13.0, HINT_COLOR),
                    ],
                ),
            ],
        ))
        .id()
}

fn spawn_team_card(pick: TeamPick, commands: &mut Commands) -> Entity {
    spawn_team_card_with(
        TeamPickCard(pick),
        MenuButton::PickShootoutTeam(pick),
        pick,
        commands,
    )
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
            TabIndex(0),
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

/// Keep every setting row on the setup screen up to date from the replicated [`PublishedSettings`].
pub(super) fn update_setup_settings(
    settings: Option<Single<&PublishedSettings>>,
    mut values: Query<(&SetupSettingValue, &mut Text)>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let Some(settings) = settings else {
        return;
    };
    for (SetupSettingValue(id), mut text) in &mut values {
        let setting = id.setting();
        let value = settings.get(*id);
        show_pick(
            value,
            setting.label(value),
            (setting.min, setting.max),
            &mut text,
            &buttons,
            &mut commands,
            |action| match action {
                MenuButton::ChangeSetting(button_id, by) if button_id == id => Some(*by),
                _ => None,
            },
        );
    }
}

/// Rebuild the player roster on the setup screen whenever players, paddle picks, or Shootout
/// team picks change.
type SetupPlayerRow<'w> = (
    &'w Player,
    Option<&'w PlayerPaddleShape>,
    Option<&'w PlayerShootoutTeam>,
    Option<&'w PlayerMeleeLoadout>,
    Option<&'w PlayerMeleeTeam>,
);

pub(super) fn update_setup_players(
    phase: Res<State<SessionPhase>>,
    settings: Option<Single<&PublishedSettings>>,
    list: Single<Entity, With<SetupPlayerList>>,
    players: Query<SetupPlayerRow>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut shown: Local<ShownRows<SetupRow>>,
    mut commands: Commands,
) {
    let SessionPhase::Setup(game) = *phase.get() else {
        return;
    };
    let show_shootout_teams =
        has_team_pick(game) && shootout_teams_enabled(settings.as_deref().copied());
    let show_melee = has_melee_loadout_pick(game);
    let show_melee_teams = show_melee && melee_teams_enabled(settings.as_deref().copied());
    let you = local_peer_id(&clients);
    let mut players: Vec<_> = players.iter().collect();
    players.sort_by_key(|(player, ..)| player.number);
    let rows: Vec<SetupRow> = players
        .into_iter()
        .map(|(player, shape, team, melee_loadout, melee_team)| {
            let (base, shape) = setup_player_row(game, player, you, shape.map(|s| s.0));
            let ending = if let Some(shape) = shape {
                Some(SetupRowEnding::PaddleShape(shape))
            } else if show_shootout_teams {
                Some(SetupRowEnding::ShootoutTeam(
                    team.map_or(TeamPick::Auto, |t| t.0),
                ))
            } else if show_melee {
                Some(SetupRowEnding::MeleeLoadout {
                    loadout: melee_loadout.map_or(Loadout::Knight, |l| l.0).name(),
                    team: show_melee_teams.then(|| melee_team.map_or(TeamPick::Auto, |t| t.0)),
                })
            } else {
                None
            };
            SetupRow {
                base,
                ending,
                color: player.color,
            }
        })
        .collect();
    let shape_width = paddle_shape_slot_width();
    let team_width = team_pick_slot_width();
    let loadout_width = text_slot_width(
        Loadout::ALL
            .iter()
            .map(|l| l.name().chars().count())
            .max()
            .unwrap_or(0)
            + 7,
        ROW_FONT_SIZE,
    );
    show_rows_with(
        *list,
        rows,
        &mut shown,
        &mut commands,
        |list, row| match row.ending {
            Some(SetupRowEnding::PaddleShape(shape)) => {
                list.with_child(player_row_ending(&row.base, row.color, shape, shape_width));
            }
            Some(SetupRowEnding::ShootoutTeam(pick)) => {
                let end_color = pick.team().map_or(HINT_COLOR, Team::color);
                list.with_child(player_row_ending_colored(
                    &row.base,
                    row.color,
                    pick.name(),
                    end_color,
                    team_width,
                ));
            }
            Some(SetupRowEnding::MeleeLoadout { loadout, team }) => {
                let (tag, color) = match team {
                    Some(pick) => (
                        format!("{loadout} · {}", pick.name()),
                        pick.team().map_or(HINT_COLOR, Team::color),
                    ),
                    None => (loadout.to_string(), HINT_COLOR),
                };
                list.with_child(player_row_ending_colored(
                    &row.base,
                    row.color,
                    &tag,
                    color,
                    loadout_width,
                ));
            }
            None => {
                list.with_child(player_row(&row.base, row.color));
            }
        },
    );
}

/// The art layers of every [`PaddlePreview`].
type PreviewArt<'w, 's> = Query<
    'w,
    's,
    (&'static mut ImageNode, &'static mut Visibility),
    (With<PaddlePreviewArt>, Without<PaddlePreview>),
>;

/// Highlight this player's picked paddle shape and skin cards, and draw every [`PaddlePreview`]
/// in their colour, with their picks.
pub(super) fn update_paddle_cards(
    players: Query<(
        &Player,
        Option<&PlayerPaddleShape>,
        Option<&PlayerPaddleSkin>,
    )>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    assets: Res<AssetServer>,
    mut shape_cards: Query<(&PaddleShapeCard, &mut BorderColor), Without<PaddleSkinCard>>,
    mut skin_cards: Query<(&PaddleSkinCard, &mut BorderColor), Without<PaddleShapeCard>>,
    mut previews: Query<(&mut PaddlePreview, &mut ImageNode, &Children)>,
    mut art: PreviewArt,
) {
    let you = local_peer_id(&clients);
    let local = you.and_then(|you| players.iter().find(|(player, ..)| player.id == you));
    let picked_shape = local
        .and_then(|(_, shape, _)| shape.map(|shape| shape.0))
        .unwrap_or_default();
    let picked_skin = local
        .and_then(|(_, _, skin)| skin.map(|skin| skin.0))
        .unwrap_or_default();
    let tint = local.map_or(Color::WHITE, |(player, ..)| player_color(player.color));

    let highlight =
        |picked: bool| BorderColor::all(if picked { Color::WHITE } else { Color::NONE });
    for (PaddleShapeCard(shape), mut border) in &mut shape_cards {
        border.set_if_neq(highlight(*shape == picked_shape));
    }
    for (PaddleSkinCard(skin), mut border) in &mut skin_cards {
        border.set_if_neq(highlight(*skin == picked_skin));
    }

    for (mut preview, mut image, children) in &mut previews {
        if image.color != tint {
            image.color = tint;
        }
        let shape = preview.shape.unwrap_or(picked_shape);
        let skin = preview.skin.unwrap_or(picked_skin);
        if preview.shown == Some((shape, skin)) {
            continue;
        }
        preview.shown = Some((shape, skin));
        image.image = assets.load(skin.color_layer(shape));
        for child in children.iter() {
            let Ok((mut art_image, mut visibility)) = art.get_mut(child) else {
                continue;
            };
            match skin.art(shape) {
                Some(path) => {
                    art_image.image = assets.load(path);
                    *visibility = Visibility::Inherited;
                }
                None => *visibility = Visibility::Hidden,
            }
        }
    }
}

/// Show Shootout's team picker instead of its thumbnail when team mode is selected, and highlight
/// this player's current [`TeamPick`].
pub(super) fn update_shootout_team_cards(
    settings: Option<Single<&PublishedSettings>>,
    players: Query<(&Player, Option<&PlayerShootoutTeam>)>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut thumbnails: Query<&mut Node, (With<ShootoutThumbnailSlot>, Without<ShootoutTeamPicker>)>,
    mut pickers: Query<&mut Node, (With<ShootoutTeamPicker>, Without<ShootoutThumbnailSlot>)>,
    mut cards: Query<(&TeamPickCard, &mut BorderColor)>,
) {
    let teams_on = shootout_teams_enabled(settings.as_deref().copied());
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
        .and_then(|you| players.iter().find(|(player, _)| player.id == you))
        .and_then(|(_, team)| team.map(|team| team.0))
        .unwrap_or_default();
    for (TeamPickCard(choice), mut border) in &mut cards {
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
    mut team_cards: Query<(&MeleeTeamPickCard, &mut BorderColor), Without<MeleeLoadoutCard>>,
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
            Color::WHITE
        } else {
            Color::NONE
        };
        border.set_if_neq(BorderColor::all(outline));
    }
    for (MeleeTeamPickCard(choice), mut border) in &mut team_cards {
        let outline = if *choice == picked_team {
            Color::WHITE
        } else {
            Color::NONE
        };
        border.set_if_neq(BorderColor::all(outline));
    }
}

/// Keep the setup screen's Start button and hint in sync with the player count (and warn if every
/// player explicitly picked the same team in Shootout team mode).
pub(super) fn update_setup_hint(
    phase: Res<State<SessionPhase>>,
    settings: Option<Single<&PublishedSettings>>,
    players: Query<(
        &Player,
        Option<&PlayerShootoutTeam>,
        Option<&PlayerMeleeTeam>,
    )>,
    hosting: Hosting,
    mut hint: Single<&mut Text, With<SetupHint>>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let SessionPhase::Setup(game) = *phase.get() else {
        return;
    };
    let startable = players.iter().len() >= game.info().min_players;
    let shootout_same_team =
        (startable && has_team_pick(game) && shootout_teams_enabled(settings.as_deref().copied()))
            .then(|| {
                all_picked_same_team(
                    players
                        .iter()
                        .map(|(_, team, _)| team.map_or(TeamPick::Auto, |t| t.0)),
                )
            })
            .flatten();
    let melee_same_team = (startable
        && has_melee_loadout_pick(game)
        && melee_teams_enabled(settings.as_deref().copied()))
    .then(|| {
        all_picked_same_team(
            players
                .iter()
                .map(|(_, _, team)| team.map_or(TeamPick::Auto, |t| t.0)),
        )
    })
    .flatten();
    let same_team = shootout_same_team.or(melee_same_team);
    let shown = match same_team {
        Some(team) => format!(
            "Everyone picked {} — teams will be split automatically.",
            team.name()
        ),
        None => setup_hint(hosting.is_hosting(), startable).to_string(),
    };
    if hint.0 != shown {
        hint.0 = shown;
    }
    for (button, action, disabled) in &buttons {
        if *action != MenuButton::Start(game) {
            continue;
        }
        match (startable, disabled) {
            (true, true) => {
                commands.entity(button).remove::<InteractionDisabled>();
            }
            (false, false) => {
                commands.entity(button).insert(InteractionDisabled);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use bevy::ui::UiGlobalTransform;
    use lightyear::prelude::PeerId;

    use super::{
        MeleeLoadoutCard, MeleeTeamPicker, PaddleShapeCard, ShootoutTeamPicker,
        ShootoutThumbnailSlot, TeamPickCard, has_paddle_pick, has_team_pick, setup_hint,
        setup_player_row, spawn_setup_screen_for, update_melee_setup_cards, update_setup_players,
        update_setup_settings, update_shootout_team_cards,
    };
    use crate::menu::MenuButton;
    use crate::menu::lobby::Thumbnail;
    use crate::menu::widgets::tests::{assert_text_measured, text_layout_app};
    use crate::minigames::Minigame;
    use crate::minigames::melee::MODE_SETTING as MELEE_MODE_SETTING;
    use crate::minigames::melee::loadout::{Loadout, MeleeMode, PlayerMeleeLoadout};
    use crate::minigames::pong_paddle::{PaddleShape, PlayerPaddleShape};
    use crate::minigames::racing::TRACK_SETTING;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::settings::{PublishedSettings, SettingValues};
    use crate::minigames::shootout::MODE_SETTING;
    use crate::minigames::shootout::team::{PlayerShootoutTeam, ShootoutMode, TeamPick};
    use crate::players::Player;
    use crate::profile::MAX_NAME_CHARS;
    use crate::session::SessionPhase;

    #[test]
    fn pong_games_offer_paddle_picks_and_others_do_not() {
        assert!(has_paddle_pick(Minigame::TwoPlayerPong));
        assert!(has_paddle_pick(Minigame::PongRoyale));
        assert!(!has_paddle_pick(Minigame::Racing));
        assert!(!has_paddle_pick(Minigame::Shootout));
        assert!(has_team_pick(Minigame::Shootout));
        assert!(!has_team_pick(Minigame::Racing));
    }

    #[test]
    fn setup_player_row_shows_paddle_shape_only_for_pong_games() {
        let player = Player {
            id: PeerId::Local(0),
            number: 1,
            name: "Ada".into(),
            color: 0,
        };
        assert_eq!(
            setup_player_row(
                Minigame::TwoPlayerPong,
                &player,
                Some(PeerId::Local(0)),
                Some(PaddleShape::Wedge)
            ),
            ("Ada (host, you)".into(), Some("Wedge"))
        );
        assert_eq!(
            setup_player_row(
                Minigame::Racing,
                &player,
                Some(PeerId::Local(0)),
                Some(PaddleShape::Wedge)
            ),
            ("Ada (host, you)".into(), None)
        );
    }

    #[test]
    fn setup_hint_tracks_host_and_min_players() {
        assert_eq!(setup_hint(true, true), "");
        assert_eq!(
            setup_hint(true, false),
            "Waiting for at least one more player."
        );
        assert_eq!(setup_hint(false, true), "Waiting for the host to start.");
    }

    #[test]
    fn changing_track_or_paddle_shape_never_shifts_setup_screen_layout() {
        // Racing (both host and joiner): switching between "Figure eight" and "Oval" must not
        // move buttons or the right-hand track preview.
        for hosting in [true, false] {
            let mut racing = text_layout_app(1280, 720);
            racing.insert_resource(State::new(SessionPhase::Setup(Minigame::Racing)));
            let published = racing
                .world_mut()
                .spawn(PublishedSettings(SettingValues::default()))
                .id();
            racing.world_mut().spawn(Player {
                id: PeerId::Local(0),
                number: 1,
                name: "Ada".into(),
                color: 0,
            });
            spawn_setup_screen_for(
                Minigame::Racing,
                hosting,
                &|_| Handle::default(),
                &mut racing.world_mut().commands(),
            );
            racing.add_systems(Update, (update_setup_settings, update_setup_players));
            racing.update();

            let layout_snapshot = |world: &mut World| {
                let mut buttons: Vec<(MenuButton, Vec2)> = world
                    .query::<(&MenuButton, &UiGlobalTransform)>()
                    .iter(world)
                    .map(|(button, at)| (*button, at.translation))
                    .collect();
                buttons.sort_by_key(|(button, _)| format!("{button:?}"));
                let thumb = world
                    .query_filtered::<&UiGlobalTransform, With<Thumbnail>>()
                    .single(world)
                    .unwrap()
                    .translation;
                (buttons, thumb)
            };

            assert_text_measured(racing.world_mut());
            let racing_before = layout_snapshot(racing.world_mut());
            assert_eq!(!racing_before.0.is_empty(), hosting);
            for track in TrackId::ALL {
                let mut picks = SettingValues::default();
                picks.set(TRACK_SETTING, track as u32);
                racing
                    .world_mut()
                    .entity_mut(published)
                    .insert(PublishedSettings(picks));
                racing.update();
                assert_eq!(
                    layout_snapshot(racing.world_mut()),
                    racing_before,
                    "hosting={hosting} track {track:?}"
                );
            }
        }

        // Pong: clicking different paddle shapes must not shift the paddle cards or layout. A name of
        // the longest allowed length makes the player row the widest in its column, so a shape
        // name that changes its width would move everything centred with it.
        let mut pong = text_layout_app(1280, 720);
        pong.insert_resource(State::new(SessionPhase::Setup(Minigame::TwoPlayerPong)));
        pong.world_mut()
            .spawn(PublishedSettings(SettingValues::default()));
        let player = pong
            .world_mut()
            .spawn((
                Player {
                    id: PeerId::Local(0),
                    number: 1,
                    name: "W".repeat(MAX_NAME_CHARS),
                    color: 0,
                },
                PlayerPaddleShape(PaddleShape::Classic),
            ))
            .id();
        spawn_setup_screen_for(
            Minigame::TwoPlayerPong,
            true,
            &|_| Handle::default(),
            &mut pong.world_mut().commands(),
        );
        pong.add_systems(Update, (update_setup_settings, update_setup_players));
        pong.update();

        let card_positions = |world: &mut World| {
            let mut positions: Vec<(String, Vec2)> = world
                .query::<(&PaddleShapeCard, &UiGlobalTransform)>()
                .iter(world)
                .map(|(PaddleShapeCard(shape), at)| (shape.name().to_string(), at.translation))
                .collect();
            positions.sort_by(|a, b| a.0.cmp(&b.0));
            positions
        };

        assert_text_measured(pong.world_mut());
        let pong_before = card_positions(pong.world_mut());
        assert_eq!(pong_before.len(), PaddleShape::ALL.len());
        for shape in PaddleShape::ALL {
            pong.world_mut()
                .entity_mut(player)
                .insert(PlayerPaddleShape(shape));
            pong.update();
            assert_eq!(
                card_positions(pong.world_mut()),
                pong_before,
                "paddle shape {shape:?}"
            );
        }
    }

    #[test]
    fn shootout_team_picker_toggles_with_mode_and_never_shifts_layout() {
        let mut app = text_layout_app(1280, 720);
        app.insert_resource(State::new(SessionPhase::Setup(Minigame::Shootout)));
        let published = app
            .world_mut()
            .spawn(PublishedSettings(SettingValues::default()))
            .id();
        let player = app
            .world_mut()
            .spawn((
                Player {
                    id: PeerId::Local(0),
                    number: 1,
                    name: "W".repeat(MAX_NAME_CHARS),
                    color: 0,
                },
                PlayerShootoutTeam(TeamPick::Auto),
            ))
            .id();
        spawn_setup_screen_for(
            Minigame::Shootout,
            true,
            &|_| Handle::default(),
            &mut app.world_mut().commands(),
        );
        app.add_systems(
            Update,
            (
                update_setup_settings,
                update_setup_players,
                update_shootout_team_cards,
            ),
        );
        app.update();

        // Free-for-all: thumbnail visible, team picker hidden.
        let thumb_display = app
            .world_mut()
            .query_filtered::<&Node, With<ShootoutThumbnailSlot>>()
            .single(app.world())
            .unwrap()
            .display;
        let picker_display = app
            .world_mut()
            .query_filtered::<&Node, With<ShootoutTeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(thumb_display, Display::Flex);
        assert_eq!(picker_display, Display::None);

        // Switching to Teams mode hides the thumbnail and shows the team picker.
        let mut picks = SettingValues::default();
        picks.set(MODE_SETTING, ShootoutMode::Teams as u32);
        app.world_mut()
            .entity_mut(published)
            .insert(PublishedSettings(picks));
        app.update();

        let thumb_display = app
            .world_mut()
            .query_filtered::<&Node, With<ShootoutThumbnailSlot>>()
            .single(app.world())
            .unwrap()
            .display;
        let picker_display = app
            .world_mut()
            .query_filtered::<&Node, With<ShootoutTeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(thumb_display, Display::None);
        assert_eq!(picker_display, Display::Flex);

        let card_positions = |world: &mut World| {
            let mut positions: Vec<(String, Vec2)> = world
                .query::<(&TeamPickCard, &UiGlobalTransform)>()
                .iter(world)
                .map(|(TeamPickCard(pick), at)| (pick.name().to_string(), at.translation))
                .collect();
            positions.sort_by(|a, b| a.0.cmp(&b.0));
            positions
        };

        assert_text_measured(app.world_mut());
        let before = card_positions(app.world_mut());
        assert_eq!(before.len(), TeamPick::ALL.len());
        for pick in TeamPick::ALL {
            app.world_mut()
                .entity_mut(player)
                .insert(PlayerShootoutTeam(pick));
            app.update();
            assert_eq!(
                card_positions(app.world_mut()),
                before,
                "team pick {pick:?}"
            );
        }
    }

    #[test]
    fn melee_setup_shows_loadout_cards_and_toggles_team_picker() {
        let mut app = text_layout_app(1280, 720);
        app.insert_resource(State::new(SessionPhase::Setup(Minigame::Melee)));
        app.add_systems(Update, update_melee_setup_cards);

        let mut settings = SettingValues::default();
        settings.set(MELEE_MODE_SETTING, MeleeMode::FreeForAll as u32);
        let settings_entity = app.world_mut().spawn(PublishedSettings(settings)).id();
        app.world_mut().spawn((
            Player {
                id: PeerId::Local(1),
                number: 1,
                name: "Ada".into(),
                color: 0,
            },
            PlayerMeleeLoadout(Loadout::Knight),
        ));
        spawn_setup_screen_for(
            Minigame::Melee,
            true,
            &|_| Handle::default(),
            &mut app.world_mut().commands(),
        );
        app.update();

        let cards = app
            .world_mut()
            .query_filtered::<(), With<MeleeLoadoutCard>>()
            .iter(app.world())
            .count();
        assert_eq!(cards, Loadout::ALL.len());
        let ffa_display = app
            .world_mut()
            .query_filtered::<&Node, With<MeleeTeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(ffa_display, Display::None);

        let mut team_settings = SettingValues::default();
        team_settings.set(MELEE_MODE_SETTING, MeleeMode::Teams as u32);
        app.world_mut()
            .entity_mut(settings_entity)
            .insert(PublishedSettings(team_settings));
        app.update();
        let teams_display = app
            .world_mut()
            .query_filtered::<&Node, With<MeleeTeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(teams_display, Display::Flex);
    }
}
