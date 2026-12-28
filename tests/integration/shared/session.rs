//! Seating players by how many each minigame takes.

use lightyear::prelude::PeerId;
use smocka::minigames::{Minigame, register_all};
use smocka::players::Player;
use smocka::session::pick_participants;

#[test]
fn the_earliest_players_play_up_to_the_seats() {
    register_all();
    let players: Vec<Player> = [3, 1, 4, 2]
        .into_iter()
        .map(|number| Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: format!("Player {number}"),
            color: 0,
        })
        .collect();
    assert_eq!(
        pick_participants(Minigame::TwoPlayerPong, &players),
        [1, 2].map(PeerId::Netcode)
    );
    assert_eq!(
        pick_participants(Minigame::Racing, &players),
        [1, 2, 3, 4].map(PeerId::Netcode)
    );
}
