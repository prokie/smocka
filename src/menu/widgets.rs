//! Building blocks shared by every menu screen: colours, full-screen layouts, labels, buttons and
//! text fields, and how buttons look as they're hovered, tabbed to and pressed.

use std::time::Duration;

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus, InputFocusVisible};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::{
    Button, ControlOrientation, ScrollArea, ScrollIntoView, Scrollbar, ScrollbarDragState,
    ScrollbarThumb, TextInput,
};
use lightyear::prelude::*;

use super::MenuButton;
use crate::controls::InputDevice;
use crate::players::{Player, local_peer_id, player_color};
use crate::session::{SkipVotes, VoteSkip};
use crate::ui::OverlayMenu;

/// Marker required by every full-screen settings overlay (`Controls`, `Display`, `Sound`,
/// `MinigameSettings`, `PartyGames`) that covers whichever menu opened it.
#[derive(Component, Debug, Default, Clone, Copy)]
#[require(OverlayMenu)]
pub struct SettingsOverlay;

/// Full-screen translucent modal backdrop shared by every [`SettingsOverlay`].
pub fn overlay_backdrop<S: States>(state: S, row_gap: f32) -> impl Bundle {
    (
        DespawnOnExit(state),
        // `Tab` stays on this screen.
        TabGroup::modal(),
        // Above the in-session Escape menu (`GlobalZIndex(10)`).
        GlobalZIndex(20),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            row_gap: px(row_gap),
            ..default()
        },
        BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.96)),
    )
}

/// Despawn every entity with marker `S` and restore keyboard focus to `restore_button`. Returns
/// `true` if at least one overlay was open and closed.
pub fn close_overlay<S: Component>(world: &mut World, restore_button: MenuButton) -> bool {
    let screens: Vec<Entity> = world
        .query_filtered::<Entity, With<S>>()
        .iter(world)
        .collect();
    if screens.is_empty() {
        return false;
    }
    for screen in screens {
        world.despawn(screen);
    }
    let button = world
        .query::<(Entity, &MenuButton)>()
        .iter(world)
        .find(|(_, button)| **button == restore_button)
        .map(|(entity, _)| entity);
    if let (Some(button), Some(mut focus)) = (button, world.get_resource_mut::<InputFocus>()) {
        focus.set(button, FocusCause::Navigated);
    }
    true
}

/// Whether `Esc` or gamepad `B` (East) was just pressed this frame.
pub fn escape_or_east_pressed(keys: &ButtonInput<KeyCode>, gamepads: &Query<&Gamepad>) -> bool {
    keys.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East))
}

pub const BUTTON_COLOR: Color = Color::srgb(0.15, 0.15, 0.18);
pub const BUTTON_HOVERED_COLOR: Color = Color::srgb(0.25, 0.25, 0.3);
pub const BUTTON_PRESSED_COLOR: Color = Color::srgb(0.35, 0.55, 0.85);
pub const BUTTON_DISABLED_COLOR: Color = Color::srgb(0.1, 0.1, 0.1);
/// An enabled [`ButtonStyle::Primary`] button that's neither hovered nor pressed.
pub const PRIMARY_BUTTON_COLOR: Color = Color::srgb(0.18, 0.45, 0.78);
pub const ERROR_COLOR: Color = Color::srgb(1.0, 0.45, 0.45);
pub const HINT_COLOR: Color = Color::srgb(0.7, 0.7, 0.75);

/// Visual emphasis for a [`MenuButton`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonStyle {
    /// Main call-to-action (e.g. Host game, Join, Start party, Start game, Resume).
    Primary,
    /// Standard action (default).
    #[default]
    Secondary,
    /// Destructive or exit action (e.g. Quit, Back to lobby, Main menu).
    Destructive,
}

impl ButtonStyle {
    fn colors(self) -> (Color, Color, Color, Color) {
        match self {
            ButtonStyle::Primary => (
                PRIMARY_BUTTON_COLOR,
                Color::srgb(0.24, 0.56, 0.92),
                Color::srgb(0.34, 0.68, 1.0),
                Color::srgb(0.13, 0.20, 0.30),
            ),
            ButtonStyle::Secondary => (
                BUTTON_COLOR,
                BUTTON_HOVERED_COLOR,
                BUTTON_PRESSED_COLOR,
                BUTTON_DISABLED_COLOR,
            ),
            ButtonStyle::Destructive => (
                Color::srgb(0.42, 0.14, 0.16),
                Color::srgb(0.58, 0.19, 0.22),
                Color::srgb(0.72, 0.24, 0.26),
                Color::srgb(0.22, 0.11, 0.12),
            ),
        }
    }

    /// The outline of an enabled button that's neither hovered nor focused. Only the dark
    /// [`Secondary`](Self::Secondary) buttons need one, to stand out from the dark backdrop.
    fn idle_outline(self) -> Color {
        match self {
            ButtonStyle::Secondary => Color::srgba(1.0, 1.0, 1.0, 0.14),
            ButtonStyle::Primary | ButtonStyle::Destructive => Color::NONE,
        }
    }
}

/// An [`icon_button`]'s size, and its icon's, in pixels.
const ICON_BUTTON_SIZE: f32 = 32.0;
const ICON_SIZE: f32 = 22.0;

/// Size of the colour square next to each player's name.
const ROW_SWATCH_SIZE: f32 = 18.0;
/// Font size of a [`player_row`]'s text, in pixels.
pub const ROW_FONT_SIZE: f32 = 24.0;

/// Width of one character in `FiraMono-Regular.ttf` relative to its font size (`600 / 1000` em).
const MONO_CHAR_WIDTH: f32 = 0.6;
/// Extra horizontal breathing room added to a reserved text slot so subpixel rounding never wraps
/// or grows the slot past its fixed width.
const TEXT_SLOT_PADDING: f32 = 8.0;
/// The least room between a button's text and its left and right edges, in pixels.
const BUTTON_PADDING: f32 = 4.0;
/// How wide a [`control_button`] is, in pixels.
pub const CONTROL_BUTTON_WIDTH: f32 = 140.0;
/// Font size of a [`menu_button`]'s text, in pixels.
const BUTTON_FONT_SIZE: f32 = 24.0;
/// The room either side of a [`fitted_button`]'s widest text, in pixels.
const FITTED_BUTTON_PADDING: f32 = 12.0;
/// Font size of a [`status_line`], in pixels.
const STATUS_FONT_SIZE: f32 = 20.0;
/// Bevy's default line height, relative to the font size (`LineHeight::default()`).
const LINE_HEIGHT: f32 = 1.2;

/// Pixel width wide enough to hold `chars` characters of the UI font at `font_size` on one line
/// without shifting layout when the text changes.
///
/// It counts characters, assuming every one is as wide as the monospace UI font's. A glyph the
/// font lacks (an emoji, say) comes from a fallback font and may be wider, so only use it for text
/// the game writes, such as setting labels, not for player names.
pub fn text_slot_width(chars: usize, font_size: f32) -> f32 {
    (chars as f32 * font_size * MONO_CHAR_WIDTH).ceil() + TEXT_SLOT_PADDING
}

/// How wide a [`scroll_column`]'s scrollbar is, and the room kept clear for it either side of the
/// content (so the content stays centred), in pixels.
const SCROLLBAR_WIDTH: f32 = 6.0;
const SCROLLBAR_ROOM: f32 = 20.0;
/// The shortest a scrollbar's thumb gets, in pixels, so it's always easy to grab.
const SCROLLBAR_MIN_THUMB: f32 = 32.0;
const SCROLLBAR_COLOR: Color = Color::srgba(0.7, 0.7, 0.75, 0.45);
const SCROLLBAR_ACTIVE_COLOR: Color = Color::srgb(0.85, 0.85, 0.9);

/// A [`column_scrollbar`], shown only while what it scrolls has more than fits.
#[derive(Component, Debug)]
pub struct ColumnScrollbar;

/// What a [`scroll_fade`] fades to: about the colour of the scene behind the menus where the
/// lobby's grid ends, darkened by [`SCREEN_BACKDROP`], so what fades seems to dissolve into it.
const FADE_COLOR: Color = Color::srgb(0.14, 0.15, 0.175);

/// A [`scroll_fade`] over the bottom `height` pixels of `area`.
#[derive(Component, Debug)]
pub struct ScrollFade {
    area: Entity,
    height: f32,
}

/// Menu widgets hidden while a settings screen is open over them (see
/// [`hide_menus_under_settings`](super::hide_menus_under_settings)).
#[derive(Component, Debug, Clone, Copy)]
pub struct HiddenUnderSettings;

/// Darkens the scene behind a [`screen`], so that even [`HINT_COLOR`] text is readable over its
/// brightest parts, such as the sun on the sea.
const SCREEN_BACKDROP: Color = Color::srgba(0.05, 0.07, 0.12, 0.93);
/// Behind everything with the default `GlobalZIndex(0)`, so that [`SCREEN_BACKDROP`] doesn't darken
/// what stays up across screens, such as the emote bar.
const SCREEN_Z_INDEX: i32 = -1;

/// A full-window column, centred, over a dark backdrop, that is despawned when `state` is left.
pub fn screen<S: States>(state: S) -> impl Bundle {
    (
        DespawnOnExit(state),
        HiddenUnderSettings,
        // `Tab` only moves between focusable entities inside a tab group.
        TabGroup::new(0),
        Node {
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            row_gap: px(16),
            ..default()
        },
        BackgroundColor(SCREEN_BACKDROP),
        GlobalZIndex(SCREEN_Z_INDEX),
    )
}

/// A line of text `size` pixels high.
pub fn label(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

/// A button reading `text` that does `action` when activated.
pub fn menu_button(action: MenuButton, text: &str) -> impl Bundle {
    button(action, text, 200.0, BUTTON_FONT_SIZE)
}

/// A primary call-to-action [`menu_button`].
pub fn primary_button(action: MenuButton, text: &str) -> impl Bundle {
    styled_button(action, text, 200.0, BUTTON_FONT_SIZE, ButtonStyle::Primary)
}

/// A destructive [`menu_button`], such as `"Quit"`.
pub fn destructive_button(action: MenuButton, text: &str) -> impl Bundle {
    styled_button(
        action,
        text,
        200.0,
        BUTTON_FONT_SIZE,
        ButtonStyle::Destructive,
    )
}

/// A wider primary call-to-action [`menu_button`] for longer labels such as `"Start game"`.
pub fn primary_wide_button(action: MenuButton, text: &str) -> impl Bundle {
    styled_button(action, text, 240.0, BUTTON_FONT_SIZE, ButtonStyle::Primary)
}

/// A button sized for labels like `"Update to v0.2.0"`, `"Updating... 100%"` and
/// `"Restarting..."`.
pub fn update_menu_button(action: MenuButton, text: &str) -> impl Bundle {
    styled_button(action, text, 280.0, 22.0, ButtonStyle::Primary)
}

/// A subtle smaller button for secondary corner toggles, such as `"Update check: On"`, at least
/// `min_width` wide.
pub fn corner_button(action: MenuButton, text: &str, min_width: f32) -> impl Bundle {
    (
        action,
        Button,
        Hovered::default(),
        TabIndex(0),
        UiTransform::default(),
        button_node(min_width, 36.0),
        BackgroundColor(BUTTON_COLOR),
        children![label(text, 16.0, HINT_COLOR)],
    )
}

/// A square [`menu_button`] for a single character, such as "+".
pub fn small_button(action: MenuButton, text: &str) -> impl Bundle {
    button(action, text, 48.0, BUTTON_FONT_SIZE)
}

/// A [`menu_button`] only as wide as `widest_text` needs, the longest text it ever shows, so
/// switching between texts (such as "Copy" and "Copied!") never moves what's around it.
pub fn fitted_button(action: MenuButton, text: &str, widest_text: &str) -> impl Bundle {
    let text_width = text_slot_width(widest_text.chars().count(), BUTTON_FONT_SIZE);
    button(
        action,
        text,
        text_width + 2.0 * FITTED_BUTTON_PADDING,
        BUTTON_FONT_SIZE,
    )
}

/// A small square button showing `icon` (a white image, on the button's colour), that does
/// `action`. Give it a `Node` of its own (from [`icon_button_node`]) to place it.
pub fn icon_button(action: MenuButton, icon: Handle<Image>) -> impl Bundle {
    (
        action,
        Button,
        Hovered::default(),
        TabIndex(0),
        UiTransform::default(),
        BackgroundColor(BUTTON_COLOR),
        children![(
            ImageNode::new(icon),
            Node {
                width: px(ICON_SIZE),
                height: px(ICON_SIZE),
                ..default()
            },
        )],
    )
}

/// The size and shape of an [`icon_button`].
pub fn icon_button_node() -> Node {
    Node {
        width: px(ICON_BUTTON_SIZE),
        height: px(ICON_BUTTON_SIZE),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        border_radius: BorderRadius::all(px(6)),
        ..default()
    }
}

/// A narrower [`menu_button`] with smaller text, for one binding on the Controls screen. It starts
/// empty: the screen fills its text in.
pub fn control_button(action: MenuButton) -> impl Bundle {
    button(action, "", CONTROL_BUTTON_WIDTH, 18.0)
}

/// A button in a vertical list to pick one from, with its text on the left and room for text
/// `text_width` pixels wide. It has a border to outline the picked one with, clear until then.
pub fn list_button(action: MenuButton, text: &str, text_width: f32, text_size: f32) -> impl Bundle {
    (
        action,
        Button,
        Hovered::default(),
        TabIndex(0),
        UiTransform::default(),
        Node {
            border: px(2).all(),
            padding: UiRect::horizontal(px(FITTED_BUTTON_PADDING)),
            justify_content: JustifyContent::FlexStart,
            ..button_node(text_width + 2.0 * FITTED_BUTTON_PADDING, 40.0)
        },
        BackgroundColor(BUTTON_COLOR),
        BorderColor::all(Color::NONE),
        children![(label(text, text_size, Color::WHITE), TextLayout::no_wrap())],
    )
}

/// The size and shape of a button with text in it: `min_width` wide, or wider if its text needs it,
/// so text never sticks out of its button.
fn button_node(min_width: f32, height: f32) -> Node {
    Node {
        min_width: px(min_width),
        height: px(height),
        padding: UiRect::horizontal(px(BUTTON_PADDING - 2.0)),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        border: px(2).all(),
        border_radius: BorderRadius::all(px(6)),
        ..default()
    }
}

/// A button at least `min_width` wide, with text `text_size` pixels high. Prefer one of the sizes
/// above where one fits.
pub fn button(action: MenuButton, text: &str, min_width: f32, text_size: f32) -> impl Bundle {
    styled_button(action, text, min_width, text_size, ButtonStyle::Secondary)
}

/// Like [`button`], with an explicit [`ButtonStyle`] emphasis variant.
pub fn styled_button(
    action: MenuButton,
    text: &str,
    min_width: f32,
    text_size: f32,
    style: ButtonStyle,
) -> impl Bundle {
    let (normal, ..) = style.colors();
    (
        action,
        style,
        Button,
        Hovered::default(),
        // Reachable with `Tab`; `Enter` presses the focused button.
        TabIndex(0),
        UiTransform::default(),
        button_node(min_width, 48.0),
        BackgroundColor(normal),
        BorderColor::all(style.idle_outline()),
        children![label(text, text_size, Color::WHITE)],
    )
}

/// A one-line text field holding `text`, at most `max_characters` long, about `visible_width`
/// characters wide.
pub fn text_field(text: String, max_characters: usize, visible_width: f32) -> impl Bundle {
    (
        TextInput,
        // Clicking only gives keyboard focus to entities with a `TabIndex` (Bevy's
        // `PointerFocusPlugin`). Without it, a field can only be focused by `AutoFocus`.
        TabIndex(0),
        EditableText {
            max_characters: Some(max_characters),
            visible_width: Some(visible_width),
            ..EditableText::new(text)
        },
        TextFont {
            font_size: FontSize::Px(24.0),
            ..default()
        },
        TextLayout::no_wrap(),
        TextCursorStyle::default(),
        Node {
            padding: UiRect::axes(px(10), px(10)),
            border: px(2).all(),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        BorderColor::all(HINT_COLOR),
        BackgroundColor(BUTTON_COLOR),
    )
}

/// A one-line status or hint text that keeps its height while empty, so text appearing or
/// disappearing never moves what's around it.
pub fn status_line(text: impl Into<String>, color: Color) -> impl Bundle {
    (
        label(text, STATUS_FONT_SIZE, color),
        Node {
            min_height: px(STATUS_FONT_SIZE * LINE_HEIGHT),
            ..default()
        },
    )
}

/// The row node every player row is built in.
fn player_row_node() -> Node {
    Node {
        column_gap: px(10),
        align_items: AlignItems::Center,
        ..default()
    }
}

/// The square of a player's colour at the start of their row.
fn player_swatch(color: u8) -> impl Bundle {
    (
        Node {
            width: px(ROW_SWATCH_SIZE),
            height: px(ROW_SWATCH_SIZE),
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(player_color(color)),
    )
}

/// Medal accent colour for 1st, 2nd, and 3rd place on the results screen and in standings.
pub fn medal_color(place: u32) -> Color {
    match place {
        1 => Color::srgb(1.0, 0.85, 0.35),
        2 => Color::srgb(0.82, 0.86, 0.92),
        3 => Color::srgb(0.88, 0.58, 0.36),
        _ => Color::WHITE,
    }
}

/// A placement or standings row with medal-tinted text for top 3 and a subtle highlighted pill
/// when `is_you` is true (with matching transparent padding on other rows so every row aligns).
pub fn ranked_player_row(place: u32, text: &str, color: u8, is_you: bool) -> impl Bundle {
    let accent = player_color(color);
    let bg = if is_you {
        Color::srgba(1.0, 1.0, 1.0, 0.09)
    } else {
        Color::NONE
    };
    let border_color = if is_you { accent } else { Color::NONE };
    (
        Node {
            column_gap: px(10),
            align_items: AlignItems::Center,
            padding: UiRect::axes(px(10), px(4)),
            border: UiRect::left(px(3)),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        BackgroundColor(bg),
        BorderColor::all(border_color),
        children![
            player_swatch(color),
            label(text.to_string(), ROW_FONT_SIZE, medal_color(place)),
        ],
    )
}

/// A player's row: a square of their colour, then their name.
pub fn player_row(text: &str, color: u8) -> impl Bundle {
    (
        player_row_node(),
        children![
            player_swatch(color),
            label(text.to_string(), ROW_FONT_SIZE, Color::WHITE),
        ],
    )
}

/// A [`player_row`] reading "`text` — `end`", with `end` in a slot `end_width` pixels wide so the
/// row keeps its width when `end` changes (see [`text_slot_width`]).
pub fn player_row_ending(text: &str, color: u8, end: &str, end_width: f32) -> impl Bundle {
    player_row_ending_colored(text, color, end, Color::WHITE, end_width)
}

/// Like [`player_row_ending`], colouring `end` with `end_color`.
pub fn player_row_ending_colored(
    text: &str,
    color: u8,
    end: &str,
    end_color: Color,
    end_width: f32,
) -> impl Bundle {
    (
        player_row_node(),
        children![
            player_swatch(color),
            (
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    (
                        label(format!("{text} — "), ROW_FONT_SIZE, Color::WHITE),
                        TextLayout::no_wrap(),
                    ),
                    (
                        label(end.to_string(), ROW_FONT_SIZE, end_color),
                        Node {
                            min_width: px(end_width),
                            ..default()
                        },
                        TextLayout::new(Justify::Left, LineBreak::NoWrap),
                    ),
                ],
            ),
        ],
    )
}

/// What a list of rows shows, and which list entity it was built in. Keep one in a `Local` per
/// list, and pass it to [`show_rows`] (rows of `(text, colour)`, the default) or
/// [`show_rows_with`].
pub struct ShownRows<R = (String, u8)>(Option<(Entity, Vec<R>)>);

impl<R> Default for ShownRows<R> {
    fn default() -> Self {
        Self(None)
    }
}

/// Rebuild `list` with one [`player_row`] per `(text, colour)` in `rows`, unless it already shows
/// them. A screen spawned again gets a new list, which is always filled.
pub fn show_rows(
    list: Entity,
    rows: Vec<(String, u8)>,
    shown: &mut ShownRows,
    commands: &mut Commands,
) {
    show_rows_with(list, rows, shown, commands, |list, (text, color)| {
        list.with_child(player_row(text, *color));
    });
}

/// Like [`show_rows`], for any kind of row: `spawn_row` adds one row to `list`.
pub fn show_rows_with<R: PartialEq>(
    list: Entity,
    rows: Vec<R>,
    shown: &mut ShownRows<R>,
    commands: &mut Commands,
    spawn_row: impl Fn(&mut EntityCommands, &R),
) {
    if shown
        .0
        .as_ref()
        .is_some_and(|(shown_list, shown_rows)| *shown_list == list && *shown_rows == rows)
    {
        return;
    }
    let mut list_commands = commands.entity(list);
    list_commands.despawn_children();
    for row in &rows {
        spawn_row(&mut list_commands, row);
    }
    shown.0 = Some((list, rows));
}

/// A line counting down the seconds until the screen moves on: "{prefix} {seconds}…". The host
/// decides when that happens; this is only this app's estimate, started when the screen appeared.
#[derive(Component)]
pub struct Countdown {
    timer: Timer,
    prefix: &'static str,
    /// Shown instead of the seconds, for when the screen stays up for another reason.
    pub instead: Option<String>,
}

impl Countdown {
    /// Count down from the start again, for when the host restarts its timer.
    pub fn restart(&mut self) {
        self.timer.reset();
    }

    /// Switch to a new duration and prefix (e.g. when a screen moves from voting to starting).
    pub fn reset_to(&mut self, duration: Duration, prefix: &'static str) {
        self.timer = Timer::new(duration, TimerMode::Once);
        self.prefix = prefix;
    }

    /// How long is left.
    #[cfg(test)]
    pub fn remaining(&self) -> Duration {
        self.timer.remaining()
    }

    pub(super) fn tick(&mut self, delta: Duration) {
        self.timer.tick(delta);
    }
}

/// A [`Countdown`] from `duration`.
pub fn countdown(duration: Duration, prefix: &'static str) -> impl Bundle {
    (
        Countdown {
            timer: Timer::new(duration, TimerMode::Once),
            prefix,
            instead: None,
        },
        label("", 20.0, HINT_COLOR),
    )
}

/// Shows how many players have voted to skip a waiting screen, and which key/button votes.
#[derive(Component)]
pub struct SkipHint;

/// A [`SkipHint`] line placed under a waiting screen's [`countdown`].
pub fn skip_hint() -> impl Bundle {
    (SkipHint, label("", 16.0, HINT_COLOR))
}

/// What a [`SkipHint`] shows: whether this player already voted, and how many of `total` players
/// have agreed so far.
pub fn skip_hint_label_for(
    voted: bool,
    agreed: usize,
    total: usize,
    device: InputDevice,
) -> String {
    let button = match device {
        InputDevice::KeyboardMouse => "Space",
        InputDevice::Gamepad => "A",
    };
    if voted {
        format!("Ready to skip ({agreed}/{total})")
    } else if agreed > 0 {
        format!("{button} to skip ({agreed}/{total})")
    } else {
        format!("{button} to skip")
    }
}

#[cfg(test)]
pub fn skip_hint_label(voted: bool, agreed: usize, total: usize) -> String {
    skip_hint_label_for(voted, agreed, total, InputDevice::KeyboardMouse)
}

/// Pressing `Space`, `Enter`, or gamepad `A` (`South`) on a waiting screen votes to skip it.
pub(super) fn vote_skip_on_input(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    hints: Query<&Node, With<SkipHint>>,
    votes: Option<Single<&SkipVotes>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    if !hints.iter().any(|node| node.display != Display::None) {
        return;
    }
    let pressed = keys.any_just_pressed([KeyCode::Space, KeyCode::Enter])
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::South));
    if !pressed {
        return;
    }
    let already_voted =
        votes.is_some_and(|votes| local_peer_id(&clients).is_some_and(|you| votes.contains(you)));
    if !already_voted {
        commands.queue(VoteSkip);
    }
}

/// Keep every [`SkipHint`] in sync with the host's [`SkipVotes`].
pub(super) fn update_skip_hints(
    device: Option<Res<InputDevice>>,
    votes: Option<Single<&SkipVotes>>,
    players: Query<&Player>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut hints: Query<(&mut Text, &mut TextColor), With<SkipHint>>,
) {
    let total = players.iter().len();
    let you = local_peer_id(&clients);
    let (voted, agreed) = match votes {
        Some(votes) => (
            you.is_some_and(|you| votes.contains(you)),
            votes
                .voters
                .iter()
                .filter(|id| players.iter().any(|player| player.id == **id))
                .count(),
        ),
        None => (false, 0),
    };
    let shown = skip_hint_label_for(
        voted,
        agreed,
        total,
        device.as_deref().copied().unwrap_or_default(),
    );
    let color = if voted { Color::WHITE } else { HINT_COLOR };
    for (mut text, mut text_color) in &mut hints {
        if text.0 != shown {
            text.0.clone_from(&shown);
        }
        text_color.set_if_neq(TextColor(color));
    }
}

pub(super) fn update_countdowns(
    time: Res<Time>,
    mut countdowns: Query<(&mut Countdown, &mut Text)>,
) {
    for (mut countdown, mut text) in &mut countdowns {
        countdown.tick(time.delta());
        let shown = countdown.instead.clone().unwrap_or_else(|| {
            format!(
                "{} {}...",
                countdown.prefix,
                countdown.timer.remaining_secs().ceil().max(1.0)
            )
        });
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

type ButtonLook = (
    Entity,
    &'static Hovered,
    Has<Pressed>,
    Has<InteractionDisabled>,
    Option<&'static ButtonStyle>,
    &'static mut BackgroundColor,
    Option<&'static mut BorderColor>,
    Option<&'static mut UiTransform>,
);

/// Buttons light up when hovered, or when reached with `Tab` (focus from the keyboard is
/// "visible"; focus from a click isn't, so a clicked button doesn't stay lit).
/// A centred column holding what `content` spawns, that scrolls up and down once it's taller than
/// the room it gets. Put it in a column between things that must stay on screen (a title, a Back
/// button) and give those `flex_shrink: 0`: it shrinks to the room they leave, and they don't
/// scroll. What `content` spawns never shrinks: it scrolls instead.
///
/// It scrolls with the mouse wheel, by dragging the thin scrollbar on its right (shown only while
/// something is cut off, see [`show_scrollbars_when_needed`]), and to whatever `Tab` or a gamepad
/// focuses in it (see [`scroll_focus_into_view`]).
pub fn scroll_column(
    row_gap: f32,
    content: impl FnOnce(&mut ChildSpawner) + Send + Sync + 'static,
) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            // Lets it shrink below its content's height when the window is short.
            min_height: px(0),
            ..default()
        },
        Children::spawn(SpawnWith(move |frame: &mut ChildSpawner| {
            let area = frame
                .spawn((
                    ScrollArea,
                    Node {
                        flex_direction: FlexDirection::Column,
                        min_height: px(0),
                        padding: UiRect::horizontal(px(SCROLLBAR_WIDTH + SCROLLBAR_ROOM)),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                ))
                .with_children(|area| {
                    // Keeps its whole height, so what doesn't fit overflows to be scrolled to.
                    area.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(row_gap),
                        flex_shrink: 0.0,
                        ..default()
                    })
                    .with_children(content);
                })
                .id();
            frame.spawn(column_scrollbar(area, 0.0));
        })),
    )
}

/// A thin scrollbar for `area`, a [`ScrollArea`] that fills the node this is spawned in. It's as
/// tall as that node and `gap` pixels to the right of its content, or inside its right edge if
/// `gap` is 0. It takes no room in the layout.
pub fn column_scrollbar(area: Entity, gap: f32) -> impl Bundle {
    let right = if gap > 0.0 {
        -(gap + SCROLLBAR_WIDTH)
    } else {
        0.0
    };
    (
        ColumnScrollbar,
        Scrollbar::new(area, ControlOrientation::Vertical, SCROLLBAR_MIN_THUMB),
        Node {
            position_type: PositionType::Absolute,
            top: px(0),
            bottom: px(0),
            right: px(right),
            width: px(SCROLLBAR_WIDTH),
            ..default()
        },
        Visibility::Hidden,
        children![(
            Hovered::default(),
            BackgroundColor(SCROLLBAR_COLOR),
            ScrollbarThumb {
                border_radius: BorderRadius::all(px(SCROLLBAR_WIDTH / 2.0)),
                border: UiRect::ZERO,
            },
        )],
    )
}

/// Fades out the bottom `height` pixels of `area`, a [`ScrollArea`] that fills the node this is
/// spawned in, while there's more to scroll down to. Spawn it after `area`, to be drawn over it.
/// Clicks and the mouse wheel go through it.
pub fn scroll_fade(area: Entity, height: f32) -> impl Bundle {
    (
        ScrollFade { area, height },
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            bottom: px(0),
            height: px(height),
            ..default()
        },
        fade_gradient(0.0),
    )
}

/// From clear at the top to [`FADE_COLOR`] at the bottom, `strength` (0 to 1) opaque.
fn fade_gradient(strength: f32) -> BackgroundGradient {
    LinearGradient::to_bottom(vec![
        ColorStop::auto(FADE_COLOR.with_alpha(0.0)),
        ColorStop::auto(FADE_COLOR.with_alpha(strength)),
    ])
    .into()
}

/// Whether a scroll box laid out as `area` has content cut off, so it can scroll.
pub fn can_scroll(area: &ComputedNode) -> bool {
    // Physical pixels: half a pixel of rounding isn't worth a scrollbar.
    area.content_size().y - area.size().y > 0.5
}

/// How far down a scroll box laid out as `area` can scroll in all, in logical pixels.
fn scroll_range(area: &ComputedNode) -> f32 {
    ((area.content_size().y - area.size().y) * area.inverse_scale_factor).max(0.0)
}

/// Fade each [`ScrollFade`] away over the last stretch of its box, so nothing covers the end.
pub(super) fn update_scroll_fades(
    mut fades: Query<(&ScrollFade, &mut BackgroundGradient)>,
    areas: Query<(&ComputedNode, &ScrollPosition)>,
) {
    for (fade, mut gradient) in &mut fades {
        let left_to_scroll = areas
            .get(fade.area)
            .map_or(0.0, |(area, scrolled)| scroll_range(area) - scrolled.y);
        gradient.set_if_neq(fade_gradient(
            (left_to_scroll / fade.height).clamp(0.0, 1.0),
        ));
    }
}

/// Show each [`column_scrollbar`] only while its box has more than fits: with nothing to scroll,
/// the thumb would fill the whole bar.
pub(super) fn show_scrollbars_when_needed(
    mut scrollbars: Query<(&Scrollbar, &mut Visibility), With<ColumnScrollbar>>,
    areas: Query<&ComputedNode>,
) {
    for (scrollbar, mut visibility) in &mut scrollbars {
        let needed = areas.get(scrollbar.target).is_ok_and(can_scroll);
        visibility.set_if_neq(if needed {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Scrollbar thumbs light up while hovered or dragged.
pub(super) fn style_scrollbar_thumbs(
    mut thumbs: Query<(&Hovered, &ScrollbarDragState, &mut BackgroundColor), With<ScrollbarThumb>>,
) {
    for (hovered, drag, mut background) in &mut thumbs {
        let color = if hovered.get() || drag.dragging {
            SCROLLBAR_ACTIVE_COLOR
        } else {
            SCROLLBAR_COLOR
        };
        background.set_if_neq(BackgroundColor(color));
    }
}

/// When `Tab` or a gamepad moves keyboard focus to something scrolled out of sight in a
/// [`ScrollArea`](bevy::ui_widgets::ScrollArea), such as a minigame tile in the lobby, scroll it
/// into view, and out from under a [`ScrollFade`]. Bevy doesn't do this by itself. Clicks are left
/// alone: what's clicked is in view.
pub(super) fn scroll_focus_into_view(
    focus: Res<InputFocus>,
    focus_visible: Res<InputFocusVisible>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    parents: Query<&ChildOf>,
    fades: Query<&ScrollFade>,
    mut scrolled: Query<&mut ScrollPosition>,
    mut commands: Commands,
) {
    if !focus.is_changed() || !focus_visible.0 {
        return;
    }
    let Some((entity, (node, at))) = focus.get().and_then(|e| Some((e, nodes.get(e).ok()?))) else {
        return;
    };
    let bottom = |node: &ComputedNode, at: &UiGlobalTransform| {
        (at.translation.y + node.size().y / 2.0) * node.inverse_scale_factor
    };
    let fade = parents
        .iter_ancestors(entity)
        .find_map(|ancestor| fades.iter().find(|fade| fade.area == ancestor));
    if let Some(fade) = fade
        && let Ok((area, area_at)) = nodes.get(fade.area)
        && let Ok(mut position) = scrolled.get_mut(fade.area)
    {
        let covered = bottom(node, at) - (bottom(area, area_at) - fade.height);
        // Less is only rounding.
        if covered > 1.0 {
            position.y = (position.y + covered).min(scroll_range(area));
            return;
        }
    }
    commands.trigger(ScrollIntoView { entity });
}

/// How quickly menu button colours and hover/press scales interpolate per second.
const BUTTON_JUICE_RATE: f32 = 18.0;
const BUTTON_HOVER_SCALE: f32 = 1.04;
const BUTTON_PRESS_SCALE: f32 = 0.97;

pub(super) fn style_buttons(
    time: Option<Res<Time<Real>>>,
    mut buttons: Query<ButtonLook, With<MenuButton>>,
    focus: Res<InputFocus>,
    focus_visible: Res<InputFocusVisible>,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    let blend = if dt > 0.0 {
        1.0 - (-BUTTON_JUICE_RATE * dt).exp()
    } else {
        1.0
    };
    for (entity, hovered, pressed, disabled, style, mut background, border, transform) in
        &mut buttons
    {
        let tabbed_to = focus_visible.0 && focus.get() == Some(entity);
        let (normal, hovered_color, pressed_color, disabled_color) =
            style.copied().unwrap_or_default().colors();
        let target_color = match (disabled, pressed, hovered.get() || tabbed_to) {
            (true, _, _) => disabled_color,
            (false, true, _) => pressed_color,
            (false, false, true) => hovered_color,
            (false, false, false) => normal,
        };
        let next_color = if blend >= 1.0 {
            target_color
        } else {
            let cur = background.0.to_linear();
            let dst = target_color.to_linear();
            let mixed = cur.mix(&dst, blend);
            if (mixed.red - dst.red).abs()
                + (mixed.green - dst.green).abs()
                + (mixed.blue - dst.blue).abs()
                + (mixed.alpha - dst.alpha).abs()
                < 1e-3
            {
                target_color
            } else {
                Color::LinearRgba(mixed)
            }
        };
        background.set_if_neq(BackgroundColor(next_color));

        if let Some(mut transform) = transform {
            let target_scale = match (disabled, pressed, hovered.get() || tabbed_to) {
                (false, true, _) => BUTTON_PRESS_SCALE,
                (false, false, true) => BUTTON_HOVER_SCALE,
                (true, _, _) | (false, false, false) => 1.0,
            };
            let current = transform.scale.x;
            let next_scale = if blend >= 1.0 || (current - target_scale).abs() < 1e-3 {
                target_scale
            } else {
                current.lerp(target_scale, blend)
            };
            let target_vec = Vec2::splat(next_scale);
            if transform.scale != target_vec {
                transform.scale = target_vec;
            }
        }

        // Only touch borders on buttons that opt into `ButtonStyle` so custom-bordered buttons
        // (such as `list_button` on Controls or `BetCard` on NextMatch) keep their own outlines.
        if let Some(style) = style
            && let Some(mut border) = border
        {
            let outline = if disabled {
                Color::NONE
            } else if tabbed_to {
                Color::WHITE
            } else if hovered.get() {
                Color::srgba(1.0, 1.0, 1.0, 0.35)
            } else {
                style.idle_outline()
            };
            border.set_if_neq(BorderColor::all(outline));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use bevy::app::{HierarchyPropagatePlugin, PropagateSet};
    use bevy::camera::{ComputedCameraValues, RenderTargetInfo, Viewport};
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use bevy::text::RemSize;
    use bevy::transform::systems::StaticTransformOptimizations;
    use bevy::ui::ui_surface::UiSurface;
    use bevy::ui::update::propagate_ui_target_cameras;
    use bevy::ui::widget::{measure_text_system, text_system};
    use bevy::ui::{
        ComputedUiRenderTargetInfo, ComputedUiTargetCamera, UiGlobalTransform,
        sync_font_size_to_em_size, ui_layout_system,
    };
    use bevy::ui_widgets::ScrollArea;

    use super::{
        ColumnScrollbar, ScrollFade, ShownRows, can_scroll, control_button, corner_button,
        destructive_button, fitted_button, menu_button, primary_button, primary_wide_button,
        scroll_column, show_rows, show_scrollbars_when_needed, skip_hint_label, small_button,
        update_menu_button,
    };
    use crate::menu::MenuButton;

    /// An app that lays out UI on a `width` × `height` pixel window, set up as Bevy's own layout
    /// tests do. It has no fonts, so these tests use boxes of a set size rather than text.
    pub(in crate::menu) fn layout_app(width: u32, height: u32) -> App {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            HierarchyPropagatePlugin::<ComputedUiTargetCamera>::new(PostUpdate),
            HierarchyPropagatePlugin::<ComputedUiRenderTargetInfo>::new(PostUpdate),
        ));
        app.init_resource::<UiScale>()
            .init_resource::<UiSurface>()
            .init_resource::<bevy::text::TextPipeline>()
            .init_resource::<bevy::text::FontCx>()
            .init_resource::<RemSize>()
            .init_resource::<bevy::text::ScaleCx>()
            .init_resource::<StaticTransformOptimizations>();
        app.add_systems(
            PostUpdate,
            (
                ApplyDeferred,
                propagate_ui_target_cameras,
                sync_font_size_to_em_size,
                ui_layout_system,
            )
                .chain(),
        );
        app.configure_sets(
            PostUpdate,
            PropagateSet::<ComputedUiTargetCamera>::default()
                .after(propagate_ui_target_cameras)
                .before(ui_layout_system),
        );
        app.configure_sets(
            PostUpdate,
            PropagateSet::<ComputedUiRenderTargetInfo>::default()
                .after(propagate_ui_target_cameras)
                .before(ui_layout_system),
        );
        let size = UVec2::new(width, height);
        app.world_mut().spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(RenderTargetInfo {
                        physical_size: size,
                        scale_factor: 1.0,
                    }),
                    ..default()
                },
                viewport: Some(Viewport {
                    physical_size: size,
                    ..default()
                }),
                ..default()
            },
        ));
        app
    }

    /// Like [`layout_app`], with the real UI font loaded and Bevy's text measurement systems wired
    /// in so tests can assert exact laid-out positions as text changes.
    pub(in crate::menu) fn text_layout_app(width: u32, height: u32) -> App {
        let mut app = layout_app(width, height);
        app.add_plugins((AssetPlugin::default(), bevy::text::TextPlugin))
            .init_asset::<Image>()
            .init_asset::<TextureAtlasLayout>()
            .add_systems(PreStartup, crate::menu::use_ui_font)
            .add_systems(
                PostUpdate,
                measure_text_system
                    .after(bevy::text::detect_text_needs_rerender)
                    .after(sync_font_size_to_em_size)
                    .before(ui_layout_system),
            )
            .add_systems(PostUpdate, text_system.after(ui_layout_system));
        app
    }

    /// Panics unless every non-empty text has been measured, which [`text_layout_app`] needs the
    /// font for. Without it every text is 0×0 and nothing ever moves, whatever the layout.
    pub(in crate::menu) fn assert_text_measured(world: &mut World) {
        let unmeasured: Vec<String> = world
            .query::<(&Text, &ComputedNode)>()
            .iter(world)
            .filter(|(text, node)| !text.0.is_empty() && node.size().x <= 0.0)
            .map(|(text, _)| text.0.clone())
            .collect();
        assert!(
            unmeasured.is_empty(),
            "font must measure text: {unmeasured:?}"
        );
    }

    /// How opaque the only [`ScrollFade`]'s bottom edge is.
    pub(in crate::menu) fn fade_strength(world: &mut World) -> f32 {
        let gradient = world
            .query_filtered::<&BackgroundGradient, With<ScrollFade>>()
            .single(world)
            .unwrap();
        let [Gradient::Linear(LinearGradient { stops, .. })] = gradient.0.as_slice() else {
            panic!("expected one linear gradient, got {gradient:?}");
        };
        stops.last().unwrap().color.alpha()
    }

    /// Panics unless every [`MenuButton`] is at least as wide as each text directly in it.
    pub(in crate::menu) fn assert_texts_fit_their_buttons(world: &mut World) {
        assert_text_measured(world);
        let mut buttons = world.query_filtered::<(&ComputedNode, &Children), With<MenuButton>>();
        let mut checked = 0;
        for (button, children) in buttons.iter(world) {
            for child in children.iter() {
                let (Some(text), Some(node)) =
                    (world.get::<Text>(child), world.get::<ComputedNode>(child))
                else {
                    continue;
                };
                let (text_width, button_width) = (node.size().x, button.size().x);
                assert!(
                    text_width <= button_width,
                    "{:?} is {text_width} wide, in a button {button_width} wide",
                    text.0
                );
                checked += 1;
            }
        }
        assert!(checked > 0, "no buttons with text to check");
    }

    #[test]
    fn every_kind_of_button_grows_to_fit_long_text() {
        const LONG: &str = "ALabelMuchLongerThanAnyButtonWasMadeFor";
        let action = MenuButton::Quit;
        let mut app = text_layout_app(1280, 720);
        app.world_mut().spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                ..default()
            },
            children![
                menu_button(action, LONG),
                primary_button(action, LONG),
                destructive_button(action, LONG),
                primary_wide_button(action, LONG),
                update_menu_button(action, LONG),
                corner_button(action, LONG, 100.0),
                small_button(action, LONG),
                fitted_button(action, LONG, LONG),
                (control_button(action), LongLabel),
            ],
        ));
        let control = app
            .world_mut()
            .query_filtered::<&Children, With<LongLabel>>()
            .single(app.world())
            .unwrap()[0];
        app.world_mut().get_mut::<Text>(control).unwrap().0 = LONG.into();
        app.update();
        assert_texts_fit_their_buttons(app.world_mut());
    }

    /// The [`control_button`] given its text after it's spawned, as the Controls screen does.
    #[derive(Component)]
    struct LongLabel;

    /// The button under a [`scroll_column`] that must stay in view.
    #[derive(Component)]
    struct Below;

    /// A screen like the Controls screen, on a window `height` pixels tall: a title, a
    /// [`scroll_column`] of twelve 30-pixel rows (448 pixels in all), and a button under it.
    fn screen_on_window(height: u32) -> App {
        let mut app = layout_app(1000, height);
        app.world_mut().spawn((
            Node {
                // Over the rest of the menu, as the Controls screen is.
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(8),
                padding: UiRect::vertical(px(24)),
                ..default()
            },
            children![
                Node {
                    width: px(200),
                    height: px(50),
                    flex_shrink: 0.0,
                    ..default()
                },
                scroll_column(8.0, |list| {
                    for _ in 0..12 {
                        list.spawn(Node {
                            width: px(300),
                            height: px(30),
                            ..default()
                        });
                    }
                }),
                (
                    Below,
                    Node {
                        width: px(100),
                        height: px(40),
                        flex_shrink: 0.0,
                        ..default()
                    },
                ),
            ],
        ));
        app.update();
        app.world_mut()
            .run_system_once(show_scrollbars_when_needed)
            .unwrap();
        app
    }

    fn scroll_area(app: &mut App) -> ComputedNode {
        *app.world_mut()
            .query_filtered::<&ComputedNode, With<ScrollArea>>()
            .single(app.world())
            .unwrap()
    }

    fn scrollbar_shown(app: &mut App) -> bool {
        *app.world_mut()
            .query_filtered::<&Visibility, With<ColumnScrollbar>>()
            .single(app.world())
            .unwrap()
            != Visibility::Hidden
    }

    #[test]
    fn a_scroll_column_shrinks_to_fit_a_short_window_and_scrolls() {
        let mut app = screen_on_window(300);
        let area = scroll_area(&mut app);
        // 300 - 48 padding - 50 title - 40 button - 2 gaps of 8.
        assert_eq!(area.size().y, 146.0);
        // Every row keeps its height, to be scrolled to.
        assert_eq!(area.content_size().y, 448.0);
        assert!(can_scroll(&area), "{area:?}");
        assert!(scrollbar_shown(&mut app));

        // The button under it is still on the window.
        let (button, at) = app
            .world_mut()
            .query_filtered::<(&ComputedNode, &UiGlobalTransform), With<Below>>()
            .single(app.world())
            .unwrap();
        let bottom = at.translation.y + button.size().y / 2.0;
        assert!(bottom <= 300.0, "the button's bottom is at {bottom}");
    }

    #[test]
    fn a_scroll_column_that_fits_shows_everything_and_no_scrollbar() {
        let mut app = screen_on_window(800);
        let area = scroll_area(&mut app);
        assert_eq!(area.size().y, 448.0);
        assert!(!can_scroll(&area), "{area:?}");
        assert!(!scrollbar_shown(&mut app));
    }

    #[test]
    fn skip_hint_shows_prompt_then_vote_progress() {
        use super::skip_hint_label_for;
        use crate::controls::InputDevice;

        assert_eq!(skip_hint_label(false, 0, 3), "Space to skip");
        assert_eq!(skip_hint_label(false, 1, 3), "Space to skip (1/3)");
        assert_eq!(skip_hint_label(true, 2, 3), "Ready to skip (2/3)");
        assert_eq!(
            skip_hint_label_for(false, 0, 3, InputDevice::Gamepad),
            "A to skip"
        );
        assert_eq!(
            skip_hint_label_for(false, 1, 3, InputDevice::Gamepad),
            "A to skip (1/3)"
        );
    }

    fn fill(world: &mut World, list: Entity, rows: &[&str], shown: &mut ShownRows) {
        let rows = rows.iter().map(|text| (text.to_string(), 0)).collect();
        show_rows(list, rows, shown, &mut world.commands());
        world.flush();
    }

    fn row_count(world: &World, list: Entity) -> usize {
        world
            .get::<Children>(list)
            .map_or(0, |children| children.len())
    }

    #[test]
    fn a_new_list_gets_the_same_rows_again() {
        let mut world = World::new();
        let mut shown = ShownRows::default();
        let first = world.spawn_empty().id();
        fill(&mut world, first, &["Ada", "Bo"], &mut shown);
        assert_eq!(row_count(&world, first), 2);

        // The screen goes away and comes back with the same players.
        world.despawn(first);
        let second = world.spawn_empty().id();
        fill(&mut world, second, &["Ada", "Bo"], &mut shown);
        assert_eq!(row_count(&world, second), 2);
    }
}
