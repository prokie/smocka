//! Between-round minigame voting: before each party round, players get a quick vote across up to
//! three candidate minigames drawn from the party pool, with last place on the board receiving a
//! 2× underdog vote.

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::Rng;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use super::Party;
use super::board::{BoardState, board_standings};
use crate::minigames::Minigame;
use crate::network::is_host;
use crate::players::{Player, local_peer_id};
use crate::session::SessionChannel;
use crate::standings::{Points, standings};

/// One player's ballot in the current round's minigame vote.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Ballot {
    pub voter: PeerId,
    pub name: String,
    pub color: u8,
    /// Index into [`MinigameVote::candidates`].
    pub choice: u8,
    /// Vote weight: `2` for last place on the board (when standings aren't all tied), `1`
    /// otherwise.
    pub weight: u8,
}

/// Summary of how a [`MinigameVote`] was decided once closed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct VoteOutcome {
    pub winner: Minigame,
    pub top_votes: u32,
    pub runner_up_votes: u32,
    pub tiebreak: bool,
}

impl VoteOutcome {
    /// Short player-facing line describing how the winning minigame was picked.
    pub fn summary(&self) -> String {
        if self.top_votes == 0 {
            "Picked at random".into()
        } else if self.tiebreak {
            format!(
                "Won the tiebreak ({}–{})",
                self.top_votes, self.runner_up_votes
            )
        } else {
            format!("Won the vote ({}–{})", self.top_votes, self.runner_up_votes)
        }
    }
}

/// An active (or just-decided) minigame vote during [`SessionPhase::NextRound`](crate::session::SessionPhase::NextRound).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MinigameVote {
    /// Incremented on every new vote so late client requests from an earlier round are ignored.
    pub generation: u32,
    /// 2–3 distinct candidate minigames drawn from the party's pool.
    pub candidates: Vec<Minigame>,
    /// Players currently in last place on the board who get a 2× underdog vote (empty when
    /// everyone is tied for 1st).
    pub double_voters: Vec<PeerId>,
    /// Votes cast so far (at most one per player; changing vote updates it in place).
    pub ballots: Vec<Ballot>,
    /// Populated once the vote closes and a winner is chosen.
    pub outcome: Option<VoteOutcome>,
}

impl MinigameVote {
    /// Start an open vote with `candidates` and `double_voters`.
    pub fn new(generation: u32, candidates: Vec<Minigame>, double_voters: Vec<PeerId>) -> Self {
        Self {
            generation,
            candidates,
            double_voters,
            ballots: Vec::new(),
            outcome: None,
        }
    }

    /// Whether `voter` has the 2× last-place underdog bonus for this vote.
    pub fn is_double_voter(&self, voter: PeerId) -> bool {
        self.double_voters.contains(&voter)
    }

    /// Vote weight for `voter` (`2` if last place, `1` otherwise).
    pub fn weight_for(&self, voter: PeerId) -> u8 {
        if self.is_double_voter(voter) { 2 } else { 1 }
    }

    /// Which candidate index `voter` currently picked, if any.
    pub fn choice_of(&self, voter: PeerId) -> Option<usize> {
        self.ballots
            .iter()
            .find(|ballot| ballot.voter == voter)
            .map(|ballot| usize::from(ballot.choice))
    }

    /// Weighted total of votes for candidate `choice`.
    pub fn votes_for(&self, choice: usize) -> u32 {
        self.ballots
            .iter()
            .filter(|ballot| usize::from(ballot.choice) == choice)
            .map(|ballot| u32::from(ballot.weight))
            .sum()
    }

    /// Every ballot currently cast for candidate `choice`.
    pub fn voters_for(&self, choice: usize) -> impl Iterator<Item = &Ballot> {
        self.ballots
            .iter()
            .filter(move |ballot| usize::from(ballot.choice) == choice)
    }

    /// Record or switch `player`'s vote to `choice`. Returns `true` if accepted.
    pub fn cast(&mut self, player: &Player, choice: usize) -> bool {
        if self.outcome.is_some() || choice >= self.candidates.len() {
            return false;
        }
        let Ok(choice_u8) = u8::try_from(choice) else {
            return false;
        };
        let weight = self.weight_for(player.id);
        if let Some(existing) = self
            .ballots
            .iter_mut()
            .find(|ballot| ballot.voter == player.id)
        {
            existing.name.clone_from(&player.name);
            existing.color = player.color;
            existing.choice = choice_u8;
            existing.weight = weight;
        } else {
            self.ballots.push(Ballot {
                voter: player.id,
                name: player.name.clone(),
                color: player.color,
                choice: choice_u8,
                weight,
            });
        }
        true
    }

    /// Drop ballots belonging to players who have left the session.
    pub fn prune_absent(&mut self, present: &[PeerId]) {
        self.ballots
            .retain(|ballot| present.contains(&ballot.voter));
    }

    /// Whether every present player (at least one) has cast a ballot.
    pub fn all_voted(&self, present: &[PeerId]) -> bool {
        !present.is_empty()
            && present
                .iter()
                .all(|id| self.ballots.iter().any(|ballot| ballot.voter == *id))
    }

    /// Close the vote, tally weighted ballots, break ties uniformly with `rng`, record
    /// [`outcome`](Self::outcome), and return the winning [`Minigame`].
    pub fn resolve(&mut self, rng: &mut impl Rng) -> Option<Minigame> {
        if self.candidates.is_empty() {
            return None;
        }
        let totals: Vec<u32> = (0..self.candidates.len())
            .map(|index| self.votes_for(index))
            .collect();
        let top_votes = totals.iter().copied().max().unwrap_or(0);
        let tied: Vec<usize> = totals
            .iter()
            .enumerate()
            .filter_map(|(index, &total)| (total == top_votes).then_some(index))
            .collect();
        let winner_index = *tied.choose(rng)?;
        let runner_up_votes = totals
            .iter()
            .enumerate()
            .filter_map(|(index, &total)| (index != winner_index).then_some(total))
            .max()
            .unwrap_or(0);
        let winner = self.candidates[winner_index];
        self.outcome = Some(VoteOutcome {
            winner,
            top_votes,
            runner_up_votes,
            tiebreak: tied.len() > 1 && top_votes > 0,
        });
        Some(winner)
    }
}

/// Players currently in last place on `board`, who receive a 2× vote. Empty when everyone is tied
/// for 1st place.
pub fn double_voters_from_board(board: &BoardState) -> Vec<PeerId> {
    let list = board_standings(board);
    let max_place = list.iter().map(|s| s.place).max().unwrap_or(0);
    if max_place <= 1 {
        return Vec::new();
    }
    list.into_iter()
        .filter(|s| s.place == max_place)
        .map(|s| s.player.id)
        .collect()
}

/// Players currently in last place by points, who receive a 2× vote. Empty when everyone is tied
/// for 1st place.
pub fn double_voters_from_points(
    players: impl IntoIterator<Item = (Player, Points)>,
) -> Vec<PeerId> {
    let list = standings(players);
    let max_place = list.iter().map(|s| s.place).max().unwrap_or(0);
    if max_place <= 1 {
        return Vec::new();
    }
    list.into_iter()
        .filter(|s| s.place == max_place)
        .map(|s| s.player.id)
        .collect()
}

/// Client to host: vote for candidate `choice` in minigame vote `generation`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinigameVoteRequest {
    pub generation: u32,
    pub choice: u8,
}

/// Command: this player votes for candidate `.0` (`0..vote.candidates.len()`) in the current
/// round's minigame vote. The host records its own vote straight away; a joiner sends a
/// [`MinigameVoteRequest`] to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoteMinigame(pub usize);

impl Command for VoteMinigame {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some((generation, choice)) =
            world
                .query::<&Party>()
                .iter(world)
                .next()
                .and_then(|party| {
                    if party.next.is_some() {
                        return None;
                    }
                    let vote = party.vote.as_ref()?;
                    if self.0 >= vote.candidates.len() {
                        return None;
                    }
                    Some((vote.generation, u8::try_from(self.0).ok()?))
                })
        else {
            return;
        };
        let request = MinigameVoteRequest { generation, choice };
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut clients = world.query_filtered::<&LocalId, (With<Client>, With<Connected>)>();
            let you = local_peer_id(&clients.query(world));
            if let Some(you) = you {
                world.trigger(MinigameVoteCast {
                    voter: you,
                    request,
                });
            }
            return;
        }
        let mut senders = world.query_filtered::<&mut MessageSender<MinigameVoteRequest>, (
            With<Client>,
            With<Connected>,
        )>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Voting for minigame candidate {choice} (generation {generation})");
                sender.send::<SessionChannel>(request);
            }
            None => warn!("Can't vote for minigame candidate {choice}: not connected"),
        }
    }
}

/// Host only: `voter` (the host's own player, or a joiner whose request arrived) cast a vote.
#[derive(Event, Debug, Clone, Copy)]
pub(super) struct MinigameVoteCast {
    pub voter: PeerId,
    pub request: MinigameVoteRequest,
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::{MinigameVote, VoteOutcome, double_voters_from_board, double_voters_from_points};
    use crate::minigames::Minigame;
    use crate::party::BoardState;
    use crate::players::Player;
    use crate::standings::Points;

    fn player(number: u32, name: &str) -> Player {
        Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: name.into(),
            color: (number - 1) as u8,
        }
    }

    #[test]
    fn casting_and_switching_votes_updates_in_place() {
        let ada = player(1, "Ada");
        let bo = player(2, "Bo");
        let mut vote = MinigameVote::new(
            1,
            vec![Minigame::Racing, Minigame::Sumo, Minigame::Minigolf],
            vec![bo.id],
        );

        assert!(vote.cast(&ada, 0));
        assert!(vote.cast(&bo, 1));
        assert_eq!(vote.ballots.len(), 2);
        assert_eq!(vote.votes_for(0), 1);
        assert_eq!(vote.votes_for(1), 2);
        assert_eq!(vote.choice_of(bo.id), Some(1));

        // Switching updates existing ballot without duplicating.
        assert!(vote.cast(&bo, 2));
        assert_eq!(vote.ballots.len(), 2);
        assert_eq!(vote.votes_for(1), 0);
        assert_eq!(vote.votes_for(2), 2);

        // Out-of-range choice is rejected.
        assert!(!vote.cast(&ada, 3));
    }

    #[test]
    fn underdog_double_vote_beats_single_normal_vote() {
        let ada = player(1, "Ada");
        let bo = player(2, "Bo");
        let mut vote = MinigameVote::new(
            1,
            vec![Minigame::Racing, Minigame::Sumo, Minigame::Minigolf],
            vec![bo.id],
        );
        vote.cast(&ada, 0);
        vote.cast(&bo, 1);

        let mut rng = StdRng::seed_from_u64(5);
        assert_eq!(vote.resolve(&mut rng), Some(Minigame::Sumo));
        let outcome = vote.outcome.as_ref().unwrap();
        assert_eq!(outcome.top_votes, 2);
        assert_eq!(outcome.runner_up_votes, 1);
        assert!(!outcome.tiebreak);
        assert_eq!(outcome.summary(), "Won the vote (2–1)");
        // Further casts after resolution are ignored.
        assert!(!vote.cast(&ada, 2));
    }

    #[test]
    fn tiebreak_picks_only_among_tied_top_candidates() {
        let ada = player(1, "Ada");
        let bo = player(2, "Bo");
        let cy = player(3, "Cy");
        let candidates = vec![Minigame::Racing, Minigame::Sumo, Minigame::Minigolf];
        let mut rng = StdRng::seed_from_u64(19);

        let mut saw_racing = false;
        let mut saw_sumo = false;
        for _ in 0..40 {
            let mut vote = MinigameVote::new(1, candidates.clone(), vec![cy.id]);
            vote.cast(&ada, 0);
            vote.cast(&bo, 0);
            vote.cast(&cy, 1); // 2 vs 2 tie
            let winner = vote.resolve(&mut rng).unwrap();
            assert_ne!(winner, Minigame::Minigolf);
            let outcome = vote.outcome.as_ref().unwrap();
            assert!(outcome.tiebreak);
            assert_eq!(outcome.summary(), "Won the tiebreak (2–2)");
            saw_racing |= winner == Minigame::Racing;
            saw_sumo |= winner == Minigame::Sumo;
        }
        assert!(saw_racing && saw_sumo);
    }

    #[test]
    fn zero_votes_picks_at_random() {
        let mut vote = MinigameVote::new(1, vec![Minigame::Racing, Minigame::Sumo], Vec::new());
        let mut rng = StdRng::seed_from_u64(3);
        let winner = vote.resolve(&mut rng).unwrap();
        assert!([Minigame::Racing, Minigame::Sumo].contains(&winner));
        assert_eq!(
            vote.outcome.as_ref().map(VoteOutcome::summary).as_deref(),
            Some("Picked at random")
        );
    }

    #[test]
    fn double_voters_from_board_handles_ties_and_last_place() {
        let players = vec![player(1, "Ada"), player(2, "Bo"), player(3, "Cy")];
        let mut rng = StdRng::seed_from_u64(1);
        let mut board = BoardState::new(&players, &mut rng);

        // Everyone starts tied -> no double voters.
        assert!(double_voters_from_board(&board).is_empty());

        // Cy trails in bolts -> Cy alone gets 2x.
        board.players[0].bolts = 15;
        board.players[1].bolts = 12;
        board.players[2].bolts = 8;
        assert_eq!(double_voters_from_board(&board), vec![players[2].id]);

        // Bo and Cy tie for last -> both get 2x.
        board.players[1].bolts = 8;
        assert_eq!(
            double_voters_from_board(&board),
            vec![players[1].id, players[2].id]
        );
    }

    #[test]
    fn double_voters_from_points_handles_ties_and_last_place() {
        let p = |n, name, total| (player(n, name), Points { total, gained: 0 });
        assert!(double_voters_from_points([p(1, "Ada", 5), p(2, "Bo", 5)]).is_empty());
        assert_eq!(
            double_voters_from_points([p(1, "Ada", 5), p(2, "Bo", 3), p(3, "Cy", 1)]),
            vec![PeerId::Netcode(3)]
        );
    }
}
