//! 3D Shooter's game modes (free-for-all or two teams) and each player's replicated team pick
//! from the pre-game setup screen.
//!
//! In team mode, players pick [`TeamPick::Auto`], [`TeamPick::Blue`] or [`TeamPick::Red`] on the
//! setup screen; when the round starts, the host honours explicit picks, balances `Auto` players
//! across both teams, and splits everyone evenly if all players picked the same team.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

pub use smocka_shared::minigames::teams::{Team, TeamPick, all_picked_same_team, assign_teams};
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, ProfileChannel, give_new_players};

/// Whether a 3D Shooter round is every player for themselves or Blue team versus Red team.
pub type Shooter3dMode = smocka_shared::minigames::teams::TeamMode;

/// Replicated on every [`Player`]: the [`TeamPick`] this player chose on 3D Shooter's setup
/// screen.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerShooter3dTeam(pub TeamPick);

/// Client to host: "I'd like this [`TeamPick`] in 3D Shooter".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shooter3dTeamRequest(pub TeamPick);

/// Command: this player picks `pick` for 3D Shooter's team mode. The host applies its own pick
/// straight away; a joiner sends a [`Shooter3dTeamRequest`] over [`ProfileChannel`].
#[derive(Debug, Clone, Copy)]
pub struct PickShooter3dTeam(pub TeamPick);

impl Command for PickShooter3dTeam {
    type Out = ();

    fn apply(self, world: &mut World) {
        let PickShooter3dTeam(pick) = self;
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut players = world.query::<(&Player, &mut PlayerShooter3dTeam)>();
            if let Some((player, mut chosen)) =
                players.iter_mut(world).find(|(player, _)| player.is_host())
                && chosen.0 != pick
            {
                info!(
                    "{} ({:?}) picked 3D Shooter team {:?}",
                    player.name, player.id, pick
                );
                chosen.0 = pick;
            }
            return;
        }
        let mut senders = world.query_filtered::<&mut MessageSender<Shooter3dTeamRequest>, (
            With<Client>,
            With<Connected>,
        )>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Asking the host for 3D Shooter team {pick:?}");
                sender.send::<ProfileChannel>(Shooter3dTeamRequest(pick));
            }
            None => warn!("Can't pick a 3D Shooter team: not connected"),
        }
    }
}

/// Registers [`PlayerShooter3dTeam`] and [`Shooter3dTeamRequest`], and applies joiners' picks on
/// the host.
pub struct Shooter3dTeamPlugin;

impl Plugin for Shooter3dTeamPlugin {
    fn build(&self, app: &mut App) {
        app.component::<PlayerShooter3dTeam>().replicate();
        app.register_message::<Shooter3dTeamRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.add_observer(give_new_players::<PlayerShooter3dTeam>);
        app.add_systems(Update, apply_team_requests.run_if(is_host));
    }
}

/// Host only: apply 3D Shooter team picks sent by joiners.
fn apply_team_requests(
    mut links: Query<(Entity, &mut MessageReceiver<Shooter3dTeamRequest>), With<ClientOf>>,
    mut players: Query<(&Player, &mut PlayerShooter3dTeam, &ControlledBy)>,
) {
    for (link, mut receiver) in &mut links {
        for Shooter3dTeamRequest(pick) in receiver.receive() {
            let Some((player, mut chosen, _)) = players
                .iter_mut()
                .find(|(_, _, controlled_by)| controlled_by.owner == link)
            else {
                continue;
            };
            if chosen.0 != pick {
                info!(
                    "{} ({:?}) picked 3D Shooter team {:?}",
                    player.name, player.id, pick
                );
                chosen.0 = pick;
            }
        }
    }
}

/// Spawn indices in every 3D Shooter arena (`COURTYARD`, `BRIDGE`, `PILLARS`, `PYRAMID`):
/// `0, 3, 6` lie on the `-X` (west) half, `1, 2, 7` on the `+X` (east) half, and `4, 5` are the
/// north/south centre slots.
const BLUE_SPAWN_ORDER: [usize; 8] = [0, 3, 6, 4, 5, 7, 2, 1];
const RED_SPAWN_ORDER: [usize; 8] = [1, 2, 7, 5, 4, 6, 3, 0];

/// Pick one distinct spawn point from `spawns` for each player in `teams`, grouping Blue on the
/// west (`-X`) side and Red on the east (`+X`) side.
pub fn team_spawns(teams: &[Team], spawns: &[Vec3; 8]) -> Vec<Vec3> {
    let mut used = [false; 8];
    teams
        .iter()
        .enumerate()
        .map(|(index, &team)| {
            let order = match team {
                Team::Blue => &BLUE_SPAWN_ORDER,
                Team::Red => &RED_SPAWN_ORDER,
            };
            let slot = order
                .iter()
                .copied()
                .find(|&s| !used[s])
                .unwrap_or(order[index % order.len()]);
            used[slot] = true;
            spawns[slot]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{Team, team_spawns};
    use crate::arena::{BRIDGE, COURTYARD};

    #[test]
    fn team_spawns_split_blue_west_and_red_east_without_overlap() {
        let cases = [
            (
                "3v3",
                vec![
                    Team::Blue,
                    Team::Blue,
                    Team::Blue,
                    Team::Red,
                    Team::Red,
                    Team::Red,
                ],
            ),
            (
                "5v1",
                vec![
                    Team::Blue,
                    Team::Blue,
                    Team::Blue,
                    Team::Blue,
                    Team::Blue,
                    Team::Red,
                ],
            ),
        ];

        for (label, teams) in cases {
            for (arena_name, spawns) in [("Courtyard", COURTYARD.spawns), ("Bridge", BRIDGE.spawns)]
            {
                let chosen = team_spawns(&teams, spawns);
                assert_eq!(chosen.len(), teams.len());

                let unique: HashSet<[u32; 3]> = chosen
                    .iter()
                    .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
                    .collect();
                assert_eq!(
                    unique.len(),
                    chosen.len(),
                    "{label} on {arena_name} had overlapping spawns: {chosen:?}"
                );

                let blue: Vec<_> = teams
                    .iter()
                    .zip(&chosen)
                    .filter(|(t, _)| **t == Team::Blue)
                    .map(|(_, s)| *s)
                    .collect();
                let red: Vec<_> = teams
                    .iter()
                    .zip(&chosen)
                    .filter(|(t, _)| **t == Team::Red)
                    .map(|(_, s)| *s)
                    .collect();
                for spawn in blue.iter().take(3) {
                    assert!(
                        spawn.x < 0.0,
                        "{label} on {arena_name}: Blue spawn should be on -X, got {spawn:?}"
                    );
                }
                for spawn in red.iter().take(3) {
                    assert!(
                        spawn.x > 0.0,
                        "{label} on {arena_name}: Red spawn should be on +X, got {spawn:?}"
                    );
                }
            }
        }
    }
}
