//! Pong Royale: a paddle on every player's polygon side (2–8 players), lives lost to the ball,
//! sides removed as the polygon shrinks on knockouts and disconnects, and the last player with
//! lives winning.

use bevy::prelude::*;
use lightyear::prelude::PeerId;
use smocka::minigames::Minigame;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::pong_royale::LIVES_SETTING;
use smocka::minigames::pong_royale::arena::ArenaLayout;
use smocka::minigames::pong_royale::paddles::{Lives, Paddle, PaddlePosition};
use smocka::minigames::pong_royale::play::{ArenaState, BallPosition, BallVelocity};
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_until};

/// The host's own player has a local peer id; joiners' come from netcode.
fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

/// Each paddle this app sees: its player, seat, position along it, and lives.
fn paddles(app: &mut TestApp) -> Vec<(PeerId, u8, f32, u32)> {
    app.0
        .world_mut()
        .query::<(&Paddle, &PaddlePosition, &Lives)>()
        .iter(app.0.world())
        .map(|(paddle, position, lives)| (paddle.owner, paddle.seat, position.0, lives.0))
        .collect()
}

/// The paddle of the player matching `is_owner`, if this app sees it.
fn paddle_of(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<(u8, f32, u32)> {
    paddles(app)
        .into_iter()
        .find(|(owner, ..)| is_owner(*owner))
        .map(|(_, seat, along, lives)| (seat, along, lives))
}

/// The replicated [`ArenaState`] this app sees, if any.
fn arena_state(app: &mut TestApp) -> Option<ArenaState> {
    app.0
        .world_mut()
        .query::<&ArenaState>()
        .iter(app.0.world())
        .next()
        .copied()
}

fn hold(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
}

/// Host only: send the ball straight out through `seat`'s goal, wide of its paddle.
fn shoot_into_goal(host: &mut TestApp, seat: u8) {
    let layout = arena_state(host)
        .map(|arena| arena.layout())
        .unwrap_or_else(|| ArenaLayout::for_players(2));
    let world = host.0.world_mut();
    let (mut position, mut velocity) = world
        .query::<(&mut BallPosition, &mut BallVelocity)>()
        .single_mut(world)
        .unwrap();
    let wide_of_the_paddle = layout.seat_tangent(seat) * (layout.goal_half_width() - 10.0);
    position.0 = layout.seat_normal(seat) * (layout.apothem() - 2.0) + wide_of_the_paddle;
    velocity.0 = layout.seat_normal(seat) * 300.0;
}

/// The result this app is showing, if any.
fn result(app: &mut TestApp) -> Option<MinigameResult> {
    app.0
        .world_mut()
        .query::<&MinigameResult>()
        .iter(app.0.world())
        .next()
        .cloned()
}

/// A host and a joiner playing Pong Royale with `lives` lives each, both seeing both paddles and
/// the arena state.
fn royale_pair(lives: u32) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    host.set_setting(LIVES_SETTING, lives);
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::PongRoyale);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| paddles(app).len() == 2 && arena_state(app).is_some())
    });
    (host, client)
}

#[test]
fn two_players_face_each_other_in_a_two_goal_arena() {
    let (mut host, mut client) = royale_pair(3);
    for app in [&mut host, &mut client] {
        assert_eq!(paddle_of(app, hosts), Some((0, 0.0, 3)));
        assert_eq!(paddle_of(app, joiners), Some((1, 0.0, 3)));
        assert_eq!(arena_state(app).map(|a| a.players), Some(2));
    }
}

#[test]
fn the_joiner_moves_their_paddle_along_their_side_on_every_peer() {
    let (mut host, mut client) = royale_pair(3);
    // Every seat's +tangent points screen-right, so holding D moves +along for both players.
    hold(&mut client, KeyCode::KeyD);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| paddle_of(app, joiners).is_some_and(|(_, along, _)| along > 10.0))
    });
    assert_eq!(
        paddle_of(&mut host, hosts).map(|(_, along, _)| along),
        Some(0.0)
    );

    hold(&mut host, KeyCode::KeyD);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| paddle_of(app, hosts).is_some_and(|(_, along, _)| along > 10.0))
    });
}

#[test]
fn letting_the_ball_in_costs_a_life_on_every_peer() {
    let (mut host, mut client) = royale_pair(3);
    shoot_into_goal(&mut host, 1);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| paddle_of(app, joiners).is_some_and(|(_, _, lives)| lives == 2))
    });
    assert_eq!(
        paddle_of(&mut host, hosts).map(|(.., lives)| lives),
        Some(3)
    );
    assert_eq!(
        host.phase(),
        Some(SessionPhase::Playing(Minigame::PongRoyale))
    );
}

#[test]
fn the_last_player_with_lives_left_wins() {
    let (mut host, mut client) = royale_pair(1);
    shoot_into_goal(&mut host, 1);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results) && result(app).is_some())
    });
    for app in [&mut host, &mut client] {
        let result = result(app).unwrap();
        let places: Vec<(bool, u32)> = result
            .placements
            .iter()
            .map(|placement| (hosts(placement.player), placement.place))
            .collect();
        assert_eq!(places, [(true, 1), (false, 2)]);
    }
}

#[test]
fn a_player_going_out_removes_a_wall_and_reseats_survivors() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    host.set_setting(LIVES_SETTING, 1);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    host.start_minigame(Minigame::PongRoyale);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut()
            .all(|app| paddles(app).len() == 3 && arena_state(app).is_some_and(|a| a.players == 3))
    });

    // Knock out seat 1; the triangle collapses into a 2-player square and survivors re-seat 0, 1.
    shoot_into_goal(&mut host, 1);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| {
            let mut seats: Vec<u8> = paddles(app).into_iter().map(|(_, s, ..)| s).collect();
            seats.sort_unstable();
            seats == [0, 1] && arena_state(app).is_some_and(|a| a.players == 2 && a.revision == 1)
        })
    });
    assert_eq!(
        host.phase(),
        Some(SessionPhase::Playing(Minigame::PongRoyale))
    );
}

#[test]
fn five_players_shrink_from_pentagon_to_winner() {
    let (mut host, mut p1, addr) = connected_pair();
    let mut p2 = TestApp::join(addr);
    let mut p3 = TestApp::join(addr);
    let mut p4 = TestApp::join(addr);
    host.set_setting(LIVES_SETTING, 1);
    update_until(
        &mut [&mut host, &mut p1, &mut p2, &mut p3, &mut p4],
        |apps| apps.iter_mut().all(|app| app.players() == 5),
    );
    host.start_minigame(Minigame::PongRoyale);
    update_until(
        &mut [&mut host, &mut p1, &mut p2, &mut p3, &mut p4],
        |apps| {
            apps.iter_mut().all(|app| {
                paddles(app).len() == 5 && arena_state(app).is_some_and(|a| a.players == 5)
            })
        },
    );

    // Eliminate the last seat each time: 5 -> 4 -> 3 -> 2 -> 1 (host at seat 0 survives).
    for expected_remaining in [4u8, 3, 2] {
        let target_seat = expected_remaining;
        shoot_into_goal(&mut host, target_seat);
        update_until(
            &mut [&mut host, &mut p1, &mut p2, &mut p3, &mut p4],
            |apps| {
                apps.iter_mut().all(|app| {
                    paddles(app).len() == expected_remaining as usize
                        && arena_state(app).is_some_and(|a| a.players == expected_remaining)
                })
            },
        );
    }

    // Final knockout: seat 1 goes out, host wins 1st out of 5.
    shoot_into_goal(&mut host, 1);
    update_until(
        &mut [&mut host, &mut p1, &mut p2, &mut p3, &mut p4],
        |apps| {
            apps.iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Results) && result(app).is_some())
        },
    );
    let final_result = result(&mut host).unwrap();
    assert_eq!(final_result.placements.len(), 5);
    assert!(hosts(final_result.placements[0].player));
    assert_eq!(final_result.placements[0].place, 1);
}

#[test]
fn a_player_who_leaves_shrinks_the_arena_while_the_rest_play_on() {
    let (mut host, mut first, addr) = connected_pair();
    let mut second = TestApp::join(addr);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut().all(|app| app.players() == 3)
    });
    host.start_minigame(Minigame::PongRoyale);
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps.iter_mut()
            .all(|app| paddles(app).len() == 3 && arena_state(app).is_some_and(|a| a.players == 3))
    });

    second.leave();
    update_until(&mut [&mut host, &mut first, &mut second], |apps| {
        apps[..2].iter_mut().all(|app| {
            let mut seats: Vec<u8> = paddles(app).into_iter().map(|(_, s, ..)| s).collect();
            seats.sort_unstable();
            seats == [0, 1] && arena_state(app).is_some_and(|a| a.players == 2)
        })
    });
    for app in [&mut host, &mut first] {
        assert_eq!(
            app.phase(),
            Some(SessionPhase::Playing(Minigame::PongRoyale))
        );
    }
}

#[test]
fn the_game_is_abandoned_when_everyone_else_leaves() {
    let (mut host, mut client) = royale_pair(3);
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && paddles(apps[0]).is_empty()
    });
}

#[test]
fn players_pick_paddle_shapes_on_the_setup_screen_for_pong_royale() {
    use smocka::minigames::pong_paddle::{PaddleShape, PickPaddleShape};
    use smocka::minigames::pong_royale::paddles::Paddle;
    use smocka::session::OpenMinigameSetup;

    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.players() == 2)
    });

    OpenMinigameSetup(Minigame::PongRoyale).apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Setup(Minigame::PongRoyale)))
    });

    PickPaddleShape(PaddleShape::Bumper).apply(host.0.world_mut());
    PickPaddleShape(PaddleShape::Wedge).apply(client.0.world_mut());
    // Wait a moment for the joiner's request to reach the host before starting.
    update_until(&mut [&mut host, &mut client], |apps| {
        let world = apps[0].0.world_mut();
        world
            .query::<(
                &smocka::players::Player,
                &smocka::minigames::pong_paddle::PlayerPaddleShape,
            )>()
            .iter(world)
            .any(|(player, shape)| joiners(player.id) && shape.0 == PaddleShape::Wedge)
    });

    host.start_minigame(Minigame::PongRoyale);
    let paddle_shape = |app: &mut TestApp, is_owner: fn(PeerId) -> bool| -> Option<PaddleShape> {
        let world = app.0.world_mut();
        world
            .query::<&Paddle>()
            .iter(world)
            .find(|paddle| is_owner(paddle.owner))
            .map(|paddle| paddle.shape)
    };
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::PongRoyale))
                && paddle_shape(app, hosts) == Some(PaddleShape::Bumper)
                && paddle_shape(app, joiners) == Some(PaddleShape::Wedge)
        })
    });
}
