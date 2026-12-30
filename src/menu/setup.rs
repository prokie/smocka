//! The pre-game setup screen shown after the host picks a minigame in the lobby and before they
//! click "Start game".
//!
//! Every minigame gets this screen: the host can tweak its settings here (with joiners seeing the
//! live values), everyone sees who is in the session, for Pong and Pong Royale every player picks
//! their [`PaddleShape`] and [`PaddleSkin`](crate::minigames::paddle_skin::PaddleSkin), for
//! Shootout or 3D Shooter in team mode every player picks their [`TeamPick`], and for Icefall Keep
//! their hero.

mod heroes;
mod melee_preview;
mod paddles;
mod preview;
mod teams;

use bevy::input_focus::AutoFocus;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use lightyear::prelude::*;

pub use heroes::has_hero_pick;
use heroes::{hero_slot_width, spawn_hero_picker, spawn_hero_stage, turn_hero, update_hero_cards};
use melee_preview::{spawn_melee_preview_stage, update_melee_preview};
pub use paddles::has_paddle_pick;
use paddles::{paddle_shape_slot_width, spawn_paddle_picker, update_paddle_cards};
use preview::propagate_preview_layer_on_ready;
pub use teams::{has_melee_loadout_pick, has_team_pick};
use teams::{
    melee_teams_enabled, spawn_melee_pickers, spawn_team_picker, team_pick_slot_width,
    team_picker_enabled, update_melee_setup_cards, update_team_cards,
};
#[cfg(test)]
use {
    melee_preview::{MeleePreviewGear, MeleePreviewTitle},
    paddles::PaddleShapeCard,
    teams::{
        MeleeLoadoutBadge, MeleeLoadoutCard, MeleeTeamPickCard, MeleeTeamPicker, TeamPickCard,
        TeamPicker, TeamThumbnailSlot,
    },
};

use super::MenuButton;
use super::lobby::{Thumbnail, picker, player_label, setting_name_width, show_pick};
use super::widgets::{
    HINT_COLOR, ROW_FONT_SIZE, ShownRows, label, menu_button, player_row, player_row_ending,
    player_row_ending_colored, primary_wide_button, screen, show_rows_with, status_line,
    text_slot_width,
};
use crate::minigames::Minigame;
use crate::minigames::icefall::heroes::PlayerHero;
use crate::minigames::melee::loadout::{Loadout, PlayerMeleeLoadout, PlayerMeleeTeam};
use crate::minigames::pong_paddle::{PaddleShape, PlayerPaddleShape};
use crate::minigames::settings::{PublishedSettings, SettingId};
use crate::minigames::shooter3d::team::PlayerShooter3dTeam;
use crate::minigames::shootout::team::PlayerShootoutTeam;
use crate::minigames::teams::{Team, TeamPick, all_picked_same_team};
use crate::network::Hosting;
use crate::players::{Player, local_peer_id};
use crate::session::SessionPhase;

/// Pre-game setup screen shown before starting a minigame from the lobby.
pub(super) struct SetupMenuPlugin;

impl Plugin for SetupMenuPlugin {
    fn build(&self, app: &mut App) {
        for game in Minigame::ALL {
            app.add_systems(OnEnter(SessionPhase::Setup(game)), spawn_setup_screen);
        }
        app.add_systems(
            OnEnter(SessionPhase::Setup(Minigame::Melee)),
            spawn_melee_preview_stage.after(spawn_setup_screen),
        );
        app.add_systems(
            OnEnter(SessionPhase::Setup(Minigame::IcefallKeep)),
            spawn_hero_stage.after(spawn_setup_screen),
        );
        app.add_observer(propagate_preview_layer_on_ready);
        app.add_systems(
            Update,
            (
                update_setup_settings,
                update_setup_players,
                update_paddle_cards,
                update_team_cards,
                update_melee_setup_cards,
                update_melee_preview,
                update_hero_cards,
                turn_hero,
                update_setup_hint,
                super::lobby::update_thumbnails,
            )
                .run_if(in_setup),
        );
    }
}

const SETUP_THUMBNAIL_WIDTH: f32 = 320.0;

/// Shows the value of one minigame setting on the setup screen.
#[derive(Component, Debug)]
pub(super) struct SetupSettingValue(pub SettingId);

/// The list of players on the setup screen, rebuilt when anyone joins, leaves, or changes pick.
#[derive(Component)]
pub(super) struct SetupPlayerList;

/// Status line below the setup screen's action buttons.
#[derive(Component)]
pub(super) struct SetupHint;

/// Run condition: true while the session is on any minigame's [`SessionPhase::Setup`] screen.
pub(super) fn in_setup(phase: Option<Res<State<SessionPhase>>>) -> bool {
    phase.is_some_and(|phase| matches!(*phase.get(), SessionPhase::Setup(_)))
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

/// Trailing tag on one row in [`SetupPlayerList`].
#[derive(PartialEq, Eq)]
enum SetupRowEnding {
    PaddleShape(&'static str),
    ShootoutTeam(TeamPick),
    MeleeLoadout {
        loadout: &'static str,
        team: Option<TeamPick>,
    },
    Hero(&'static str),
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
            children![
                label(info.name, 48.0, Color::WHITE),
                (
                    Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(4),
                        ..default()
                    },
                    children![
                        label(info.summary, 18.0, Color::srgb(0.86, 0.88, 0.94)),
                        label(info.controls_hint, 15.0, HINT_COLOR),
                    ],
                ),
            ],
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
        spawn_paddle_picker(right, image, commands);
    } else if has_team_pick(game) {
        spawn_team_picker(right, game, info.thumbnail, image, commands);
    } else if has_melee_loadout_pick(game) {
        spawn_melee_pickers(right, commands);
    } else if has_hero_pick(game) {
        spawn_hero_picker(right, commands);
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
                    primary_wide_button(MenuButton::Start(game), "Start game"),
                    AutoFocus,
                ),
            ],
        ));
    }
    commands
        .entity(root)
        .with_child((SetupHint, status_line("", HINT_COLOR)));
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

/// Rebuild the player roster on the setup screen whenever players, paddle picks, or team picks
/// change.
type SetupPlayerRow<'w> = (
    &'w Player,
    Option<&'w PlayerPaddleShape>,
    Option<&'w PlayerShootoutTeam>,
    Option<&'w PlayerShooter3dTeam>,
    Option<&'w PlayerMeleeLoadout>,
    Option<&'w PlayerMeleeTeam>,
    Option<&'w PlayerHero>,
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
    let show_team_pick =
        has_team_pick(game) && team_picker_enabled(game, settings.as_deref().copied());
    let show_melee = has_melee_loadout_pick(game);
    let show_melee_teams = show_melee && melee_teams_enabled(settings.as_deref().copied());
    let you = local_peer_id(&clients);
    let mut players: Vec<_> = players.iter().collect();
    players.sort_by_key(|(player, ..)| player.number);
    let rows: Vec<SetupRow> = players
        .into_iter()
        .map(
            |(player, shape, shootout_team, shooter3d_team, melee_loadout, melee_team, hero)| {
                let (base, shape) = setup_player_row(game, player, you, shape.map(|s| s.0));
                let ending = if let Some(shape) = shape {
                    Some(SetupRowEnding::PaddleShape(shape))
                } else if show_team_pick {
                    let pick = match game {
                        Minigame::Shooter3d => shooter3d_team.map_or(TeamPick::Auto, |t| t.0),
                        _ => shootout_team.map_or(TeamPick::Auto, |t| t.0),
                    };
                    Some(SetupRowEnding::ShootoutTeam(pick))
                } else if show_melee {
                    Some(SetupRowEnding::MeleeLoadout {
                        loadout: melee_loadout.map_or(Loadout::Knight, |l| l.0).name(),
                        team: show_melee_teams.then(|| melee_team.map_or(TeamPick::Auto, |t| t.0)),
                    })
                } else if has_hero_pick(game) {
                    let hero = hero.copied().unwrap_or_default().0;
                    Some(SetupRowEnding::Hero(hero.name()))
                } else {
                    None
                };
                SetupRow {
                    base,
                    ending,
                    color: player.color,
                }
            },
        )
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
            Some(SetupRowEnding::Hero(hero)) => {
                let width = hero_slot_width();
                list.with_child(player_row_ending(&row.base, row.color, hero, width));
            }
            None => {
                list.with_child(player_row(&row.base, row.color));
            }
        },
    );
}

type SetupHintPlayer<'w> = (
    &'w Player,
    Option<&'w PlayerShootoutTeam>,
    Option<&'w PlayerShooter3dTeam>,
    Option<&'w PlayerMeleeTeam>,
);

/// Keep the setup screen's Start button and hint in sync with the player count (and warn if every
/// player explicitly picked the same team in team mode).
pub(super) fn update_setup_hint(
    phase: Res<State<SessionPhase>>,
    settings: Option<Single<&PublishedSettings>>,
    players: Query<SetupHintPlayer>,
    hosting: Hosting,
    mut hint: Single<&mut Text, With<SetupHint>>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let SessionPhase::Setup(game) = *phase.get() else {
        return;
    };
    let startable = players.iter().len() >= game.info().min_players;
    let picked_same_team = (startable
        && has_team_pick(game)
        && team_picker_enabled(game, settings.as_deref().copied()))
    .then(|| {
        all_picked_same_team(
            players
                .iter()
                .map(|(_, shootout, shooter3d, _)| match game {
                    Minigame::Shooter3d => shooter3d.map_or(TeamPick::Auto, |t| t.0),
                    _ => shootout.map_or(TeamPick::Auto, |t| t.0),
                }),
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
                .map(|(_, _, _, team)| team.map_or(TeamPick::Auto, |t| t.0)),
        )
    })
    .flatten();
    let same_team = picked_same_team.or(melee_same_team);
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
    use bevy::input_focus::InputFocus;
    use bevy::prelude::*;
    use bevy::ui::UiGlobalTransform;
    use lightyear::prelude::{Client, Connected, LocalId, PeerId, RemoteId};

    use super::{
        MeleeLoadoutBadge, MeleeLoadoutCard, MeleePreviewGear, MeleePreviewTitle,
        MeleeTeamPickCard, MeleeTeamPicker, PaddleShapeCard, TeamPickCard, TeamPicker,
        TeamThumbnailSlot, has_paddle_pick, has_team_pick, setup_hint, setup_player_row,
        spawn_setup_screen_for, update_melee_preview, update_melee_setup_cards,
        update_setup_players, update_setup_settings, update_team_cards,
    };
    use crate::menu::MenuButton;
    use crate::menu::lobby::Thumbnail;
    use crate::menu::widgets::tests::{assert_text_measured, text_layout_app};
    use crate::minigames::melee::MODE_SETTING as MELEE_MODE_SETTING;
    use crate::minigames::melee::loadout::{Loadout, MeleeMode, PlayerMeleeLoadout};
    use crate::minigames::pong_paddle::{PaddleShape, PlayerPaddleShape};
    use crate::minigames::racing::TRACK_SETTING;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::settings::{PublishedSettings, SettingValues};
    use crate::minigames::shootout::MODE_SETTING;
    use crate::minigames::shootout::team::{PlayerShootoutTeam, ShootoutMode, TeamPick};
    use crate::minigames::{Minigame, register_all};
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
        assert!(has_team_pick(Minigame::Shooter3d));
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
        register_all();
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
        use bevy::ecs::system::RunSystemOnce;
        use bevy::input_focus::tab_navigation::{NavAction, TabIndex, TabNavigation};
        use bevy::input_focus::{FocusCause, InputFocus};
        use bevy::ui::InteractionDisabled;

        register_all();
        let tab_cycle = |app: &mut App| -> Vec<Entity> {
            // `text_layout_app` omits `VisibilityPlugin`, so mark nodes visible for `TabNavigation`.
            for mut inherited in app
                .world_mut()
                .query_filtered::<&mut InheritedVisibility, With<Visibility>>()
                .iter_mut(app.world_mut())
            {
                *inherited = InheritedVisibility::VISIBLE;
            }
            app.world_mut()
                .run_system_once(|nav: TabNavigation| {
                    let mut visited = Vec::new();
                    let mut focus = InputFocus::default();
                    for _ in 0..32 {
                        let Ok(next) = nav.navigate(&focus, NavAction::Next) else {
                            break;
                        };
                        if visited.contains(&next) {
                            break;
                        }
                        visited.push(next);
                        focus.set(next, FocusCause::Navigated);
                    }
                    visited
                })
                .unwrap()
        };

        let mut app = text_layout_app(1280, 720);
        app.init_resource::<InputFocus>();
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
                update_team_cards,
            ),
        );
        app.update();

        // Free-for-all: thumbnail visible, team picker hidden, cards disabled and skipped by Tab.
        let thumb_display = app
            .world_mut()
            .query_filtered::<&Node, With<TeamThumbnailSlot>>()
            .single(app.world())
            .unwrap()
            .display;
        let picker_display = app
            .world_mut()
            .query_filtered::<&Node, With<TeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(thumb_display, Display::Flex);
        assert_eq!(picker_display, Display::None);

        let cards_state: Vec<_> = app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<TeamPickCard>>(
            )
            .iter(app.world())
            .collect();
        assert_eq!(cards_state.len(), TeamPick::ALL.len());
        let card_entities: Vec<_> = cards_state.iter().map(|(e, ..)| *e).collect();
        for &(_, has_tab, disabled) in &cards_state {
            assert!(!has_tab, "hidden Shootout team card must not have TabIndex");
            assert!(
                disabled,
                "hidden Shootout team card must be InteractionDisabled"
            );
        }
        let reachable = tab_cycle(&mut app);
        assert!(
            card_entities.iter().all(|e| !reachable.contains(e)),
            "Tab must skip hidden Shootout team cards"
        );

        // Switching to Teams mode hides the thumbnail, shows the team picker, and enables Tab.
        let mut picks = SettingValues::default();
        picks.set(MODE_SETTING, ShootoutMode::Teams as u32);
        app.world_mut()
            .entity_mut(published)
            .insert(PublishedSettings(picks));
        app.update();

        let thumb_display = app
            .world_mut()
            .query_filtered::<&Node, With<TeamThumbnailSlot>>()
            .single(app.world())
            .unwrap()
            .display;
        let picker_display = app
            .world_mut()
            .query_filtered::<&Node, With<TeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(thumb_display, Display::None);
        assert_eq!(picker_display, Display::Flex);

        for (_, has_tab, disabled) in app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<TeamPickCard>>(
            )
            .iter(app.world())
        {
            assert!(has_tab, "visible Shootout team card must have TabIndex");
            assert!(
                !disabled,
                "visible Shootout team card must not be InteractionDisabled"
            );
        }
        let reachable = tab_cycle(&mut app);
        assert!(
            card_entities.iter().all(|e| reachable.contains(e)),
            "Tab must reach visible Shootout team cards"
        );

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

        // Switching back to FFA while a team card is focused clears InputFocus and disables cards.
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(card_entities[0], FocusCause::Navigated);
        app.world_mut()
            .entity_mut(published)
            .insert(PublishedSettings(SettingValues::default()));
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
        for (entity, has_tab, disabled) in app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<TeamPickCard>>(
            )
            .iter(app.world())
        {
            assert!(!has_tab, "re-hidden card {entity:?} must lose TabIndex");
            assert!(
                disabled,
                "re-hidden card {entity:?} must regain InteractionDisabled"
            );
        }
    }

    #[test]
    fn melee_setup_shows_loadout_cards_and_toggles_team_picker() {
        use bevy::ecs::system::RunSystemOnce;
        use bevy::input_focus::tab_navigation::{NavAction, TabIndex, TabNavigation};
        use bevy::input_focus::{FocusCause, InputFocus};
        use bevy::ui::InteractionDisabled;

        register_all();
        let tab_cycle = |app: &mut App| -> Vec<Entity> {
            // `text_layout_app` omits `VisibilityPlugin`, so mark nodes visible for `TabNavigation`.
            for mut inherited in app
                .world_mut()
                .query_filtered::<&mut InheritedVisibility, With<Visibility>>()
                .iter_mut(app.world_mut())
            {
                *inherited = InheritedVisibility::VISIBLE;
            }
            app.world_mut()
                .run_system_once(|nav: TabNavigation| {
                    let mut visited = Vec::new();
                    let mut focus = InputFocus::default();
                    for _ in 0..32 {
                        let Ok(next) = nav.navigate(&focus, NavAction::Next) else {
                            break;
                        };
                        if visited.contains(&next) {
                            break;
                        }
                        visited.push(next);
                        focus.set(next, FocusCause::Navigated);
                    }
                    visited
                })
                .unwrap()
        };

        let mut app = text_layout_app(1280, 720);
        app.init_resource::<InputFocus>();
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

        let team_cards: Vec<_> = app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<MeleeTeamPickCard>>()
            .iter(app.world())
            .collect();
        assert_eq!(team_cards.len(), TeamPick::ALL.len());
        let card_entities: Vec<_> = team_cards.iter().map(|(e, ..)| *e).collect();
        for &(_, has_tab, disabled) in &team_cards {
            assert!(!has_tab, "hidden Melee team card must not have TabIndex");
            assert!(
                disabled,
                "hidden Melee team card must be InteractionDisabled"
            );
        }
        let reachable = tab_cycle(&mut app);
        assert!(
            card_entities.iter().all(|e| !reachable.contains(e)),
            "Tab must skip hidden Melee team cards"
        );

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
        for (_, has_tab, disabled) in app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<MeleeTeamPickCard>>()
            .iter(app.world())
        {
            assert!(has_tab, "visible Melee team card must have TabIndex");
            assert!(
                !disabled,
                "visible Melee team card must not be InteractionDisabled"
            );
        }
        let reachable = tab_cycle(&mut app);
        assert!(
            card_entities.iter().all(|e| reachable.contains(e)),
            "Tab must reach visible Melee team cards"
        );

        // Switching back to FFA while a team card holds focus clears InputFocus and disables cards.
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(card_entities[0], FocusCause::Navigated);
        let mut ffa_settings = SettingValues::default();
        ffa_settings.set(MELEE_MODE_SETTING, MeleeMode::FreeForAll as u32);
        app.world_mut()
            .entity_mut(settings_entity)
            .insert(PublishedSettings(ffa_settings));
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
        for (entity, has_tab, disabled) in app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<MeleeTeamPickCard>>()
            .iter(app.world())
        {
            assert!(!has_tab, "re-hidden card {entity:?} must lose TabIndex");
            assert!(
                disabled,
                "re-hidden card {entity:?} must regain InteractionDisabled"
            );
        }
    }

    #[test]
    fn melee_setup_preview_and_active_badge_follow_selected_loadout() {
        register_all();
        let mut app = text_layout_app(1280, 720);
        app.init_resource::<InputFocus>();
        app.insert_resource(State::new(SessionPhase::Setup(Minigame::Melee)));
        app.add_systems(Update, (update_melee_setup_cards, update_melee_preview));

        let local_id = PeerId::Local(1);
        app.world_mut().spawn((
            LocalId(local_id),
            RemoteId(PeerId::Server),
            Client,
            Connected,
        ));
        let player = app
            .world_mut()
            .spawn((
                Player {
                    id: local_id,
                    number: 1,
                    name: "Ada".into(),
                    color: 0,
                },
                PlayerMeleeLoadout(Loadout::Knight),
            ))
            .id();
        spawn_setup_screen_for(
            Minigame::Melee,
            true,
            &|_| Handle::default(),
            &mut app.world_mut().commands(),
        );
        app.update();

        let check = |app: &mut App, expected: Loadout, expected_gear: &str| {
            let title = app
                .world_mut()
                .query_filtered::<&Text, With<MeleePreviewTitle>>()
                .single(app.world())
                .unwrap()
                .0
                .clone();
            let gear = app
                .world_mut()
                .query_filtered::<&Text, With<MeleePreviewGear>>()
                .single(app.world())
                .unwrap()
                .0
                .clone();
            assert_eq!(title, expected.name());
            assert_eq!(gear, expected_gear);
            for (MeleeLoadoutBadge(choice), vis) in app
                .world_mut()
                .query::<(&MeleeLoadoutBadge, &Visibility)>()
                .iter(app.world())
            {
                let should_show = *choice == expected;
                assert_eq!(
                    *vis == Visibility::Visible,
                    should_show,
                    "badge visibility mismatch for {choice:?} while {expected:?} is selected"
                );
            }
        };

        check(&mut app, Loadout::Knight, "Longsword  ·  Heater Shield");

        app.world_mut()
            .entity_mut(player)
            .insert(PlayerMeleeLoadout(Loadout::Lancer));
        app.update();
        check(&mut app, Loadout::Lancer, "Spear  ·  Buckler");

        app.world_mut()
            .entity_mut(player)
            .insert(PlayerMeleeLoadout(Loadout::Berserker));
        app.update();
        check(&mut app, Loadout::Berserker, "Battle Axe  ·  Two-handed");
    }

    #[test]
    fn shooter3d_team_picker_toggles_with_mode_and_tab_focus() {
        use bevy::ecs::system::RunSystemOnce;
        use bevy::input_focus::tab_navigation::{NavAction, TabIndex, TabNavigation};
        use bevy::input_focus::{FocusCause, InputFocus};
        use bevy::ui::InteractionDisabled;

        use crate::minigames::shooter3d::MODE_SETTING as SHOOTER3D_MODE_SETTING;
        use crate::minigames::shooter3d::team::{PlayerShooter3dTeam, Shooter3dMode};

        register_all();
        let tab_cycle = |app: &mut App| -> Vec<Entity> {
            for mut inherited in app
                .world_mut()
                .query_filtered::<&mut InheritedVisibility, With<Visibility>>()
                .iter_mut(app.world_mut())
            {
                *inherited = InheritedVisibility::VISIBLE;
            }
            app.world_mut()
                .run_system_once(|nav: TabNavigation| {
                    let mut visited = Vec::new();
                    let mut focus = InputFocus::default();
                    for _ in 0..32 {
                        let Ok(next) = nav.navigate(&focus, NavAction::Next) else {
                            break;
                        };
                        if visited.contains(&next) {
                            break;
                        }
                        visited.push(next);
                        focus.set(next, FocusCause::Navigated);
                    }
                    visited
                })
                .unwrap()
        };

        let mut app = text_layout_app(1280, 720);
        app.init_resource::<InputFocus>();
        app.insert_resource(State::new(SessionPhase::Setup(Minigame::Shooter3d)));
        let published = app
            .world_mut()
            .spawn(PublishedSettings(SettingValues::default()))
            .id();
        app.world_mut().spawn((
            Player {
                id: PeerId::Local(0),
                number: 1,
                name: "Ada".into(),
                color: 0,
            },
            PlayerShooter3dTeam(TeamPick::Auto),
        ));
        spawn_setup_screen_for(
            Minigame::Shooter3d,
            true,
            &|_| Handle::default(),
            &mut app.world_mut().commands(),
        );
        app.add_systems(
            Update,
            (
                update_setup_settings,
                update_setup_players,
                update_team_cards,
            ),
        );
        app.update();

        let thumb = app
            .world_mut()
            .query_filtered::<&Node, With<TeamThumbnailSlot>>()
            .single(app.world())
            .unwrap()
            .display;
        let picker = app
            .world_mut()
            .query_filtered::<&Node, With<TeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(thumb, Display::Flex);
        assert_eq!(picker, Display::None);

        let card_entities: Vec<_> = app
            .world_mut()
            .query_filtered::<Entity, With<TeamPickCard>>()
            .iter(app.world())
            .collect();
        assert_eq!(card_entities.len(), TeamPick::ALL.len());
        let reachable = tab_cycle(&mut app);
        assert!(card_entities.iter().all(|e| !reachable.contains(e)));

        // Enable Teams mode: thumbnail hides, picker shows, cards join Tab order.
        let mut picks = SettingValues::default();
        picks.set(SHOOTER3D_MODE_SETTING, Shooter3dMode::Teams as u32);
        app.world_mut()
            .entity_mut(published)
            .insert(PublishedSettings(picks));
        app.update();

        let thumb = app
            .world_mut()
            .query_filtered::<&Node, With<TeamThumbnailSlot>>()
            .single(app.world())
            .unwrap()
            .display;
        let picker = app
            .world_mut()
            .query_filtered::<&Node, With<TeamPicker>>()
            .single(app.world())
            .unwrap()
            .display;
        assert_eq!(thumb, Display::None);
        assert_eq!(picker, Display::Flex);
        let reachable = tab_cycle(&mut app);
        assert!(card_entities.iter().all(|e| reachable.contains(e)));

        // Switch back to FFA while a card holds focus: InputFocus clears and cards disable.
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(card_entities[0], FocusCause::Navigated);
        app.world_mut()
            .entity_mut(published)
            .insert(PublishedSettings(SettingValues::default()));
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
        for (entity, has_tab, disabled) in app
            .world_mut()
            .query_filtered::<(Entity, Has<TabIndex>, Has<InteractionDisabled>), With<TeamPickCard>>(
            )
            .iter(app.world())
        {
            assert!(!has_tab, "re-hidden card {entity:?} must lose TabIndex");
            assert!(
                disabled,
                "re-hidden card {entity:?} must regain InteractionDisabled"
            );
        }
    }
}
