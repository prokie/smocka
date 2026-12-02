//! 3D Shooter integration tests: starting the arena, player spawning/replication, walking,
//! jumping, look angles, and abandoning when fewer than two players remain.

use std::time::Duration;

use avian3d::prelude::{Physics, PhysicsTime, Position, RigidBody};
use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::countdown::StartTick;
use smocka::minigames::shooter3d::arena::{ArenaCollider, COURTYARD};
use smocka::minigames::shooter3d::body::{Shooter, ShooterState, normalize_angle};
use smocka::minigames::shooter3d::round::Shooter3dRules;
use smocka::minigames::shooter3d::{LookAngles, PHASE};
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

fn shooters(app: &mut TestApp) -> Vec<(PeerId, Vec3, ShooterState, bool, bool)> {
    app.0
        .world_mut()
        .query::<(
            &Shooter,
            &Position,
            &ShooterState,
            Has<Predicted>,
            Has<RigidBody>,
        )>()
        .iter(app.0.world())
        .map(|(shooter, pos, state, predicted, has_body)| {
            (shooter.owner, pos.0, *state, predicted, has_body)
        })
        .collect()
}

fn shooter_of(
    app: &mut TestApp,
    is_owner: impl Fn(PeerId) -> bool,
) -> Option<(Vec3, ShooterState)> {
    shooters(app)
        .into_iter()
        .find(|(owner, _, _, _, _)| is_owner(*owner))
        .map(|(_, pos, state, _, _)| (pos, state))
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

/// Start a host and joiner in 3D Shooter with zero countdown, once both see both shooters.
fn shooter3d_pair() -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    host.0
        .world_mut()
        .resource_mut::<Shooter3dRules>()
        .countdown = Duration::ZERO;
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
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
    (host, client)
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
    for (owner, _, _, predicted, has_body) in shooters(&mut client) {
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
