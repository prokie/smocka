//! All local UI: one file per screen, plus the shared widgets they are built from.

mod background;
mod controls;
mod emotes;
mod lobby;
mod main_menu;
mod minigame_settings;
mod next_match;
mod notices;
mod party;
mod results;
mod session_menu;
mod setup;
mod sound;
mod standings;
mod watching;
mod widgets;

pub use main_menu::{AddressInput, MenuMessage, NameInput};

use bevy::app::OnAppExitSystems;
use bevy::clipboard::Clipboard;
use bevy::ecs::error::warn;
use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::TabNavigationPlugin;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use bevy::window::WindowCloseRequested;

use crate::app_state::AppState;
use crate::config::network::HOST_ADDR;
use crate::controls::{ControlAction, Controls};
use crate::emotes::{Emote, SendEmote};
use crate::minigames::Minigame;
use crate::minigames::pong_paddle::{PaddleShape, PickPaddleShape};
use crate::minigames::settings::{ChangeSetting, SettingId};
use crate::minigames::shootout::team::{PickShootoutTeam, TeamPick};
use crate::network::{HostSession, LeaveSession, close_session};
use crate::party::{ChangeRounds, StartParty};
use crate::profile::{LastAddress, LocalProfile};
use crate::session::{OpenMinigameSetup, ReturnToLobby, SessionPhase, StartMinigame};
use crate::sound::{ChangeVolume, VolumeControl, VolumeSettings};
use crate::updater::{self, UpdateSettings, UpdateState};
use widgets::{HINT_COLOR, label, menu_button, screen};

/// The font for all text.
const UI_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/FiraMono-Regular.ttf"
));

/// What a menu button does when activated.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuButton {
    Host,
    Join,
    Quit,
    Cancel,
    /// Host only: open the pre-game setup screen for a minigame from the lobby.
    OpenSetup(Minigame),
    /// Host only: start a minigame from its setup screen (or the lobby).
    Start(Minigame),
    /// Pick this player's Pong / Pong Royale paddle shape on the setup screen.
    PickPaddleShape(PaddleShape),
    /// Pick this player's Shootout team on the setup screen.
    PickShootoutTeam(TeamPick),
    StartParty,
    /// Change how many rounds the next party has by this many.
    ChangeRounds(i32),
    /// Open the Controls screen.
    Controls,
    /// Close the Controls screen.
    CloseControls,
    /// Put every control back to its default.
    ResetControls,
    /// Bind the next key, gamepad button or stick push to this action's binding (from 0).
    Rebind(ControlAction, usize),
    /// Open the Sound screen.
    Sound,
    /// Close the Sound screen.
    CloseSound,
    /// Change one of the volumes by this many steps.
    ChangeVolume(VolumeControl, i32),
    /// Open this minigame's settings screen (the host, in the lobby).
    MinigameSettings(Minigame),
    /// Close the minigame settings screen.
    CloseMinigameSettings,
    /// Change a minigame setting by this many.
    ChangeSetting(SettingId, i32),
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
}

/// All local UI. Needs a renderer, so headless tests leave it out.
pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        // `Tab` / `Shift+Tab` move between fields and buttons. Not part of `DefaultPlugins`.
        if !app.is_plugin_added::<TabNavigationPlugin>() {
            app.add_plugins(TabNavigationPlugin);
        }
        app.add_plugins(background::MenuBackgroundPlugin);
        // Only the real game remembers the player's name, last address, controls and volumes;
        // headless tests start with none of them.
        app.insert_resource(LocalProfile::load());
        app.insert_resource(LastAddress::load());
        app.insert_resource(Controls::load());
        app.insert_resource(VolumeSettings::load());
        app.insert_resource(UpdateSettings::load());
        app.init_resource::<UpdateState>();
        app.add_systems(PreStartup, use_ui_font);
        app.add_systems(
            Startup,
            (sound::load_volume_check, emotes::load_emote_assets),
        );
        app.init_resource::<main_menu::NameEdited>();
        app.add_systems(
            OnEnter(AppState::MainMenu),
            (main_menu::spawn_main_menu, updater::check_on_main_menu),
        );
        app.add_systems(OnExit(AppState::MainMenu), main_menu::save_profile);
        // Quitting (the Quit button or closing the window) never leaves the main menu, so save a
        // new name on the way out too. Runs after the window's own exit systems, which send
        // `AppExit` in `Last`.
        app.add_systems(
            Last,
            main_menu::save_profile
                .in_set(OnAppExitSystems)
                .run_if(on_message::<AppExit>),
        );
        app.add_systems(OnEnter(AppState::Connecting), spawn_connecting_screen);
        app.add_systems(
            OnEnter(AppState::InSession),
            (
                spawn_menu_hint,
                notices::spawn_notice_area,
                emotes::spawn_emote_hud,
                watching::spawn_watching_text,
                standings::spawn_standings_overlay,
            ),
        );
        app.add_systems(OnEnter(SessionPhase::Lobby), lobby::spawn_lobby_screen);
        for game in Minigame::ALL {
            app.add_systems(
                OnEnter(SessionPhase::Setup(game)),
                setup::spawn_setup_screen,
            );
        }
        app.add_systems(
            OnEnter(SessionPhase::Results),
            results::spawn_results_screen,
        );
        app.add_systems(
            OnEnter(SessionPhase::Standings),
            standings::spawn_standings_screen,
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
        app.add_observer(lobby::on_swatch);
        app.add_observer(notices::notice_player_left);
        app.add_observer(emotes::on_emote_received);
        app.add_systems(
            Update,
            (
                (
                    widgets::style_buttons,
                    widgets::scroll_focus_into_view,
                    widgets::show_scrollbars_when_needed,
                    widgets::style_scrollbar_thumbs,
                ),
                (
                    main_menu::join_on_enter.run_if(main_menu::address_input_focused),
                    main_menu::show_session_end_reason,
                    main_menu::sync_update_ui,
                    main_menu::follow_name_input,
                )
                    .run_if(in_state(AppState::MainMenu)),
                (
                    controls::close_controls_on_escape
                        .run_if(not(resource_exists::<controls::Rebinding>)),
                    controls::capture_control.run_if(resource_exists::<controls::Rebinding>),
                    controls::update_control_labels,
                )
                    .chain()
                    .run_if(any_with_component::<controls::ControlsScreen>),
                save_controls
                    .run_if(resource_changed::<Controls>.and_then(not(resource_added::<Controls>))),
                (sound::close_sound_on_escape, sound::update_volume_labels)
                    .run_if(any_with_component::<sound::SoundScreen>),
                save_volume.run_if(
                    resource_changed::<VolumeSettings>
                        .and_then(not(resource_added::<VolumeSettings>)),
                ),
                (
                    // While connecting, `Esc` cancels; in a session it toggles the Escape menu
                    // unless a settings screen is on top to consume `Esc` first.
                    cancel_connecting_on_escape.run_if(in_state(AppState::Connecting)),
                    session_menu::toggle_on_escape.run_if(
                        in_state(AppState::InSession)
                            .and_then(not(any_with_component::<controls::ControlsScreen>))
                            .and_then(not(any_with_component::<sound::SoundScreen>))
                            .and_then(not(any_with_component::<
                                minigame_settings::MinigameSettingsScreen,
                            >)),
                    ),
                    session_menu::update_back_to_lobby_button
                        .run_if(any_with_component::<session_menu::SessionMenuScreen>),
                ),
                (
                    minigame_settings::update_setting_values,
                    minigame_settings::close_on_escape,
                )
                    .run_if(any_with_component::<minigame_settings::MinigameSettingsScreen>),
                (
                    lobby::update_player_list,
                    lobby::update_swatches,
                    lobby::update_lobby_hint,
                    lobby::update_room_code_bar,
                    lobby::dim_disabled_thumbnails,
                    lobby::update_thumbnails,
                    lobby::update_round_picker,
                )
                    .run_if(in_state(SessionPhase::Lobby)),
                (
                    setup::update_setup_settings,
                    setup::update_setup_players,
                    setup::update_paddle_shape_cards,
                    setup::update_shootout_team_cards,
                    setup::update_setup_hint,
                    lobby::update_thumbnails,
                )
                    .run_if(setup::in_setup),
                results::update_results_screen.run_if(in_state(SessionPhase::Results)),
                standings::update_standings_screen.run_if(
                    in_state(SessionPhase::Standings)
                        .or_else(in_state(SessionPhase::NextRound))
                        .or_else(in_state(SessionPhase::PartyOver)),
                ),
                party::update_next_round_screen.run_if(in_state(SessionPhase::NextRound)),
                party::update_party_over_screen.run_if(in_state(SessionPhase::PartyOver)),
                (
                    next_match::update_next_match_screen,
                    next_match::update_bracket_view,
                    next_match::restart_countdown_for_a_new_match,
                )
                    .run_if(in_state(SessionPhase::NextMatch)),
                widgets::update_countdowns,
                (
                    widgets::vote_skip_on_input.run_if(
                        not(any_with_component::<session_menu::SessionMenuScreen>)
                            .and_then(not(any_with_component::<controls::ControlsScreen>))
                            .and_then(not(any_with_component::<sound::SoundScreen>)),
                    ),
                    widgets::update_skip_hints,
                )
                    .run_if(any_with_component::<widgets::SkipHint>),
                notices::expire_notices,
                (
                    watching::update_watching_text,
                    standings::update_standings_overlay,
                    emotes::send_emote_on_input,
                    emotes::sync_emote_bar_visibility,
                    emotes::expire_hud_emote_pills,
                )
                    .run_if(in_state(AppState::InSession)),
                close_session.run_if(on_message::<WindowCloseRequested>),
            ),
        );
        app.add_systems(
            PostUpdate,
            emotes::animate_world_bubbles
                .before(TransformSystems::Propagate)
                .run_if(in_state(AppState::InSession)),
        );
        app.add_systems(
            Update,
            (
                updater::poll_update_check,
                updater::poll_update_install,
                save_update_settings.run_if(
                    resource_changed::<UpdateSettings>
                        .and_then(not(resource_added::<UpdateSettings>)),
                ),
            ),
        );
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

/// Main-menu fields read when the Join button is activated.
#[derive(SystemParam)]
struct JoinButtonFields<'w, 's> {
    address: Query<'w, 's, &'static EditableText, With<AddressInput>>,
    last_address: ResMut<'w, LastAddress>,
    message: Query<'w, 's, &'static mut Text, With<MenuMessage>>,
}

/// Optional lobby resources used when copying the relay room code.
#[derive(SystemParam)]
struct RoomCopyFields<'w, 's> {
    clipboard: Option<ResMut<'w, Clipboard>>,
    relay_status: Option<Res<'w, crate::network::RelayRoomStatus>>,
    session_code: Query<'w, 's, &'static crate::network::SessionRoomCode>,
    copy_buttons: Query<'w, 's, &'static mut lobby::CopyRoomCodeButton>,
}

fn on_menu_button(
    trigger: On<Activate>,
    buttons: Query<&MenuButton>,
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
        MenuButton::Cancel => commands.queue(LeaveSession),
        MenuButton::OpenSetup(game) => commands.queue(OpenMinigameSetup(*game)),
        MenuButton::Start(game) => commands.queue(StartMinigame(*game)),
        MenuButton::PickPaddleShape(shape) => commands.queue(PickPaddleShape(*shape)),
        MenuButton::PickShootoutTeam(pick) => commands.queue(PickShootoutTeam(*pick)),
        MenuButton::StartParty => commands.queue(StartParty),
        MenuButton::ChangeRounds(change) => commands.queue(ChangeRounds(*change)),
        MenuButton::Controls => commands.queue(controls::OpenControls),
        MenuButton::CloseControls => commands.queue(controls::CloseControls),
        MenuButton::ResetControls => commands.queue(controls::ResetControls),
        MenuButton::Rebind(action, slot) => commands.queue(controls::StartRebinding {
            action: *action,
            slot: *slot,
            button: trigger.entity,
        }),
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
        MenuButton::Sound => commands.queue(sound::OpenSound),
        MenuButton::CloseSound => commands.queue(sound::CloseSound),
        MenuButton::ChangeVolume(control, steps) => {
            commands.queue(ChangeVolume {
                control: *control,
                steps: *steps,
            });
            // Queued after the change, so it plays at the new volume.
            sound::check_volume(*control, volume_check.as_deref(), &mut commands);
        }
        MenuButton::CloseSessionMenu => commands.queue(session_menu::CloseSessionMenu),
        MenuButton::ReturnToLobby => {
            commands.queue(session_menu::CloseSessionMenu);
            commands.queue(ReturnToLobby);
        }
        MenuButton::LeaveToMainMenu => commands.queue(LeaveSession),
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
    }
}

/// Remember changed controls for the next launch. Separate from changing them, so tests of the
/// Controls screen never write to the developer's settings.
fn save_controls(controls: Res<Controls>) {
    controls.save();
}

/// Remember changed volumes for the next launch. Separate from changing them, like
/// [`save_controls`].
fn save_volume(settings: Res<VolumeSettings>) {
    settings.save();
}

/// Remember whether automatic update checks are on for the next launch. Separate from toggling,
/// like [`save_controls`].
fn save_update_settings(settings: Res<UpdateSettings>) {
    settings.save();
}

fn spawn_connecting_screen(mut commands: Commands) {
    commands.spawn((
        screen(AppState::Connecting),
        children![
            label("Connecting...", 32.0, Color::WHITE),
            menu_button(MenuButton::Cancel, "Cancel"),
        ],
    ));
}

fn spawn_menu_hint(mut commands: Commands) {
    commands.spawn((
        DespawnOnExit(AppState::InSession),
        Node {
            position_type: PositionType::Absolute,
            left: px(12),
            bottom: px(8),
            ..default()
        },
        children![label("Esc: menu", 16.0, HINT_COLOR)],
    ));
}

fn cancel_connecting_on_escape(keys: Res<ButtonInput<KeyCode>>, mut commands: Commands) {
    if keys.just_pressed(KeyCode::Escape) {
        commands.queue(LeaveSession);
    }
}
