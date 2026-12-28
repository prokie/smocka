//! Party-over superlatives (awards): host-tracked per-player stats across a party's rounds,
//! distilled into up to three celebratory award cards on the
//! [`SessionPhase::PartyOver`](crate::session::SessionPhase::PartyOver) screen.
//!
//! [`PartyStats`] only exists on the host while a party is running, so minigame systems can take
//! `Option<ResMut<PartyStats>>` with zero cost on joiners or in standalone games. When the party
//! finishes, the host picks up to [`MAX_AWARDS`] awards — spreading them across different players
//! first — and writes them into [`Party::awards`](super::Party::awards) for replication.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use lightyear::prelude::PeerId;
use serde::{Deserialize, Serialize};

use crate::emotes::Emote;
use crate::minigames::outcome::MinigameResult;
use crate::players::Player;

/// Maximum number of superlative cards shown on the party-over screen.
pub const MAX_AWARDS: usize = 3;
/// How many times someone has to take out the same player to be their nemesis.
const NEMESIS_TAKEDOWNS: u32 = 3;

/// One superlative badge handed out at the end of a party, replicated on [`Party`](super::Party).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PartyAward {
    /// Short badge headline, e.g. `"Bully"`, `"Sharpshooter"`, `"Opera Star"`.
    pub title: String,
    /// Concise stat line, e.g. `"11 bumps"` or `"75% accuracy (6/8)"`.
    pub detail: String,
    /// The awarded player's id.
    pub player: PeerId,
    /// Display name captured when the party ended.
    pub name: String,
    /// Colour index into [`PLAYER_COLORS`](crate::players::PLAYER_COLORS).
    pub color: u8,
}

/// Per-player counters accumulated by the host during a party.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStats {
    pub rounds_won: u32,
    pub runner_ups: u32,
    pub won_final_round: bool,
    pub bumps: u32,
    pub crashes: u32,
    pub sumo_dashes: u32,
    pub shots_fired: u32,
    pub shots_hit: u32,
    pub shootout_knockouts: u32,
    pub pickups_collected: u32,
    pub paddle_saves: u32,
    pub best_mimic_score: u32,
    pub hazard_hits: u32,
    pub emotes_sent: u32,
    pub salt_emotes: u32,
    pub batteries_claimed: u32,
    pub bolts_earned: u32,
    pub board_knockouts: u32,
    pub items_used: u32,
    pub total_dice_rolled: u32,
}

/// Host only: stats accumulated across the current party's rounds. Exists from [`StartParty`](super::StartParty)
/// until the session returns to the lobby or main menu.
#[derive(Resource, Default, Debug, Clone)]
pub struct PartyStats {
    per_player: HashMap<PeerId, PlayerStats>,
    /// How many times one player took out another, by who did it and to whom.
    takedowns: HashMap<(PeerId, PeerId), u32>,
}

impl PartyStats {
    fn entry(&mut self, player: PeerId) -> &mut PlayerStats {
        self.per_player.entry(player).or_default()
    }

    /// Record placements from one finished round of the party.
    pub fn record_round(&mut self, result: &MinigameResult, is_final_round: bool) {
        for placement in &result.placements {
            let stats = self.entry(placement.player);
            if placement.place == 1 {
                stats.rounds_won += 1;
                if is_final_round {
                    stats.won_final_round = true;
                }
            } else if placement.place == 2 {
                stats.runner_ups += 1;
            }
        }
    }

    /// Record a bump between `a` and `b` in Racing, Sumo or Skiing.
    pub fn record_bump(&mut self, a: PeerId, b: PeerId) {
        self.entry(a).bumps += 1;
        if b != a {
            self.entry(b).bumps += 1;
        }
    }

    /// Record a skier running into a tree, a rock or a log in Skiing.
    pub fn record_crash(&mut self, player: PeerId) {
        self.entry(player).crashes += 1;
    }

    /// Record a Ram Dash in Sumo.
    pub fn record_dash(&mut self, player: PeerId) {
        self.entry(player).sumo_dashes += 1;
    }

    /// Record one paint ball fired in Shootout.
    pub fn record_shot_fired(&mut self, shooter: PeerId) {
        self.entry(shooter).shots_fired += 1;
    }

    /// Record a paint ball hitting `victim` in Shootout (and whether it knocked them out).
    pub fn record_shot_hit(&mut self, shooter: PeerId, victim: PeerId, knockout: bool) {
        let stats = self.entry(shooter);
        stats.shots_hit += 1;
        if knockout {
            stats.shootout_knockouts += 1;
            self.record_takedown(shooter, victim);
        }
    }

    /// Record `attacker` taking `victim` out of a round, or knocking them out, in any minigame or
    /// on the board. Taking yourself out doesn't count.
    pub fn record_takedown(&mut self, attacker: PeerId, victim: PeerId) {
        if attacker != victim {
            *self.takedowns.entry((attacker, victim)).or_default() += 1;
        }
    }

    /// Record a pickup or power-up grabbed in any minigame that has them.
    pub fn record_pickup(&mut self, player: PeerId) {
        self.entry(player).pickups_collected += 1;
    }

    /// Record a ball bouncing off `player`'s paddle in Pong or Pong Royale.
    pub fn record_paddle_save(&mut self, player: PeerId) {
        self.entry(player).paddle_saves += 1;
    }

    /// Record a player's vocal similarity score (`0..=100`) in Mimic.
    pub fn record_mimic_score(&mut self, player: PeerId, score: u32) {
        let stats = self.entry(player);
        stats.best_mimic_score = stats.best_mimic_score.max(score);
    }

    /// Record a laser, cannonball or bomb hitting a player in Dodge.
    pub fn record_hazard_hit(&mut self, player: PeerId) {
        self.entry(player).hazard_hits += 1;
    }

    /// Record a quick emote sent during the party.
    pub fn record_emote(&mut self, player: PeerId, emote: Emote) {
        let stats = self.entry(player);
        stats.emotes_sent += 1;
        if emote == Emote::Salt {
            stats.salt_emotes += 1;
        }
    }

    /// Record a Power Battery claimed on the party board.
    pub fn record_battery(&mut self, player: PeerId) {
        self.entry(player).batteries_claimed += 1;
    }

    /// Record bolts earned on the board or from a minigame.
    pub fn record_bolts_earned(&mut self, player: PeerId, amount: u32) {
        self.entry(player).bolts_earned += amount;
    }

    /// Record knocking out `victim` on the party board (via item or land mine).
    pub fn record_board_knockout(&mut self, killer: PeerId, victim: PeerId) {
        self.entry(killer).board_knockouts += 1;
        self.record_takedown(killer, victim);
    }

    /// Record using a board item during a party turn.
    pub fn record_item_used(&mut self, player: PeerId) {
        self.entry(player).items_used += 1;
    }

    /// Record a dice roll total on the party board.
    pub fn record_dice_roll(&mut self, player: PeerId, roll: u8) {
        self.entry(player).total_dice_rolled += u32::from(roll);
    }

    /// Pick up to [`MAX_AWARDS`] superlatives for the present `players`.
    ///
    /// Vivid minigame highlights rank ahead of general cross-party awards. Pass 1 spreads awards
    /// across distinct players so as many people as possible get a shoutout; pass 2 fills any
    /// remaining slots (up to [`MAX_AWARDS`]) so even a 2-player party gets a rich set of badges.
    pub fn pick_awards(&self, players: &[Player]) -> Vec<PartyAward> {
        let mut sorted: Vec<&Player> = players.iter().collect();
        sorted.sort_by_key(|player| player.number);

        let stats_of = |player: &Player| -> PlayerStats {
            self.per_player.get(&player.id).copied().unwrap_or_default()
        };

        let mut candidates: Vec<PartyAward> = Vec::new();
        let mut sharpshooter_winner: Option<PeerId> = None;

        // 0. Nemesis: took the same player out the most times (at least 3).
        if let Some((player, victim, times)) = self.nemesis(&sorted) {
            candidates.push(award(
                "Nemesis",
                format!("Took {} out {times} times", victim.name),
                player,
            ));
        }

        // 1. Sharpshooter: highest Shootout hit accuracy (at least 3 hits and 45%+ accuracy).
        if let Some((player, pct, hits, fired)) = sorted
            .iter()
            .filter_map(|player| {
                let s = stats_of(player);
                if s.shots_hit >= 3 && s.shots_fired >= s.shots_hit {
                    let pct = (s.shots_hit * 100) / s.shots_fired;
                    (pct >= 45).then_some((*player, pct, s.shots_hit, s.shots_fired))
                } else {
                    None
                }
            })
            .max_by(|a, b| {
                a.1.cmp(&b.1)
                    .then_with(|| a.2.cmp(&b.2))
                    .then_with(|| b.0.number.cmp(&a.0.number))
            })
        {
            sharpshooter_winner = Some(player.id);
            candidates.push(award(
                "Sharpshooter",
                format!("{pct}% accuracy ({hits}/{fired})"),
                player,
            ));
        }

        // 2. Bully: most bumps across Racing, Sumo and Skiing (at least 3).
        if let Some((player, bumps)) = best_by(&sorted, |p| stats_of(p).bumps, 3) {
            candidates.push(award("Bully", format!("{bumps} bumps"), player));
        }

        // 3. Opera Star: highest Mimic vocal match (at least 60%).
        if let Some((player, score)) = best_by(&sorted, |p| stats_of(p).best_mimic_score, 60) {
            candidates.push(award("Opera Star", format!("{score}% vocal match"), player));
        }

        // 4. Brick Wall: most paddle saves in Pong / Pong Royale (at least 6).
        if let Some((player, saves)) = best_by(&sorted, |p| stats_of(p).paddle_saves, 6) {
            candidates.push(award("Brick Wall", format!("{saves} paddle saves"), player));
        }

        // 5. Paint Slinger: most Shootout knockouts (at least 2).
        if let Some((player, kos)) = best_by(&sorted, |p| stats_of(p).shootout_knockouts, 2) {
            candidates.push(award("Paint Slinger", format!("{kos} knockouts"), player));
        }

        // 6. Power Hungry: most pickups grabbed (at least 2).
        if let Some((player, count)) = best_by(&sorted, |p| stats_of(p).pickups_collected, 2) {
            candidates.push(award("Power Hungry", format!("{count} pickups"), player));
        }

        // 7. Yokozuna: most Sumo charges (at least 4).
        if let Some((player, dashes)) = best_by(&sorted, |p| stats_of(p).sumo_dashes, 4) {
            candidates.push(award("Yokozuna", format!("{dashes} sumo charges"), player));
        }

        // 8. Crash Test Dummy: hit most by Dodge's hazards (at least 3 times).
        if let Some((player, hits)) = best_by(&sorted, |p| stats_of(p).hazard_hits, 3) {
            candidates.push(award(
                "Crash Test Dummy",
                format!("Hit by {hits} hazards"),
                player,
            ));
        }

        // 9. Tree Hugger: ran into the most things in Skiing (at least 3).
        if let Some((player, crashes)) = best_by(&sorted, |p| stats_of(p).crashes, 3) {
            candidates.push(award(
                "Tree Hugger",
                format!("Fell {crashes} times skiing"),
                player,
            ));
        }

        // 10. Salty: most Spicy emotes (at least 3).
        if let Some((player, salt)) = best_by(&sorted, |p| stats_of(p).salt_emotes, 3) {
            candidates.push(award("Salty", format!("{salt} spicy emotes"), player));
        }

        // 11. Trigger Happy: most paint balls fired (at least 10, distinct from Sharpshooter).
        if let Some((player, fired)) = best_by(
            &sorted,
            |p| {
                if Some(p.id) == sharpshooter_winner {
                    0
                } else {
                    stats_of(p).shots_fired
                }
            },
            10,
        ) {
            candidates.push(award(
                "Trigger Happy",
                format!("{fired} shots fired"),
                player,
            ));
        }

        // 12. Chatterbox: most total quick emotes (at least 4).
        if let Some((player, emotes)) = best_by(&sorted, |p| stats_of(p).emotes_sent, 4) {
            candidates.push(award("Chatterbox", format!("{emotes} emotes"), player));
        }

        // 13. Clutch Finisher: won the final round of the party.
        if let Some(player) = sorted.iter().copied().find(|p| stats_of(p).won_final_round) {
            candidates.push(award(
                "Clutch Finisher",
                "Won the final round".into(),
                player,
            ));
        }

        // 14. Always the Bridesmaid: most 2nd-place finishes (at least 2).
        if let Some((player, seconds)) = best_by(&sorted, |p| stats_of(p).runner_ups, 2) {
            candidates.push(award(
                "Silver Collector",
                format!("2nd place in {seconds} rounds"),
                player,
            ));
        }

        // 15. Dominator: most round wins (at least 2).
        if let Some((player, wins)) = best_by(&sorted, |p| stats_of(p).rounds_won, 2) {
            candidates.push(award("Dominator", format!("Won {wins} rounds"), player));
        }

        // 16. Fully Charged: most batteries claimed on the board (at least 2).
        if let Some((player, batteries)) = best_by(&sorted, |p| stats_of(p).batteries_claimed, 2) {
            candidates.push(award(
                "Fully Charged",
                format!("Claimed {batteries} batteries"),
                player,
            ));
        }

        // 17. Bolt Baron: most bolts earned across the party (at least 25).
        if let Some((player, bolts)) = best_by(&sorted, |p| stats_of(p).bolts_earned, 25) {
            candidates.push(award("Bolt Baron", format!("Earned {bolts} bolts"), player));
        }

        // 18. Board Menace: most knockouts on the party board (at least 2).
        if let Some((player, kos)) = best_by(&sorted, |p| stats_of(p).board_knockouts, 2) {
            candidates.push(award(
                "Board Menace",
                format!("Knocked out {kos} rivals"),
                player,
            ));
        }

        // 19. Gadgeteer: most board items used (at least 3).
        if let Some((player, used)) = best_by(&sorted, |p| stats_of(p).items_used, 3) {
            candidates.push(award(
                "Gadgeteer",
                format!("Used {used} board items"),
                player,
            ));
        }

        // 20. High Roller: highest combined dice roll total across the party (at least 15).
        if let Some((player, total)) = best_by(&sorted, |p| stats_of(p).total_dice_rolled, 15) {
            candidates.push(award(
                "High Roller",
                format!("Rolled {total} total"),
                player,
            ));
        }

        // Pass 1: prefer distinct players so more people get a shoutout.
        let mut chosen = Vec::with_capacity(MAX_AWARDS);
        let mut chosen_titles = HashSet::new();
        let mut awarded_players = HashSet::new();
        for candidate in &candidates {
            if chosen.len() >= MAX_AWARDS {
                break;
            }
            if awarded_players.insert(candidate.player) {
                chosen_titles.insert(candidate.title.clone());
                chosen.push(candidate.clone());
            }
        }

        // Pass 2: fill any remaining slots if fewer than MAX_AWARDS distinct players qualified.
        for candidate in &candidates {
            if chosen.len() >= MAX_AWARDS {
                break;
            }
            if chosen_titles.insert(candidate.title.clone()) {
                chosen.push(candidate.clone());
            }
        }

        chosen
    }

    /// Which of `players` took the same other one out most, whom, and how many times, if that's
    /// often enough to be personal. The lowest player numbers win a tie.
    fn nemesis<'a>(&self, players: &[&'a Player]) -> Option<(&'a Player, &'a Player, u32)> {
        let find = |id: PeerId| players.iter().copied().find(|player| player.id == id);
        self.takedowns
            .iter()
            .filter(|&(_, &times)| times >= NEMESIS_TAKEDOWNS)
            .filter_map(|(&(attacker, victim), &times)| {
                Some((find(attacker)?, find(victim)?, times))
            })
            .max_by_key(|(attacker, victim, times)| {
                (*times, Reverse(attacker.number), Reverse(victim.number))
            })
    }
}

fn best_by<'a>(
    players: &[&'a Player],
    metric: impl Fn(&Player) -> u32,
    min_value: u32,
) -> Option<(&'a Player, u32)> {
    players
        .iter()
        .copied()
        .map(|player| (player, metric(player)))
        .filter(|&(_, value)| value >= min_value)
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.number.cmp(&a.0.number)))
}

fn award(title: &str, detail: String, player: &Player) -> PartyAward {
    PartyAward {
        title: title.into(),
        detail,
        player: player.id,
        name: player.name.clone(),
        color: player.color,
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{MAX_AWARDS, PartyStats};
    use crate::emotes::Emote;
    use crate::minigames::outcome::{MinigameResult, Placement};
    use crate::players::Player;

    fn player(number: u32, name: &str) -> Player {
        Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: name.into(),
            color: (number - 1) as u8,
        }
    }

    #[test]
    fn picks_distinct_players_first_and_respects_thresholds() {
        let ada = player(1, "Ada");
        let bo = player(2, "Bo");
        let cy = player(3, "Cy");
        let players = [ada.clone(), bo.clone(), cy.clone()];

        let mut stats = PartyStats::default();
        // Below thresholds: nothing awarded yet.
        stats.record_bump(ada.id, bo.id);
        stats.record_emote(cy.id, Emote::Haha);
        assert!(stats.pick_awards(&players).is_empty());

        // Ada earns Sharpshooter (4/5 = 80%) AND Bully (5 bumps).
        for _ in 0..5 {
            stats.record_shot_fired(ada.id);
        }
        for _ in 0..4 {
            stats.record_shot_hit(ada.id, bo.id, false);
        }
        for _ in 0..4 {
            stats.record_bump(ada.id, cy.id);
        }
        // Bo earns Opera Star (88%).
        stats.record_mimic_score(bo.id, 88);
        // Cy earns Brick Wall (9 saves).
        for _ in 0..9 {
            stats.record_paddle_save(cy.id);
        }

        let awards = stats.pick_awards(&players);
        assert_eq!(awards.len(), MAX_AWARDS);
        // Pass 1 spreads awards across all 3 distinct players rather than giving Ada two.
        assert_eq!(awards[0].title, "Sharpshooter");
        assert_eq!(awards[0].player, ada.id);
        assert_eq!(awards[1].title, "Opera Star");
        assert_eq!(awards[1].player, bo.id);
        assert_eq!(awards[2].title, "Brick Wall");
        assert_eq!(awards[2].player, cy.id);
    }

    #[test]
    fn fills_remaining_slots_in_a_two_player_party_and_tracks_round_results() {
        let ada = player(1, "Ada");
        let bo = player(2, "Bo");
        let players = [ada.clone(), bo.clone()];

        let mut stats = PartyStats::default();
        let round = |first: &Player, second: &Player| MinigameResult {
            placements: vec![Placement::new(first, 1), Placement::new(second, 2)],
            summary: String::new(),
        };
        stats.record_round(&round(&ada, &bo), false);
        stats.record_round(&round(&ada, &bo), true);
        for _ in 0..4 {
            stats.record_emote(bo.id, Emote::Salt);
        }

        let awards = stats.pick_awards(&players);
        assert_eq!(awards.len(), MAX_AWARDS);
        let titles: Vec<&str> = awards.iter().map(|a| a.title.as_str()).collect();
        assert!(titles.contains(&"Salty"), "{titles:?}");
        assert!(titles.contains(&"Clutch Finisher"), "{titles:?}");
        assert!(titles.contains(&"Silver Collector") || titles.contains(&"Chatterbox"));
    }

    #[test]
    fn a_nemesis_takes_out_the_same_player_again_and_again() {
        let (ada, bo, cy) = (player(1, "Ada"), player(2, "Bo"), player(3, "Cy"));
        let players = [ada.clone(), bo.clone(), cy.clone()];
        let mut stats = PartyStats::default();

        // Taking out many different players, or yourself, isn't personal.
        for _ in 0..2 {
            stats.record_takedown(ada.id, bo.id);
            stats.record_takedown(ada.id, cy.id);
        }
        for _ in 0..5 {
            stats.record_takedown(bo.id, bo.id);
        }
        assert!(stats.pick_awards(&players).is_empty());

        // Shots only count once they knock out.
        stats.record_shot_hit(cy.id, ada.id, false);
        for _ in 0..3 {
            stats.record_shot_hit(cy.id, ada.id, true);
        }
        stats.record_board_knockout(cy.id, ada.id);
        let awards = stats.pick_awards(&players);
        assert_eq!(awards[0].title, "Nemesis");
        assert_eq!(awards[0].detail, "Took Ada out 4 times");
        assert_eq!(awards[0].player, cy.id);

        // Their victim has to be there to hear it.
        assert_ne!(stats.pick_awards(&[bo, cy])[0].title, "Nemesis");
    }

    #[test]
    fn whoever_falls_most_while_skiing_hugs_trees() {
        let (ada, bo) = (player(1, "Ada"), player(2, "Bo"));
        let mut stats = PartyStats::default();
        for _ in 0..2 {
            stats.record_crash(ada.id);
            stats.record_crash(bo.id);
        }
        let players = [ada, bo.clone()];
        assert!(stats.pick_awards(&players).is_empty());
        stats.record_crash(bo.id);
        let awards = stats.pick_awards(&players);
        assert_eq!(awards.len(), 1);
        assert_eq!(awards[0].title, "Tree Hugger");
        assert_eq!(awards[0].detail, "Fell 3 times skiing");
        assert_eq!(awards[0].player, bo.id);
    }
}
