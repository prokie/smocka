//! Bots: the host adds and removes them in the lobby, they make room for people, leave with the
//! host, and play minigames and whole parties.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use lightyear::prelude::PeerId;
use smocka::app_state::AppState;
use smocka::bots::{Bots, BotsAtStart, BrainPlugin, ChangeBots, MAX_SEATS, SOLO_BOTS};
use smocka::minigames::Minigame;
use smocka::minigames::outcome::MinigameEnded;
use smocka::minigames::sumo::wrestler::{SumoWrestler, SumoWrestlerState};
use smocka::network::{
    HostSoloSession, LanDiscoveryConfig, LanHostBeacon, RelayConfig, RelayRoomStatus,
};
use smocka::party::{BoardRules, Party, PartyRules, StartParty};
use smocka::session::{SessionPhase, SessionRules};

use crate::common::{TestApp, silent_addr, update_for, update_until, update_until_within};

/// How long bots get to join: each starts a whole app, and other tests keep the machine busy.
const JOINING: Duration = Duration::from_secs(20);

fn change_bots(host: &mut TestApp, change: i32) {
    ChangeBots(change).apply(host.0.world_mut());
}

fn bots(host: &TestApp) -> usize {
    host.0.world().resource::<Bots>().count()
}

/// How many players are bots, as far as the host knows.
fn bots_in(host: &mut TestApp) -> usize {
    let players = host.player_list();
    let bots = host.0.world().resource::<Bots>();
    players
        .iter()
        .filter(|player| bots.contains(player))
        .count()
}

/// A host in the lobby with `count` bots.
fn host_with_bots(count: usize) -> TestApp {
    let mut host = TestApp::host();
    update_until(&mut [&mut host], |apps| apps[0].players() == 1);
    change_bots(&mut host, count as i32);
    update_until_within(&mut [&mut host], JOINING, |apps| {
        bots_in(apps[0]) == count && apps[0].players() == count + 1
    });
    host
}

#[test]
fn the_host_adds_bots_and_takes_them_away_again() {
    let mut host = host_with_bots(3);
    let names: Vec<String> = host.player_list().into_iter().map(|p| p.name).collect();
    assert!(
        names[1..].iter().all(|name| name.starts_with("Bot ")),
        "{names:?}"
    );
    let last = host.player_list().last().unwrap().number;

    change_bots(&mut host, -2);
    assert_eq!(bots(&host), 1);
    update_until(&mut [&mut host], |apps| apps[0].players() == 2);
    assert_eq!(host.departures().len(), 2);
    assert!(last > 0);

    // Taking away more than there are leaves just the host.
    change_bots(&mut host, -5);
    update_until(&mut [&mut host], |apps| apps[0].players() == 1);
    assert_eq!(bots(&host), 0);
}

#[test]
fn bots_fill_every_seat_at_most_and_make_room_for_people() {
    let mut host = TestApp::new();
    host.0.world_mut().insert_resource(BotsAtStart(5));
    let addr = host.start_hosting();
    update_until_within(&mut [&mut host], JOINING, |apps| bots_in(apps[0]) == 5);
    change_bots(&mut host, 20);
    assert_eq!(bots(&host), MAX_SEATS - 1);
    update_until_within(&mut [&mut host], JOINING, |apps| {
        apps[0].players() == MAX_SEATS
    });

    let mut guest = TestApp::join_as(addr, "Ada");
    update_until_within(&mut [&mut host, &mut guest], JOINING, |apps| {
        apps[0].players() == MAX_SEATS
            && bots(apps[0]) == MAX_SEATS - 2
            && apps[1].players() == MAX_SEATS
    });
    assert!(host.player_named("Ada").is_some());
}

#[test]
fn only_the_host_can_add_bots_and_they_leave_with_it() {
    let mut host = host_with_bots(1);
    let addr = host.host_addr();
    let mut guest = TestApp::join(addr);
    update_until(&mut [&mut host, &mut guest], |apps| apps[1].players() == 3);
    change_bots(&mut guest, 1);
    assert_eq!(bots(&guest), 0);
    update_for(&mut [&mut host, &mut guest], Duration::from_millis(500));
    assert_eq!(host.players(), 3);

    host.leave();
    update_until(&mut [&mut host], |apps| {
        apps[0].app_state() == AppState::MainMenu
    });
    assert_eq!(bots(&host), 0);

    // A new session starts without them.
    host.start_hosting();
    update_until(&mut [&mut host], |apps| apps[0].players() == 1);
    update_for(&mut [&mut host], Duration::from_millis(500));
    assert_eq!((host.players(), bots(&host)), (1, 0));
}

#[test]
fn a_solo_session_has_bots_to_play_with_and_nobody_else_can_find_it() {
    let mut host = TestApp::new();
    // Room codes and LAN discovery are on, as in the real game.
    let (relay, relay_addr) = silent_addr();
    relay.set_nonblocking(true).unwrap();
    let world = host.0.world_mut();
    world.insert_resource(RelayConfig::with_addr(relay_addr));
    world.insert_resource(LanDiscoveryConfig::loopback_host());
    HostSoloSession.apply(world).unwrap();
    update_until_within(&mut [&mut host], JOINING, |apps| {
        bots_in(apps[0]) == SOLO_BOTS && apps[0].players() == SOLO_BOTS + 1
    });

    let asked_relay = || relay.recv_from(&mut [0; 1500]).is_ok();
    let announced = |host: &TestApp| host.0.world().contains_resource::<LanHostBeacon>();
    let room = |host: &TestApp| host.0.world().resource::<RelayRoomStatus>().clone();
    assert!(host.host_addr().ip().is_loopback());
    assert!(!announced(&host));
    assert!(!asked_relay());
    assert!(matches!(room(&host), RelayRoomStatus::Idle));

    host.start_minigame(Minigame::Sumo);
    update_until(&mut [&mut host], |apps| {
        wrestlers(apps[0]).len() == SOLO_BOTS + 1
    });

    // Hosting for others afterwards is open to them again, and starts without bots.
    host.leave();
    update_until(&mut [&mut host], |apps| {
        apps[0].app_state() == AppState::MainMenu
    });
    host.start_hosting();
    update_until(&mut [&mut host], |apps| {
        apps[0].players() == 1 && announced(apps[0]) && asked_relay()
    });
    assert!(matches!(room(&host), RelayRoomStatus::Connecting));
    assert_eq!(bots(&host), 0);
}

/// Where every wrestler is, as the host has it.
fn wrestlers(host: &mut TestApp) -> HashMap<PeerId, Vec2> {
    let world = host.0.world_mut();
    world
        .query::<(&SumoWrestler, &SumoWrestlerState)>()
        .iter(world)
        .map(|(wrestler, state)| (wrestler.owner, state.position))
        .collect()
}

#[test]
fn bots_move_in_a_minigame_while_a_player_without_a_brain_stands_still() {
    let mut host = host_with_bots(2);
    host.start_minigame(Minigame::Sumo);
    update_until(&mut [&mut host], |apps| wrestlers(apps[0]).len() == 3);
    let start = wrestlers(&mut host);
    let me = host.player_list()[0].id;
    let mut idle = Vec::new();
    update_until_within(&mut [&mut host], Duration::from_secs(20), |apps| {
        let now = wrestlers(apps[0]);
        let moved = |id: PeerId| now.get(&id).map(|at| at.distance(start[&id]));
        idle.extend(moved(me));
        start
            .keys()
            .filter(|id| **id != me)
            .all(|id| moved(*id).is_none_or(|moved| moved > 20.0))
    });
    // Nobody has reached the host's own wrestler yet as the first moves are made.
    assert!(idle[0] < 1.0, "{idle:?}");
}

/// An app that plays by itself, as with `--headless`. If it hosts, its parties are one round of
/// `game`, with no time spent on the board.
fn self_playing(game: Minigame) -> TestApp {
    let mut host = TestApp::with_plugins(BrainPlugin);
    let world = host.0.world_mut();
    world.insert_resource(PartyRules {
        rounds: 1,
        games: vec![game],
        ..default()
    });
    world.insert_resource(BoardRules::instant());
    host
}

#[test]
fn a_headless_host_with_bots_starts_a_party_and_plays_it_to_the_end() {
    let mut host = self_playing(Minigame::Sumo);
    host.0.world_mut().insert_resource(BotsAtStart(2));
    host.start_hosting();
    let mut phases: Vec<SessionPhase> = Vec::new();
    update_until_within(&mut [&mut host], Duration::from_secs(90), |apps| {
        if let Some(phase) = apps[0].phase()
            && phases.last() != Some(&phase)
        {
            phases.push(phase);
        }
        phases.len() > 1 && phases.last() == Some(&SessionPhase::Lobby)
    });
    assert!(
        phases.contains(&SessionPhase::Playing(Minigame::Sumo)),
        "{phases:?}"
    );
    assert!(phases.contains(&SessionPhase::PartyOver), "{phases:?}");
}

/// Takes minutes, so it only runs when asked to:
/// `cargo test --test integration -- --ignored --nocapture bots_play_every_minigame`.
#[test]
#[ignore = "plays every minigame in real time, which takes minutes"]
fn bots_play_every_minigame_to_the_end() {
    std::thread::scope(|scope| {
        for game in Minigame::ALL {
            scope.spawn(move || {
                let mut host = self_playing(game);
                host.0.insert_resource(SessionRules {
                    winning_moment: Duration::ZERO,
                    results: Duration::ZERO,
                });
                host.0.add_observer(move |ended: On<MinigameEnded>| {
                    println!("{game:?}: {:?}", ended.event());
                });
                host.start_hosting();
                update_until(&mut [&mut host], |apps| apps[0].players() == 1);
                change_bots(&mut host, 3);
                update_until_within(&mut [&mut host], JOINING, |apps| apps[0].players() == 4);
                let started = Instant::now();
                StartParty.apply(host.0.world_mut());
                update_until_within(&mut [&mut host], Duration::from_secs(500), |apps| {
                    let world = apps[0].0.world_mut();
                    let over = world.query::<&Party>().iter(world).any(Party::is_over);
                    over || started.elapsed() > Duration::from_secs(5)
                        && apps[0].phase() == Some(SessionPhase::Lobby)
                });
                println!("{game:?} took {:.0} s", started.elapsed().as_secs_f32());
            });
        }
    });
}
