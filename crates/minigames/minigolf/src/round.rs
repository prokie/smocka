//! Multi-hole match progression for Adventure Minigolf: countdowns, per-hole timers, finish
//! grace countdown, cumulative par-relative scoring, and lowest-strokes placements.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::ball::{BallPhase, BallState, GolfBall};
use super::config::{
    FINISH_GRACE, HOLE_COUNTDOWN, HOLE_PAUSE, MAX_HOLES, MAX_STROKES_PER_HOLE, hole_time_limit,
};
use super::course::hole_layout;
use super::{COLLISIONS_SETTING, HOLES_SETTING, MinigolfSystems, PHASE, TIME_LIMIT_SETTING};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::players::Player;

/// Host-only timing and match overrides for Adventure Minigolf (used by tests to run quickly).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinigolfRules {
    pub countdown: Duration,
    pub hole_countdown: Duration,
    pub hole_pause: Duration,
    pub finish_grace: Duration,
    pub holes_override: Option<u8>,
    pub time_limit_override: Option<Duration>,
    pub bumps_override: Option<bool>,
}

impl Default for MinigolfRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            hole_countdown: HOLE_COUNTDOWN,
            hole_pause: HOLE_PAUSE,
            finish_grace: FINISH_GRACE,
            holes_override: None,
            time_limit_override: None,
            bumps_override: None,
        }
    }
}

/// Cumulative golf scorecard entry for one participant, replicated on [`GolfMatch`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlayerScore {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    /// Total strokes across completed holes (plus the current hole once finished).
    pub total_strokes: u32,
    /// Sum of par for holes scored so far.
    pub completed_par: u32,
    /// Strokes taken on the most recently finished hole.
    pub last_hole_strokes: Option<u8>,
}

impl PlayerScore {
    /// Score relative to par (`total_strokes - completed_par`), e.g. `-1` for 1 under par.
    pub fn par_delta(&self) -> i32 {
        self.total_strokes as i32 - self.completed_par as i32
    }
}

/// Replicated state of the running Adventure Minigolf match, spawned alongside [`StartTick`].
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GolfMatch {
    /// 0-based index into [`HOLES`](super::course::HOLES).
    pub hole_index: u8,
    /// Total holes in this match (`1..=9`).
    pub total_holes: u8,
    /// Whether ball-to-ball collisions are active.
    pub ball_bumps: bool,
    /// Tick when the current hole ends automatically.
    pub hole_deadline: Tick,
    /// Shorter grace deadline started when the first player finishes the hole.
    pub grace_deadline: Option<Tick>,
    /// Cumulative scorecard across all participants.
    pub scores: Vec<PlayerScore>,
    /// Banner shown during the brief between-hole pause.
    pub hole_note: Option<String>,
    /// True during the brief scorecard pause between holes.
    pub between_holes: bool,
}

impl GolfMatch {
    /// Active deadline for the current hole (grace deadline if set, otherwise full hole timer).
    pub fn effective_deadline(&self) -> Tick {
        self.grace_deadline.unwrap_or(self.hole_deadline)
    }
}

/// Host-only match director tracking per-hole completions and cumulative scores.
#[derive(Resource, Debug, Default)]
pub struct GolfDirector {
    recorded_this_hole: Vec<PeerId>,
    scores: Vec<PlayerScore>,
    pause_remaining: Option<f32>,
    holes_completed: u8,
    time_limit: Duration,
    over: bool,
}

impl GolfDirector {
    fn record_player_hole(&mut self, ball: &GolfBall, strokes: u8, par: u8) {
        if self.recorded_this_hole.contains(&ball.owner) {
            return;
        }
        self.recorded_this_hole.push(ball.owner);
        let entry = match self.scores.iter_mut().find(|s| s.player == ball.owner) {
            Some(entry) => entry,
            None => {
                self.scores.push(PlayerScore {
                    player: ball.owner,
                    name: ball.name.clone(),
                    color: ball.color,
                    total_strokes: 0,
                    completed_par: 0,
                    last_hole_strokes: None,
                });
                self.scores.last_mut().expect("just pushed")
            }
        };
        entry.total_strokes += u32::from(strokes);
        entry.completed_par += u32::from(par);
        entry.last_hole_strokes = Some(strokes);
    }
}

/// Registers [`GolfMatch`] replication and host match progression systems.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<GolfMatch>().replicate();
        app.init_resource::<MinigolfRules>();
        app.add_systems(OnEnter(PHASE), start_match.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<GolfDirector>();
        });
        app.add_systems(
            FixedUpdate,
            advance_match
                .in_set(MinigolfSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<GolfDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: initialize [`GolfMatch`], [`StartTick`], and [`GolfDirector`].
pub(super) fn start_match(
    rules: Res<MinigolfRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    let total_holes = rules
        .holes_override
        .unwrap_or_else(|| settings.get(HOLES_SETTING) as u8)
        .clamp(1, MAX_HOLES);
    let ball_bumps = rules
        .bumps_override
        .unwrap_or_else(|| settings.get(COLLISIONS_SETTING) != 0);
    let time_limit = rules
        .time_limit_override
        .unwrap_or_else(|| hole_time_limit(settings.get(TIME_LIMIT_SETTING)));

    let scores: Vec<PlayerScore> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|p| p.id == *id))
        .map(|p| PlayerScore {
            player: p.id,
            name: p.name.clone(),
            color: p.color,
            total_strokes: 0,
            completed_par: 0,
            last_hole_strokes: None,
        })
        .collect();

    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    let hole_deadline = start.0 + countdown_ticks(time_limit, fixed.timestep()) as i32;

    info!(
        "Starting Adventure Minigolf ({total_holes} hole{}, bumps={ball_bumps}, limit={}s)",
        if total_holes == 1 { "" } else { "s" },
        time_limit.as_secs()
    );

    commands.spawn((
        start,
        GolfMatch {
            hole_index: 0,
            total_holes,
            ball_bumps,
            hole_deadline,
            grace_deadline: None,
            scores: scores.clone(),
            hole_note: None,
            between_holes: false,
        },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(GolfDirector {
        recorded_this_hole: Vec::new(),
        scores,
        pause_remaining: None,
        holes_completed: 0,
        time_limit,
        over: false,
    });
}

#[allow(clippy::too_many_arguments)]
fn advance_match(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<MinigolfRules>,
    mut round: Single<(&mut StartTick, &mut GolfMatch)>,
    mut balls: Query<(&GolfBall, &mut BallState)>,
    mut director: ResMut<GolfDirector>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }

    let (ref mut start_tick, ref mut golf_match) = *round;
    let now = timeline.tick();

    // Handle between-hole scorecard pause.
    if let Some(left) = director.pause_remaining.as_mut() {
        *left -= time.delta_secs();
        if *left > 0.0 {
            return;
        }
        director.pause_remaining = None;
        if balls.iter().len() < 2 {
            finish_match(&mut director, &mut commands);
            return;
        }
        let next_index = golf_match.hole_index + 1;
        let next_hole = hole_layout(next_index);
        let countdown = rules.countdown.min(rules.hole_countdown);
        **start_tick = StartTick::after(now, countdown, fixed.timestep());
        golf_match.hole_index = next_index;
        golf_match.hole_deadline =
            start_tick.0 + countdown_ticks(director.time_limit, fixed.timestep()) as i32;
        golf_match.grace_deadline = None;
        golf_match.between_holes = false;
        golf_match.hole_note = None;
        director.recorded_this_hole.clear();

        for (_, mut state) in &mut balls {
            *state = BallState::at_tee(next_index, next_hole.tee, next_hole.tee_yaw);
        }
        info!(
            "Advancing to Hole {} / {} ({}, Par {})",
            next_hole.number, golf_match.total_holes, next_hole.name, next_hole.par
        );
        return;
    }

    // Check abandonment if everyone else disconnected.
    let active_count = balls.iter().len();
    if active_count < 2 {
        if director.holes_completed == 0 && director.recorded_this_hole.is_empty() {
            info!("Abandoning Adventure Minigolf: fewer than two players remain");
            director.over = true;
            commands.trigger(MinigameEnded::Abandoned);
            return;
        }
        finish_match(&mut director, &mut commands);
        return;
    }

    if !start_tick.has_started(now) {
        return;
    }

    let hole = hole_layout(golf_match.hole_index);

    // Record any newly finished players and start the finish grace timer on the first sink.
    let mut scores_dirty = false;
    for (ball, state) in &balls {
        if state.hole != golf_match.hole_index || !state.is_hole_finished() {
            continue;
        }
        if !director.recorded_this_hole.contains(&ball.owner) {
            let strokes = match state.phase {
                BallPhase::Sunk => state.strokes.max(1),
                BallPhase::StrokeLimit => MAX_STROKES_PER_HOLE,
                _ => state.strokes,
            };
            director.record_player_hole(ball, strokes, hole.par);
            scores_dirty = true;
            info!(
                "{} finished Hole {} in {} stroke{} ({})",
                ball.name,
                hole.number,
                strokes,
                if strokes == 1 { "" } else { "s" },
                stroke_callout(strokes, hole.par)
            );
            if golf_match.grace_deadline.is_none() {
                let grace = now + countdown_ticks(rules.finish_grace, fixed.timestep()) as i32;
                golf_match.grace_deadline = Some(if grace < golf_match.hole_deadline {
                    grace
                } else {
                    golf_match.hole_deadline
                });
            }
        }
    }

    let all_finished = balls
        .iter()
        .all(|(_, state)| state.hole == golf_match.hole_index && state.is_hole_finished());
    let timed_out = now >= golf_match.effective_deadline();

    if !all_finished && !timed_out {
        if scores_dirty {
            golf_match.scores.clone_from(&director.scores);
        }
        return;
    }

    // Award MAX_STROKES_PER_HOLE to anyone still unfinished on timeout.
    for (ball, mut state) in &mut balls {
        if !director.recorded_this_hole.contains(&ball.owner) {
            director.record_player_hole(ball, MAX_STROKES_PER_HOLE, hole.par);
            state.phase = BallPhase::StrokeLimit;
        }
    }
    director.holes_completed += 1;
    golf_match.scores.clone_from(&director.scores);

    if golf_match.hole_index + 1 >= golf_match.total_holes {
        finish_match(&mut director, &mut commands);
        return;
    }

    let next_hole = hole_layout(golf_match.hole_index + 1);
    golf_match.between_holes = true;
    golf_match.hole_note = Some(format!(
        "Hole {} complete! Next: {} (Par {})",
        hole.number, next_hole.name, next_hole.par
    ));
    director.pause_remaining = Some(rules.hole_pause.as_secs_f32());
}

fn finish_match(director: &mut GolfDirector, commands: &mut Commands) {
    director.over = true;
    let placements = golf_placements(&director.scores);
    let summary = golf_summary(&placements);
    info!("Adventure Minigolf over: {summary}");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// Format a par-relative delta: `"-2"`, `"E"`, `"+1"`.
pub fn format_par_delta(delta: i32) -> String {
    match delta.cmp(&0) {
        std::cmp::Ordering::Less => format!("{delta}"),
        std::cmp::Ordering::Equal => "E".into(),
        std::cmp::Ordering::Greater => format!("+{delta}"),
    }
}

/// Celebratory golf callout for sinking in `strokes` on a `par` hole.
pub fn stroke_callout(strokes: u8, par: u8) -> &'static str {
    if strokes == 1 {
        return "HOLE IN ONE!";
    }
    match i32::from(strokes) - i32::from(par) {
        ..=-3 => "ALBATROSS!",
        -2 => "EAGLE!",
        -1 => "BIRDIE!",
        0 => "PAR",
        1 => "BOGEY",
        2 => "DOUBLE BOGEY",
        _ => "OVER PAR",
    }
}

/// Rank players by lowest `total_strokes` first; ties share a place.
pub fn golf_placements(scores: &[PlayerScore]) -> Vec<Placement> {
    let mut ordered: Vec<&PlayerScore> = scores.iter().collect();
    ordered.sort_by_key(|s| (s.total_strokes, s.player));

    let mut placements = Vec::with_capacity(ordered.len());
    let mut place = 1u32;
    let mut last_strokes: Option<u32> = None;

    for (idx, score) in ordered.iter().enumerate() {
        if last_strokes != Some(score.total_strokes) {
            place = idx as u32 + 1;
            last_strokes = Some(score.total_strokes);
        }
        let delta = format_par_delta(score.par_delta());
        let note = format!(
            "{} stroke{} ({delta})",
            score.total_strokes,
            if score.total_strokes == 1 { "" } else { "s" }
        );
        placements.push(Placement {
            player: score.player,
            name: score.name.clone(),
            color: score.color,
            place,
            note,
        });
    }
    placements
}

fn golf_summary(placements: &[Placement]) -> String {
    let winners: Vec<&Placement> = placements.iter().filter(|p| p.place == 1).collect();
    match winners.as_slice() {
        [winner] => format!("{} wins — {}", winner.name, winner.note),
        [first, ..] => format!("Tie for 1st — {}", first.note),
        [] => "Match complete".into(),
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{PlayerScore, format_par_delta, golf_placements, golf_summary, stroke_callout};

    #[test]
    fn par_delta_and_stroke_callouts_match_golf_terms() {
        assert_eq!(format_par_delta(-2), "-2");
        assert_eq!(format_par_delta(0), "E");
        assert_eq!(format_par_delta(3), "+3");

        assert_eq!(stroke_callout(1, 3), "HOLE IN ONE!");
        assert_eq!(stroke_callout(2, 4), "EAGLE!");
        assert_eq!(stroke_callout(2, 3), "BIRDIE!");
        assert_eq!(stroke_callout(3, 3), "PAR");
        assert_eq!(stroke_callout(4, 3), "BOGEY");
        assert_eq!(stroke_callout(5, 3), "DOUBLE BOGEY");
    }

    #[test]
    fn golf_placements_rank_lowest_strokes_first_and_handle_ties() {
        let scores = vec![
            PlayerScore {
                player: PeerId::Netcode(1),
                name: "Ada".into(),
                color: 0,
                total_strokes: 8,
                completed_par: 8,
                last_hole_strokes: Some(3),
            },
            PlayerScore {
                player: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
                total_strokes: 7,
                completed_par: 8,
                last_hole_strokes: Some(2),
            },
            PlayerScore {
                player: PeerId::Netcode(3),
                name: "Cy".into(),
                color: 2,
                total_strokes: 8,
                completed_par: 8,
                last_hole_strokes: Some(3),
            },
        ];
        let placements = golf_placements(&scores);
        assert_eq!(placements[0].name, "Bo");
        assert_eq!(placements[0].place, 1);
        assert_eq!(placements[0].note, "7 strokes (-1)");
        assert_eq!(placements[1].place, 2);
        assert_eq!(placements[2].place, 2);
        assert_eq!(golf_summary(&placements), "Bo wins — 7 strokes (-1)");
    }
}
