//! 3D Shooter integration tests: starting the arena on host and joiner, replicating the countdown,
//! spawning static colliders, and abandoning when fewer than two players remain.

use avian3d::prelude::{Physics, PhysicsTime};
use bevy::prelude::{Time, With};
use smocka::minigames::Minigame;
use smocka::minigames::countdown::StartTick;
use smocka::minigames::shooter3d::PHASE;
use smocka::minigames::shooter3d::arena::{ArenaCollider, COURTYARD};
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
        })
    });

    assert!(!physics_paused(&host));
    assert!(!physics_paused(&client));

    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && arena_colliders(apps[0]) == 0
    });
    assert!(physics_paused(&host));
}
