//! Shootout: every player gets a gunner on its own spawn point, on every peer, walks and aims
//! it, and the shootout is abandoned when the other players leave.

use std::f32::consts::FRAC_PI_2;
use std::time::{Duration, Instant};

use bevy::camera::{CameraProjection, ComputedCameraValues, RenderTargetInfo};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use lightyear::prelude::{Interpolated, PeerId, Predicted};
use smocka::camera::GameplayCamera;
use smocka::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use smocka::minigames::Minigame;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::settings::PublishedSettings;
use smocka::minigames::shootout::arena::ArenaId;
use smocka::minigames::shootout::config::{
    ARENA_HALF_HEIGHT, GUNNER_RADIUS, HITS_TO_KNOCK_OUT, PAINT_BALL_RADIUS, PICKUP_SPOTS,
    ROLL_COOLDOWN_SECONDS, ROLL_SECONDS, ROLL_SPEED, SPAWNS,
};
use smocka::minigames::shootout::gunner::{Gunner, GunnerState, Health};
use smocka::minigames::shootout::mortar::{Mortar, MortarAim, PaintBomb};
use smocka::minigames::shootout::pickups::{BuffKind, GunnerBuff, Pickup, PickupKind};
use smocka::minigames::shootout::roll::GunnerRolled;
use smocka::minigames::shootout::round::{ShootoutDirector, ShootoutRules};
use smocka::minigames::shootout::shots::{PaintBall, PaintBallPosition};
use smocka::minigames::shootout::team::{
    PickShootoutTeam, PlayerShootoutTeam, ShootoutMode, Team, TeamPick,
};
use smocka::minigames::shootout::zone::SafeZone;
use smocka::minigames::shootout::{
    ARENA_SETTING, BOUNCE_SETTING, HITS_TO_KNOCK_OUT_SETTING, MODE_SETTING,
};
use smocka::minigames::util::normalize_angle;
use smocka::network::LagPreset;
use smocka::party::PartyRules;
use smocka::players::Player;
use smocka::session::{OpenMinigameSetup, SessionPhase};

use crate::common::{
    TestApp, connected_pair, lagged_pair, update_for, update_until, update_until_within,
};

/// Each gunner this app can see: its player, its state, and whether it's predicted here
/// (rather than interpolated).
fn gunners(app: &mut TestApp) -> Vec<(PeerId, GunnerState, bool)> {
    app.0
        .world_mut()
        .query::<(&Gunner, &GunnerState, Has<Predicted>, Has<Interpolated>)>()
        .iter(app.0.world())
        .map(|(gunner, state, predicted, _)| (gunner.owner, *state, predicted))
        .collect()
}

/// The host's own player has a local peer id; the joiner's comes from netcode.
fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

/// Where the gunner whose player matches `is_owner` is on this app, if it has it.
fn position(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<Vec2> {
    gunners(app)
        .into_iter()
        .find(|(owner, _, _)| is_owner(*owner))
        .map(|(_, state, _)| state.position)
}

/// Which way the gunner whose player matches `is_owner` aims on this app, if it has it.
fn aim(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<f32> {
    gunners(app)
        .into_iter()
        .find(|(owner, _, _)| is_owner(*owner))
        .map(|(_, state, _)| state.aim)
}

fn close_angle(a: f32, b: f32) -> bool {
    normalize_angle(a - b).abs() < 0.05
}

fn hold(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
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

fn balls_from(app: &mut TestApp, is_shooter: impl Fn(PeerId) -> bool) -> Vec<PaintBall> {
    let world = app.0.world_mut();
    world
        .query::<&PaintBall>()
        .iter(world)
        .filter(|ball| is_shooter(ball.shooter))
        .copied()
        .collect()
}

fn health(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<u32> {
    let world = app.0.world_mut();
    world
        .query::<(&Gunner, &Health)>()
        .iter(world)
        .find(|(gunner, _)| is_owner(gunner.owner))
        .map(|(_, health)| health.remaining)
}

/// Give a headless app a 640×360 primary window and matching gameplay camera so mouse cursor
/// positions map directly onto the arena's world coordinates.
fn spawn_window_and_camera(app: &mut TestApp) -> Entity {
    let mut projection = OrthographicProjection::default_2d();
    projection.update(VIEW_WIDTH, VIEW_HEIGHT);
    let camera = Camera {
        computed: ComputedCameraValues {
            clip_from_view: projection.get_clip_from_view(),
            target_info: Some(RenderTargetInfo {
                physical_size: UVec2::new(VIEW_WIDTH as u32, VIEW_HEIGHT as u32),
                scale_factor: 1.0,
            }),
            ..default()
        },
        ..default()
    };
    let world = app.0.world_mut();
    world.spawn((GameplayCamera, camera, GlobalTransform::IDENTITY));
    world.spawn((Window::default(), PrimaryWindow)).id()
}

/// Host only: start shootouts at once, with no countdown, so tests needn't wait for it.
fn skip_countdown(host: &mut TestApp) {
    host.0.world_mut().resource_mut::<ShootoutRules>().countdown = Duration::ZERO;
}

/// Connect a host and a joiner, start a shootout with no countdown, and wait until both see both
/// gunners.
fn shootout_pair() -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Shootout))
                && gunners(app).len() == 2
        })
    });
    (host, client)
}

#[test]
fn every_player_gets_a_gunner_on_its_own_spawn_point_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    for app in [&mut host, &mut client] {
        let gunners = gunners(app);
        let positions: Vec<Vec2> = gunners.iter().map(|(_, state, _)| state.position).collect();
        assert!(
            positions.iter().all(|position| SPAWNS.contains(position)),
            "{positions:?}"
        );
        assert_ne!(positions[0], positions[1]);
    }
    // The joiner predicts their own gunner and interpolates the host's.
    for (owner, _, predicted) in gunners(&mut client) {
        assert_eq!(predicted, joiners(owner), "{owner:?}");
    }
    // The host holds both as they really are: it would skip interpolated ones when walking them.
    let world = host.0.world_mut();
    let interpolated = world
        .query_filtered::<(), (With<Gunner>, With<Interpolated>)>()
        .iter(world)
        .count();
    assert_eq!(interpolated, 0);
}

#[test]
fn nobody_walks_or_shoots_until_the_countdown_is_over() {
    let (mut host, mut client, _) = connected_pair();
    host.0.world_mut().resource_mut::<ShootoutRules>().countdown = Duration::from_secs(2);
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Shootout);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| gunners(app).len() == 2)
    });
    let spawn = position(&mut host, joiners).unwrap();

    // The joiner walks into the arena and the host fires, but nothing happens until the start.
    // That's long enough for the joiner's input to reach the host; their own, predicted gunner
    // would move at once.
    hold(&mut client, KeyCode::KeyW);
    hold(&mut client, KeyCode::KeyA);
    hold_mouse(&mut host, MouseButton::Left);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(800));
    for app in [&mut host, &mut client] {
        assert_eq!(position(app, joiners), Some(spawn));
        assert!(balls_from(app, hosts).is_empty());
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            position(app, joiners).is_some_and(|now| now != spawn)
                && !balls_from(app, hosts).is_empty()
        })
    });
}

#[test]
fn the_shootout_is_abandoned_when_the_other_player_leaves() {
    let (mut host, mut client) = shootout_pair();
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && gunners(apps[0]).is_empty()
    });
}

#[test]
fn the_joiner_walks_their_gunner_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    let start = position(&mut host, joiners).unwrap();
    // The joiner starts in the bottom right corner: walk up and left, into the arena.
    hold(&mut client, KeyCode::KeyW);
    hold(&mut client, KeyCode::KeyA);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            position(app, joiners)
                .is_some_and(|now| now.x < start.x - 20.0 && now.y > start.y + 20.0)
        })
    });
    // Nobody touched the host's gunner.
    assert!(SPAWNS.contains(&position(&mut host, hosts).unwrap()));
}

#[test]
fn the_host_walks_their_gunner_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    let start = position(&mut host, hosts).unwrap();
    hold(&mut host, KeyCode::ArrowRight);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| position(app, hosts).is_some_and(|now| now.x > start.x + 30.0))
    });
}

#[test]
fn the_joiner_aims_with_the_right_stick_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    let mut gamepad = Gamepad::default();
    gamepad.analog_mut().set(GamepadAxis::RightStickX, 0.0);
    gamepad.analog_mut().set(GamepadAxis::RightStickY, 1.0);
    let gamepad_entity = client.0.world_mut().spawn(gamepad).id();

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| aim(app, joiners).is_some_and(|now| close_angle(now, FRAC_PI_2)))
    });

    // Releasing the stick keeps the gunner aimed up.
    {
        let mut gamepad = client
            .0
            .world_mut()
            .get_mut::<Gamepad>(gamepad_entity)
            .unwrap();
        gamepad.analog_mut().set(GamepadAxis::RightStickX, 0.0);
        gamepad.analog_mut().set(GamepadAxis::RightStickY, 0.0);
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(100));
    for app in [&mut host, &mut client] {
        let now = aim(app, joiners).unwrap();
        assert!(close_angle(now, FRAC_PI_2), "{now}");
    }
}

#[test]
fn the_host_aims_with_the_mouse_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    let start = position(&mut host, hosts).unwrap();
    let window = spawn_window_and_camera(&mut host);

    // Top-middle of the 640×360 window maps to world (0, 180).
    let target = Vec2::new(0.0, VIEW_HEIGHT / 2.0);
    let expected = (target - start).to_angle();
    host.0
        .world_mut()
        .get_mut::<Window>(window)
        .unwrap()
        .set_cursor_position(Some(Vec2::new(VIEW_WIDTH / 2.0, 0.0)));

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| aim(app, hosts).is_some_and(|now| close_angle(now, expected)))
    });

    // Moving the cursor to the bottom-left corner maps to world (-320, -180).
    let second_target = Vec2::new(-VIEW_WIDTH / 2.0, -VIEW_HEIGHT / 2.0);
    let second_expected = (second_target - start).to_angle();
    host.0
        .world_mut()
        .get_mut::<Window>(window)
        .unwrap()
        .set_cursor_position(Some(Vec2::new(0.0, VIEW_HEIGHT)));

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| aim(app, hosts).is_some_and(|now| close_angle(now, second_expected)))
    });
}

#[test]
fn firing_spawns_a_paint_ball_locally_for_the_shooter_and_on_other_peers() {
    let (mut host, mut client) = shootout_pair();

    // Joiner fires with the default left mouse button binding: spawns a cosmetic ball on the
    // joiner immediately and an authoritative ball on the host (no duplicate on the joiner).
    hold_mouse(&mut client, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        !balls_from(apps[0], joiners).is_empty() && !balls_from(apps[1], joiners).is_empty()
    });
    assert!(
        balls_from(&mut host, joiners)
            .iter()
            .all(|b| b.authoritative)
    );
    assert!(
        balls_from(&mut client, joiners)
            .iter()
            .all(|b| !b.authoritative)
    );
    assert_eq!(balls_from(&mut client, joiners).len(), 1);

    // Host fires: joiner receives ShotFired and spawns a cosmetic ball for it.
    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        !balls_from(apps[0], hosts).is_empty() && !balls_from(apps[1], hosts).is_empty()
    });
    assert!(balls_from(&mut host, hosts).iter().all(|b| b.authoritative));
    assert!(
        balls_from(&mut client, hosts)
            .iter()
            .all(|b| !b.authoritative)
    );
}

#[test]
fn cover_blocks_shots_between_opposite_corners() {
    let (mut host, mut client) = shootout_pair();
    // Default spawns (-280, 140) and (280, -140) aim straight at (0, 0), through the middle cover.
    hold_mouse(&mut host, MouseButton::Left);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(500));
    assert_eq!(health(&mut host, joiners), Some(HITS_TO_KNOCK_OUT));
    assert_eq!(health(&mut client, joiners), Some(HITS_TO_KNOCK_OUT));
}

#[test]
fn knocking_out_the_other_gunner_wins_the_shootout_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    // Put both gunners in the clear top lane facing each other.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = Vec2::new(-100.0, 140.0);
                state.aim = 0.0;
            } else {
                state.position = Vec2::new(100.0, 140.0);
                state.aim = std::f32::consts::PI;
            }
        }
    }
    // Wait for the joiner to receive the repositioned gunner, then aim left with the right stick
    // and hold left click to knock out the host.
    update_until(&mut [&mut host, &mut client], |apps| {
        position(apps[1], joiners).is_some_and(|p| p.distance(Vec2::new(100.0, 140.0)) < 1.0)
    });
    let mut gamepad = Gamepad::default();
    gamepad.analog_mut().set(GamepadAxis::RightStickX, -1.0);
    gamepad.analog_mut().set(GamepadAxis::RightStickY, 0.0);
    client.0.world_mut().spawn(gamepad);
    hold_mouse(&mut client, MouseButton::Left);

    // First verify damage replicates before the knockout.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| health(app, hosts).is_some_and(|hp| hp < HITS_TO_KNOCK_OUT))
    });

    // Keep firing until the host's gunner is knocked out and both peers reach Results.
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

/// How many dodge rolls this app has noticed since [`count_rolls`].
#[derive(Resource, Default)]
struct RollsSeen(usize);

fn count_rolls(app: &mut TestApp) {
    app.0.init_resource::<RollsSeen>();
    app.0
        .add_observer(|_: On<GunnerRolled>, mut rolls: ResMut<RollsSeen>| rolls.0 += 1);
}

fn rolls_seen(app: &TestApp) -> usize {
    app.0.world().resource::<RollsSeen>().0
}

/// Holding the roll key without walking rolls the joiner's gunner the way it aims, once per
/// cooldown, and every peer sees the same.
fn check_rolling(host: &mut TestApp, client: &mut TestApp) {
    for app in [&mut *host, &mut *client] {
        count_rolls(app);
    }
    // On the open top lane, aiming left along it.
    let start = Vec2::new(200.0, 140.0);
    let world = host.0.world_mut();
    for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
        if joiners(gunner.owner) {
            state.position = start;
            state.aim = std::f32::consts::PI;
        }
    }
    update_until(&mut [host, client], |apps| {
        position(apps[1], joiners).is_some_and(|now| now.distance(start) < 1.0)
    });
    hold(client, KeyCode::Space);
    update_until(&mut [host, client], |apps| {
        apps.iter_mut().all(|app| {
            position(app, joiners).is_some_and(|now| now.distance(start) > 5.0)
                && rolls_seen(app) == 1
        })
    });
    // Long enough for the roll to end everywhere, and well short of the next.
    let mut peers = [&mut *host, &mut *client];
    update_for(
        &mut peers,
        Duration::from_secs_f32(ROLL_COOLDOWN_SECONDS / 2.0),
    );
    for app in peers {
        let rolled = position(app, joiners).unwrap().distance(start);
        assert!(
            (rolled - ROLL_SPEED * ROLL_SECONDS).abs() < 2.0 * GUNNER_RADIUS / 5.0,
            "rolled {rolled}"
        );
        assert_eq!(rolls_seen(app), 1);
    }
    // Still held, so it rolls again once it can.
    update_until(&mut [host, client], |apps| {
        apps.iter().all(|app| rolls_seen(app) == 2)
    });
}

#[test]
fn the_joiner_dodge_rolls_once_per_cooldown_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    check_rolling(&mut host, &mut client);
}

#[test]
fn a_dodge_roll_looks_the_same_on_every_peer_over_an_average_connection() {
    let (mut host, mut client) = lagged_pair(LagPreset::Average);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| apps[0].players() == 2,
    );
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| apps.iter_mut().all(|app| gunners(app).len() == 2),
    );
    check_rolling(&mut host, &mut client);
}

#[test]
fn gunners_collide_and_push_each_other_apart_on_every_peer() {
    let (mut host, mut client) = shootout_pair();
    // Place the host just left of the joiner on the open top lane.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = Vec2::new(-10.0, 140.0);
            } else {
                state.position = Vec2::new(15.0, 140.0);
            }
        }
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        position(apps[1], joiners).is_some_and(|p| p.distance(Vec2::new(15.0, 140.0)) < 1.0)
    });

    // Host walks right into the joiner: pushes the joiner along without ever overlapping it.
    hold(&mut host, KeyCode::KeyD);
    update_until(&mut [&mut host, &mut client], |apps| {
        for app in apps.iter_mut() {
            if let (Some(a), Some(b)) = (position(app, hosts), position(app, joiners)) {
                assert!(
                    a.distance(b) >= 2.0 * GUNNER_RADIUS - 1.5,
                    "gunners overlapped: {a} and {b} (dist {})",
                    a.distance(b)
                );
            }
        }
        apps.iter_mut()
            .all(|app| position(app, joiners).is_some_and(|p| p.x > 35.0))
    });
}

#[test]
fn parties_include_shootout_by_default() {
    assert!(PartyRules::default().games.contains(&Minigame::Shootout));
}

fn hits_to_knock_out(app: &mut TestApp) -> Option<u32> {
    app.0
        .world_mut()
        .query::<&PublishedSettings>()
        .iter(app.0.world())
        .next()
        .map(|settings| settings.get(HITS_TO_KNOCK_OUT_SETTING))
}

#[test]
fn the_host_picks_how_many_hits_knock_a_gunner_out_and_joiners_see_it() {
    let (mut host, mut client, _) = connected_pair();
    host.set_setting(HITS_TO_KNOCK_OUT_SETTING, 1);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].players() == 2 && hits_to_knock_out(apps[1]) == Some(1)
    });

    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Shootout))
                && health(app, hosts) == Some(1)
                && health(app, joiners) == Some(1)
        })
    });

    // Clear line of sight on the top lane: one single hit from the host knocks out the joiner.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = Vec2::new(-100.0, 140.0);
                state.aim = 0.0;
            } else {
                state.position = Vec2::new(100.0, 140.0);
                state.aim = std::f32::consts::PI;
            }
        }
    }
    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
}

#[test]
fn a_shootout_holds_up_over_an_average_connection_and_catches_up_incoming_shots() {
    let (mut host, mut client) = lagged_pair(LagPreset::Average);
    host.set_setting(HITS_TO_KNOCK_OUT_SETTING, 2);
    // Wait for Lightyear's 3-ping `RemoteTimeline` handshake and a realistic RTT sample before
    // firing: `receive_shots` needs `last_received_tick` to catch up incoming shots (real matches
    // always spend time in the lobby, setup and countdown first).
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| {
            apps[0].players() == 2
                && hits_to_knock_out(apps[1]) == Some(2)
                && apps[1].remote_timeline_ready()
                && apps[1]
                    .round_trip()
                    .is_some_and(|rtt| rtt >= Duration::from_millis(70))
        },
    );
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| {
            apps.iter_mut().all(|app| {
                app.phase() == Some(SessionPhase::Playing(Minigame::Shootout))
                    && gunners(app).len() == 2
            })
        },
    );

    // Line both gunners up along the clear top lane, far enough apart that the shot is still in
    // flight when the joiner receives it over ~50 ms one-way lag.
    let origin_x = -240.0;
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = Vec2::new(origin_x, 140.0);
                state.aim = 0.0;
            } else {
                state.position = Vec2::new(240.0, 140.0);
                state.aim = std::f32::consts::PI;
            }
        }
    }

    hold_mouse(&mut host, MouseButton::Left);
    // Wait until the joiner has spawned a cosmetic ball for the host's shot, and verify it was
    // caught up well past the host's barrel (over ~50 ms at 600 units/s it travels ~30 units).
    let mut first_joiner_ball_x = None;
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| {
            let world = apps[1].0.world_mut();
            if let Some((_, pos)) = world
                .query::<(&PaintBall, &PaintBallPosition)>()
                .iter(world)
                .find(|(ball, _)| hosts(ball.shooter))
            {
                first_joiner_ball_x = Some(pos.0.x);
                true
            } else {
                false
            }
        },
    );
    let muzzle_x = origin_x + smocka::minigames::shootout::config::MUZZLE_OFFSET;
    let seen_x = first_joiner_ball_x.unwrap();
    assert!(
        seen_x > muzzle_x + 10.0,
        "incoming shot should catch up past muzzle ({muzzle_x}), saw {seen_x}"
    );

    // Keep firing until the joiner is knocked out and both peers finish cleanly.
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(15),
        |apps| {
            apps.iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Results))
        },
    );
    for app in [&mut host, &mut client] {
        let world = app.0.world_mut();
        let result = world.query::<&MinigameResult>().single(world).unwrap();
        assert!(hosts(result.placements[0].player));
        assert!(joiners(result.placements[1].player));
    }
}

/// Host only: put both gunners on opposite sides of the centre cover block at (0, 0), and aim the
/// host's at the top border wall midway between them, so that a single bounce lands on the joiner.
fn line_up_bank_shot(host: &mut TestApp) {
    let top_bounce_y = ARENA_HALF_HEIGHT - PAINT_BALL_RADIUS;
    let bank_angle = Vec2::new(80.0, top_bounce_y).to_angle();
    let world = host.0.world_mut();
    for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
        if hosts(gunner.owner) {
            state.position = Vec2::new(-80.0, 0.0);
            state.aim = bank_angle;
        } else {
            state.position = Vec2::new(80.0, 0.0);
            state.aim = std::f32::consts::PI;
        }
    }
}

#[test]
fn a_bank_shot_ricochets_off_the_top_wall_and_hits_a_gunner_behind_cover() {
    let (mut host, mut client) = shootout_pair();
    line_up_bank_shot(&mut host);

    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| health(app, joiners).is_some_and(|hp| hp < HITS_TO_KNOCK_OUT))
    });
}

#[test]
fn paint_balls_splat_on_the_first_wall_on_every_peer_when_the_host_turns_bouncing_off() {
    let (mut host, mut client, _) = connected_pair();
    host.set_setting(BOUNCE_SETTING, 0);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].players() == 2 && {
            let world = apps[1].0.world_mut();
            world
                .query::<&PublishedSettings>()
                .iter(world)
                .any(|settings| settings.get(BOUNCE_SETTING) == 0)
        }
    });
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| gunners(app).len() == 2)
    });
    line_up_bank_shot(&mut host);
    hold_mouse(&mut host, MouseButton::Left);
    hold_mouse(&mut client, MouseButton::Left);

    // Long enough for the host's first shots to reach the joiner if they bounced (about a second).
    // The host's go up at the wall, and would come back down after bouncing off it.
    let mut seen = [[false; 2]; 2];
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        update_for(&mut [&mut host, &mut client], Duration::from_millis(5));
        for (app, seen) in [&mut host, &mut client].into_iter().zip(&mut seen) {
            let (from_host, from_joiner) = (balls_from(app, hosts), balls_from(app, joiners));
            seen[0] |= !from_host.is_empty();
            seen[1] |= !from_joiner.is_empty();
            for ball in from_host.iter().chain(&from_joiner) {
                assert_eq!(ball.bounces_left, 0, "{ball:?}");
            }
            for ball in from_host {
                assert!(ball.velocity.y > 0.0, "bounced: {ball:?}");
            }
        }
    }
    assert_eq!(seen, [[true; 2]; 2], "each peer should see both fire");
    assert_eq!(health(&mut host, joiners), Some(HITS_TO_KNOCK_OUT));
}

#[test]
fn centre_pickups_spawn_replicate_and_apply_spread_and_shield_effects() {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<ShootoutRules>() = ShootoutRules {
        pickup_first_delay: Duration::from_millis(50),
        pickup_interval: Duration::from_secs(60),
        ..ShootoutRules::default()
    };
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);

    // Wait for the host to spawn a centre pickup and replicate it to the joiner.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            world
                .query::<&Pickup>()
                .iter(world)
                .any(|pickup| PICKUP_SPOTS.contains(&pickup.position))
        })
    });

    // Replace the random pickup with Spread right under the host's gunner.
    let spot = PICKUP_SPOTS[0];
    {
        let world = host.0.world_mut();
        let existing: Vec<Entity> = world
            .query_filtered::<Entity, With<Pickup>>()
            .iter(world)
            .collect();
        for entity in existing {
            world.despawn(entity);
        }
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = spot;
                state.aim = 0.0;
            }
        }
        world.spawn((
            Pickup {
                kind: PickupKind::Spread,
                position: spot,
            },
            DespawnOnExit(SessionPhase::Playing(Minigame::Shootout)),
            lightyear::prelude::Replicate::to_clients(lightyear::prelude::NetworkTarget::All),
        ));
    }

    // Host collects Spread and replicates the buff to the joiner.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            world
                .query::<(&Gunner, &GunnerBuff)>()
                .iter(world)
                .any(|(gunner, buff)| {
                    hosts(gunner.owner)
                        && buff.0.is_some_and(|active| active.kind == BuffKind::Spread)
                })
        })
    });

    // Firing once with Spread spawns three paint balls on both host and joiner.
    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| balls_from(app, hosts).len() >= 3)
    });

    // Picking up Shield grants +1 HP above the starting max on both peers.
    {
        let world = host.0.world_mut();
        world.spawn((
            Pickup {
                kind: PickupKind::Shield,
                position: spot,
            },
            DespawnOnExit(SessionPhase::Playing(Minigame::Shootout)),
            lightyear::prelude::Replicate::to_clients(lightyear::prelude::NetworkTarget::All),
        ));
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| health(app, hosts) == Some(HITS_TO_KNOCK_OUT + 1))
    });
}

#[test]
fn sudden_death_shrinks_the_safe_zone_and_knocks_out_a_gunner_outside_it() {
    let (mut host, mut client, _) = connected_pair();
    host.set_setting(HITS_TO_KNOCK_OUT_SETTING, 2);
    *host.0.world_mut().resource_mut::<ShootoutRules>() = ShootoutRules {
        sudden_death_delay: Duration::from_millis(80),
        sudden_death_shrink: Duration::from_millis(120),
        zone_damage_interval: Duration::from_millis(80),
        ..ShootoutRules::default()
    };
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].players() == 2 && hits_to_knock_out(apps[1]) == Some(2)
    });
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Shootout))
                && gunners(app).len() == 2
        })
    });

    // Move the host safely inside the final safe zone; leave the joiner out in the corner.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = Vec2::new(0.0, 48.0);
            }
        }
    }

    // Both peers see the safe zone activate and shrink.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            world
                .query::<&SafeZone>()
                .iter(world)
                .any(|zone| zone.active && zone.half_width < 200.0)
        })
    });

    // The joiner outside the zone is knocked out and the host wins on both peers.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
    for app in [&mut host, &mut client] {
        let world = app.0.world_mut();
        let result = world.query::<&MinigameResult>().single(world).unwrap();
        assert!(hosts(result.placements[0].player));
        assert!(joiners(result.placements[1].player));
    }
}

/// Connect a host and two joiners ("Bo" and "Cy"), open Shootout setup in Teams mode with 1 hit
/// to knock out, put host & Bo on Blue and Cy on Red, and start the round.
fn team_shootout_trio() -> (TestApp, TestApp, TestApp, PeerId, PeerId, PeerId) {
    let mut host = TestApp::host();
    let addr = host.host_addr();
    let mut blue_mate = TestApp::join_as(addr, "Bo");
    let mut red_foe = TestApp::join_as(addr, "Cy");
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });

    host.set_setting(HITS_TO_KNOCK_OUT_SETTING, 1);
    host.set_setting(MODE_SETTING, ShootoutMode::Teams as u32);
    OpenMinigameSetup(Minigame::Shootout).apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Setup(Minigame::Shootout)))
    });

    PickShootoutTeam(TeamPick::Blue).apply(host.0.world_mut());
    PickShootoutTeam(TeamPick::Blue).apply(blue_mate.0.world_mut());
    PickShootoutTeam(TeamPick::Red).apply(red_foe.0.world_mut());

    let host_id = host
        .player_list()
        .into_iter()
        .find(|p| p.is_host())
        .unwrap()
        .id;
    let bo_id = host.player_named("Bo").unwrap().id;
    let cy_id = host.player_named("Cy").unwrap().id;

    let picked_team = |app: &mut TestApp, owner: PeerId| -> Option<TeamPick> {
        let world = app.0.world_mut();
        world
            .query::<(&Player, &PlayerShootoutTeam)>()
            .iter(world)
            .find(|(player, _)| player.id == owner)
            .map(|(_, team)| team.0)
    };
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut().all(|app| {
            picked_team(app, host_id) == Some(TeamPick::Blue)
                && picked_team(app, bo_id) == Some(TeamPick::Blue)
                && picked_team(app, cy_id) == Some(TeamPick::Red)
        })
    });

    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Shootout))
                && gunners(app).len() == 3
        })
    });
    (host, blue_mate, red_foe, host_id, bo_id, cy_id)
}

#[test]
fn team_mode_uses_team_colors_sides_and_passes_shots_through_teammates() {
    let (mut host, mut blue_mate, mut red_foe, host_id, bo_id, cy_id) = team_shootout_trio();

    // Every peer sees Blue teammates on the left in Blue colour and Red on the right in Red colour.
    for app in [&mut host, &mut blue_mate, &mut red_foe] {
        let world = app.0.world_mut();
        for (gunner, state) in world.query::<(&Gunner, &GunnerState)>().iter(world) {
            if gunner.owner == cy_id {
                assert_eq!(gunner.team, Some(Team::Red));
                assert_eq!(gunner.color, Team::Red.color_index());
                assert!(
                    state.position.x > 0.0,
                    "Red should start on right: {state:?}"
                );
            } else {
                assert_eq!(gunner.team, Some(Team::Blue));
                assert_eq!(gunner.color, Team::Blue.color_index());
                assert!(
                    state.position.x < 0.0,
                    "Blue should start on left: {state:?}"
                );
            }
        }
    }

    // Line up host (Blue), Bo (Blue teammate in the middle) and Cy (Red enemy behind Bo) on the
    // clear top lane. Host's shot must pass harmlessly through Bo and knock out Cy.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if gunner.owner == host_id {
                state.position = Vec2::new(-140.0, 140.0);
                state.aim = 0.0;
            } else if gunner.owner == bo_id {
                state.position = Vec2::new(-40.0, 140.0);
                state.aim = 0.0;
            } else {
                state.position = Vec2::new(100.0, 140.0);
                state.aim = std::f32::consts::PI;
            }
        }
    }

    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });

    // Both Blue teammates tie for 1st (even though Bo stood right in front of the shot!), and Cy
    // places 3rd with Blue team winning.
    for app in [&mut host, &mut blue_mate, &mut red_foe] {
        let world = app.0.world_mut();
        let result = world.query::<&MinigameResult>().single(world).unwrap();
        assert_eq!(result.summary, "Blue team wins");
        assert_eq!(result.placements.len(), 3);
        let place_of = |id: PeerId| {
            result
                .placements
                .iter()
                .find(|p| p.player == id)
                .map(|p| (p.place, p.note.as_str()))
        };
        assert_eq!(place_of(host_id), Some((1, "Blue")));
        assert_eq!(place_of(bo_id), Some((1, "Blue")));
        assert_eq!(place_of(cy_id), Some((3, "Red")));
    }
}

#[test]
fn team_shootout_keeps_going_after_one_teammate_falls_and_both_teammates_win_together() {
    let (mut host, mut blue_mate, mut red_foe, host_id, bo_id, cy_id) = team_shootout_trio();

    // Put Bo (Blue) and Cy (Red) facing each other on the top lane, with host (Blue) safely below.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if gunner.owner == host_id {
                state.position = Vec2::new(-140.0, -140.0);
                state.aim = 0.0;
            } else if gunner.owner == bo_id {
                state.position = Vec2::new(-60.0, 140.0);
                state.aim = 0.0;
            } else {
                state.position = Vec2::new(60.0, 140.0);
                state.aim = std::f32::consts::PI;
            }
        }
    }
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        position(apps[2], |id| id == cy_id)
            .is_some_and(|p| p.distance(Vec2::new(60.0, 140.0)) < 1.0)
    });

    // Cy aims left and knocks out Bo.
    let mut gamepad = Gamepad::default();
    gamepad.analog_mut().set(GamepadAxis::RightStickX, -1.0);
    gamepad.analog_mut().set(GamepadAxis::RightStickY, 0.0);
    let cy_gamepad = red_foe.0.world_mut().spawn(gamepad).id();
    hold_mouse(&mut red_foe, MouseButton::Left);

    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut()
            .all(|app| health(app, |id| id == bo_id).is_none())
    });

    // Stop Cy firing and aiming left before staging the second duel on the clear bottom lane, so
    // neither Cy's held inputs nor a second ball still flying along the top lane can hit host.
    release_mouse(&mut red_foe, MouseButton::Left);
    {
        let mut gamepad = red_foe
            .0
            .world_mut()
            .get_mut::<Gamepad>(cy_gamepad)
            .unwrap();
        gamepad.analog_mut().set(GamepadAxis::RightStickX, 0.0);
        gamepad.analog_mut().set(GamepadAxis::RightStickY, 0.0);
    }
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        let world = apps[0].0.world_mut();
        world
            .query::<(
                &Gunner,
                &lightyear::prelude::input::native::ActionState<
                    smocka::minigames::shootout::ShootoutInput,
                >,
            )>()
            .iter(world)
            .any(|(g, input)| g.owner == cy_id && !input.0.fire && input.0.aim.is_none())
    });

    // Round must still be running: Blue (host) and Red (Cy) both have a survivor.
    assert_eq!(
        host.phase(),
        Some(SessionPhase::Playing(Minigame::Shootout))
    );

    // Now line host up behind Cy on the clear bottom lane and knock Cy out: both host and
    // knocked-out Bo win 1st together.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if gunner.owner == host_id {
                state.position = Vec2::new(-100.0, -140.0);
                state.aim = 0.0;
            } else if gunner.owner == cy_id {
                state.position = Vec2::new(100.0, -140.0);
                state.aim = 0.0;
            }
        }
    }
    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
    for app in [&mut host, &mut blue_mate, &mut red_foe] {
        let world = app.0.world_mut();
        let result = world.query::<&MinigameResult>().single(world).unwrap();
        assert_eq!(result.summary, "Blue team wins");
        let place_of = |id: PeerId| {
            result
                .placements
                .iter()
                .find(|p| p.player == id)
                .map(|p| p.place)
        };
        assert_eq!(place_of(host_id), Some(1));
        assert_eq!(place_of(bo_id), Some(1));
        assert_eq!(place_of(cy_id), Some(3));
    }
}

/// The mortar on this app, if there's one, where it aims, and whether it's predicted here.
fn mortar(app: &mut TestApp) -> Option<(Mortar, MortarAim, bool)> {
    let world = app.0.world_mut();
    world
        .query::<(&Mortar, &MortarAim, Has<Predicted>)>()
        .iter(world)
        .next()
        .map(|(mortar, aim, predicted)| (mortar.clone(), *aim, predicted))
}

fn bombs(app: &mut TestApp) -> Vec<PaintBomb> {
    let world = app.0.world_mut();
    world.query::<&PaintBomb>().iter(world).copied().collect()
}

/// Host only: put `owner`'s gunner at `position`, able to take `hits` more hits.
fn put(host: &mut TestApp, owner: PeerId, position: Vec2, hits: u32) {
    let world = host.0.world_mut();
    let mut gunners = world.query::<(&Gunner, &mut GunnerState, &mut Health)>();
    for (gunner, mut state, mut health) in gunners.iter_mut(world) {
        if gunner.owner == owner {
            state.position = position;
            health.remaining = hits;
        }
    }
}

/// Have the host shoot `victim`, and wait until every app sees them at a mortar.
fn send_to_a_mortar(apps: &mut [&mut TestApp], shooter: PeerId, victim: PeerId) {
    put(apps[0], shooter, Vec2::new(-60.0, 140.0), 3);
    put(apps[0], victim, Vec2::new(40.0, 140.0), 1);
    let world = apps[0].0.world_mut();
    for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
        if gunner.owner == shooter {
            state.aim = 0.0;
        }
    }
    hold_mouse(apps[0], MouseButton::Left);
    update_until(apps, |apps| {
        apps.iter_mut()
            .all(|app| mortar(app).is_some_and(|(mortar, ..)| mortar.owner == victim))
    });
    release_mouse(apps[0], MouseButton::Left);
}

#[test]
fn whoever_is_knocked_out_fires_a_paint_mortar_at_those_still_standing() {
    let (mut host, mut bo, addr) = connected_pair();
    let mut cy = TestApp::join(addr);
    update_until_within(
        &mut [&mut host, &mut bo, &mut cy],
        Duration::from_secs(15),
        |apps| apps.iter_mut().all(|app| app.players() == 3),
    );
    let ids: Vec<PeerId> = host.player_list().iter().map(|player| player.id).collect();
    let [ada_id, bo_id, cy_id] = ids[..] else {
        panic!("{ids:?}");
    };
    skip_countdown(&mut host);
    host.start_minigame(Minigame::Shootout);
    let apps = &mut [&mut host, &mut bo, &mut cy];
    update_until(apps, |apps| {
        apps.iter_mut().all(|app| gunners(app).len() == 3)
    });
    put(apps[0], cy_id, Vec2::new(200.0, -140.0), 3);
    send_to_a_mortar(apps, ada_id, bo_id);
    assert!(mortar(apps[1]).unwrap().2, "they predict their own mark");
    assert!(!mortar(apps[2]).unwrap().2, "nobody else does");

    // They aim with the keys they walked with, on every peer.
    let (_, before, _) = mortar(apps[0]).unwrap();
    hold(apps[1], KeyCode::KeyA);
    update_until(apps, |apps| {
        apps.iter_mut()
            .all(|app| mortar(app).unwrap().1.mark.x < before.mark.x - 10.0)
    });
    apps[1]
        .0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::KeyA);
    update_for(apps, Duration::from_millis(300));

    // Shooting fires at the mark, and everyone sees where the bomb lands before it does.
    let target = Vec2::new(200.0, -140.0);
    for app in [0, 1] {
        let world = apps[app].0.world_mut();
        let mut aims = world.query::<&mut MortarAim>();
        aims.single_mut(world).unwrap().mark = target;
    }
    hold_mouse(apps[1], MouseButton::Left);
    update_until(apps, |apps| {
        apps.iter_mut().all(|app| !bombs(app).is_empty())
    });
    release_mouse(apps[1], MouseButton::Left);
    let is = |id: PeerId| move |owner: PeerId| owner == id;
    for app in apps.iter_mut() {
        let bomb = bombs(app)[0];
        assert_eq!(bomb.fired_by, bo_id);
        assert!(bomb.target.distance(target) < 1.0, "{bomb:?}");
        assert_eq!(health(app, is(cy_id)), Some(3), "it's still in the air");
    }

    // It hits whoever is still there, once, and nobody else.
    update_until(apps, |apps| {
        apps.iter_mut().all(|app| health(app, is(cy_id)) == Some(2))
    });
    update_until(apps, |apps| {
        apps.iter_mut().all(|app| bombs(app).is_empty())
    });
    for app in apps.iter_mut() {
        assert_eq!(health(app, is(cy_id)), Some(2));
        assert_eq!(health(app, is(ada_id)), Some(3));
    }

    // Leaving frees the mortar.
    apps[1].leave();
    update_until(apps, |apps| {
        mortar(apps[0]).is_none() && mortar(apps[2]).is_none()
    });
}

#[test]
fn a_mortar_spares_its_own_team_and_can_win_the_shootout() {
    let (mut host, mut blue_mate, mut red_foe, host_id, bo_id, cy_id) = team_shootout_trio();
    let apps = &mut [&mut host, &mut blue_mate, &mut red_foe];
    let middle = Vec2::new(-200.0, -140.0);
    put(apps[0], host_id, middle, 1);
    {
        // Knock Bo out as a paint ball would, without having to aim one.
        let world = apps[0].0.world_mut();
        let (entity, gunner) = world
            .query::<(Entity, &Gunner)>()
            .iter(world)
            .find(|(_, gunner)| gunner.owner == bo_id)
            .map(|(entity, gunner)| (entity, gunner.clone()))
            .unwrap();
        let tick = world.resource::<lightyear::prelude::LocalTimeline>().tick();
        world
            .resource_mut::<ShootoutDirector>()
            .record_knockout(gunner, tick, middle);
        world.despawn(entity);
    }
    update_until(apps, |apps| {
        apps.iter_mut()
            .all(|app| mortar(app).is_some_and(|(mortar, ..)| mortar.team == Some(Team::Blue)))
    });

    // Their bomb lands on both of the others, but only hits the other team. That ends the round, so
    // Cy doesn't get a mortar.
    put(apps[0], cy_id, middle + Vec2::X * 20.0, 1);
    hold_mouse(apps[1], MouseButton::Left);
    update_until(apps, |apps| {
        assert!(mortar(apps[0]).is_none_or(|(mortar, ..)| mortar.owner == bo_id));
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
    for app in apps.iter_mut() {
        let world = app.0.world_mut();
        let result = world.query::<&MinigameResult>().single(world).unwrap();
        assert_eq!(result.summary, "Blue team wins");
    }
    update_until(apps, |apps| {
        apps.iter_mut()
            .all(|app| mortar(app).is_none() && bombs(app).is_empty())
    });
}

#[test]
fn team_shootout_is_abandoned_when_the_opposing_team_leaves() {
    let (mut host, mut blue_mate, mut red_foe, _, _, _) = team_shootout_trio();

    // Red's only player leaves with no knockouts: both Blue teammates return to the lobby.
    red_foe.leave();
    update_until(&mut [&mut host, &mut blue_mate, &mut red_foe], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
            && apps[1].phase() == Some(SessionPhase::Lobby)
            && gunners(apps[0]).is_empty()
    });
}

#[test]
fn the_host_picks_which_arena_shootout_plays_on_and_joiners_use_its_cover() {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);

    host.set_setting(ARENA_SETTING, ArenaId::Pillars as u32);
    host.set_setting(HITS_TO_KNOCK_OUT_SETTING, 1);
    {
        let mut rules = host.0.world_mut().resource_mut::<ShootoutRules>();
        rules.countdown = Duration::ZERO;
        rules.pickup_first_delay = Duration::from_millis(20);
    }
    host.start_minigame(Minigame::Shootout);

    // Both host and joiner receive the picked ArenaId and spawn a pickup on Pillars' own spots.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            let arena_matches = world
                .query::<&ArenaId>()
                .single(world)
                .is_ok_and(|id| *id == ArenaId::Pillars);
            let pickup_matches = world.query::<&Pickup>().iter(world).any(|pickup| {
                ArenaId::Pillars
                    .layout()
                    .pickup_spots
                    .contains(&pickup.position)
            });
            arena_matches && pickup_matches
        }) && gunners(apps[0]).len() == 2
    });

    // Place both gunners across (0, 0). On Classic, the central 52×52 block stops this shot;
    // on Pillars the centre plaza is open, so the host's shot crosses (0, 0) and knocks the joiner
    // out.
    {
        let world = host.0.world_mut();
        for (gunner, mut state) in world.query::<(&Gunner, &mut GunnerState)>().iter_mut(world) {
            if hosts(gunner.owner) {
                state.position = Vec2::new(-45.0, 0.0);
                state.aim = 0.0;
            } else {
                state.position = Vec2::new(45.0, 0.0);
                state.aim = std::f32::consts::PI;
            }
        }
    }
    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
}
