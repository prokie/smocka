//! Adventure Minigolf integration tests: spawning, prediction, putting & canceling across the
//! network, multi-hole progression & lowest-strokes ranking, ball-to-ball bumps, and abandonment.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::minigolf::ball::{BallPhase, BallState, GolfBall};
use smocka::minigames::minigolf::config::BALL_RADIUS;
use smocka::minigames::minigolf::course::HOLES;
use smocka::minigames::minigolf::round::{GolfMatch, MinigolfRules};
use smocka::minigames::minigolf::{COLLISIONS_SETTING, HOLES_SETTING};
use smocka::minigames::outcome::MinigameResult;
use smocka::party::PartyRules;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_for, update_until};

fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

fn balls(app: &mut TestApp) -> Vec<(PeerId, BallState, bool)> {
    let world = app.0.world_mut();
    world
        .query::<(&GolfBall, &BallState, Has<Predicted>)>()
        .iter(world)
        .map(|(b, s, pred)| (b.owner, *s, pred))
        .collect()
}

fn ball_of(app: &mut TestApp, which: impl Fn(PeerId) -> bool) -> Option<BallState> {
    balls(app)
        .into_iter()
        .find(|(owner, ..)| which(*owner))
        .map(|(_, state, _)| state)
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

fn minigolf_pair(holes: u8, bumps: bool) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.players() == 2)
    });
    host.0.world_mut().insert_resource(MinigolfRules {
        countdown: Duration::ZERO,
        hole_countdown: Duration::ZERO,
        hole_pause: Duration::from_millis(120),
        finish_grace: Duration::from_secs(15),
        holes_override: None,
        time_limit_override: None,
        bumps_override: None,
    });
    host.set_setting(HOLES_SETTING, u32::from(holes));
    host.set_setting(COLLISIONS_SETTING, u32::from(bumps));
    host.start_minigame(Minigame::Minigolf);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Minigolf)) && balls(app).len() == 2
        })
    });
    (host, client)
}

#[test]
fn minigolf_spawns_balls_and_match_state_on_every_peer() {
    assert!(PartyRules::default().games.contains(&Minigame::Minigolf));
    let (mut host, mut client) = minigolf_pair(3, false);

    for app in [&mut host, &mut client] {
        let world = app.0.world_mut();
        let golf_match = world.query::<&GolfMatch>().single(world).unwrap();
        assert_eq!(golf_match.hole_index, 0);
        assert_eq!(golf_match.total_holes, 3);
        assert!(!golf_match.ball_bumps);
    }

    let client_balls = balls(&mut client);
    assert_eq!(client_balls.len(), 2);
    assert!(
        client_balls.iter().all(|(_, _, pred)| *pred),
        "all active participants should predict all balls"
    );
}

#[test]
fn minigolf_joiner_charges_and_putts_ball_into_cup_across_network() {
    let (mut host, mut client) = minigolf_pair(1, false);

    // Move joiner's ball 1.5 m in front of Hole 1's cup and wait until both peers see it there.
    let cup = HOLES[0].cup;
    {
        let world = host.0.world_mut();
        for (ball, mut state) in world.query::<(&GolfBall, &mut BallState)>().iter_mut(world) {
            if joiners(ball.owner) {
                state.position = cup + Vec3::new(0.0, BALL_RADIUS, 1.5);
                state.last_safe_pos = state.position;
                state.aim_yaw = 0.0;
            }
        }
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| ball_of(app, joiners).is_some_and(|s| s.position.z < -3.0))
    });

    // Charge deterministically to >= 0.16 on joiner, then release to putt toward -Z into the cup.
    hold_mouse(&mut client, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        ball_of(apps[1], joiners)
            .is_some_and(|s| matches!(s.phase, BallPhase::Aiming { charge, .. } if charge >= 0.16))
    });
    release_mouse(&mut client, MouseButton::Left);

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            ball_of(app, joiners).is_some_and(|s| s.phase == BallPhase::Sunk && s.strokes == 1)
        })
    });
}

#[test]
fn minigolf_cancel_aborts_charge_without_spending_stroke() {
    let (mut host, mut client) = minigolf_pair(1, false);

    hold_mouse(&mut client, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        ball_of(apps[1], joiners)
            .is_some_and(|s| matches!(s.phase, BallPhase::Aiming { charge, .. } if charge >= 0.10))
    });
    hold_mouse(&mut client, MouseButton::Right);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(80));
    release_mouse(&mut client, MouseButton::Left);
    release_mouse(&mut client, MouseButton::Right);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(120));

    for app in [&mut host, &mut client] {
        let state = ball_of(app, joiners).unwrap();
        assert_eq!(state.strokes, 0);
        assert!(matches!(state.phase, BallPhase::Aiming { .. }));
    }
}

#[test]
fn minigolf_multi_hole_match_advances_holes_and_awards_lowest_strokes() {
    let (mut host, mut client) = minigolf_pair(2, false);

    // Finish Hole 1: joiner sinks in 1 stroke, host sinks in 3 strokes.
    {
        let world = host.0.world_mut();
        for (ball, mut state) in world.query::<(&GolfBall, &mut BallState)>().iter_mut(world) {
            state.strokes = if joiners(ball.owner) { 1 } else { 3 };
            state.phase = BallPhase::Sunk;
        }
    }

    // Both peers advance to Hole 2 (index 1).
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            world
                .query::<&GolfMatch>()
                .single(world)
                .is_ok_and(|m| m.hole_index == 1 && !m.between_holes)
        })
    });

    // Finish Hole 2: joiner sinks in 2 strokes (total 3), host sinks in 2 strokes (total 5).
    {
        let world = host.0.world_mut();
        for (_, mut state) in world.query::<(&GolfBall, &mut BallState)>().iter_mut(world) {
            state.strokes = 2;
            state.phase = BallPhase::Sunk;
        }
    }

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
fn minigolf_ball_bumps_setting_causes_ball_collision() {
    let (mut host, mut client) = minigolf_pair(1, true);

    // Place host's ball stationary ahead of joiner's ball (both with strokes >= 1 so tee-ghost
    // protection does not apply), and roll joiner's ball directly into host's ball.
    {
        let world = host.0.world_mut();
        for (ball, mut state) in world.query::<(&GolfBall, &mut BallState)>().iter_mut(world) {
            state.strokes = 1;
            if hosts(ball.owner) {
                state.position = Vec3::new(0.0, BALL_RADIUS, 3.0);
                state.last_safe_pos = state.position;
                state.velocity = Vec3::ZERO;
                state.phase = BallPhase::Aiming {
                    charge: 0.0,
                    charge_dir: 1,
                    canceled: false,
                };
            } else {
                state.position = Vec3::new(0.0, BALL_RADIUS, 3.6);
                state.last_safe_pos = state.position;
                state.velocity = Vec3::new(0.0, 0.0, -5.0);
                state.phase = BallPhase::Rolling { settle_time: 0.0 };
            }
        }
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        ball_of(apps[0], hosts).is_some_and(|s| s.position.z < 2.6)
    });
}

#[test]
fn minigolf_abandons_when_other_player_leaves_before_completion() {
    let (mut host, mut client) = minigolf_pair(3, false);
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
    });
}

#[test]
fn minigolf_putting_off_the_tee_leaves_the_balls_waiting_there_alone() {
    let (mut host, mut client) = minigolf_pair(1, true);
    let waiting = ball_of(&mut host, hosts).unwrap();
    {
        let world = host.0.world_mut();
        for (ball, mut state) in world.query::<(&GolfBall, &mut BallState)>().iter_mut(world) {
            if joiners(ball.owner) {
                state.strokes = 1;
                state.velocity = Vec3::new(0.0, 0.0, -2.0);
                state.phase = BallPhase::Rolling { settle_time: 0.0 };
            }
        }
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        ball_of(apps[0], joiners)
            .is_some_and(|putted| putted.position.distance(waiting.position) > 0.5)
    });
    assert_eq!(ball_of(&mut host, hosts), Some(waiting));
}
