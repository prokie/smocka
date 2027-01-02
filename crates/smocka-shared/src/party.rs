//! Parties: a set number of rounds alternating between a 3D island board game and minigames,
//! with Power Batteries (bought with Bolts at moving stations) deciding the winner at the end.
//!
//! The host starts a party from the lobby with [`StartParty`]. Each round goes: simultaneous
//! turns on the board ([`SessionPhase::Board`]), the round's minigame announcement
//! ([`SessionPhase::NextRound`]), the minigame once everyone has [loaded](loading) it, its results
//! with the standings, then back to the board. After the last round, [`SessionPhase::PartyOver`]
//! shows who won, and everyone goes back to the lobby. A minigame that can't go on (a player left)
//! is played again with a new pick; with fewer than two players left, the party ends.

pub mod awards;
pub mod board;
pub mod loading;
pub mod vote;

pub use awards::{PartyAward, PartyStats};
pub use board::{
    BoardEvent, BoardItem, BoardMine, BoardPhase, BoardPlayer, BoardRules, BoardStanding,
    BoardState, BoardVisualsPlugin, MAX_HP, PickBranch, RollDice, UseItem, board_party_winners,
    board_standings, skill_die_value,
};
pub use loading::RoundLoading;
pub use vote::{
    Ballot, MinigameVote, MinigameVoteRequest, VoteMinigame, VoteOutcome, double_voters_from_board,
    double_voters_from_points,
};

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{
    server::{ClientOf, Started},
    *,
};
use rand::Rng;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;
use crate::config::party::{
    LOADING_WAIT, MAX_ROUNDS, MAX_TOURNAMENT_PLAYERS, MIN_ROUNDS, NEXT_ROUND_DURATION, ROUNDS,
    VOTE_CHOICES, VOTE_DURATION, WINNER_DURATION,
};
use crate::config::session::MIN_PLAYERS;
use crate::emotes::EmoteReceived;
use crate::minigames::Minigame;
use crate::minigames::outcome::MinigameResult;
use crate::network::is_host;
use crate::players::Player;
use crate::session::{CurrentPhase, MoveOnAfter, SessionPhase, Then, can_start};
use crate::shuffle_bag::ShuffleBag;
use crate::standings::{Points, standings};
use crate::tournament::needs_tournament;

/// A party being played. One at most, spawned by the host when it starts and replicated; it goes
/// when the session is back in the lobby.
#[derive(Component, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Party {
    /// How many rounds the party has.
    pub rounds: u32,
    /// Rounds whose minigame was played to the end. An abandoned minigame doesn't count: its
    /// round is played again.
    pub played: u32,
    /// The minigame picked for the coming round, once it has been picked.
    pub next: Option<Minigame>,
    /// The minigame of the last round played, so it isn't picked twice in a row.
    pub last: Option<Minigame>,
    /// Active (or just-decided) minigame vote for the coming round.
    pub vote: Option<MinigameVote>,
    /// Monotonically incremented on each new vote so stale client vote requests are ignored.
    pub vote_generation: u32,
    /// Who has loaded [`next`](Self::next), which starts once everyone has.
    pub loading: RoundLoading,
    /// Superlative badges handed out when the party finishes (empty until [`SessionPhase::PartyOver`]).
    pub awards: Vec<PartyAward>,
}

impl Party {
    /// A party of `rounds` rounds, none played yet.
    pub fn new(rounds: u32) -> Self {
        Self {
            rounds,
            played: 0,
            next: None,
            last: None,
            vote: None,
            vote_generation: 0,
            loading: RoundLoading::default(),
            awards: Vec::new(),
        }
    }

    /// The round being played, or coming up next: 1 for the first.
    pub fn round(&self) -> u32 {
        self.played + 1
    }

    /// How many rounds' minigames have ended. The host only adds one to [`played`](Self::played)
    /// as its results appear, so this counts it before then too, while it's still
    /// [`next`](Self::next).
    pub fn rounds_ended(&self) -> u32 {
        self.played + u32::from(self.next.is_some())
    }

    /// Pick `game` for the coming round. Everyone starts loading it.
    fn announce(&mut self, game: Minigame) {
        self.next = Some(game);
        self.loading.restart();
    }

    /// Whether the coming round would have started by now, if everyone had loaded its minigame.
    pub fn is_waiting_for_players(&self) -> bool {
        self.next.is_some() && self.loading.waiting
    }

    /// Whether every round has been played.
    pub fn is_over(&self) -> bool {
        self.played >= self.rounds
    }
}

/// Host only: how parties are played. Tests make the screens shorter.
#[derive(Resource, Debug, Clone)]
pub struct PartyRules {
    /// From [`MIN_ROUNDS`] to [`MAX_ROUNDS`]. Defaults to [`ROUNDS`]. The host picks it in the
    /// lobby.
    pub rounds: u32,
    /// How long players have to vote on the coming round's minigame. Defaults to [`VOTE_DURATION`].
    pub vote: Duration,
    /// How long each round's minigame is announced before it starts. Defaults to
    /// [`NEXT_ROUND_DURATION`].
    pub next_round: Duration,
    /// How long a round waits after that for players who are still loading its minigame. Defaults
    /// to [`LOADING_WAIT`].
    pub loading: Duration,
    /// How long the winner is shown. Defaults to [`WINNER_DURATION`].
    pub winner: Duration,
    /// The minigames each round picks from. Defaults to every minigame.
    pub games: Vec<Minigame>,
}

impl Default for PartyRules {
    fn default() -> Self {
        Self {
            rounds: ROUNDS,
            vote: VOTE_DURATION,
            next_round: NEXT_ROUND_DURATION,
            loading: LOADING_WAIT,
            winner: WINNER_DURATION,
            games: Minigame::ALL.to_vec(),
        }
    }
}

/// How many rounds the next party has: the host's [`PartyRules::rounds`], so joiners see it in
/// the lobby. One per session, spawned by the host and replicated.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyRounds(pub u32);

/// Which minigames the next party picks from: the host's [`PartyRules::games`], so joiners see
/// the selection in the lobby. One per session, spawned by the host and replicated.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PartyGames(pub Vec<Minigame>);

/// Whether at least one game in `games` can be played with `players` players.
pub fn has_playable_party_game(games: &[Minigame], players: usize) -> bool {
    games.iter().any(|game| players >= game.info().min_players)
}

/// Whether a party with `players` players leaves `game` out because it would be too long a
/// tournament.
pub fn too_long_a_tournament(game: Minigame, players: usize) -> bool {
    players > MAX_TOURNAMENT_PLAYERS && needs_tournament(game, players)
}

/// The minigames in `games` that a round with `players` players picks from: any that can be
/// started with that many, except [`too_long_a_tournament`]s, unless there's nothing else.
pub fn games_for(games: &[Minigame], players: usize) -> Vec<Minigame> {
    let playable = games
        .iter()
        .copied()
        .filter(|game| players >= game.info().min_players);
    let (long, mut picks): (Vec<Minigame>, Vec<Minigame>) =
        playable.partition(|game| too_long_a_tournament(*game, players));
    if picks.is_empty() {
        picks = long;
    }
    picks
}

/// Command: include or exclude `.0` from the next party's minigame pool, keeping [`PartyRules::games`]
/// in canonical [`Minigame::ALL`] order. Only means something on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TogglePartyGame(pub Minigame);

impl Command for TogglePartyGame {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut rules) = world.get_resource_mut::<PartyRules>() else {
            error!("Can't toggle a party minigame: there are no party rules");
            return;
        };
        if let Some(pos) = rules.games.iter().position(|&g| g == self.0) {
            rules.games.remove(pos);
            info!("Removed {} from party games", self.0.info().name);
        } else {
            rules.games.push(self.0);
            rules
                .games
                .sort_by_key(|game| Minigame::ALL.iter().position(|other| other == game));
            info!("Added {} to party games", self.0.info().name);
        }
    }
}

/// Command: include every minigame (`true`) or clear the party pool (`false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetAllPartyGames(pub bool);

impl Command for SetAllPartyGames {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut rules) = world.get_resource_mut::<PartyRules>() else {
            error!("Can't update party minigames: there are no party rules");
            return;
        };
        if self.0 {
            rules.games = Minigame::ALL.to_vec();
            info!("Selected all {} party games", rules.games.len());
        } else {
            rules.games.clear();
            info!("Cleared all party games");
        }
    }
}

/// Command: change how many rounds the next party has by `.0`, keeping it from [`MIN_ROUNDS`] to
/// [`MAX_ROUNDS`]. Only means something on the host; the lobby only offers it there.
#[derive(Debug, Clone, Copy)]
pub struct ChangeRounds(pub i32);

impl Command for ChangeRounds {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut rules) = world.get_resource_mut::<PartyRules>() else {
            error!("Can't change the party's rounds: there are no party rules");
            return;
        };
        let rounds = rules
            .rounds
            .saturating_add_signed(self.0)
            .clamp(MIN_ROUNDS, MAX_ROUNDS);
        if rounds == rules.rounds {
            debug!("Party rounds stay at {rounds}: it goes from {MIN_ROUNDS} to {MAX_ROUNDS}");
            return;
        }
        info!("Party rounds {} -> {rounds}", rules.rounds);
        rules.rounds = rounds;
    }
}

/// Host only: randomized non-repeating bag of minigames for the active party so every enabled
/// minigame is played before any repeats.
#[derive(Resource, Debug, Default)]
struct PartyMinigameBag(ShuffleBag<Minigame>);

/// Host only: countdown for an active minigame vote during [`SessionPhase::NextRound`].
#[derive(Resource, Debug)]
struct VoteTimer {
    timer: Timer,
}

/// Command: the host starts a party of [`PartyRules::rounds`] rounds from the lobby. Everyone's
/// points start again from 0. Refused unless hosting, in the lobby, with at least
/// [`MIN_PLAYERS`] players.
#[derive(Debug, Clone, Copy)]
pub struct StartParty;

impl Command for StartParty {
    type Out = ();

    fn apply(self, world: &mut World) {
        if !world.run_system_cached(is_host).unwrap_or(false) {
            warn!("Only the host can start a party");
            return;
        }
        let present: Vec<Player> = world.query::<&Player>().iter(world).cloned().collect();
        let players = present.len();
        if !can_start(players) {
            warn!("A party needs at least {MIN_PLAYERS} players, have {players}");
            return;
        }
        if !has_playable_party_game(&world.resource::<PartyRules>().games, players) {
            warn!("No selected party minigame can be played by {players} players");
            return;
        }
        let Ok(mut phase) = world.query::<&mut CurrentPhase>().single_mut(world) else {
            return;
        };
        if phase.0 != SessionPhase::Lobby {
            warn!("Can't start a party outside the lobby");
            return;
        }
        phase.0 = SessionPhase::Board;
        for mut points in world.query::<&mut Points>().iter_mut(world) {
            *points = Points::default();
        }
        let rounds = world.resource::<PartyRules>().rounds;
        info!("Starting a board party of {rounds} rounds for {players} players");
        world.insert_resource(PartyStats::default());
        let initial_games = world.resource::<PartyRules>().games.clone();
        world.insert_resource(PartyMinigameBag(ShuffleBag::new(initial_games)));
        world.spawn((
            Name::from("Party"),
            Party::new(rounds),
            DespawnOnEnter(SessionPhase::Lobby),
            DespawnOnEnter(AppState::MainMenu),
            Replicate::to_clients(NetworkTarget::All),
        ));
        let board = BoardState::new(&present, &mut rand::rng());
        world.spawn((
            Name::from("BoardState"),
            board,
            DespawnOnEnter(SessionPhase::Lobby),
            DespawnOnEnter(AppState::MainMenu),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
}

/// One of `games` for a round with `players` players: any of [`games_for`] that many, but not
/// `last` again unless it's the only one. `None` if none can.
pub fn pick_minigame(
    games: &[Minigame],
    players: usize,
    last: Option<Minigame>,
    rng: &mut impl Rng,
) -> Option<Minigame> {
    let playable = games_for(games, players);
    let fresh: Vec<Minigame> = playable
        .iter()
        .copied()
        .filter(|game| Some(*game) != last)
        .collect();
    let choices = if fresh.is_empty() { &playable } else { &fresh };
    choices.choose(rng).copied()
}

/// The players with the most points: one, or several if they tie. Empty with no players.
pub fn party_winners(players: impl IntoIterator<Item = (Player, Points)>) -> Vec<Player> {
    standings(players)
        .into_iter()
        .filter(|standing| standing.place == 1)
        .map(|standing| standing.player)
        .collect()
}

/// "Ada wins the party!", or "Ada and Bo win the party!" on a tie.
pub fn winners_line(winners: &[Player]) -> String {
    let names: Vec<&str> = winners.iter().map(Player::name).collect();
    match names.as_slice() {
        [] => "Nobody wins the party.".into(),
        [one] => format!("{one} wins the party!"),
        several => format!("{} win the party!", name_list(several)),
    }
}

/// "Ada", "Ada and Bo" or "Ada, Bo and Cy". Empty without any names.
pub fn name_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).into(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Must be added after [`SessionPlugin`](crate::session::SessionPlugin) and
/// [`StandingsPlugin`](crate::standings::StandingsPlugin).
pub struct PartyPlugin;

impl Plugin for PartyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(board::BoardPlugin);
        app.component::<Party>().replicate();
        app.component::<PartyRounds>().replicate();
        app.component::<PartyGames>().replicate();
        app.register_message::<MinigameVoteRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        loading::plugin(app);
        app.init_resource::<PartyRules>();
        app.add_observer(spawn_party_rounds);
        app.add_observer(spawn_party_games);
        app.add_observer(record_party_emote);
        app.add_observer(record_minigame_vote);
        app.add_systems(
            Update,
            (publish_party_rounds, publish_party_games).run_if(is_host),
        );
        app.add_systems(
            Update,
            (
                receive_minigame_votes.run_if(in_state(SessionPhase::NextRound)),
                tick_minigame_vote.run_if(resource_exists::<VoteTimer>),
            )
                .chain()
                .run_if(is_host),
        );
        app.add_systems(
            OnEnter(SessionPhase::NextRound),
            start_round.run_if(is_host),
        );
        app.add_systems(OnEnter(SessionPhase::Results), count_round.run_if(is_host));
        app.add_systems(OnEnter(SessionPhase::PartyOver), end_party.run_if(is_host));
        app.add_systems(OnEnter(SessionPhase::Lobby), clear_party_stats);
        app.add_systems(OnEnter(AppState::MainMenu), clear_party_stats);
    }
}

/// Host only: when the session starts, spawn the [`PartyRounds`] everyone sees.
fn spawn_party_rounds(_trigger: On<Add<Started>>, rules: Res<PartyRules>, mut commands: Commands) {
    commands.spawn((
        Name::from("PartyRounds"),
        PartyRounds(rules.rounds),
        DespawnOnEnter(AppState::MainMenu),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

/// Host only: keep [`PartyRounds`] up to date with the host's pick.
fn publish_party_rounds(rules: Res<PartyRules>, mut rounds: Single<&mut PartyRounds>) {
    rounds.set_if_neq(PartyRounds(rules.rounds));
}

/// Host only: when the session starts, spawn the [`PartyGames`] everyone sees.
fn spawn_party_games(_trigger: On<Add<Started>>, rules: Res<PartyRules>, mut commands: Commands) {
    commands.spawn((
        Name::from("PartyGames"),
        PartyGames(rules.games.clone()),
        DespawnOnEnter(AppState::MainMenu),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

/// Host only: keep [`PartyGames`] up to date with the host's selection.
fn publish_party_games(rules: Res<PartyRules>, mut games: Single<&mut PartyGames>) {
    games.set_if_neq(PartyGames(rules.games.clone()));
}

/// Host only: as a round starts, open a 3-choice minigame vote (or pick immediately when only one
/// candidate is playable or voting is disabled). With fewer than two players left, end the party
/// instead.
#[allow(clippy::too_many_arguments)]
fn start_round(
    rules: Res<PartyRules>,
    party: Option<Single<&mut Party>>,
    board: Option<Single<&BoardState>>,
    mut bag: Option<ResMut<PartyMinigameBag>>,
    players: Query<(&Player, &Points)>,
    mut phase: Single<&mut CurrentPhase>,
    mut commands: Commands,
) {
    commands.remove_resource::<VoteTimer>();
    let Some(mut party) = party.map(Single::into_inner) else {
        error!("Starting a party round, but there's no party");
        phase.0 = SessionPhase::Lobby;
        return;
    };
    party.next = None;
    party.vote = None;
    let count = players.iter().len();
    if !can_start(count) {
        info!(
            "Ending the party after {} of {} rounds: {count} player(s) left",
            party.played, party.rounds
        );
        phase.0 = SessionPhase::Lobby;
        return;
    }
    let mut rng = rand::rng();
    let playable = games_for(&rules.games, count);
    let candidates = match bag.as_deref_mut() {
        Some(bag) => {
            bag.0.sync_pool(&rules.games);
            bag.0.sample_candidates(
                VOTE_CHOICES,
                |game| playable.contains(game),
                party.last.as_ref(),
                &mut rng,
            )
        }
        None => {
            let mut fallback = ShuffleBag::new(playable.clone());
            fallback.sample_candidates(VOTE_CHOICES, |_| true, party.last.as_ref(), &mut rng)
        }
    };
    if candidates.is_empty() {
        error!("No minigame can be played by {count} players: ending the party");
        phase.0 = SessionPhase::Lobby;
        return;
    }
    if candidates.len() == 1 || rules.vote.is_zero() {
        let game = candidates[0];
        if let Some(bag) = bag.as_deref_mut() {
            bag.0.consume(&game);
        }
        info!(
            "Party round {} of {}: {game:?} for {count} players",
            party.round(),
            party.rounds
        );
        party.announce(game);
        commands.queue(MoveOnAfter {
            during: SessionPhase::NextRound,
            wait: rules.next_round,
            then: Then::Minigame(game),
        });
        return;
    }
    let double_voters = match board {
        Some(board) => double_voters_from_board(&board),
        None => double_voters_from_points(
            players
                .iter()
                .map(|(player, points)| (player.clone(), *points)),
        ),
    };
    party.vote_generation = party.vote_generation.wrapping_add(1);
    info!(
        "Party round {} of {} vote opened: {candidates:?} for {count} players ({} double voter(s))",
        party.round(),
        party.rounds,
        double_voters.len()
    );
    party.vote = Some(MinigameVote::new(
        party.vote_generation,
        candidates,
        double_voters,
    ));
    commands.insert_resource(VoteTimer {
        timer: Timer::new(rules.vote, TimerMode::Once),
    });
}

/// Host only: receive client vote requests and forward them to [`record_minigame_vote`].
fn receive_minigame_votes(
    mut links: Query<(&RemoteId, &mut MessageReceiver<MinigameVoteRequest>), With<ClientOf>>,
    mut commands: Commands,
) {
    for (remote_id, mut receiver) in &mut links {
        for request in receiver.receive() {
            commands.trigger(vote::MinigameVoteCast {
                voter: remote_id.0,
                request,
            });
        }
    }
}

/// Host only: record a single player's minigame vote if the ballot is open and matches generation.
fn record_minigame_vote(
    cast: On<vote::MinigameVoteCast>,
    phase: Option<Single<&CurrentPhase>>,
    party: Option<Single<&mut Party>>,
    players: Query<&Player>,
) {
    if !phase.is_some_and(|phase| phase.0 == SessionPhase::NextRound) {
        return;
    }
    let Some(mut party) = party.map(Single::into_inner) else {
        return;
    };
    if party.next.is_some() {
        return;
    }
    let &vote::MinigameVoteCast { voter, request } = cast.event();
    let Some(player) = players.iter().find(|player| player.id == voter) else {
        return;
    };
    let Some(vote) = party.vote.as_mut() else {
        return;
    };
    if vote.generation != request.generation {
        return;
    }
    let choice = usize::from(request.choice);
    if vote.cast(player, choice) {
        let game = vote.candidates[choice];
        let weight = vote.weight_for(player.id);
        debug!("{} voted for {game:?} (weight {weight}x)", player.name());
    }
}

/// Host only: close the active minigame vote once everyone has voted or the timer runs out,
/// then announce the winning minigame for [`PartyRules::next_round`].
#[allow(clippy::too_many_arguments)]
fn tick_minigame_vote(
    time: Res<Time>,
    rules: Res<PartyRules>,
    mut timer: ResMut<VoteTimer>,
    mut phase: Single<&mut CurrentPhase>,
    party: Option<Single<&mut Party>>,
    mut bag: Option<ResMut<PartyMinigameBag>>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    if phase.0 != SessionPhase::NextRound {
        commands.remove_resource::<VoteTimer>();
        return;
    }
    let Some(mut party) = party.map(Single::into_inner) else {
        commands.remove_resource::<VoteTimer>();
        return;
    };
    if party.next.is_some() {
        commands.remove_resource::<VoteTimer>();
        return;
    }
    let present: Vec<PeerId> = players.iter().map(|player| player.id).collect();
    if !can_start(present.len()) {
        info!(
            "Ending the party during vote after {} of {} rounds: {} player(s) left",
            party.played,
            party.rounds,
            present.len()
        );
        phase.0 = SessionPhase::Lobby;
        commands.remove_resource::<VoteTimer>();
        return;
    }
    let Some(vote) = party.vote.as_mut() else {
        commands.remove_resource::<VoteTimer>();
        return;
    };
    vote.prune_absent(&present);
    let everyone = vote.all_voted(&present);
    let timed_out = timer.timer.tick(time.delta()).is_finished();
    if !everyone && !timed_out {
        return;
    }
    let mut rng = rand::rng();
    let Some(winner) = vote.resolve(&mut rng) else {
        error!("Minigame vote closed with no candidates: ending the party");
        phase.0 = SessionPhase::Lobby;
        commands.remove_resource::<VoteTimer>();
        return;
    };
    let summary = vote
        .outcome
        .as_ref()
        .map(VoteOutcome::summary)
        .unwrap_or_default();
    if let Some(bag) = bag.as_deref_mut() {
        bag.0.consume(&winner);
    }
    info!(
        "Party round {} of {} vote picked {winner:?} ({summary})",
        party.round(),
        party.rounds
    );
    party.announce(winner);
    commands.remove_resource::<VoteTimer>();
    commands.queue(MoveOnAfter {
        during: SessionPhase::NextRound,
        wait: rules.next_round,
        then: Then::Minigame(winner),
    });
}

/// Host only: a minigame was played to the end, so its round counts, its placements award board
/// bolts, and its highlights feed into [`PartyStats`].
fn count_round(
    party: Option<Single<&mut Party>>,
    mut board: Option<Single<&mut BoardState>>,
    result: Option<Single<&MinigameResult>>,
    mut stats: Option<ResMut<PartyStats>>,
) {
    let Some(mut party) = party.map(Single::into_inner) else {
        return;
    };
    party.played += 1;
    party.last = party.next.take();
    party.vote = None;
    if let Some(result) = result {
        if let Some(board) = board.as_deref_mut() {
            board::award_minigame_bolts(board, &result, stats.as_deref_mut());
        }
        if let Some(stats) = stats.as_deref_mut() {
            stats.record_round(&result, party.is_over());
        }
    }
    info!("Party round {} of {} played", party.played, party.rounds);
}

/// Host only: count quick emotes sent while a party is running.
fn record_party_emote(trigger: On<EmoteReceived>, mut stats: Option<ResMut<PartyStats>>) {
    if let Some(stats) = stats.as_deref_mut() {
        let event = trigger.event();
        stats.record_emote(event.player, event.emote);
    }
}

fn clear_party_stats(mut commands: Commands) {
    commands.remove_resource::<PartyStats>();
    commands.remove_resource::<PartyMinigameBag>();
    commands.remove_resource::<VoteTimer>();
    commands.remove_resource::<loading::WaitingToStart>();
}

/// Host only: announce the winner, hand out superlative awards on [`Party::awards`], then go back
/// to the lobby after a while.
fn end_party(
    rules: Res<PartyRules>,
    players: Query<(&Player, &Points)>,
    party: Option<Single<&mut Party>>,
    board: Option<Single<&BoardState>>,
    stats: Option<Res<PartyStats>>,
    mut commands: Commands,
) {
    let all_players: Vec<Player> = players.iter().map(|(player, _)| player.clone()).collect();
    if let (Some(mut party), Some(stats)) = (party.map(Single::into_inner), stats) {
        let awards = stats.pick_awards(&all_players);
        if !awards.is_empty() {
            let summary: Vec<String> = awards
                .iter()
                .map(|a| format!("{} -> {} ({})", a.title, a.name, a.detail))
                .collect();
            info!("Party awards: {}", summary.join(", "));
        }
        party.awards = awards;
    }
    if let Some(board) = board {
        let winners = board_party_winners(&board);
        let names: Vec<&str> = winners.iter().map(|p| p.name.as_str()).collect();
        let top = winners.first().map_or((0, 0), |p| (p.batteries, p.bolts));
        info!(
            "Party over: {} ({} batteries, {} bolts)",
            names.join(", "),
            top.0,
            top.1
        );
    } else {
        let winners = party_winners(
            players
                .iter()
                .map(|(player, points)| (player.clone(), *points)),
        );
        let points = players
            .iter()
            .map(|(_, points)| points.total)
            .max()
            .unwrap_or(0);
        info!("Party over: {} ({points} points)", winners_line(&winners));
    }
    commands.queue(MoveOnAfter {
        during: SessionPhase::PartyOver,
        wait: rules.winner,
        then: Then::Phase(SessionPhase::Lobby),
    });
}

#[cfg(test)]
mod tests {
    use super::{Party, party_winners, winners_line};

    use crate::players::Player;
    use crate::standings::Points;

    use lightyear::prelude::PeerId;

    fn player(number: u32, name: &str) -> Player {
        Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: name.into(),
            color: 0,
        }
    }

    #[test]
    fn counts_rounds() {
        let mut party = Party::new(2);
        assert_eq!((party.round(), party.is_over()), (1, false));
        party.played = 1;
        assert_eq!((party.round(), party.is_over()), (2, false));
        party.played = 2;
        assert!(party.is_over());
    }

    #[test]
    fn the_most_points_win_and_ties_share() {
        let with = |number, name, total| (player(number, name), Points { total, gained: 0 });
        let winners = party_winners([with(1, "Ada", 3), with(2, "Bo", 5), with(3, "Cy", 1)]);
        assert_eq!(winners_line(&winners), "Bo wins the party!");
        let winners = party_winners([with(1, "Ada", 5), with(2, "Bo", 5), with(3, "Cy", 5)]);
        assert_eq!(winners_line(&winners), "Ada, Bo and Cy win the party!");
    }
}
