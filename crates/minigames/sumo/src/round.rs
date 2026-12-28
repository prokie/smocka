//! Round lifecycle for Sumo: countdown, the shrinking circular *dohyō*, eliminating wrestlers
//! forced past the *tawara* edge, advancing across multiple rounds, and finishing with standings.

use std::collections::HashMap;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    INITIAL_RADIUS, MIN_RADIUS, ROUND_COUNTDOWN, ROUND_PAUSE, SHOVE_CREDIT, shrink_delay,
    shrink_duration,
};
use super::wrestler::{SumoWrestler, SumoWrestlerState, spawn_pose, spawn_wrestler_for};
use super::{PHASE, ROUNDS_SETTING, SHRINK_DELAY_SETTING, SHRINK_SPEED_SETTING, SumoSystems};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::party::PartyStats;
use smocka_shared::players::Player;
use smocka_shared::session::undecided;

/// Host only: timing overrides for the next Sumo game. Defaults match production gameplay; tests
/// shorten them so rounds finish quickly.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SumoRules {
    pub countdown: Duration,
    /// When set, overrides the host's `Shrink delay` lobby setting.
    pub shrink_delay_override: Option<Duration>,
    /// Pause between rounds to show the round winner before resetting.
    pub round_pause: Duration,
    /// When set, overrides the host's `Ring shrink` lobby setting.
    pub shrink_duration_override: Option<Duration>,
    /// When set, overrides the host's `Rounds` lobby setting.
    pub rounds_override: Option<u32>,
}

impl Default for SumoRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            shrink_delay_override: None,
            round_pause: ROUND_PAUSE,
            shrink_duration_override: None,
            rounds_override: None,
        }
    }
}

/// Replicated win count for one participant, shown on the multi-round HUD.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SumoScore {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub wins: u32,
}

/// The round *dohyō* and multi-round status, replicated from the host to every peer.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SumoPlatform {
    /// Current safe radius from `(0, 0)`, in world units. Wrestlers past this are ringed out.
    pub radius: f32,
    /// Whether the platform has begun shrinking this round.
    pub shrinking: bool,
    /// Seconds elapsed since this round started (after its countdown).
    pub elapsed: f32,
    /// Current round number (`1..=total_rounds`).
    pub round: u32,
    /// Total rounds to play in this Sumo match.
    pub total_rounds: u32,
    /// Current round-win tallies for every participant.
    pub scores: Vec<SumoScore>,
    /// Brief announcement shown after each round (e.g. `"Ada wins Round 1!"`).
    pub round_note: Option<String>,
}

impl Default for SumoPlatform {
    fn default() -> Self {
        Self {
            radius: INITIAL_RADIUS,
            shrinking: false,
            elapsed: 0.0,
            round: 1,
            total_rounds: 1,
            scores: Vec::new(),
            round_note: None,
        }
    }
}

impl SumoPlatform {
    /// Advance the platform by `dt` seconds given `delay` before shrinking starts and `duration`
    /// to reach [`MIN_RADIUS`].
    pub fn advance(&mut self, dt: f32, delay: Duration, duration: Duration) {
        self.elapsed += dt.max(0.0);
        let delay_secs = delay.as_secs_f32();
        if self.elapsed < delay_secs {
            return;
        }
        self.shrinking = true;
        let shrink_secs = duration.as_secs_f32();
        let t = if shrink_secs <= 0.0 {
            1.0
        } else {
            ((self.elapsed - delay_secs) / shrink_secs).clamp(0.0, 1.0)
        };
        self.radius = INITIAL_RADIUS + (MIN_RADIUS - INITIAL_RADIUS) * t;
    }

    /// Whether a wrestler centred at `position` has stepped out of the ring.
    pub fn is_outside(&self, position: Vec2) -> bool {
        position.length() > self.radius
    }
}

/// Host-only accumulated score for one participant across rounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundTally {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub wins: u32,
    /// Tie-breaker across multi-round matches: sum of how many rivals went out before this player
    /// in each round.
    pub survival_points: u32,
}

/// Host only: tracks eliminations in the current round and cumulative round wins across the match.
#[derive(Resource, Debug, Default)]
pub struct SumoDirector {
    eliminated: Vec<(SumoWrestler, Tick)>,
    /// Those who went out and don't have a seat beside the ring yet, and where they went out.
    waiting: Vec<(SumoWrestler, Vec2)>,
    /// Who shoved each wrestler last, and when.
    shoves: HashMap<PeerId, (PeerId, Tick)>,
    tallies: Vec<RoundTally>,
    pause_remaining: Option<f32>,
    rounds_finished: u32,
    over: bool,
}

impl SumoDirector {
    /// Record `wrestler` going out on `tick`, at `spot`.
    pub fn record_elimination(&mut self, wrestler: SumoWrestler, tick: Tick, spot: Vec2) {
        self.waiting.push((wrestler.clone(), spot));
        self.eliminated.push((wrestler, tick));
    }

    /// Whether a round is being played, rather than won.
    pub(super) fn is_round_on(&self) -> bool {
        !self.over && self.pause_remaining.is_none()
    }

    /// Whether nobody has gone out this round.
    pub(super) fn is_everyone_in(&self) -> bool {
        self.eliminated.is_empty()
    }

    /// Whether anyone who went out is waiting for a seat (see [`cushions`](super::cushions)).
    pub(super) fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Those waiting for a seat, and where they went out. They don't wait any longer.
    pub(super) fn take_waiting(&mut self) -> Vec<(SumoWrestler, Vec2)> {
        std::mem::take(&mut self.waiting)
    }

    /// Record `by` shoving `victim` on `tick`.
    pub fn record_shove(&mut self, by: PeerId, victim: PeerId, tick: Tick) {
        self.shoves.insert(victim, (by, tick));
    }

    /// Who gets the credit if `victim` goes out on `tick`: whoever shoved them last, if that was
    /// no more than [`SHOVE_CREDIT`] ago.
    pub fn shoved_out_by(&self, victim: PeerId, tick: Tick, timestep: Duration) -> Option<PeerId> {
        let &(by, shoved_at) = self.shoves.get(&victim)?;
        (tick - shoved_at <= countdown_ticks(SHOVE_CREDIT, timestep) as i32).then_some(by)
    }

    fn record_round(&mut self, survivors: &[SumoWrestler]) {
        let round_places = sumo_placements(survivors, &self.eliminated);
        let total = round_places.len() as u32;
        for placement in &round_places {
            let entry = match self
                .tallies
                .iter_mut()
                .find(|entry| entry.player == placement.player)
            {
                Some(entry) => entry,
                None => {
                    self.tallies.push(RoundTally {
                        player: placement.player,
                        name: placement.name.clone(),
                        color: placement.color,
                        wins: 0,
                        survival_points: 0,
                    });
                    self.tallies.last_mut().expect("just pushed")
                }
            };
            if placement.place == 1 {
                entry.wins += 1;
            }
            entry.survival_points += total.saturating_sub(placement.place);
        }
    }

    fn scores(&self) -> Vec<SumoScore> {
        self.tallies
            .iter()
            .map(|entry| SumoScore {
                player: entry.player,
                name: entry.name.clone(),
                color: entry.color,
                wins: entry.wins,
            })
            .collect()
    }
}

/// Registers [`SumoPlatform`] replication and runs the host's multi-round lifecycle.
pub struct SumoRoundPlugin;

impl Plugin for SumoRoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<SumoPlatform>().replicate();
        app.init_resource::<SumoRules>();
        app.add_systems(OnEnter(PHASE), start_match.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SumoDirector>();
        });
        app.add_systems(
            FixedUpdate,
            (
                (shrink_platform, eliminate_fallen_wrestlers)
                    .chain()
                    .run_if(undecided),
                end_or_advance_round,
            )
                .chain()
                .in_set(SumoSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<SumoDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

fn start_match(
    rules: Res<SumoRules>,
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
    let tallies: Vec<RoundTally> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|player| player.id == *id))
        .map(|player| RoundTally {
            player: player.id,
            name: player.name.clone(),
            color: player.color,
            wins: 0,
            survival_points: 0,
        })
        .collect();
    let director = SumoDirector {
        tallies,
        ..SumoDirector::default()
    };
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Sumo ({total_rounds} round{}) starts in {} s, on tick {}",
        if total_rounds == 1 { "" } else { "s" },
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        SumoPlatform {
            total_rounds,
            scores: director.scores(),
            ..SumoPlatform::default()
        },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(director);
}

fn shrink_platform(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    rules: Res<SumoRules>,
    settings: Res<MinigameSettings>,
    director: Res<SumoDirector>,
    mut round: Single<(&StartTick, &mut SumoPlatform)>,
) {
    if director.pause_remaining.is_some() || !round.0.has_started(timeline.tick()) {
        return;
    }
    let duration = rules
        .shrink_duration_override
        .unwrap_or_else(|| shrink_duration(settings.get(SHRINK_SPEED_SETTING)));
    let delay = rules
        .shrink_delay_override
        .unwrap_or_else(|| shrink_delay(settings.get(SHRINK_DELAY_SETTING)));
    let was_shrinking = round.1.shrinking;
    round.1.advance(time.delta_secs(), delay, duration);
    if !was_shrinking && round.1.shrinking {
        info!("Sumo ring is shrinking (round {})", round.1.round);
    }
}

fn eliminate_fallen_wrestlers(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    platform: Single<&SumoPlatform>,
    wrestlers: Query<(Entity, &SumoWrestler, &SumoWrestlerState)>,
    mut director: ResMut<SumoDirector>,
    mut stats: Option<ResMut<PartyStats>>,
    mut commands: Commands,
) {
    if director.pause_remaining.is_some() {
        return;
    }
    let tick = timeline.tick();
    for (entity, wrestler, state) in &wrestlers {
        if platform.is_outside(state.position) {
            let by = director.shoved_out_by(wrestler.owner, tick, fixed.timestep());
            info!(
                "{} ({:?}) was ringed out on tick {}, last shoved by {by:?}",
                wrestler.name, wrestler.owner, tick.0
            );
            if let (Some(stats), Some(by)) = (stats.as_deref_mut(), by) {
                stats.record_takedown(by, wrestler.owner);
            }
            director.record_elimination(wrestler.clone(), tick, state.position);
            commands.entity(entity).despawn();
        }
    }
}

type ActiveWrestler = (&'static SumoWrestler, &'static mut SumoWrestlerState);

#[derive(SystemParam)]
pub(super) struct RoundTiming<'w> {
    time: Res<'w, Time>,
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    rules: Res<'w, SumoRules>,
}

pub(super) fn end_or_advance_round(
    timing: RoundTiming,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
    mut round: Single<(&mut StartTick, &mut SumoPlatform)>,
    mut wrestlers: Query<ActiveWrestler>,
    mut director: ResMut<SumoDirector>,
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
            finish_multi_round(&mut director, &mut commands);
            return;
        }
        let (ref mut start_tick, ref mut platform) = *round;
        begin_next_round(
            &timing,
            &active_players,
            (start_tick, platform),
            &mut wrestlers,
            &mut director,
            &mut commands,
        );
        return;
    }

    let survivors: Vec<SumoWrestler> = wrestlers.iter().map(|(w, _)| w.clone()).collect();
    if survivors.len() >= 2 {
        return;
    }

    if director.eliminated.is_empty() {
        if director.rounds_finished == 0 {
            director.over = true;
            match survivors.first() {
                Some(wrestler) => info!(
                    "Abandoning Sumo: every other player left, leaving {} ({:?}) alone",
                    wrestler.name, wrestler.owner
                ),
                None => info!("Abandoning Sumo: every player has left"),
            }
            commands.trigger(MinigameEnded::Abandoned);
            return;
        }
        finish_multi_round(&mut director, &mut commands);
        return;
    }

    director.record_round(&survivors);
    director.rounds_finished += 1;
    round.1.scores = director.scores();
    round.1.round_note = Some(round_winner_note(round.1.round, &survivors));

    if round.1.total_rounds == 1 {
        director.over = true;
        let placements = sumo_placements(&survivors, &director.eliminated);
        let summary = sumo_summary(survivors.len());
        info!("Sumo over ({summary})");
        commands.trigger(MinigameEnded::Won(MinigameResult {
            placements,
            summary,
        }));
        return;
    }

    if round.1.round >= round.1.total_rounds || active_players.len() < 2 {
        finish_multi_round(&mut director, &mut commands);
        return;
    }

    director.pause_remaining = Some(timing.rules.round_pause.as_secs_f32());
}

fn finish_multi_round(director: &mut SumoDirector, commands: &mut Commands) {
    director.over = true;
    let placements = match_placements(&director.tallies);
    let summary = format!(
        "{} round{}",
        director.rounds_finished,
        if director.rounds_finished == 1 {
            ""
        } else {
            "s"
        }
    );
    info!("Sumo match over ({summary})");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

fn begin_next_round(
    timing: &RoundTiming,
    active_players: &[(&Player, &ControlledBy)],
    (start_tick, platform): (&mut StartTick, &mut SumoPlatform),
    wrestlers: &mut Query<ActiveWrestler>,
    director: &mut SumoDirector,
    commands: &mut Commands,
) {
    director.eliminated.clear();
    director.waiting.clear();
    director.shoves.clear();
    platform.round += 1;
    platform.radius = INITIAL_RADIUS;
    platform.shrinking = false;
    platform.elapsed = 0.0;
    platform.round_note = None;

    let countdown = timing.rules.countdown.min(ROUND_COUNTDOWN);
    *start_tick = StartTick::after(timing.timeline.tick(), countdown, timing.fixed.timestep());

    let predictors: Vec<PeerId> = active_players.iter().map(|(player, _)| player.id).collect();
    let total = active_players.len();
    let rotation = (platform.round as usize).saturating_sub(1);

    for (slot, &(player, link)) in active_players.iter().enumerate() {
        let (position, facing) = spawn_pose((slot + rotation) % total, total);
        if let Some((_, mut state)) = wrestlers
            .iter_mut()
            .find(|(wrestler, _)| wrestler.owner == player.id)
        {
            *state = SumoWrestlerState::standing(position, facing);
        } else {
            spawn_wrestler_for(commands, player, link, &predictors, position, facing);
        }
    }
    info!(
        "Sumo round {} / {} starts on tick {}",
        platform.round, platform.total_rounds, start_tick.0.0
    );
}

/// Banner shown between rounds announcing who took `round`.
pub fn round_winner_note(round: u32, survivors: &[SumoWrestler]) -> String {
    match survivors {
        [winner] => format!("{} wins Round {round}!", winner.name),
        _ => format!("Round {round}: Double ring-out!"),
    }
}

/// Placements for a single-round Sumo game: any survivor takes 1st, followed by eliminated
/// wrestlers in reverse order of elimination. Same-tick ring-outs share a place.
pub fn sumo_placements(
    survivors: &[SumoWrestler],
    eliminated: &[(SumoWrestler, Tick)],
) -> Vec<Placement> {
    let mut placements = Vec::with_capacity(survivors.len() + eliminated.len());
    for wrestler in survivors {
        placements.push(placement(wrestler, 1, "last wrestler in the ring"));
    }

    let mut ordered: Vec<&(SumoWrestler, Tick)> = eliminated.iter().collect();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut place = placements.len() as u32 + 1;
    let mut last_tick: Option<Tick> = None;
    for (index, (wrestler, tick)) in ordered.iter().enumerate() {
        if last_tick != Some(*tick) {
            place = (survivors.len() + index) as u32 + 1;
            last_tick = Some(*tick);
        }
        placements.push(placement(wrestler, place, "ring-out"));
    }
    placements
}

/// Placements for a multi-round Sumo match: ranked by round wins, breaking ties by survival
/// points across rounds. Identical `(wins, survival_points)` share a place.
pub fn match_placements(tallies: &[RoundTally]) -> Vec<Placement> {
    let mut ordered: Vec<&RoundTally> = tallies.iter().collect();
    ordered.sort_by_key(|entry| std::cmp::Reverse((entry.wins, entry.survival_points)));

    let mut placements = Vec::with_capacity(ordered.len());
    let mut place = 1u32;
    let mut last_key: Option<(u32, u32)> = None;
    for (index, entry) in ordered.iter().enumerate() {
        let key = (entry.wins, entry.survival_points);
        if last_key != Some(key) {
            place = index as u32 + 1;
            last_key = Some(key);
        }
        let note = if entry.wins == 1 {
            "1 win".into()
        } else {
            format!("{} wins", entry.wins)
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

fn placement(wrestler: &SumoWrestler, place: u32, note: &str) -> Placement {
    Placement {
        player: wrestler.owner,
        name: wrestler.name.clone(),
        color: wrestler.color,
        place,
        note: note.into(),
    }
}

pub fn sumo_summary(survivors: usize) -> String {
    if survivors == 1 {
        "Last wrestler standing".into()
    } else {
        "Double ring-out!".into()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::math::Vec2;
    use lightyear::prelude::{PeerId, Tick};

    use super::{
        RoundTally, SumoDirector, SumoPlatform, SumoWrestler, match_placements, round_winner_note,
        sumo_placements, sumo_summary,
    };
    use crate::config::{INITIAL_RADIUS, MIN_RADIUS};

    fn wrestler(id: u64, name: &str) -> SumoWrestler {
        SumoWrestler {
            owner: PeerId::Netcode(id),
            name: name.into(),
            color: id as u8,
        }
    }

    #[test]
    fn platform_waits_then_shrinks_linearly_to_minimum() {
        let mut platform = SumoPlatform::default();
        let delay = Duration::from_secs(4);
        let duration = Duration::from_secs(10);

        platform.advance(3.0, delay, duration);
        assert!(!platform.shrinking);
        assert_eq!(platform.radius, INITIAL_RADIUS);

        platform.advance(6.0, delay, duration);
        assert!(platform.shrinking);
        let mid = (INITIAL_RADIUS + MIN_RADIUS) / 2.0;
        assert!((platform.radius - mid).abs() < 1e-3);

        platform.advance(10.0, delay, duration);
        assert_eq!(platform.radius, MIN_RADIUS);
        assert!(platform.is_outside(Vec2::new(MIN_RADIUS + 1.0, 0.0)));
        assert!(!platform.is_outside(Vec2::new(MIN_RADIUS - 1.0, 0.0)));
    }

    #[test]
    fn a_ring_out_is_down_to_whoever_shoved_last_but_not_long_ago() {
        let (ada, bo, cy) = (PeerId::Netcode(1), PeerId::Netcode(2), PeerId::Netcode(3));
        let second = |seconds: i32| Tick(0) + seconds * 128;
        let timestep = Duration::from_nanos(7_812_500);
        let mut director = SumoDirector::default();
        let by = |director: &SumoDirector, seconds| {
            director.shoved_out_by(bo, second(seconds), timestep)
        };
        assert_eq!(by(&director, 1), None);
        director.record_shove(ada, bo, second(1));
        assert_eq!(by(&director, 2), Some(ada));
        director.record_shove(cy, bo, second(2));
        assert_eq!(by(&director, 4), Some(cy));
        assert_eq!(by(&director, 5), None);
    }

    #[test]
    fn last_wrestler_wins_and_same_tick_ring_outs_tie() {
        let a = wrestler(1, "Ada");
        let b = wrestler(2, "Bo");
        let c = wrestler(3, "Cy");

        let placements = sumo_placements(std::slice::from_ref(&a), &[(b, Tick(10)), (c, Tick(10))]);
        assert_eq!(placements.len(), 3);
        assert_eq!(
            (placements[0].name.as_str(), placements[0].place),
            ("Ada", 1)
        );
        assert_eq!(placements[1].place, 2);
        assert_eq!(placements[2].place, 2);
        assert_eq!(sumo_summary(1), "Last wrestler standing");
        assert_eq!(sumo_summary(0), "Double ring-out!");
        assert_eq!(round_winner_note(1, &[a]), "Ada wins Round 1!");
        assert_eq!(round_winner_note(2, &[]), "Round 2: Double ring-out!");
    }

    #[test]
    fn multi_round_placements_rank_by_wins_then_survival_points() {
        let tallies = vec![
            RoundTally {
                player: PeerId::Netcode(1),
                name: "Ada".into(),
                color: 0,
                wins: 2,
                survival_points: 5,
            },
            RoundTally {
                player: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
                wins: 1,
                survival_points: 4,
            },
            RoundTally {
                player: PeerId::Netcode(3),
                name: "Cy".into(),
                color: 2,
                wins: 1,
                survival_points: 2,
            },
            RoundTally {
                player: PeerId::Netcode(4),
                name: "Di".into(),
                color: 3,
                wins: 1,
                survival_points: 2,
            },
        ];
        let placements = match_placements(&tallies);
        assert_eq!(
            placements
                .iter()
                .map(|p| (p.name.as_str(), p.place, p.note.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("Ada", 1, "2 wins"),
                ("Bo", 2, "1 win"),
                ("Cy", 3, "1 win"),
                ("Di", 3, "1 win"),
            ]
        );
    }
}
