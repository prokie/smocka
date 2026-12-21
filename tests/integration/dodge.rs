//! Dodge: every player gets a dodger, running and jumping work on every peer, hazards the host
//! launches reach joiners and hit them on both sides alike, and the round ends with a winner, when
//! time is up, or when everyone else leaves.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{Interpolated, LocalTimeline, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::dodge::config::{GRAVITY, HazardChoice, JUMP_SPEED, SAFE_AFTER_HIT};
use smocka::minigames::dodge::dodger::{Dodger, DodgerKnockedOut, DodgerState, Hearts};
use smocka::minigames::dodge::hazards::{Bomb, Cannonball, Lasers, cannon_position};
use smocka::minigames::dodge::launcher::spawn_hazard;
use smocka::minigames::dodge::round::DodgeRules;
use smocka::minigames::dodge::{HAZARDS_SETTING, HEARTS_SETTING};
use smocka::minigames::outcome::{MinigameResult, Placement};
use smocka::network::LagPreset;
use smocka::party::PartyRules;
use smocka::session::SessionPhase;

use crate::common::{
    TestApp, connected_pair, lagged_pair, update_for, update_until, update_until_within,
};

/// Ticks between launching a hazard and it firing or landing, in tests that launch their own:
/// long enough to reach the joiner.
const WARNING: i32 = 40;

fn hosts(id: PeerId) -> bool {
    matches!(id, PeerId::Local(_))
}

fn joiners(id: PeerId) -> bool {
    !hosts(id)
}

/// No countdown, and no hazards but those a test launches.
fn quiet_rules() -> DodgeRules {
    DodgeRules {
        countdown: Duration::ZERO,
        hazards: false,
        ..default()
    }
}

/// `is_owner`'s dodger as `app` sees it.
fn dodger(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<(DodgerState, Hearts)> {
    let world = app.0.world_mut();
    world
        .query::<(&Dodger, &DodgerState, &Hearts)>()
        .iter(world)
        .find(|(dodger, _, _)| is_owner(dodger.owner))
        .map(|(_, state, hearts)| (*state, *hearts))
}

fn hearts(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<u32> {
    dodger(app, is_owner).map(|(_, hearts)| hearts.left)
}

fn count<C: Component>(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world.query::<&C>().iter(world).count()
}

fn hold(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
}

/// Have the host drop a bomb right on `is_owner`'s dodger.
fn bomb(host: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) {
    let (state, _) = dodger(host, is_owner).expect("a dodger to hit");
    let world = host.0.world_mut();
    let lands_at = world.resource::<LocalTimeline>().tick() + WARNING;
    let target = state.ground();
    spawn_hazard(&mut world.commands(), Bomb { target, lands_at });
    world.flush();
}

/// Start Dodge from the lobby, and wait until both see both dodgers.
fn start(host: &mut TestApp, client: &mut TestApp, rules: DodgeRules) {
    host.0.world_mut().insert_resource(rules);
    let slow = Duration::from_secs(15);
    update_until_within(&mut [host, client], slow, |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Dodge);
    update_until_within(&mut [host, client], slow, |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Dodge))
                && dodger(app, hosts).is_some()
                && dodger(app, joiners).is_some()
        })
    });
}

fn dodge_pair(rules: DodgeRules) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    start(&mut host, &mut client, rules);
    (host, client)
}

/// Wait for the results on both, and return them as the joiner sees them.
fn results(host: &mut TestApp, client: &mut TestApp) -> Vec<Placement> {
    let limit = Duration::from_secs(10);
    update_until_within(&mut [host, client], limit, |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Results) && count::<MinigameResult>(app) == 1
        })
    });
    let world = client.0.world_mut();
    let result = world.query::<&MinigameResult>().single(world).unwrap();
    result.placements.clone()
}

#[test]
fn parties_include_dodge_by_default() {
    assert!(PartyRules::default().games.contains(&Minigame::Dodge));
}

#[test]
fn joiners_predict_their_own_dodger_and_interpolate_the_others() {
    let (_host, mut client) = dodge_pair(quiet_rules());
    let world = client.0.world_mut();
    let seen: Vec<_> = world
        .query::<(&Dodger, Has<Predicted>, Has<Interpolated>)>()
        .iter(world)
        .map(|(dodger, predicted, interpolated)| (hosts(dodger.owner), predicted, interpolated))
        .collect();
    assert_eq!(seen.len(), 2);
    assert!(seen.contains(&(true, false, true)), "{seen:?}");
    assert!(seen.contains(&(false, true, false)), "{seen:?}");
}

#[test]
fn dodgers_wait_for_the_countdown_then_run_and_jump_on_every_peer() {
    let (mut host, mut client) = dodge_pair(DodgeRules {
        countdown: Duration::from_millis(900),
        ..quiet_rules()
    });
    let (before, _) = dodger(&mut host, joiners).unwrap();
    hold(&mut client, KeyCode::KeyD);
    hold(&mut client, KeyCode::Space);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(400));
    for app in [&mut host, &mut client] {
        assert_eq!(dodger(app, joiners).unwrap().0.position, before.position);
    }

    let mut highest = [0.0_f32; 2];
    update_until(&mut [&mut host, &mut client], |apps| {
        let mut ran = true;
        for (app, highest) in apps.iter_mut().zip(&mut highest) {
            let (state, _) = dodger(app, joiners).unwrap();
            *highest = highest.max(state.position.y);
            ran &= state.position.x > before.position.x + 1.0;
        }
        ran && highest.iter().all(|height| *height > 1.0)
    });
}

#[test]
fn a_bomb_costs_a_heart_once_on_both_sides_and_throws_the_dodger() {
    let (mut host, mut client) = dodge_pair(quiet_rules());
    bomb(&mut host, joiners);
    // It reaches the joiner before it lands.
    update_until(&mut [&mut host, &mut client], |apps| {
        count::<Bomb>(apps[1]) == 1
    });
    assert_eq!(hearts(&mut client, joiners), Some(3));

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            dodger(app, joiners)
                .is_some_and(|(state, hearts)| hearts.left == 2 && state.position.y > 0.1)
        })
    });
    // Another one right away does nothing: it can't be hit again yet.
    bomb(&mut host, joiners);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(600));
    for app in [&mut host, &mut client] {
        assert_eq!(hearts(app, joiners), Some(2));
        assert_eq!(hearts(app, hosts), Some(3), "nowhere near it");
    }
}

#[test]
fn jumping_clears_a_cannonball_that_hits_whoever_stands_in_its_lane() {
    let (mut host, mut client) = dodge_pair(quiet_rules());
    // Fired from the side, so it crosses the spot without the hub in the way.
    let fire = |host: &mut TestApp| {
        let (state, _) = dodger(host, joiners).unwrap();
        let from = |cannon: u8| cannon_position(cannon).distance(state.ground());
        let cannon = (0..8)
            .filter(|cannon| from(*cannon) > 5.0)
            .min_by(|a, b| from(*a).total_cmp(&from(*b)))
            .unwrap();
        let speed = 10.0;
        let world = host.0.world_mut();
        let fires_at = world.resource::<LocalTimeline>().tick() + WARNING;
        let direction = (state.ground() - cannon_position(cannon)).to_angle();
        let ball = Cannonball {
            cannon,
            direction,
            speed,
            fires_at,
        };
        spawn_hazard(&mut world.commands(), ball);
        world.flush();
        // The tick it passes the dodger on.
        fires_at + (from(cannon) / speed * 128.0) as i32
    };

    let passes = fire(&mut host);
    // Jump so it's at its highest as the ball passes under it. The joiner runs ahead of the host.
    let jump_at = passes - (JUMP_SPEED / GRAVITY * 128.0) as u32;
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[1].0.world().resource::<LocalTimeline>().tick() >= jump_at
    });
    hold(&mut client, KeyCode::Space);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].0.world().resource::<LocalTimeline>().tick() >= passes + 40
    });
    for app in [&mut host, &mut client] {
        assert_eq!(hearts(app, joiners), Some(3), "jumped over it");
    }

    // Standing there, the next one hits.
    fire(&mut host);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| hearts(app, joiners) == Some(2))
    });
}

#[derive(Resource, Default)]
struct KnockoutsSeen(u32);

#[test]
fn losing_the_last_heart_knocks_out_and_the_last_one_standing_wins() {
    let (mut host, mut client, _) = connected_pair();
    for app in [&mut host, &mut client] {
        app.0.init_resource::<KnockoutsSeen>();
        app.0
            .add_observer(|_: On<DodgerKnockedOut>, mut seen: ResMut<KnockoutsSeen>| seen.0 += 1);
    }
    host.set_setting(HEARTS_SETTING, 1);
    start(&mut host, &mut client, quiet_rules());
    assert_eq!(hearts(&mut client, joiners), Some(1));
    bomb(&mut host, joiners);

    let placements = results(&mut host, &mut client);
    assert_eq!(placements.len(), 2);
    assert!(hosts(placements[0].player) && placements[0].place == 1);
    assert!(joiners(placements[1].player) && placements[1].place == 2);
    for app in [&mut host, &mut client] {
        assert_eq!(app.0.world().resource::<KnockoutsSeen>().0, 1);
    }
    // Everything is cleared away.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| count::<Dodger>(app) + count::<Bomb>(app) == 0)
    });
}

#[test]
fn when_time_is_up_the_most_hearts_win() {
    let (mut host, mut client) = dodge_pair(DodgeRules {
        time_limit: Duration::from_millis(1200),
        ..quiet_rules()
    });
    bomb(&mut host, hosts);
    let placements = results(&mut host, &mut client);
    let described: Vec<(bool, u32, &str)> = placements
        .iter()
        .map(|placement| {
            (
                hosts(placement.player),
                placement.place,
                placement.note.as_str(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [(false, 1, "3 hearts left"), (true, 2, "2 hearts left")]
    );
}

#[test]
fn a_round_with_nobody_left_to_play_against_is_abandoned() {
    let (mut host, mut client) = dodge_pair(quiet_rules());
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
    });
}

#[test]
fn only_the_picked_hazards_come_and_they_reach_the_joiner() {
    let rules = DodgeRules {
        hazards: true,
        ..quiet_rules()
    };
    for (hazards, expected) in [
        (HazardChoice::Lasers, (1, false, false)),
        (HazardChoice::Cannons, (0, true, false)),
        (HazardChoice::Bombs, (0, false, true)),
    ] {
        let (mut host, mut client, _) = connected_pair();
        host.set_setting(HAZARDS_SETTING, hazards as u32);
        start(&mut host, &mut client, rules);
        let (mut balls, mut bombs) = (false, false);
        let seen_by = |app: &mut TestApp, balls: &mut bool, bombs: &mut bool| {
            *balls |= count::<Cannonball>(app) > 0;
            *bombs |= count::<Bomb>(app) > 0;
        };
        // The first ones are launched a second in.
        update_until(&mut [&mut host, &mut client], |apps| {
            seen_by(apps[1], &mut balls, &mut bombs);
            (balls, bombs) == (expected.1, expected.2)
        });
        update_for(&mut [&mut host, &mut client], Duration::from_millis(1300));
        seen_by(&mut client, &mut balls, &mut bombs);
        assert_eq!(
            (count::<Lasers>(&mut client), balls, bombs),
            expected,
            "{hazards:?}"
        );
    }
}

#[test]
fn a_late_joiner_watches() {
    let (mut host, mut client, addr) = connected_pair();
    start(&mut host, &mut client, quiet_rules());
    let mut late = TestApp::join(addr);
    update_until(&mut [&mut host, &mut client, &mut late], |apps| {
        apps[2].phase() == Some(SessionPhase::Playing(Minigame::Dodge))
            && dodger(apps[2], hosts).is_some()
            && count::<Dodger>(apps[2]) == 2
    });
    assert_eq!(count::<Predicted>(&mut late), 0, "none of them is theirs");
    // Pressing keys does nothing, and the round goes on for the others.
    hold(&mut late, KeyCode::Space);
    bomb(&mut host, joiners);
    update_until(&mut [&mut host, &mut client, &mut late], |apps| {
        apps.iter_mut().all(|app| hearts(app, joiners) == Some(2))
    });
}

#[test]
fn hits_are_agreed_on_over_a_slow_connection() {
    let (mut host, mut client) = lagged_pair(LagPreset::Average);
    start(&mut host, &mut client, quiet_rules());
    update_for(&mut [&mut host, &mut client], Duration::from_millis(500));
    let (state, _) = dodger(&mut host, joiners).unwrap();
    let world = host.0.world_mut();
    // As much warning as at the hardest.
    let lands_at = world.resource::<LocalTimeline>().tick() + 134;
    let target = state.ground();
    spawn_hazard(&mut world.commands(), Bomb { target, lands_at });
    world.flush();

    // The joiner predicts the hit on the tick it lands, before the host could have told it.
    let limit = Duration::from_secs(5);
    let mut host_when_predicted = None;
    update_until_within(&mut [&mut host, &mut client], limit, |apps| {
        if hearts(apps[1], joiners) == Some(2) && host_when_predicted.is_none() {
            host_when_predicted = hearts(apps[0], joiners);
        }
        apps.iter_mut().all(|app| hearts(app, joiners) == Some(2))
    });
    assert_eq!(host_when_predicted, Some(3), "the joiner saw it first");
    // And it stays so.
    let settled = SAFE_AFTER_HIT / 2;
    update_for(&mut [&mut host, &mut client], settled);
    assert_eq!(hearts(&mut client, joiners), Some(2));
    let [(on_host, _), (on_joiner, _)] =
        [&mut host, &mut client].map(|app| dodger(app, joiners).unwrap());
    let apart = on_host.position.distance(on_joiner.position);
    assert!(apart < 0.05, "{apart} m apart after the throw");
}
