//! Multi-round lifecycle and classic Curve Fever scoring: every time a player crashes, every
//! player still alive earns +1 point. Rounds play until at most one curve survives, pause briefly
//! to announce the round winner, clear the arena, and launch fresh spawns.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    CurveArena, MAX_PLAYERS, ROUND_COUNTDOWN, ROUND_PAUSE, play_until_all_crash, speed_scale,
};
use super::curve::{
    CurveAlive, CurveEffects, CurveHead, CurveState, CurveStep, curve_seed, spawn_curve_for,
    spawn_pose,
};
use super::powerups::{Powerup, PowerupMode, PowerupSpawner};
use super::trails::{CurveOutbox, LocalTrailStore, TrailMap};
use super::{CurveFeverSystems, PHASE, ROUND_END_SETTING, ROUNDS_SETTING, SPEED_SETTING};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};

/// Host only: timing and setting overrides for the next Curve Fever match. Defaults match
/// production gameplay; tests shorten them so rounds finish quickly.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurveFeverRules {
    pub countdown: Duration,
    /// Pause between rounds to show the round winner before clearing and respawning.
    pub round_pause: Duration,
    /// When set, overrides the host's `Rounds` lobby setting.
    pub rounds_override: Option<u32>,
    /// When set, overrides the host's `Power-ups` lobby setting.
    pub powerup_mode_override: Option<PowerupMode>,
    /// When set, overrides the initial delay before the first power-up spawns.
    pub powerup_first_delay_override: Option<Duration>,
    /// When set, overrides the interval between subsequent power-up spawns.
    pub powerup_interval_override: Option<Duration>,
}

impl Default for CurveFeverRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            round_pause: ROUND_PAUSE,
            rounds_override: None,
            powerup_mode_override: None,
            powerup_first_delay_override: None,
            powerup_interval_override: None,
        }
    }
}

/// Replicated score entry for one participant, shown on the top scoreboard strip.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CurveScore {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub points: u32,
    pub rounds_won: u32,
}

/// Replicated scoreboard and match status for Curve Fever.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CurveFeverBoard {
    /// Current round number (`1..=total_rounds`).
    pub round: u32,
    /// Total rounds to play in this Curve Fever match.
    pub total_rounds: u32,
    /// Speed multiplier chosen by the host so every peer predicts identically.
    pub speed_scale: f32,
    /// Starting player count (`2..=MAX_PLAYERS`) used to scale the arena consistently on every
    /// peer.
    pub player_count: u8,
    /// Current cumulative scores for every participant.
    pub scores: Vec<CurveScore>,
    /// Brief announcement shown between rounds (e.g. `"Ada wins Round 1!"`).
    pub round_note: Option<String>,
}

impl CurveFeverBoard {
    /// Arena bounds scaled to this match's starting player count.
    pub fn arena(&self) -> CurveArena {
        CurveArena::for_players(self.player_count as usize)
    }
}

impl Default for CurveFeverBoard {
    fn default() -> Self {
        Self {
            round: 1,
            total_rounds: 1,
            speed_scale: 1.0,
            player_count: 2,
            scores: Vec::new(),
            round_note: None,
        }
    }
}

/// Host only: tracks crashes in the current round and cumulative points across rounds.
#[derive(Resource, Debug, Default)]
pub struct CurveFeverDirector {
    crashed_this_round: Vec<(CurveHead, Tick)>,
    crashed_this_tick: Vec<CurveHead>,
    scores: Vec<CurveScore>,
    pause_remaining: Option<f32>,
    rounds_finished: u32,
    play_until_all_crash: bool,
    over: bool,
}

impl CurveFeverDirector {
    /// Record a crash that occurred on `tick` so living survivors earn points this tick.
    pub fn record_crash(&mut self, head: CurveHead, tick: Tick) {
        self.crashed_this_round.push((head.clone(), tick));
        self.crashed_this_tick.push(head);
    }

    fn ensure_entry(&mut self, head: &CurveHead) -> &mut CurveScore {
        if let Some(pos) = self.scores.iter().position(|s| s.player == head.owner) {
            return &mut self.scores[pos];
        }
        self.scores.push(CurveScore {
            player: head.owner,
            name: head.name.clone(),
            color: head.color,
            points: 0,
            rounds_won: 0,
        });
        self.scores.last_mut().expect("just pushed")
    }

    /// Award `+1` point to every living survivor for each crash that happened on this tick.
    fn award_crash_points(&mut self, survivors: &[CurveHead]) -> bool {
        let crashes = self.crashed_this_tick.len() as u32;
        if crashes == 0 {
            return false;
        }
        self.crashed_this_tick.clear();
        for survivor in survivors {
            self.ensure_entry(survivor).points += crashes;
        }
        true
    }

    fn record_round_win(&mut self, winner: Option<&CurveHead>) {
        if let Some(winner) = winner {
            self.ensure_entry(winner).rounds_won += 1;
        }
    }
}

/// Registers [`CurveFeverBoard`] replication and runs the host's multi-round lifecycle.
pub struct CurveRoundPlugin;

impl Plugin for CurveRoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<CurveFeverBoard>().replicate();
        app.init_resource::<CurveFeverRules>();
        app.add_systems(OnEnter(PHASE), start_match.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<CurveFeverDirector>();
        });
        app.add_systems(
            FixedUpdate,
            end_or_advance_round
                .in_set(CurveFeverSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<CurveFeverDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

fn start_match(
    rules: Res<CurveFeverRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    let total_rounds = rules
        .rounds_override
        .unwrap_or_else(|| settings.get(ROUNDS_SETTING))
        .max(1);
    let speed = speed_scale(settings.get(SPEED_SETTING));
    let all_crash = play_until_all_crash(settings.get(ROUND_END_SETTING));
    let scores: Vec<CurveScore> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|player| player.id == *id))
        .map(|player| CurveScore {
            player: player.id,
            name: player.name.clone(),
            color: player.color,
            points: 0,
            rounds_won: 0,
        })
        .collect();
    let director = CurveFeverDirector {
        scores: scores.clone(),
        play_until_all_crash: all_crash,
        ..CurveFeverDirector::default()
    };
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Curve Fever ({total_rounds} round{}, speed {speed:.2}x{}) starts in {} s, on tick {}",
        if total_rounds == 1 { "" } else { "s" },
        if all_crash { ", all crash" } else { "" },
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    let player_count = scores.len().clamp(2, MAX_PLAYERS) as u8;
    commands.spawn((
        start,
        CurveFeverBoard {
            round: 1,
            total_rounds,
            speed_scale: speed,
            player_count,
            scores,
            round_note: None,
        },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(director);
}

#[derive(SystemParam)]
struct RoundTiming<'w> {
    time: Res<'w, Time>,
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    rules: Res<'w, CurveFeverRules>,
}

type MutableCurve<'w> = (
    &'w CurveHead,
    &'w mut CurveState,
    &'w mut CurveAlive,
    &'w mut CurveEffects,
    &'w mut CurveStep,
);

#[allow(clippy::too_many_arguments)]
fn end_or_advance_round(
    timing: RoundTiming,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut round: Single<(&mut StartTick, &mut CurveFeverBoard)>,
    mut curves: Query<MutableCurve>,
    pickups: Query<Entity, With<Powerup>>,
    mut spawner: Option<ResMut<PowerupSpawner>>,
    mut trail_map: ResMut<TrailMap>,
    mut local_trails: ResMut<LocalTrailStore>,
    mut outbox: ResMut<CurveOutbox>,
    mut director: ResMut<CurveFeverDirector>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }

    let active_players: Vec<(&Player, &ControlledBy)> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();

    if let Some(left) = director.pause_remaining.as_mut() {
        *left -= timing.time.delta_secs();
        if *left > 0.0 {
            return;
        }
        director.pause_remaining = None;
        if active_players.len() < 2 {
            finish_match(&mut director, &mut commands);
            return;
        }
        let host_id = local_peer_id(&host);
        let (ref mut start_tick, ref mut board) = *round;
        begin_next_round(
            &timing,
            &active_players,
            host_id,
            (start_tick, board),
            &mut curves,
            &pickups,
            spawner.as_deref_mut(),
            &mut trail_map,
            &mut local_trails,
            &mut outbox,
            &mut director,
            &mut commands,
        );
        return;
    }

    let survivors: Vec<CurveHead> = curves
        .iter()
        .filter(|(_, _, alive, _, _)| alive.0)
        .map(|(head, _, _, _, _)| head.clone())
        .collect();

    if director.award_crash_points(&survivors) {
        round.1.scores.clone_from(&director.scores);
    }

    let round_still_running = if director.play_until_all_crash {
        !survivors.is_empty()
            && (active_players.len() >= 2 || !director.crashed_this_round.is_empty())
    } else {
        survivors.len() >= 2
    };
    if round_still_running {
        return;
    }

    // If nobody crashed this round, players must have disconnected.
    if director.crashed_this_round.is_empty() {
        if director.rounds_finished == 0 {
            director.over = true;
            match survivors.first() {
                Some(head) => info!(
                    "Abandoning Curve Fever: every other player left, leaving {} ({:?}) alone",
                    head.name, head.owner
                ),
                None => info!("Abandoning Curve Fever: every player has left"),
            }
            commands.trigger(MinigameEnded::Abandoned);
            return;
        }
        finish_match(&mut director, &mut commands);
        return;
    }

    let winner = round_winner(&survivors, &director.crashed_this_round).cloned();
    director.record_round_win(winner.as_ref());
    director.rounds_finished += 1;
    round.1.scores.clone_from(&director.scores);
    // Curves stand still while it's up, after the last round too.
    round.1.round_note = Some(round_winner_note(round.1.round, winner.as_ref()));

    if round.1.total_rounds == 1 {
        director.over = true;
        let placements = single_round_placements(&survivors, &director.crashed_this_round);
        let summary = single_round_summary(winner.as_ref());
        info!("Curve Fever over ({summary})");
        commands.trigger(MinigameEnded::Won(MinigameResult {
            placements,
            summary,
        }));
        return;
    }

    if round.1.round >= round.1.total_rounds || active_players.len() < 2 {
        finish_match(&mut director, &mut commands);
        return;
    }

    director.pause_remaining = Some(timing.rules.round_pause.as_secs_f32());
}

fn finish_match(director: &mut CurveFeverDirector, commands: &mut Commands) {
    director.over = true;
    let placements = match_placements(&director.scores);
    let summary = format!(
        "{} round{}",
        director.rounds_finished,
        if director.rounds_finished == 1 {
            ""
        } else {
            "s"
        }
    );
    info!("Curve Fever match over ({summary})");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

#[allow(clippy::too_many_arguments)]
fn begin_next_round(
    timing: &RoundTiming,
    active_players: &[(&Player, &ControlledBy)],
    host_id: Option<PeerId>,
    (start_tick, board): (&mut StartTick, &mut CurveFeverBoard),
    curves: &mut Query<MutableCurve>,
    pickups: &Query<Entity, With<Powerup>>,
    spawner: Option<&mut PowerupSpawner>,
    trail_map: &mut TrailMap,
    local_trails: &mut LocalTrailStore,
    outbox: &mut CurveOutbox,
    director: &mut CurveFeverDirector,
    commands: &mut Commands,
) {
    director.crashed_this_round.clear();
    director.crashed_this_tick.clear();
    board.round += 1;
    board.round_note = None;

    for entity in pickups {
        commands.entity(entity).despawn();
    }
    if let Some(spawner) = spawner {
        let first_delay = timing
            .rules
            .powerup_first_delay_override
            .or_else(|| spawner.mode.first_delay())
            .unwrap_or(Duration::from_secs(60));
        spawner.reset_for_round(first_delay);
    }

    trail_map.clear();
    local_trails.clear(board.round);
    outbox.clear_trails(board.round);

    let countdown = timing.rules.countdown.min(ROUND_COUNTDOWN);
    *start_tick = StartTick::after(timing.timeline.tick(), countdown, timing.fixed.timestep());

    let total = active_players.len();
    let round_num = board.round;
    let arena = board.arena();

    for (slot, &(player, link)) in active_players.iter().enumerate() {
        let (position, heading) = spawn_pose(slot, total, round_num, arena);
        let seed = curve_seed(slot, round_num);
        if let Some((_, mut state, mut alive, mut effects, mut step)) = curves
            .iter_mut()
            .find(|(head, _, _, _, _)| head.owner == player.id)
        {
            *state = CurveState::spawned(position, heading, seed);
            alive.0 = true;
            effects.clear();
            *step = CurveStep {
                prev_position: position,
                wrapped: false,
                stepped: false,
            };
        } else {
            spawn_curve_for(commands, player, link, host_id, position, heading, seed);
        }
    }

    info!(
        "Curve Fever round {} / {} starts on tick {}",
        board.round, board.total_rounds, start_tick.0.0
    );
}

/// Winner of a finished round: the sole survivor, or (in `All crash` mode) the sole curve that
/// crashed last. Returns `None` on a simultaneous final crash.
pub fn round_winner<'a>(
    survivors: &'a [CurveHead],
    crashed: &'a [(CurveHead, Tick)],
) -> Option<&'a CurveHead> {
    match survivors {
        [winner] => Some(winner),
        [] => {
            let max_tick = crashed.iter().map(|(_, tick)| *tick).max()?;
            let mut last = crashed.iter().filter(|(_, tick)| *tick == max_tick);
            let (first, _) = last.next()?;
            last.next().is_none().then_some(first)
        }
        _ => None,
    }
}

/// Banner shown between rounds announcing who took `round`.
pub fn round_winner_note(round: u32, winner: Option<&CurveHead>) -> String {
    match winner {
        Some(winner) => format!("{} wins Round {round}!", winner.name),
        None => format!("Round {round}: Double crash!"),
    }
}

/// Placements for a single-round Curve Fever game: the last curve alive takes 1st, followed by
/// crashed curves in reverse order of crash tick (same-tick crashes share a place).
pub fn single_round_placements(
    survivors: &[CurveHead],
    crashed: &[(CurveHead, Tick)],
) -> Vec<Placement> {
    let mut placements = Vec::with_capacity(survivors.len() + crashed.len());
    for head in survivors {
        placements.push(Placement {
            player: head.owner,
            name: head.name.clone(),
            color: head.color,
            place: 1,
            note: "last curve standing".into(),
        });
    }

    let sole_crashed_winner = survivors
        .is_empty()
        .then(|| round_winner(survivors, crashed))
        .flatten()
        .map(|winner| winner.owner);

    let mut ordered: Vec<&(CurveHead, Tick)> = crashed.iter().collect();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut place = placements.len() as u32 + 1;
    let mut last_tick: Option<Tick> = None;
    for (index, (head, tick)) in ordered.iter().enumerate() {
        if last_tick != Some(*tick) {
            place = (survivors.len() + index) as u32 + 1;
            last_tick = Some(*tick);
        }
        let note = if sole_crashed_winner == Some(head.owner) {
            "last curve standing"
        } else {
            "crashed"
        };
        placements.push(Placement {
            player: head.owner,
            name: head.name.clone(),
            color: head.color,
            place,
            note: note.into(),
        });
    }
    placements
}

/// Placements for a multi-round Curve Fever match: ranked by total survival points, breaking ties
/// by round wins. Identical `(points, rounds_won)` share a place.
pub fn match_placements(scores: &[CurveScore]) -> Vec<Placement> {
    let mut ordered: Vec<&CurveScore> = scores.iter().collect();
    ordered.sort_by_key(|entry| std::cmp::Reverse((entry.points, entry.rounds_won)));

    let mut placements = Vec::with_capacity(ordered.len());
    let mut place = 1u32;
    let mut last_key: Option<(u32, u32)> = None;
    for (index, entry) in ordered.iter().enumerate() {
        let key = (entry.points, entry.rounds_won);
        if last_key != Some(key) {
            place = index as u32 + 1;
            last_key = Some(key);
        }
        let note = if entry.points == 1 {
            "1 point".into()
        } else {
            format!("{} points", entry.points)
        };
        placements.push(Placement {
            player: entry.player,
            name: entry.name.clone(),
            color: entry.color,
            place,
            note,
        });
    }
    placements
}

pub fn single_round_summary(winner: Option<&CurveHead>) -> String {
    if winner.is_some() {
        "Last curve standing".into()
    } else {
        "Double crash!".into()
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::{PeerId, Tick};

    use super::{
        CurveFeverDirector, CurveScore, match_placements, round_winner, round_winner_note,
        single_round_placements, single_round_summary,
    };
    use crate::curve::CurveHead;

    fn head(id: u64, name: &str) -> CurveHead {
        CurveHead {
            owner: PeerId::Netcode(id),
            name: name.into(),
            color: id as u8,
        }
    }

    #[test]
    fn each_crash_awards_one_point_to_every_living_survivor() {
        let a = head(1, "Ada");
        let b = head(2, "Bo");
        let c = head(3, "Cy");
        let mut director = CurveFeverDirector::default();

        // Cy crashes first: Ada and Bo both get +1.
        director.record_crash(c.clone(), Tick(10));
        assert!(director.award_crash_points(&[a.clone(), b.clone()]));
        // Bo crashes next: Ada gets +1 (now 2 pts), Bo stays at 1 pt.
        director.record_crash(b.clone(), Tick(20));
        assert!(director.award_crash_points(std::slice::from_ref(&a)));
        director.record_round_win(Some(&a));

        let pts = |id: PeerId| {
            director
                .scores
                .iter()
                .find(|s| s.player == id)
                .map_or(0, |s| s.points)
        };
        assert_eq!(pts(a.owner), 2);
        assert_eq!(pts(b.owner), 1);
        assert_eq!(pts(c.owner), 0);
    }

    #[test]
    fn single_round_and_multi_round_placements_rank_and_tie_cleanly() {
        let a = head(1, "Ada");
        let b = head(2, "Bo");
        let c = head(3, "Cy");

        let single =
            single_round_placements(std::slice::from_ref(&a), &[(b, Tick(15)), (c, Tick(15))]);
        assert_eq!(single[0].place, 1);
        assert_eq!(single[1].place, 2);
        assert_eq!(single[2].place, 2);
        assert_eq!(single_round_summary(Some(&a)), "Last curve standing");
        assert_eq!(single_round_summary(None), "Double crash!");
        assert_eq!(round_winner_note(1, Some(&a)), "Ada wins Round 1!");
        assert_eq!(round_winner_note(2, None), "Round 2: Double crash!");

        let scores = vec![
            CurveScore {
                player: PeerId::Netcode(1),
                name: "Ada".into(),
                color: 0,
                points: 5,
                rounds_won: 2,
            },
            CurveScore {
                player: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
                points: 3,
                rounds_won: 1,
            },
            CurveScore {
                player: PeerId::Netcode(3),
                name: "Cy".into(),
                color: 2,
                points: 3,
                rounds_won: 0,
            },
            CurveScore {
                player: PeerId::Netcode(4),
                name: "Di".into(),
                color: 3,
                points: 1,
                rounds_won: 0,
            },
        ];
        let placements = match_placements(&scores);
        assert_eq!(
            placements
                .iter()
                .map(|p| (p.name.as_str(), p.place, p.note.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("Ada", 1, "5 points"),
                ("Bo", 2, "3 points"),
                ("Cy", 3, "3 points"),
                ("Di", 4, "1 point"),
            ]
        );
    }

    #[test]
    fn all_crash_round_credits_sole_latest_crasher_and_ties_simultaneous_final_crash() {
        let a = head(1, "Ada");
        let b = head(2, "Bo");
        let c = head(3, "Cy");

        // Ada outlasts Bo and crashes later on tick 40 -> Ada still wins the round.
        let crashed = [(b.clone(), Tick(15)), (a.clone(), Tick(40))];
        let winner = round_winner(&[], &crashed);
        assert_eq!(winner.map(|h| h.owner), Some(a.owner));
        assert_eq!(round_winner_note(1, winner), "Ada wins Round 1!");
        assert_eq!(single_round_summary(winner), "Last curve standing");
        let placements = single_round_placements(&[], &crashed);
        assert_eq!(placements[0].place, 1);
        assert_eq!(placements[0].player, a.owner);
        assert_eq!(placements[0].note, "last curve standing");
        assert_eq!(placements[1].place, 2);
        assert_eq!(placements[1].player, b.owner);
        assert_eq!(placements[1].note, "crashed");

        let mut director = CurveFeverDirector::default();
        director.record_round_win(winner);
        assert_eq!(
            director
                .scores
                .iter()
                .find(|s| s.player == a.owner)
                .map(|s| s.rounds_won),
            Some(1)
        );

        // Two curves crash on the exact same final tick -> no sole winner (double crash).
        let tied = [(b, Tick(20)), (c, Tick(20))];
        assert_eq!(round_winner(&[], &tied), None);
        assert_eq!(round_winner_note(2, None), "Round 2: Double crash!");
        assert_eq!(single_round_summary(None), "Double crash!");
    }
}
