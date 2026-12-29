//! Modal overlay screen where the host chooses which minigames a party picks from (and where
//! joiners can inspect the host's live selection read-only).

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus};
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Button;

use super::MenuButton;
use super::lobby::player_count_badge;
use super::widgets::{BUTTON_COLOR, ERROR_COLOR, HINT_COLOR, label, menu_button};
use crate::bots::MAX_SEATS;
use crate::config::party::MAX_TOURNAMENT_PLAYERS;
use crate::minigames::Minigame;
use crate::network::is_host;
use crate::party::{PartyGames, PartyRules, too_long_a_tournament};
use crate::session::SessionPhase;
use crate::ui::OverlayMenu;

/// Accent border colour for minigames included in the party pool.
const SELECTED_BORDER_COLOR: Color = Color::srgb(0.28, 0.65, 0.95);
/// Width of each toggle card in the 2-column grid, in pixels.
const TOGGLE_CARD_WIDTH: f32 = 310.0;
const TOGGLE_CARD_HEIGHT: f32 = 44.0;

/// Party games picker overlay screen.
pub(super) struct PartyGamesMenuPlugin;

impl Plugin for PartyGamesMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (update_party_games_screen, close_on_escape)
                .run_if(any_with_component::<PartyGamesScreen>),
        );
    }
}

/// The Party Games overlay screen.
#[derive(Component)]
#[require(OverlayMenu)]
pub struct PartyGamesScreen;

/// Live count subtitle under the `"Party games"` heading.
#[derive(Component)]
pub struct PartyGamesSubtitle;

/// One minigame toggle card inside [`PartyGamesScreen`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyGameToggle(pub Minigame);

/// What a [`PartyGameCheck`] says when its minigame is selected, and when it isn't. The tick is a
/// square root sign, as the UI font has no `✓`.
const CHECKED: &str = "[√]";
const UNCHECKED: &str = "[ ]";

/// Checkmark indicator ([`CHECKED`] / [`UNCHECKED`]) inside a [`PartyGameToggle`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct PartyGameCheck(Minigame);

/// Minigame name text inside a [`PartyGameToggle`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct PartyGameName(Minigame);

/// Subtitle caption showing how many minigames are currently selected for parties.
pub fn party_games_subtitle(selected: usize, total: usize) -> String {
    if selected == 0 {
        format!("0 of {total} selected — pick at least one")
    } else {
        format!("{selected} of {total} selected")
    }
}

/// What a minigame's card says on its right: how many can play it, and whether bigger parties
/// leave it out.
fn party_games_badge(game: Minigame) -> String {
    let info = game.info();
    let badge = player_count_badge(info.min_players, info.max_players);
    if too_long_a_tournament(game, MAX_SEATS) {
        format!("{badge}, skipped with {}+", MAX_TOURNAMENT_PLAYERS + 1)
    } else {
        badge
    }
}

/// Command: open the Party Games overlay screen over the lobby, unless it is already open.
#[derive(Debug, Clone, Copy)]
pub struct OpenPartyGames;

impl Command for OpenPartyGames {
    type Out = ();

    fn apply(self, world: &mut World) {
        let hosting = world.run_system_cached(is_host).unwrap_or(false);
        open_party_games(world, hosting);
    }
}

fn open_party_games(world: &mut World, hosting: bool) {
    let open = world
        .query_filtered::<(), With<PartyGamesScreen>>()
        .iter(world)
        .next()
        .is_some();
    if open {
        return;
    }
    debug!("Opening the party games screen (hosting={hosting})");

    let grid = world
        .spawn(Node {
            display: Display::Grid,
            grid_template_columns: RepeatedGridTrack::px(2, TOGGLE_CARD_WIDTH),
            column_gap: px(12),
            row_gap: px(8),
            ..default()
        })
        .id();

    for (index, game) in Minigame::ALL.into_iter().enumerate() {
        let info = game.info();
        let badge = party_games_badge(game);
        let card = world
            .spawn((
                PartyGameToggle(game),
                Node {
                    width: px(TOGGLE_CARD_WIDTH),
                    height: px(TOGGLE_CARD_HEIGHT),
                    padding: UiRect::horizontal(px(12)),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    border: px(2).all(),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(BUTTON_COLOR),
                BorderColor::all(Color::NONE),
                children![
                    (
                        Pickable::IGNORE,
                        Node {
                            column_gap: px(8),
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        children![
                            (
                                PartyGameCheck(game),
                                Pickable::IGNORE,
                                label(CHECKED, 16.0, SELECTED_BORDER_COLOR),
                                TextLayout::no_wrap(),
                            ),
                            (
                                PartyGameName(game),
                                Pickable::IGNORE,
                                label(info.name, 17.0, Color::WHITE),
                                TextLayout::no_wrap(),
                            ),
                        ],
                    ),
                    (
                        Pickable::IGNORE,
                        label(badge, 13.0, HINT_COLOR),
                        TextLayout::no_wrap(),
                    ),
                ],
            ))
            .id();
        if hosting {
            // Intentionally omit `ButtonStyle` so `style_buttons` tints hover/press background
            // without overwriting the selected accent border.
            let mut entity = world.entity_mut(card);
            entity.insert((
                MenuButton::TogglePartyGame(game),
                Button,
                Hovered::default(),
                TabIndex(0),
            ));
            if index == 0 {
                entity.insert(AutoFocus);
            }
        }
        world.entity_mut(grid).add_child(card);
    }

    let footer = world
        .spawn(Node {
            column_gap: px(12),
            margin: UiRect::top(px(4)),
            ..default()
        })
        .id();
    if hosting {
        world.entity_mut(footer).with_children(|buttons| {
            buttons.spawn(menu_button(MenuButton::SetAllPartyGames(true), "All"));
            buttons.spawn(menu_button(MenuButton::SetAllPartyGames(false), "None"));
            buttons.spawn(menu_button(MenuButton::ClosePartyGames, "Back"));
        });
    } else {
        world.entity_mut(footer).with_children(|buttons| {
            buttons.spawn((menu_button(MenuButton::ClosePartyGames, "Back"), AutoFocus));
        });
    }

    world
        .spawn((
            PartyGamesScreen,
            DespawnOnExit(SessionPhase::Lobby),
            TabGroup::modal(),
            GlobalZIndex(20),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(12),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.96)),
            children![
                label("Party games", 48.0, Color::WHITE),
                (PartyGamesSubtitle, label("", 20.0, HINT_COLOR)),
            ],
        ))
        .add_children(&[grid, footer]);
}

/// Command: close the Party Games overlay screen and restore focus to the lobby's `Games` button.
#[derive(Debug, Clone, Copy)]
pub struct ClosePartyGames;

impl Command for ClosePartyGames {
    type Out = ();

    fn apply(self, world: &mut World) {
        let screens: Vec<Entity> = world
            .query_filtered::<Entity, With<PartyGamesScreen>>()
            .iter(world)
            .collect();
        if screens.is_empty() {
            return;
        }
        for screen in screens {
            world.despawn(screen);
        }
        debug!("Closed the party games screen");
        let button = world
            .query::<(Entity, &MenuButton)>()
            .iter(world)
            .find(|(_, button)| **button == MenuButton::PartyGames)
            .map(|(entity, _)| entity);
        if let (Some(button), Some(mut focus)) = (button, world.get_resource_mut::<InputFocus>()) {
            focus.set(button, FocusCause::Navigated);
        }
    }
}

type SubtitleQuery<'w, 's> = Query<
    'w,
    's,
    (&'static mut Text, &'static mut TextColor),
    (
        With<PartyGamesSubtitle>,
        Without<PartyGameCheck>,
        Without<PartyGameName>,
    ),
>;

type CheckQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static PartyGameCheck,
        &'static mut Text,
        &'static mut TextColor,
    ),
    (Without<PartyGamesSubtitle>, Without<PartyGameName>),
>;

type NameQuery<'w, 's> = Query<
    'w,
    's,
    (&'static PartyGameName, &'static mut TextColor),
    (Without<PartyGamesSubtitle>, Without<PartyGameCheck>),
>;

/// Keep toggle checkmarks, borders, subtitle count, and `All`/`None` button limits synced with
/// the host's selection (via replicated [`PartyGames`] or local [`PartyRules`]).
#[allow(clippy::too_many_arguments)]
fn update_party_games_screen(
    replicated: Option<Single<&PartyGames>>,
    rules: Option<Res<PartyRules>>,
    mut subtitle: SubtitleQuery,
    mut toggles: Query<(&PartyGameToggle, &mut BorderColor)>,
    mut checks: CheckQuery,
    mut names: NameQuery,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let selected: &[Minigame] = if let Some(replicated) = replicated.as_deref() {
        &replicated.0
    } else if let Some(rules) = rules.as_deref() {
        &rules.games
    } else {
        &Minigame::ALL
    };

    let total = Minigame::ALL.len();
    let count = selected.len();
    let subtitle_text = party_games_subtitle(count, total);
    let subtitle_color = if count == 0 { ERROR_COLOR } else { HINT_COLOR };
    for (mut text, mut color) in &mut subtitle {
        if text.0 != subtitle_text {
            text.0.clone_from(&subtitle_text);
        }
        color.set_if_neq(TextColor(subtitle_color));
    }

    for (PartyGameToggle(game), mut border) in &mut toggles {
        let on = selected.contains(game);
        border.set_if_neq(BorderColor::all(if on {
            SELECTED_BORDER_COLOR
        } else {
            Color::NONE
        }));
    }
    for (PartyGameCheck(game), mut text, mut color) in &mut checks {
        let on = selected.contains(game);
        let mark = if on { CHECKED } else { UNCHECKED };
        if text.0 != mark {
            text.0 = mark.into();
        }
        color.set_if_neq(TextColor(if on {
            SELECTED_BORDER_COLOR
        } else {
            HINT_COLOR.with_alpha(0.55)
        }));
    }
    for (PartyGameName(game), mut color) in &mut names {
        let on = selected.contains(game);
        color.set_if_neq(TextColor(if on {
            Color::WHITE
        } else {
            HINT_COLOR.with_alpha(0.55)
        }));
    }

    for (entity, button, disabled) in &buttons {
        let at_limit = match *button {
            MenuButton::SetAllPartyGames(true) => count >= total,
            MenuButton::SetAllPartyGames(false) => count == 0,
            _ => continue,
        };
        match (at_limit, disabled) {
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

/// `Esc` or gamepad `B` closes the Party Games screen.
fn close_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let close = keys.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if close {
        commands.queue(ClosePartyGames);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::InputFocus;
    use bevy::prelude::*;
    use bevy::ui::InteractionDisabled;

    use super::{
        CHECKED, ClosePartyGames, OpenPartyGames, PartyGameCheck, PartyGamesScreen,
        PartyGamesSubtitle, UNCHECKED, open_party_games, party_games_badge, party_games_subtitle,
        update_party_games_screen,
    };
    use crate::menu::MenuButton;
    use crate::minigames::{Minigame, register_all};
    use crate::party::{PartyRules, SetAllPartyGames, TogglePartyGame};

    fn screens(world: &mut World) -> usize {
        world
            .query_filtered::<(), With<PartyGamesScreen>>()
            .iter(world)
            .count()
    }

    #[test]
    fn only_pongs_card_says_bigger_parties_skip_it() {
        register_all();
        assert_eq!(
            party_games_badge(Minigame::TwoPlayerPong),
            "2P, skipped with 5+"
        );
        for game in Minigame::ALL {
            let skipped = party_games_badge(game).contains("skipped");
            assert_eq!(skipped, game == Minigame::TwoPlayerPong, "{game:?}");
        }
    }

    #[test]
    fn opens_once_closes_and_restores_focus() {
        register_all();
        let mut world = World::new();
        world.init_resource::<PartyRules>();
        world.init_resource::<InputFocus>();
        let trigger_btn = world.spawn(MenuButton::PartyGames).id();

        world.commands().queue(OpenPartyGames);
        world.commands().queue(OpenPartyGames);
        world.flush();
        assert_eq!(screens(&mut world), 1);

        world.commands().queue(ClosePartyGames);
        world.flush();
        assert_eq!(screens(&mut world), 0);
        assert_eq!(world.resource::<InputFocus>().get(), Some(trigger_btn));
    }

    #[test]
    fn host_screen_syncs_toggles_subtitle_and_all_none_limits() {
        register_all();
        let mut world = World::new();
        world.init_resource::<PartyRules>();
        open_party_games(&mut world, true);
        world.run_system_once(update_party_games_screen).unwrap();

        let is_disabled = |world: &mut World, target: MenuButton| {
            world
                .query::<(&MenuButton, Has<InteractionDisabled>)>()
                .iter(world)
                .find(|(b, _)| **b == target)
                .map(|(_, d)| d)
                .unwrap()
        };
        let subtitle = |world: &mut World| {
            world
                .query_filtered::<&Text, With<PartyGamesSubtitle>>()
                .single(world)
                .unwrap()
                .0
                .clone()
        };
        let check = |world: &mut World, game: Minigame| {
            world
                .query::<(&PartyGameCheck, &Text)>()
                .iter(world)
                .find(|(PartyGameCheck(g), _)| *g == game)
                .map(|(_, t)| t.0.clone())
                .unwrap()
        };

        // Initially all selected: All is disabled, None is enabled.
        let total = Minigame::ALL.len();
        assert_eq!(subtitle(&mut world), party_games_subtitle(total, total));
        assert!(is_disabled(&mut world, MenuButton::SetAllPartyGames(true)));
        assert!(!is_disabled(
            &mut world,
            MenuButton::SetAllPartyGames(false)
        ));
        assert_eq!(check(&mut world, Minigame::Racing), CHECKED);

        // Toggle Racing off: both All and None enabled.
        world.commands().queue(TogglePartyGame(Minigame::Racing));
        world.flush();
        world.run_system_once(update_party_games_screen).unwrap();
        assert_eq!(subtitle(&mut world), party_games_subtitle(total - 1, total));
        assert_eq!(check(&mut world, Minigame::Racing), UNCHECKED);
        assert!(!is_disabled(&mut world, MenuButton::SetAllPartyGames(true)));
        assert!(!is_disabled(
            &mut world,
            MenuButton::SetAllPartyGames(false)
        ));

        // Clear all: None disabled, All enabled, warning subtitle shown.
        world.commands().queue(SetAllPartyGames(false));
        world.flush();
        world.run_system_once(update_party_games_screen).unwrap();
        assert!(subtitle(&mut world).contains("pick at least one"));
        assert!(!is_disabled(&mut world, MenuButton::SetAllPartyGames(true)));
        assert!(is_disabled(&mut world, MenuButton::SetAllPartyGames(false)));
    }
}
