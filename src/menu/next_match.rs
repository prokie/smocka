//! The screen between a tournament's matches: the round, who plays next, how the last match
//! went, and the whole bracket. Whoever isn't playing next can bet on who wins, by clicking
//! their card or with a key.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Button, ScrollArea};
use lightyear::prelude::*;

use super::MenuButton;
use super::widgets::{
    BUTTON_COLOR, Countdown, HINT_COLOR, countdown, label, screen, skip_hint, status_line,
    text_slot_width,
};
use crate::config::session::NEXT_MATCH_DURATION;
use crate::controls::InputDevice;
use crate::players::{Player, local_peer_id, player_color};
use crate::profile::MAX_NAME_CHARS;
use crate::session::SessionPhase;
use crate::tournament::{BET_POINTS, Bracket, BracketMatch, PlaceBet, Tournament};

/// A player who lost their match is drawn this transparent in the bracket.
const KNOCKED_OUT_ALPHA: f32 = 0.35;
/// Text size of the names in the bracket.
const BRACKET_TEXT_SIZE: f32 = 18.0;

/// What marks this player's own name.
const YOU: &str = " (you)";
/// Text sizes on the cards of who plays next, and under them.
const CARD_TEXT_SIZE: f32 = 26.0;
const BACKERS_TEXT_SIZE: f32 = 16.0;
/// The most characters of names under a card. With more, it says how many players instead.
const MOST_BACKERS_CHARS: usize = 36;

/// Every round of the tournament side by side, rebuilt when the tournament changes.
#[derive(Component)]
pub struct BracketView;

/// The screen's lines that show the tournament.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextMatchLine {
    /// How the last match went, e.g. "Cy beat Dan (1 - 0)".
    LastMatch,
    /// The round being played, e.g. "Semi-final".
    Round,
}

/// The card of the player in this seat (0 or 1) of the coming match. A button to bet on them,
/// outlined once this player has.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BetCard(usize);

/// The texts about betting.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum BetText {
    /// On a [`BetCard`]: the player in this seat.
    Name(usize),
    /// Under a [`BetCard`]: who bets on the player in this seat.
    Backers(usize),
    /// Under both: what this player can do, or has done.
    Hint,
}

pub(super) fn spawn_next_match_screen(mut commands: Commands) {
    commands.spawn((
        screen(SessionPhase::NextMatch),
        children![
            (NextMatchLine::LastMatch, label("", 20.0, HINT_COLOR)),
            (NextMatchLine::Round, label("", 48.0, Color::WHITE)),
            (
                Node {
                    column_gap: px(20),
                    // Lines "vs" up with the cards rather than with what's under them.
                    align_items: AlignItems::Start,
                    ..default()
                },
                children![
                    contestant(0),
                    (
                        label("vs", CARD_TEXT_SIZE, HINT_COLOR),
                        Node {
                            margin: UiRect::top(px(12)),
                            ..default()
                        },
                    ),
                    contestant(1),
                ],
            ),
            (BetText::Hint, status_line("", HINT_COLOR)),
            (
                ScrollArea,
                Node {
                    max_width: percent(92),
                    max_height: percent(42),
                    overflow: Overflow::scroll(),
                    justify_content: JustifyContent::Center,
                    margin: UiRect::vertical(px(8)),
                    ..default()
                },
                children![(
                    BracketView,
                    Node {
                        column_gap: px(32),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                )],
            ),
            countdown(NEXT_MATCH_DURATION, "Starting in"),
            skip_hint(),
        ],
    ));
}

/// The [`BetCard`] of the player in `seat`, with room under it for who bets on them. As wide as
/// the longest name, so nothing moves whoever plays.
fn contestant(seat: usize) -> impl Bundle {
    let name_width = text_slot_width(MAX_NAME_CHARS + YOU.len(), CARD_TEXT_SIZE);
    (
        Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(6),
            ..default()
        },
        children![
            (
                BetCard(seat),
                MenuButton::Bet(seat),
                Button,
                Hovered::default(),
                TabIndex(0),
                Node {
                    width: px(name_width + 16.0),
                    height: px(56),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: px(3).all(),
                    border_radius: BorderRadius::all(px(8)),
                    ..default()
                },
                BackgroundColor(BUTTON_COLOR),
                BorderColor::all(Color::NONE),
                children![(
                    BetText::Name(seat),
                    label("", CARD_TEXT_SIZE, Color::WHITE),
                    TextLayout::no_wrap(),
                )],
            ),
            (
                BetText::Backers(seat),
                label("", BACKERS_TEXT_SIZE, HINT_COLOR),
                TextLayout::no_wrap(),
                Node {
                    min_height: px(BACKERS_TEXT_SIZE * 1.2),
                    ..default()
                },
            ),
        ],
    )
}

/// What's under a player's card: everyone betting on them, or how many if that's too long.
fn backers_label(names: &[&str]) -> String {
    let all = names.join(", ");
    if all.chars().count() <= MOST_BACKERS_CHARS {
        all
    } else {
        format!("{} players", names.len())
    }
}

/// What the line under the cards says to a player who's `playing` next, or who has bet on `pick`,
/// or hasn't bet yet.
fn bet_hint(playing: bool, pick: Option<&str>, device: InputDevice) -> String {
    let points = if BET_POINTS == 1 {
        "1 point".to_string()
    } else {
        format!("{BET_POINTS} points")
    };
    let buttons = match device {
        InputDevice::KeyboardMouse => "← / →",
        InputDevice::Gamepad => "LB / RB",
    };
    match (playing, pick) {
        (true, _) => "You're up!".into(),
        (false, Some(pick)) => format!("You bet on {pick}: {points} if they win"),
        (false, None) => format!("Who wins? Bet with {buttons} for {points}"),
    }
}

/// Show who plays next, who bets on whom, and what this player can do about it.
pub(super) fn update_bets(
    device: Option<Res<InputDevice>>,
    tournament: Option<Single<&Tournament>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut cards: Query<(Entity, &BetCard, &mut BorderColor, Has<InteractionDisabled>)>,
    mut texts: Query<(&BetText, &mut Text, &mut TextColor)>,
    mut commands: Commands,
) {
    let active_device = device.as_deref().copied().unwrap_or_default();
    let Some(tournament) = tournament else {
        return;
    };
    let Some((_, players)) = tournament.bracket.next_match() else {
        return;
    };
    let you = local_peer_id(&clients);
    let playing = you.is_some_and(|you| players.contains(&you));
    let pick = you.and_then(|you| tournament.bets.pick(you));
    let name = |id: PeerId| tournament.bracket.player(id).map_or("?", Player::name);

    for (card, BetCard(seat), mut border, disabled) in &mut cards {
        let picked = pick == Some(players[*seat]);
        border.set_if_neq(BorderColor::all(if picked {
            Color::WHITE
        } else {
            Color::NONE
        }));
        if playing && !disabled {
            commands.entity(card).insert(InteractionDisabled);
        } else if disabled && !playing {
            commands.entity(card).remove::<InteractionDisabled>();
        }
    }
    for (line, mut text, mut color) in &mut texts {
        let shown = match line {
            BetText::Name(seat) => {
                let id = players[*seat];
                let player_color = tournament
                    .bracket
                    .player(id)
                    .map_or(Color::WHITE, |player| player_color(player.color));
                color.set_if_neq(TextColor(player_color));
                let marker = if Some(id) == you { YOU } else { "" };
                format!("{}{marker}", name(id))
            }
            BetText::Backers(seat) => {
                let names: Vec<&str> = tournament
                    .bets
                    .backers(players[*seat])
                    .map(|(id, name)| if Some(id) == you { "You" } else { name })
                    .collect();
                backers_label(&names)
            }
            BetText::Hint => bet_hint(playing, pick.map(name), active_device),
        };
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

/// `←` / `A` / gamepad `LB` bets on the player on the left, and `→` / `D` / `RB` on the right.
pub(super) fn bet_on_input(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let pressed = |bound: [KeyCode; 2], button: GamepadButton| {
        keys.any_just_pressed(bound) || gamepads.iter().any(|gamepad| gamepad.just_pressed(button))
    };
    let left = pressed(
        [KeyCode::ArrowLeft, KeyCode::KeyA],
        GamepadButton::LeftTrigger,
    );
    let right = pressed(
        [KeyCode::ArrowRight, KeyCode::KeyD],
        GamepadButton::RightTrigger,
    );
    match (left, right) {
        (true, false) => commands.queue(PlaceBet(0)),
        (false, true) => commands.queue(PlaceBet(1)),
        _ => {}
    }
}

/// The [`Tournament`] arrives from the host, possibly after this screen appears, so it's filled
/// in when it does.
pub(super) fn update_next_match_screen(
    tournament: Option<Single<&Tournament>>,
    mut lines: Query<(&NextMatchLine, &mut Text)>,
) {
    let Some(tournament) = tournament else {
        return;
    };
    let Some((round, _)) = tournament.bracket.next_match() else {
        return;
    };
    for (line, mut text) in &mut lines {
        let shown = match line {
            NextMatchLine::LastMatch => tournament.last_match.clone(),
            NextMatchLine::Round => tournament.bracket.round_name(round),
        };
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

/// When a walkover pairs a new match while this screen is up, the host gives it the whole
/// countdown again (see `follow_tournament`), so start this screen's [`Countdown`] over too.
pub(super) fn restart_countdown_for_a_new_match(
    tournament: Option<Single<&Tournament>>,
    mut countdown: Single<(Entity, &mut Countdown)>,
    mut shown: Local<Option<(Entity, [PeerId; 2])>>,
) {
    let Some((_, next)) = tournament.and_then(|tournament| tournament.bracket.next_match()) else {
        return;
    };
    let (entity, countdown) = &mut *countdown;
    if let Some((shown_on, shown_match)) = *shown
        && shown_on == *entity
        && shown_match != next
    {
        debug!("Next match changed to {next:?}: restarting the countdown");
        countdown.restart();
    }
    *shown = Some((*entity, next));
}

/// Rebuild the [`BracketView`] when the bracket changes, or the screen is new.
pub(super) fn update_bracket_view(
    tournament: Option<Single<&Tournament>>,
    view: Single<Entity, With<BracketView>>,
    mut shown: Local<Option<(Entity, Bracket)>>,
    mut commands: Commands,
) {
    let Some(tournament) = tournament else {
        return;
    };
    let bracket = &tournament.bracket;
    if shown
        .as_ref()
        .is_some_and(|(view_shown, bracket_shown)| *view_shown == *view && bracket_shown == bracket)
    {
        return;
    }
    let next = bracket.next_match();
    commands.entity(*view).despawn_children();
    for (round, matches) in bracket.overview().into_iter().enumerate() {
        let column = commands
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                row_gap: px(10),
                ..default()
            })
            .with_child(label(
                bracket.round_name(round),
                BRACKET_TEXT_SIZE,
                HINT_COLOR,
            ))
            .id();
        for pairing in matches {
            let up_next = next.is_some_and(|(next_round, players)| {
                next_round == round && pairing.players == players.map(Some)
            });
            let card = commands
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::axes(px(10), px(6)),
                        border: px(2).all(),
                        border_radius: BorderRadius::all(px(6)),
                        min_width: px(120),
                        ..default()
                    },
                    BackgroundColor(BUTTON_COLOR),
                    BorderColor::all(if up_next { Color::WHITE } else { Color::NONE }),
                ))
                .id();
            for seat in 0..2 {
                let (text, color) = seat_label(&tournament, &pairing, seat);
                commands
                    .entity(card)
                    .with_child(label(text, BRACKET_TEXT_SIZE, color));
            }
            commands.entity(column).add_child(card);
        }
        commands.entity(*view).add_child(column);
    }
    *shown = Some((*view, bracket.clone()));
}

/// What seat `seat` (0 or 1) of `pairing` shows: the player in their colour, dimmed once they've
/// lost; "bye"; or "?" until it's known who plays.
fn seat_label(tournament: &Tournament, pairing: &BracketMatch, seat: usize) -> (String, Color) {
    match pairing.players[seat] {
        Some(id) => {
            let player = tournament.bracket.player(id);
            let name = player.map_or("?", Player::name).to_string();
            let color = player.map_or(Color::WHITE, |player| player_color(player.color));
            let lost = pairing.winner.is_some_and(|winner| winner != id);
            let alpha = if lost { KNOCKED_OUT_ALPHA } else { 1.0 };
            (name, color.with_alpha(alpha))
        }
        None if pairing.bye => ("bye".into(), HINT_COLOR),
        None => ("?".into(), HINT_COLOR),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BetCard, BetText, MOST_BACKERS_CHARS, backers_label, bet_hint,
        restart_countdown_for_a_new_match, spawn_next_match_screen, update_bets,
    };
    use crate::menu::widgets::tests::{assert_text_measured, text_layout_app};
    use crate::menu::widgets::{Countdown, countdown};
    use crate::minigames::Minigame;
    use crate::players::Player;
    use crate::tournament::{BetRequest, Tournament};
    use bevy::prelude::*;
    use bevy::ui::InteractionDisabled;
    use lightyear::prelude::{Client, Connected, LocalId, PeerId, RemoteId};
    use std::time::Duration;

    const FULL: Duration = Duration::from_secs(4);

    fn remaining(world: &mut World) -> Duration {
        world
            .query::<&Countdown>()
            .single(world)
            .unwrap()
            .remaining()
    }

    fn three_players() -> Vec<Player> {
        (1..=3)
            .map(|number| Player {
                id: PeerId::Netcode(number),
                number: u32::try_from(number).unwrap(),
                name: format!("Player {number}"),
                color: 0,
            })
            .collect()
    }

    #[test]
    fn many_backers_are_counted_rather_than_named() {
        assert_eq!(backers_label(&[]), "");
        assert_eq!(backers_label(&["You", "Cy"]), "You, Cy");
        let long = "x".repeat(MOST_BACKERS_CHARS / 2);
        assert_eq!(backers_label(&[&long, &long, &long]), "3 players");
    }

    #[test]
    fn the_hint_says_what_you_can_do_or_did() {
        use crate::controls::InputDevice;

        assert!(bet_hint(true, None, InputDevice::KeyboardMouse).contains("You're up"));
        assert!(bet_hint(false, None, InputDevice::KeyboardMouse).contains("← / →"));
        assert_eq!(
            bet_hint(false, Some("Ada"), InputDevice::KeyboardMouse),
            "You bet on Ada: 1 point if they win"
        );
    }

    /// The next-match screen of a three-player tournament as player `you` sees it. Player 1 waits
    /// for the final while 2 and 3 play.
    fn screen_seen_by(you: u64) -> App {
        let mut app = text_layout_app(1280, 720);
        app.add_systems(Startup, spawn_next_match_screen);
        app.add_systems(Update, update_bets);
        let world = app.world_mut();
        let you = LocalId(PeerId::Netcode(you));
        world.spawn((Client, Connected, you, RemoteId(PeerId::Server)));
        world.spawn(Tournament::new(Minigame::TwoPlayerPong, three_players()).unwrap());
        app.update();
        app.update();
        app
    }

    fn shown(app: &mut App, line: BetText) -> String {
        let world = app.world_mut();
        world
            .query::<(&BetText, &Text)>()
            .iter(world)
            .find(|(found, _)| **found == line)
            .map(|(_, text)| text.0.clone())
            .unwrap()
    }

    /// Where every card is, and whether it can be bet on.
    fn cards(app: &mut App) -> Vec<(Vec2, bool)> {
        let world = app.world_mut();
        let mut cards: Vec<(usize, Vec2, bool)> = world
            .query::<(&BetCard, &UiGlobalTransform, Has<InteractionDisabled>)>()
            .iter(world)
            .map(|(card, transform, disabled)| (card.0, transform.translation, !disabled))
            .collect();
        cards.sort_by_key(|(seat, ..)| *seat);
        cards.into_iter().map(|(_, at, open)| (at, open)).collect()
    }

    #[test]
    fn bet_hint_adapts_to_active_input_device() {
        use super::bet_hint;
        use crate::controls::InputDevice;

        assert!(bet_hint(false, None, InputDevice::KeyboardMouse).contains("← / →"));
        assert!(bet_hint(false, None, InputDevice::Gamepad).contains("LB / RB"));
    }

    #[test]
    fn a_player_watching_can_bet_and_nothing_moves_when_they_do() {
        let mut app = screen_seen_by(1);
        assert_text_measured(app.world_mut());
        assert_eq!(shown(&mut app, BetText::Name(0)), "Player 2");
        let before = cards(&mut app);
        assert!(before.iter().all(|(_, open)| *open));
        assert!(before[0].0.x < before[1].0.x, "{before:?}");

        let bettor = three_players().remove(0);
        let bet = BetRequest {
            pick: PeerId::Netcode(2),
            against: PeerId::Netcode(3),
        };
        let world = app.world_mut();
        world
            .query::<&mut Tournament>()
            .single_mut(world)
            .unwrap()
            .place_bet(&bettor, bet)
            .unwrap();
        app.update();
        assert_eq!(shown(&mut app, BetText::Backers(0)), "You");
        assert_eq!(shown(&mut app, BetText::Backers(1)), "");
        assert!(shown(&mut app, BetText::Hint).contains("Player 2"));
        assert_eq!(cards(&mut app), before);
    }

    #[test]
    fn a_player_in_the_match_cant_bet_on_it() {
        let mut app = screen_seen_by(3);
        assert_eq!(shown(&mut app, BetText::Name(1)), "Player 3 (you)");
        assert!(cards(&mut app).iter().all(|(_, open)| !open));
    }

    #[test]
    fn a_new_match_on_the_screen_restarts_the_countdown() {
        let players = three_players();
        let mut world = World::new();
        let tournament = Tournament::new(Minigame::TwoPlayerPong, players.clone()).unwrap();
        let (_, first_match) = tournament.bracket.next_match().unwrap();
        let tournament = world.spawn(tournament).id();
        world.spawn(countdown(FULL, "Starting in"));
        world
            .query::<&mut Countdown>()
            .single_mut(&mut world)
            .unwrap()
            .tick(Duration::from_secs(3));

        // The same match: the countdown carries on.
        world
            .run_system_cached(restart_countdown_for_a_new_match)
            .unwrap();
        world
            .run_system_cached(restart_countdown_for_a_new_match)
            .unwrap();
        assert_eq!(remaining(&mut world), Duration::from_secs(1));

        // A player in it leaves, and the one who stays meets the player who had a bye.
        let present: Vec<PeerId> = players
            .iter()
            .map(|player| player.id)
            .filter(|id| *id != first_match[0])
            .collect();
        world
            .get_mut::<Tournament>(tournament)
            .unwrap()
            .walk_over(&present)
            .unwrap();
        world
            .run_system_cached(restart_countdown_for_a_new_match)
            .unwrap();
        assert_eq!(remaining(&mut world), FULL);
    }
}
