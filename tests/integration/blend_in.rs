//! Blend In: everyone sees the same crowd without being told who the players in it are, walking,
//! errands and pouncing work on every peer, whoever is caught comes back as someone else, and the
//! round ends with everyone revealed: with enough points, when time is up, or when everyone else
//! leaves.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::blend_in::POINTS_SETTING;
use smocka::minigames::blend_in::errands::{Errand, ErrandDone};
use smocka::minigames::blend_in::figure::{Doing, Figure, FigureState, Person, Revealed, Unmasked};
use smocka::minigames::blend_in::round::{BlendInRules, ScoreEntry, Scoreboard};
use smocka::minigames::blend_in::square::Stop;
use smocka::minigames::blend_in::townsfolk::Townsperson;
use smocka::minigames::outcome::{MinigameResult, Placement};
use smocka::party::PartyRules;
use smocka::session::{SessionPhase, SessionRules};

use crate::common::{TestApp, connected_pair, update_for, update_until, update_until_within};

/// Two places with nothing around them, a short pounce apart.
const HERE: Vec2 = Vec2::new(-2.6, 2.6);
const THERE: Vec2 = Vec2::new(-1.0, 2.6);
/// Somewhere out of everyone's way.
const AWAY: Vec2 = Vec2::new(9.0, -3.0);

fn hosts(id: PeerId) -> bool {
    matches!(id, PeerId::Local(_))
}

fn joiners(id: PeerId) -> bool {
    !hosts(id)
}

/// No countdown and nobody else on the square, for tests that put people where they need them.
fn quiet_rules() -> BlendInRules {
    BlendInRules {
        countdown: Duration::ZERO,
        crowd: Some(0),
        ..default()
    }
}

fn count<C: Component>(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world.query::<&C>().iter(world).count()
}

/// The number of `is_owner`'s figure, which only the host knows, unless they're out.
fn number(host: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<u16> {
    let world = host.0.world_mut();
    world
        .query_filtered::<(&Figure, &Person), Without<Unmasked>>()
        .iter(world)
        .find(|(_, person)| is_owner(person.0.player))
        .map(|(figure, _)| figure.number)
}

/// Figure `number` as `app` sees it.
fn figure(app: &mut TestApp, number: u16) -> Option<FigureState> {
    let world = app.0.world_mut();
    world
        .query::<(&Figure, &FigureState)>()
        .iter(world)
        .find(|(figure, _)| figure.number == number)
        .map(|(_, state)| *state)
}

/// Have the host put figure `number` at `place`, facing `way`.
fn put(host: &mut TestApp, number: u16, place: Vec2, way: Vec2) {
    let world = host.0.world_mut();
    for (figure, mut state) in world.query::<(&Figure, &mut FigureState)>().iter_mut(world) {
        if figure.number == number {
            *state = FigureState::standing_at(place, way);
        }
    }
}

fn entry(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> ScoreEntry {
    let world = app.0.world_mut();
    let board = world.query::<&Scoreboard>().single(world).unwrap();
    let entry = board.0.iter().find(|entry| is_owner(entry.known.player));
    entry.unwrap().clone()
}

fn press(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
}

/// Start Blend In from the lobby, and wait until both see everyone.
fn start(host: &mut TestApp, client: &mut TestApp, rules: BlendInRules) {
    let people = 2 + rules.crowd.expect("tests say how many townsfolk there are");
    host.0.world_mut().insert_resource(rules);
    let slow = Duration::from_secs(15);
    update_until_within(&mut [host, client], slow, |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::BlendIn);
    update_until_within(&mut [host, client], slow, |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::BlendIn))
                && count::<FigureState>(app) == people
                && count::<Scoreboard>(app) == 1
        })
    });
}

fn blend_in_pair(rules: BlendInRules) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    start(&mut host, &mut client, rules);
    (host, client)
}

/// Put the joiner a pounce away from figure `target` with nobody else around, once the joiner sees
/// that too.
fn face(host: &mut TestApp, client: &mut TestApp, target: u16) {
    let joiner = number(host, joiners).unwrap();
    put(host, joiner, HERE, Vec2::X);
    put(host, target, THERE, Vec2::X);
    update_until(&mut [host, client], |apps| {
        let near = |state: Option<FigureState>, place: Vec2| {
            state.is_some_and(|state| state.position.distance(place) < 0.1)
        };
        near(figure(apps[1], joiner), HERE) && near(figure(apps[1], target), THERE)
    });
}

/// Wait for the results on both, and return them as the joiner sees them.
fn results(host: &mut TestApp, client: &mut TestApp) -> (String, Vec<Placement>) {
    let limit = Duration::from_secs(10);
    update_until_within(&mut [host, client], limit, |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Results) && count::<MinigameResult>(app) == 1
        })
    });
    let world = client.0.world_mut();
    let result = world.query::<&MinigameResult>().single(world).unwrap();
    (result.summary.clone(), result.placements.clone())
}

#[test]
fn parties_include_blend_in_by_default() {
    assert!(PartyRules::default().games.contains(&Minigame::BlendIn));
}

#[test]
fn a_joiner_sees_the_whole_crowd_but_is_not_told_who_is_who() {
    let (mut host, mut client) = blend_in_pair(BlendInRules {
        crowd: Some(10),
        ..quiet_rules()
    });
    update_until(&mut [&mut host, &mut client], |apps| {
        count::<Errand>(apps[1]) > 0
    });
    assert_eq!(count::<Person>(&mut host), 2);
    assert_eq!(count::<Townsperson>(&mut host), 10);
    assert_eq!(count::<Errand>(&mut host), 2);

    // Nothing a modified game could show its player gives anyone away.
    assert_eq!(count::<Person>(&mut client), 0);
    assert_eq!(count::<Townsperson>(&mut client), 0);
    let own = number(&mut host, joiners).unwrap();
    let world = client.0.world_mut();
    let errands: Vec<PeerId> = world
        .query::<&Errand>()
        .iter(world)
        .map(|errand| errand.player)
        .collect();
    assert!(errands.len() == 1 && joiners(errands[0]), "{errands:?}");

    // Everyone but its own figure is made of the same components.
    let names = |world: &World, entity: Entity| {
        let mut names: Vec<String> = world
            .inspect_entity(entity)
            .unwrap()
            .map(|(_, component)| component.name().to_string())
            .collect();
        names.sort();
        names
    };
    let figures: Vec<(Entity, u16)> = world
        .query::<(Entity, &Figure)>()
        .iter(world)
        .map(|(entity, figure)| (entity, figure.number))
        .collect();
    let others: Vec<Vec<String>> = figures
        .iter()
        .filter(|(_, number)| *number != own)
        .map(|(entity, _)| names(world, *entity))
        .collect();
    assert_eq!(others.len(), 11);
    for other in &others {
        assert_eq!(*other, others[0]);
    }
    let predicted: Vec<u16> = world
        .query_filtered::<&Figure, With<Predicted>>()
        .iter(world)
        .map(|figure| figure.number)
        .collect();
    assert_eq!(predicted, [own]);
    let mut interpolated = world.query_filtered::<&Figure, With<Interpolated>>();
    assert_eq!(interpolated.iter(world).count(), 11);
}

#[test]
fn people_wait_for_the_countdown_and_then_walk_on_every_peer() {
    let (mut host, mut client) = blend_in_pair(BlendInRules {
        countdown: Duration::from_millis(2000),
        ..quiet_rules()
    });
    let joiner = number(&mut host, joiners).unwrap();
    // Everyone starts at a random place, which may be in the way.
    let other = number(&mut host, hosts).unwrap();
    put(&mut host, other, AWAY, Vec2::X);
    put(&mut host, joiner, HERE, Vec2::X);
    update_until(&mut [&mut host, &mut client], |apps| {
        figure(apps[1], joiner).is_some_and(|state| state.position == HERE)
    });
    press(&mut client, KeyCode::KeyD);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(350));
    for app in [&mut host, &mut client] {
        assert_eq!(figure(app, joiner).unwrap().position, HERE);
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let state = figure(app, joiner).unwrap();
            state.position.x > HERE.x + 1.0 && (state.position.y - HERE.y).abs() < 0.05
        })
    });
}

#[test]
fn standing_at_a_stop_runs_an_errand_and_rings_a_bell_for_everyone() {
    let (mut host, mut client) = blend_in_pair(quiet_rules());
    let errand = |host: &mut TestApp| -> Stop {
        let world = host.0.world_mut();
        let mut errands = world.query::<&Errand>();
        let mut own = errands.iter(world).filter(|it| joiners(it.player));
        own.next().unwrap().stop
    };
    let stop = errand(&mut host);
    let (joiner, other) = (number(&mut host, joiners), number(&mut host, hosts));
    put(&mut host, other.unwrap(), HERE, Vec2::X);
    let spot = stop.random_spot(&mut rand::rng());
    put(&mut host, joiner.unwrap(), spot, Vec2::Y);
    assert_eq!(count::<ErrandDone>(&mut client), 0);

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| count::<ErrandDone>(app) == 1)
    });
    let world = client.0.world_mut();
    let done = world.query::<&ErrandDone>().single(world).unwrap();
    assert_eq!(done.stop, stop);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| entry(app, joiners).points == 1)
    });
    for app in [&mut host, &mut client] {
        assert_eq!(entry(app, joiners).errands, 1);
        assert_eq!(entry(app, hosts).points, 0);
    }
    assert_ne!(errand(&mut host), stop, "the next one is somewhere else");
    // The bell doesn't stay.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| count::<ErrandDone>(app) == 0)
    });
}

#[test]
fn catching_a_player_scores_and_they_come_back_as_someone_else() {
    let (mut host, mut client) = blend_in_pair(BlendInRules {
        out_time: Duration::from_millis(300),
        arrival_interval: Duration::from_millis(500),
        ..quiet_rules()
    });
    let caught = number(&mut host, hosts).unwrap();
    face(&mut host, &mut client, caught);
    press(&mut client, KeyCode::Space);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| count::<Unmasked>(app) == 1)
    });
    let world = client.0.world_mut();
    let unmasked = world.query::<&Unmasked>().single(world).unwrap();
    assert!(unmasked.was.as_ref().is_some_and(|was| hosts(was.player)));
    assert!(joiners(unmasked.by.player));
    assert!(unmasked.way.x > 0.9, "{}", unmasked.way);

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let (by, was) = (entry(app, joiners), entry(app, hosts));
            by.points == 2 && by.catches == 1 && was.points == 0 && was.caught == 1
        })
    });
    // Back through a gate, and nothing says it's them.
    update_until(&mut [&mut host, &mut client], |apps| {
        number(apps[0], hosts).is_some()
    });
    let back = number(&mut host, hosts).unwrap();
    assert_ne!(back, caught);
    update_until(&mut [&mut host, &mut client], |apps| {
        figure(apps[1], back).is_some() && figure(apps[1], caught).is_none()
    });
    assert_eq!(count::<Person>(&mut client), 0);
}

#[test]
fn pouncing_on_a_local_costs_a_point_and_leaves_the_pouncer_seeing_stars() {
    let (mut host, mut client) = blend_in_pair(BlendInRules {
        crowd: Some(1),
        ..quiet_rules()
    });
    let world = host.0.world_mut();
    let local = world
        .query_filtered::<&Figure, With<Townsperson>>()
        .single(world)
        .unwrap()
        .number;
    for mut board in world.query::<&mut Scoreboard>().iter_mut(world) {
        for entry in &mut board.0 {
            entry.points = 2;
        }
    }
    let (joiner, other) = (number(&mut host, joiners), number(&mut host, hosts));
    put(&mut host, other.unwrap(), AWAY, Vec2::X);
    let joiner = joiner.unwrap();
    put(&mut host, joiner, HERE, Vec2::X);
    // Locals don't stand still for long, so keep putting this one back.
    update_until(&mut [&mut host, &mut client], |apps| {
        put(apps[0], local, THERE, Vec2::X);
        let near = |state: Option<FigureState>, place: Vec2| {
            state.is_some_and(|state| state.position.distance(place) < 0.1)
        };
        near(figure(apps[1], joiner), HERE) && near(figure(apps[1], local), THERE)
    });
    press(&mut client, KeyCode::Space);
    update_until(&mut [&mut host, &mut client], |apps| {
        if count::<Unmasked>(apps[0]) == 0 {
            put(apps[0], local, THERE, Vec2::X);
        }
        apps.iter_mut().all(|app| {
            let dazed =
                figure(app, joiner).is_some_and(|state| matches!(state.doing, Doing::Dazed { .. }));
            dazed && count::<Unmasked>(app) == 1
        })
    });
    let world = client.0.world_mut();
    let unmasked = world.query::<&Unmasked>().single(world).unwrap();
    assert_eq!(unmasked.was, None);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let entry = entry(app, joiners);
            entry.points == 1 && entry.blunders == 1
        })
    });
}

#[test]
fn enough_points_win_and_everyone_is_revealed() {
    let (mut host, mut client, _) = connected_pair();
    host.set_setting(POINTS_SETTING, 3);
    // Other tests skip it, but this is when everyone sees who was who.
    host.0
        .world_mut()
        .resource_mut::<SessionRules>()
        .winning_moment = Duration::from_millis(800);
    start(&mut host, &mut client, quiet_rules());
    let world = host.0.world_mut();
    for mut board in world.query::<&mut Scoreboard>().iter_mut(world) {
        for entry in &mut board.0 {
            entry.points = if joiners(entry.known.player) { 3 } else { 2 };
        }
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        count::<Revealed>(apps[1]) == 2
    });
    let (summary, placements) = results(&mut host, &mut client);
    assert_eq!(summary, "First to 3 points");
    let places: Vec<(bool, usize)> = placements
        .iter()
        .map(|it| (joiners(it.player), it.place as usize))
        .collect();
    assert_eq!(places, [(true, 1), (false, 2)]);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| count::<Figure>(app) + count::<Errand>(app) == 0)
    });
}

#[test]
fn time_runs_out() {
    let (mut host, mut client) = blend_in_pair(BlendInRules {
        time_limit: Duration::from_millis(400),
        ..quiet_rules()
    });
    let (summary, placements) = results(&mut host, &mut client);
    assert_eq!(summary, "Time's up");
    // Nobody did anything.
    assert!(placements.iter().all(|placement| placement.place == 1));
}

#[test]
fn the_round_is_abandoned_when_everyone_else_leaves() {
    let (mut host, mut client) = blend_in_pair(quiet_rules());
    client.disconnect();
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| apps[0].phase() == Some(SessionPhase::Lobby),
    );
    assert_eq!(count::<Figure>(&mut host), 0);
}
