//! Shootout's game modes (free-for-all or two teams) and each player's replicated team pick from
//! the pre-game setup screen.
//!
//! In team mode, players pick [`TeamPick::Auto`], [`TeamPick::Blue`] or [`TeamPick::Red`] on the
//! setup screen; when the round starts, the host honours explicit picks, balances `Auto` players
//! across both teams, and splits everyone evenly if all players picked the same team.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use rand::Rng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use super::config::SPAWNS;
use crate::network::is_host;
use crate::players::{Player, ProfileChannel, player_color};

/// Whether a shootout is every player for themselves or Blue team versus Red team.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShootoutMode {
    #[default]
    FreeForAll = 0,
    Teams = 1,
}

impl ShootoutMode {
    /// Every shootout mode, in the order the host's Mode setting steps through them.
    pub const ALL: [Self; 2] = [Self::FreeForAll, Self::Teams];

    /// Labels for the host's Mode setting.
    pub const NAMES: [&'static str; 2] = ["Free-for-all", "Teams"];

    /// The mode for a [`MODE_SETTING`](super::MODE_SETTING) value. Out-of-range values fall back
    /// to [`Self::FreeForAll`].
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

/// Which team a gunner belongs to during a [`ShootoutMode::Teams`] round.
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

    /// The colour gunners, paint balls and paint splatters use for this team.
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

/// What a player picks on Shootout's setup screen when [`ShootoutMode::Teams`] is selected.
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

/// Replicated on every [`Player`]: the [`TeamPick`] this player chose on Shootout's setup screen.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerShootoutTeam(pub TeamPick);

/// Client to host: "I'd like this [`TeamPick`] in Shootout".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShootoutTeamRequest(pub TeamPick);

/// Command: this player picks `pick` for Shootout's team mode. The host applies its own pick
/// straight away; a joiner sends a [`ShootoutTeamRequest`] over [`ProfileChannel`].
#[derive(Debug, Clone, Copy)]
pub struct PickShootoutTeam(pub TeamPick);

impl Command for PickShootoutTeam {
    type Out = ();

    fn apply(self, world: &mut World) {
        let PickShootoutTeam(pick) = self;
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut players = world.query::<(&Player, &mut PlayerShootoutTeam)>();
            if let Some((player, mut chosen)) =
                players.iter_mut(world).find(|(player, _)| player.is_host())
                && chosen.0 != pick
            {
                info!(
                    "{} ({:?}) picked shootout team {:?}",
                    player.name, player.id, pick
                );
                chosen.0 = pick;
            }
            return;
        }
        let mut senders = world.query_filtered::<&mut MessageSender<ShootoutTeamRequest>, (
            With<Client>,
            With<Connected>,
        )>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Asking the host for shootout team {pick:?}");
                sender.send::<ProfileChannel>(ShootoutTeamRequest(pick));
            }
            None => warn!("Can't pick a shootout team: not connected"),
        }
    }
}

/// Registers [`PlayerShootoutTeam`] and [`ShootoutTeamRequest`], and applies joiners' picks on the
/// host.
pub struct ShootoutTeamPlugin;

impl Plugin for ShootoutTeamPlugin {
    fn build(&self, app: &mut App) {
        app.component::<PlayerShootoutTeam>().replicate();
        app.register_message::<ShootoutTeamRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.add_systems(Update, apply_team_requests.run_if(is_host));
    }
}

/// Host only: apply shootout team picks sent by joiners.
fn apply_team_requests(
    mut links: Query<(Entity, &mut MessageReceiver<ShootoutTeamRequest>), With<ClientOf>>,
    mut players: Query<(&Player, &mut PlayerShootoutTeam, &ControlledBy)>,
) {
    for (link, mut receiver) in &mut links {
        for ShootoutTeamRequest(pick) in receiver.receive() {
            let Some((player, mut chosen, _)) = players
                .iter_mut()
                .find(|(_, _, controlled_by)| controlled_by.owner == link)
            else {
                continue;
            };
            if chosen.0 != pick {
                info!(
                    "{} ({:?}) picked shootout team {:?}",
                    player.name, player.id, pick
                );
                chosen.0 = pick;
            }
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

/// Spawn indices in [`SPAWNS`] ordered from left-to-right for Blue and right-to-left for Red, so
/// teammates start on the same side of the arena facing the opposing team.
const BLUE_SPAWN_ORDER: [usize; 8] = [0, 3, 6, 4, 5, 7, 2, 1];
const RED_SPAWN_ORDER: [usize; 8] = [1, 2, 7, 5, 4, 6, 3, 0];

/// Pick one distinct spawn point from [`SPAWNS`] for each player in `teams`, grouping Blue on the
/// left half of the arena and Red on the right half.
pub fn team_spawns(teams: &[Team]) -> Vec<Vec2> {
    let mut used = [false; SPAWNS.len()];
    teams
        .iter()
        .map(|&team| {
            let order = match team {
                Team::Blue => &BLUE_SPAWN_ORDER,
                Team::Red => &RED_SPAWN_ORDER,
            };
            let slot = order
                .iter()
                .copied()
                .find(|&index| !used[index])
                .expect("at most SPAWNS.len() participants play Shootout");
            used[slot] = true;
            SPAWNS[slot]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        BLUE_SPAWN_ORDER, RED_SPAWN_ORDER, ShootoutMode, Team, TeamPick, all_picked_same_team,
        assign_teams, team_spawns,
    };
    use crate::minigames::shootout::config::SPAWNS;

    #[test]
    fn mode_parses_from_setting_with_safe_default() {
        assert_eq!(ShootoutMode::from_setting(0), ShootoutMode::FreeForAll);
        assert_eq!(ShootoutMode::from_setting(1), ShootoutMode::Teams);
        assert_eq!(ShootoutMode::from_setting(99), ShootoutMode::FreeForAll);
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

    #[test]
    fn team_spawns_are_distinct_and_group_blue_left_and_red_right() {
        // Both spawn orders are full permutations of SPAWNS.
        for order in [BLUE_SPAWN_ORDER, RED_SPAWN_ORDER] {
            let mut sorted = order;
            sorted.sort_unstable();
            assert_eq!(sorted, [0, 1, 2, 3, 4, 5, 6, 7]);
        }

        let teams = [
            Team::Blue,
            Team::Blue,
            Team::Blue,
            Team::Red,
            Team::Red,
            Team::Red,
        ];
        let spawns = team_spawns(&teams);
        for (i, a) in spawns.iter().enumerate() {
            assert!(SPAWNS.contains(a));
            for b in &spawns[i + 1..] {
                assert_ne!(a, b);
            }
        }
        for &pos in &spawns[..3] {
            assert!(pos.x < 0.0, "Blue should start on the left: {pos}");
        }
        for &pos in &spawns[3..] {
            assert!(pos.x > 0.0, "Red should start on the right: {pos}");
        }
    }
}
