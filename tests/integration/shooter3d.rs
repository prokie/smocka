//! 3D Shooter integration tests: starting the arena, player spawning/replication, walking,
//! jumping, look angles, firing, damage, knockouts, respawning, spawn shield, settings, winning
//! by knockouts, ending on time, watching, and abandoning.

use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use avian3d::prelude::{Physics, PhysicsTime, Position, RigidBody};
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, Interpolated, LocalId, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::countdown::StartTick;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::shooter3d::arena::{ArenaCollider, ArenaId, ArenaLayout, COURTYARD};
use smocka::minigames::shooter3d::body::{
    Health, Shooter, ShooterHurt, ShooterKnockedOut, ShooterRespawned, ShooterState, SpawnShield,
    body_center_from_feet, normalize_angle,
};
use smocka::minigames::shooter3d::config::MAX_HEALTH;
use smocka::minigames::shooter3d::round::{RoundClock, Scoreboard, Shooter3dRules};
use smocka::minigames::shooter3d::shots::{LocalHitConfirmed, PaintBall};
use smocka::minigames::shooter3d::spectate::Watched;
use smocka::minigames::shooter3d::{
    ARENA_SETTING, KNOCKOUTS_TO_WIN_SETTING, LookAngles, PHASE, TIME_LIMIT_SETTING,
};
use smocka::session::{ReturnToLobby, SessionPhase};

use crate::common::{TestApp, connected_pair, update_for, update_until};

fn arena_colliders(app: &mut TestApp) -> usize {
    app.0
        .world_mut()
        .query_filtered::<(), With<ArenaCollider>>()
        .iter(app.0.world())
        .count()
}

/// How many colliders `layout` is made of.
fn colliders_in(layout: &ArenaLayout) -> usize {
    layout.blocks().count() + layout.ramps.len()
}

fn has_start_tick(app: &mut TestApp) -> bool {
    app.0
        .world_mut()
        .query_filtered::<(), With<StartTick>>()
        .iter(app.0.world())
        .count()
        == 1
}

fn physics_paused(app: &TestApp) -> bool {
    app.0.world().resource::<Time<Physics>>().is_paused()
}

fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

fn shooters(app: &mut TestApp) -> Vec<(PeerId, Vec3, ShooterState, Health, bool, bool)> {
    app.0
        .world_mut()
        .query::<(
            &Shooter,
            &Position,
            &ShooterState,
            &Health,
            Has<Predicted>,
            Has<RigidBody>,
        )>()
        .iter(app.0.world())
        .map(|(shooter, pos, state, health, predicted, has_body)| {
            (shooter.owner, pos.0, *state, *health, predicted, has_body)
        })
        .collect()
}

fn shooter_of(
    app: &mut TestApp,
    is_owner: impl Fn(PeerId) -> bool,
) -> Option<(Vec3, ShooterState)> {
    shooters(app)
        .into_iter()
        .find(|(owner, _, _, _, _, _)| is_owner(*owner))
        .map(|(_, pos, state, _, _, _)| (pos, state))
}

fn health_of(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<u32> {
    shooters(app)
        .into_iter()
        .find(|(owner, _, _, _, _, _)| is_owner(*owner))
        .map(|(_, _, _, health, _, _)| health.remaining)
}

fn shield_of(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<SpawnShield> {
    app.0
        .world_mut()
        .query::<(&Shooter, &SpawnShield)>()
        .iter(app.0.world())
        .find(|(shooter, _)| is_owner(shooter.owner))
        .map(|(_, shield)| *shield)
}

fn scoreboard(app: &mut TestApp) -> Option<Scoreboard> {
    app.0
        .world_mut()
        .query::<&Scoreboard>()
        .iter(app.0.world())
        .next()
        .cloned()
}

fn round_clock(app: &mut TestApp) -> Option<(StartTick, RoundClock)> {
    app.0
        .world_mut()
        .query::<(&StartTick, &RoundClock)>()
        .iter(app.0.world())
        .next()
        .map(|(start, clock)| (*start, *clock))
}

fn result(app: &mut TestApp) -> Option<MinigameResult> {
    app.0
        .world_mut()
        .query::<&MinigameResult>()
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

fn release(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(key);
}

fn hold_mouse(app: &mut TestApp, button: MouseButton) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(button);
}

fn release_mouse(app: &mut TestApp, button: MouseButton) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .release(button);
}

/// The peer `app` is in its session.
fn own_id(app: &mut TestApp) -> Option<PeerId> {
    app.0
        .world_mut()
        .query_filtered::<&LocalId, (With<Client>, With<Connected>)>()
        .iter(app.0.world())
        .next()
        .map(|id| id.0)
}

/// Who `app` watches, or `None` if it plays.
fn watched(app: &TestApp) -> Option<PeerId> {
    app.0.world().resource::<Watched>().0
}

/// The players whose paint balls are in flight, as `app` sees it.
fn paint_ball_shooters(app: &mut TestApp) -> Vec<PeerId> {
    app.0
        .world_mut()
        .query::<&PaintBall>()
        .iter(app.0.world())
        .map(|ball| ball.shooter)
        .collect()
}

/// Join `host`'s round as a new peer, once it sees all `players` shooters and watches one.
fn watcher_joins(host: &mut TestApp, others: &mut [&mut TestApp], players: usize) -> TestApp {
    let mut watcher = TestApp::join(host.host_addr());
    let mut apps = vec![&mut watcher, host];
    apps.extend(others.iter_mut().map(|app| &mut **app));
    update_until(&mut apps, |apps| {
        apps[0].phase() == Some(PHASE)
            && shooters(apps[0]).len() == players
            && watched(apps[0]).is_some()
    });
    watcher
}

/// Place host and joiner 6 m apart in the open north lane (`z = -9.5`) with the joiner aimed
/// straight at the host (`-X`).
fn line_up_joiner_shot(host: &mut TestApp, client: &mut TestApp) {
    let host_pos = body_center_from_feet(Vec3::new(-3.0, 0.0, -9.5));
    let joiner_pos = body_center_from_feet(Vec3::new(3.0, 0.0, -9.5));
    for app in [&mut *host, &mut *client] {
        let world = app.0.world_mut();
        let mut query = world.query::<(&Shooter, &mut Position)>();
        for (shooter, mut pos) in query.iter_mut(world) {
            pos.0 = if hosts(shooter.owner) {
                host_pos
            } else {
                joiner_pos
            };
        }
    }
    client
        .0
        .world_mut()
        .resource_mut::<LookAngles>()
        .set(FRAC_PI_2, 0.0);
}

/// Start a host and joiner in 3D Shooter with custom `rules`, once both see both shooters.
fn shooter3d_pair_with(rules: Shooter3dRules) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    host.0.world_mut().insert_resource(rules);
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Shooter3d);
    let expected_colliders = colliders_in(&COURTYARD);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(PHASE)
                && has_start_tick(app)
                && arena_colliders(app) == expected_colliders
                && shooters(app).len() == 2
                && scoreboard(app).is_some()
                && round_clock(app).is_some()
        })
    });
    (host, client)
}

/// Start a host and joiner in 3D Shooter with zero countdown.
fn shooter3d_pair() -> (TestApp, TestApp) {
    shooter3d_pair_with(Shooter3dRules {
        countdown: Duration::ZERO,
        ..default()
    })
}

#[test]
fn host_and_joiner_reach_shooter3d_and_abandon_when_joiner_leaves() {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);

    assert!(physics_paused(&host));
    assert!(physics_paused(&client));

    host.start_minigame(Minigame::Shooter3d);
    let expected_colliders = colliders_in(&COURTYARD);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(PHASE)
                && has_start_tick(app)
                && arena_colliders(app) == expected_colliders
                && shooters(app).len() == 2
        })
    });

    assert!(!physics_paused(&host));
    assert!(!physics_paused(&client));

    // Joiner predicts its own body (with RigidBody) and interpolates the host's (without RigidBody).
    for (owner, _, _, _, predicted, has_body) in shooters(&mut client) {
        assert_eq!(predicted, joiners(owner), "{owner:?}");
        assert_eq!(has_body, joiners(owner), "{owner:?}");
    }
    // Host holds both authoritatively (neither interpolated).
    let host_interpolated = host
        .0
        .world_mut()
        .query_filtered::<(), (With<Shooter>, With<Interpolated>)>()
        .iter(host.0.world())
        .count();
    assert_eq!(host_interpolated, 0);

    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
            && arena_colliders(apps[0]) == 0
            && shooters(apps[0]).is_empty()
    });
    assert!(physics_paused(&host));
}

#[test]
fn joiner_walking_and_jumping_replicates_and_lands_back_on_the_floor() {
    let (mut host, mut client) = shooter3d_pair();
    let (start_pos, _) = shooter_of(&mut host, joiners).unwrap();

    // Holding W on the joiner moves its body on both the joiner and the host.
    hold(&mut client, KeyCode::KeyW);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            shooter_of(app, joiners).is_some_and(|(pos, _)| {
                Vec2::new(pos.x - start_pos.x, pos.z - start_pos.z).length() > 1.0
            })
        })
    });
    release(&mut client, KeyCode::KeyW);

    // Jumping lifts the joiner off the floor on the host...
    hold(&mut client, KeyCode::Space);
    update_until(&mut [&mut host, &mut client], |apps| {
        shooter_of(apps[0], joiners)
            .is_some_and(|(pos, state)| pos.y > start_pos.y + 0.5 && !state.grounded)
    });
    release(&mut client, KeyCode::Space);

    // ...and gravity brings them back down to the floor on both peers.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            shooter_of(app, joiners)
                .is_some_and(|(pos, state)| state.grounded && (pos.y - start_pos.y).abs() < 0.08)
        })
    });
}

#[test]
fn setting_a_look_angle_on_the_joiner_turns_its_body_on_the_host() {
    let (mut host, mut client) = shooter3d_pair();
    let target_yaw = 1.25_f32;
    let target_pitch = -0.35_f32;
    client
        .0
        .world_mut()
        .resource_mut::<LookAngles>()
        .set(target_yaw, target_pitch);

    update_until(&mut [&mut host, &mut client], |apps| {
        let Some((_, state)) = shooter_of(apps[0], joiners) else {
            return false;
        };
        normalize_angle(state.yaw - target_yaw).abs() < 0.02
            && (state.pitch - target_pitch).abs() < 0.02
    });

    // Also verify the host isn't moved by the joiner's look angle.
    let (_, host_state) = shooter_of(&mut host, hosts).unwrap();
    assert!(normalize_angle(host_state.yaw - target_yaw).abs() > 0.1);
}

#[test]
fn joiner_shooting_the_host_knocks_it_out_and_it_respawns_with_shield() {
    /// What a peer saw happen to players, for its effects.
    #[derive(Resource, Default)]
    struct Seen {
        hurt: Vec<PeerId>,
        knockouts: Vec<ShooterKnockedOut>,
        respawned: Vec<PeerId>,
    }

    #[derive(Resource, Default)]
    struct HitConfirmations {
        hits: u32,
        knockouts: u32,
    }

    let (mut host, mut client) = shooter3d_pair_with(Shooter3dRules {
        countdown: Duration::ZERO,
        respawn_delay: Duration::from_millis(250),
        spawn_shield: Duration::from_secs(2),
        ..default()
    });
    for app in [&mut host.0, &mut client.0] {
        app.init_resource::<Seen>();
        app.add_observer(|hurt: On<ShooterHurt>, mut seen: ResMut<Seen>| {
            seen.hurt.push(hurt.0);
        });
        app.add_observer(|knockout: On<ShooterKnockedOut>, mut seen: ResMut<Seen>| {
            seen.knockouts.push(*knockout.event());
        });
        app.add_observer(|respawned: On<ShooterRespawned>, mut seen: ResMut<Seen>| {
            seen.respawned.push(respawned.0);
        });
    }
    client.0.init_resource::<HitConfirmations>();
    client.0.add_observer(
        |trigger: On<LocalHitConfirmed>, mut hits: ResMut<HitConfirmations>| {
            hits.hits += 1;
            if trigger.event().knockout {
                hits.knockouts += 1;
            }
        },
    );

    line_up_joiner_shot(&mut host, &mut client);
    hold_mouse(&mut client, MouseButton::Left);

    // First verify health drops below MAX_HEALTH on both peers.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| health_of(app, hosts).is_some_and(|hp| hp < MAX_HEALTH))
    });

    // Keep firing until the host is knocked out (0 hp) and scoreboard + hit markers update.
    update_until(&mut [&mut host, &mut client], |apps| {
        let knocked_out_everywhere = apps.iter_mut().all(|app| health_of(app, hosts) == Some(0));
        let board_updated = apps.iter_mut().all(|app| {
            scoreboard(app).is_some_and(|board| {
                board
                    .entries
                    .iter()
                    .any(|e| joiners(e.player) && e.knockouts == 1)
                    && board
                        .entries
                        .iter()
                        .any(|e| hosts(e.player) && e.deaths == 1)
            })
        });
        let hit_confirmed = apps[1].0.world().resource::<HitConfirmations>().knockouts == 1;
        knocked_out_everywhere && board_updated && hit_confirmed
    });
    release_mouse(&mut client, MouseButton::Left);

    assert_eq!(
        client.0.world().resource::<HitConfirmations>().hits,
        MAX_HEALTH
    );

    // After the respawn delay, the host respawns with full health, life == 1, and a spawn shield.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            health_of(app, hosts) == Some(MAX_HEALTH)
                && shooter_of(app, hosts).is_some_and(|(_, state)| state.life == 1)
                && shield_of(app, hosts).is_some_and(|shield| shield.0.is_some())
        })
    });

    // Both peers saw the same things happen, and who did it.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| !app.0.world().resource::<Seen>().respawned.is_empty())
    });
    for app in [&host, &client] {
        let seen = app.0.world().resource::<Seen>();
        assert!(seen.hurt.iter().all(|player| hosts(*player)));
        assert_eq!(seen.hurt.len() as u32, MAX_HEALTH - 1);
        assert_eq!(seen.knockouts.len(), 1);
        assert!(hosts(seen.knockouts[0].victim) && joiners(seen.knockouts[0].shooter));
        assert_eq!(seen.respawned.len(), 1);
        assert!(hosts(seen.respawned[0]));
    }
}

#[test]
fn round_played_to_knockouts_to_win_ends_with_the_right_winner() {
    let (mut host, mut client) = shooter3d_pair_with(Shooter3dRules {
        countdown: Duration::ZERO,
        respawn_delay: Duration::from_millis(120),
        spawn_shield: Duration::ZERO,
        knockouts_to_win_override: Some(2),
        time_limit_override: None,
    });

    // First knockout.
    line_up_joiner_shot(&mut host, &mut client);
    hold_mouse(&mut client, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        health_of(apps[0], hosts) == Some(0)
    });
    release_mouse(&mut client, MouseButton::Left);

    // Wait for the host to respawn (life == 1), then line up the second knockout.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            health_of(app, hosts) == Some(MAX_HEALTH)
                && shooter_of(app, hosts).is_some_and(|(_, state)| state.life == 1)
        })
    });
    line_up_joiner_shot(&mut host, &mut client);
    hold_mouse(&mut client, MouseButton::Left);

    // Reaching 2 knockouts ends the round and sends both peers to Results with the joiner 1st.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results) && result(app).is_some())
    });

    for app in [&mut host, &mut client] {
        let res = result(app).unwrap();
        assert_eq!(res.placements.len(), 2);
        assert!(joiners(res.placements[0].player));
        assert_eq!(res.placements[0].place, 1);
        assert!(hosts(res.placements[1].player));
        assert_eq!(res.placements[1].place, 2);
        assert!(res.summary.contains("2 · "), "{}", res.summary);
    }
}

#[test]
fn round_ending_on_time_finishes_with_placements() {
    let (mut host, mut client) = shooter3d_pair_with(Shooter3dRules {
        countdown: Duration::ZERO,
        time_limit_override: Some(Duration::from_millis(450)),
        ..default()
    });

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results) && result(app).is_some())
    });

    for app in [&mut host, &mut client] {
        let res = result(app).unwrap();
        assert_eq!(res.placements.len(), 2);
        // Nobody scored before time ran out, so both share 1st place.
        assert_eq!(res.placements[0].place, 1);
        assert_eq!(res.placements[1].place, 1);
    }
}

#[test]
fn host_settings_set_knockout_target_and_time_limit_for_both_peers() {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.set_setting(KNOCKOUTS_TO_WIN_SETTING, 15);
    host.set_setting(TIME_LIMIT_SETTING, 4);

    host.start_minigame(Minigame::Shooter3d);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(PHASE) && round_clock(app).is_some())
    });

    for app in [&mut host, &mut client] {
        let (start, clock) = round_clock(app).unwrap();
        assert_eq!(clock.target_knockouts, 15);
        // 4 minutes at 128 Hz = 30,720 ticks.
        assert_eq!(clock.end_tick - start.0, 4 * 60 * 128);
    }
}

#[test]
fn every_peer_plays_the_arena_the_host_picked() {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    let on = |app: &mut TestApp, arena: ArenaId| {
        let world = app.0.world_mut();
        world
            .query::<&ArenaId>()
            .single(world)
            .is_ok_and(|id| *id == arena)
            && arena_colliders(app) == colliders_in(arena.layout())
    };

    // Two rounds in a row on different arenas: nothing of the first is left in the second.
    for arena in [ArenaId::Bridge, ArenaId::Pyramid] {
        host.set_setting(ARENA_SETTING, arena as u32);
        host.start_minigame(Minigame::Shooter3d);
        update_until(&mut [&mut host, &mut client], |apps| {
            apps.iter_mut()
                .all(|app| on(app, arena) && shooters(app).len() == 2)
        });
        // The host has the first seat. Which one the world lists first can change as their inputs
        // arrive.
        let mut starts = shooters(&mut host);
        starts.sort_by_key(|shooter| joiners(shooter.0));
        for (shooter, &spawn) in starts.iter().zip(arena.layout().spawns) {
            let at = shooter.1;
            assert!(at.distance(body_center_from_feet(spawn)) < 0.1, "{at}");
        }

        // Someone who joins mid-round is told too.
        let mut watcher = watcher_joins(&mut host, &mut [&mut client], 2);
        update_until(&mut [&mut watcher, &mut host, &mut client], |apps| {
            on(apps[0], arena)
        });
        watcher.leave();

        ReturnToLobby.apply(host.0.world_mut());
        update_until(&mut [&mut host, &mut client, &mut watcher], |apps| {
            apps[..2]
                .iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Lobby) && arena_colliders(app) == 0)
                && apps[0].players() == 2
        });
    }
}

#[test]
fn a_late_joiner_watches_the_players_and_switches_between_them() {
    let (mut host, mut client) = shooter3d_pair_with(Shooter3dRules {
        countdown: Duration::ZERO,
        knockouts_to_win_override: Some(1),
        ..default()
    });
    let mut watcher = watcher_joins(&mut host, &mut [&mut client], 2);

    // The watcher only sees the players: it has no shooter, and simulates nobody's.
    for (owner, _, _, _, predicted, has_body) in shooters(&mut watcher) {
        assert!(!predicted && !has_body, "{owner:?}");
    }
    assert_eq!(shooters(&mut host).len(), 2);
    assert_eq!(watched(&host), None);
    assert_eq!(watched(&client), None);

    // Strafe right, Fire and Strafe left each switch once per press, however long they're held.
    let first = watched(&watcher).unwrap();
    assert!(hosts(first), "the host has the first seat, not {first:?}");
    let mut all = [&mut watcher, &mut host, &mut client];
    hold(all[0], KeyCode::KeyD);
    update_until(&mut all, |apps| watched(apps[0]).is_some_and(joiners));
    update_for(&mut all, Duration::from_millis(100));
    assert!(watched(all[0]).is_some_and(joiners));
    release(all[0], KeyCode::KeyD);

    hold_mouse(all[0], MouseButton::Left);
    update_until(&mut all, |apps| watched(apps[0]).is_some_and(hosts));
    update_for(&mut all, Duration::from_millis(100));
    assert!(watched(all[0]).is_some_and(hosts));
    // Fire only switched players: a watcher can't shoot.
    assert!(
        all.iter_mut()
            .all(|app| paint_ball_shooters(app).is_empty())
    );
    release_mouse(all[0], MouseButton::Left);

    hold(all[0], KeyCode::KeyA);
    update_until(&mut all, |apps| watched(apps[0]).is_some_and(joiners));
    release(all[0], KeyCode::KeyA);

    // It sees the joiner's shots and the host's health, and follows the round to its result.
    line_up_joiner_shot(&mut host, &mut client);
    hold_mouse(&mut client, MouseButton::Left);
    let mut all = [&mut watcher, &mut host, &mut client];
    update_until(&mut all, |apps| {
        paint_ball_shooters(apps[0]).into_iter().any(joiners)
    });
    update_until(&mut all, |apps| {
        health_of(apps[0], hosts).is_some_and(|health| health < MAX_HEALTH)
    });
    update_until(&mut all, |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results) && result(app).is_some())
    });
    let result = result(&mut watcher).unwrap();
    assert_eq!(result.placements.len(), 2, "the watcher isn't placed");
    assert_eq!(watched(&watcher), None);
}

#[test]
fn a_watcher_moves_on_when_the_player_they_watch_leaves() {
    let (mut host, mut client, addr) = connected_pair();
    let mut third = TestApp::join(addr);
    host.0.world_mut().insert_resource(Shooter3dRules {
        countdown: Duration::ZERO,
        ..default()
    });
    update_until(&mut [&mut host, &mut client, &mut third], |apps| {
        apps[0].players() == 3
    });
    host.start_minigame(Minigame::Shooter3d);
    update_until(&mut [&mut host, &mut client, &mut third], |apps| {
        apps.iter_mut().all(|app| shooters(app).len() == 3)
    });
    let mut watcher = watcher_joins(&mut host, &mut [&mut client, &mut third], 3);

    // Watch the last seat: whoever that is, it isn't the host.
    let mut all = [&mut watcher, &mut host, &mut client, &mut third];
    hold(all[0], KeyCode::KeyA);
    update_until(&mut all, |apps| watched(apps[0]).is_some_and(joiners));
    release(all[0], KeyCode::KeyA);
    let leaver = watched(&watcher).unwrap();

    let (gone, kept) = if own_id(&mut client) == Some(leaver) {
        (&mut client, &mut third)
    } else {
        (&mut third, &mut client)
    };
    assert_eq!(own_id(gone), Some(leaver));
    gone.leave();
    update_until(&mut [&mut watcher, &mut host, kept, gone], |apps| {
        shooters(apps[0]).len() == 2 && watched(apps[0]).is_some_and(hosts)
    });
    // Two players are left, so the round goes on.
    assert_eq!(host.phase(), Some(PHASE));
    assert_eq!(watcher.phase(), Some(PHASE));
}
