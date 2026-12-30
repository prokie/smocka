//! Everyone's standings: the list on the [`results`](super::results) and party screens, and the
//! hold-`Tab` (or gamepad Back) overlay during a minigame or tournament wait.

use bevy::ecs::system::SystemParam;
use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::*;

use super::widgets::{HINT_COLOR, ShownRows, label, ranked_player_row, show_rows_with};
use crate::app_state::AppState;
use crate::minigames::Minigame;
use crate::minigames::outcome::ordinal;
use crate::party::{BoardStanding, BoardState, Party, board_standings};
use crate::players::{Player, local_peer_id};
use crate::session::SessionPhase;
use crate::standings::{Points, Standing, standings};
use crate::ui::MenuOverlay;

/// Translucent card behind the hold-`Tab` standings overlay, so it reads over any minigame.
const OVERLAY_BACKGROUND: Color = Color::srgba(0.08, 0.08, 0.11, 0.9);

type RankedRow = (u32, String, u8, bool);

/// One row per player: place, name, points.
#[derive(Component)]
pub struct StandingsList;

/// The hold-`Tab` standings overlay shown over non-interactive session screens.
#[derive(Component)]
pub struct StandingsOverlay;

/// The party-round line under "Standings" inside [`StandingsOverlay`].
#[derive(Component)]
pub struct StandingsOverlayCaption;

/// The player rows inside [`StandingsOverlay`].
#[derive(Component)]
pub struct StandingsOverlayList;

/// An empty [`StandingsList`], which [`update_standings_list`] fills in.
pub(super) fn standings_list() -> impl Bundle {
    (
        StandingsList,
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            ..default()
        },
    )
}

/// On the results screen: the title over the standings, which says how far a party is, and what the
/// countdown counts down to.
pub fn standings_captions(party: Option<&Party>) -> (String, &'static str) {
    match party {
        None => ("Standings".into(), "Back to the lobby in"),
        Some(party) if party.rounds_ended() >= party.rounds => {
            ("Standings after the final round".into(), "The winner in")
        }
        Some(party) => (
            format!(
                "Standings after round {} of {}",
                party.rounds_ended(),
                party.rounds
            ),
            "Back to the board in",
        ),
    }
}

/// Fill in the [`StandingsList`] on screen: by batteries and bolts in a [`Party`], or by points.
pub(super) fn update_standings_list(
    board: Option<Single<&BoardState>>,
    players: Query<(&Player, &Points)>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    list: Single<Entity, With<StandingsList>>,
    mut shown: Local<ShownRows<RankedRow>>,
    mut commands: Commands,
) {
    let you = local_peer_id(&clients);
    let rows = if let Some(board) = board {
        board_standings(&board)
            .iter()
            .map(|standing| {
                (
                    standing.place,
                    board_standing_label(standing, you, true),
                    standing.player.color,
                    Some(standing.player.id) == you,
                )
            })
            .collect()
    } else {
        standings(
            players
                .iter()
                .map(|(player, points)| (player.clone(), *points)),
        )
        .iter()
        .map(|standing| {
            (
                standing.place,
                standing_label(standing, you),
                standing.player.color,
                Some(standing.player.id) == you,
            )
        })
        .collect()
    };
    show_rows_with(
        *list,
        rows,
        &mut shown,
        &mut commands,
        |parent, (place, text, color, is_you)| {
            parent.with_child(ranked_player_row(*place, text, *color, *is_you));
        },
    );
}

/// A board-party standings row, marking `you`:
/// `"1st Ada (you): 1 battery, 14 bolts (+8)"`.
pub fn board_standing_label(
    standing: &BoardStanding,
    you: Option<PeerId>,
    show_gained: bool,
) -> String {
    let BoardStanding { place, player } = standing;
    let mut line = format!("{} {}", ordinal(*place), player.name);
    if Some(player.id) == you {
        line.push_str(" (you)");
    }
    let battery_unit = if player.batteries == 1 {
        "battery"
    } else {
        "batteries"
    };
    let bolt_unit = if player.bolts == 1 { "bolt" } else { "bolts" };
    line.push_str(&format!(
        ": {} {battery_unit}, {} {bolt_unit}",
        player.batteries, player.bolts
    ));
    if show_gained && player.last_bolts_gained > 0 {
        line.push_str(&format!(" (+{})", player.last_bolts_gained));
    }
    line
}

/// A standings row, marking `you`: "1st Ada (you): 4 points (+1)", "2nd Bo: 1 point".
pub fn standing_label(standing: &Standing, you: Option<PeerId>) -> String {
    format_standing(standing, you, true)
}

/// Like [`standing_label`], without the last-game `(+N)` gain, for the mid-game hold-`Tab`
/// overlay where a gain from an earlier round would look stale.
pub fn overlay_standing_label(standing: &Standing, you: Option<PeerId>) -> String {
    format_standing(standing, you, false)
}

fn format_standing(standing: &Standing, you: Option<PeerId>, show_gained: bool) -> String {
    let Standing {
        place,
        player,
        points,
    } = standing;
    let mut line = format!("{} {}", ordinal(*place), player.name());
    if Some(player.id) == you {
        line.push_str(" (you)");
    }
    let unit = if points.total == 1 { "point" } else { "points" };
    line.push_str(&format!(": {} {unit}", points.total));
    if show_gained && points.gained > 0 {
        line.push_str(&format!(" (+{})", points.gained));
    }
    line
}

/// Whether holding `Tab` opens [`StandingsOverlay`] in `phase`. Off in the lobby (where `Tab`
/// moves between buttons), in 3D Shooter (where `Tab` shows the round's own scoreboard), and on
/// screens that already show the standings.
pub fn overlay_allowed(phase: SessionPhase) -> bool {
    matches!(
        phase,
        SessionPhase::Playing(game) if game != Minigame::Shooter3d
    ) || phase == SessionPhase::NextMatch
}

/// The line under "Standings" on [`StandingsOverlay`]: which round of a party is being played, or
/// empty outside a party.
pub fn overlay_caption(party: Option<&Party>) -> String {
    match party {
        None => String::new(),
        Some(party) if party.round() >= party.rounds => "Final round".into(),
        Some(party) => format!("Round {} of {}", party.round(), party.rounds),
    }
}

/// Spawns [`StandingsOverlay`] hidden for the whole session; [`update_standings_overlay`] shows
/// it while `Tab` (or gamepad Back) is held.
pub(super) fn spawn_standings_overlay(mut commands: Commands) {
    commands.spawn((
        StandingsOverlay,
        DespawnOnExit(AppState::InSession),
        GlobalZIndex(2),
        Pickable::IGNORE,
        Visibility::Hidden,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        children![(
            Pickable::IGNORE,
            BackgroundColor(OVERLAY_BACKGROUND),
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(10),
                padding: UiRect::axes(px(32), px(24)),
                border_radius: BorderRadius::all(px(10)),
                ..default()
            },
            children![
                label("Standings", 36.0, Color::WHITE),
                (
                    StandingsOverlayCaption,
                    label("", 18.0, HINT_COLOR),
                    Node {
                        display: Display::None,
                        ..default()
                    },
                ),
                (
                    StandingsOverlayList,
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(6),
                        ..default()
                    },
                ),
            ],
        )],
    ));
}

/// UI queries used by [`update_standings_overlay`].
#[derive(SystemParam)]
pub(super) struct OverlayUi<'w, 's> {
    overlay: Single<'w, 's, &'static mut Visibility, With<StandingsOverlay>>,
    caption: Single<'w, 's, (&'static mut Text, &'static mut Node), With<StandingsOverlayCaption>>,
    list: Single<'w, 's, Entity, With<StandingsOverlayList>>,
    modals: Query<'w, 's, (), MenuOverlay>,
}

/// Show [`StandingsOverlay`] while `Tab` (or gamepad Back) is held during a minigame or tournament
/// wait (unless an Escape/settings modal is open), and keep its rows up to date
/// while visible.
pub(super) fn update_standings_overlay(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    phase: Option<Res<State<SessionPhase>>>,
    (party, board): (Option<Single<&Party>>, Option<Single<&BoardState>>),
    players: Query<(&Player, &Points)>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    (mut ui, mut shown, mut commands): (OverlayUi, Local<ShownRows<RankedRow>>, Commands),
) {
    let held = keys.pressed(KeyCode::Tab)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.pressed(GamepadButton::Select));
    let visible =
        held && ui.modals.is_empty() && phase.is_some_and(|phase| overlay_allowed(*phase.get()));
    ui.overlay.set_if_neq(if visible {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !visible {
        return;
    }

    let caption = overlay_caption(party.as_deref().copied());
    let (ref mut caption_text, ref mut caption_node) = *ui.caption;
    if caption_text.0 != caption {
        caption_text.0.clone_from(&caption);
    }
    let display = if caption.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if caption_node.display != display {
        caption_node.display = display;
    }

    let you = local_peer_id(&clients);
    let rows = if let Some(board) = board {
        board_standings(&board)
            .iter()
            .map(|standing| {
                (
                    standing.place,
                    board_standing_label(standing, you, false),
                    standing.player.color,
                    Some(standing.player.id) == you,
                )
            })
            .collect()
    } else {
        standings(
            players
                .iter()
                .map(|(player, points)| (player.clone(), *points)),
        )
        .iter()
        .map(|standing| {
            (
                standing.place,
                overlay_standing_label(standing, you),
                standing.player.color,
                Some(standing.player.id) == you,
            )
        })
        .collect()
    };
    show_rows_with(
        *ui.list,
        rows,
        &mut shown,
        &mut commands,
        |parent, (place, text, color, is_you)| {
            parent.with_child(ranked_player_row(*place, text, *color, *is_you));
        },
    );
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        StandingsOverlay, StandingsOverlayList, board_standing_label, overlay_allowed,
        overlay_caption, overlay_standing_label, spawn_standings_overlay, standing_label,
        standings_captions, update_standings_overlay,
    };
    use crate::minigames::Minigame;
    use crate::party::{BoardPlayer, BoardStanding, MAX_HP, Party};
    use crate::players::Player;
    use crate::session::SessionPhase;
    use crate::standings::{Points, Standing};

    fn standing(total: u32, gained: u32) -> Standing {
        Standing {
            place: 1,
            player: Player {
                id: PeerId::Netcode(1),
                number: 1,
                name: "Ada".into(),
                color: 0,
            },
            points: Points { total, gained },
        }
    }

    #[test]
    fn in_a_party_says_how_far_it_is() {
        assert_eq!(
            standings_captions(None),
            ("Standings".into(), "Back to the lobby in")
        );
        let mut party = Party::new(3);
        party.played = 1;
        assert_eq!(
            standings_captions(Some(&party)),
            (
                "Standings after round 1 of 3".into(),
                "Back to the board in"
            )
        );
        party.played = 3;
        assert_eq!(
            standings_captions(Some(&party)),
            ("Standings after the final round".into(), "The winner in")
        );

        // The results can appear before the host has counted the round.
        party.played = 1;
        party.next = Some(Minigame::Sumo);
        assert_eq!(
            standings_captions(Some(&party)).0,
            "Standings after round 2 of 3"
        );
        party.played = 2;
        assert_eq!(
            standings_captions(Some(&party)).0,
            "Standings after the final round"
        );
    }

    #[test]
    fn shows_points_and_what_the_last_game_gave() {
        assert_eq!(
            standing_label(&standing(4, 1), None),
            "1st Ada: 4 points (+1)"
        );
        assert_eq!(standing_label(&standing(1, 0), None), "1st Ada: 1 point");
        assert_eq!(
            standing_label(&standing(0, 0), Some(PeerId::Netcode(1))),
            "1st Ada (you): 0 points"
        );
        // The hold-Tab overlay leaves off the previous round's (+N) gain.
        assert_eq!(
            overlay_standing_label(&standing(4, 1), Some(PeerId::Netcode(1))),
            "1st Ada (you): 4 points"
        );
    }

    #[test]
    fn board_standings_show_batteries_bolts_and_optional_gain() {
        let row = BoardStanding {
            place: 1,
            player: BoardPlayer {
                id: PeerId::Netcode(1),
                number: 1,
                name: "Ada".into(),
                color: 0,
                tile: 0,
                prev_tile: 0,
                batteries: 1,
                bolts: 14,
                hp: MAX_HP,
                items: Vec::new(),
                last_bolts_gained: 8,
                overclocked: false,
                used_item: false,
                locked_dice: None,
                pending_steps: 0,
                branch_choice: None,
            },
        };
        assert_eq!(
            board_standing_label(&row, Some(PeerId::Netcode(1)), true),
            "1st Ada (you): 1 battery, 14 bolts (+8)"
        );
        assert_eq!(
            board_standing_label(&row, None, false),
            "1st Ada: 1 battery, 14 bolts"
        );
    }

    #[test]
    fn overlay_only_opens_where_tab_is_free_and_standings_arent_already_shown() {
        assert!(overlay_allowed(SessionPhase::Playing(Minigame::Shootout)));
        assert!(!overlay_allowed(SessionPhase::Playing(Minigame::Shooter3d)));
        assert!(overlay_allowed(SessionPhase::NextMatch));
        assert!(!overlay_allowed(SessionPhase::Lobby));
        assert!(!overlay_allowed(SessionPhase::Setup(
            Minigame::TwoPlayerPong
        )));
        assert!(!overlay_allowed(SessionPhase::Setup(
            Minigame::TwoPlayerPong
        )));
        assert!(!overlay_allowed(SessionPhase::Results));
        assert!(!overlay_allowed(SessionPhase::NextRound));
        assert!(!overlay_allowed(SessionPhase::PartyOver));
    }

    #[test]
    fn overlay_caption_names_the_party_round() {
        assert_eq!(overlay_caption(None), "");
        let mut party = Party::new(4);
        assert_eq!(overlay_caption(Some(&party)), "Round 1 of 4");
        party.played = 3;
        assert_eq!(overlay_caption(Some(&party)), "Final round");
    }

    #[test]
    fn holding_tab_shows_the_overlay_in_a_game_and_hides_it_on_release_or_in_the_lobby() {
        let mut world = World::new();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Shootout)));
        world.spawn((
            Player {
                id: PeerId::Netcode(1),
                number: 1,
                name: "Ada".into(),
                color: 0,
            },
            Points {
                total: 3,
                gained: 1,
            },
        ));
        world.run_system_once(spawn_standings_overlay).unwrap();

        let visibility = |world: &mut World| {
            *world
                .query_filtered::<&Visibility, With<StandingsOverlay>>()
                .single(world)
                .unwrap()
        };

        // Hidden until Tab is held.
        world.run_system_once(update_standings_overlay).unwrap();
        assert_eq!(visibility(&mut world), Visibility::Hidden);

        // Holding Tab during a minigame shows the overlay and fills its rows.
        world
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Tab);
        world.run_system_once(update_standings_overlay).unwrap();
        assert_eq!(visibility(&mut world), Visibility::Inherited);
        let list = world
            .query_filtered::<Entity, With<StandingsOverlayList>>()
            .single(&world)
            .unwrap();
        assert_eq!(world.get::<Children>(list).map_or(0, Children::len), 1);

        // Any open menu overlay hides the standings overlay even while Tab is held.
        let modal = world.spawn(crate::ui::OverlayMenu).id();
        world.run_system_once(update_standings_overlay).unwrap();
        assert_eq!(visibility(&mut world), Visibility::Hidden);
        world.despawn(modal);

        // In the lobby, Tab stays keyboard navigation and doesn't open the overlay.
        world.insert_resource(State::new(SessionPhase::Lobby));
        world.run_system_once(update_standings_overlay).unwrap();
        assert_eq!(visibility(&mut world), Visibility::Hidden);

        // Releasing Tab in a minigame hides it again.
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Shootout)));
        world
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::Tab);
        world.run_system_once(update_standings_overlay).unwrap();
        assert_eq!(visibility(&mut world), Visibility::Hidden);
    }
}
