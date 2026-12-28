//! Picking a party's minigames by how many players each one takes.

use bevy::prelude::*;
use smocka::minigames::{Minigame, register_all};
use smocka::party::{
    PartyRules, SetAllPartyGames, TogglePartyGame, has_playable_party_game, pick_minigame,
};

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
