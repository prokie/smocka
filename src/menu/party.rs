//! A party's screens: the next round's minigame before each round, and the winner after the last.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Button, ScrollArea};
use lightyear::prelude::*;

use super::MenuButton;
use super::notices::NOTICE_BACKGROUND;
use super::standings::standings_list;
use super::tweens::{UiScaleTween, UiSlideTween};
use super::widgets::{
    BUTTON_COLOR, Countdown, HINT_COLOR, ShownRows, SkipHint, countdown, label, screen,
    show_rows_with, skip_hint, status_line,
};
use crate::config::party::{NEXT_ROUND_DURATION, VOTE_CHOICES, VOTE_DURATION, WINNER_DURATION};
use crate::controls::InputDevice;
use crate::minigames::Minigame;
use crate::minigames::settings::{PublishedSettings, SettingValues};
use crate::party::{
    BoardState, Party, PartyAward, VoteMinigame, board_party_winners, name_list, party_winners,
    winners_line,
};
use crate::players::{Player, local_peer_id, player_color};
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

/// Preview card on [`SessionPhase::NextRound`] showing the upcoming minigame's thumbnail,
/// summary, and controls hint once picked.
#[derive(Component)]
pub struct NextRoundPreview;

/// Wrapper around the standings list on [`SessionPhase::NextRound`] (hidden during voting so the
/// 3-card ballot fits cleanly on 720p screens).
#[derive(Component)]
pub(super) struct NextRoundStandings;

/// One-line summary of the vote outcome (e.g. "Won the vote (3–1)") above the chosen minigame's
/// preview.
#[derive(Component)]
pub(super) struct NextRoundVoteResult;

#[derive(Component)]
pub(super) struct NextRoundThumbnail(Option<(&'static str, Minigame)>);

#[derive(Component)]
pub(super) struct NextRoundSummary;

#[derive(Component)]
pub(super) struct NextRoundControls;

/// Container holding the 3-choice minigame voting cards and hint line.
#[derive(Component)]
pub struct VoteSection;

/// One clickable candidate card (`0..VOTE_CHOICES`) in [`VoteSection`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoteCard(usize);

#[derive(Component)]
pub(super) struct VoteCardThumb(usize, Option<(&'static str, Minigame)>);

/// Text slots inside [`VoteSection`], grouped in one enum to avoid query disjointness noise.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VoteText {
    Key(usize),
    Count(usize),
    Name(usize),
    Goal(usize),
    Voters(usize),
    Hint,
}

pub(super) type NextRoundSummaryQuery<'w, 's> = Query<
    'w,
    's,
    &'static mut Text,
    (
        With<NextRoundSummary>,
        Without<NextRoundLine>,
        Without<NextRoundControls>,
        Without<NextRoundVoteResult>,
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
        Without<NextRoundVoteResult>,
    ),
>;

pub(super) type NextRoundVoteResultQuery<'w, 's> = Query<
    'w,
    's,
    (&'static mut Text, &'static mut Node),
    (
        With<NextRoundVoteResult>,
        Without<NextRoundLine>,
        Without<NextRoundSummary>,
        Without<NextRoundControls>,
        Without<NextRoundPreview>,
        Without<NextRoundStandings>,
        Without<SkipHint>,
    ),
>;

const NEXT_ROUND_THUMB_WIDTH: f32 = 240.0;
const VOTE_CARD_WIDTH: f32 = 220.0;
const VOTE_THUMB_WIDTH: f32 = 200.0;
const MOST_VOTERS_CHARS: usize = 28;
/// The most characters of names in the line that says who is still loading. With more, it says how
/// many players instead.
const MOST_LOADING_CHARS: usize = 60;

fn vote_card(slot: usize) -> impl Bundle {
    (
        VoteCard(slot),
        MenuButton::VoteMinigame(slot),
        Button,
        Hovered::default(),
        TabIndex(0),
        UiTransform::default(),
        Node {
            display: Display::None,
            width: px(VOTE_CARD_WIDTH),
            padding: UiRect::all(px(10)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(6),
            border: px(3).all(),
            border_radius: BorderRadius::all(px(10)),
            ..default()
        },
        BackgroundColor(BUTTON_COLOR),
        BorderColor::all(Color::NONE),
        children![
            (
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    (
                        VoteText::Key(slot),
                        label(format!("[{}]", slot + 1), 14.0, HINT_COLOR),
                    ),
                    (VoteText::Count(slot), label("", 14.0, AWARD_TITLE_COLOR),),
                ],
            ),
            (
                VoteCardThumb(slot, None),
                ImageNode::default(),
                Node {
                    width: px(VOTE_THUMB_WIDTH),
                    height: px(VOTE_THUMB_WIDTH * 9.0 / 16.0),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
            ),
            (
                VoteText::Name(slot),
                label("", 20.0, Color::WHITE),
                TextLayout::justify(Justify::Center),
            ),
            (
                VoteText::Goal(slot),
                label("", 14.0, HINT_COLOR),
                TextLayout::justify(Justify::Center),
            ),
            (
                VoteText::Voters(slot),
                label("", 13.0, HINT_COLOR),
                TextLayout::justify(Justify::Center),
                Node {
                    min_height: px(18),
                    ..default()
                },
            ),
        ],
    )
}

pub(super) fn spawn_next_round_screen(mut commands: Commands) {
    commands.spawn((
        screen(SessionPhase::NextRound),
        children![
            (NextRoundLine::Round, label("", 48.0, Color::WHITE)),
            (NextRoundLine::NextUp, label("", 32.0, Color::WHITE)),
            (
                VoteSection,
                Node {
                    display: Display::None,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(12),
                    ..default()
                },
                children![
                    (
                        Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Stretch,
                            column_gap: px(16),
                            ..default()
                        },
                        children![vote_card(0), vote_card(1), vote_card(2)],
                    ),
                    (VoteText::Hint, status_line("", HINT_COLOR)),
                ],
            ),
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
                        NextRoundVoteResult,
                        label("", 16.0, AWARD_TITLE_COLOR),
                        Node {
                            display: Display::None,
                            ..default()
                        },
                    ),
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
            (
                NextRoundStandings,
                Node {
                    display: Display::None,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![standings_list()],
            ),
            countdown(VOTE_DURATION, "Vote closes in"),
            skip_hint(),
        ],
    ));
}

/// The [`Party`] arrives from the host, possibly after this screen appears, so it's filled in when
/// it does.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_next_round_screen(
    party: Option<Single<&Party>>,
    settings: Option<Single<&PublishedSettings>>,
    assets: Option<Res<AssetServer>>,
    mut lines: Query<(&NextRoundLine, &mut Text)>,
    mut preview: Query<
        &mut Node,
        (
            With<NextRoundPreview>,
            Without<NextRoundStandings>,
            Without<SkipHint>,
            Without<NextRoundVoteResult>,
        ),
    >,
    mut standings_wrap: Query<
        &mut Node,
        (
            With<NextRoundStandings>,
            Without<NextRoundPreview>,
            Without<SkipHint>,
            Without<NextRoundVoteResult>,
        ),
    >,
    mut skip_hints: Query<
        &mut Node,
        (
            With<SkipHint>,
            Without<NextRoundPreview>,
            Without<NextRoundStandings>,
            Without<NextRoundVoteResult>,
        ),
    >,
    mut countdowns: Query<(Entity, &mut Countdown)>,
    mut countdown_stage: Local<Option<(Entity, bool)>>,
    mut vote_result: NextRoundVoteResultQuery,
    mut thumb: Query<(&mut NextRoundThumbnail, &mut ImageNode)>,
    mut summary: NextRoundSummaryQuery,
    mut controls: NextRoundControlsQuery,
) {
    let Some(party) = party else {
        return;
    };
    let decided = party.next.is_some();
    for (line, mut text) in &mut lines {
        let shown = next_round_line(*line, &party);
        if text.0 != shown {
            text.0 = shown;
        }
    }
    let preview_display = if decided {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut preview {
        if node.display != preview_display {
            node.display = preview_display;
        }
    }
    for mut node in &mut standings_wrap {
        if node.display != preview_display {
            node.display = preview_display;
        }
    }
    // Once the round waits for someone to load, there's nothing left to skip.
    let skip_display = if party.is_waiting_for_players() {
        Display::None
    } else {
        preview_display
    };
    for mut node in &mut skip_hints {
        if node.display != skip_display {
            node.display = skip_display;
        }
    }
    if let Ok((entity, mut countdown)) = countdowns.single_mut() {
        let stage = (entity, decided);
        if *countdown_stage != Some(stage) {
            if decided {
                countdown.reset_to(NEXT_ROUND_DURATION, "Starting in");
            } else {
                countdown.reset_to(VOTE_DURATION, "Vote closes in");
            }
            *countdown_stage = Some(stage);
        }
    }
    let outcome_text = party
        .vote
        .as_ref()
        .and_then(|vote| vote.outcome.as_ref())
        .map(crate::party::VoteOutcome::summary);
    for (mut text, mut node) in &mut vote_result {
        match &outcome_text {
            Some(line) if decided => {
                if node.display != Display::Flex {
                    node.display = Display::Flex;
                }
                if text.0 != *line {
                    text.0.clone_from(line);
                }
            }
            _ => {
                if node.display != Display::None {
                    node.display = Display::None;
                }
            }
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

/// Say who the round waits for instead of counting down, once it would have started if everyone had
/// loaded its minigame.
pub(super) fn show_who_is_loading(
    party: Option<Single<&Party>>,
    players: Query<&Player>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut countdowns: Query<&mut Countdown>,
) {
    let shown = party
        .filter(|party| party.is_waiting_for_players())
        .map(|party| loading_line(&party.loading.missing(players), local_peer_id(&clients)));
    for mut countdown in &mut countdowns {
        if countdown.instead != shown {
            countdown.instead.clone_from(&shown);
        }
    }
}

/// Who the round waits for, as the player `you` sees it: "Waiting for Ada and Bo to load...".
fn loading_line(missing: &[&Player], you: Option<PeerId>) -> String {
    let is_you = |player: &Player| Some(player.id) == you;
    match missing {
        [] => "Starting...".into(),
        [only] if is_you(only) => "Loading...".into(),
        _ => {
            let names: Vec<&str> = missing
                .iter()
                .map(|player| if is_you(player) { "you" } else { player.name() })
                .collect();
            let names = name_list(&names);
            if names.chars().count() <= MOST_LOADING_CHARS {
                format!("Waiting for {names} to load...")
            } else {
                format!("Waiting for {} players to load...", missing.len())
            }
        }
    }
}

/// Update the 3-choice minigame voting cards, live tallies, voter lists, and hint text.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_vote_screen(
    device: Option<Res<InputDevice>>,
    party: Option<Single<&Party>>,
    settings: Option<Single<&PublishedSettings>>,
    assets: Option<Res<AssetServer>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut section: Query<&mut Node, (With<VoteSection>, Without<VoteCard>)>,
    mut cards: Query<(&VoteCard, &mut Node, &mut BorderColor), Without<VoteSection>>,
    mut thumbs: Query<(&mut VoteCardThumb, &mut ImageNode)>,
    mut texts: Query<(&VoteText, &mut Text, &mut TextColor)>,
) {
    let Some(party) = party else {
        return;
    };
    let voting = party.next.is_none() && party.vote.is_some();
    let section_display = if voting { Display::Flex } else { Display::None };
    for mut node in &mut section {
        if node.display != section_display {
            node.display = section_display;
        }
    }
    if !voting {
        return;
    }
    let Some(vote) = party.vote.as_ref() else {
        return;
    };
    let active_device = device.as_deref().copied().unwrap_or_default();
    let you = local_peer_id(&clients);
    let local_choice = you.and_then(|id| vote.choice_of(id));
    let is_double = you.is_some_and(|id| vote.is_double_voter(id));
    let pick_border = if is_double {
        AWARD_TITLE_COLOR
    } else {
        Color::WHITE
    };

    for (VoteCard(slot), mut node, mut border) in &mut cards {
        let visible = *slot < vote.candidates.len() && *slot < VOTE_CHOICES;
        let expected = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != expected {
            node.display = expected;
        }
        let outline = if visible && local_choice == Some(*slot) {
            pick_border
        } else {
            Color::NONE
        };
        border.set_if_neq(BorderColor::all(outline));
    }

    let default_settings = SettingValues::default();
    let active_settings = settings.as_deref().map_or(&default_settings, |s| &s.0);
    if let Some(assets) = assets {
        for (mut thumb, mut image) in &mut thumbs {
            let Some(&game) = vote.candidates.get(thumb.0) else {
                continue;
            };
            let path = game.thumbnail(active_settings);
            if thumb.1 != Some((path, game)) {
                thumb.1 = Some((path, game));
                image.image = assets.load(path);
            }
        }
    }

    let picked_name = local_choice
        .and_then(|slot| vote.candidates.get(slot))
        .map(|game| game.info().name);

    for (kind, mut text, mut color) in &mut texts {
        match *kind {
            VoteText::Key(slot) => {
                let shown = match active_device {
                    InputDevice::KeyboardMouse => format!("[{}]", slot + 1),
                    InputDevice::Gamepad => String::new(),
                };
                if text.0 != shown {
                    text.0 = shown;
                }
            }
            VoteText::Count(slot) => {
                let total = vote.votes_for(slot);
                let shown = match total {
                    0 => String::new(),
                    1 => "1 vote".into(),
                    n => format!("{n} votes"),
                };
                if text.0 != shown {
                    text.0 = shown;
                }
                let count_color = if total > 0 {
                    AWARD_TITLE_COLOR
                } else {
                    HINT_COLOR
                };
                color.set_if_neq(TextColor(count_color));
            }
            VoteText::Name(slot) => {
                let shown = vote
                    .candidates
                    .get(slot)
                    .map_or("", |game| game.info().name);
                if text.0 != shown {
                    text.0 = shown.into();
                }
            }
            VoteText::Goal(slot) => {
                let shown = vote.candidates.get(slot).map_or("", |game| {
                    let info = game.info();
                    if info.goal.is_empty() {
                        info.summary
                    } else {
                        info.goal
                    }
                });
                if text.0 != shown {
                    text.0 = shown.into();
                }
            }
            VoteText::Voters(slot) => {
                let labels: Vec<String> = vote
                    .voters_for(slot)
                    .map(|ballot| {
                        let base = if Some(ballot.voter) == you {
                            "You"
                        } else {
                            ballot.name.as_str()
                        };
                        if ballot.weight > 1 {
                            format!("{base} ({}×)", ballot.weight)
                        } else {
                            base.into()
                        }
                    })
                    .collect();
                let shown = voters_label(&labels);
                if text.0 != shown {
                    text.0 = shown;
                }
            }
            VoteText::Hint => {
                let (shown, hint_color) = vote_hint(picked_name, is_double, active_device);
                if text.0 != shown {
                    text.0 = shown;
                }
                color.set_if_neq(TextColor(hint_color));
            }
        }
    }
}

/// Pressing `1`, `2`, or `3` on the keyboard casts a vote for that candidate card while voting is
/// open.
pub(super) fn vote_on_input(
    keys: Res<ButtonInput<KeyCode>>,
    party: Option<Single<&Party>>,
    mut commands: Commands,
) {
    let Some(vote) = party
        .as_deref()
        .filter(|party| party.next.is_none())
        .and_then(|party| party.vote.as_ref())
    else {
        return;
    };
    let choice = if keys.any_just_pressed([KeyCode::Digit1, KeyCode::Numpad1]) {
        Some(0)
    } else if keys.any_just_pressed([KeyCode::Digit2, KeyCode::Numpad2]) {
        Some(1)
    } else if keys.any_just_pressed([KeyCode::Digit3, KeyCode::Numpad3]) {
        Some(2)
    } else {
        None
    };
    if let Some(choice) = choice
        && choice < vote.candidates.len()
    {
        commands.queue(VoteMinigame(choice));
    }
}

/// Comma-separated voter names under a vote card, collapsing to a count if too wide.
fn voters_label(names: &[String]) -> String {
    let all = names.join(", ");
    if all.chars().count() <= MOST_VOTERS_CHARS {
        all
    } else {
        format!("{} voters", names.len())
    }
}

/// Hint line under the 3 vote cards, highlighting the 2× last-place underdog bonus when active.
pub fn vote_hint(picked: Option<&str>, double_voter: bool, device: InputDevice) -> (String, Color) {
    let controls = match device {
        InputDevice::KeyboardMouse => "1–3 or click",
        InputDevice::Gamepad => "D-pad + A",
    };
    match (double_voter, picked) {
        (true, Some(game)) => (
            format!("You voted for {game} (2×) — pick another to switch"),
            AWARD_TITLE_COLOR,
        ),
        (true, None) => (
            format!("Last place bonus: your vote counts 2×! Pick with {controls}"),
            AWARD_TITLE_COLOR,
        ),
        (false, Some(game)) => (
            format!("You voted for {game} — pick another to switch"),
            HINT_COLOR,
        ),
        (false, None) => (
            format!("Pick the next minigame with {controls}"),
            HINT_COLOR,
        ),
    }
}

/// What `line` of the next-round screen shows for `party`.
pub fn next_round_line(line: NextRoundLine, party: &Party) -> String {
    match line {
        NextRoundLine::Round if party.round() == party.rounds => "Final round".into(),
        NextRoundLine::Round => format!("Round {} of {}", party.round(), party.rounds),
        NextRoundLine::NextUp => match party.next {
            Some(game) => format!("Next up: {}", game.info().name),
            None if party.vote.is_some() => "Vote for the next minigame!".into(),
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
    use bevy::prelude::*;
    use lightyear::prelude::{Client, Connected, LocalId, PeerId, RemoteId};

    use super::{
        AWARD_TITLE_COLOR, NextRoundLine, NextRoundPreview, VoteCard, VoteSection, VoteText,
        loading_line, next_round_line, show_who_is_loading, spawn_next_round_screen,
        update_next_round_screen, update_vote_screen, vote_hint,
    };
    use crate::controls::InputDevice;
    use crate::menu::widgets::tests::{assert_text_measured, text_layout_app};
    use crate::menu::widgets::{Countdown, SkipHint, update_countdowns};
    use crate::minigames::{Minigame, register_all};
    use crate::party::{MinigameVote, Party};
    use crate::players::Player;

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
        party.vote = Some(MinigameVote::new(
            1,
            vec![Minigame::Racing, Minigame::Sumo],
            Vec::new(),
        ));
        assert_eq!(
            next_round_line(NextRoundLine::NextUp, &party),
            "Vote for the next minigame!"
        );
        party.next = Some(Minigame::Racing);
        assert_eq!(
            next_round_line(NextRoundLine::NextUp, &party),
            "Next up: Racing"
        );
        party.played = 4;
        assert_eq!(next_round_line(NextRoundLine::Round, &party), "Final round");
    }

    fn player(number: u32, name: &str) -> Player {
        Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: name.into(),
            color: 0,
        }
    }

    #[test]
    fn the_loading_line_names_whoever_the_round_waits_for() {
        let (ada, bo) = (player(1, "Ada"), player(2, "Bo"));
        assert_eq!(loading_line(&[&ada], None), "Waiting for Ada to load...");
        assert_eq!(
            loading_line(&[&ada, &bo], None),
            "Waiting for Ada and Bo to load..."
        );
        assert_eq!(loading_line(&[&bo], Some(bo.id)), "Loading...");
        assert_eq!(
            loading_line(&[&ada, &bo], Some(bo.id)),
            "Waiting for Ada and you to load..."
        );
        assert_eq!(loading_line(&[], Some(bo.id)), "Starting...");

        let long = player(3, "Maximiliana-Anne");
        assert_eq!(
            loading_line(&[&long; 5], None),
            "Waiting for 5 players to load..."
        );
    }

    #[test]
    fn the_screen_stops_counting_down_while_someone_is_loading() {
        register_all();
        let mut app = text_layout_app(1280, 720);
        app.init_resource::<Time>();
        app.add_systems(Startup, spawn_next_round_screen);
        app.add_systems(
            Update,
            (
                update_next_round_screen,
                show_who_is_loading,
                update_countdowns,
            )
                .chain(),
        );
        let mut party = Party::new(5);
        party.next = Some(Minigame::Racing);
        let ada = player(1, "Ada");
        party.loading.loaded = vec![ada.id];
        let world = app.world_mut();
        world.spawn(ada);
        world.spawn(player(2, "Bo"));
        world.spawn(party);

        let shown = |app: &mut App, waiting: bool| {
            let world = app.world_mut();
            let mut party = world.query::<&mut Party>().single_mut(world).unwrap();
            party.loading.waiting = waiting;
            app.update();
            let world = app.world_mut();
            let mut line = world.query_filtered::<&Text, With<Countdown>>();
            let line = line.single(world).unwrap().0.clone();
            let mut hint = world.query_filtered::<&Node, With<SkipHint>>();
            (line, hint.single(world).unwrap().display)
        };
        assert_eq!(
            shown(&mut app, false),
            ("Starting in 3...".into(), Display::Flex)
        );
        assert_eq!(
            shown(&mut app, true),
            ("Waiting for Bo to load...".into(), Display::None)
        );
    }

    #[test]
    fn vote_hint_highlights_double_voters_and_adapts_to_input_device() {
        let (kb, _) = vote_hint(None, false, InputDevice::KeyboardMouse);
        assert!(kb.contains("1–3 or click"));
        let (gp, _) = vote_hint(None, false, InputDevice::Gamepad);
        assert!(gp.contains("D-pad + A"));

        let (underdog, color) = vote_hint(None, true, InputDevice::KeyboardMouse);
        assert!(underdog.contains("2×"));
        assert_eq!(color, AWARD_TITLE_COLOR);

        let (picked, color) = vote_hint(Some("Sumo"), true, InputDevice::KeyboardMouse);
        assert!(picked.contains("Sumo") && picked.contains("2×"));
        assert_eq!(color, AWARD_TITLE_COLOR);
    }

    #[test]
    fn voting_screen_shows_three_cards_highlights_pick_and_switches_to_preview() {
        register_all();
        let mut app = text_layout_app(1280, 720);
        app.add_systems(Startup, spawn_next_round_screen);
        app.add_systems(Update, (update_next_round_screen, update_vote_screen));

        let you = PeerId::Netcode(2);
        let mut party = Party::new(5);
        let mut vote = MinigameVote::new(
            1,
            vec![Minigame::Racing, Minigame::Sumo, Minigame::Minigolf],
            vec![you],
        );
        let bo = Player {
            id: you,
            number: 2,
            name: "Bo".into(),
            color: 1,
        };
        vote.cast(&bo, 1);
        party.vote = Some(vote);

        let world = app.world_mut();
        world.spawn((Client, Connected, LocalId(you), RemoteId(PeerId::Server)));
        world.spawn(party);
        app.update();
        app.update();
        assert_text_measured(app.world_mut());

        // Voting section is visible, preview is hidden, and card 1 is highlighted in gold (2x).
        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<&Node, With<VoteSection>>()
                .single(world)
                .unwrap()
                .display,
            Display::Flex
        );
        assert_eq!(
            world
                .query_filtered::<&Node, With<NextRoundPreview>>()
                .single(world)
                .unwrap()
                .display,
            Display::None
        );
        let mut card_borders: Vec<(usize, BorderColor)> = world
            .query::<(&VoteCard, &BorderColor)>()
            .iter(world)
            .map(|(card, border)| (card.0, *border))
            .collect();
        card_borders.sort_by_key(|(slot, _)| *slot);
        assert_eq!(card_borders[0].1, BorderColor::all(Color::NONE));
        assert_eq!(card_borders[1].1, BorderColor::all(AWARD_TITLE_COLOR));
        assert_eq!(card_borders[2].1, BorderColor::all(Color::NONE));

        let voters_1 = world
            .query::<(&VoteText, &Text)>()
            .iter(world)
            .find(|(kind, _)| **kind == VoteText::Voters(1))
            .map(|(_, text)| text.0.clone())
            .unwrap();
        assert_eq!(voters_1, "You (2×)");

        // Once the host resolves `party.next`, the screen switches to the preview.
        world.query::<&mut Party>().single_mut(world).unwrap().next = Some(Minigame::Sumo);
        app.update();
        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<&Node, With<VoteSection>>()
                .single(world)
                .unwrap()
                .display,
            Display::None
        );
        assert_eq!(
            world
                .query_filtered::<&Node, With<NextRoundPreview>>()
                .single(world)
                .unwrap()
                .display,
            Display::Flex
        );
    }
}
