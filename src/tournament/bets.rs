//! Bets on a tournament's matches: before each one, whoever isn't playing it can say who they
//! think will win, and a right call is worth [`BET_POINTS`]. Plain data, like the
//! [`Bracket`](super::Bracket): the host keeps it in the replicated
//! [`Tournament`](super::Tournament), so everyone sees who backs whom.

use lightyear::prelude::PeerId;
use serde::{Deserialize, Serialize};

use crate::players::Player;

/// What calling a match right is worth.
pub const BET_POINTS: u32 = 1;

/// With more right calls than this, how a match went says how many there were rather than whose.
const MOST_NAMED: usize = 2;

/// One player's bet on the coming match.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
struct Bet {
    bettor: PeerId,
    /// The bettor's name, kept as they may not be in the tournament (they joined after the draw).
    name: String,
    pick: PeerId,
}

/// The bets in a tournament.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct Bets {
    /// On the match coming up or being played, one per player, in the order they were placed.
    open: Vec<Bet>,
    /// Who called the last match right.
    right: Vec<PeerId>,
    /// The points each player's right calls have earned them this tournament.
    won: Vec<(PeerId, u32)>,
}

impl Bets {
    /// `bettor` thinks `pick` will win. Takes the place of their earlier bet on this match.
    pub(super) fn place(&mut self, bettor: &Player, pick: PeerId) {
        match self.open.iter_mut().find(|bet| bet.bettor == bettor.id) {
            Some(bet) => bet.pick = pick,
            None => self.open.push(Bet {
                bettor: bettor.id,
                name: bettor.name().to_string(),
                pick,
            }),
        }
    }

    /// The match won't be played as drawn, so nobody wins or loses their bet on it.
    pub(super) fn void(&mut self) {
        self.open.clear();
        self.right.clear();
    }

    /// `winner` won the match: everyone still `present` who backed them called it right. Returns
    /// what to add to how the match went, such as ", called by Cy (+1)", or nothing if nobody did.
    pub(super) fn settle(&mut self, winner: PeerId, present: &[PeerId]) -> String {
        let right: Vec<Bet> = std::mem::take(&mut self.open)
            .into_iter()
            .filter(|bet| bet.pick == winner && present.contains(&bet.bettor))
            .collect();
        self.right = right.iter().map(|bet| bet.bettor).collect();
        for bettor in &self.right {
            match self.won.iter_mut().find(|(player, _)| player == bettor) {
                Some((_, points)) => *points += BET_POINTS,
                None => self.won.push((*bettor, BET_POINTS)),
            }
        }
        if right.is_empty() {
            return String::new();
        }
        let who = if right.len() > MOST_NAMED {
            format!("{} players", right.len())
        } else {
            let names: Vec<&str> = right.iter().map(|bet| bet.name.as_str()).collect();
            names.join(" and ")
        };
        format!(", called by {who} (+{BET_POINTS})")
    }

    /// Who `bettor` backs in the match coming up or being played.
    pub fn pick(&self, bettor: PeerId) -> Option<PeerId> {
        self.open
            .iter()
            .find(|bet| bet.bettor == bettor)
            .map(|bet| bet.pick)
    }

    /// Everyone who backs `pick`, and their names.
    pub fn backers(&self, pick: PeerId) -> impl Iterator<Item = (PeerId, &str)> {
        self.open
            .iter()
            .filter(move |bet| bet.pick == pick)
            .map(|bet| (bet.bettor, bet.name.as_str()))
    }

    /// Whether `player` called the last match right.
    pub fn called_last(&self, player: PeerId) -> bool {
        self.right.contains(&player)
    }

    /// The points `player`'s right calls have earned them this tournament.
    pub fn won(&self, player: PeerId) -> u32 {
        self.won
            .iter()
            .find(|(bettor, _)| *bettor == player)
            .map_or(0, |(_, points)| *points)
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::Bets;
    use crate::players::Player;

    fn id(seed: u64) -> PeerId {
        PeerId::Netcode(seed)
    }

    fn player(seed: u64) -> Player {
        Player {
            id: id(seed),
            number: seed as u32,
            name: ["", "Ada", "Bo", "Cy", "Di", "Ed"][seed as usize].into(),
            color: 0,
        }
    }

    const EVERYONE: [u64; 5] = [1, 2, 3, 4, 5];

    #[test]
    fn a_new_bet_takes_the_place_of_the_last() {
        let mut bets = Bets::default();
        assert_eq!(bets.pick(id(3)), None);
        bets.place(&player(3), id(1));
        bets.place(&player(4), id(1));
        bets.place(&player(3), id(2));
        assert_eq!(bets.pick(id(3)), Some(id(2)));
        assert_eq!(bets.backers(id(1)).collect::<Vec<_>>(), [(id(4), "Di")]);
        assert_eq!(bets.backers(id(2)).collect::<Vec<_>>(), [(id(3), "Cy")]);
    }

    #[test]
    fn right_calls_earn_a_point_each_time() {
        let everyone = EVERYONE.map(id);
        let mut bets = Bets::default();
        bets.place(&player(3), id(1));
        bets.place(&player(4), id(2));
        assert_eq!(bets.settle(id(1), &everyone), ", called by Cy (+1)");
        assert!(bets.called_last(id(3)) && !bets.called_last(id(4)));
        assert_eq!((bets.won(id(3)), bets.won(id(4))), (1, 0));
        // Settled bets don't count for the next match.
        assert_eq!(bets.pick(id(3)), None);
        assert_eq!(bets.settle(id(1), &everyone), "");
        assert!(!bets.called_last(id(3)));

        bets.place(&player(3), id(4));
        bets.place(&player(5), id(4));
        assert_eq!(bets.settle(id(4), &everyone), ", called by Cy and Ed (+1)");
        assert_eq!((bets.won(id(3)), bets.won(id(5))), (2, 1));
    }

    #[test]
    fn many_right_calls_are_counted_rather_than_named() {
        let mut bets = Bets::default();
        for bettor in [3, 4, 5] {
            bets.place(&player(bettor), id(1));
        }
        assert_eq!(
            bets.settle(id(1), &EVERYONE.map(id)),
            ", called by 3 players (+1)"
        );
    }

    #[test]
    fn bettors_who_left_and_void_bets_earn_nothing() {
        let mut bets = Bets::default();
        bets.place(&player(3), id(1));
        assert_eq!(bets.settle(id(1), &[id(1), id(2)]), "");
        assert_eq!(bets.won(id(3)), 0);

        bets.place(&player(3), id(1));
        bets.void();
        assert_eq!(bets.settle(id(1), &EVERYONE.map(id)), "");
        assert_eq!(bets.won(id(3)), 0);
    }
}
