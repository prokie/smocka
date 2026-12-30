//! The title screen: the player's name, hosting, playing alone with bots, joining an address, and
//! why the last session ended.

use bevy::app::OnAppExitSystems;
use bevy::ecs::error::warn;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Button, ScrollArea};

use super::MenuButton;
use super::widgets::{
    BUTTON_COLOR, ERROR_COLOR, HINT_COLOR, PRIMARY_BUTTON_COLOR, corner_button, destructive_button,
    label, menu_button, primary_button, primary_wide_button, screen, status_line, text_field,
    update_menu_button,
};
use crate::app_state::{AppState, CONNECT_FAILED_MESSAGE, SessionEndReason};
use crate::config::network::VERSION;
use crate::network::{
    DiscoveredLanGame, JoinRoomSession, JoinSession, JoinTarget, LanGames, parse_join_target,
};
use crate::profile::{LastAddress, LocalProfile, MAX_NAME_CHARS, clean_name};
use crate::updater::{self, Downloaded, UpdateInstallThread, UpdateSettings, UpdateState};

/// Main menu screen, profile persistence, and GitHub update checks.
pub(super) struct MainMenuPlugin;

impl Plugin for MainMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NameEdited>();
        app.add_systems(Startup, updater::remove_abandoned_downloads);
        app.add_systems(
            OnEnter(AppState::MainMenu),
            (spawn_main_menu, updater::check_on_main_menu),
        );
        app.add_systems(OnExit(AppState::MainMenu), save_profile);
        // Quitting (the Quit button or closing the window) never leaves the main menu, so save a
        // new name on the way out too. Runs after the window's own exit systems, which send
        // `AppExit` in `Last`.
        app.add_systems(
            Last,
            save_profile
                .in_set(OnAppExitSystems)
                .run_if(on_message::<AppExit>),
        );
        app.add_systems(
            Update,
            (
                (
                    join_on_enter.run_if(address_input_focused),
                    sync_address_placeholder,
                    show_session_end_reason,
                    sync_lan_games_ui,
                    sync_update_ui,
                    sync_update_progress_bar,
                    follow_name_input,
                    updater::poll_update_install,
                )
                    .run_if(in_state(AppState::MainMenu)),
                updater::poll_update_check,
                save_update_settings.run_if(
                    resource_changed::<UpdateSettings>
                        .and_then(not(resource_added::<UpdateSettings>)),
                ),
            ),
        );
    }
}

/// Remember whether automatic update checks are on for the next launch. Separate from toggling,
/// so tests never touch the developer's settings file.
fn save_update_settings(settings: Res<UpdateSettings>) {
    settings.save();
}

/// The text field holding the address to join.
#[derive(Component)]
pub struct AddressInput;

/// Faint placeholder shown over [`AddressInput`] while it is empty.
#[derive(Component)]
struct AddressPlaceholder;

/// The text field holding this player's name, and the name it was last known to hold, to tell
/// when the player edits it.
#[derive(Component)]
pub struct NameInput(String);

/// Whether the player typed a new name since it was last saved. A name given with `--name` isn't
/// typed, so it isn't saved.
#[derive(Resource, Default)]
pub(super) struct NameEdited(bool);

/// The main menu line that explains what went wrong, if anything.
#[derive(Component)]
pub struct MenuMessage;

/// The main menu's `"Update to vX"` button, hidden until a newer release is found.
#[derive(Component)]
pub struct UpdateButton;

/// A bar behind [`UpdateButton`]'s caption, filling it from the left as the update downloads.
#[derive(Component)]
pub struct UpdateProgressBar;

/// Bytes in a megabyte, for showing a download's size.
const BYTES_PER_MB: u64 = 1024 * 1024;

/// Bottom-right toggle controlling whether the game checks GitHub for updates on launch.
#[derive(Component)]
pub struct UpdateCheckToggle;

/// Section holding discovered LAN games on the main menu (hidden when none are found).
#[derive(Component)]
pub struct LanGamesSection;

/// Column holding one clickable [`MenuButton::JoinLan`] button per discovered LAN host.
#[derive(Component)]
pub struct LanGamesList;

/// How many characters wide the address field is: the longest IPv4 address and port
/// (`255.255.255.255:65535`), and one more for the cursor after it.
const ADDRESS_VISIBLE_CHARS: f32 = 22.0;

/// Fixed width for [`UpdateCheckToggle`] so toggling `"On"` / `"Off"` never shifts it.
const UPDATE_TOGGLE_WIDTH: f32 = 200.0;

pub(super) fn spawn_main_menu(
    mut commands: Commands,
    reason: Res<SessionEndReason>,
    profile: Res<LocalProfile>,
    last_address: Res<LastAddress>,
    update_state: Option<Res<UpdateState>>,
    update_settings: Option<Res<UpdateSettings>>,
) {
    let state = update_state.map(|s| s.clone()).unwrap_or_default();
    let check_enabled = update_settings.is_none_or(|s| s.check_for_updates);
    let initial_message = main_menu_message(reason.0.as_deref(), &state);
    let update_button = commands
        .spawn((UpdateButton, update_menu_button(MenuButton::UpdateGame, "")))
        .id();
    // The button's first child, so it's drawn behind the caption.
    let progress_bar = commands.spawn(update_progress_bar()).id();
    commands.entity(update_button).insert_child(0, progress_bar);
    if state.available_release().is_none() {
        commands
            .entity(update_button)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.display = Display::None;
            });
    }
    let toggle_button = commands
        .spawn((
            UpdateCheckToggle,
            corner_button(
                MenuButton::ToggleUpdateChecks,
                update_check_toggle_label(check_enabled),
                UPDATE_TOGGLE_WIDTH,
            ),
        ))
        .id();
    commands
        .entity(toggle_button)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.right = px(12);
            node.bottom = px(12);
        });

    let root = commands
        .spawn((
            screen(AppState::MainMenu),
            children![
                label("SMOCKA", 64.0, Color::WHITE),
                label(format!("Version {VERSION}"), 16.0, HINT_COLOR),
            ],
        ))
        // The title screen shows the scene off instead of darkening it: it has little text.
        .insert(BackgroundColor(Color::NONE))
        .id();
    commands.entity(root).add_child(update_button);
    commands.entity(root).with_children(|screen| {
        screen.spawn((
            Node {
                column_gap: px(12),
                align_items: AlignItems::Center,
                ..default()
            },
            children![
                label("Name", 24.0, HINT_COLOR),
                (
                    NameInput(profile.name.clone()),
                    text_field(profile.name.clone(), MAX_NAME_CHARS, 12.0),
                ),
            ],
        ));
        // Side by side, as there's no room for another row in a 720-pixel-high window.
        screen.spawn((
            Node {
                column_gap: px(12),
                ..default()
            },
            children![
                primary_wide_button(MenuButton::Host, "Host game"),
                primary_wide_button(MenuButton::PlayWithBots, "Play with bots"),
            ],
        ));
        screen.spawn((
            Node {
                column_gap: px(12),
                align_items: AlignItems::Center,
                ..default()
            },
            children![
                (
                    Node {
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    children![
                        (
                            AddressInput,
                            text_field(last_address.0.clone(), 64, ADDRESS_VISIBLE_CHARS),
                            AutoFocus,
                        ),
                        (
                            AddressPlaceholder,
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                left: px(12),
                                ..default()
                            },
                            label("Code or host:port", 20.0, HINT_COLOR.with_alpha(0.55)),
                            if last_address.0.is_empty() {
                                Visibility::Inherited
                            } else {
                                Visibility::Hidden
                            },
                        ),
                    ],
                ),
                primary_button(MenuButton::Join, "Join"),
            ],
        ));
        screen.spawn((
            LanGamesSection,
            Node {
                display: Display::None,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            },
            children![
                label("LAN games", 16.0, HINT_COLOR),
                (
                    LanGamesList,
                    ScrollArea,
                    Node {
                        max_height: px(140),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(8),
                        ..default()
                    },
                ),
            ],
        ));
        screen.spawn(menu_button(MenuButton::Controls, "Controls"));
        screen.spawn(menu_button(MenuButton::Display, "Display"));
        screen.spawn(menu_button(MenuButton::Sound, "Sound"));
        screen.spawn(destructive_button(MenuButton::Quit, "Quit"));
        let initial_color = message_color(&initial_message);
        screen.spawn((MenuMessage, status_line(initial_message, initial_color)));
    });
    commands.entity(root).add_child(toggle_button);
}

/// Label for the bottom-right automatic update check toggle.
pub fn update_check_toggle_label(enabled: bool) -> &'static str {
    if enabled {
        "Update check: On"
    } else {
        "Update check: Off"
    }
}

/// Label and disabled state for the `"Update to vX"` button, or `None` when it should stay hidden.
/// While installing, the label says how much of the update has `downloaded`.
pub fn update_button_look(state: &UpdateState, downloaded: Downloaded) -> Option<(String, bool)> {
    match state {
        UpdateState::Idle | UpdateState::Checking | UpdateState::UpToDate => None,
        UpdateState::Available(release) | UpdateState::Failed { release, .. } => {
            Some((format!("Update to {}", release.tag), false))
        }
        UpdateState::Installing(_) => Some((updating_caption(downloaded), true)),
        UpdateState::Restarting(_) => Some(("Restarting...".into(), true)),
    }
}

/// `"Updating... 42%"`, or the megabytes so far while the download's size is unknown.
fn updating_caption(downloaded: Downloaded) -> String {
    match downloaded.percent() {
        Some(percent) => format!("Updating... {percent}%"),
        None if downloaded.bytes > 0 => {
            format!("Updating... {} MB", downloaded.bytes / BYTES_PER_MB)
        }
        None => "Updating...".into(),
    }
}

/// How much of the update button its [`UpdateProgressBar`] fills, from 0 to 1.
pub fn update_progress(state: &UpdateState, downloaded: Downloaded) -> f32 {
    match state {
        UpdateState::Installing(_) => downloaded.fraction().unwrap_or(0.0),
        UpdateState::Restarting(_) => 1.0,
        UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate
        | UpdateState::Available(_)
        | UpdateState::Failed { .. } => 0.0,
    }
}

/// An empty [`UpdateProgressBar`], to put in the update button.
fn update_progress_bar() -> impl Bundle {
    (
        UpdateProgressBar,
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            bottom: px(0),
            width: percent(0),
            // The button's rounded corners, just inside its border.
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        // Over the disabled button's dark blue, the colour it has when it can be clicked.
        BackgroundColor(PRIMARY_BUTTON_COLOR),
    )
}

/// Error/status text for [`MenuMessage`]: surfaces update failures and, when a join fails while a
/// newer release is known, points at the update button.
pub fn main_menu_message(reason: Option<&str>, update: &UpdateState) -> String {
    if let UpdateState::Failed { error, .. } = update {
        return format!("Update failed: {error}");
    }
    if reason == Some(CONNECT_FAILED_MESSAGE)
        && let Some(release) = update.available_release()
    {
        return format!(
            "Couldn't connect to the host. {} is available — try updating above if the host already updated.",
            release.tag
        );
    }
    reason.unwrap_or_default().to_string()
}

/// Button caption for one discovered LAN host: `"Ada · 1 player · Lobby"` or
/// `"Ada · 3 players · In game"`.
pub fn lan_game_label(game: &DiscoveredLanGame) -> String {
    let players = if game.player_count == 1 {
        "1 player".to_string()
    } else {
        format!("{} players", game.player_count)
    };
    let status = if game.in_game { "In game" } else { "Lobby" };
    format!("{} · {players} · {status}", game.host_name)
}

/// Show the LAN games list whenever hosts are discovered on the local network.
pub(super) fn sync_lan_games_ui(
    lan_games: Option<Res<LanGames>>,
    mut sections: Query<&mut Node, With<LanGamesSection>>,
    lists: Query<(Entity, Option<&Children>), With<LanGamesList>>,
    mut last_shown: Local<Vec<DiscoveredLanGame>>,
    mut commands: Commands,
) {
    let games: &[DiscoveredLanGame] = lan_games.as_deref().map_or(&[], LanGames::games);
    let display = if games.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    for mut node in &mut sections {
        if node.display != display {
            node.display = display;
        }
    }
    let Ok((list_entity, children)) = lists.single() else {
        return;
    };
    let empty_children = children.is_none_or(|c| c.is_empty());
    if games.is_empty() {
        if !empty_children {
            commands.entity(list_entity).despawn_children();
        }
        last_shown.clear();
        return;
    }
    if *last_shown == games && !empty_children {
        return;
    }
    *last_shown = games.to_vec();
    commands.entity(list_entity).despawn_children();
    commands.entity(list_entity).with_children(|list| {
        for game in games {
            list.spawn((
                MenuButton::JoinLan(game.addr),
                Button,
                Hovered::default(),
                TabIndex(0),
                Node {
                    width: px(360.0),
                    height: px(40.0),
                    padding: UiRect::horizontal(px(12.0)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(BUTTON_COLOR),
                children![label(lan_game_label(game), 18.0, Color::WHITE)],
            ));
        }
    });
}

/// How much of the update has downloaded, if one is installing.
fn downloaded(install: Option<Res<UpdateInstallThread>>) -> Downloaded {
    install.map_or_else(Downloaded::default, |install| install.downloaded())
}

/// Fill the update button's [`UpdateProgressBar`] as the update downloads.
fn sync_update_progress_bar(
    update_state: Option<Res<UpdateState>>,
    install: Option<Res<UpdateInstallThread>>,
    mut bars: Query<&mut Node, With<UpdateProgressBar>>,
) {
    let Some(state) = update_state else {
        return;
    };
    let filled = percent(update_progress(&state, downloaded(install)) * 100.0);
    for mut bar in &mut bars {
        if bar.width != filled {
            bar.width = filled;
        }
    }
}

/// Keep the main menu's update button and corner toggle in sync with [`UpdateState`], the update's
/// download, and [`UpdateSettings`].
pub(super) fn sync_update_ui(
    update_state: Option<Res<UpdateState>>,
    install: Option<Res<UpdateInstallThread>>,
    update_settings: Option<Res<UpdateSettings>>,
    mut update_buttons: Query<
        (Entity, &mut Node, &Children, Has<InteractionDisabled>),
        With<UpdateButton>,
    >,
    toggles: Query<&Children, With<UpdateCheckToggle>>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    if let Some(state) = update_state {
        let look = update_button_look(&state, downloaded(install));
        for (entity, mut node, children, disabled) in &mut update_buttons {
            let expected_display = if look.is_some() {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != expected_display {
                node.display = expected_display;
            }
            if let Some((ref caption, should_disable)) = look {
                for child in children.iter() {
                    if let Ok(mut text) = texts.get_mut(child)
                        && text.0 != *caption
                    {
                        text.0.clone_from(caption);
                    }
                }
                match (should_disable, disabled) {
                    (true, false) => {
                        commands.entity(entity).insert(InteractionDisabled);
                    }
                    (false, true) => {
                        commands.entity(entity).remove::<InteractionDisabled>();
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(settings) = update_settings {
        let caption = update_check_toggle_label(settings.check_for_updates);
        for children in &toggles {
            for child in children.iter() {
                if let Ok(mut text) = texts.get_mut(child)
                    && text.0 != caption
                {
                    text.0 = caption.to_string();
                }
            }
        }
    }
}

/// When the player edits the name field, use the new name for hosting and joining.
pub(super) fn follow_name_input(
    mut field: Single<(&EditableText, &mut NameInput)>,
    mut profile: ResMut<LocalProfile>,
    mut edited: ResMut<NameEdited>,
) {
    let (text, known) = &mut *field;
    let typed = text.value().to_string();
    if known.0 == typed {
        return;
    }
    known.0.clone_from(&typed);
    profile.name = clean_name(&typed);
    edited.0 = true;
}

/// Leaving the main menu (to host or join) or quitting the game: remember a newly typed name for
/// next time.
pub(super) fn save_profile(profile: Res<LocalProfile>, mut edited: ResMut<NameEdited>) {
    if edited.0 {
        profile.save();
        edited.0 = false;
    }
}

/// Gates [`join_on_enter`]: a focused button already turns `Enter` into its own
/// [`Activate`](bevy::ui_widgets::Activate).
pub(super) fn address_input_focused(
    focus: Option<Res<InputFocus>>,
    address: Query<(), With<AddressInput>>,
) -> bool {
    focus
        .and_then(|focus| focus.get())
        .is_some_and(|entity| address.contains(entity))
}

/// Hide [`AddressPlaceholder`] whenever [`AddressInput`] has text.
fn sync_address_placeholder(
    address: Query<&EditableText, With<AddressInput>>,
    mut placeholders: Query<&mut Visibility, With<AddressPlaceholder>>,
) {
    let Ok(address) = address.single() else {
        return;
    };
    let expected = if address.value().to_string().is_empty() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut vis in &mut placeholders {
        vis.set_if_neq(expected);
    }
}

/// Neutral informational messages (like a normal host-ended session) use [`HINT_COLOR`];
/// failures and typos use [`ERROR_COLOR`].
pub fn is_error_message(text: &str) -> bool {
    !text.is_empty() && text != "The host ended the session."
}

fn message_color(text: &str) -> Color {
    if is_error_message(text) {
        ERROR_COLOR
    } else {
        HINT_COLOR
    }
}

pub(super) fn join_on_enter(
    keys: Res<ButtonInput<KeyCode>>,
    address: Single<&EditableText, With<AddressInput>>,
    mut last_address: ResMut<LastAddress>,
    mut message: Query<(&mut Text, Option<&mut TextColor>), With<MenuMessage>>,
    mut commands: Commands,
) {
    if keys.just_pressed(KeyCode::Enter) {
        join(
            &address.value().to_string(),
            &mut last_address,
            &mut commands,
            &mut message,
        );
    }
}

/// Join the room code or address the player typed, or say why it isn't one.
///
/// A valid direct address is remembered (see [`remember_address`]), so the field shows it again if
/// the join fails. Ephemeral room codes aren't saved.
pub(super) fn join(
    typed: &str,
    last_address: &mut LastAddress,
    commands: &mut Commands,
    message: &mut Query<(&mut Text, Option<&mut TextColor>), With<MenuMessage>>,
) {
    match parse_join_target(typed) {
        Some(JoinTarget::RoomCode(code)) => {
            commands.queue_handled(JoinRoomSession { code }, warn);
        }
        Some(JoinTarget::Direct(addr)) => {
            remember_address(typed, last_address);
            // A failure leaves the app in this menu, and `show_session_end_reason` shows why.
            commands.queue_handled(JoinSession { addr }, warn);
        }
        None => {
            debug!("Not joining: {typed:?} isn't an address or room code");
            for (mut text, color) in message.iter_mut() {
                text.0 = format!(
                    "\"{}\" isn't an address (192.168.1.10:5000) or 4-letter room code.",
                    typed.trim()
                );
                if let Some(mut color) = color {
                    color.set_if_neq(TextColor(ERROR_COLOR));
                }
            }
        }
    }
}

/// Keep a typed address for the address field and the next launch, saving it only when it
/// changed.
fn remember_address(typed: &str, last_address: &mut LastAddress) {
    let typed = typed.trim();
    if last_address.0 == typed {
        return;
    }
    last_address.0 = typed.to_string();
    last_address.save();
}

/// Shows a reason set while already in the menu (such as a failed [`JoinSession`]) or an update
/// status message. Preserves address-typo messages when an unrelated background check completes.
pub(super) fn show_session_end_reason(
    reason: Res<SessionEndReason>,
    update: Option<Res<UpdateState>>,
    mut message: Query<(&mut Text, Option<&mut TextColor>), With<MenuMessage>>,
) {
    let update_changed = update.as_ref().is_some_and(|u| u.is_changed());
    if !reason.is_changed() && !update_changed {
        return;
    }
    let state = update.map(|u| u.clone()).unwrap_or_default();
    let shown = main_menu_message(reason.0.as_deref(), &state);
    let clear_previous_update_error = matches!(
        state,
        UpdateState::Installing(_) | UpdateState::Restarting(_)
    );
    if !shown.is_empty()
        || clear_previous_update_error
        || (reason.is_changed() && reason.0.is_some())
    {
        let desired_color = message_color(&shown);
        for (mut line, color) in &mut message {
            if line.0 != shown {
                line.0.clone_from(&shown);
            }
            if let Some(mut color) = color {
                color.set_if_neq(TextColor(desired_color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AddressInput, MenuMessage, SessionEndReason, address_input_focused, join,
        main_menu_message, show_session_end_reason, update_button_look, update_check_toggle_label,
    };
    use crate::app_state::CONNECT_FAILED_MESSAGE;
    use crate::profile::LastAddress;
    use crate::updater::{Downloaded, ReleaseInfo, UpdateState, Version};
    use bevy::input_focus::InputFocus;
    use bevy::prelude::*;

    #[test]
    fn a_typo_is_not_remembered_as_the_last_address() {
        let mut world = World::new();
        world.insert_resource(LastAddress("192.168.1.42".into()));
        world.spawn((MenuMessage, Text::default()));

        world
            .run_system_cached(
                |mut last: ResMut<LastAddress>,
                 mut commands: Commands,
                 mut message: Query<(&mut Text, Option<&mut TextColor>), With<MenuMessage>>| {
                    join("192.168.1.", &mut last, &mut commands, &mut message);
                },
            )
            .unwrap();

        assert_eq!(world.resource::<LastAddress>().0, "192.168.1.42");
        let mut texts = world.query_filtered::<&Text, With<MenuMessage>>();
        assert!(texts.single(&world).unwrap().0.contains("isn't an address"));
    }

    #[test]
    fn hosting_and_playing_with_bots_are_side_by_side_and_the_menu_fits_a_small_window() {
        use super::{LanGamesSection, UpdateSettings, spawn_main_menu};
        use crate::menu::MenuButton;
        use crate::menu::widgets::tests::{assert_texts_fit_their_buttons, text_layout_app};
        use crate::profile::LocalProfile;
        use bevy::ui::UiGlobalTransform;

        let mut app = text_layout_app(1280, 720);
        app.init_resource::<SessionEndReason>()
            .insert_resource(LocalProfile { name: "Ada".into() })
            .insert_resource(LastAddress("192.168.1.42".into()))
            .insert_resource(UpdateSettings {
                check_for_updates: true,
            })
            .add_systems(Startup, spawn_main_menu);
        app.update();
        // Hidden without any LAN games, so its text is never measured.
        let mut hidden = app
            .world_mut()
            .query_filtered::<Entity, With<LanGamesSection>>();
        let hidden = hidden.single(app.world()).unwrap();
        app.world_mut().despawn(hidden);
        app.update();

        let world = app.world_mut();
        assert_texts_fit_their_buttons(world);
        // Each button's top left and bottom right corner.
        let mut buttons = world.query::<(&MenuButton, &ComputedNode, &UiGlobalTransform)>();
        let corners = |wanted: MenuButton| {
            let (_, node, at) = buttons
                .iter(world)
                .find(|(button, ..)| **button == wanted)
                .unwrap();
            let half = node.size() / 2.0;
            (at.translation - half, at.translation + half)
        };
        let [host, bots, quit] =
            [MenuButton::Host, MenuButton::PlayWithBots, MenuButton::Quit].map(corners);
        assert_eq!(host.0.y, bots.0.y);
        assert!(host.1.x < bots.0.x, "{host:?} overlaps {bots:?}");
        assert!(quit.1.y <= 720.0, "{quit:?}");
    }

    fn address_focused(world: &mut World) -> bool {
        world.run_system_cached(address_input_focused).unwrap()
    }

    #[test]
    fn enter_joins_only_from_the_address_field() {
        let mut world = World::new();
        let address = world.spawn(AddressInput).id();
        let button = world.spawn_empty().id();

        assert!(!address_focused(&mut world), "no focus resource");

        world.insert_resource(InputFocus::default());
        assert!(!address_focused(&mut world), "nothing focused");

        world.insert_resource(InputFocus::from_entity(button));
        assert!(!address_focused(&mut world), "a button focused");

        world.insert_resource(InputFocus::from_entity(address));
        assert!(address_focused(&mut world), "the address field focused");
    }

    #[test]
    fn shows_a_reason_set_while_in_the_menu() {
        let mut world = World::new();
        world.init_resource::<SessionEndReason>();
        let message = world.spawn((MenuMessage, Text::new(""))).id();
        let mut system = IntoSystem::into_system(show_session_end_reason);
        system.initialize(&mut world);

        system.run((), &mut world).unwrap();
        assert_eq!(world.get::<Text>(message).unwrap().0, "");

        world.resource_mut::<SessionEndReason>().0 = Some("Couldn't join.".into());
        system.run((), &mut world).unwrap();
        assert_eq!(world.get::<Text>(message).unwrap().0, "Couldn't join.");
    }

    #[test]
    fn connect_failure_points_at_update_button_when_newer_release_exists() {
        let release = ReleaseInfo {
            tag: "v0.2.0".into(),
            version: Version::parse("0.2.0").unwrap(),
            download_url: "https://example.com/smocka.zip".into(),
        };
        assert_eq!(
            main_menu_message(Some(CONNECT_FAILED_MESSAGE), &UpdateState::UpToDate),
            CONNECT_FAILED_MESSAGE
        );
        let hint = main_menu_message(
            Some(CONNECT_FAILED_MESSAGE),
            &UpdateState::Available(release.clone()),
        );
        assert!(hint.contains("v0.2.0"), "{hint}");
        assert!(hint.contains("updating"), "{hint}");

        let failed = main_menu_message(
            None,
            &UpdateState::Failed {
                release: release.clone(),
                error: "disk full".into(),
            },
        );
        assert_eq!(failed, "Update failed: disk full");

        let none = Downloaded::default();
        assert_eq!(update_button_look(&UpdateState::Idle, none), None);
        assert_eq!(
            update_button_look(&UpdateState::Available(release.clone()), none),
            Some(("Update to v0.2.0".into(), false))
        );
        assert_eq!(
            update_button_look(&UpdateState::Installing(release.clone()), none),
            Some(("Updating...".into(), true))
        );
        assert_eq!(
            update_button_look(&UpdateState::Restarting(release), none),
            Some(("Restarting...".into(), true))
        );
        assert_eq!(update_check_toggle_label(true), "Update check: On");
        assert_eq!(update_check_toggle_label(false), "Update check: Off");
        assert!(!super::is_error_message("The host ended the session."));
        assert!(super::is_error_message(CONNECT_FAILED_MESSAGE));
    }

    #[test]
    fn the_update_button_fills_and_counts_up_as_the_update_downloads() {
        use super::update_progress;

        let release = ReleaseInfo {
            tag: "v0.2.0".into(),
            version: Version::parse("0.2.0").unwrap(),
            download_url: "https://example.com/smocka".into(),
        };
        let installing = UpdateState::Installing(release.clone());
        let mb = 1024 * 1024;
        let partway = Downloaded {
            bytes: 42 * mb,
            total: Some(100 * mb),
        };
        assert_eq!(
            update_button_look(&installing, partway),
            Some(("Updating... 42%".into(), true))
        );
        assert_eq!(update_progress(&installing, partway), 0.42);
        let done = Downloaded {
            bytes: 100 * mb,
            total: Some(100 * mb),
        };
        assert_eq!(
            update_button_look(&installing, done),
            Some(("Updating... 100%".into(), true))
        );
        assert_eq!(update_progress(&installing, done), 1.0);

        // A server that never says how big the update is gets megabytes, and an empty bar.
        let size_unknown = Downloaded {
            bytes: 12 * mb + 5,
            total: None,
        };
        assert_eq!(
            update_button_look(&installing, size_unknown),
            Some(("Updating... 12 MB".into(), true))
        );
        assert_eq!(update_progress(&installing, size_unknown), 0.0);

        assert_eq!(
            update_progress(
                &UpdateState::Restarting(release.clone()),
                Downloaded::default()
            ),
            1.0
        );
        // A failed update can be retried: its bar empties.
        let failed = UpdateState::Failed {
            release,
            error: "download failed".into(),
        };
        assert_eq!(update_progress(&failed, done), 0.0);
    }

    #[test]
    fn a_full_progress_bar_fills_the_update_button_inside_its_border() {
        use super::update_progress_bar;
        use crate::menu::MenuButton;
        use crate::menu::widgets::tests::text_layout_app;
        use crate::menu::widgets::update_menu_button;
        use bevy::ui::UiGlobalTransform;

        let mut app = text_layout_app(1280, 720);
        let world = app.world_mut();
        let button = world
            .spawn(update_menu_button(
                MenuButton::UpdateGame,
                "Updating... 100%",
            ))
            .id();
        let bar = world.spawn(update_progress_bar()).id();
        world.entity_mut(button).insert_child(0, bar);
        world.get_mut::<Node>(bar).unwrap().width = percent(100);
        app.update();

        let world = app.world_mut();
        let mut nodes = world.query::<(&ComputedNode, &UiGlobalTransform)>();
        let [(button, button_at), (bar, bar_at)] = nodes.get_many(world, [button, bar]).unwrap();
        let border = button.border();
        let inside = button.size() - border.min_inset - border.max_inset;
        assert!(
            (bar.size() - inside).abs().max_element() < 0.5,
            "a bar {} in a button {} inside",
            bar.size(),
            inside
        );
        assert!(
            (bar_at.translation - button_at.translation)
                .abs()
                .max_element()
                < 0.5,
            "the bar's centre is off the button's"
        );
    }

    #[test]
    fn lan_games_section_hides_when_empty_and_lists_discovered_hosts() {
        use super::{LanGamesList, LanGamesSection, lan_game_label, sync_lan_games_ui};
        use crate::menu::MenuButton;
        use crate::network::{DiscoveredLanGame, LanGames};

        let mut app = App::new();
        app.init_resource::<LanGames>();
        app.add_systems(Update, sync_lan_games_ui);

        let section = app
            .world_mut()
            .spawn((
                LanGamesSection,
                Node {
                    display: Display::None,
                    ..default()
                },
            ))
            .id();
        let list = app.world_mut().spawn(LanGamesList).id();
        app.update();
        assert_eq!(
            app.world().get::<Node>(section).unwrap().display,
            Display::None
        );
        assert!(app.world().get::<Children>(list).is_none());

        let addr1 = "192.168.1.10:5000".parse().unwrap();
        let addr2 = "192.168.1.20:5000".parse().unwrap();
        let games = vec![
            DiscoveredLanGame {
                addr: addr1,
                host_name: "Ada".into(),
                player_count: 1,
                in_game: false,
            },
            DiscoveredLanGame {
                addr: addr2,
                host_name: "Bo".into(),
                player_count: 3,
                in_game: true,
            },
        ];
        assert_eq!(lan_game_label(&games[0]), "Ada · 1 player · Lobby");
        assert_eq!(lan_game_label(&games[1]), "Bo · 3 players · In game");

        app.world_mut()
            .resource_mut::<LanGames>()
            .set_games_for_test(games);
        app.update();
        assert_eq!(
            app.world().get::<Node>(section).unwrap().display,
            Display::Flex
        );
        let buttons: Vec<MenuButton> = app
            .world()
            .get::<Children>(list)
            .unwrap()
            .iter()
            .map(|child| *app.world().get::<MenuButton>(child).unwrap())
            .collect();
        assert_eq!(
            buttons,
            [MenuButton::JoinLan(addr1), MenuButton::JoinLan(addr2)]
        );

        // Re-entering the main menu spawns a fresh empty list; it must still populate even when
        // the discovered host list is unchanged.
        app.world_mut().despawn(list);
        let fresh_list = app.world_mut().spawn(LanGamesList).id();
        app.update();
        assert_eq!(app.world().get::<Children>(fresh_list).unwrap().len(), 2);

        // Clearing LAN games hides the section and clears the list.
        app.world_mut()
            .resource_mut::<LanGames>()
            .set_games_for_test(Vec::new());
        app.update();
        assert_eq!(
            app.world().get::<Node>(section).unwrap().display,
            Display::None
        );
        assert!(app.world().get::<Children>(fresh_list).is_none());
    }
}
