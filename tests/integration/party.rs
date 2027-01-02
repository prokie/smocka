//! Parties: the host starts one from the lobby, the game picks each round's minigame, points add
//! up over the rounds, and the winner is shown before everyone goes back to the lobby.

use std::time::Duration;

use bevy::prelude::*;
use smocka::config::party::ROUNDS;
use smocka::minigames::Minigame;
use smocka::minigames::asset_preload::PreloadedAssets;
use smocka::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka::party::board::{
    BATTERY_COST, BUMP_CLASH_DAMAGE, EMP_MINE_DAMAGE, KO_BOLT_DROP, MAX_HP, STARTING_BOLTS,
    STORM_TILE_DAMAGE, minigame_bolts_for_place,
};
use smocka::party::{
    BoardItem, BoardPhase, BoardRules, BoardState, ChangeRounds, Party, PartyGames, PartyRounds,
    PartyRules, PartyStats, PickBranch, RollDice, SetAllPartyGames, StartParty, TogglePartyGame,
    UseItem, VoteMinigame,
};
use smocka::players::Player;
use smocka::session::{ReturnToLobby, SessionPhase, SessionRules};
use smocka::standings::Points;
use smocka::tournament::{Tournament, TournamentRules};

use crate::common::{TestApp, connected_pair, update_for, update_until};

/// Make every screen between minigames instant, except the next round's and the winner's, which
/// stay up for `next_round` and `winner`. Parties have `rounds` rounds of `games`.
fn quick_party(
    host: &mut TestApp,
    rounds: u32,
    games: &[Minigame],
    next_round: Duration,
    winner: Duration,
) {
    let world = host.0.world_mut();
    world.insert_resource(SessionRules {
        winning_moment: Duration::ZERO,
        results: Duration::ZERO,
    });
    world.insert_resource(PartyRules {
        rounds,
        vote: Duration::ZERO,
        next_round,
        winner,
        games: games.to_vec(),
        ..default()
    });
    world.insert_resource(BoardRules::instant());
    world.insert_resource(TournamentRules {
        next_match: Duration::ZERO,
    });
}

/// A host and a joiner in the lobby, both seeing both players.
fn pair() -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.players() == 2)
    });
    (host, client)
}

fn party(app: &mut TestApp) -> Option<Party> {
    let world = app.0.world_mut();
    world.query::<&Party>().iter(world).next().cloned()
}

fn board(app: &mut TestApp) -> Option<BoardState> {
    let world = app.0.world_mut();
    world.query::<&BoardState>().iter(world).next().cloned()
}

fn tournaments(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world.query::<&Tournament>().iter(world).count()
}

/// Whether the host is playing a minigame (a match, in a tournament) in round `round`.
fn playing_round(app: &mut TestApp, round: u32) -> bool {
    app.phase().is_some_and(SessionPhase::is_minigame)
        && party(app).is_some_and(|party| party.round() == round)
}

/// Host only: end the current minigame (or match) with its participants placed in seat order.
fn win(host: &mut TestApp) {
    let world = host.0.world_mut();
    let seats = world
        .query::<&Participants>()
        .single(world)
        .unwrap()
        .0
        .clone();
    let players: Vec<Player> = world.query::<&Player>().iter(world).cloned().collect();
    let placements = seats
        .iter()
        .zip(1..)
        .map(|(id, place)| {
            let player = players.iter().find(|player| player.id == *id).unwrap();
            Placement::new(player, place)
        })
        .collect();
    world.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary: String::new(),
    }));
}

/// Everyone's points total as this app sees them, lowest first.
fn totals(app: &mut TestApp) -> Vec<u32> {
    let world = app.0.world_mut();
    let mut totals: Vec<u32> = world
        .query::<&Points>()
        .iter(world)
        .map(|points| points.total)
        .collect();
    totals.sort();
    totals
}

#[test]
fn a_party_plays_its_rounds_then_shows_the_winner() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        2,
        &Minigame::ALL,
        Duration::ZERO,
        Duration::from_millis(300),
    );
    // Points from before the party don't count.
    for mut points in host
        .0
        .world_mut()
        .query::<&mut Points>()
        .iter_mut(host.0.world_mut())
    {
        points.total = 7;
    }

    StartParty.apply(host.0.world_mut());
    for round in 1..=2 {
        update_until(&mut [&mut host, &mut client], |apps| {
            playing_round(apps[0], round)
        });
        win(&mut host);
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::PartyOver))
    });
    assert_eq!(party(&mut client).map(|party| party.played), Some(2));
    // The winner of each two-player round beats one player.
    assert_eq!(totals(&mut client).iter().sum::<u32>(), 2);

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Lobby) && party(app).is_none())
    });
}

#[test]
fn an_abandoned_minigame_is_played_again() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        1,
        &Minigame::ALL,
        Duration::from_millis(200),
        Duration::ZERO,
    );

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1)
    });
    host.0.world_mut().trigger(MinigameEnded::Abandoned);

    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::NextRound)
    });
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1)
    });
    win(&mut host);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::PartyOver)
            || apps[0].phase() == Some(SessionPhase::Lobby)
    });
    assert_eq!(totals(&mut host), [0, 1]);
}

#[test]
fn the_host_going_back_to_the_lobby_ends_the_party() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        3,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::from_secs(60),
    );
    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1) && party(apps[1]).is_some()
    });

    ReturnToLobby.apply(host.0.world_mut());

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Lobby) && party(app).is_none())
    });
}

#[test]
fn a_party_ends_when_fewer_than_two_players_are_left() {
    let (mut host, mut client) = pair();
    quick_party(&mut host, 3, &Minigame::ALL, Duration::ZERO, Duration::ZERO);

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1) && apps[1].phase().is_some_and(SessionPhase::is_minigame)
    });
    client.leave();

    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && party(apps[0]).is_none()
    });
}

#[test]
fn a_party_ends_when_the_last_player_could_hold_the_keep_alone() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        3,
        &[Minigame::IcefallKeep],
        Duration::ZERO,
        Duration::ZERO,
    );

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1) && apps[1].phase().is_some_and(SessionPhase::is_minigame)
    });
    client.leave();

    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && party(apps[0]).is_none()
    });
}

#[test]
fn each_round_of_tournaments_draws_a_new_bracket() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    quick_party(
        &mut host,
        2,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::from_millis(300),
    );

    StartParty.apply(host.0.world_mut());
    // Three players: a semi-final and a final each round.
    for round in 1..=2 {
        for _ in 0..2 {
            update_until(&mut [&mut host, &mut first, &mut second], |apps| {
                playing_round(apps[0], round)
            });
            assert_eq!(tournaments(&mut host), 1, "round {round}");
            win(&mut host);
            update_until(&mut [&mut host, &mut first, &mut second], |apps| {
                !apps[0].phase().is_some_and(SessionPhase::is_minigame)
            });
        }
    }

    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps[0].phase() == Some(SessionPhase::PartyOver)
    });
    // Each tournament's champion beat two players, its finalist one.
    assert_eq!(totals(&mut host).iter().sum::<u32>(), 6);
}

#[test]
fn a_round_after_a_tournament_is_played_without_it() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    quick_party(
        &mut host,
        2,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::from_millis(300),
    );

    StartParty.apply(host.0.world_mut());
    // Round 1, three players: a Pong semi-final and final.
    for _ in 0..2 {
        update_until(&mut [&mut host, &mut first, &mut second], |apps| {
            playing_round(apps[0], 1)
        });
        win(&mut host);
    }
    // Round 2 picks Racing, which seats everyone.
    host.0.world_mut().resource_mut::<PartyRules>().games = vec![Minigame::Racing];

    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        playing_round(apps[0], 2) && apps.iter_mut().all(|app| tournaments(app) == 0)
    });
    assert_eq!(host.phase(), Some(SessionPhase::Playing(Minigame::Racing)));
    // The race's result is the party's, not the gone tournament's.
    win(&mut host);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps[0].phase() == Some(SessionPhase::PartyOver)
    });
    // The tournament gave 2 + 1 points, the three-car race 2 + 1 + 0.
    assert_eq!(totals(&mut host).iter().sum::<u32>(), 6);
}

#[test]
fn only_the_host_starts_a_party_and_joiners_see_its_rounds() {
    let (mut host, mut client) = pair();

    StartParty.apply(client.0.world_mut());
    ChangeRounds(2).apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        let world = apps[1].0.world_mut();
        world
            .query::<&PartyRounds>()
            .iter(world)
            .next()
            .is_some_and(|rounds| rounds.0 == ROUNDS + 2)
    });
    assert!(party(&mut host).is_none());
    assert_eq!(host.phase(), Some(SessionPhase::Lobby));
}

#[test]
fn host_can_choose_which_minigames_a_party_uses_and_joiners_see_the_selection() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        2,
        &Minigame::ALL,
        Duration::ZERO,
        Duration::from_millis(300),
    );

    // Clearing all party games replicates to joiners and prevents starting a party.
    SetAllPartyGames(false).apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        let world = apps[1].0.world_mut();
        world
            .query::<&PartyGames>()
            .iter(world)
            .next()
            .is_some_and(|games| games.0.is_empty())
    });
    StartParty.apply(host.0.world_mut());
    assert!(party(&mut host).is_none());
    assert_eq!(host.phase(), Some(SessionPhase::Lobby));

    // Selecting two specific games replicates to joiners and restricts party rounds to them.
    let chosen = [Minigame::Racing, Minigame::Minigolf];
    for game in chosen {
        TogglePartyGame(game).apply(host.0.world_mut());
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        let world = apps[1].0.world_mut();
        world
            .query::<&PartyGames>()
            .iter(world)
            .next()
            .is_some_and(|games| games.0 == chosen)
    });

    StartParty.apply(host.0.world_mut());
    let mut played = Vec::new();
    for round in 1..=2 {
        update_until(&mut [&mut host, &mut client], |apps| {
            playing_round(apps[0], round)
        });
        let Some(SessionPhase::Playing(game)) = host.phase() else {
            panic!("expected to be playing a minigame");
        };
        assert!(chosen.contains(&game), "unexpected game {game:?}");
        played.push(game);
        win(&mut host);
    }
    assert_ne!(played[0], played[1]);
}

#[test]
fn party_over_awards_track_stats_and_replicate_to_joiners() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        2,
        &[Minigame::Racing, Minigame::Shootout],
        Duration::ZERO,
        Duration::from_secs(2),
    );

    StartParty.apply(host.0.world_mut());
    for round in 1..=2 {
        update_until(&mut [&mut host, &mut client], |apps| {
            playing_round(apps[0], round)
        });
        if round == 1 {
            // Simulate in-party gameplay highlights on the host.
            let ids: Vec<_> = {
                let world = host.0.world_mut();
                world
                    .query::<&Player>()
                    .iter(world)
                    .map(|p| (p.number, p.id))
                    .collect()
            };
            let p1 = ids.iter().find(|(n, _)| *n == 1).unwrap().1;
            let p2 = ids.iter().find(|(n, _)| *n == 2).unwrap().1;
            let mut stats = host.0.world_mut().resource_mut::<PartyStats>();
            for _ in 0..5 {
                stats.record_bump(p1, p2);
            }
            stats.record_mimic_score(p2, 91);
        }
        win(&mut host);
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::PartyOver)
                && party(app).is_some_and(|p| !p.awards.is_empty())
        })
    });

    let host_awards = party(&mut host).unwrap().awards;
    let client_awards = party(&mut client).unwrap().awards;
    assert_eq!(host_awards, client_awards);
    let titles: Vec<&str> = host_awards.iter().map(|a| a.title.as_str()).collect();
    assert!(titles.contains(&"Bully"), "{titles:?}");
    assert!(titles.contains(&"Opera Star"), "{titles:?}");
    assert!(titles.contains(&"Clutch Finisher"), "{titles:?}");
}

#[test]
fn board_round_lets_host_and_joiner_roll_simultaneously_with_skill_meter_then_launches_minigame() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        2,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::from_millis(300),
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Host locks in edge of meter (1), joiner locks in dead center (6) -> both move simultaneously.
    RollDice::new(0.0).apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            board(app).is_some_and(|b| {
                b.phase == BoardPhase::Planning && b.players[0].locked_roll_total() == Some(1)
            })
        })
    });

    // Joiner rolls 2 (meter 0.10) so neither hits junction 3, and both finish the round.
    RollDice::new(0.10).apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1) && apps[1].phase().is_some_and(SessionPhase::is_minigame)
    });

    let b = board(&mut host).unwrap();
    assert_eq!(b.players[0].tile, 1);
    assert_eq!(b.players[1].tile, 2);

    // Finishing the minigame awards bolts and returns to the board for round 2.
    win(&mut host);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| {
                    b.players[0].bolts >= STARTING_BOLTS + minigame_bolts_for_place(1)
                })
        })
    });
}

#[test]
fn board_junction_lets_player_pick_the_shortcut_while_simultaneous() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        1,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::ZERO,
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Host rolls 4 (meter 0.30 -> hits junction 3 with 1 step left); joiner rolls 1 (meter 0.0).
    RollDice::new(0.30).apply(host.0.world_mut());
    RollDice::new(0.0).apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            board(app).is_some_and(|b| {
                b.phase == BoardPhase::ChoosingBranches && b.players[0].needs_branch()
            })
        })
    });

    // Pick branch 1 (Shortcut -> tile 18), then board finishes into the minigame.
    PickBranch(1).apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| board(app).is_some_and(|b| b.players[0].tile == 18))
    });
}

#[test]
fn passing_the_battery_station_with_enough_bolts_claims_a_battery_and_relocates() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        1,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::ZERO,
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        fixed_roll: Some(2),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Board) && board(app).is_some())
    });

    // Place the Power Battery Station on tile 5 and put host on tile 4 with enough bolts.
    {
        let world = host.0.world_mut();
        let mut state = world.query::<&mut BoardState>().single_mut(world).unwrap();
        state.battery_tile = 5;
        state.players[0].tile = 4;
        state.players[0].bolts = BATTERY_COST + 2;
    }

    RollDice::default().apply(host.0.world_mut());
    RollDice::default().apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            board(app).is_some_and(|b| b.players[0].batteries == 1 && b.battery_tile != 5)
        })
    });
}

#[test]
fn a_player_leaving_during_planning_does_not_stall_the_round() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    quick_party(
        &mut host,
        1,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::ZERO,
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        fixed_roll: Some(1),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Host and second joiner lock in; first joiner leaves without rolling -> round advances!
    RollDice::default().apply(host.0.world_mut());
    RollDice::default().apply(second.0.world_mut());
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        board(apps[0])
            .is_some_and(|b| b.players.iter().filter(|p| p.locked_dice.is_some()).count() == 2)
    });

    first.leave();
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        playing_round(apps[0], 1) && apps[2].phase().is_some_and(SessionPhase::is_minigame)
    });
}

#[test]
fn board_items_let_players_overclock_and_shock_rivals_for_a_ko() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        1,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::ZERO,
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        fixed_roll: Some(1),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Give host OverclockDice (with 15 HP left) and joiner a ShockGlove.
    let host_id = {
        let world = host.0.world_mut();
        let mut state = world.query::<&mut BoardState>().single_mut(world).unwrap();
        state.players[0].items = vec![BoardItem::OverclockDice];
        state.players[0].tile = 4;
        state.players[0].hp = 15;
        state.players[1].items = vec![BoardItem::ShockGlove];
        state.players[0].id
    };

    // Host activates OverclockDice and joiner shocks host for 15 HP -> KO! Host respawns at 0.
    let joiner_bolts_before = board(&mut host).unwrap().players[1].bolts;
    UseItem {
        slot: 0,
        target: None,
    }
    .apply(host.0.world_mut());
    UseItem {
        slot: 0,
        target: Some(host_id),
    }
    .apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            board(app).is_some_and(|b| {
                b.players[0].overclocked
                    && b.players[0].tile == 0
                    && b.players[0].hp == MAX_HP
                    && b.players[1].bolts == joiner_bolts_before + KO_BOLT_DROP
            })
        })
    });

    // Both lock in rolls: host gets 1*2 = 2 (tile 2), joiner gets 1 (tile 1).
    RollDice::default().apply(host.0.world_mut());
    RollDice::default().apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 1)
    });
    let b = board(&mut host).unwrap();
    assert_eq!(b.players[0].tile, 2);
    assert_eq!(b.players[1].tile, 1);
}

#[test]
fn planting_an_emp_mine_damages_the_rival_who_steps_on_it() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        1,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::ZERO,
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        fixed_roll: Some(1),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Put host on tile 1 with an EMP Mine, plant it, then both roll 1 (host -> 2, joiner -> 1).
    {
        let world = host.0.world_mut();
        let mut state = world.query::<&mut BoardState>().single_mut(world).unwrap();
        state.players[0].tile = 1;
        state.players[0].items = vec![BoardItem::EmpMine];
    }
    UseItem {
        slot: 0,
        target: None,
    }
    .apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| board(app).is_some_and(|b| b.mines.len() == 1 && b.mines[0].tile == 1))
    });

    RollDice::default().apply(host.0.world_mut());
    RollDice::default().apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            board(app)
                .is_some_and(|b| b.mines.is_empty() && b.players[1].hp == MAX_HP - EMP_MINE_DAMAGE)
        })
    });
}

#[test]
fn simultaneous_tile_clash_and_shrine_storm_damage_players() {
    let (mut host, mut client) = pair();
    quick_party(
        &mut host,
        1,
        &[Minigame::TwoPlayerPong],
        Duration::ZERO,
        Duration::ZERO,
    );
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        fixed_roll: Some(2),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Charge tile 2 with a Shrine Storm; both host and joiner roll 2 onto tile 2:
    // both take BUMP_CLASH_DAMAGE, and host (priority 0) also triggers and clears the Storm.
    {
        let world = host.0.world_mut();
        let mut state = world.query::<&mut BoardState>().single_mut(world).unwrap();
        state.hazard_tiles = vec![2];
    }

    RollDice::default().apply(host.0.world_mut());
    RollDice::default().apply(client.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            board(app).is_some_and(|b| {
                b.hazard_tiles.is_empty()
                    && b.players[0].hp == MAX_HP - BUMP_CLASH_DAMAGE - STORM_TILE_DAMAGE
                    && b.players[1].hp == MAX_HP - BUMP_CLASH_DAMAGE
            })
        })
    });
}

#[test]
fn minigame_vote_lets_players_pick_the_next_round_and_gives_last_place_double_weight() {
    let (mut host, mut client) = pair();
    let pool = [
        Minigame::Racing,
        Minigame::Sumo,
        Minigame::Minigolf,
        Minigame::Shootout,
    ];
    quick_party(&mut host, 1, &pool, Duration::ZERO, Duration::ZERO);
    host.0.world_mut().resource_mut::<PartyRules>().vote = Duration::from_secs(30);
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(30),
        branch_timeout: Duration::from_secs(30),
        fixed_roll: Some(1),
        ..BoardRules::instant()
    });

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Board)
                && board(app).is_some_and(|b| b.phase == BoardPhase::Planning)
        })
    });

    // Put the joiner strictly in last place on the board so they receive the 2x underdog vote.
    let client_id = {
        let world = host.0.world_mut();
        let mut state = world.query::<&mut BoardState>().single_mut(world).unwrap();
        state.players[0].bolts = 18;
        state.players[1].bolts = 4;
        state.players[1].id
    };
    RollDice::default().apply(host.0.world_mut());
    RollDice::default().apply(client.0.world_mut());

    // Both apps enter NextRound with a 3-candidate ballot and the joiner marked as a 2x voter.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::NextRound)
                && party(app).is_some_and(|p| {
                    p.next.is_none()
                        && p.vote.as_ref().is_some_and(|v| {
                            v.candidates.len() == 3 && v.double_voters == [client_id]
                        })
                })
        })
    });
    let candidates = party(&mut host).unwrap().vote.unwrap().candidates;
    assert_ne!(candidates[0], candidates[1]);
    assert_ne!(candidates[1], candidates[2]);
    assert_ne!(candidates[0], candidates[2]);

    // Host votes for candidate 0 (weight 1); joiner votes for candidate 1 (weight 2).
    // Everyone has voted, so the ballot closes immediately and candidate 1 wins 2-1.
    VoteMinigame(0).apply(host.0.world_mut());
    VoteMinigame(1).apply(client.0.world_mut());

    let expected = SessionPhase::Playing(candidates[1]);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.phase() == Some(expected))
    });
}

#[test]
fn a_player_leaving_during_minigame_vote_does_not_stall_the_round() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    let pool = [
        Minigame::Racing,
        Minigame::Sumo,
        Minigame::Minigolf,
        Minigame::Shootout,
    ];
    quick_party(&mut host, 1, &pool, Duration::ZERO, Duration::ZERO);
    host.0.world_mut().resource_mut::<PartyRules>().vote = Duration::from_secs(30);

    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::NextRound)
                && party(app).is_some_and(|p| {
                    p.next.is_none() && p.vote.as_ref().is_some_and(|v| v.candidates.len() == 3)
                })
        })
    });
    let picked = party(&mut host).unwrap().vote.unwrap().candidates[0];

    // Host and second joiner vote for candidate 0; first joiner leaves -> resolves immediately.
    VoteMinigame(0).apply(host.0.world_mut());
    VoteMinigame(0).apply(second.0.world_mut());
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        party(apps[0]).is_some_and(|p| p.vote.as_ref().is_some_and(|v| v.ballots.len() == 2))
    });

    first.leave();
    let expected = SessionPhase::Playing(picked);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps[0].phase() == Some(expected) && apps[2].phase() == Some(expected)
    });
}

/// Have `app` load minigames from now on, like one with a window does. It never finishes, as
/// nothing here loads them, until [`finish_loading`].
fn start_loading(app: &mut TestApp) {
    app.0.init_resource::<PreloadedAssets>();
}

fn finish_loading(app: &mut TestApp) {
    app.0.world_mut().remove_resource::<PreloadedAssets>();
}

/// The names of the players that `app` sees the coming round wait for.
fn waiting_for(app: &mut TestApp) -> Vec<String> {
    let players = app.player_list();
    party(app)
        .filter(Party::is_waiting_for_players)
        .map(|party| {
            let missing = party.loading.missing(&players);
            missing.iter().map(|player| player.name.clone()).collect()
        })
        .unwrap_or_default()
}

/// Start a party of Sumo rounds that wait for `loading` at most.
fn start_sumo_party(host: &mut TestApp, loading: Duration) {
    quick_party(host, 2, &[Minigame::Sumo], Duration::ZERO, Duration::ZERO);
    host.0.world_mut().resource_mut::<PartyRules>().loading = loading;
    StartParty.apply(host.0.world_mut());
}

#[test]
fn a_round_starts_once_everyone_has_loaded_its_minigame() {
    let (mut host, mut client) = pair();
    let joiner = client.player_list()[1].name.clone();
    start_loading(&mut client);
    start_sumo_party(&mut host, Duration::from_secs(60));

    // Everyone sees who the round waits for.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| waiting_for(app) == [joiner.as_str()])
    });
    update_for(&mut [&mut host, &mut client], Duration::from_millis(300));
    assert_eq!(host.phase(), Some(SessionPhase::NextRound));

    finish_loading(&mut client);
    let playing = Some(SessionPhase::Playing(Minigame::Sumo));
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| app.phase() == playing)
    });

    // The next round waits again, this time for the host.
    start_loading(&mut host);
    win(&mut host);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| waiting_for(app).len() == 1)
    });
    assert_ne!(waiting_for(&mut client), [joiner.as_str()]);
    finish_loading(&mut host);
    update_until(&mut [&mut host, &mut client], |apps| {
        playing_round(apps[0], 2)
    });
}

#[test]
fn a_round_starts_without_waiting_forever_for_a_slow_player() {
    let (mut host, mut client) = pair();
    start_loading(&mut client);
    start_sumo_party(&mut host, Duration::from_millis(300));

    update_until(&mut [&mut host, &mut client], |apps| {
        waiting_for(apps[1]).len() == 1
    });
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| playing_round(app, 1))
    });
}

#[test]
fn a_round_stops_waiting_for_a_player_who_leaves() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    start_loading(&mut first);
    start_sumo_party(&mut host, Duration::from_secs(60));
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        waiting_for(apps[2]).len() == 1
    });

    first.leave();
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        playing_round(apps[0], 1) && playing_round(apps[2], 1)
    });
}

#[test]
fn going_back_to_the_lobby_while_waiting_does_not_start_the_round() {
    let (mut host, mut client) = pair();
    start_loading(&mut client);
    start_sumo_party(&mut host, Duration::from_secs(60));
    update_until(&mut [&mut host, &mut client], |apps| {
        waiting_for(apps[0]).len() == 1
    });

    ReturnToLobby.apply(host.0.world_mut());
    finish_loading(&mut client);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(300));
    for app in [&mut host, &mut client] {
        assert_eq!(app.phase(), Some(SessionPhase::Lobby));
        assert!(party(app).is_none());
    }
}
