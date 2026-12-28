//! The in-session Escape menu, shown over the lobby, waiting screens and minigames.
//!
//! Pressing `Esc` in a session opens this menu instead of leaving immediately. Both host and
//! joiners can resume, open Controls or Sound settings, or leave to the main menu; the host also
//! gets a "Back to lobby" button whenever the session is outside the lobby.

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::picking::Pickable;
use bevy::prelude::*;

use super::MenuButton;
use super::controls::ControlsScreen;
use super::display::DisplayScreen;
use super::minigame_settings::MinigameSettingsScreen;
use super::notices::NOTICE_BACKGROUND;
use super::party_games::PartyGamesScreen;
use super::sound::SoundScreen;
use super::widgets::{
    ButtonStyle, ERROR_COLOR, HiddenUnderSettings, label, status_line, styled_button,
};
use crate::app_state::AppState;
use crate::controls::InputDevice;
use crate::network::{Hosting, LeaveSession, is_host};
use crate::session::{ReturnToLobby, SessionPhase};
use crate::ui::OverlayMenu;

/// In-session Escape / Start overlay menu and its bottom-left hint.
pub(super) struct SessionMenuPlugin;

impl Plugin for SessionMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::InSession), spawn_menu_hint);
        app.add_systems(
            Update,
            (
                toggle_on_escape.run_if(
                    in_state(AppState::InSession)
                        .and_then(not(any_with_component::<ControlsScreen>))
                        .and_then(not(any_with_component::<DisplayScreen>))
                        .and_then(not(any_with_component::<SoundScreen>))
                        .and_then(not(any_with_component::<MinigameSettingsScreen>))
                        .and_then(not(any_with_component::<PartyGamesScreen>)),
                ),
                update_menu_hint.run_if(in_state(AppState::InSession)),
                update_back_to_lobby_button.run_if(any_with_component::<SessionMenuScreen>),
            ),
        );
    }
}

#[derive(Component)]
pub(super) struct MenuHintText;

/// Text shown in the bottom-left corner to open the in-session menu.
pub fn menu_hint_label(device: InputDevice) -> &'static str {
    match device {
        InputDevice::KeyboardMouse => "Esc: menu",
        InputDevice::Gamepad => "Start: menu",
    }
}

fn spawn_menu_hint(mut commands: Commands) {
    commands.spawn((
        DespawnOnExit(AppState::InSession),
        HiddenUnderSettings,
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: px(12),
            bottom: px(8),
            padding: UiRect::axes(px(10), px(4)),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        BackgroundColor(NOTICE_BACKGROUND),
        children![(
            MenuHintText,
            Pickable::IGNORE,
            label(
                menu_hint_label(InputDevice::default()),
                16.0,
                Color::srgb(0.88, 0.90, 0.95)
            )
        )],
    ));
}

fn update_menu_hint(
    device: Option<Res<InputDevice>>,
    mut hints: Query<&mut Text, With<MenuHintText>>,
) {
    let shown = menu_hint_label(device.as_deref().copied().unwrap_or_default());
    for mut text in &mut hints {
        if text.0 != shown {
            text.0 = shown.into();
        }
    }
}

/// Sits above the lobby, waiting screens, HUD and standings overlay, and below Controls/Sound.
const SESSION_MENU_Z_INDEX: i32 = 10;
const BACKDROP_COLOR: Color = Color::srgba(0.05, 0.07, 0.12, 0.80);
/// Wide enough to hold confirmation captions like `"End for everyone?"` without shifting layout.
const SESSION_MENU_BUTTON_WIDTH: f32 = 280.0;

const BACK_TO_LOBBY_LABEL: &str = "Back to lobby";
const BACK_TO_LOBBY_CONFIRM: &str = "Back to lobby?";
const MAIN_MENU_LABEL: &str = "Main menu";
const MAIN_MENU_HOST_CONFIRM: &str = "End for everyone?";
const MAIN_MENU_JOINER_CONFIRM: &str = "Leave session?";

/// Which destructive action is armed and awaiting a second press to confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingConfirm {
    ReturnToLobby,
    LeaveToMainMenu,
}

/// The in-session Escape menu overlay.
#[derive(Component)]
#[require(OverlayMenu)]
pub struct SessionMenuScreen;

/// Tracks whether a destructive button inside [`SessionMenuScreen`] has been pressed once.
#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SessionMenuConfirm(pub Option<PendingConfirm>);

/// The host-only "Back to lobby" button inside [`SessionMenuScreen`].
#[derive(Component)]
pub(super) struct BackToLobbyButton;

/// The "Main menu" button inside [`SessionMenuScreen`].
#[derive(Component)]
struct LeaveToMainMenuButton;

/// Warning line shown under the buttons when a destructive exit is armed for confirmation.
#[derive(Component)]
struct ConfirmWarningText;

fn session_button(action: MenuButton, text: &str, style: ButtonStyle) -> impl Bundle {
    styled_button(action, text, SESSION_MENU_BUTTON_WIDTH, 24.0, style)
}

/// Whether the Escape menu should offer "Back to lobby" for a peer that is `hosting` (or not)
/// while the session is in `phase`.
pub fn can_return_to_lobby(hosting: bool, phase: Option<SessionPhase>) -> bool {
    hosting && phase.is_some_and(|phase| phase != SessionPhase::Lobby)
}

/// Command: show the in-session Escape menu over the current screen, unless it is already open.
#[derive(Debug, Clone, Copy)]
pub struct OpenSessionMenu;

impl Command for OpenSessionMenu {
    type Out = ();

    fn apply(self, world: &mut World) {
        let open = world
            .query_filtered::<(), With<SessionMenuScreen>>()
            .iter(world)
            .next()
            .is_some();
        if open {
            return;
        }
        let hosting = world.run_system_cached(is_host).unwrap_or(false);
        let phase = world
            .get_resource::<State<SessionPhase>>()
            .map(|state| *state.get());
        let show_back_to_lobby = can_return_to_lobby(hosting, phase);
        debug!("Opening the in-session menu (hosting={hosting}, phase={phase:?})");

        let back_to_lobby = world
            .spawn((
                BackToLobbyButton,
                session_button(
                    MenuButton::ReturnToLobby,
                    BACK_TO_LOBBY_LABEL,
                    ButtonStyle::Destructive,
                ),
            ))
            .id();
        if !show_back_to_lobby && let Some(mut node) = world.get_mut::<Node>(back_to_lobby) {
            node.display = Display::None;
        }

        // Everything but the backdrop, which stays under a settings screen to dim the minigame.
        let widgets = world
            .spawn((
                HiddenUnderSettings,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(16),
                    ..default()
                },
                children![
                    label("Menu", 48.0, Color::WHITE),
                    (
                        session_button(
                            MenuButton::CloseSessionMenu,
                            "Resume",
                            ButtonStyle::Primary
                        ),
                        AutoFocus,
                    ),
                    session_button(MenuButton::Controls, "Controls", ButtonStyle::Secondary),
                    session_button(MenuButton::Display, "Display", ButtonStyle::Secondary),
                    session_button(MenuButton::Sound, "Sound", ButtonStyle::Secondary),
                ],
            ))
            .add_child(back_to_lobby)
            .with_child((
                LeaveToMainMenuButton,
                session_button(
                    MenuButton::LeaveToMainMenu,
                    MAIN_MENU_LABEL,
                    ButtonStyle::Destructive,
                ),
            ))
            .with_child((ConfirmWarningText, status_line("", ERROR_COLOR)))
            .id();
        world
            .spawn((
                SessionMenuScreen,
                SessionMenuConfirm::default(),
                DespawnOnExit(AppState::InSession),
                // `Tab` stays on this menu.
                TabGroup::modal(),
                GlobalZIndex(SESSION_MENU_Z_INDEX),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(BACKDROP_COLOR),
            ))
            .add_child(widgets);
    }
}

/// Command: two-step confirmation for destructive actions in [`SessionMenuScreen`].
///
/// The first press arms the action and shows a warning; the second press of the same action
/// carries it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ConfirmSessionAction(pub PendingConfirm);

impl Command for ConfirmSessionAction {
    type Out = ();

    fn apply(self, world: &mut World) {
        let already_armed = world
            .query_filtered::<&SessionMenuConfirm, With<SessionMenuScreen>>()
            .iter(world)
            .next()
            .is_some_and(|confirm| confirm.0 == Some(self.0));
        if already_armed {
            match self.0 {
                PendingConfirm::ReturnToLobby => {
                    CloseSessionMenu.apply(world);
                    ReturnToLobby.apply(world);
                }
                PendingConfirm::LeaveToMainMenu => {
                    LeaveSession.apply(world);
                }
            }
            return;
        }
        let hosting = world.run_system_cached(is_host).unwrap_or(false);
        set_confirm_state(world, Some(self.0), hosting);
    }
}

/// Command: clear any armed destructive confirmation on [`SessionMenuScreen`].
#[derive(Debug, Clone, Copy)]
pub(super) struct ClearSessionConfirm;

impl Command for ClearSessionConfirm {
    type Out = ();

    fn apply(self, world: &mut World) {
        set_confirm_state(world, None, false);
    }
}

fn set_confirm_state(world: &mut World, pending: Option<PendingConfirm>, hosting: bool) {
    for mut confirm in world
        .query_filtered::<&mut SessionMenuConfirm, With<SessionMenuScreen>>()
        .iter_mut(world)
    {
        confirm.0 = pending;
    }
    let back_label = if pending == Some(PendingConfirm::ReturnToLobby) {
        BACK_TO_LOBBY_CONFIRM
    } else {
        BACK_TO_LOBBY_LABEL
    };
    let leave_label = if pending == Some(PendingConfirm::LeaveToMainMenu) {
        if hosting {
            MAIN_MENU_HOST_CONFIRM
        } else {
            MAIN_MENU_JOINER_CONFIRM
        }
    } else {
        MAIN_MENU_LABEL
    };
    let warning = match pending {
        Some(PendingConfirm::ReturnToLobby) => "Press again — ends the current match.",
        Some(PendingConfirm::LeaveToMainMenu) if hosting => "Press again — disconnects everyone.",
        Some(PendingConfirm::LeaveToMainMenu) => "Press again to leave.",
        None => "",
    };

    let back_children: Vec<Entity> = world
        .query_filtered::<&Children, With<BackToLobbyButton>>()
        .iter(world)
        .flat_map(|c| c.iter())
        .collect();
    for child in back_children {
        if let Some(mut text) = world.get_mut::<Text>(child) {
            text.0 = back_label.into();
        }
    }
    let leave_children: Vec<Entity> = world
        .query_filtered::<&Children, With<LeaveToMainMenuButton>>()
        .iter(world)
        .flat_map(|c| c.iter())
        .collect();
    for child in leave_children {
        if let Some(mut text) = world.get_mut::<Text>(child) {
            text.0 = leave_label.into();
        }
    }
    for mut text in world
        .query_filtered::<&mut Text, With<ConfirmWarningText>>()
        .iter_mut(world)
    {
        text.0 = warning.into();
    }
}

/// Command: close the in-session Escape menu.
#[derive(Debug, Clone, Copy)]
pub struct CloseSessionMenu;

impl Command for CloseSessionMenu {
    type Out = ();

    fn apply(self, world: &mut World) {
        let screens: Vec<Entity> = world
            .query_filtered::<Entity, With<SessionMenuScreen>>()
            .iter(world)
            .collect();
        if screens.is_empty() {
            return;
        }
        for screen in screens {
            world.despawn(screen);
        }
        if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
            focus.clear();
        }
        debug!("Closed the in-session menu");
    }
}

/// `Esc` or gamepad `Start` opens the in-session menu (or closes it if open); `B` also closes
/// it when open.
pub(super) fn toggle_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    open: Query<(), With<SessionMenuScreen>>,
    mut commands: Commands,
) {
    let toggle = keys.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::Start));
    let close_with_b = !open.is_empty()
        && gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if close_with_b {
        commands.queue(CloseSessionMenu);
    } else if toggle {
        if open.is_empty() {
            commands.queue(OpenSessionMenu);
        } else {
            commands.queue(CloseSessionMenu);
        }
    }
}

/// Keep the host's "Back to lobby" button visible only while the session is outside the lobby.
pub(super) fn update_back_to_lobby_button(
    hosting: Hosting,
    phase: Option<Res<State<SessionPhase>>>,
    mut buttons: Query<&mut Node, With<BackToLobbyButton>>,
) {
    set_back_to_lobby_display(
        hosting.is_hosting(),
        phase.map(|phase| *phase.get()),
        &mut buttons,
    );
}

fn set_back_to_lobby_display(
    hosting: bool,
    phase: Option<SessionPhase>,
    buttons: &mut Query<&mut Node, With<BackToLobbyButton>>,
) {
    let show = can_return_to_lobby(hosting, phase);
    let expected = if show { Display::Flex } else { Display::None };
    for mut node in buttons {
        if node.display != expected {
            node.display = expected;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        BackToLobbyButton, CloseSessionMenu, OpenSessionMenu, SessionMenuScreen,
        can_return_to_lobby, set_back_to_lobby_display, toggle_on_escape,
    };
    use crate::minigames::Minigame;
    use crate::session::SessionPhase;

    fn open_count(world: &mut World) -> usize {
        world
            .query_filtered::<(), With<SessionMenuScreen>>()
            .iter(world)
            .count()
    }

    #[test]
    fn back_to_lobby_is_offered_only_to_the_host_outside_the_lobby() {
        for phase in [
            SessionPhase::Playing(Minigame::Racing),
            SessionPhase::Playing(Minigame::Shootout),
            SessionPhase::NextRound,
            SessionPhase::NextMatch,
            SessionPhase::Results,
            SessionPhase::Standings,
            SessionPhase::PartyOver,
        ] {
            assert!(can_return_to_lobby(true, Some(phase)), "{phase:?}");
            assert!(!can_return_to_lobby(false, Some(phase)), "{phase:?}");
        }
        assert!(!can_return_to_lobby(true, Some(SessionPhase::Lobby)));
        assert!(!can_return_to_lobby(false, Some(SessionPhase::Lobby)));
        assert!(!can_return_to_lobby(true, None));
    }

    #[test]
    fn escape_toggles_the_session_menu_and_back_to_lobby_tracks_host_and_phase() {
        let mut world = World::new();
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::Escape);
        world.insert_resource(keys);
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Shootout)));

        // As a joiner, Esc opens the menu once with "Back to lobby" hidden.
        world.run_system_once(toggle_on_escape).unwrap();
        assert_eq!(open_count(&mut world), 1);
        world.commands().queue(OpenSessionMenu);
        world.flush();
        assert_eq!(open_count(&mut world), 1);
        let display = world
            .query_filtered::<&Node, With<BackToLobbyButton>>()
            .single(&world)
            .unwrap()
            .display;
        assert_eq!(display, Display::None);

        // If hosting outside the lobby, "Back to lobby" becomes visible; in Lobby it hides again.
        world
            .run_system_once(|mut buttons: Query<&mut Node, With<BackToLobbyButton>>| {
                set_back_to_lobby_display(
                    true,
                    Some(SessionPhase::Playing(Minigame::Shootout)),
                    &mut buttons,
                );
            })
            .unwrap();
        let display = world
            .query_filtered::<&Node, With<BackToLobbyButton>>()
            .single(&world)
            .unwrap()
            .display;
        assert_eq!(display, Display::Flex);

        world
            .run_system_once(|mut buttons: Query<&mut Node, With<BackToLobbyButton>>| {
                set_back_to_lobby_display(true, Some(SessionPhase::Lobby), &mut buttons);
            })
            .unwrap();
        let display = world
            .query_filtered::<&Node, With<BackToLobbyButton>>()
            .single(&world)
            .unwrap()
            .display;
        assert_eq!(display, Display::None);

        // Pressing Esc again closes the menu.
        world.run_system_once(toggle_on_escape).unwrap();
        assert_eq!(open_count(&mut world), 0);

        // Closing when already closed is a safe no-op.
        world.commands().queue(CloseSessionMenu);
        world.flush();
        assert_eq!(open_count(&mut world), 0);
    }

    #[test]
    fn start_toggles_and_b_closes_session_menu() {
        let mut world = World::new();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.insert_resource(State::new(SessionPhase::Lobby));
        let pad = world.spawn(Gamepad::default()).id();

        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::Start);
        world.run_system_once(toggle_on_escape).unwrap();
        assert_eq!(open_count(&mut world), 1);

        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::East);
        world.run_system_once(toggle_on_escape).unwrap();
        assert_eq!(open_count(&mut world), 0);

        // B does not open the menu when closed.
        world.run_system_once(toggle_on_escape).unwrap();
        assert_eq!(open_count(&mut world), 0);
    }

    #[test]
    fn destructive_actions_require_two_step_confirmation() {
        use super::{
            BACK_TO_LOBBY_CONFIRM, BACK_TO_LOBBY_LABEL, ClearSessionConfirm, ConfirmSessionAction,
            ConfirmWarningText, LeaveToMainMenuButton, MAIN_MENU_JOINER_CONFIRM, MAIN_MENU_LABEL,
            PendingConfirm, SessionMenuConfirm,
        };

        let mut world = World::new();
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Racing)));
        world.commands().queue(OpenSessionMenu);
        world.flush();

        let button_text = |world: &mut World, is_back: bool| -> String {
            let child = if is_back {
                world
                    .query_filtered::<&Children, With<BackToLobbyButton>>()
                    .single(world)
                    .unwrap()[0]
            } else {
                world
                    .query_filtered::<&Children, With<LeaveToMainMenuButton>>()
                    .single(world)
                    .unwrap()[0]
            };
            world.get::<Text>(child).unwrap().0.clone()
        };
        let warning_text = |world: &mut World| -> String {
            world
                .query_filtered::<&Text, With<ConfirmWarningText>>()
                .single(world)
                .unwrap()
                .0
                .clone()
        };

        // First press on Main menu arms confirmation without closing the menu.
        world
            .commands()
            .queue(ConfirmSessionAction(PendingConfirm::LeaveToMainMenu));
        world.flush();
        assert_eq!(open_count(&mut world), 1);
        assert_eq!(
            world
                .query::<&SessionMenuConfirm>()
                .single(&world)
                .unwrap()
                .0,
            Some(PendingConfirm::LeaveToMainMenu)
        );
        assert_eq!(button_text(&mut world, false), MAIN_MENU_JOINER_CONFIRM);
        assert!(warning_text(&mut world).contains("Press again"));

        // Switching to Back to lobby resets Main menu and arms Back to lobby.
        world
            .commands()
            .queue(ConfirmSessionAction(PendingConfirm::ReturnToLobby));
        world.flush();
        assert_eq!(button_text(&mut world, false), MAIN_MENU_LABEL);
        assert_eq!(button_text(&mut world, true), BACK_TO_LOBBY_CONFIRM);

        // Clearing resets both buttons and the warning.
        world.commands().queue(ClearSessionConfirm);
        world.flush();
        assert_eq!(button_text(&mut world, true), BACK_TO_LOBBY_LABEL);
        assert_eq!(warning_text(&mut world), "");

        // Arming Back to lobby and pressing it a second time closes the menu and returns.
        world
            .commands()
            .queue(ConfirmSessionAction(PendingConfirm::ReturnToLobby));
        world.flush();
        world
            .commands()
            .queue(ConfirmSessionAction(PendingConfirm::ReturnToLobby));
        world.flush();
        assert_eq!(open_count(&mut world), 0);
    }

    #[test]
    fn menu_hint_switches_between_esc_and_start() {
        use super::menu_hint_label;
        use crate::controls::InputDevice;

        assert_eq!(menu_hint_label(InputDevice::KeyboardMouse), "Esc: menu");
        assert_eq!(menu_hint_label(InputDevice::Gamepad), "Start: menu");
    }
}
