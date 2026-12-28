//! Sumo: every player gets a wrestler on the round *dohyō*, moving and clashing work on every
//! peer, shoving a rival out of the ring (or letting the shrinking ring claim them) wins the
//! round, and leaving abandons it cleanly.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::settings::{ChangeSetting, PublishedSettings};
use smocka::minigames::sumo::ROUNDS_SETTING;
use smocka::minigames::sumo::config::{INITIAL_RADIUS, MAX_SPEED, SPAWN_RADIUS};
use smocka::minigames::sumo::cushions::{Cushion, CushionAim, CushionThrower};
use smocka::minigames::sumo::round::{SumoPlatform, SumoRules};
use smocka::minigames::sumo::wrestler::{SumoWrestler, SumoWrestlerState};
use smocka::party::{PartyRules, PartyStats};
use smocka::session::{SessionPhase, SessionRules};

use crate::common::{TestApp, connected_pair, update_for, update_until, update_until_within};

fn hosts(id: PeerId) -> bool {
    matches!(id, PeerId::Local(_))
}

fn joiners(id: PeerId) -> bool {
    !hosts(id)
}

fn wrestlers(app: &mut TestApp) -> Vec<(PeerId, SumoWrestlerState, bool)> {
    app.0
        .world_mut()
        .query::<(&SumoWrestler, &SumoWrestlerState, Has<Predicted>)>()
        .iter(app.0.world())
        .map(|(wrestler, state, predicted)| (wrestler.owner, *state, predicted))
        .collect()
}

fn wrestler(app: &mut TestApp, is_player: impl Fn(PeerId) -> bool) -> Option<SumoWrestlerState> {
    wrestlers(app)
        .into_iter()
        .find(|(owner, _, _)| is_player(*owner))
        .map(|(_, state, _)| state)
}

fn platform(app: &mut TestApp) -> Option<SumoPlatform> {
    app.0
        .world_mut()
        .query::<&SumoPlatform>()
        .iter(app.0.world())
        .next()
        .cloned()
}

fn hold(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
}

fn sumo_pair(rules: SumoRules) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<SumoRules>() = rules;
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Sumo);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Sumo))
                && wrestlers(app).len() == 2
                && platform(app).is_some()
        })
    });
    (host, client)
}

fn fast_rules() -> SumoRules {
    SumoRules {
        countdown: Duration::ZERO,
        shrink_delay_override: Some(Duration::from_secs(60)),
        round_pause: Duration::ZERO,
        shrink_duration_override: None,
        rounds_override: Some(1),
    }
}

#[test]
fn parties_include_sumo_by_default() {
    assert!(PartyRules::default().games.contains(&Minigame::Sumo));
}

#[test]
fn every_player_gets_a_wrestler_facing_the_centre_and_joiners_predict_both() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    for app in [&mut host, &mut client] {
        let list = wrestlers(app);
        assert_eq!(list.len(), 2);
        for (_, state, _) in &list {
            assert!((state.position.length() - SPAWN_RADIUS).abs() < 1e-2);
            let inward = (-state.position).normalize();
            assert!(inward.dot(Vec2::from_angle(state.facing)) > 0.99);
        }
    }
    // Every player predicts every wrestler so belly clashes run on the same timeline.
    for (_, _, predicted) in wrestlers(&mut client) {
        assert!(predicted);
    }
}

#[test]
fn wrestlers_wait_for_the_countdown() {
    let (mut host, mut client) = sumo_pair(SumoRules {
        countdown: Duration::from_secs(2),
        shrink_delay_override: Some(Duration::from_secs(60)),
        round_pause: Duration::ZERO,
        shrink_duration_override: None,
        rounds_override: Some(1),
    });
    let start = wrestler(&mut host, joiners).unwrap().position;

    hold(&mut client, KeyCode::KeyW);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(600));
    for app in [&mut host, &mut client] {
        assert_eq!(wrestler(app, joiners).unwrap().position, start);
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(4),
        |apps| {
            apps.iter_mut()
                .all(|app| wrestler(app, joiners).is_some_and(|now| now.position != start))
        },
    );
}

#[test]
fn charging_into_the_other_wrestler_shoves_them_out_of_the_ring_to_win() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    // This is a party, and the host has taken the joiner out twice already.
    let ids = wrestlers(&mut host).into_iter().map(|(owner, ..)| owner);
    let (host_id, joiner_id): (Vec<_>, Vec<_>) = ids.partition(|id| hosts(*id));
    let mut stats = PartyStats::default();
    for _ in 0..2 {
        stats.record_takedown(host_id[0], joiner_id[0]);
    }
    host.0.insert_resource(stats);
    // Host spawns at (-SPAWN_RADIUS, 0) facing +X; holding D walks right into the joiner.
    hold(&mut host, KeyCode::KeyD);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(8),
        |apps| {
            apps.iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Results))
        },
    );

    let players = host.player_list();
    let stats = host.0.world().resource::<PartyStats>();
    let award = &stats.pick_awards(&players)[0];
    assert_eq!(
        (award.title.as_str(), award.player),
        ("Nemesis", host_id[0])
    );

    for app in [&mut host, &mut client] {
        let result = app
            .0
            .world_mut()
            .query::<&MinigameResult>()
            .single(app.0.world())
            .unwrap();
        assert_eq!(result.placements.len(), 2);
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
        assert_eq!(result.placements[1].place, 2);
        assert!(joiners(result.placements[1].player));
    }
}

#[test]
fn the_winner_cant_be_ringed_out_during_the_winning_moment() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    host.0
        .world_mut()
        .resource_mut::<SessionRules>()
        .winning_moment = Duration::from_millis(1500);
    let put_out = |host: &mut TestApp, is_player: fn(PeerId) -> bool| {
        let world = host.0.world_mut();
        let mut q = world.query::<(&SumoWrestler, &mut SumoWrestlerState)>();
        for (w, mut state) in q.iter_mut(world) {
            if is_player(w.owner) {
                *state = SumoWrestlerState::standing(Vec2::X * (INITIAL_RADIUS + 50.0), 0.0);
            }
        }
    };
    put_out(&mut host, joiners);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            wrestlers(app).len() == 1
                && platform(app).is_some_and(|platform| platform.round_note.is_some())
        })
    });

    put_out(&mut host, hosts);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(150));
    assert_eq!(host.phase(), Some(SessionPhase::Playing(Minigame::Sumo)));
    assert_eq!(wrestlers(&mut host).len(), 1, "the winner is still in");
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
}

#[test]
fn shrinking_platform_replicates_and_rings_out_a_wrestler_left_at_the_rim() {
    let (mut host, mut client) = sumo_pair(SumoRules {
        countdown: Duration::ZERO,
        shrink_delay_override: Some(Duration::from_millis(50)),
        round_pause: Duration::ZERO,
        shrink_duration_override: Some(Duration::from_millis(400)),
        rounds_override: Some(1),
    });
    // Park the host safely at the centre while the joiner stays on their rim spawn.
    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&SumoWrestler, &mut SumoWrestlerState)>();
        for (w, mut state) in q.iter_mut(world) {
            if hosts(w.owner) {
                *state = SumoWrestlerState::standing(Vec2::ZERO, 0.0);
            }
        }
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(4),
        |apps| {
            apps.iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Results))
        },
    );

    for app in [&mut host, &mut client] {
        let result = app
            .0
            .world_mut()
            .query::<&MinigameResult>()
            .single(app.0.world())
            .unwrap();
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
    }
}

#[test]
fn the_host_picks_how_many_rounds_sumo_plays_and_joiners_see_it() {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<SumoRules>() = SumoRules {
        countdown: Duration::ZERO,
        shrink_delay_override: Some(Duration::from_secs(60)),
        round_pause: Duration::from_millis(50),
        shrink_duration_override: None,
        rounds_override: None,
    };
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);

    ChangeSetting {
        setting: ROUNDS_SETTING,
        by: -1,
    }
    .apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[1]
            .0
            .world_mut()
            .query::<&PublishedSettings>()
            .iter(apps[1].0.world())
            .next()
            .is_some_and(|s| s.get(ROUNDS_SETTING) == 2)
    });

    host.start_minigame(Minigame::Sumo);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Sumo))
                && wrestlers(app).len() == 2
                && platform(app).is_some_and(|p| p.total_rounds == 2 && p.round == 1)
        })
    });

    // In Round 1 host spawns on the left (-X) and walks right (D) to ring out the joiner.
    hold(&mut host, KeyCode::KeyD);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(8),
        |apps| {
            apps.iter_mut().all(|app| {
                app.phase() == Some(SessionPhase::Playing(Minigame::Sumo))
                    && platform(app).is_some_and(|p| p.round == 2)
                    && wrestlers(app).len() == 2
            })
        },
    );

    // Round 2 swaps spawn sides: host is now on the right (+X), so hold A to push left.
    host.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::KeyD);
    hold(&mut host, KeyCode::KeyA);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(8),
        |apps| {
            apps.iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Results))
        },
    );
    for app in [&mut host, &mut client] {
        let result = app
            .0
            .world_mut()
            .query::<&MinigameResult>()
            .single(app.0.world())
            .unwrap();
        assert_eq!(result.summary, "2 rounds");
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
        assert_eq!(result.placements[0].note, "2 wins");
        assert_eq!(result.placements[1].place, 2);
        assert_eq!(result.placements[1].note, "0 wins");
    }
}

#[test]
fn a_joiner_launches_sumo_charge_past_top_speed_and_enters_cooldown_on_every_peer() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    hold(&mut client, KeyCode::Space);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(2),
        |apps| {
            apps.iter_mut().all(|app| {
                wrestler(app, joiners).is_some_and(|state| {
                    state.is_charging()
                        && state.velocity.length() > MAX_SPEED
                        && state.charge_cooldown > 0.0
                })
            })
        },
    );
}

fn count<C: Component>(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world.query::<&C>().iter(world).count()
}

fn thrower(app: &mut TestApp) -> Option<(CushionThrower, CushionAim, bool)> {
    let world = app.0.world_mut();
    world
        .query::<(&CushionThrower, &CushionAim, Has<Predicted>)>()
        .iter(world)
        .next()
        .map(|(thrower, aim, predicted)| (thrower.clone(), *aim, predicted))
}

/// Put `is_player`'s wrestler at `position`, on the host.
fn put(host: &mut TestApp, is_player: impl Fn(PeerId) -> bool, position: Vec2) {
    let world = host.0.world_mut();
    let mut wrestlers = world.query::<(&SumoWrestler, &mut SumoWrestlerState)>();
    for (wrestler, mut state) in wrestlers.iter_mut(world) {
        if is_player(wrestler.owner) {
            *state = SumoWrestlerState::standing(position, 0.0);
        }
    }
}

#[test]
fn whoever_is_ringed_out_throws_cushions_until_the_next_round() {
    let (mut host, mut bo, addr) = connected_pair();
    let slow = Duration::from_secs(15);
    update_until_within(&mut [&mut host, &mut bo], slow, |apps| {
        apps[0].players() == 2
    });
    let bo_id = host.player_list()[1].id;
    let mut cy = TestApp::join(addr);
    update_until_within(&mut [&mut host, &mut bo, &mut cy], slow, |apps| {
        apps[0].players() == 3
    });
    let cy_id = host.player_list()[2].id;
    *host.0.world_mut().resource_mut::<SumoRules>() = SumoRules {
        rounds_override: Some(2),
        ..fast_rules()
    };
    host.start_minigame(Minigame::Sumo);
    update_until_within(&mut [&mut host, &mut bo, &mut cy], slow, |apps| {
        apps.iter_mut().all(|app| wrestlers(app).len() == 3)
    });

    put(&mut host, |id| id == bo_id, Vec2::X * 2.0 * INITIAL_RADIUS);
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut().all(|app| {
            wrestlers(app).len() == 2
                && thrower(app).is_some_and(|(thrower, ..)| thrower.owner == bo_id)
        })
    });
    assert!(thrower(&mut bo).unwrap().2, "they predict their own mark");
    assert!(!thrower(&mut cy).unwrap().2, "nobody else does");

    // They aim with the keys they wrestled with.
    let (_, before, _) = thrower(&mut host).unwrap();
    hold(&mut bo, KeyCode::KeyA);
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut()
            .all(|app| thrower(app).unwrap().1.mark.x < before.mark.x - 10.0)
    });
    bo.0.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::KeyA);
    let settled = Duration::from_millis(300);
    update_for(&mut [&mut host, &mut bo, &mut cy], settled);

    // The charge throws, and shoves whoever is there on every peer.
    let target = Vec2::new(0.0, 60.0);
    put(&mut host, |id| id == cy_id, target + Vec2::X * 5.0);
    for app in [&mut host, &mut bo] {
        let world = app.0.world_mut();
        let mut aims = world.query::<&mut CushionAim>();
        aims.single_mut(world).unwrap().mark = target;
    }
    hold(&mut bo, KeyCode::Space);
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut().all(|app| count::<Cushion>(app) == 1)
    });
    let is_cy = |id| id == cy_id;
    let stood = wrestler(&mut cy, is_cy).unwrap().position;
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut()
            .all(|app| wrestler(app, is_cy).unwrap().position.x > stood.x + 5.0)
    });

    // The next round has everyone back in the ring, and nobody beside it.
    put(&mut host, is_cy, Vec2::X * 2.0 * INITIAL_RADIUS);
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut().all(|app| {
            platform(app).is_some_and(|platform| platform.round == 2)
                && wrestlers(app).len() == 3
                && count::<CushionThrower>(app) == 0
                && count::<Cushion>(app) == 0
        })
    });
}

#[test]
fn the_sumo_round_is_abandoned_when_the_other_player_leaves() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    assert_eq!(platform(&mut host).unwrap().radius, INITIAL_RADIUS);
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
    });
}
