//! Curve Fever: every player steers a glowing curve across the enclosed arena, leaving trails
//! that replicate to joiners, grabbing power-ups, crashing into walls or trails to award points
//! to survivors, advancing through rounds, and abandoning cleanly if a player leaves.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::curvefever::config::{
    ARENA_BOTTOM, ARENA_LEFT, ARENA_RIGHT, ARENA_TOP, HEAD_RADIUS,
};
use smocka::minigames::curvefever::curve::{CurveAlive, CurveEffects, CurveHead, CurveState};
use smocka::minigames::curvefever::powerups::{Powerup, PowerupKind, PowerupMode};
use smocka::minigames::curvefever::round::{CurveFeverBoard, CurveFeverRules};
use smocka::minigames::curvefever::trails::{LocalTrailStore, TrailMap, TrailSegment};
use smocka::minigames::curvefever::{ROUND_END_SETTING, ROUNDS_SETTING};
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::settings::{ChangeSetting, PublishedSettings};
use smocka::party::PartyRules;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_for, update_until, update_until_within};

fn hosts(id: PeerId) -> bool {
    matches!(id, PeerId::Local(_))
}

fn joiners(id: PeerId) -> bool {
    !hosts(id)
}

fn curves(app: &mut TestApp) -> Vec<(PeerId, CurveState, bool, bool, bool)> {
    app.0
        .world_mut()
        .query::<(
            &CurveHead,
            &CurveState,
            &CurveAlive,
            Has<Predicted>,
            Has<Interpolated>,
        )>()
        .iter(app.0.world())
        .map(|(head, state, alive, pred, interp)| (head.owner, *state, alive.0, pred, interp))
        .collect()
}

fn curve(app: &mut TestApp, who: impl Fn(PeerId) -> bool) -> Option<(CurveState, bool)> {
    curves(app)
        .into_iter()
        .find(|(owner, _, _, _, _)| who(*owner))
        .map(|(_, state, alive, _, _)| (state, alive))
}

fn board(app: &mut TestApp) -> Option<CurveFeverBoard> {
    app.0
        .world_mut()
        .query::<&CurveFeverBoard>()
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

fn curvefever_pair(rules: CurveFeverRules) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<CurveFeverRules>() = rules;
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::CurveFever);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::CurveFever))
                && curves(app).len() == 2
                && board(app).is_some()
        })
    });
    (host, client)
}

fn fast_rules() -> CurveFeverRules {
    CurveFeverRules {
        countdown: Duration::ZERO,
        round_pause: Duration::ZERO,
        rounds_override: Some(1),
        powerup_mode_override: Some(PowerupMode::Off),
        powerup_first_delay_override: None,
        powerup_interval_override: None,
    }
}

#[test]
fn parties_include_curve_fever_by_default() {
    assert!(PartyRules::default().games.contains(&Minigame::CurveFever));
}

#[test]
fn every_player_gets_a_curve_inside_the_arena_and_joiner_predicts_only_their_own() {
    let (mut host, mut client) = curvefever_pair(fast_rules());
    for app in [&mut host, &mut client] {
        let list = curves(app);
        assert_eq!(list.len(), 2);
        for (_, state, alive, _, _) in &list {
            assert!(*alive);
            assert!(state.position.x > ARENA_LEFT + 30.0 && state.position.x < ARENA_RIGHT - 30.0);
            assert!(state.position.y > ARENA_BOTTOM + 30.0 && state.position.y < ARENA_TOP - 30.0);
        }
    }
    for (owner, _, _, predicted, interpolated) in curves(&mut client) {
        if joiners(owner) {
            assert!(predicted);
            assert!(!interpolated);
        } else {
            assert!(!predicted);
            assert!(interpolated);
        }
    }
}

#[test]
fn curves_wait_for_the_countdown_then_steer_on_every_peer() {
    let (mut host, mut client) = curvefever_pair(CurveFeverRules {
        countdown: Duration::from_secs(2),
        round_pause: Duration::ZERO,
        rounds_override: Some(1),
        powerup_mode_override: Some(PowerupMode::Off),
        powerup_first_delay_override: None,
        powerup_interval_override: None,
    });
    let start = curve(&mut host, joiners).unwrap().0;

    hold(&mut client, KeyCode::KeyA);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(600));
    for app in [&mut host, &mut client] {
        assert_eq!(curve(app, joiners).unwrap().0.position, start.position);
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(4),
        |apps| {
            apps.iter_mut().all(|app| {
                curve(app, joiners).is_some_and(|(now, _)| {
                    now.position.distance(start.position) > 5.0
                        && (now.heading - start.heading).abs() > 0.05
                })
            })
        },
    );
}

#[test]
fn crashing_into_a_wall_eliminates_the_curve_and_wins_the_round() {
    let (mut host, mut client) = curvefever_pair(fast_rules());

    // Aim the joiner straight into the right wall while keeping the host safely in the middle.
    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if joiners(head.owner) {
                state.position = Vec2::new(ARENA_RIGHT - HEAD_RADIUS - 12.0, 0.0);
                state.heading = 0.0;
            } else {
                state.position = Vec2::new(-180.0, 0.0);
                state.heading = 0.0;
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
        assert_eq!(result.placements.len(), 2);
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
        assert_eq!(result.placements[1].place, 2);
        assert!(joiners(result.placements[1].player));
    }
}

#[test]
fn trails_replicate_to_joiners_and_hitting_a_trail_eliminates_the_curve() {
    let (mut host, mut client) = curvefever_pair(fast_rules());

    // Place both curves safely apart and wait until trails are laid and replicated to the joiner.
    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if hosts(head.owner) {
                state.position = Vec2::new(-180.0, 60.0);
                state.heading = 0.0;
            } else {
                state.position = Vec2::new(-180.0, -60.0);
                state.heading = 0.0;
            }
            state.grace_remaining = 0.0;
            state.gap_countdown = 10.0;
            state.gap_remaining = 0.0;
        }
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(3),
        |apps| {
            apps[0].0.world().resource::<TrailMap>().len() >= 4
                && apps[1]
                    .0
                    .world()
                    .resource::<LocalTrailStore>()
                    .segments
                    .len()
                    >= 4
        },
    );

    // Put a solid host trail barrier directly ahead of the joiner so the joiner crashes into it.
    let (host_owner, joiner_pos) = {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &CurveState)>();
        let mut host_id = None;
        let mut j_pos = Vec2::ZERO;
        for (head, state) in q.iter(world) {
            if hosts(head.owner) {
                host_id = Some(head.owner);
            } else {
                j_pos = state.position;
            }
        }
        (host_id.unwrap(), j_pos)
    };
    host.0
        .world_mut()
        .resource_mut::<TrailMap>()
        .insert(TrailSegment {
            owner: host_owner,
            color: 0,
            from: Vec2::new(joiner_pos.x + 14.0, joiner_pos.y - 40.0),
            to: Vec2::new(joiner_pos.x + 14.0, joiner_pos.y + 40.0),
            radius: 3.0,
            distance_at_end: 0.0,
        });

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(3),
        |apps| {
            apps.iter_mut()
                .all(|app| app.phase() == Some(SessionPhase::Results))
        },
    );
    let result = host
        .0
        .world_mut()
        .query::<&MinigameResult>()
        .single(host.0.world())
        .unwrap();
    assert!(hosts(result.placements[0].player));
}

#[test]
fn clear_trails_and_wall_wrap_powerups_work_across_host_and_joiner() {
    let (mut host, mut client) = curvefever_pair(fast_rules());

    // Lay trails first so both host and joiner have non-empty LocalTrailStore.
    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if hosts(head.owner) {
                state.position = Vec2::new(-160.0, 50.0);
                state.heading = 0.0;
            } else {
                state.position = Vec2::new(-160.0, -50.0);
                state.heading = 0.0;
            }
            state.grace_remaining = 0.0;
            state.gap_countdown = 10.0;
            state.gap_remaining = 0.0;
        }
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(3),
        |apps| {
            apps[0]
                .0
                .world()
                .resource::<LocalTrailStore>()
                .segments
                .len()
                >= 4
                && apps[1]
                    .0
                    .world()
                    .resource::<LocalTrailStore>()
                    .segments
                    .len()
                    >= 4
        },
    );

    let host_pos = curve(&mut host, hosts).unwrap().0.position;
    let clear_gen_before = client.0.world().resource::<LocalTrailStore>().generation;

    // Spawn a ClearTrails power-up directly on top of the host curve.
    host.0.world_mut().spawn((
        Powerup {
            kind: PowerupKind::ClearTrails,
            position: host_pos + Vec2::new(6.0, 0.0),
        },
        DespawnOnExit(SessionPhase::Playing(Minigame::CurveFever)),
        lightyear::prelude::Replicate::to_clients(lightyear::prelude::NetworkTarget::All),
    ));

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(2),
        |apps| apps[1].0.world().resource::<LocalTrailStore>().generation > clear_gen_before,
    );

    // Spawn a WallWrap power-up on the host and position the host right at the right edge to verify wrapping.
    let host_pos = curve(&mut host, hosts).unwrap().0.position;
    host.0.world_mut().spawn((
        Powerup {
            kind: PowerupKind::WallWrap,
            position: host_pos,
        },
        DespawnOnExit(SessionPhase::Playing(Minigame::CurveFever)),
        lightyear::prelude::Replicate::to_clients(lightyear::prelude::NetworkTarget::All),
    ));

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(2),
        |apps| {
            apps[0]
                .0
                .world_mut()
                .query::<(&CurveHead, &CurveEffects)>()
                .iter(apps[0].0.world())
                .any(|(head, fx)| hosts(head.owner) && fx.wrap_until.is_some())
        },
    );

    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if hosts(head.owner) {
                state.position = Vec2::new(ARENA_RIGHT - HEAD_RADIUS - 3.0, 50.0);
                state.heading = 0.0;
            }
        }
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(2),
        |apps| {
            curve(apps[0], hosts)
                .is_some_and(|(state, alive)| alive && state.position.x < ARENA_LEFT + 60.0)
        },
    );
}

#[test]
fn the_host_picks_how_many_rounds_curve_fever_plays_and_joiners_see_it() {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<CurveFeverRules>() = CurveFeverRules {
        countdown: Duration::ZERO,
        round_pause: Duration::from_millis(50),
        rounds_override: None,
        powerup_mode_override: Some(PowerupMode::Off),
        powerup_first_delay_override: None,
        powerup_interval_override: None,
    };
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);

    // Default is 3 rounds; step down by 1 to 2 rounds.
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

    host.start_minigame(Minigame::CurveFever);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::CurveFever))
                && curves(app).len() == 2
                && board(app).is_some_and(|b| b.total_rounds == 2 && b.round == 1)
        })
    });

    // Crash the joiner into the right wall in Round 1 -> advances to Round 2 rather than ending.
    let crash_joiner = |host: &mut TestApp| {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if joiners(head.owner) {
                state.position = Vec2::new(ARENA_RIGHT - HEAD_RADIUS - 8.0, 0.0);
                state.heading = 0.0;
            } else {
                state.position = Vec2::new(-180.0, 0.0);
                state.heading = 0.0;
            }
        }
    };
    crash_joiner(&mut host);

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(4),
        |apps| {
            apps.iter_mut().all(|app| {
                app.phase() == Some(SessionPhase::Playing(Minigame::CurveFever))
                    && board(app).is_some_and(|b| b.round == 2)
                    && curves(app).iter().all(|(_, _, alive, _, _)| *alive)
            })
        },
    );

    // Crash the joiner again in Round 2 -> match ends with host at 2 pts.
    crash_joiner(&mut host);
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
        assert_eq!(result.summary, "2 rounds");
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
        assert_eq!(result.placements[0].note, "2 points");
        assert_eq!(result.placements[1].place, 2);
        assert_eq!(result.placements[1].note, "0 points");
    }
}

#[test]
fn play_until_all_crash_setting_lets_last_survivor_keep_playing_until_crash() {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<CurveFeverRules>() = fast_rules();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);

    ChangeSetting {
        setting: ROUND_END_SETTING,
        by: 1,
    }
    .apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[1]
            .0
            .world_mut()
            .query::<&PublishedSettings>()
            .iter(apps[1].0.world())
            .next()
            .is_some_and(|s| s.get(ROUND_END_SETTING) == 1)
    });

    host.start_minigame(Minigame::CurveFever);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::CurveFever))
                && curves(app).len() == 2
                && board(app).is_some()
        })
    });

    // Aim the joiner straight into the right wall while keeping the host in open space.
    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if joiners(head.owner) {
                state.position = Vec2::new(ARENA_RIGHT - HEAD_RADIUS - 8.0, 0.0);
                state.heading = 0.0;
            } else {
                state.position = Vec2::new(-180.0, 0.0);
                state.heading = 0.0;
            }
        }
    }

    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(3),
        |apps| {
            apps.iter_mut()
                .all(|app| curve(app, joiners).is_some_and(|(_, alive)| !alive))
        },
    );

    let solo_start = curve(&mut host, hosts).unwrap().0.position;
    update_for(&mut [&mut host, &mut client], Duration::from_millis(500));

    for app in [&mut host, &mut client] {
        assert_eq!(
            app.phase(),
            Some(SessionPhase::Playing(Minigame::CurveFever))
        );
        let b = board(app).unwrap();
        let host_pts = b.scores.iter().find(|s| hosts(s.player)).unwrap().points;
        let join_pts = b.scores.iter().find(|s| joiners(s.player)).unwrap().points;
        assert_eq!(host_pts, 1);
        assert_eq!(join_pts, 0);
    }
    let (solo_now, solo_alive) = curve(&mut host, hosts).unwrap();
    assert!(solo_alive);
    assert!(solo_now.position.distance(solo_start) > 10.0);

    // Now aim the host into the right wall to finish the round.
    {
        let world = host.0.world_mut();
        let mut q = world.query::<(&CurveHead, &mut CurveState)>();
        for (head, mut state) in q.iter_mut(world) {
            if hosts(head.owner) {
                state.position = Vec2::new(ARENA_RIGHT - HEAD_RADIUS - 8.0, 0.0);
                state.heading = 0.0;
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
        assert_eq!(result.summary, "Last curve standing");
        assert_eq!(result.placements.len(), 2);
        assert_eq!(result.placements[0].place, 1);
        assert!(hosts(result.placements[0].player));
        assert_eq!(result.placements[0].note, "last curve standing");
        assert_eq!(result.placements[1].place, 2);
        assert!(joiners(result.placements[1].player));
        assert_eq!(result.placements[1].note, "crashed");
    }
}

#[test]
fn the_curve_fever_round_is_abandoned_when_the_other_player_leaves() {
    let (mut host, mut client) = curvefever_pair(fast_rules());
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
    });
}
