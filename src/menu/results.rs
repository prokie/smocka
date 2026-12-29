//! The results screen: who won, how the minigame ended and everyone's place in it, next to what that
//! makes the standings.

use bevy::prelude::*;
use lightyear::prelude::*;

use super::standings::{standings_captions, standings_list};
use super::tweens::{UiScaleTween, UiSlideTween};
use super::widgets::{
    HINT_COLOR, ShownRows, countdown, label, ranked_player_row, screen, show_rows_with, skip_hint,
};
use crate::config::session::RESULTS_DURATION;
use crate::minigames::outcome::{MinigameResult, Placement, ordinal};
use crate::party::Party;
use crate::players::local_peer_id;
use crate::session::SessionPhase;

/// The headline: who won.
#[derive(Component)]
pub struct WinnerText;

/// The line under the headline: the score, or however the minigame summed up its end.
#[derive(Component)]
pub struct SummaryText;

/// Everyone's place: one row per [`Placement`], best first.
#[derive(Component)]
pub struct PlacementList;

/// How long after the placements the standings pop up, in seconds, so they're read in that order.
const STANDINGS_DELAY: f32 = 0.6;

/// Behind each of the two lists.
const PANEL_COLOR: Color = Color::srgba(0.08, 0.08, 0.11, 0.72);

/// In a [`Party`], it says which round was just played, and what comes next.
pub(super) fn spawn_results_screen(party: Option<Single<&Party>>, mut commands: Commands) {
    let (standings_title, next) = standings_captions(party.as_deref().copied());
    commands.spawn((
        screen(SessionPhase::Results),
        children![
            (
                WinnerText,
                label("", 48.0, Color::WHITE),
                UiScaleTween::pop_in(0.78, 0.30, 0.0),
            ),
            (SummaryText, label("", 24.0, HINT_COLOR)),
            (
                Node {
                    max_width: percent(96),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    column_gap: px(28),
                    row_gap: px(16),
                    ..default()
                },
                children![
                    (
                        results_column(),
                        children![
                            label("This game", 20.0, HINT_COLOR),
                            (
                                PlacementList,
                                Node {
                                    flex_direction: FlexDirection::Column,
                                    row_gap: px(6),
                                    ..default()
                                },
                            ),
                        ],
                    ),
                    (
                        results_column(),
                        UiScaleTween::pop_in(0.01, 0.28, STANDINGS_DELAY),
                        children![label(standings_title, 20.0, HINT_COLOR), standings_list(),],
                    ),
                ],
            ),
            countdown(RESULTS_DURATION, next),
            skip_hint(),
        ],
    ));
}

/// One of the two lists on the results screen, under its title, on a panel that keeps it readable
/// over the menus' backdrop.
fn results_column() -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(10),
            padding: UiRect::axes(px(18), px(14)),
            border_radius: BorderRadius::all(px(10)),
            ..default()
        },
        BackgroundColor(PANEL_COLOR),
    )
}

type ResultRow = (usize, u32, String, u8, bool);

/// The result arrives from the host, possibly after this screen appears, so it's filled in when
/// it does.
pub(super) fn update_results_screen(
    result: Option<Single<&MinigameResult>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut winner_text: Single<&mut Text, (With<WinnerText>, Without<SummaryText>)>,
    mut summary_text: Single<&mut Text, (With<SummaryText>, Without<WinnerText>)>,
    list: Single<Entity, With<PlacementList>>,
    mut shown_rows: Local<ShownRows<ResultRow>>,
    mut commands: Commands,
) {
    if let Some(result) = result {
        let you = local_peer_id(&clients);
        let winners: Vec<&Placement> = result.winners().collect();
        let shown = headline(&winners, you);
        if winner_text.0 != shown {
            winner_text.0 = shown;
        }
        let summary = display_summary(&result);
        if summary_text.0 != summary {
            summary_text.0 = summary;
        }
        let rows = result
            .placements
            .iter()
            .enumerate()
            .map(|(index, placement)| {
                (
                    index,
                    placement.place,
                    placement_label(placement, you),
                    placement.color,
                    Some(placement.player) == you,
                )
            })
            .collect();
        show_rows_with(
            *list,
            rows,
            &mut shown_rows,
            &mut commands,
            |parent, (index, place, text, color, is_you)| {
                let delay = *index as f32 * 0.055;
                parent.with_child((
                    ranked_player_row(*place, text, *color, *is_you),
                    UiScaleTween::pop_in(0.92, 0.24, delay),
                    UiSlideTween::slide_in(Vec2::new(0.0, 14.0), 0.24, delay),
                ));
            },
        );
    }
}

/// Enrich a minigame's factual summary with playful commentary on shutouts, ties, or mutual KOs.
pub fn display_summary(result: &MinigameResult) -> String {
    let summary = result.summary.trim();
    if let Some((left, right)) = summary.split_once(" - ")
        && let (Ok(a), Ok(b)) = (left.trim().parse::<u32>(), right.trim().parse::<u32>())
        && ((a == 0 && b >= 3) || (b == 0 && a >= 3))
    {
        return format!("{summary} — Clean sweep!");
    }
    match summary {
        "No survivors" => "No survivors — Mutual destruction!".into(),
        "Double ring-out!" => "Double ring-out! — Both went swimming!".into(),
        "" if result.placements.len() > 1
            && result
                .placements
                .iter()
                .all(|placement| placement.place == 1) =>
        {
            "Dead heat!".into()
        }
        _ => result.summary.clone(),
    }
}

/// "You win!", "Ada wins!", or for a tie "Ada and Bo win!".
pub fn headline(winners: &[&Placement], you: Option<PeerId>) -> String {
    if winners.iter().any(|winner| Some(winner.player) == you) {
        return "You win!".into();
    }
    match winners {
        [] => "Game over".into(),
        [winner] => format!("{} wins!", winner.name),
        [first @ .., last] => {
            let first: Vec<&str> = first.iter().map(|winner| winner.name.as_str()).collect();
            format!("{} and {} win!", first.join(", "), last.name)
        }
    }
}

/// A placement's row, marking `you`: "1st Ada", "2nd Bo (you)", "3rd Cy (you, DNF)".
pub fn placement_label(placement: &Placement, you: Option<PeerId>) -> String {
    let mut notes = Vec::new();
    if Some(placement.player) == you {
        notes.push("you");
    }
    if !placement.note.is_empty() {
        notes.push(&placement.note);
    }
    let mut line = format!("{} {}", ordinal(placement.place), placement.name);
    if !notes.is_empty() {
        line.push_str(&format!(" ({})", notes.join(", ")));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::{headline, placement_label};
    use crate::minigames::outcome::Placement;
    use lightyear::prelude::PeerId;

    fn placement(id: u64, name: &str, place: u32) -> Placement {
        Placement {
            player: PeerId::Netcode(id),
            name: name.into(),
            color: 0,
            place,
            note: String::new(),
        }
    }

    #[test]
    fn congratulates_you() {
        let ada = placement(1, "Ada", 1);
        assert_eq!(headline(&[&ada], Some(PeerId::Netcode(1))), "You win!");
    }

    #[test]
    fn names_someone_else() {
        let ada = placement(1, "Ada", 1);
        assert_eq!(headline(&[&ada], Some(PeerId::Netcode(3))), "Ada wins!");
    }

    #[test]
    fn names_everyone_who_tied() {
        let (ada, bo, cy) = (
            placement(1, "Ada", 1),
            placement(2, "Bo", 1),
            placement(3, "Cy", 1),
        );
        assert_eq!(headline(&[&ada, &bo], None), "Ada and Bo win!");
        assert_eq!(headline(&[&ada, &bo, &cy], None), "Ada, Bo and Cy win!");
        assert_eq!(headline(&[&ada, &bo], Some(PeerId::Netcode(2))), "You win!");
    }

    #[test]
    fn copes_without_a_winner() {
        assert_eq!(headline(&[], None), "Game over");
    }

    #[test]
    fn marks_you_and_notes() {
        let mut cy = placement(3, "Cy", 3);
        assert_eq!(placement_label(&cy, None), "3rd Cy");
        assert_eq!(
            placement_label(&cy, Some(PeerId::Netcode(3))),
            "3rd Cy (you)"
        );
        cy.note = "DNF".into();
        assert_eq!(placement_label(&cy, None), "3rd Cy (DNF)");
        assert_eq!(
            placement_label(&cy, Some(PeerId::Netcode(3))),
            "3rd Cy (you, DNF)"
        );
    }

    #[test]
    fn display_summary_adds_cheeky_flavor_on_shutouts_and_mutual_kos() {
        use super::display_summary;
        use crate::minigames::outcome::MinigameResult;

        let make = |summary: &str, placements| MinigameResult {
            placements,
            summary: summary.into(),
        };
        assert_eq!(
            display_summary(&make("5 - 0", vec![])),
            "5 - 0 — Clean sweep!"
        );
        assert_eq!(display_summary(&make("5 - 2", vec![])), "5 - 2");
        assert_eq!(
            display_summary(&make("No survivors", vec![])),
            "No survivors — Mutual destruction!"
        );
        assert_eq!(
            display_summary(&make("Double ring-out!", vec![])),
            "Double ring-out! — Both went swimming!"
        );
        assert_eq!(
            display_summary(&make(
                "",
                vec![placement(1, "Ada", 1), placement(2, "Bo", 1)]
            )),
            "Dead heat!"
        );
    }
}
