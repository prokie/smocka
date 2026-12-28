//! Parties: a set number of rounds alternating between a 3D island board game and minigames,
//! with Power Batteries (bought with Bolts at moving stations) deciding the winner at the end.
//!
//! The host starts a party from the lobby with [`StartParty`]. Each round goes: simultaneous
//! turns on the board ([`SessionPhase::Board`]), the round's minigame announcement
//! ([`SessionPhase::NextRound`]), the minigame, its results, the standings, then back to the
//! board. After the last round, [`SessionPhase::PartyOver`] shows who won, and everyone goes back
//! to the lobby. A minigame that can't go on (a player left) is played again with a new pick;
//! with fewer than two players left, the party ends.

pub mod awards;
pub mod board;

pub use awards::{PartyAward, PartyStats};
pub use board::{
    BoardEvent, BoardItem, BoardMine, BoardPhase, BoardPlayer, BoardRules, BoardStanding,
    BoardState, BoardVisualsPlugin, MAX_HP, PickBranch, RollDice, UseItem, board_party_winners,
    board_standings, skill_die_value,
};

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{server::Started, *};
use rand::Rng;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;
use crate::config::party::{MAX_ROUNDS, MIN_ROUNDS, NEXT_ROUND_DURATION, ROUNDS, WINNER_DURATION};
use crate::config::session::MIN_PLAYERS;
use crate::emotes::EmoteReceived;
use crate::minigames::Minigame;
use crate::minigames::outcome::MinigameResult;
use crate::network::is_host;
use crate::players::Player;
use crate::session::{CurrentPhase, MoveOnAfter, SessionPhase, Then, can_start};
use crate::shuffle_bag::ShuffleBag;
use crate::standings::{Points, standings};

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
            awards: Vec::new(),
        }
    }

    /// The round being played, or coming up next: 1 for the first.
    pub fn round(&self) -> u32 {
        self.played + 1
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
    /// How long each round's minigame is announced before it starts. Defaults to
    /// [`NEXT_ROUND_DURATION`].
    pub next_round: Duration,
    /// How long the winner is shown. Defaults to [`WINNER_DURATION`].
    pub winner: Duration,
    /// The minigames each round picks from. Defaults to every minigame.
    pub games: Vec<Minigame>,
}

impl Default for PartyRules {
    fn default() -> Self {
        Self {
            rounds: ROUNDS,
            next_round: NEXT_ROUND_DURATION,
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

/// One of `games` for a round with `players` players: any that can be started with that many,
/// but not `last` again unless it's the only one. `None` if none can.
pub fn pick_minigame(
    games: &[Minigame],
    players: usize,
    last: Option<Minigame>,
    rng: &mut impl Rng,
) -> Option<Minigame> {
    let playable: Vec<Minigame> = games
        .iter()
        .copied()
        .filter(|game| players >= game.info().min_players)
        .collect();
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
        [rest @ .., last] => format!("{} and {last} win the party!", rest.join(", ")),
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
        app.init_resource::<PartyRules>();
        app.add_observer(spawn_party_rounds);
        app.add_observer(spawn_party_games);
        app.add_observer(record_party_emote);
        app.add_systems(
            Update,
            (publish_party_rounds, publish_party_games).run_if(is_host),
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

/// Host only: as a round starts, pick its minigame and start it after a moment. With fewer
/// than two players left, end the party instead.
fn start_round(
    rules: Res<PartyRules>,
    party: Option<Single<&mut Party>>,
    mut bag: Option<ResMut<PartyMinigameBag>>,
    players: Query<&Player>,
    mut phase: Single<&mut CurrentPhase>,
    mut commands: Commands,
) {
    let Some(mut party) = party.map(Single::into_inner) else {
        error!("Starting a party round, but there's no party");
        phase.0 = SessionPhase::Lobby;
        return;
    };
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
    let game = match bag.as_deref_mut() {
        Some(bag) => {
            bag.0.sync_pool(&rules.games);
            bag.0
                .draw_matching(|g| count >= g.info().min_players, &mut rng)
        }
        None => pick_minigame(&rules.games, count, party.last, &mut rng),
    };
    let Some(game) = game else {
        error!("No minigame can be played by {count} players: ending the party");
        phase.0 = SessionPhase::Lobby;
        return;
    };
    info!(
        "Party round {} of {}: {game:?} for {count} players",
        party.round(),
        party.rounds
    );
    party.next = Some(game);
    commands.queue(MoveOnAfter {
        during: SessionPhase::NextRound,
        wait: rules.next_round,
        then: Then::Minigame(game),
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
    use super::{
        Party, PartyRules, SetAllPartyGames, TogglePartyGame, has_playable_party_game,
        party_winners, pick_minigame, winners_line,
    };
    use crate::minigames::{Minigame, register_all};
    use crate::players::Player;
    use crate::standings::Points;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    #[test]
    fn toggle_and_set_all_party_games_maintain_canonical_order() {
        register_all();
        let mut world = World::new();
        world.init_resource::<PartyRules>();

        world.commands().queue(TogglePartyGame(Minigame::Racing));
        world.flush();
        assert!(
            !world
                .resource::<PartyRules>()
                .games
                .contains(&Minigame::Racing)
        );
        assert_eq!(
            world.resource::<PartyRules>().games.len(),
            Minigame::ALL.len() - 1
        );

        // Re-adding puts it back in Minigame::ALL order.
        world.commands().queue(TogglePartyGame(Minigame::Racing));
        world.flush();
        assert_eq!(world.resource::<PartyRules>().games, Minigame::ALL);

        // Clearing and selecting a subset preserves canonical order.
        world.commands().queue(SetAllPartyGames(false));
        world.flush();
        assert!(world.resource::<PartyRules>().games.is_empty());
        assert!(!has_playable_party_game(
            &world.resource::<PartyRules>().games,
            4
        ));

        world
            .commands()
            .queue(TogglePartyGame(Minigame::ObstacleCourse));
        world
            .commands()
            .queue(TogglePartyGame(Minigame::TwoPlayerPong));
        world.flush();
        assert_eq!(
            world.resource::<PartyRules>().games,
            vec![Minigame::TwoPlayerPong, Minigame::ObstacleCourse]
        );
        assert!(has_playable_party_game(
            &world.resource::<PartyRules>().games,
            2
        ));
        assert!(!has_playable_party_game(
            &world.resource::<PartyRules>().games,
            1
        ));

        world.commands().queue(SetAllPartyGames(true));
        world.flush();
        assert_eq!(world.resource::<PartyRules>().games, Minigame::ALL);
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
    fn never_picks_the_same_minigame_twice_in_a_row() {
        register_all();
        let mut rng = rand::rng();
        for last in Minigame::ALL {
            for _ in 0..50 {
                assert_ne!(
                    pick_minigame(&Minigame::ALL, 4, Some(last), &mut rng),
                    Some(last)
                );
            }
        }
    }

    #[test]
    fn picks_every_minigame_sometimes() {
        register_all();
        let mut rng = rand::rng();
        for game in Minigame::ALL {
            assert!(
                (0..200).any(|_| pick_minigame(&Minigame::ALL, 2, None, &mut rng) == Some(game)),
                "{game:?} never picked"
            );
        }
    }

    #[test]
    fn picks_nothing_for_one_player() {
        register_all();
        assert_eq!(
            pick_minigame(&Minigame::ALL, 1, None, &mut rand::rng()),
            None
        );
    }

    #[test]
    fn repeats_the_only_minigame_it_has() {
        register_all();
        let only = [Minigame::Racing];
        let picked = pick_minigame(&only, 3, Some(Minigame::Racing), &mut rand::rng());
        assert_eq!(picked, Some(Minigame::Racing));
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
