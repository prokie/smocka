//! Sumo: every player gets a car on the round platform, driving and bumping work on every peer,
//! pushing a rival off the edge (or letting the shrinking ring claim them) wins the round, and
//! leaving abandons it cleanly.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::settings::{ChangeSetting, PublishedSettings};
use smocka::minigames::sumo::ROUNDS_SETTING;
use smocka::minigames::sumo::car::{SumoCar, SumoCarState};
use smocka::minigames::sumo::config::{INITIAL_RADIUS, MAX_SPEED, SPAWN_RADIUS};
use smocka::minigames::sumo::round::{SumoPlatform, SumoRules};
use smocka::party::PartyRules;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_for, update_until, update_until_within};

fn hosts(id: PeerId) -> bool {
    matches!(id, PeerId::Local(_))
}

fn joiners(id: PeerId) -> bool {
    !hosts(id)
}

fn cars(app: &mut TestApp) -> Vec<(PeerId, SumoCarState, bool)> {
    app.0
        .world_mut()
        .query::<(&SumoCar, &SumoCarState, Has<Predicted>)>()
        .iter(app.0.world())
        .map(|(car, state, predicted)| (car.owner, *state, predicted))
        .collect()
}

fn car(app: &mut TestApp, is_driver: impl Fn(PeerId) -> bool) -> Option<SumoCarState> {
    cars(app)
        .into_iter()
        .find(|(owner, _, _)| is_driver(*owner))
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
                && cars(app).len() == 2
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
fn every_player_gets_a_car_facing_the_centre_and_joiners_predict_both() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    for app in [&mut host, &mut client] {
        let list = cars(app);
        assert_eq!(list.len(), 2);
        for (_, state, _) in &list {
            assert!((state.position.length() - SPAWN_RADIUS).abs() < 1e-2);
            let inward = (-state.position).normalize();
            assert!(inward.dot(Vec2::from_angle(state.heading)) > 0.99);
        }
    }
    // Drivers predict every car so car-to-car bumps run on the same timeline.
    for (_, _, predicted) in cars(&mut client) {
        assert!(predicted);
    }
}

#[test]
fn cars_wait_for_the_countdown() {
    let (mut host, mut client) = sumo_pair(SumoRules {
        countdown: Duration::from_secs(2),
        shrink_delay_override: Some(Duration::from_secs(60)),
        round_pause: Duration::ZERO,
        shrink_duration_override: None,
        rounds_override: Some(1),
    });
    let start = car(&mut host, joiners).unwrap().position;

    hold(&mut client, KeyCode::KeyW);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(600));
    for app in [&mut host, &mut client] {
        assert_eq!(car(app, joiners).unwrap().position, start);
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(4),
        |apps| {
            apps.iter_mut()
                .all(|app| car(app, joiners).is_some_and(|now| now.position != start))
        },
    );
}

#[test]
fn driving_into_the_other_car_bumps_and_knocks_it_off_the_platform_to_win() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    // Host drives straight across the ring into the stationary joiner and shoves them off.
    hold(&mut host, KeyCode::KeyW);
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
        assert_eq!(result.placements.len(), 2);
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
        assert_eq!(result.placements[1].place, 2);
        assert!(joiners(result.placements[1].player));
    }
}

#[test]
fn shrinking_platform_replicates_and_knocks_out_a_car_left_at_the_rim() {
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
        let mut q = world.query::<(&SumoCar, &mut SumoCarState)>();
        for (c, mut state) in q.iter_mut(world) {
            if hosts(c.owner) {
                *state = SumoCarState::parked(Vec2::ZERO, 0.0);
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

    // The host survived in the middle while the shrinking ring eliminated the joiner.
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

    // Default is 3 rounds; step it down by 1 to 2 rounds.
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
                && cars(app).len() == 2
                && platform(app).is_some_and(|p| p.total_rounds == 2 && p.round == 1)
        })
    });

    // Host knocks the joiner off in Round 1 -> advances to Round 2 rather than ending.
    hold(&mut host, KeyCode::KeyW);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(8),
        |apps| {
            apps.iter_mut().all(|app| {
                app.phase() == Some(SessionPhase::Playing(Minigame::Sumo))
                    && platform(app).is_some_and(|p| p.round == 2)
                    && cars(app).len() == 2
            })
        },
    );

    // Host keeps driving and knocks the joiner off again in Round 2 -> match ends with 2 wins.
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
fn a_joiner_fires_ram_dash_past_top_speed_and_enters_cooldown_on_every_peer() {
    let (mut host, mut client) = sumo_pair(fast_rules());
    hold(&mut client, KeyCode::Space);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(2),
        |apps| {
            apps.iter_mut().all(|app| {
                car(app, joiners).is_some_and(|state| {
                    state.is_dashing() && state.speed > MAX_SPEED && state.dash_cooldown > 0.0
                })
            })
        },
    );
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
