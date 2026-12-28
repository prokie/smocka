//! Shootout's game modes (free-for-all or two teams) and each player's replicated team pick from
//! the pre-game setup screen.
//!
//! In team mode, players pick [`TeamPick::Auto`], [`TeamPick::Blue`] or [`TeamPick::Red`] on the
//! setup screen; when the round starts, the host honours explicit picks, balances `Auto` players
//! across both teams, and splits everyone evenly if all players picked the same team.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::config::SPAWNS;
pub use smocka_shared::minigames::teams::{Team, TeamPick, all_picked_same_team, assign_teams};
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, ProfileChannel, give_new_players};

/// Whether a shootout is every player for themselves or Blue team versus Red team.
pub type ShootoutMode = smocka_shared::minigames::teams::TeamMode;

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
        app.add_observer(give_new_players::<PlayerShootoutTeam>);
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
    use super::{BLUE_SPAWN_ORDER, RED_SPAWN_ORDER, Team, team_spawns};
    use crate::config::SPAWNS;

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
