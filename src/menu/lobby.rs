use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{InputFocus, InputFocusVisible};
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button, ScrollArea};
use lightyear::prelude::*;

use super::MenuButton;
use super::gamepad_nav::NavDir;
use super::widgets::{
    BUTTON_COLOR, HINT_COLOR, ShownRows, column_scrollbar, fitted_button, icon_button,
    icon_button_node, label, primary_button, screen, scroll_fade, show_rows, small_button,
    status_line, text_slot_width,
};
use crate::bots::Bots;
use crate::config::party::{MAX_ROUNDS, MIN_ROUNDS};
use crate::controls::InputDevice;
use crate::minigames::Minigame;
use crate::minigames::settings::PublishedSettings;
use crate::network::{Hosting, RelayRoomStatus, SessionRoomCode};
use crate::party::{PartyGames, PartyRounds, PartyRules, has_playable_party_game};
use crate::players::{
    PLAYER_COLORS, PickColor, Player, color_is_free, local_peer_id, player_color,
};
use crate::session::{SessionPhase, can_start};
use crate::ui::MenuOverlay;

/// Lobby screen: player list, colour swatches, room code bar, minigame grid, and round picker.
pub(super) struct LobbyMenuPlugin;

impl Plugin for LobbyMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(SessionPhase::Lobby), spawn_lobby_screen);
        app.add_observer(on_swatch);
        app.add_systems(
            Update,
            (
                update_player_list,
                update_swatches,
                update_lobby_hint,
                update_lobby_preview,
                update_room_code_bar,
                dim_disabled_thumbnails,
                update_thumbnails,
                update_round_picker,
                update_bot_buttons,
                update_party_games_button,
            )
                .run_if(in_state(SessionPhase::Lobby)),
        );
    }
}

/// Size of the colour swatches you click to pick a colour, in screen pixels.
const SWATCH_SIZE: f32 = 36.0;
/// A colour someone else has is drawn this transparent.
const TAKEN_ALPHA: f32 = 0.2;

/// The list of players in the lobby: one row per player, rebuilt when anything in it changes.
#[derive(Component)]
pub struct PlayerList;

/// The line under the player list saying what happens next.
#[derive(Component)]
pub struct LobbyHint;

/// Fixed-height preview line showing the hovered or focused minigame's objective.
#[derive(Component)]
pub struct LobbyPreview;

/// Marks a lobby minigame tile face so hovering or focusing it updates [`LobbyPreview`].
#[derive(Component, Debug, Clone, Copy)]
struct TilePreview(Minigame);

/// Row showing the relay room code (e.g. `Room code: K7QM`) and `[Copy]` button when online.
#[derive(Component)]
pub struct RoomCodeBar;

/// Text inside [`RoomCodeBar`].
#[derive(Component)]
pub struct RoomCodeText;

/// `[Copy]` button inside [`RoomCodeBar`]; briefly shows `"Copied!"` after activation.
#[derive(Component)]
pub struct CopyRoomCodeButton {
    pub copied_timer: Timer,
}

const COPIED_FEEDBACK_SECONDS: f32 = 1.5;
/// What a [`CopyRoomCodeButton`] reads, and what it reads just after it's pressed.
const COPY_LABEL: &str = "Copy";
const COPIED_LABEL: &str = "Copied!";
/// What the host's buttons to add a bot, and to remove the last one added, read.
const ADD_BOT_LABEL: &str = "+ Add bot";
const REMOVE_BOT_LABEL: &str = "Remove bot";

/// A minigame's thumbnail on its tile in the lobby, and which picture it shows (see
/// [`update_thumbnails`]).
#[derive(Component, Debug)]
pub struct Thumbnail {
    pub game: Minigame,
    pub shown: &'static str,
}

/// Space between the lobby's two columns, in pixels.
const COLUMN_GAP: f32 = 64.0;
/// How many minigames each row of the lobby's grid holds.
const GRID_COLUMNS: usize = 3;
/// Space between tiles, in pixels.
const GRID_GAP: f32 = 12.0;
/// Space around a tile's insides, in pixels.
const TILE_PADDING: f32 = 6.0;
/// A tile's thumbnail is this wide, in pixels, and 16:9.
const THUMBNAIL_WIDTH: f32 = 176.0;
/// A tile's size, in pixels: its thumbnail and name.
const TILE_WIDTH: f32 = THUMBNAIL_WIDTH + 2.0 * TILE_PADDING;
const TILE_HEIGHT: f32 = THUMBNAIL_WIDTH * 9.0 / 16.0 + 2.0 * TILE_PADDING + 34.0;
/// How many rows of tiles the lobby's grid shows whole before it scrolls.
const GRID_ROWS_SHOWN: usize = 2;
/// How much of the next row the grid's box shows below the whole rows: only the top of its
/// thumbnails, so the cut-off row shows there's more to scroll to without cutting through a name.
const ROW_PEEK: f32 = TILE_PADDING + 30.0;
/// Space between the grid and its scrollbar, in pixels.
const GRID_SCROLLBAR_GAP: f32 = 8.0;
/// The settings icon on a tile.
const GEAR_ICON: &str = "menu/gear.png";
/// Font sizes for a [`picker`]'s name and value, in pixels.
const PICKER_NAME_FONT_SIZE: f32 = 20.0;
const PICKER_VALUE_FONT_SIZE: f32 = 24.0;
/// Minimum width reserved for a [`picker`]'s value slot, in pixels.
const MIN_PICKER_VALUE_WIDTH: f32 = 40.0;

/// Grid coordinates on each host minigame tile for 2D gamepad navigation.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LobbyTileSlot {
    pub row: usize,
    pub col: usize,
    pub game: Minigame,
}

/// 2D gamepad navigation for the lobby's minigame grid, plus `Y`-button settings shortcut.
#[derive(SystemParam)]
pub(super) struct LobbyNav<'w, 's> {
    phase: Option<Res<'w, State<SessionPhase>>>,
    overlays: Query<'w, 's, (), MenuOverlay>,
    tiles: Query<'w, 's, (Entity, &'static LobbyTileSlot), Without<InteractionDisabled>>,
    swatches: Query<'w, 's, (Entity, &'static ColorSwatch), Without<InteractionDisabled>>,
    party_controls: Query<'w, 's, (Entity, &'static MenuButton), Without<InteractionDisabled>>,
}

impl LobbyNav<'_, '_> {
    /// Whether the lobby is active and uncovered by any modal overlay.
    pub(super) fn is_open(&self) -> bool {
        self.phase
            .as_deref()
            .is_some_and(|phase| *phase.get() == SessionPhase::Lobby)
            && self.overlays.is_empty()
    }

    /// Minigame of the focused lobby tile if it has configurable settings (for the `Y` shortcut).
    pub(super) fn focused_tile_game(&self, focus: Option<Entity>) -> Option<Minigame> {
        let (_, slot) = self.tiles.get(focus?).ok()?;
        (!slot.game.info().settings.is_empty()).then_some(slot.game)
    }

    fn first_tile(&self) -> Option<Entity> {
        self.tiles
            .iter()
            .min_by_key(|(_, slot)| (slot.row, slot.col))
            .map(|(entity, _)| entity)
    }

    fn party_entry(&self) -> Option<Entity> {
        let find = |target: MenuButton| {
            self.party_controls
                .iter()
                .find(|(_, button)| **button == target)
                .map(|(entity, _)| entity)
        };
        find(MenuButton::StartParty)
            .or_else(|| find(MenuButton::ChangeRounds(-1)))
            .or_else(|| find(MenuButton::ChangeRounds(1)))
            .or_else(|| find(MenuButton::PartyGames))
    }

    fn last_swatch(&self) -> Option<Entity> {
        self.swatches
            .iter()
            .max_by_key(|(_, swatch)| swatch.0)
            .map(|(entity, _)| entity)
    }

    /// 2D directional step within the lobby grid and between adjacent lobby sections.
    /// Returns `None` to fall back to default linear `TabNavigation`.
    pub(super) fn step(&self, focus: Option<Entity>, dir: NavDir) -> Option<Entity> {
        let focused = focus?;
        if let Ok((_, slot)) = self.tiles.get(focused) {
            return match dir {
                NavDir::Right => self
                    .tiles
                    .iter()
                    .filter(|(_, other)| other.row == slot.row && other.col > slot.col)
                    .min_by_key(|(_, other)| other.col)
                    .map(|(entity, _)| entity),
                NavDir::Left => self
                    .tiles
                    .iter()
                    .filter(|(_, other)| other.row == slot.row && other.col < slot.col)
                    .max_by_key(|(_, other)| other.col)
                    .map(|(entity, _)| entity)
                    .or_else(|| self.last_swatch()),
                NavDir::Down => {
                    let target_row = self
                        .tiles
                        .iter()
                        .filter(|(_, other)| other.row > slot.row)
                        .map(|(_, other)| other.row)
                        .min()?;
                    self.tiles
                        .iter()
                        .filter(|(_, other)| other.row == target_row)
                        .min_by_key(|(_, other)| (other.col.abs_diff(slot.col), other.col))
                        .map(|(entity, _)| entity)
                }
                NavDir::Up => {
                    if let Some(target_row) = self
                        .tiles
                        .iter()
                        .filter(|(_, other)| other.row < slot.row)
                        .map(|(_, other)| other.row)
                        .max()
                    {
                        self.tiles
                            .iter()
                            .filter(|(_, other)| other.row == target_row)
                            .min_by_key(|(_, other)| (other.col.abs_diff(slot.col), other.col))
                            .map(|(entity, _)| entity)
                    } else {
                        self.party_entry()
                    }
                }
            };
        }

        if dir == NavDir::Down
            && let Ok((_, button)) = self.party_controls.get(focused)
            && matches!(
                button,
                MenuButton::StartParty | MenuButton::ChangeRounds(_) | MenuButton::PartyGames
            )
        {
            return self.first_tile();
        }

        if dir == NavDir::Right
            && let Ok((_, swatch)) = self.swatches.get(focused)
        {
            let has_further = self.swatches.iter().any(|(_, other)| other.0 > swatch.0);
            if !has_further {
                return self.party_entry().or_else(|| self.first_tile());
            }
        }

        None
    }
}

/// The host's pick of how many rounds the next party has.
#[derive(Component)]
pub struct RoundsText;

/// Lobby button opening the Party Games picker and displaying how many minigames are included.
#[derive(Component)]
pub struct PartyGamesButton;

/// Caption for [`PartyGamesButton`] (e.g. `"Games: 13/13"`).
pub fn party_games_button_label(selected: usize, total: usize) -> String {
    format!("Games: {selected}/{total}")
}

/// A clickable swatch that picks colour `.0` from [`PLAYER_COLORS`].
#[derive(Component, Debug, Clone, Copy)]
pub struct ColorSwatch(pub u8);

/// The lobby: the title, then two columns, then the hint. On the left, who's here, the host's
/// buttons to add and remove bots, and the colour you pick. On the right, what to play: a party, or
/// one minigame from a grid. Two columns keep it short enough for eight players in a
/// 720-pixel-high window.
pub(super) fn spawn_lobby_screen(
    hosting: Hosting,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let root = commands
        .spawn((
            screen(SessionPhase::Lobby),
            children![label("Lobby", 48.0, Color::WHITE)],
        ))
        .id();
    let mut copied_timer = Timer::from_seconds(COPIED_FEEDBACK_SECONDS, TimerMode::Once);
    copied_timer.set_elapsed(copied_timer.duration());
    let copy_button = commands
        .spawn((
            CopyRoomCodeButton { copied_timer },
            fitted_button(MenuButton::CopyRoomCode, COPY_LABEL, COPIED_LABEL),
        ))
        .id();
    commands
        .entity(copy_button)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.display = Display::None;
        });
    let room_bar = commands
        .spawn((
            RoomCodeBar,
            Node {
                column_gap: px(12),
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            children![(RoomCodeText, label("", 22.0, Color::WHITE))],
        ))
        .add_child(copy_button)
        .id();
    commands.entity(root).add_child(room_bar);

    let columns = commands
        .spawn(Node {
            column_gap: px(COLUMN_GAP),
            align_items: AlignItems::FlexStart,
            ..default()
        })
        .id();
    commands.entity(root).add_child(columns);

    let players = commands
        .spawn((
            column(),
            children![
                label("Players", 20.0, HINT_COLOR),
                (
                    PlayerList,
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(6),
                        ..default()
                    },
                ),
            ],
        ))
        .id();
    if hosting.is_hosting() {
        // Right under the players, where the next one will show up.
        commands.entity(players).with_child((
            Node {
                column_gap: px(12),
                ..default()
            },
            children![
                fitted_button(MenuButton::ChangeBots(1), ADD_BOT_LABEL, ADD_BOT_LABEL),
                fitted_button(
                    MenuButton::ChangeBots(-1),
                    REMOVE_BOT_LABEL,
                    REMOVE_BOT_LABEL
                ),
            ],
        ));
    }
    commands
        .entity(players)
        .with_child(label("Your colour", 20.0, HINT_COLOR));
    let swatches = commands
        .spawn(Node {
            column_gap: px(10),
            ..default()
        })
        .id();
    for index in 0..PLAYER_COLORS.len() as u8 {
        commands.entity(swatches).with_child(swatch(index));
    }
    commands.entity(players).add_child(swatches);

    let play = commands.spawn(column()).id();
    let party = commands
        .spawn(Node {
            column_gap: px(14),
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    if hosting.is_hosting() {
        commands.entity(party).with_child((
            primary_button(MenuButton::StartParty, "Start party"),
            InteractionDisabled,
        ));
    }
    let max_rounds_chars = MIN_ROUNDS
        .to_string()
        .len()
        .max(MAX_ROUNDS.to_string().len());
    let rounds = picker(
        "Rounds",
        None,
        RoundsText,
        ("-", "+"),
        max_rounds_chars,
        hosting.is_hosting().then_some(MenuButton::ChangeRounds),
        &mut commands,
    );
    commands.entity(party).add_child(rounds);
    let full_games_label = party_games_button_label(Minigame::ALL.len(), Minigame::ALL.len());
    commands.entity(party).with_child((
        PartyGamesButton,
        fitted_button(MenuButton::PartyGames, &full_games_label, &full_games_label),
    ));
    commands.entity(play).add_child(party);
    spawn_games(
        play,
        hosting.is_hosting(),
        &|path| assets.load(path),
        &mut commands,
    );

    commands.entity(columns).add_children(&[players, play]);
    commands
        .entity(root)
        .with_child((LobbyPreview, status_line("", HINT_COLOR)))
        .with_child((LobbyHint, label("", 20.0, HINT_COLOR)));
}

/// One of the lobby's two columns: its parts stacked, lined up on the left.
fn column() -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        row_gap: px(12),
        ..default()
    }
}

/// The minigames, as a grid of tiles under `parent`, [`GRID_COLUMNS`] to a row, in a box that
/// scrolls once there are more than [`GRID_ROWS_SHOWN`] rows, with a scrollbar beside it and its
/// bottom faded out while there's more below. Each tile has the minigame's
/// thumbnail and name. On the host the whole tile opens its pre-game setup screen, with a gear in
/// the corner that opens its settings directly (for parties). Joiners see the same tiles, to see
/// what can be played. `image` loads an image by its path under `assets/`.
fn spawn_games(
    parent: Entity,
    hosting: bool,
    image: &impl Fn(&'static str) -> Handle<Image>,
    commands: &mut Commands,
) {
    let heading = if hosting {
        "Or play one game:"
    } else {
        "Minigames"
    };
    commands
        .entity(parent)
        .with_child(label(heading, 20.0, HINT_COLOR));
    // Only as many columns as there are minigames, so a short first row stays centred.
    let columns = Minigame::ALL.len().clamp(1, GRID_COLUMNS) as u16;
    let grid = commands
        .spawn(Node {
            display: Display::Grid,
            grid_template_columns: RepeatedGridTrack::px(columns, TILE_WIDTH),
            column_gap: px(GRID_GAP),
            row_gap: px(GRID_GAP),
            ..default()
        })
        .id();
    for (index, game) in Minigame::ALL.into_iter().enumerate() {
        let tile = spawn_tile(game, index, hosting, image, commands);
        commands.entity(grid).add_child(tile);
    }
    let scroll = commands
        .spawn((
            ScrollArea,
            Node {
                // Whole rows, then a peek at the next one, if there is one. Still short enough to
                // fit, with eight players, in a 720-pixel-high window.
                max_height: px(GRID_ROWS_SHOWN as f32 * (TILE_HEIGHT + GRID_GAP) + ROW_PEEK),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .add_child(grid)
        .id();
    let frame = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            ..default()
        })
        .add_child(scroll)
        // Covers the peek and the gap over it, never a whole row.
        .with_child(scroll_fade(scroll, ROW_PEEK + GRID_GAP))
        .with_child(column_scrollbar(scroll, GRID_SCROLLBAR_GAP))
        .id();
    commands.entity(parent).add_child(frame);
}

/// Compact player-count badge shown on a lobby minigame tile (e.g. `"2P"` or `"2-8P"`).
pub fn player_count_badge(min_players: usize, max_players: usize) -> String {
    if min_players == max_players {
        format!("{min_players}P")
    } else {
        format!("{min_players}-{max_players}P")
    }
}

/// `game`'s tile in the lobby's grid (see [`spawn_games`]).
fn spawn_tile(
    game: Minigame,
    index: usize,
    hosting: bool,
    image: &impl Fn(&'static str) -> Handle<Image>,
    commands: &mut Commands,
) -> Entity {
    let info = game.info();
    let badge = player_count_badge(info.min_players, info.max_players);
    let look = (
        TilePreview(game),
        Hovered::default(),
        Node {
            width: px(TILE_WIDTH),
            height: px(TILE_HEIGHT),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            padding: px(TILE_PADDING).all(),
            row_gap: px(4),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        BackgroundColor(BUTTON_COLOR),
    );
    let face = commands
        .spawn(look)
        .with_children(|face| {
            face.spawn((
                Thumbnail {
                    game,
                    shown: info.thumbnail,
                },
                ImageNode::new(image(info.thumbnail)),
                Node {
                    width: px(THUMBNAIL_WIDTH),
                    height: px(THUMBNAIL_WIDTH * 9.0 / 16.0),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
            ));
            face.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    top: px(TILE_PADDING + 4.0),
                    left: px(TILE_PADDING + 4.0),
                    padding: UiRect::axes(px(6), px(2)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.82)),
                children![(
                    Pickable::IGNORE,
                    label(badge, 12.0, Color::srgb(0.90, 0.93, 0.98)),
                )],
            ));
            face.spawn((
                Node {
                    flex_grow: 1.0,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                children![label(info.name, 20.0, Color::WHITE)],
            ));
        })
        .id();
    if !hosting {
        return face;
    }
    // The tile opens the minigame's pre-game setup screen. The gear is laid over its corner, not
    // inside it, so clicking the gear is never also a click on the tile.
    commands.entity(face).insert((
        MenuButton::OpenSetup(game),
        LobbyTileSlot {
            row: index / GRID_COLUMNS,
            col: index % GRID_COLUMNS,
            game,
        },
        Button,
        TabIndex(0),
        InteractionDisabled,
    ));
    let tile = commands
        .spawn(Node {
            width: px(TILE_WIDTH),
            height: px(TILE_HEIGHT),
            ..default()
        })
        .add_child(face)
        .id();
    if !info.settings.is_empty() {
        let gear = commands
            .spawn((
                icon_button(MenuButton::MinigameSettings(game), image(GEAR_ICON)),
                Node {
                    position_type: PositionType::Absolute,
                    top: px(TILE_PADDING + 4.0),
                    right: px(TILE_PADDING + 4.0),
                    ..icon_button_node()
                },
            ))
            // Keep gear buttons out of linear Tab/gamepad order; gamepad users press Y on a tile
            // and keyboard users can edit settings on the Setup screen or click the gear directly.
            .remove::<TabIndex>()
            .id();
        commands.entity(tile).add_child(gear);
    }
    tile
}

/// Show on each tile the picture that fits the host's picks, such as racing's picked track. From
/// the replicated [`PublishedSettings`], so joiners' tiles change with the host's.
pub(super) fn update_thumbnails(
    settings: Option<Single<&PublishedSettings>>,
    assets: Res<AssetServer>,
    mut thumbnails: Query<(&mut Thumbnail, &mut ImageNode)>,
) {
    let Some(settings) = settings else {
        return;
    };
    for (mut thumbnail, mut image) in &mut thumbnails {
        let wanted = thumbnail.game.thumbnail(&settings);
        if thumbnail.shown != wanted {
            debug!("The {} tile now shows {wanted}", thumbnail.game.info().name);
            thumbnail.shown = wanted;
            image.image = assets.load(wanted);
        }
    }
}

/// Dim a thumbnail while its tile can't be started (too few players), as the tile itself is.
pub(super) fn dim_disabled_thumbnails(
    mut thumbnails: Query<(&ChildOf, &mut ImageNode), With<Thumbnail>>,
    tiles: Query<Has<InteractionDisabled>, With<MenuButton>>,
) {
    for (parent, mut image) in &mut thumbnails {
        let disabled = tiles.get(parent.parent()).unwrap_or(false);
        let color = if disabled {
            Color::srgb(0.45, 0.45, 0.45)
        } else {
            Color::WHITE
        };
        if image.color != color {
            image.color = color;
        }
    }
}

/// Pixel width reserved for a [`picker`]'s value slot when its widest value is `max_value_chars`
/// characters long.
pub(super) fn picker_value_width(max_value_chars: usize) -> f32 {
    text_slot_width(max_value_chars, PICKER_VALUE_FONT_SIZE).max(MIN_PICKER_VALUE_WIDTH)
}

/// Pixel width reserved for the name column of `game`'s setting pickers so stacked rows line up.
pub(super) fn setting_name_width(game: Minigame) -> f32 {
    let max_chars = game
        .info()
        .settings
        .iter()
        .map(|setting| setting.name.chars().count())
        .max()
        .unwrap_or(0);
    text_slot_width(max_chars, PICKER_NAME_FONT_SIZE)
}

/// A row showing one of the host's picks: `name`, then the value in a text marked with `marker`.
/// Everyone sees it; only the host gets step buttons labelled `step_labels` (e.g. `("-", "+")` or
/// `("←", "→")`), which are `change(-1)` and `change(1)`.
///
/// The value reserves width for `max_value_chars` characters so stepping between values of
/// different lengths (such as `"Figure eight"` and `"Oval"`) never shifts the buttons or columns.
/// Pass `name_width` to align the controls across stacked pickers.
pub(super) fn picker(
    name: &str,
    name_width: Option<f32>,
    marker: impl Component,
    step_labels: (&str, &str),
    max_value_chars: usize,
    change: Option<impl Fn(i32) -> MenuButton>,
    commands: &mut Commands,
) -> Entity {
    let name_node = match name_width {
        Some(width) => Node {
            min_width: px(width),
            ..default()
        },
        None => Node::default(),
    };
    let row = commands
        .spawn((
            Node {
                column_gap: px(12),
                align_items: AlignItems::Center,
                ..default()
            },
            children![(
                label(name, PICKER_NAME_FONT_SIZE, HINT_COLOR),
                name_node,
                TextLayout::no_wrap(),
            )],
        ))
        .id();
    let slot_justify = if change.is_some() {
        JustifyContent::Center
    } else {
        JustifyContent::FlexStart
    };
    let slot = commands
        .spawn((
            Node {
                min_width: px(picker_value_width(max_value_chars)),
                justify_content: slot_justify,
                align_items: AlignItems::Center,
                ..default()
            },
            children![(
                marker,
                label("", PICKER_VALUE_FONT_SIZE, Color::WHITE),
                TextLayout::no_wrap(),
            )],
        ))
        .id();
    match change {
        Some(change) => {
            commands
                .entity(row)
                .with_child(small_button(change(-1), step_labels.0))
                .add_child(slot)
                .with_child(small_button(change(1), step_labels.1));
        }
        None => {
            commands.entity(row).add_child(slot);
        }
    }
    row
}

fn swatch(index: u8) -> impl Bundle {
    (
        ColorSwatch(index),
        Button,
        Hovered::default(),
        TabIndex(0),
        Node {
            width: px(SWATCH_SIZE),
            height: px(SWATCH_SIZE),
            border: px(3).all(),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        BackgroundColor(player_color(index)),
        BorderColor::all(Color::NONE),
    )
}

/// Clicking a swatch asks for its colour.
pub(super) fn on_swatch(
    trigger: On<Activate>,
    swatches: Query<&ColorSwatch>,
    mut commands: Commands,
) {
    if let Ok(ColorSwatch(index)) = swatches.get(trigger.entity) {
        commands.queue(PickColor(*index));
    }
}

/// The players, sorted in joining order, and which of them is this app's.
fn players_and_you<'a>(
    players: &'a Query<&Player>,
    clients: &Query<&LocalId, (With<Client>, With<Connected>)>,
) -> (Vec<&'a Player>, Option<PeerId>) {
    let mut players: Vec<&Player> = players.iter().collect();
    players.sort_by_key(|player| player.number);
    (players, local_peer_id(clients))
}

/// Rebuild the player rows when a name, a colour or the players themselves change.
pub(super) fn update_player_list(
    players: Query<&Player>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    list: Single<Entity, With<PlayerList>>,
    mut shown: Local<ShownRows>,
    mut commands: Commands,
) {
    let (players, you) = players_and_you(&players, &clients);
    let rows = players
        .iter()
        .map(|player| (player_label(player, you), player.color))
        .collect();
    show_rows(*list, rows, &mut shown, &mut commands);
}

/// Outline your own colour, dim and disable colours other players have.
pub(super) fn update_swatches(
    players: Query<&Player>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut swatches: Query<SwatchLook>,
    focus: Res<InputFocus>,
    focus_visible: Res<InputFocusVisible>,
    mut commands: Commands,
) {
    let (players, you) = players_and_you(&players, &clients);
    let own = players.iter().find(|player| Some(player.id) == you);
    for (ColorSwatch(index), disabled, hovered, mut background, mut border, entity) in &mut swatches
    {
        let yours = own.is_some_and(|own| own.color == *index);
        let free = own.is_some_and(|own| color_is_free(players.iter().copied(), own.id, *index));
        let alpha = if free { 1.0 } else { TAKEN_ALPHA };
        background.set_if_neq(BackgroundColor(player_color(*index).with_alpha(alpha)));
        let tabbed_to = focus_visible.0 && focus.get() == Some(entity);
        let outline = match (yours, (hovered.get() || tabbed_to) && free) {
            (true, _) => Color::WHITE,
            (false, true) => HINT_COLOR,
            (false, false) => Color::NONE,
        };
        border.set_if_neq(BorderColor::all(outline));
        match (free && !yours, disabled) {
            (true, true) => {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
            (false, false) => {
                commands.entity(entity).insert(InteractionDisabled);
            }
            _ => {}
        }
    }
}

/// Keep the lobby's [`RoomCodeBar`] in sync with [`SessionRoomCode`] / [`RelayRoomStatus`] and
/// animate the `[Copy]` button's brief `"Copied!"` confirmation.
pub(super) fn update_room_code_bar(
    time: Res<Time>,
    relay_status: Option<Res<RelayRoomStatus>>,
    session_codes: Query<&SessionRoomCode>,
    mut bar: Query<&mut Node, (With<RoomCodeBar>, Without<CopyRoomCodeButton>)>,
    mut room_text: Query<&mut Text, With<RoomCodeText>>,
    mut copy_buttons: Query<(&mut CopyRoomCodeButton, &mut Node, &Children), Without<RoomCodeBar>>,
    mut texts: Query<&mut Text, Without<RoomCodeText>>,
) {
    let replicated = session_codes.iter().find_map(|c| c.code());
    let (shown_text, has_code) = match (replicated, relay_status.as_deref()) {
        (Some(code), _) | (None, Some(&RelayRoomStatus::Ready(code))) => {
            (Some(format!("Room code: {code}")), true)
        }
        (None, Some(RelayRoomStatus::Connecting)) => (Some("Getting room code...".into()), false),
        (None, Some(RelayRoomStatus::Unavailable(msg))) => (Some(msg.clone()), false),
        (None, Some(RelayRoomStatus::Idle) | None) => (None, false),
    };

    for mut node in &mut bar {
        let wanted = if shown_text.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != wanted {
            node.display = wanted;
        }
    }
    if let Some(ref caption) = shown_text {
        for mut text in &mut room_text {
            if text.0 != *caption {
                text.0.clone_from(caption);
            }
        }
    }

    for (mut button, mut node, children) in &mut copy_buttons {
        let wanted = if has_code {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != wanted {
            node.display = wanted;
        }
        if !button.copied_timer.is_finished() {
            button.copied_timer.tick(time.delta());
        }
        let caption = if button.copied_timer.is_finished() {
            COPY_LABEL
        } else {
            COPIED_LABEL
        };
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child)
                && text.0 != caption
            {
                text.0 = caption.to_string();
            }
        }
    }
}

/// Text shown in [`LobbyPreview`] when `game` is hovered or focused in the lobby.
pub fn lobby_preview_text(
    game: Minigame,
    player_count: usize,
    hosting: bool,
    device: InputDevice,
) -> String {
    let info = game.info();
    let mut line = format!("{} — {}", info.name, info.summary);
    if player_count < info.min_players {
        line.push_str(&format!(" (needs {}+ players)", info.min_players));
    } else if hosting && device == InputDevice::Gamepad && !info.settings.is_empty() {
        line.push_str(" · Y: settings");
    }
    line
}

/// Keep [`LobbyPreview`] in sync with whichever minigame tile is hovered or focused.
fn update_lobby_preview(
    players: Query<&Player>,
    hosting: Hosting,
    device: Option<Res<InputDevice>>,
    focus: Option<Res<InputFocus>>,
    focus_visible: Option<Res<InputFocusVisible>>,
    tiles: Query<(Entity, &TilePreview, &Hovered)>,
    mut preview: Single<&mut Text, With<LobbyPreview>>,
) {
    let focused = focus_visible
        .as_deref()
        .is_some_and(|v| v.0)
        .then(|| focus.as_deref().and_then(InputFocus::get))
        .flatten();
    let active_game = tiles
        .iter()
        .find(|(_, _, hovered)| hovered.get())
        .or_else(|| focused.and_then(|f| tiles.iter().find(|(e, _, _)| *e == f)))
        .map(|(_, TilePreview(game), _)| *game);
    let shown = active_game.map_or_else(String::new, |game| {
        lobby_preview_text(
            game,
            players.iter().len(),
            hosting.is_hosting(),
            device.as_deref().copied().unwrap_or_default(),
        )
    });
    if preview.0 != shown {
        preview.0 = shown;
    }
}

/// Keep the hint and the start buttons up to date with how many players are here and which
/// party games are selected.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_lobby_hint(
    players: Query<&Player>,
    hosting: Hosting,
    bots: Res<Bots>,
    party_games: Option<Single<&PartyGames>>,
    party_rules: Option<Res<PartyRules>>,
    mut hint: Single<&mut Text, With<LobbyHint>>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let selected: &[Minigame] = if let Some(games) = party_games.as_deref() {
        &games.0
    } else if let Some(rules) = party_rules.as_deref() {
        &rules.games
    } else {
        &Minigame::ALL
    };
    apply_lobby_hint(
        hosting.is_hosting(),
        players.iter().len(),
        bots.count(),
        selected,
        &mut hint,
        &buttons,
        &mut commands,
    );
}

fn apply_lobby_hint(
    hosting: bool,
    player_count: usize,
    bot_count: usize,
    selected: &[Minigame],
    hint: &mut Text,
    buttons: &Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    commands: &mut Commands,
) {
    let startable = can_start(player_count);
    let party_playable = has_playable_party_game(selected, player_count);
    let party_startable = startable && party_playable;
    let shown = if hosting && startable && !party_playable {
        if selected.is_empty() {
            "Pick at least one game for the party."
        } else {
            "No selected party game fits this player count."
        }
    } else {
        lobby_hint(hosting, startable, bot_count > 0)
    };
    if hint.0 != shown {
        hint.0 = shown.to_string();
    }
    for (button, action, disabled) in buttons {
        let startable = match action {
            MenuButton::OpenSetup(game) | MenuButton::Start(game) => {
                player_count >= game.info().min_players
            }
            MenuButton::StartParty => party_startable,
            _ => continue,
        };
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

/// Keep [`PartyGamesButton`] synced with how many minigames the host has selected for parties.
fn update_party_games_button(
    party_games: Option<Single<&PartyGames>>,
    party_rules: Option<Res<PartyRules>>,
    buttons: Query<&Children, With<PartyGamesButton>>,
    mut texts: Query<&mut Text>,
) {
    let selected = if let Some(games) = party_games.as_deref() {
        games.0.len()
    } else if let Some(rules) = party_rules.as_deref() {
        rules.games.len()
    } else {
        Minigame::ALL.len()
    };
    let caption = party_games_button_label(selected, Minigame::ALL.len());
    for children in &buttons {
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child)
                && text.0 != caption
            {
                text.0.clone_from(&caption);
            }
        }
    }
}

/// Show the host's pick of rounds (to everyone, from the replicated [`PartyRounds`]), and on the
/// host disable "-" and "+" at the limits.
pub(super) fn update_round_picker(
    rounds: Option<Single<&PartyRounds>>,
    mut text: Single<&mut Text, With<RoundsText>>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let Some(rounds) = rounds.map(|rounds| rounds.0) else {
        return;
    };
    show_pick(
        rounds,
        rounds.to_string(),
        (MIN_ROUNDS, MAX_ROUNDS),
        &mut text,
        &buttons,
        &mut commands,
        |action| match action {
            MenuButton::ChangeRounds(change) => Some(*change),
            _ => None,
        },
    );
}

/// Host only: disable the button to remove a bot when there are none, and the one to add a bot when
/// there's no room for more.
pub(super) fn update_bot_buttons(
    bots: Res<Bots>,
    players: Query<&Player>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    disable_at_limits(
        bots.count() as u32,
        (0, bots.room(players) as u32),
        &buttons,
        &mut commands,
        |action| match action {
            MenuButton::ChangeBots(change) => Some(*change),
            _ => None,
        },
    );
}

/// Show `value` in `text` as `shown`, and disable the buttons that `change_of` says change it once
/// it's at the end of `(min, max)` they move it towards.
pub(super) fn show_pick(
    value: u32,
    shown: String,
    limits: (u32, u32),
    text: &mut Text,
    buttons: &Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    commands: &mut Commands,
    change_of: impl Fn(&MenuButton) -> Option<i32>,
) {
    if text.0 != shown {
        text.0 = shown;
    }
    disable_at_limits(value, limits, buttons, commands, change_of);
}

/// Disable the buttons that `change_of` says change `value` once it's at the end of `(min, max)`
/// they move it towards.
fn disable_at_limits(
    value: u32,
    (min, max): (u32, u32),
    buttons: &Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    commands: &mut Commands,
    change_of: impl Fn(&MenuButton) -> Option<i32>,
) {
    for (button, action, disabled) in buttons {
        let Some(change) = change_of(action) else {
            continue;
        };
        let at_limit = (change < 0 && value <= min) || (change > 0 && value >= max);
        match (at_limit, disabled) {
            (true, false) => {
                commands.entity(button).insert(InteractionDisabled);
            }
            (false, true) => {
                commands.entity(button).remove::<InteractionDisabled>();
            }
            _ => {}
        }
    }
}

/// A swatch's state and the parts of it that show that state.
type SwatchLook = (
    &'static ColorSwatch,
    Has<InteractionDisabled>,
    &'static Hovered,
    &'static mut BackgroundColor,
    &'static mut BorderColor,
    Entity,
);

/// A player's name, marking the host and `you`.
pub fn player_label(player: &Player, you: Option<PeerId>) -> String {
    let mut line = player.name().to_string();
    match (player.is_host(), Some(player.id) == you) {
        (true, true) => line.push_str(" (host, you)"),
        (true, false) => line.push_str(" (host)"),
        (false, true) => line.push_str(" (you)"),
        (false, false) => {}
    }
    line
}

/// What happens next in the lobby. `has_bots` counts bots still on their way in, which take a moment
/// to join.
pub fn lobby_hint(hosting: bool, startable: bool, has_bots: bool) -> &'static str {
    match (hosting, startable, has_bots) {
        (true, true, _) => "Start a party when everyone is here.",
        (true, false, true) => "The bots are on their way.",
        (true, false, false) => "Waiting for at least one more player. Or add a bot to play with.",
        (false, ..) => "Waiting for the host to start.",
    }
}

#[cfg(test)]
mod tests {
    use bevy::input_focus::{FocusCause, InputFocus, InputFocusVisible};
    use bevy::prelude::*;
    use bevy::ui::{InteractionDisabled, UiGlobalTransform};
    use bevy::ui_widgets::ScrollArea;

    use super::{
        COPIED_LABEL, COPY_LABEL, CopyRoomCodeButton, GRID_COLUMNS, GRID_ROWS_SHOWN, Thumbnail,
        lobby_hint, player_label, spawn_games, spawn_lobby_screen, update_room_code_bar,
        update_thumbnails,
    };
    use crate::menu::MenuButton;
    use crate::menu::widgets::tests::{
        assert_texts_fit_their_buttons, fade_strength, layout_app, text_layout_app,
    };
    use crate::menu::widgets::{
        ColumnScrollbar, ScrollFade, scroll_focus_into_view, show_scrollbars_when_needed,
        update_scroll_fades,
    };
    use crate::minigames::racing::TRACK_SETTING;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::settings::{PublishedSettings, SettingValues};
    use crate::minigames::{Minigame, register_all};
    use crate::network::{RelayRoomStatus, RoomCode};
    use crate::players::Player;
    use lightyear::prelude::PeerId;

    /// The lobby's minigame grid, as the host (`hosting`) or a joiner sees it.
    fn games(hosting: bool) -> World {
        register_all();
        let mut world = World::new();
        let root = world.spawn(Node::default()).id();
        spawn_games(root, hosting, &|_| Handle::default(), &mut world.commands());
        world.flush();
        world
    }

    fn count<F: bevy::ecs::query::QueryFilter>(world: &mut World) -> usize {
        world.query_filtered::<(), F>().iter(world).count()
    }

    fn buttons(world: &mut World) -> Vec<MenuButton> {
        world.query::<&MenuButton>().iter(world).copied().collect()
    }

    #[test]
    fn the_host_gets_a_tile_per_minigame_that_starts_it_and_a_gear_for_its_settings() {
        let mut world = games(true);
        let buttons = buttons(&mut world);
        for game in Minigame::ALL {
            assert!(
                buttons.contains(&MenuButton::OpenSetup(game)),
                "{buttons:?}"
            );
            assert_eq!(
                buttons.contains(&MenuButton::MinigameSettings(game)),
                !game.info().settings.is_empty(),
                "{buttons:?}"
            );
        }
        // Until enough players are here (see `update_lobby_hint`).
        assert_eq!(
            count::<(With<MenuButton>, With<InteractionDisabled>)>(&mut world),
            Minigame::ALL.len()
        );
        assert_eq!(count::<With<Thumbnail>>(&mut world), Minigame::ALL.len());
        assert_eq!(count::<With<ScrollArea>>(&mut world), 1);
    }

    #[test]
    fn joiners_see_every_minigame_but_cant_start_or_change_settings() {
        let mut world = games(false);
        assert_eq!(buttons(&mut world), []);
        assert_eq!(count::<With<Thumbnail>>(&mut world), Minigame::ALL.len());
    }

    fn player(id: PeerId, number: u32, name: &str) -> Player {
        Player {
            id,
            number,
            name: name.into(),
            color: 0,
        }
    }

    #[test]
    fn marks_the_host_and_you() {
        let host = player(PeerId::Local(0), 1, "Ada");
        let joiner = player(PeerId::Netcode(7), 2, "Bo");
        assert_eq!(player_label(&host, Some(PeerId::Netcode(7))), "Ada (host)");
        assert_eq!(player_label(&joiner, Some(PeerId::Netcode(7))), "Bo (you)");
        assert_eq!(
            player_label(&host, Some(PeerId::Local(0))),
            "Ada (host, you)"
        );
        assert_eq!(player_label(&joiner, Some(PeerId::Local(0))), "Bo");
    }

    #[test]
    fn joiners_wait_for_the_host() {
        assert_eq!(
            lobby_hint(false, true, false),
            "Waiting for the host to start."
        );
        assert_eq!(
            lobby_hint(true, false, false),
            "Waiting for at least one more player. Or add a bot to play with."
        );
        assert_eq!(lobby_hint(true, false, true), "The bots are on their way.");
    }

    /// The path of the picture `game`'s tile shows, as [`Thumbnail::shown`] and as the loaded
    /// image.
    fn tile_picture(app: &mut App, game: Minigame) -> (&'static str, String) {
        let (thumbnail, image) = app
            .world_mut()
            .query::<(&Thumbnail, &ImageNode)>()
            .iter(app.world())
            .find(|(thumbnail, _)| thumbnail.game == game)
            .unwrap();
        let loaded = image
            .image
            .path()
            .map(ToString::to_string)
            .unwrap_or_default();
        (thumbnail.shown, loaded)
    }

    #[test]
    fn racings_tile_follows_the_hosts_track_on_every_peer() {
        register_all();
        // What a joiner has: the replicated picks, not the host's own settings.
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .add_systems(Update, update_thumbnails);
        for game in Minigame::ALL {
            app.world_mut().spawn((
                Thumbnail {
                    game,
                    shown: game.info().thumbnail,
                },
                ImageNode::default(),
            ));
        }
        let mut picks = SettingValues::default();
        picks.set(TRACK_SETTING, TrackId::Oval as u32);
        let published = app.world_mut().spawn(PublishedSettings(picks.clone())).id();

        app.update();
        let oval = TrackId::Oval.layout().thumbnail;
        assert_eq!(
            tile_picture(&mut app, Minigame::Racing),
            (oval, oval.into())
        );
        // The other tiles keep their pictures.
        let pong = Minigame::TwoPlayerPong.info().thumbnail;
        assert_eq!(tile_picture(&mut app, Minigame::TwoPlayerPong).0, pong);

        picks.set(TRACK_SETTING, TrackId::FigureEight as u32);
        app.world_mut()
            .entity_mut(published)
            .insert(PublishedSettings(picks));
        app.update();
        let figure_eight = TrackId::FigureEight.layout().thumbnail;
        assert_eq!(
            tile_picture(&mut app, Minigame::Racing),
            (figure_eight, figure_eight.into())
        );
    }

    /// The Copy button's text, and where it and its button are: `(text, centre, size)`.
    fn copy_button(world: &mut World) -> (String, Vec2, Vec2) {
        let (node, at, children) = world
            .query_filtered::<(&ComputedNode, &UiGlobalTransform, &Children), With<CopyRoomCodeButton>>()
            .single(world)
            .unwrap();
        let text = world.get::<Text>(children[0]).unwrap().0.clone();
        (text, at.translation, node.size())
    }

    #[test]
    fn the_copy_button_fits_its_text_and_stays_put_when_pressed() {
        register_all();
        let mut app = text_layout_app(1280, 720);
        let code = RoomCode::parse("AWK2").unwrap();
        app.init_resource::<Time>()
            .insert_resource(RelayRoomStatus::Ready(code))
            .add_systems(Startup, spawn_lobby_screen)
            .add_systems(Update, update_room_code_bar);
        app.update();
        let (text, at, size) = copy_button(app.world_mut());
        assert_eq!(text, COPY_LABEL);
        assert_texts_fit_their_buttons(app.world_mut());

        app.world_mut()
            .query::<&mut CopyRoomCodeButton>()
            .single_mut(app.world_mut())
            .unwrap()
            .copied_timer
            .reset();
        app.update();
        assert_eq!(
            copy_button(app.world_mut()),
            (COPIED_LABEL.into(), at, size)
        );
        assert_texts_fit_their_buttons(app.world_mut());
    }

    /// Where `entity` was laid out: its top and bottom edges, in pixels down from the window's top.
    fn top_and_bottom(world: &World, entity: Entity) -> (f32, f32) {
        let node = world.get::<ComputedNode>(entity).unwrap();
        let at = world.get::<UiGlobalTransform>(entity).unwrap();
        let half = node.size().y / 2.0;
        (at.translation.y - half, at.translation.y + half)
    }

    /// The host's grid laid out on a window, with the systems that scroll and fade it.
    fn grid_app() -> App {
        register_all();
        let mut app = layout_app(1280, 720);
        app.init_resource::<InputFocus>()
            .insert_resource(InputFocusVisible(true))
            .add_systems(
                Update,
                (
                    scroll_focus_into_view,
                    show_scrollbars_when_needed,
                    update_scroll_fades,
                ),
            );
        let root = app
            .world_mut()
            .spawn(Node {
                width: percent(100),
                height: percent(100),
                ..default()
            })
            .id();
        spawn_games(
            root,
            true,
            &|_| Handle::default(),
            &mut app.world_mut().commands(),
        );
        // Once to lay it out, and once more for the systems that go by the layout.
        app.update();
        app.update();
        app
    }

    fn scroll_area(world: &mut World) -> Entity {
        world
            .query_filtered::<Entity, With<ScrollArea>>()
            .single(world)
            .unwrap()
    }

    #[test]
    fn the_grid_fades_out_and_has_a_scrollbar_until_scrolled_to_the_end() {
        let mut app = grid_app();
        let world = app.world_mut();
        let area = scroll_area(world);
        let bar = world
            .query_filtered::<&Visibility, With<ColumnScrollbar>>()
            .single(world)
            .unwrap();
        assert_eq!(*bar, Visibility::Inherited);
        assert_eq!(fade_strength(world), 1.0);

        let node = world.get::<ComputedNode>(area).unwrap();
        let end = node.content_size().y - node.size().y;
        world.get_mut::<ScrollPosition>(area).unwrap().y = end;
        app.update();
        assert_eq!(fade_strength(app.world_mut()), 0.0);
    }

    #[test]
    fn tabbing_to_a_tile_brings_it_out_from_under_the_fade() {
        let mut app = grid_app();
        let world = app.world_mut();
        let area = scroll_area(world);
        let tiles: Vec<(MenuButton, Entity)> = world
            .query::<(&MenuButton, Entity)>()
            .iter(world)
            .map(|(button, entity)| (*button, entity))
            .collect();
        for game in Minigame::ALL {
            let (_, tile) = *tiles
                .iter()
                .find(|(button, _)| *button == MenuButton::OpenSetup(game))
                .unwrap();
            app.world_mut()
                .resource_mut::<InputFocus>()
                .set(tile, FocusCause::Navigated);
            // Scroll, lay that out, then fade by the new layout.
            app.update();
            app.update();
            let world = app.world_mut();
            let fade = world
                .query_filtered::<Entity, With<ScrollFade>>()
                .single(world)
                .unwrap();
            let clear_to = if fade_strength(world) > 0.0 {
                top_and_bottom(world, fade).0
            } else {
                top_and_bottom(world, area).1
            };
            let (_, bottom) = top_and_bottom(world, tile);
            assert!(
                bottom <= clear_to + 1.0,
                "{}'s tile ends at {bottom}, but is only clear to {clear_to}",
                game.info().name
            );
        }
    }

    #[test]
    fn the_grid_shows_whole_rows_and_never_cuts_through_a_name() {
        let mut app = grid_app();
        let world = app.world_mut();
        let area = scroll_area(world);
        let tiles: Vec<(Minigame, Entity, Entity)> = world
            .query::<(&Thumbnail, Entity, &ChildOf)>()
            .iter(world)
            .map(|(thumbnail, entity, face)| (thumbnail.game, entity, face.parent()))
            .collect();
        assert_eq!(tiles.len(), Minigame::ALL.len());
        let (_, shown_to) = top_and_bottom(world, area);
        for (game, thumbnail, face) in tiles {
            let name = game.info().name;
            let row = Minigame::ALL.iter().position(|&g| g == game).unwrap() / GRID_COLUMNS;
            let (tile_top, tile_bottom) = top_and_bottom(world, face);
            let (_, picture_bottom) = top_and_bottom(world, thumbnail);
            if row < GRID_ROWS_SHOWN {
                assert!(
                    tile_bottom <= shown_to,
                    "{name}'s tile ends at {tile_bottom}, under the grid's box at {shown_to}"
                );
            } else if tile_top < shown_to {
                // Only peeked at, so the tile's name is cut off whole.
                assert!(
                    shown_to <= picture_bottom,
                    "{name}'s tile is cut at {shown_to}, under its picture at {picture_bottom}"
                );
            }
        }
    }

    #[test]
    fn lobby_nav_moves_in_2d_across_the_minigame_grid() {
        use super::{ColorSwatch, LobbyNav, LobbyTileSlot};
        use crate::menu::gamepad_nav::NavDir;
        use bevy::ecs::system::RunSystemOnce;

        register_all();
        let mut world = World::new();
        world.insert_resource(State::new(crate::session::SessionPhase::Lobby));
        let swatch = world.spawn(ColorSwatch(0)).id();
        let start_party = world.spawn(MenuButton::StartParty).id();
        let root = world.spawn(Node::default()).id();
        spawn_games(root, true, &|_| Handle::default(), &mut world.commands());
        world.flush();
        // Enable all tiles as when 2+ players are in the lobby.
        let tile_entities: Vec<Entity> = world
            .query_filtered::<Entity, With<LobbyTileSlot>>()
            .iter(&world)
            .collect();
        for entity in &tile_entities {
            world.entity_mut(*entity).remove::<InteractionDisabled>();
        }

        let tile_at = |world: &mut World, row: usize, col: usize| -> Entity {
            world
                .query::<(Entity, &LobbyTileSlot)>()
                .iter(world)
                .find(|(_, s)| s.row == row && s.col == col)
                .map(|(e, _)| e)
                .unwrap()
        };
        let step = |world: &mut World, from: Entity, dir: NavDir| -> Option<Entity> {
            world
                .run_system_once(move |nav: LobbyNav| nav.step(Some(from), dir))
                .unwrap()
        };

        let t00 = tile_at(&mut world, 0, 0);
        let t01 = tile_at(&mut world, 0, 1);
        let t10 = tile_at(&mut world, 1, 0);
        let t32 = tile_at(&mut world, 3, 2);
        let t41 = tile_at(&mut world, 4, 1);
        let t42 = tile_at(&mut world, 4, 2);

        assert_eq!(step(&mut world, start_party, NavDir::Down), Some(t00));
        assert_eq!(step(&mut world, t00, NavDir::Right), Some(t01));
        assert_eq!(step(&mut world, t00, NavDir::Down), Some(t10));
        assert_eq!(step(&mut world, t10, NavDir::Up), Some(t00));
        assert_eq!(step(&mut world, t00, NavDir::Up), Some(start_party));
        assert_eq!(step(&mut world, t00, NavDir::Left), Some(swatch));
        assert_eq!(step(&mut world, swatch, NavDir::Right), Some(start_party));
        assert_eq!(step(&mut world, t32, NavDir::Down), Some(t42));
        // Partial bottom row (without the 15th minigame): Down from (3, 2) lands on (4, 1).
        world.despawn(t42);
        assert_eq!(step(&mut world, t32, NavDir::Down), Some(t41));

        // Focused tile with settings reports its game for the Y shortcut.
        let racing_tile = world
            .query::<(Entity, &LobbyTileSlot)>()
            .iter(&world)
            .find(|(_, s)| s.game == Minigame::Racing)
            .map(|(e, _)| e)
            .unwrap();
        let y_game = world
            .run_system_once(move |nav: LobbyNav| nav.focused_tile_game(Some(racing_tile)))
            .unwrap();
        assert_eq!(y_game, Some(Minigame::Racing));
    }

    #[test]
    fn the_host_can_add_bots_until_every_seat_is_taken() {
        use super::update_bot_buttons;
        use crate::bots::{Bots, MAX_SEATS};
        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        world.init_resource::<Bots>();
        let fewer = world.spawn(MenuButton::ChangeBots(-1)).id();
        let more = world.spawn(MenuButton::ChangeBots(1)).id();
        let rounds = world.spawn(MenuButton::ChangeRounds(-1)).id();
        let disabled = |world: &World, button| world.get::<InteractionDisabled>(button).is_some();

        world.spawn(player(PeerId::Local(0), 1, "Ada"));
        world.run_system_once(update_bot_buttons).unwrap();
        assert!(disabled(&world, fewer) && !disabled(&world, more));
        assert!(!disabled(&world, rounds));

        for number in 2..=MAX_SEATS as u32 {
            world.spawn(player(PeerId::Netcode(number.into()), number, "Bo"));
        }
        world.run_system_once(update_bot_buttons).unwrap();
        assert!(disabled(&world, fewer) && disabled(&world, more));
    }

    #[test]
    fn the_hosts_lobby_with_eight_players_fits_in_a_720_pixel_high_window() {
        use super::{LobbyHint, LobbyPreview, update_bot_buttons, update_player_list};
        use crate::bots::Bots;
        use lightyear::connection::network_topology::NetworkingMetadata;
        use lightyear::prelude::server::{Server, Started};

        register_all();
        let mut app = text_layout_app(1280, 720);
        app.init_resource::<Time>()
            .init_resource::<Bots>()
            .init_resource::<NetworkingMetadata>()
            .insert_resource(RelayRoomStatus::Ready(RoomCode::parse("AWK2").unwrap()))
            .add_systems(Startup, spawn_lobby_screen)
            .add_systems(
                Update,
                (update_player_list, update_room_code_bar, update_bot_buttons),
            );
        app.world_mut().spawn((Server, Started));
        for number in 1..=8 {
            let id = PeerId::Netcode(number.into());
            app.world_mut().spawn(player(id, number, "Ada"));
        }
        app.update();
        let world = app.world_mut();
        let mut preview = world.query_filtered::<&mut Text, With<LobbyPreview>>();
        preview.single_mut(world).unwrap().0 = "Preview".into();
        let mut hint = world.query_filtered::<&mut Text, With<LobbyHint>>();
        hint.single_mut(world).unwrap().0 = "Hint".into();
        app.update();
        app.update();

        let world = app.world_mut();
        assert_texts_fit_their_buttons(world);
        assert!(buttons(world).contains(&MenuButton::ChangeBots(1)));
        let texts: Vec<(Entity, String)> = world
            .query::<(Entity, &Text)>()
            .iter(world)
            .map(|(entity, text)| (entity, text.0.clone()))
            .collect();
        let edges = |wanted: &str| {
            let (entity, _) = texts.iter().find(|(_, text)| text == wanted).unwrap();
            top_and_bottom(world, *entity)
        };
        assert!(edges("Lobby").0 >= 0.0, "{:?}", edges("Lobby"));
        assert!(edges("Hint").1 <= 720.0, "{:?}", edges("Hint"));
    }

    #[test]
    fn player_count_badge_and_preview_text_format_cleanly() {
        use super::{lobby_preview_text, player_count_badge};
        use crate::controls::InputDevice;

        register_all();
        assert_eq!(player_count_badge(2, 2), "2P");
        assert_eq!(player_count_badge(2, 8), "2-8P");

        let short = lobby_preview_text(Minigame::Racing, 1, true, InputDevice::KeyboardMouse);
        assert!(short.contains("Racing — "), "{short}");
        assert!(short.contains("needs 2+ players"), "{short}");

        let pad = lobby_preview_text(Minigame::Racing, 2, true, InputDevice::Gamepad);
        assert!(pad.contains("Y: settings"), "{pad}");
        assert_eq!(super::party_games_button_label(5, 13), "Games: 5/13");
    }

    #[test]
    fn start_party_disables_when_no_party_games_are_selected() {
        use super::{LobbyHint, apply_lobby_hint};
        use bevy::ecs::system::RunSystemOnce;

        register_all();
        let mut world = World::new();
        let hint = world.spawn((LobbyHint, Text::new(""))).id();
        let start = world.spawn(MenuButton::StartParty).id();

        let run = |world: &mut World, games: Vec<Minigame>| {
            world
                .run_system_once(
                    move |mut hint: Single<&mut Text, With<LobbyHint>>,
                          buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
                          mut commands: Commands| {
                        apply_lobby_hint(true, 2, 0, &games, &mut hint, &buttons, &mut commands);
                    },
                )
                .unwrap();
        };

        run(&mut world, Vec::new());
        assert!(world.get::<InteractionDisabled>(start).is_some());
        assert_eq!(
            world.get::<Text>(hint).unwrap().0,
            "Pick at least one game for the party."
        );

        run(&mut world, vec![Minigame::Racing]);
        assert!(world.get::<InteractionDisabled>(start).is_none());
    }
}
