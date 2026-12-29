//! Mimic on this peer's screen and speakers: the backdrop, what's going on (listen, get ready,
//! record, whose attempt is playing), bars showing the sound and the attempts at it (see
//! [`panel`](super::panel)), each player's avatar on the stage as their attempt plays (see
//! [`stage`](super::stage)), the microphone's level, every attempt's score as it's revealed, and
//! everyone's points. Plays the clip, the countdown, and each attempt. Also opens the
//! [`Microphone`] for the game, which is why tests (which have no visuals) don't use one.

use std::sync::Arc;

use bevy::prelude::*;
use lightyear::prelude::*;

use super::PHASE;
use super::config::{CLIPS, PLAYBACK_RATE};
use super::microphone::Microphone;
use super::panel::{Panel, new_panel, update_panel};
use super::round::{AttemptScore, HeardAttempts, MimicRound, MimicStage};
use super::stage::{AvatarAssets, load_avatars, update_stage};
use super::voice::VoiceInput;
use smocka_shared::camera::gameplay_camera_2d;
use smocka_shared::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::players::{Player, local_peer_id, player_color};
use smocka_shared::sound::play_sound;
use smocka_shared::ui::callouts::{PrettyText, TextEffect, pretty_text_node};

const BACKDROP_IMAGE: &str = "minigames/mimic/backdrop.png";
const COUNTDOWN_SOUND: &str = "minigames/countdown.wav";
const GO_SOUND: &str = "minigames/go.wav";
const CLIP_VOLUME: f32 = 0.9;
const ATTEMPT_VOLUME: f32 = 1.0;
const COUNTDOWN_VOLUME: f32 = 0.5;

const HUD_MARGIN: f32 = 16.0;
const TITLE_FONT_SIZE: f32 = 40.0;
const SUBTITLE_FONT_SIZE: f32 = 24.0;
const ROW_FONT_SIZE: f32 = 18.0;
const DETAIL_FONT_SIZE: f32 = 14.0;
const SIDE_FONT_SIZE: f32 = 18.0;
const METER_WIDTH: f32 = 360.0;
const METER_HEIGHT: f32 = 14.0;
const TEXT_COLOR: Color = Color::WHITE;
const DIM_COLOR: Color = Color::srgba(0.85, 0.87, 0.95, 0.8);
const WARNING_COLOR: Color = Color::srgb(1.0, 0.55, 0.45);
const METER_BACK: Color = Color::srgba(0.0, 0.0, 0.0, 0.45);
const LEVEL_COLOR: Color = Color::srgb(0.45, 0.9, 0.55);
const TIME_COLOR: Color = Color::srgb(1.0, 0.8, 0.35);
/// A level meter reads louder than the raw peak, so a normal voice fills most of it.
const LEVEL_BOOST: f32 = 2.5;

/// The sounds Mimic plays that come from files.
#[derive(Resource)]
struct MimicSounds {
    /// One per [`CLIPS`] entry, in the same order.
    clips: Vec<Handle<AudioSource>>,
    countdown: Handle<AudioSource>,
    go: Handle<AudioSource>,
}

/// What this peer has already shown and played of the current stage.
#[derive(Resource, Debug, Default)]
pub(super) struct StageView {
    /// The [`MimicRound::step`] last seen.
    step: u32,
    /// Seconds since that step started here.
    pub(super) elapsed: f32,
    /// Countdown beeps played so far in [`MimicStage::Ready`].
    beeps: u32,
    /// Whether this stage's play of the clip has started, after its lead-in.
    clip_played: bool,
    /// Whether the current attempt's score is showing.
    pub(super) revealed: bool,
    /// What the score list last showed, to rebuild it only when that changes.
    shown: Option<(u32, usize)>,
}

/// Which of the HUD's texts this is.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum HudText {
    /// "Round 1 / 3", top left.
    Round,
    /// The line under the title.
    Subtitle,
    /// Why this player can't record, if they can't.
    Problem,
    /// Everyone's points, top right.
    Totals,
}

/// Big centered headline (`"Mimic it now!"`, `"Listen!"`, etc.) rendered with [`PrettyText`].
#[derive(Component)]
struct MimicTitle;

/// Which part of a meter this is: the microphone's level, or how much recording time is used.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum MeterPart {
    LevelBar,
    LevelFill,
    TimeBar,
    TimeFill,
}
/// The column of revealed scores.
#[derive(Component)]
struct ScoreList;

/// Local-only screen, sound and microphone for Mimic.
pub struct MimicVisualsPlugin;

impl Plugin for MimicVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StageView>();
        app.add_systems(Startup, load_sounds);
        app.add_systems(
            OnEnter(PHASE),
            (
                open_microphone,
                load_avatars,
                spawn_scene,
                spawn_hud,
                reset_view,
            ),
        );
        app.add_systems(OnExit(PHASE), (close_microphone, cleanup_visuals));
        app.add_systems(
            Update,
            (
                follow_stage,
                update_hud,
                update_meters,
                update_scores,
                update_panel,
                update_stage,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(MimicSounds {
        clips: CLIPS.iter().map(|clip| assets.load(clip.file)).collect(),
        countdown: assets.load(COUNTDOWN_SOUND),
        go: assets.load(GO_SOUND),
    });
}

fn open_microphone(mut commands: Commands) {
    commands.insert_resource(VoiceInput(Box::new(Microphone::open())));
}

fn close_microphone(mut commands: Commands) {
    debug!("Closing the microphone after Mimic");
    commands.remove_resource::<VoiceInput>();
}

fn cleanup_visuals(mut commands: Commands) {
    commands.remove_resource::<Panel>();
    commands.remove_resource::<AvatarAssets>();
}

fn reset_view(mut view: ResMut<StageView>) {
    *view = StageView::default();
}

fn spawn_scene(assets: Res<AssetServer>, mut commands: Commands) {
    debug!("Spawning the Mimic stage");
    commands.spawn(gameplay_camera_2d(PHASE, VIEW_WIDTH, VIEW_HEIGHT));
    commands.spawn((
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(Vec2::new(VIEW_WIDTH, VIEW_HEIGHT)),
            ..Sprite::from_image(assets.load(BACKDROP_IMAGE))
        },
    ));
}

fn text(content: &str, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(content),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        TextLayout::justify(Justify::Center),
    )
}

/// A bar `METER_WIDTH` wide, filled from the left by its `fill` child.
fn meter(bar: MeterPart, fill: MeterPart, color: Color) -> impl Bundle {
    (
        bar,
        Node {
            width: px(METER_WIDTH),
            height: px(METER_HEIGHT),
            display: Display::None,
            border_radius: BorderRadius::all(px(METER_HEIGHT / 2.0)),
            ..default()
        },
        BackgroundColor(METER_BACK),
        children![(
            fill,
            Node {
                width: percent(0),
                height: percent(100),
                border_radius: BorderRadius::all(px(METER_HEIGHT / 2.0)),
                ..default()
            },
            BackgroundColor(color),
        )],
    )
}

fn spawn_hud(mut images: ResMut<Assets<Image>>, mut commands: Commands) {
    let (panel, panel_node) = new_panel(&mut images);
    commands.insert_resource(panel);
    commands.spawn((
        DespawnOnExit(PHASE),
        HudText::Round,
        text("", SIDE_FONT_SIZE, DIM_COLOR),
        Node {
            position_type: PositionType::Absolute,
            top: px(HUD_MARGIN),
            left: px(HUD_MARGIN),
            ..default()
        },
    ));
    commands.spawn((
        DespawnOnExit(PHASE),
        HudText::Totals,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(SIDE_FONT_SIZE),
            ..default()
        },
        TextColor(DIM_COLOR),
        TextLayout::justify(Justify::Right),
        Node {
            position_type: PositionType::Absolute,
            top: px(HUD_MARGIN),
            right: px(HUD_MARGIN),
            ..default()
        },
    ));
    commands.spawn((
        DespawnOnExit(PHASE),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            top: percent(8),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(10),
            ..default()
        },
        children![
            (
                MimicTitle,
                pretty_text_node(),
                PrettyText::new("", TITLE_FONT_SIZE, TEXT_COLOR, TextEffect::None),
            ),
            (HudText::Subtitle, text("", SUBTITLE_FONT_SIZE, DIM_COLOR)),
            panel_node,
            meter(MeterPart::LevelBar, MeterPart::LevelFill, LEVEL_COLOR),
            meter(MeterPart::TimeBar, MeterPart::TimeFill, TIME_COLOR),
            (HudText::Problem, text("", DETAIL_FONT_SIZE, WARNING_COLOR)),
        ],
    ));
    // Scores down the left, under the round number, leaving the middle to the picture.
    commands.spawn((
        DespawnOnExit(PHASE),
        ScoreList,
        Node {
            position_type: PositionType::Absolute,
            top: px(HUD_MARGIN + 40.0),
            left: px(HUD_MARGIN),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexStart,
            row_gap: px(6),
            ..default()
        },
    ));
}

/// Notice each new stage, and play what it starts with: the clip, a countdown beep, the "go"
/// sound, or an attempt.
fn follow_stage(
    time: Res<Time>,
    round: Option<Single<&MimicRound>>,
    sounds: Res<MimicSounds>,
    heard: Res<HeardAttempts>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut view: ResMut<StageView>,
    mut commands: Commands,
) {
    let Some(round) = round else {
        return;
    };
    if round.step != view.step {
        view.step = round.step;
        view.elapsed = 0.0;
        view.beeps = 0;
        view.revealed = false;
        view.clip_played = false;
        match round.stage {
            MimicStage::Record => play_sound(&mut commands, &sounds.go, COUNTDOWN_VOLUME),
            MimicStage::Attempt(index) => {
                if let Some(attempt) = round.scores.get(index) {
                    play_attempt(&mut commands, &mut audio, &heard, round.round, attempt);
                }
            }
            MimicStage::Listen(_)
            | MimicStage::Original
            | MimicStage::Ready
            | MimicStage::Collect
            | MimicStage::Summary => {}
        }
    } else {
        view.elapsed += time.delta_secs();
    }
    // The clip, once the quiet lead-in is over.
    if matches!(round.stage, MimicStage::Listen(_) | MimicStage::Original)
        && !view.clip_played
        && view.elapsed >= round.lead_in
    {
        view.clip_played = true;
        if let Some(clip) = sounds.clips.get(round.clip) {
            play_sound(&mut commands, clip, CLIP_VOLUME);
        }
    }
    if round.stage == MimicStage::Ready {
        // A beep for each second left: 3, 2, 1.
        let left = (round.step_secs - view.elapsed).ceil().max(0.0) as u32;
        let total = round.step_secs.ceil() as u32;
        while view.beeps < total.saturating_sub(left).saturating_add(1).min(total) {
            view.beeps += 1;
            play_sound(&mut commands, &sounds.countdown, COUNTDOWN_VOLUME);
        }
    }
    if let MimicStage::Attempt(index) = round.stage
        && !view.revealed
        && let Some(attempt) = round.scores.get(index)
        && view.elapsed >= attempt.secs.min(round.step_secs)
    {
        view.revealed = true;
    }
}

fn play_attempt(
    commands: &mut Commands,
    audio: &mut Assets<AudioSource>,
    heard: &HeardAttempts,
    round: u32,
    attempt: &AttemptScore,
) {
    match heard.get(round, attempt.player) {
        Some(voice) => {
            // Turned into the output device's rate here, through a proper filter, rather than
            // by the audio engine, which only draws straight lines between samples.
            let wav = voice.decode().resampled(PLAYBACK_RATE).to_wav();
            let handle = audio.add(AudioSource {
                bytes: Arc::from(wav),
            });
            play_sound(commands, &handle, ATTEMPT_VOLUME);
        }
        None if attempt.note.is_empty() => {
            warn!(
                "Can't play {}'s Mimic attempt: it hasn't arrived from the host",
                attempt.name
            );
        }
        None => {}
    }
}

/// Player-facing score line revealed after a Mimic attempt, with cheeky quips on extremes.
pub fn mimic_score_line(score: u32, note: &str) -> String {
    if !note.is_empty() {
        return format!("0 points ({note})");
    }
    match score {
        0..=15 => format!("{score} points — Mic muted?"),
        16..=35 => format!("{score} points — Bold interpretation"),
        85..=100 => format!("{score} points — Uncanny!"),
        _ => format!("{score} points"),
    }
}

/// What the title and the line under it say.
pub fn headline(
    round: &MimicRound,
    present: &[PeerId],
    elapsed: f32,
    playing: bool,
    revealed: bool,
) -> (String, String) {
    let clip = round.clip().map_or("?", |clip| clip.name);
    let left = (round.step_secs - elapsed).max(0.0);
    match round.stage {
        MimicStage::Listen(0) => ("Listen!".into(), clip.into()),
        MimicStage::Listen(_) => ("Once more...".into(), clip.into()),
        MimicStage::Ready if playing => (
            "Get ready to mimic it!".into(),
            format!("{}", left.ceil().max(1.0)),
        ),
        MimicStage::Ready => ("Get ready...".into(), clip.into()),
        MimicStage::Record if playing => (
            "Mimic it now!".into(),
            format!("{clip}: {:.0} s left", left.ceil()),
        ),
        MimicStage::Record => ("Everyone's mimicking...".into(), clip.into()),
        MimicStage::Collect => {
            let waiting: Vec<&str> = round
                .totals
                .iter()
                .filter(|total| {
                    present.contains(&total.player) && !round.submitted.contains(&total.player)
                })
                .map(|total| total.name.as_str())
                .collect();
            let line = if waiting.is_empty() {
                String::new()
            } else {
                format!("Waiting for {}", waiting.join(", "))
            };
            ("Listening to everyone...".into(), line)
        }
        MimicStage::Original => ("The original".into(), clip.into()),
        MimicStage::Attempt(index) => match round.scores.get(index) {
            Some(attempt) => {
                let line = if !revealed {
                    "...".into()
                } else {
                    mimic_score_line(attempt.similarity.score, &attempt.note)
                };
                (format!("{}'s attempt", attempt.name), line)
            }
            None => (String::new(), String::new()),
        },
        MimicStage::Summary if round.round >= round.total_rounds => {
            ("Final round over".into(), clip.into())
        }
        MimicStage::Summary => (format!("Round {} over", round.round), clip.into()),
    }
}

fn set_text(text: &mut Text, content: String) {
    if text.0 != content {
        text.0 = content;
    }
}

#[allow(clippy::too_many_arguments)]
fn update_hud(
    round: Option<Single<&MimicRound>>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    local: Query<&LocalId, (With<Client>, With<Connected>)>,
    voice: Option<Res<VoiceInput>>,
    view: Res<StageView>,
    mut title_pretty: Single<&mut PrettyText, With<MimicTitle>>,
    mut texts: Query<(&mut Text, &HudText)>,
) {
    let Some(round) = round else {
        return;
    };
    let playing = local_peer_id(&local).is_some_and(|me| participants.contains(me));
    let present: Vec<PeerId> = players.iter().map(|player| player.id).collect();
    let (title, subtitle) = headline(&round, &present, view.elapsed, playing, view.revealed);
    let (title_color, title_effect) = match round.stage {
        MimicStage::Record if playing => (Color::srgb(1.0, 0.88, 0.30), TextEffect::pop_wave()),
        MimicStage::Ready if playing => (Color::srgb(0.62, 0.90, 1.0), TextEffect::award()),
        _ => (TEXT_COLOR, TextEffect::None),
    };
    if title_pretty.content != title
        || title_pretty.color != title_color
        || title_pretty.effect != title_effect
    {
        title_pretty.content = title;
        title_pretty.color = title_color;
        title_pretty.effect = title_effect;
    }
    let mut totals: Vec<_> = round.totals.iter().collect();
    totals.sort_by_key(|total| std::cmp::Reverse(total.points));
    let lines: Vec<String> = totals
        .iter()
        .map(|total| format!("{}  {}", total.name, total.points))
        .collect();
    let problem = match voice.as_deref() {
        _ if !playing => String::new(),
        Some(voice) => voice
            .0
            .problem()
            .map_or_else(String::new, |problem| format!("No microphone: {problem}")),
        None => "No microphone".into(),
    };
    for (mut text, which) in &mut texts {
        let content = match which {
            HudText::Round => format!("Round {} / {}", round.round, round.total_rounds),
            HudText::Subtitle => subtitle.clone(),
            HudText::Problem => problem.clone(),
            HudText::Totals => format!("Points\n{}", lines.join("\n")),
        };
        set_text(&mut text, content);
    }
}

fn show(node: &mut Node, visible: bool) {
    let display = if visible {
        Display::Flex
    } else {
        Display::None
    };
    if node.display != display {
        node.display = display;
    }
}

fn update_meters(
    round: Option<Single<&MimicRound>>,
    participants: Single<&Participants>,
    local: Query<&LocalId, (With<Client>, With<Connected>)>,
    voice: Option<Res<VoiceInput>>,
    view: Res<StageView>,
    mut nodes: Query<(&mut Node, &MeterPart)>,
) {
    let Some(round) = round else {
        return;
    };
    let playing = local_peer_id(&local).is_some_and(|me| participants.contains(me));
    let has_mic = voice
        .as_deref()
        .is_some_and(|voice| voice.0.problem().is_none());
    let level_shown =
        playing && has_mic && matches!(round.stage, MimicStage::Ready | MimicStage::Record);
    let time_shown = playing && round.stage == MimicStage::Record;
    let level = voice.map_or(0.0, |voice| voice.0.level());
    let level = (level * LEVEL_BOOST).sqrt().clamp(0.0, 1.0);
    let used = if round.step_secs > 0.0 {
        (view.elapsed / round.step_secs).clamp(0.0, 1.0)
    } else {
        0.0
    };
    for (mut node, part) in &mut nodes {
        match part {
            MeterPart::LevelBar => show(&mut node, level_shown),
            MeterPart::TimeBar => show(&mut node, time_shown),
            MeterPart::LevelFill if level_shown => node.width = percent(level * 100.0),
            MeterPart::TimeFill if time_shown => node.width = percent(used * 100.0),
            MeterPart::LevelFill | MeterPart::TimeFill => {}
        }
    }
}

/// How many scores show: the attempts already played, plus the current one once revealed, or
/// all of them after the playback.
fn scores_shown(round: &MimicRound, revealed: bool) -> usize {
    match round.stage {
        MimicStage::Attempt(index) => index + usize::from(revealed),
        MimicStage::Summary => round.scores.len(),
        _ => 0,
    }
}

fn update_scores(
    round: Option<Single<&MimicRound>>,
    list: Single<Entity, With<ScoreList>>,
    mut view: ResMut<StageView>,
    mut commands: Commands,
) {
    let Some(round) = round else {
        return;
    };
    let count = scores_shown(&round, view.revealed);
    let key = (round.round, count);
    if view.shown == Some(key) {
        return;
    }
    view.shown = Some(key);
    commands.entity(*list).despawn_children();
    // Best first, like a leaderboard.
    let mut shown: Vec<&AttemptScore> = round.scores.iter().take(count).collect();
    shown.sort_by_key(|attempt| std::cmp::Reverse(attempt.similarity.score));
    commands.entity(*list).with_children(|list| {
        for attempt in shown {
            let s = attempt.similarity;
            let detail = if attempt.note.is_empty() {
                format!(
                    "pitch {} · rhythm {} · tone {} · length {}",
                    s.pitch, s.rhythm, s.tone, s.length
                )
            } else {
                attempt.note.clone()
            };
            list.spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                ..default()
            })
            .with_children(|row| {
                row.spawn(text(
                    &format!("{}  {}", attempt.name, s.score),
                    ROW_FONT_SIZE,
                    player_color(attempt.color),
                ));
                row.spawn(text(&detail, DETAIL_FONT_SIZE, DIM_COLOR));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{headline, scores_shown};
    use crate::analysis::Similarity;
    use crate::round::{AttemptScore, MimicRound, MimicStage, MimicTotal};

    fn round(stage: MimicStage) -> MimicRound {
        MimicRound {
            round: 1,
            total_rounds: 3,
            clip: 0,
            clip_secs: 2.0,
            plays: 2,
            lead_in: 0.5,
            stage,
            step: 1,
            step_secs: 3.0,
            record_secs: 3.5,
            submitted: vec![PeerId::Netcode(1)],
            scores: vec![AttemptScore {
                player: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
                similarity: Similarity {
                    score: 64,
                    ..Similarity::default()
                },
                note: String::new(),
                secs: 2.0,
            }],
            totals: ["Ada", "Bo"]
                .iter()
                .enumerate()
                .map(|(i, name)| MimicTotal {
                    player: PeerId::Netcode(i as u64 + 1),
                    name: (*name).into(),
                    color: i as u8,
                    points: 0,
                })
                .collect(),
        }
    }

    #[test]
    fn the_headline_follows_the_round() {
        let present = [PeerId::Netcode(1), PeerId::Netcode(2)];
        assert_eq!(
            headline(&round(MimicStage::Listen(0)), &present, 0.0, true, false),
            ("Listen!".into(), "Police siren".into())
        );
        assert_eq!(
            headline(&round(MimicStage::Ready), &present, 0.5, true, false).1,
            "3"
        );
        assert_eq!(
            headline(&round(MimicStage::Collect), &present, 0.0, true, false).1,
            "Waiting for Bo"
        );
        // If Bo disconnected, Collect doesn't claim to be waiting for them.
        assert_eq!(
            headline(
                &round(MimicStage::Collect),
                &[PeerId::Netcode(1)],
                0.0,
                true,
                false
            )
            .1,
            ""
        );
        let attempt = round(MimicStage::Attempt(0));
        assert_eq!(
            headline(&attempt, &present, 0.5, true, false),
            ("Bo's attempt".into(), "...".into())
        );
        assert_eq!(headline(&attempt, &present, 2.5, true, true).1, "64 points");
    }

    #[test]
    fn scores_show_as_they_are_revealed() {
        assert_eq!(scores_shown(&round(MimicStage::Original), false), 0);
        assert_eq!(scores_shown(&round(MimicStage::Attempt(0)), false), 0);
        assert_eq!(scores_shown(&round(MimicStage::Attempt(0)), true), 1);
        assert_eq!(scores_shown(&round(MimicStage::Summary), false), 1);
    }

    #[test]
    fn mimic_score_line_adds_cheeky_copy_for_extremes_and_preserves_notes() {
        use super::mimic_score_line;

        assert_eq!(mimic_score_line(0, ""), "0 points — Mic muted?");
        assert_eq!(mimic_score_line(12, ""), "12 points — Mic muted?");
        assert_eq!(mimic_score_line(25, ""), "25 points — Bold interpretation");
        assert_eq!(mimic_score_line(64, ""), "64 points");
        assert_eq!(mimic_score_line(92, ""), "92 points — Uncanny!");
        assert_eq!(mimic_score_line(0, "no mic"), "0 points (no mic)");
    }
}
