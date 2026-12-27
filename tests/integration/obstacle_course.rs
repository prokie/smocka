//! Obstacle Course integration tests: identical course generation across peers, running, jumping
//! and diving over the network, checkpoint activation and fall respawn, finish line & `LastCall`
//! winner ranking, player bumps, and abandonment.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::obstacle_course::config::FALL_OFFSET_Y;
use smocka::minigames::obstacle_course::course::{BuiltCourse, CourseSpec};
use smocka::minigames::obstacle_course::run::{LastCall, ObstacleRules, RunStatus};
use smocka::minigames::obstacle_course::runner::{Runner, RunnerState};
use smocka::minigames::obstacle_course::{BUMPS_SETTING, LENGTH_SETTING};
use smocka::minigames::outcome::MinigameResult;
use smocka::party::PartyRules;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_until};

fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

fn runners(app: &mut TestApp) -> Vec<(PeerId, RunnerState, RunStatus, bool)> {
    let world = app.0.world_mut();
    world
        .query::<(&Runner, &RunnerState, &RunStatus, Has<Predicted>)>()
        .iter(world)
        .map(|(r, s, status, pred)| (r.owner, *s, *status, pred))
        .collect()
}

fn runner_of(
    app: &mut TestApp,
    which: impl Fn(PeerId) -> bool,
) -> Option<(RunnerState, RunStatus)> {
    runners(app)
        .into_iter()
        .find(|(owner, ..)| which(*owner))
        .map(|(_, state, status, _)| (state, status))
}

fn hold(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
}

fn release(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(key);
}

fn course_pair(bumps: bool, grace: Duration) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.players() == 2)
    });
    host.0.world_mut().insert_resource(ObstacleRules {
        countdown: Duration::ZERO,
        finish_grace: grace,
        seed: Some(7),
        length_override: None,
        bumps_override: None,
    });
    host.set_setting(LENGTH_SETTING, 0); // Short (4 stages)
    host.set_setting(BUMPS_SETTING, u32::from(bumps));
    host.start_minigame(Minigame::ObstacleCourse);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::ObstacleCourse))
                && runners(app).len() == 2
                && app
                    .0
                    .world_mut()
                    .query::<&BuiltCourse>()
                    .single(app.0.world())
                    .is_ok()
        })
    });
    (host, client)
}

#[test]
fn obstacle_course_spawns_identical_course_and_predicted_runners_on_every_peer() {
    assert!(
        PartyRules::default()
            .games
            .contains(&Minigame::ObstacleCourse)
    );
    let (mut host, mut client) = course_pair(true, Duration::from_secs(15));

    let host_spec = *host
        .0
        .world_mut()
        .query::<&CourseSpec>()
        .single(host.0.world())
        .unwrap();
    let client_spec = *client
        .0
        .world_mut()
        .query::<&CourseSpec>()
        .single(client.0.world())
        .unwrap();
    assert_eq!(host_spec, client_spec);

    let client_runners = runners(&mut client);
    assert_eq!(client_runners.len(), 2);
    assert!(
        client_runners.iter().all(|(_, _, _, pred)| *pred),
        "all active participants should predict all runners"
    );
}

#[test]
fn obstacle_course_joiner_runs_jumps_and_dives_across_network() {
    let (mut host, mut client) = course_pair(false, Duration::from_secs(15));

    // Sprint forward (-Z) and jump on joiner.
    hold(&mut client, KeyCode::KeyW);
    hold(&mut client, KeyCode::Space);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            runner_of(app, joiners).is_some_and(|(s, _)| s.position.z < -0.8 && s.position.y > 0.3)
        })
    });
    release(&mut client, KeyCode::Space);

    // Trigger air dive (`E`) and confirm cooldown engages on both peers.
    hold(&mut client, KeyCode::KeyE);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| runner_of(app, joiners).is_some_and(|(s, _)| s.dive_cooldown > 0.2))
    });
    release(&mut client, KeyCode::KeyE);
    release(&mut client, KeyCode::KeyW);
}

#[test]
fn obstacle_course_checkpoint_and_fall_respawn_returns_to_checkpoint() {
    let (mut host, mut client) = course_pair(false, Duration::from_secs(15));

    let cp1 = host
        .0
        .world_mut()
        .query::<&BuiltCourse>()
        .single(host.0.world())
        .unwrap()
        .checkpoints[1];

    // Place joiner onto checkpoint 1, then drop them below FALL_OFFSET_Y.
    {
        let world = host.0.world_mut();
        for (runner, mut state) in world.query::<(&Runner, &mut RunnerState)>().iter_mut(world) {
            if joiners(runner.owner) {
                state.position = cp1.spawn_center;
            }
        }
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| runner_of(app, joiners).is_some_and(|(s, _)| s.checkpoint == cp1.index))
    });

    {
        let world = host.0.world_mut();
        for (runner, mut state) in world.query::<(&Runner, &mut RunnerState)>().iter_mut(world) {
            if joiners(runner.owner) {
                state.position = Vec3::new(30.0, cp1.y + FALL_OFFSET_Y - 1.0, cp1.z);
                state.grounded = false;
            }
        }
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            runner_of(app, joiners).is_some_and(|(s, _)| {
                s.life >= 1 && (s.position.z - cp1.spawn_center.z).abs() < 0.2
            })
        })
    });
}

#[test]
fn obstacle_course_crossing_finish_line_triggers_last_call_and_awards_winner() {
    let (mut host, mut client) = course_pair(false, Duration::from_millis(200));

    let (finish_z, finish_y) = {
        let world = host.0.world_mut();
        let course = world.query::<&BuiltCourse>().single(world).unwrap();
        (course.finish_z, course.finish_y)
    };

    // Place joiner right across the finish line while host stays on the start deck.
    {
        let world = host.0.world_mut();
        for (runner, mut state) in world.query::<(&Runner, &mut RunnerState)>().iter_mut(world) {
            if joiners(runner.owner) {
                state.position = Vec3::new(0.0, finish_y, finish_z - 0.5);
            }
        }
    }

    // LastCall should appear and then the short grace window ends the run into Results.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0]
            .0
            .world_mut()
            .query::<&LastCall>()
            .single(apps[0].0.world())
            .is_ok()
            || apps[0].phase() == Some(SessionPhase::Results)
    });

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });

    for app in [&mut host, &mut client] {
        let world = app.0.world_mut();
        let result = world.query::<&MinigameResult>().single(world).unwrap();
        assert_eq!(result.placements.len(), 2);
        assert!(joiners(result.placements[0].player));
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[1].player));
        assert_eq!(result.placements[1].place, 2);
    }
}

#[test]
fn obstacle_course_player_bumps_shove_overlapping_runners() {
    let (mut host, mut client) = course_pair(true, Duration::from_secs(15));

    {
        let world = host.0.world_mut();
        for (runner, mut state) in world.query::<(&Runner, &mut RunnerState)>().iter_mut(world) {
            if hosts(runner.owner) {
                state.position = Vec3::new(0.0, 0.0, -1.0);
            } else {
                state.position = Vec3::new(0.25, 0.0, -1.0);
            }
        }
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        let h = runner_of(apps[0], hosts).unwrap().0.position.x;
        let j = runner_of(apps[0], joiners).unwrap().0.position.x;
        (j - h) >= 0.65
    });
}

#[test]
fn obstacle_course_abandons_when_other_player_leaves_before_any_finish() {
    let (mut host, mut client) = course_pair(true, Duration::from_secs(15));
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
    });
}
