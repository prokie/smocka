//! Shared team mode, team identity, setup-screen preference, and team-balancing helpers reused
//! across team minigames (Shootout, 3D Shooter and Medieval Melee).

use bevy::prelude::*;
use rand::Rng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use crate::players::player_color;

/// Whether a round is every player for themselves or Blue team versus Red team.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TeamMode {
    #[default]
    FreeForAll = 0,
    Teams = 1,
}

impl TeamMode {
    /// Both modes, in the order the host's Mode setting steps through them.
    pub const ALL: [Self; 2] = [Self::FreeForAll, Self::Teams];

    /// Display labels for the host's Mode setting.
    pub const NAMES: [&'static str; 2] = ["Free-for-all", "Teams"];

    /// The mode for a setting value. Out-of-range values fall back to [`Self::FreeForAll`].
    pub fn from_setting(value: u32) -> Self {
        match value {
            1 => Self::Teams,
            _ => Self::FreeForAll,
        }
    }

    /// Short display name for menus and logs.
    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// Which team a participant belongs to during a [`TeamMode::Teams`] round.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Team {
    Blue,
    Red,
}

impl Team {
    /// Both teams, in display order.
    pub const ALL: [Self; 2] = [Self::Blue, Self::Red];

    /// Short team name shown on the setup and results screens.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Red => "Red",
        }
    }

    /// Index into [`PLAYER_COLORS`](crate::players::PLAYER_COLORS) for this team's colour.
    pub const fn color_index(self) -> u8 {
        match self {
            Self::Blue => 0,
            Self::Red => 1,
        }
    }

    /// The colour used for this team's characters, projectiles and indicators.
    pub fn color(self) -> Color {
        player_color(self.color_index())
    }

    /// The opposing team.
    pub const fn other(self) -> Self {
        match self {
            Self::Blue => Self::Red,
            Self::Red => Self::Blue,
        }
    }
}

/// What a player picks on a team minigame's setup screen when [`TeamMode::Teams`] is selected.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TeamPick {
    /// Assigned automatically when the round starts to keep the teams balanced.
    #[default]
    Auto,
    /// Play on the Blue team.
    Blue,
    /// Play on the Red team.
    Red,
}

impl TeamPick {
    /// Every team pick, in the order the setup screen lists them.
    pub const ALL: [Self; 3] = [Self::Auto, Self::Blue, Self::Red];

    /// Short display name for the setup screen and player list.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Blue => "Blue",
            Self::Red => "Red",
        }
    }

    /// Brief description shown under the pick name on the setup screen.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Auto => "Auto-balance",
            Self::Blue => "Blue team",
            Self::Red => "Red team",
        }
    }

    /// The explicit team picked, or `None` for [`Self::Auto`].
    pub const fn team(self) -> Option<Team> {
        match self {
            Self::Auto => None,
            Self::Blue => Some(Team::Blue),
            Self::Red => Some(Team::Red),
        }
    }
}

/// Assign each participant a [`Team`] from their [`TeamPick`].
///
/// Explicit `Blue` and `Red` picks are honoured, then `Auto` players are shuffled and placed on
/// whichever team currently has fewer players. If at least two players are present and every
/// player ended up on the same team (for example, everyone picked Blue), half of them are moved
/// to the other team so both teams always have at least one player.
pub fn assign_teams(picks: &[TeamPick], rng: &mut impl Rng) -> Vec<Team> {
    let mut assigned: Vec<Option<Team>> = vec![None; picks.len()];
    let mut blue = 0usize;
    let mut red = 0usize;
    let mut auto = Vec::new();

    for (index, &pick) in picks.iter().enumerate() {
        match pick {
            TeamPick::Blue => {
                assigned[index] = Some(Team::Blue);
                blue += 1;
            }
            TeamPick::Red => {
                assigned[index] = Some(Team::Red);
                red += 1;
            }
            TeamPick::Auto => auto.push(index),
        }
    }

    auto.shuffle(rng);
    for index in auto {
        if blue <= red {
            assigned[index] = Some(Team::Blue);
            blue += 1;
        } else {
            assigned[index] = Some(Team::Red);
            red += 1;
        }
    }

    let mut teams: Vec<Team> = assigned
        .into_iter()
        .map(|team| team.unwrap_or(Team::Blue))
        .collect();

    if teams.len() >= 2 && (blue == 0 || red == 0) {
        let mut indices: Vec<usize> = (0..teams.len()).collect();
        indices.shuffle(rng);
        let flip_to = teams[0].other();
        for index in indices.into_iter().take(teams.len() / 2) {
            teams[index] = flip_to;
        }
    }

    teams
}

/// If at least two players are present and every single one explicitly picked the same team,
/// returns that team so the setup screen can warn that teams will be split automatically.
pub fn all_picked_same_team(picks: impl IntoIterator<Item = TeamPick>) -> Option<Team> {
    let mut count = 0usize;
    let mut only: Option<Team> = None;
    for pick in picks {
        count += 1;
        let team = pick.team()?;
        match only {
            None => only = Some(team),
            Some(prev) if prev != team => return None,
            Some(_) => {}
        }
    }
    (count >= 2).then_some(only?)
}

#[cfg(test)]
mod tests {
    use super::{Team, TeamMode, TeamPick, all_picked_same_team, assign_teams};

    #[test]
    fn mode_parses_from_setting_with_safe_default() {
        assert_eq!(TeamMode::from_setting(0), TeamMode::FreeForAll);
        assert_eq!(TeamMode::from_setting(1), TeamMode::Teams);
        assert_eq!(TeamMode::from_setting(99), TeamMode::FreeForAll);
    }

    #[test]
    fn auto_players_split_evenly_across_both_teams() {
        let mut rng = rand::rng();
        for count in 2..=8 {
            let teams = assign_teams(&vec![TeamPick::Auto; count], &mut rng);
            let blue = teams.iter().filter(|&&t| t == Team::Blue).count();
            let red = teams.iter().filter(|&&t| t == Team::Red).count();
            assert_eq!(blue + red, count);
            assert!(blue.abs_diff(red) <= 1, "{count}: {blue} vs {red}");
        }
    }

    #[test]
    fn explicit_picks_are_honoured_and_auto_balances_them() {
        let mut rng = rand::rng();
        let picks = [
            TeamPick::Blue,
            TeamPick::Blue,
            TeamPick::Auto,
            TeamPick::Auto,
        ];
        let teams = assign_teams(&picks, &mut rng);
        assert_eq!(teams[0], Team::Blue);
        assert_eq!(teams[1], Team::Blue);
        assert_eq!(teams[2], Team::Red);
        assert_eq!(teams[3], Team::Red);
    }

    #[test]
    fn everyone_picking_the_same_team_still_splits_into_two_teams() {
        let mut rng = rand::rng();
        for pick in [TeamPick::Blue, TeamPick::Red] {
            for count in 2..=6 {
                let teams = assign_teams(&vec![pick; count], &mut rng);
                let blue = teams.iter().filter(|&&t| t == Team::Blue).count();
                let red = teams.iter().filter(|&&t| t == Team::Red).count();
                assert!(blue >= 1 && red >= 1, "{count}: {teams:?}");
                assert!(blue.abs_diff(red) <= 1, "{count}: {blue} vs {red}");
            }
        }
    }

    #[test]
    fn detects_when_every_player_explicitly_picked_the_same_team() {
        assert_eq!(all_picked_same_team([TeamPick::Blue]), None);
        assert_eq!(
            all_picked_same_team([TeamPick::Blue, TeamPick::Blue]),
            Some(Team::Blue)
        );
        assert_eq!(
            all_picked_same_team([TeamPick::Red, TeamPick::Red, TeamPick::Red]),
            Some(Team::Red)
        );
        assert_eq!(all_picked_same_team([TeamPick::Blue, TeamPick::Auto]), None);
        assert_eq!(all_picked_same_team([TeamPick::Blue, TeamPick::Red]), None);
    }
}
