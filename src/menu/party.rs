//! A party's screens: the next round's minigame before each round, and the winner after the last.

use bevy::prelude::*;
use bevy::ui_widgets::ScrollArea;

use super::notices::NOTICE_BACKGROUND;
use super::standings::StandingsList;
use super::tweens::{UiScaleTween, UiSlideTween};
use super::widgets::{HINT_COLOR, ShownRows, countdown, label, screen, show_rows_with, skip_hint};
use crate::config::party::{NEXT_ROUND_DURATION, WINNER_DURATION};
use crate::minigames::Minigame;
use crate::minigames::settings::{PublishedSettings, SettingValues};
use crate::party::{
    BoardState, Party, PartyAward, board_party_winners, party_winners, winners_line,
};
use crate::players::{Player, player_color};
use crate::session::SessionPhase;
use crate::standings::Points;
use crate::ui::callouts::{PrettyText, TextEffect, pretty_text_node};

/// Warm gold title colour for superlative award cards on the party-over screen.
const AWARD_TITLE_COLOR: Color = Color::srgb(1.0, 0.85, 0.35);

/// The next-round screen's lines that show the party.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextRoundLine {
    /// "Round 2 of 5".
    Round,
    /// "Next up: Racing".
    NextUp,
}

/// The headline of the party's last screen: "Ada wins the party!".
#[derive(Component)]
pub struct WinnerLine;

/// Section wrapping the superlative award cards on the party-over screen (hidden when none were
/// earned).
#[derive(Component)]
pub struct PartyAwardsSection;

/// Horizontal row of [`PartyAward`] cards inside [`PartyAwardsSection`].
#[derive(Component)]
pub struct PartyAwardsList;

fn standings_list() -> impl Bundle {
    (
        StandingsList,
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            ..default()
        },
    )
}

/// Preview card on [`SessionPhase::NextRound`] showing the upcoming minigame's thumbnail,
/// summary, and controls hint once picked.
#[derive(Component)]
pub struct NextRoundPreview;

#[derive(Component)]
pub(super) struct NextRoundThumbnail(Option<(&'static str, Minigame)>);

#[derive(Component)]
pub(super) struct NextRoundSummary;

#[derive(Component)]
pub(super) struct NextRoundControls;

pub(super) type NextRoundSummaryQuery<'w, 's> = Query<
    'w,
    's,
    &'static mut Text,
    (
        With<NextRoundSummary>,
        Without<NextRoundLine>,
        Without<NextRoundControls>,
    ),
>;

pub(super) type NextRoundControlsQuery<'w, 's> = Query<
    'w,
    's,
    &'static mut Text,
    (
        With<NextRoundControls>,
        Without<NextRoundLine>,
        Without<NextRoundSummary>,
    ),
>;

const NEXT_ROUND_THUMB_WIDTH: f32 = 240.0;

pub(super) fn spawn_next_round_screen(mut commands: Commands) {
    commands.spawn((
        screen(SessionPhase::NextRound),
        children![
            (NextRoundLine::Round, label("", 48.0, Color::WHITE)),
            (NextRoundLine::NextUp, label("", 32.0, Color::WHITE)),
            (
                NextRoundPreview,
                Node {
                    display: Display::None,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(6),
                    ..default()
                },
                children![
                    (
                        NextRoundThumbnail(None),
                        ImageNode::default(),
                        Node {
                            width: px(NEXT_ROUND_THUMB_WIDTH),
                            height: px(NEXT_ROUND_THUMB_WIDTH * 9.0 / 16.0),
                            border_radius: BorderRadius::all(px(8)),
                            ..default()
                        },
                    ),
                    (
                        NextRoundSummary,
                        label("", 18.0, Color::srgb(0.86, 0.88, 0.94))
                    ),
                    (NextRoundControls, label("", 15.0, HINT_COLOR)),
                ],
            ),
            standings_list(),
            countdown(NEXT_ROUND_DURATION, "Starting in"),
            skip_hint(),
        ],
    ));
}

/// The [`Party`] arrives from the host, possibly after this screen appears, so it's filled in when
/// it does.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_next_round_screen(
    party: Option<Single<&Party>>,
    settings: Option<Single<&PublishedSettings>>,
    assets: Option<Res<AssetServer>>,
    mut lines: Query<(&NextRoundLine, &mut Text)>,
    mut preview: Query<&mut Node, With<NextRoundPreview>>,
    mut thumb: Query<(&mut NextRoundThumbnail, &mut ImageNode)>,
    mut summary: NextRoundSummaryQuery,
    mut controls: NextRoundControlsQuery,
) {
    let Some(party) = party else {
        return;
    };
    for (line, mut text) in &mut lines {
        let shown = next_round_line(*line, &party);
        if text.0 != shown {
            text.0 = shown;
        }
    }
    let expected_display = if party.next.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut preview {
        if node.display != expected_display {
            node.display = expected_display;
        }
    }
    if let Some(game) = party.next {
        let info = game.info();
        let default_settings = SettingValues::default();
        let active_settings = settings.as_deref().map_or(&default_settings, |s| &s.0);
        let thumb_path = game.thumbnail(active_settings);
        if let Some(assets) = assets {
            for (mut shown, mut image) in &mut thumb {
                if shown.0 != Some((thumb_path, game)) {
                    shown.0 = Some((thumb_path, game));
                    image.image = assets.load(thumb_path);
                }
            }
        }
        for mut text in &mut summary {
            if text.0 != info.summary {
                text.0 = info.summary.into();
            }
        }
        for mut text in &mut controls {
            if text.0 != info.controls_hint {
                text.0 = info.controls_hint.into();
            }
        }
    }
}

/// What `line` of the next-round screen shows for `party`.
pub fn next_round_line(line: NextRoundLine, party: &Party) -> String {
    match line {
        NextRoundLine::Round if party.round() == party.rounds => "Final round".into(),
        NextRoundLine::Round => format!("Round {} of {}", party.round(), party.rounds),
        NextRoundLine::NextUp => match party.next {
            Some(game) => format!("Next up: {}", game.info().name),
            None => "Picking a game...".into(),
        },
    }
}

pub(super) fn spawn_party_over_screen(mut commands: Commands) {
    commands.spawn((
        screen(SessionPhase::PartyOver),
        children![
            (
                WinnerLine,
                label("", 48.0, Color::WHITE),
                UiScaleTween::pop_in(0.78, 0.32, 0.0),
            ),
            (
                ScrollArea,
                Node {
                    max_height: percent(62),
                    max_width: percent(94),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(12),
                    ..default()
                },
                children![
                    label("Final standings", 20.0, HINT_COLOR),
                    standings_list(),
                    (
                        PartyAwardsSection,
                        Node {
                            display: Display::None,
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            row_gap: px(10),
                            margin: UiRect::top(px(8)),
                            ..default()
                        },
                        children![
                            label("Awards", 20.0, HINT_COLOR),
                            (
                                PartyAwardsList,
                                Node {
                                    flex_direction: FlexDirection::Row,
                                    flex_wrap: FlexWrap::Wrap,
                                    justify_content: JustifyContent::Center,
                                    column_gap: px(12),
                                    row_gap: px(10),
                                    ..default()
                                },
                            ),
                        ],
                    ),
                ],
            ),
            countdown(WINNER_DURATION, "Back to the lobby in"),
            skip_hint(),
        ],
    ));
}

fn award_card(award: &PartyAward) -> impl Bundle {
    let accent = player_color(award.color);
    (
        Node {
            min_width: px(190),
            padding: UiRect::axes(px(16), px(10)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(4),
            border: UiRect::top(px(3)),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        BackgroundColor(NOTICE_BACKGROUND),
        BorderColor::all(accent),
        children![
            (
                pretty_text_node(),
                PrettyText::new(
                    award.title.clone(),
                    18.0,
                    AWARD_TITLE_COLOR,
                    TextEffect::award()
                ),
            ),
            (
                Node {
                    column_gap: px(8),
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    (
                        Node {
                            width: px(12),
                            height: px(12),
                            border_radius: BorderRadius::all(px(3)),
                            ..default()
                        },
                        BackgroundColor(accent),
                    ),
                    label(award.name.clone(), 17.0, Color::WHITE),
                ],
            ),
            label(award.detail.clone(), 14.0, HINT_COLOR),
        ],
    )
}

/// Name the winners (in the winner's colour if there's only one) and populate the superlative
/// award cards once [`Party::awards`] arrives from the host.
pub(super) fn update_party_over_screen(
    players: Query<(&Player, &Points)>,
    (party, board): (Option<Single<&Party>>, Option<Single<&BoardState>>),
    line: Single<(&mut Text, &mut TextColor), With<WinnerLine>>,
    mut section: Single<&mut Node, With<PartyAwardsSection>>,
    list: Single<Entity, With<PartyAwardsList>>,
    mut shown_awards: Local<ShownRows<(usize, PartyAward)>>,
    mut commands: Commands,
) {
    let (shown, color) = if let Some(board) = board {
        let winners = board_party_winners(&board);
        let names: Vec<&str> = winners.iter().map(|p| p.name.as_str()).collect();
        let text = match names.as_slice() {
            [] => "Nobody wins the party.".into(),
            [one] => format!("{one} wins the party!"),
            [rest @ .., last] => format!("{} and {last} win the party!", rest.join(", ")),
        };
        let color = match winners.as_slice() {
            [one] => player_color(one.color),
            _ => Color::WHITE,
        };
        (text, color)
    } else {
        let winners = party_winners(
            players
                .iter()
                .map(|(player, points)| (player.clone(), *points)),
        );
        let color = match winners.as_slice() {
            [one] => one.color(),
            _ => Color::WHITE,
        };
        (winners_line(&winners), color)
    };
    let (mut text, mut text_color) = line.into_inner();
    if text.0 != shown {
        text.0 = shown;
    }
    text_color.set_if_neq(TextColor(color));

    let awards = party.map_or_else(Vec::new, |party| party.awards.clone());
    let expected_display = if awards.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if section.display != expected_display {
        section.display = expected_display;
    }
    let indexed_awards: Vec<(usize, PartyAward)> = awards.into_iter().enumerate().collect();
    show_rows_with(
        *list,
        indexed_awards,
        &mut shown_awards,
        &mut commands,
        |parent, (index, award)| {
            let delay = 0.08 + *index as f32 * 0.07;
            parent.with_child((
                award_card(award),
                UiScaleTween::pop_in(0.86, 0.28, delay),
                UiSlideTween::slide_in(Vec2::new(0.0, 16.0), 0.28, delay),
            ));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{NextRoundLine, next_round_line};
    use crate::minigames::{Minigame, register_all};
    use crate::party::Party;

    #[test]
    fn the_next_round_screen_shows_the_round_and_the_pick() {
        register_all();
        let mut party = Party::new(5);
        party.played = 1;
        assert_eq!(
            next_round_line(NextRoundLine::Round, &party),
            "Round 2 of 5"
        );
        assert_eq!(
            next_round_line(NextRoundLine::NextUp, &party),
            "Picking a game..."
        );
        party.next = Some(Minigame::Racing);
        assert_eq!(
            next_round_line(NextRoundLine::NextUp, &party),
            "Next up: Racing"
        );
        party.played = 4;
        assert_eq!(next_round_line(NextRoundLine::Round, &party), "Final round");
    }
}
