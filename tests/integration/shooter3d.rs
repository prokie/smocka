//! 3D Shooter integration tests: starting the arena, player spawning/replication, walking,
//! jumping, look angles, firing, damage, knockouts, respawning, spawn shield, settings, winning
//! by knockouts, ending on time, and abandoning.

use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use avian3d::prelude::{Physics, PhysicsTime, Position, RigidBody};
use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::countdown::StartTick;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::shooter3d::arena::{ArenaCollider, COURTYARD};
use smocka::minigames::shooter3d::body::{
    Health, Shooter, ShooterKnockedOut, ShooterState, SpawnShield, body_center_from_feet,
    normalize_angle,
};
use smocka::minigames::shooter3d::config::MAX_HEALTH;
use smocka::minigames::shooter3d::round::{RoundClock, Scoreboard, Shooter3dRules};
use smocka::minigames::shooter3d::shots::LocalHitConfirmed;
use smocka::minigames::shooter3d::{
    KNOCKOUTS_TO_WIN_SETTING, LookAngles, PHASE, TIME_LIMIT_SETTING,
};
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_until};

fn arena_colliders(app: &mut TestApp) -> usize {
    app.0
        .world_mut()
        .query_filtered::<(), With<ArenaCollider>>()
        .iter(app.0.world())
        .count()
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
    let expected_colliders = COURTYARD.blocks.len() + COURTYARD.ramps.len();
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
    let expected_colliders = COURTYARD.blocks.len() + COURTYARD.ramps.len();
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
    #[derive(Resource, Default)]
    struct KnockoutsSeen(u32);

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
    host.0.init_resource::<KnockoutsSeen>();
    host.0.add_observer(
        |_trigger: On<ShooterKnockedOut>, mut seen: ResMut<KnockoutsSeen>| {
            seen.0 += 1;
        },
    );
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

    assert_eq!(host.0.world().resource::<KnockoutsSeen>().0, 1);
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
