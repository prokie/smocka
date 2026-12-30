//! All local UI: one file per screen, plus the shared widgets they are built from.

mod background;
mod controls;
mod display;
mod emotes;
mod fps;
mod gamepad_nav;
mod lobby;
mod main_menu;
mod minigame_settings;
mod next_match;
mod notices;
mod party;
mod party_games;
mod results;
mod session_menu;
mod setup;
mod sound;
mod standings;
pub mod tweens;
mod watching;
mod widgets;

pub use main_menu::{AddressInput, MenuMessage, NameInput};

/// Query filter matching the settings screens that cover whichever menu opened them.
type SettingsScreen = Or<(
    With<controls::ControlsScreen>,
    With<display::DisplayScreen>,
    With<sound::SoundScreen>,
    With<minigame_settings::MinigameSettingsScreen>,
    With<party_games::PartyGamesScreen>,
)>;

use std::net::SocketAddr;

use bevy::camera::visibility::VisibilitySystems;
use bevy::clipboard::Clipboard;
use bevy::ecs::error::warn;
use bevy::ecs::system::SystemParam;
use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::TabNavigationPlugin;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use bevy::window::WindowCloseRequested;

use crate::app_state::{AppState, ConnectingTarget};
use crate::bots::ChangeBots;
use crate::config::network::HOST_ADDR;
use crate::controls::{
    AimControl, AimSettings, BindingColumn, ChangeAimSensitivity, ControlAction, Controls,
    ToggleInvertY,
};
use crate::display::{
    ChangeFov, ChangeFpsCap, DisplaySettings, DisplayToggle, ResetDisplaySettings, ToggleDisplay,
};
use crate::emotes::{Emote, SendEmote};
use crate::minigames::Minigame;
use crate::minigames::countdown::CountdownText;
use crate::minigames::melee::loadout::{Loadout, PickMeleeLoadout, PickMeleeTeam};
use crate::minigames::paddle_skin::{PaddleSkin, PickPaddleSkin};
use crate::minigames::pong_paddle::{PaddleShape, PickPaddleShape};
use crate::minigames::settings::{ChangeSetting, ResetMinigameSettings, SettingId};
use crate::minigames::shooter3d::team::PickShooter3dTeam;
use crate::minigames::shootout::team::{PickShootoutTeam, TeamPick};
use crate::network::{HostSession, HostSoloSession, JoinSession, LeaveSession, close_session};
use crate::party::{ChangeRounds, SetAllPartyGames, StartParty, TogglePartyGame, VoteMinigame};
use crate::profile::{LastAddress, LocalProfile};
use crate::session::{OpenMinigameSetup, ReturnToLobby, SessionPhase, StartMinigame};
use crate::sound::{ChangeVolume, MusicDuck, ResetVolumeSettings, VolumeControl, VolumeSettings};
use crate::tournament::PlaceBet;
use crate::ui::MenuOverlay;
use crate::ui::callouts::CalloutsPlugin;
use crate::ui::scale::UiScalePlugin;
use crate::ui::waypoints::WaypointsPlugin;
use crate::updater::{self, UpdateSettings, UpdateState};
use widgets::{HINT_COLOR, HiddenUnderSettings, label, menu_button, screen};

/// The font for all text.
const UI_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/FiraMono-Regular.ttf"
));

/// What a menu button does when activated.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuButton {
    Host,
    /// Start a session for one person and some bots, which nobody else can join.
    PlayWithBots,
    Join,
    /// Join a game discovered on the local network.
    JoinLan(SocketAddr),
    Quit,
    Cancel,
    /// Host only: open the pre-game setup screen for a minigame from the lobby.
    OpenSetup(Minigame),
    /// Host only: start a minigame from its setup screen (or the lobby).
    Start(Minigame),
    /// Pick this player's Pong / Pong Royale paddle shape on the setup screen.
    PickPaddleShape(PaddleShape),
    /// Pick this player's Pong / Pong Royale paddle skin on the setup screen.
    PickPaddleSkin(PaddleSkin),
    /// Pick this player's Shootout team on the setup screen.
    PickShootoutTeam(TeamPick),
    /// Pick this player's 3D Shooter team on the setup screen.
    PickShooter3dTeam(TeamPick),
    /// Pick this player's Medieval Melee starting loadout on the setup screen.
    PickMeleeLoadout(Loadout),
    /// Pick this player's Medieval Melee team on the setup screen.
    PickMeleeTeam(TeamPick),
    StartParty,
    /// Change how many rounds the next party has by this many.
    ChangeRounds(i32),
    /// Host only: add this many bots to the session, or take that many away if negative.
    ChangeBots(i32),
    /// Open the Party Games picker overlay from the lobby.
    PartyGames,
    /// Close the Party Games picker overlay.
    ClosePartyGames,
    /// Host only: include or exclude this minigame from the party pool.
    TogglePartyGame(Minigame),
    /// Host only: select all (`true`) or clear (`false`) the party minigame pool.
    SetAllPartyGames(bool),
    /// Open the Controls screen.
    Controls,
    /// Close the Controls screen.
    CloseControls,
    /// Show this minigame's controls on the Controls screen.
    ShowControls(Minigame),
    /// Put the controls of the minigame the Controls screen shows back to their defaults.
    ResetGameControls,
    /// Put every minigame's controls, and the aiming settings, back to their defaults.
    ResetAllControls,
    /// Bind the next key, gamepad button or stick push to this action, for this column.
    Rebind(ControlAction, BindingColumn),
    /// Change mouse or gamepad look sensitivity by this many steps.
    ChangeAimSensitivity(AimControl, i32),
    /// Toggle vertical look inversion.
    ToggleInvertY,
    /// Open the Display screen.
    Display,
    /// Close the Display screen.
    CloseDisplay,
    /// Toggle one boolean display setting (Show FPS, Fullscreen, `VSync`, 3D Shadows).
    ToggleDisplay(DisplayToggle),
    /// Step the 3D vertical field of view by this many steps.
    ChangeFov(i32),
    /// Step the software FPS cap option by this many steps.
    ChangeFpsCap(i32),
    /// Put every display setting back to its default.
    ResetDisplay,
    /// Open the Sound screen.
    Sound,
    /// Close the Sound screen.
    CloseSound,
    /// Change one of the volumes by this many steps.
    ChangeVolume(VolumeControl, i32),
    /// Put every volume back to its default.
    ResetSound,
    /// Open this minigame's settings screen (the host, in the lobby).
    MinigameSettings(Minigame),
    /// Close the minigame settings screen.
    CloseMinigameSettings,
    /// Change a minigame setting by this many.
    ChangeSetting(SettingId, i32),
    /// Put this minigame's settings back to their defaults.
    ResetMinigameSettings(Minigame),
    /// Close the in-session Escape menu and resume.
    CloseSessionMenu,
    /// Host only: take every player back to the lobby.
    ReturnToLobby,
    /// Leave the session and go back to the main menu.
    LeaveToMainMenu,
    /// Download, install and restart into the newer GitHub release.
    UpdateGame,
    /// Toggle automatic GitHub update checks on launch.
    ToggleUpdateChecks,
    /// Copy the current relay room code to the system clipboard.
    CopyRoomCode,
    /// Send a quick emote from the in-session corner emote bar.
    Emote(Emote),
    /// Bet on the player in this seat (0 or 1) of the coming tournament match.
    Bet(usize),
    /// Vote for candidate minigame `0..3` before the next party round.
    VoteMinigame(usize),
}

/// All local UI. Needs a renderer, so headless tests leave it out.
pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        // `Tab` / `Shift+Tab` move between fields and buttons. Not part of `DefaultPlugins`.
        if !app.is_plugin_added::<TabNavigationPlugin>() {
            app.add_plugins(TabNavigationPlugin);
        }
        // Only the real game remembers the player's name, last address, controls and volumes;
        // headless tests leave `MenuPlugin` out so they never touch disk.
        app.insert_resource(LocalProfile::load());
        app.insert_resource(LastAddress::load());
        app.insert_resource(Controls::load());
        app.insert_resource(AimSettings::load());
        app.insert_resource(DisplaySettings::load());
        app.insert_resource(VolumeSettings::load());
        app.insert_resource(UpdateSettings::load());
        app.init_resource::<UpdateState>();

        app.add_plugins((
            background::MenuBackgroundPlugin,
            main_menu::MainMenuPlugin,
            controls::ControlsMenuPlugin,
            display::DisplayMenuPlugin,
            fps::FpsOverlayPlugin,
            sound::SoundMenuPlugin,
            minigame_settings::MinigameSettingsMenuPlugin,
            party_games::PartyGamesMenuPlugin,
            gamepad_nav::GamepadNavPlugin,
            emotes::EmotesMenuPlugin,
            lobby::LobbyMenuPlugin,
            setup::SetupMenuPlugin,
            session_menu::SessionMenuPlugin,
            notices::NoticesPlugin,
            tweens::UiTweensPlugin,
        ));
        app.add_plugins((CalloutsPlugin, UiScalePlugin, WaypointsPlugin));

        app.add_systems(PreStartup, use_ui_font);
        app.add_systems(OnEnter(AppState::Connecting), spawn_connecting_screen);
        app.add_systems(
            OnEnter(AppState::InSession),
            (
                watching::spawn_watching_text,
                standings::spawn_standings_overlay,
            ),
        );
        app.add_systems(
            OnEnter(SessionPhase::Results),
            results::spawn_results_screen,
        );
        app.add_systems(
            OnEnter(SessionPhase::NextMatch),
            next_match::spawn_next_match_screen,
        );
        app.add_systems(
            OnEnter(SessionPhase::NextRound),
            party::spawn_next_round_screen,
        );
        app.add_systems(
            OnEnter(SessionPhase::PartyOver),
            party::spawn_party_over_screen,
        );

        app.add_observer(on_menu_button);

        // After anything that opens or closes a screen, so the two never show together.
        app.add_systems(
            PostUpdate,
            hide_menus_under_settings.before(VisibilitySystems::VisibilityPropagate),
        );
        app.add_systems(
            Update,
            (
                (
                    widgets::style_buttons,
                    widgets::scroll_focus_into_view,
                    widgets::show_scrollbars_when_needed,
                    widgets::update_scroll_fades,
                    widgets::style_scrollbar_thumbs,
                    widgets::update_countdowns,
                    update_music_duck,
                ),
                (
                    widgets::vote_skip_on_input.run_if(
                        not(any_with_component::<session_menu::SessionMenuScreen>)
                            .and_then(not(any_with_component::<controls::ControlsScreen>))
                            .and_then(not(any_with_component::<display::DisplayScreen>))
                            .and_then(not(any_with_component::<sound::SoundScreen>))
                            .and_then(not(any_with_component::<
                                minigame_settings::MinigameSettingsScreen,
                            >))
                            .and_then(not(any_with_component::<party_games::PartyGamesScreen>)),
                    ),
                    widgets::update_skip_hints,
                )
                    .run_if(any_with_component::<widgets::SkipHint>),
                (cancel_connecting_on_escape, update_connecting_elapsed)
                    .run_if(in_state(AppState::Connecting)),
                results::update_results_screen.run_if(in_state(SessionPhase::Results)),
                standings::update_standings_list.run_if(
                    in_state(SessionPhase::Results)
                        .or_else(in_state(SessionPhase::NextRound))
                        .or_else(in_state(SessionPhase::PartyOver)),
                ),
                (
                    party::update_next_round_screen,
                    party::update_vote_screen,
                    party::vote_on_input.run_if(not(any_match_filter::<MenuOverlay>)),
                )
                    .run_if(in_state(SessionPhase::NextRound)),
                party::update_party_over_screen.run_if(in_state(SessionPhase::PartyOver)),
                (
                    next_match::update_next_match_screen,
                    next_match::update_bets,
                    next_match::bet_on_input.run_if(not(any_match_filter::<MenuOverlay>)),
                    next_match::update_bracket_view,
                    next_match::restart_countdown_for_a_new_match,
                )
                    .run_if(in_state(SessionPhase::NextMatch)),
                (
                    watching::update_watching_text,
                    standings::update_standings_overlay,
                )
                    .run_if(in_state(AppState::InSession)),
                close_session.run_if(on_message::<WindowCloseRequested>),
            ),
        );
    }
}

/// Dim background music while an overlay menu is open or a minigame countdown is running.
fn update_music_duck(
    duck: Option<ResMut<MusicDuck>>,
    overlays: Query<(), MenuOverlay>,
    countdowns: Query<(), With<CountdownText>>,
) {
    let Some(mut duck) = duck else {
        return;
    };
    let target = if !overlays.is_empty() {
        0.40
    } else if !countdowns.is_empty() {
        0.62
    } else {
        1.0
    };
    if (duck.target - target).abs() > 1e-4 {
        duck.target = target;
    }
}

/// Puts the bundled Fira Mono font in place of Bevy's default font, which every text uses unless
/// it picks another. Must run before `bevy_text` first reads the fonts (in `PostUpdate`): it
/// doesn't notice a font replaced later.
pub fn use_ui_font(mut fonts: ResMut<Assets<Font>>) {
    if let Err(error) = fonts.insert(AssetId::default(), Font::from_bytes(UI_FONT.to_vec())) {
        error!("Couldn't use the UI font, keeping Bevy's: {error}");
        return;
    }
    debug!("Using Fira Mono for all text");
}

/// Hide the menus under an open [`SettingsScreen`]: its backdrop lets the background artwork show
/// through, and bright text would too. They're hidden rather than despawned, so typed text stays
/// and the button that opened the screen can get keyboard focus back.
fn hide_menus_under_settings(
    settings: Query<(), SettingsScreen>,
    mut menus: Query<&mut Visibility, With<HiddenUnderSettings>>,
) {
    let visibility = if settings.is_empty() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut menu in &mut menus {
        menu.set_if_neq(visibility);
    }
}

/// Main-menu fields read when the Join button is activated.
#[derive(SystemParam)]
struct JoinButtonFields<'w, 's> {
    address: Query<'w, 's, &'static EditableText, With<AddressInput>>,
    last_address: ResMut<'w, LastAddress>,
    message: Query<'w, 's, (&'static mut Text, Option<&'static mut TextColor>), With<MenuMessage>>,
}

/// Optional lobby resources used when copying the relay room code.
#[derive(SystemParam)]
struct RoomCopyFields<'w, 's> {
    clipboard: Option<ResMut<'w, Clipboard>>,
    relay_status: Option<Res<'w, crate::network::RelayRoomStatus>>,
    session_code: Query<'w, 's, &'static crate::network::SessionRoomCode>,
    copy_buttons: Query<'w, 's, &'static mut lobby::CopyRoomCodeButton>,
}

#[allow(clippy::too_many_arguments)]
fn on_menu_button(
    trigger: On<Activate>,
    buttons: Query<&MenuButton>,
    session_menu_open: Query<(), With<session_menu::SessionMenuScreen>>,
    mut join_fields: JoinButtonFields,
    mut room_copy: RoomCopyFields,
    volume_check: Option<Res<sound::VolumeCheckSound>>,
    rebinding: Option<Res<controls::Rebinding>>,
    mut commands: Commands,
) {
    // While waiting for a binding, ignore button clicks so binding `Mouse left` can't also
    // activate whatever button sits under the cursor.
    if rebinding.is_some() {
        return;
    }
    let Ok(button) = buttons.get(trigger.entity) else {
        return;
    };
    match button {
        // A failure leaves the app in this menu, and `show_session_end_reason` shows why.
        MenuButton::Host => commands.queue_handled(HostSession { addr: HOST_ADDR }, warn),
        MenuButton::PlayWithBots => commands.queue_handled(HostSoloSession, warn),
        MenuButton::Join => {
            let typed = join_fields
                .address
                .single()
                .map(|text| text.value().to_string())
                .unwrap_or_default();
            main_menu::join(
                &typed,
                &mut join_fields.last_address,
                &mut commands,
                &mut join_fields.message,
            );
        }
        MenuButton::Quit => {
            commands.write_message(AppExit::Success);
        }
        MenuButton::JoinLan(addr) => {
            commands.queue_handled(JoinSession { addr: *addr }, warn);
        }
        MenuButton::Cancel => commands.queue(LeaveSession),
        MenuButton::OpenSetup(game) => commands.queue(OpenMinigameSetup(*game)),
        MenuButton::Start(game) => commands.queue(StartMinigame(*game)),
        MenuButton::PickPaddleShape(shape) => commands.queue(PickPaddleShape(*shape)),
        MenuButton::PickPaddleSkin(skin) => commands.queue(PickPaddleSkin(*skin)),
        MenuButton::PickShootoutTeam(pick) => commands.queue(PickShootoutTeam(*pick)),
        MenuButton::PickShooter3dTeam(pick) => commands.queue(PickShooter3dTeam(*pick)),
        MenuButton::PickMeleeLoadout(loadout) => commands.queue(PickMeleeLoadout(*loadout)),
        MenuButton::PickMeleeTeam(pick) => commands.queue(PickMeleeTeam(*pick)),
        MenuButton::StartParty => commands.queue(StartParty),
        MenuButton::ChangeRounds(change) => commands.queue(ChangeRounds(*change)),
        MenuButton::ChangeBots(change) => commands.queue(ChangeBots(*change)),
        MenuButton::PartyGames => commands.queue(party_games::OpenPartyGames),
        MenuButton::ClosePartyGames => commands.queue(party_games::ClosePartyGames),
        MenuButton::TogglePartyGame(game) => commands.queue(TogglePartyGame(*game)),
        MenuButton::SetAllPartyGames(all) => commands.queue(SetAllPartyGames(*all)),
        MenuButton::Controls => {
            commands.queue(session_menu::ClearSessionConfirm);
            commands.queue(controls::OpenControls);
        }
        MenuButton::CloseControls => commands.queue(controls::CloseControls),
        MenuButton::ShowControls(game) => commands.queue(controls::ShowControlsFor(*game)),
        MenuButton::ResetGameControls => commands.queue(controls::ResetGameControls),
        MenuButton::ResetAllControls => commands.queue(controls::ResetAllControls),
        MenuButton::Rebind(action, column) => commands.queue(controls::StartRebinding {
            action: *action,
            column: *column,
            button: trigger.entity,
        }),
        MenuButton::ChangeAimSensitivity(control, steps) => commands.queue(ChangeAimSensitivity {
            control: *control,
            steps: *steps,
        }),
        MenuButton::ToggleInvertY => commands.queue(ToggleInvertY),
        MenuButton::Display => {
            commands.queue(session_menu::ClearSessionConfirm);
            commands.queue(display::OpenDisplay);
        }
        MenuButton::CloseDisplay => commands.queue(display::CloseDisplay),
        MenuButton::ToggleDisplay(toggle) => commands.queue(ToggleDisplay(*toggle)),
        MenuButton::ChangeFov(steps) => commands.queue(ChangeFov(*steps)),
        MenuButton::ChangeFpsCap(steps) => commands.queue(ChangeFpsCap(*steps)),
        MenuButton::ResetDisplay => commands.queue(ResetDisplaySettings),
        MenuButton::MinigameSettings(game) => {
            commands.queue(minigame_settings::OpenMinigameSettings(*game));
        }
        MenuButton::CloseMinigameSettings => {
            commands.queue(minigame_settings::CloseMinigameSettings);
        }
        MenuButton::ChangeSetting(setting, by) => commands.queue(ChangeSetting {
            setting: *setting,
            by: *by,
        }),
        MenuButton::ResetMinigameSettings(game) => {
            commands.queue(ResetMinigameSettings(*game));
        }
        MenuButton::Sound => {
            commands.queue(session_menu::ClearSessionConfirm);
            commands.queue(sound::OpenSound);
        }
        MenuButton::CloseSound => commands.queue(sound::CloseSound),
        MenuButton::ChangeVolume(control, steps) => {
            commands.queue(ChangeVolume {
                control: *control,
                steps: *steps,
            });
            // Queued after the change, so it plays at the new volume.
            sound::check_volume(*control, volume_check.as_deref(), &mut commands);
        }
        MenuButton::ResetSound => {
            commands.queue(ResetVolumeSettings);
            sound::check_volume(
                VolumeControl::Master,
                volume_check.as_deref(),
                &mut commands,
            );
        }
        MenuButton::CloseSessionMenu => commands.queue(session_menu::CloseSessionMenu),
        MenuButton::ReturnToLobby => {
            if !session_menu_open.is_empty() {
                commands.queue(session_menu::ConfirmSessionAction(
                    session_menu::PendingConfirm::ReturnToLobby,
                ));
            } else {
                commands.queue(ReturnToLobby);
            }
        }
        MenuButton::LeaveToMainMenu => {
            commands.queue(session_menu::ConfirmSessionAction(
                session_menu::PendingConfirm::LeaveToMainMenu,
            ));
        }
        MenuButton::UpdateGame => commands.queue(updater::StartUpdate),
        MenuButton::ToggleUpdateChecks => commands.queue(updater::ToggleUpdateChecks),
        MenuButton::CopyRoomCode => {
            let code = room_copy.session_code.iter().find_map(|c| c.code()).or(
                match room_copy.relay_status.as_deref() {
                    Some(crate::network::RelayRoomStatus::Ready(code)) => Some(*code),
                    _ => None,
                },
            );
            if let Some(code) = code {
                if let Some(mut clipboard) = room_copy.clipboard {
                    if let Err(err) = clipboard.set_text(code.as_str()) {
                        warn!("Couldn't copy room code to clipboard: {err}");
                    } else {
                        info!("Copied room code {code} to clipboard");
                    }
                }
                for mut button in &mut room_copy.copy_buttons {
                    button.copied_timer.reset();
                }
            }
        }
        MenuButton::Emote(emote) => commands.queue(SendEmote(*emote)),
        MenuButton::Bet(seat) => commands.queue(PlaceBet(*seat)),
        MenuButton::VoteMinigame(choice) => commands.queue(VoteMinigame(*choice)),
    }
}

/// Live elapsed seconds shown on the [`AppState::Connecting`] screen.
#[derive(Component)]
struct ConnectingElapsed(f32);

fn spawn_connecting_screen(target: Option<Res<ConnectingTarget>>, mut commands: Commands) {
    let headline = target
        .and_then(|t| t.0.clone())
        .unwrap_or_else(|| "Connecting...".into());
    commands.spawn((
        screen(AppState::Connecting),
        children![
            label(headline, 32.0, Color::WHITE),
            (ConnectingElapsed(0.0), label("0s", 18.0, HINT_COLOR)),
            (menu_button(MenuButton::Cancel, "Cancel"), AutoFocus),
        ],
    ));
}

fn update_connecting_elapsed(
    time: Res<Time>,
    mut elapsed: Query<(&mut ConnectingElapsed, &mut Text)>,
) {
    for (mut timer, mut text) in &mut elapsed {
        timer.0 += time.delta_secs();
        let shown = format!("{}s", timer.0 as u32);
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

fn cancel_connecting_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let cancel = keys.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if cancel {
        commands.queue(LeaveSession);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::controls::{CloseControls, OpenControls};
    use super::display::{CloseDisplay, OpenDisplay};
    use super::hide_menus_under_settings;
    use super::session_menu::{OpenSessionMenu, SessionMenuScreen};
    use super::sound::{CloseSound, OpenSound};
    use super::widgets::{HiddenUnderSettings, screen};
    use crate::app_state::AppState;
    use crate::controls::Controls;
    use crate::minigames::register_all;

    #[test]
    fn settings_screens_hide_the_menus_under_them_until_they_close() {
        register_all();
        let mut app = App::new();
        app.init_resource::<Controls>();
        app.add_systems(PostUpdate, hide_menus_under_settings);
        let lobby = app.world_mut().spawn(screen(AppState::InSession)).id();
        app.world_mut().commands().queue(OpenSessionMenu);
        app.update();
        let backdrop = app
            .world_mut()
            .query_filtered::<Entity, With<SessionMenuScreen>>()
            .single(app.world())
            .unwrap();
        let widgets = app.world().get::<Children>(backdrop).unwrap()[0];
        assert!(app.world().get::<HiddenUnderSettings>(widgets).is_some());

        let check = |app: &mut App, expected: Visibility, when: &str| {
            app.update();
            for menu in [lobby, widgets] {
                let shown = *app.world().get::<Visibility>(menu).unwrap();
                assert_eq!(shown, expected, "{when}");
            }
            // It still dims what's under the settings screen.
            let backdrop = *app.world().get::<Visibility>(backdrop).unwrap();
            assert_eq!(backdrop, Visibility::Inherited, "{when}");
        };
        check(&mut app, Visibility::Inherited, "nothing open");
        app.world_mut().commands().queue(OpenControls);
        check(&mut app, Visibility::Hidden, "Controls open");
        app.world_mut().commands().queue(CloseControls);
        check(&mut app, Visibility::Inherited, "Controls closed");
        app.world_mut().commands().queue(OpenDisplay);
        check(&mut app, Visibility::Hidden, "Display open");
        app.world_mut().commands().queue(CloseDisplay);
        check(&mut app, Visibility::Inherited, "Display closed");
        app.world_mut().commands().queue(OpenSound);
        check(&mut app, Visibility::Hidden, "Sound open");
        app.world_mut().commands().queue(CloseSound);
        check(&mut app, Visibility::Inherited, "Sound closed");
    }
}
