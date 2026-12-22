//! Skiing: every player gets a skier on the same slope, each player's skiing shows up on every
//! peer, the host judges who's down and who's buried, and the run ends with a result.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{LocalTimeline, PeerId, Rollback, Tick};
use smocka::minigames::Minigame;
use smocka::minigames::outcome::MinigameResult;
use smocka::minigames::skiing::config::{AVALANCHE_HEAD_START, CRUISE_SPEED, Obstacles, RunLength};
use smocka::minigames::skiing::run::{RunRules, RunStatus};
use smocka::minigames::skiing::skier::{Skier, SkierState};
use smocka::minigames::skiing::slope::{Course, Obstacle, ObstacleKind, Slope};
use smocka::minigames::skiing::{
    AVALANCHE_SETTING, LENGTH_SETTING, OBSTACLES_SETTING, SkiingSystems,
};
use smocka::network::LagPreset;
use smocka::party::PartyStats;
use smocka::session::SessionPhase;

use crate::common::{
    TestApp, connected_pair, lagged_pair, update_for, update_until, update_until_within,
};

/// No countdown, on a slope that's the same every time.
const AT_ONCE: RunRules = RunRules {
    countdown: Duration::ZERO,
    finish_grace: Duration::from_secs(15),
    seed: Some(3),
};

/// The host's own player has a local peer id; the joiner's comes from netcode.
fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

/// The skier whose player matches `is_owner`, if this app has it yet.
fn skier(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<SkierState> {
    app.0
        .world_mut()
        .query::<(&Skier, &SkierState)>()
        .iter(app.0.world())
        .find(|(skier, _)| is_owner(skier.owner))
        .map(|(_, state)| *state)
}

/// How the run of the skier whose player matches `is_owner` is going, if this app knows yet.
fn status(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) -> Option<RunStatus> {
    app.0
        .world_mut()
        .query::<(&Skier, &RunStatus)>()
        .iter(app.0.world())
        .find(|(skier, _)| is_owner(skier.owner))
        .map(|(_, status)| *status)
}

/// How many skiers this app can see.
fn skiers(app: &mut TestApp) -> usize {
    app.0
        .world_mut()
        .query_filtered::<(), With<Skier>>()
        .iter(app.0.world())
        .count()
}

/// The slope this app skis on, once it knows.
fn slope(app: &mut TestApp) -> Option<Slope> {
    app.0
        .world_mut()
        .query::<&Course>()
        .iter(app.0.world())
        .next()
        .map(Course::slope)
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

/// The result's order, without times: "1st Player 1", "2nd Player 2", ….
fn order(result: &MinigameResult) -> Vec<String> {
    result
        .placements
        .iter()
        .map(|placement| {
            let described = placement.describe();
            let end = described.find(" (").unwrap_or(described.len());
            described[..end].to_string()
        })
        .collect()
}

fn hold(app: &mut TestApp, key: KeyCode) {
    app.0
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
}

/// Host only: put the skier whose player matches `is_owner` on the snow at `x`, `down`, skiing
/// straight down at `speed`.
fn put(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool, x: f32, down: f32, speed: f32) {
    let course = Course::new(slope(app).unwrap());
    let world = app.0.world_mut();
    let mut skiers = world.query::<(&Skier, &mut SkierState)>();
    for (skier, mut state) in skiers.iter_mut(world) {
        if is_owner(skier.owner) {
            *state = SkierState {
                speed,
                ..SkierState::standing_at(course.on_surface(x, down))
            };
        }
    }
}

/// Host only: put the skier whose player matches `is_owner` just short of the finish.
fn put_at_finish(app: &mut TestApp, is_owner: impl Fn(PeerId) -> bool) {
    let course = Course::new(slope(app).unwrap());
    let down = course.length() - 1.0;
    put(app, is_owner, course.middle(down), down, CRUISE_SPEED);
}

/// Start a run between a connected host and joiner, the host using `rules`, and wait until both
/// see both skiers and know the slope.
fn start_run(mut host: TestApp, mut client: TestApp, rules: RunRules) -> (TestApp, TestApp) {
    host.0.world_mut().insert_resource(rules);
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Skiing);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Skiing))
                && skier(app, hosts).is_some()
                && skier(app, joiners).is_some()
                && slope(app).is_some()
        })
    });
    (host, client)
}

/// Connect a host and a joiner, and start a run with `rules`.
fn run_pair_with(rules: RunRules) -> (TestApp, TestApp) {
    let (host, client, _) = connected_pair();
    start_run(host, client, rules)
}

/// [`run_pair_with`] no countdown, and no avalanche to interfere.
fn run_pair() -> (TestApp, TestApp) {
    let (mut host, client, _) = connected_pair();
    host.set_setting(AVALANCHE_SETTING, 0);
    start_run(host, client, AT_ONCE)
}

/// Wait until both `apps` show the results.
fn wait_for_results(host: &mut TestApp, client: &mut TestApp) {
    update_until(&mut [host, client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results) && result(app).is_some())
    });
}

/// The first `kind` of obstacle on the slope `app` skis on that has clear snow before it.
fn first(app: &mut TestApp, kind: ObstacleKind) -> Obstacle {
    let course = Course::new(slope(app).unwrap());
    *course
        .obstacles()
        .iter()
        .find(|obstacle| obstacle.kind == kind && !course.is_powder(obstacle.x, obstacle.down))
        .unwrap()
}

#[test]
fn every_player_gets_one_skier_on_every_peer() {
    let (mut host, mut client) = run_pair();
    assert_eq!(skiers(&mut host), 2);
    assert_eq!(skiers(&mut client), 2);
    let players = client.player_list();
    let world = client.0.world_mut();
    let skiers: Vec<Skier> = world.query::<&Skier>().iter(world).cloned().collect();
    for player in players {
        let skier = skiers.iter().find(|s| s.owner == player.id).unwrap();
        assert_eq!((&skier.name, skier.color), (&player.name, player.color));
    }
}

#[test]
fn the_host_picks_the_slope_and_every_peer_skis_on_the_same_one() {
    let (mut host, client, _) = connected_pair();
    host.set_setting(LENGTH_SETTING, 0);
    host.set_setting(OBSTACLES_SETTING, 2);
    host.set_setting(AVALANCHE_SETTING, 0);
    let (mut host, mut client) = start_run(host, client, AT_ONCE);
    let picked = Slope {
        seed: 3,
        length: RunLength::Short,
        obstacles: Obstacles::Many,
        avalanche: false,
    };
    assert_eq!(slope(&mut host), Some(picked));
    assert_eq!(slope(&mut client), Some(picked));
}

#[test]
fn every_run_is_on_a_new_slope() {
    let seeds = [(), ()].map(|()| {
        let (mut host, mut client) = run_pair_with(RunRules {
            seed: None,
            ..AT_ONCE
        });
        let seed = slope(&mut host).unwrap().seed;
        assert_eq!(slope(&mut client).unwrap().seed, seed);
        seed
    });
    assert_ne!(seeds[0], seeds[1]);
}

#[test]
fn nobody_moves_until_the_countdown_ends() {
    let (mut host, mut client) = run_pair_with(RunRules {
        countdown: Duration::from_secs(2),
        ..AT_ONCE
    });
    hold(&mut client, KeyCode::KeyW);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(800));
    for app in [&mut host, &mut client] {
        for owner in [hosts, joiners] {
            let state = skier(app, owner).unwrap();
            assert!(state.speed.abs() < 1e-6 && state.down().abs() < 1e-3);
        }
    }

    // Then the slope takes everyone along, whether they press anything or not.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            [hosts, joiners]
                .iter()
                .all(|owner| skier(app, owner).is_some_and(|state| state.down() > 3.0))
        })
    });
}

#[test]
fn a_joiner_steers_and_jumps_on_every_peer() {
    let (mut host, mut client) = run_pair();
    hold(&mut client, KeyCode::KeyD);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| skier(app, joiners).is_some_and(|state| state.heading > 0.5))
    });
    // Nobody steers the host's skier.
    assert!(skier(&mut host, hosts).unwrap().heading.abs() < 1e-6);

    hold(&mut client, KeyCode::Space);
    let mut jumped = [false; 2];
    update_until(&mut [&mut host, &mut client], |apps| {
        for (app, jumped) in apps.iter_mut().zip(&mut jumped) {
            *jumped |= skier(app, joiners).is_some_and(|state| !state.grounded);
        }
        jumped == [true; 2]
    });
}

#[test]
fn skiing_into_a_tree_is_a_fall_on_every_peer_and_counts_once() {
    let (mut host, mut client) = run_pair();
    host.0.insert_resource(PartyStats::default());
    let tree = first(&mut host, ObstacleKind::Tree);
    for _ in 0..3 {
        put(&mut host, joiners, tree.x, tree.down - 5.0, CRUISE_SPEED);
        let mut fell = [false; 2];
        update_until(&mut [&mut host, &mut client], |apps| {
            for (app, fell) in apps.iter_mut().zip(&mut fell) {
                *fell |= skier(app, joiners).is_some_and(|state| state.tumble > 0.0);
            }
            fell == [true; 2]
        });
        // Up again and off.
        update_until(&mut [&mut host, &mut client], |apps| {
            apps.iter_mut().all(|app| {
                skier(app, joiners).is_some_and(|state| state.tumble <= 0.0 && state.speed > 3.0)
            })
        });
    }
    let players = host.player_list();
    let awards = host
        .0
        .world()
        .resource::<PartyStats>()
        .pick_awards(&players);
    let award = awards.iter().find(|award| joiners(award.player)).unwrap();
    assert_eq!(award.detail, "Fell 3 times skiing");
}

#[test]
fn the_first_skier_down_wins_on_every_peer() {
    let (mut host, mut client) = run_pair();
    put_at_finish(&mut host, joiners);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            matches!(
                status(app, joiners),
                Some(RunStatus::Finished { place: 1, .. })
            )
        })
    });
    assert_eq!(status(&mut client, hosts), Some(RunStatus::Skiing));
    put_at_finish(&mut host, hosts);

    wait_for_results(&mut host, &mut client);
    for app in [&mut host, &mut client] {
        let result = result(app).unwrap();
        assert_eq!(order(&result), ["1st Player 2", "2nd Player 1"]);
        assert!(
            result.summary.starts_with("Player 2 skied 900 m in "),
            "{result:?}"
        );
    }
}

#[test]
fn the_run_ends_a_while_after_the_first_skier_is_down() {
    let (mut host, client, _) = connected_pair();
    host.set_setting(AVALANCHE_SETTING, 0);
    let (mut host, mut client) = start_run(
        host,
        client,
        RunRules {
            finish_grace: Duration::from_secs(1),
            ..AT_ONCE
        },
    );
    put_at_finish(&mut host, hosts);

    wait_for_results(&mut host, &mut client);
    let result = result(&mut client).unwrap();
    assert_eq!(order(&result), ["1st Player 1", "2nd Player 2"]);
    // They got as far as they got.
    assert!(result.placements[1].note.ends_with(" m"), "{result:?}");
}

#[test]
fn the_avalanche_buries_whoever_it_reaches_on_every_peer() {
    let (mut host, mut client) = run_pair_with(AT_ONCE);
    // Behind the start line, just ahead of where the avalanche is let loose.
    put(&mut host, joiners, 0.0, 3.0 - AVALANCHE_HEAD_START, 0.0);

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| status(app, joiners) == Some(RunStatus::Buried))
    });
    for app in [&mut host, &mut client] {
        assert_eq!(status(app, hosts), Some(RunStatus::Skiing));
    }
    // It holds them where it got them.
    let held = skier(&mut host, joiners).unwrap().position;
    update_for(&mut [&mut host, &mut client], Duration::from_millis(300));
    assert_eq!(skier(&mut host, joiners).unwrap().position, held);

    put_at_finish(&mut host, hosts);
    wait_for_results(&mut host, &mut client);
    let result = result(&mut client).unwrap();
    assert_eq!(order(&result), ["1st Player 1", "2nd Player 2"]);
    assert!(
        result.placements[1].note.starts_with("buried at "),
        "{result:?}"
    );
}

#[test]
fn skiers_shove_each_other_on_every_peer() {
    let (mut host, mut client) = run_pair();
    let course = Course::new(slope(&mut host).unwrap());
    // Side by side on the clear snow after the start, the host's steering into the joiner's.
    let middle = course.middle(5.0);
    put(&mut host, hosts, middle - 1.5, 5.0, 12.0);
    put(&mut host, joiners, middle, 5.0, 12.0);
    hold(&mut host, KeyCode::KeyD);

    let mut shoved = [false; 2];
    update_until(&mut [&mut host, &mut client], |apps| {
        for (app, shoved) in apps.iter_mut().zip(&mut shoved) {
            *shoved |= skier(app, joiners).is_some_and(|state| state.shove > 0.5);
        }
        shoved == [true; 2]
    });
}

#[test]
fn the_run_is_abandoned_when_the_only_other_player_leaves() {
    let (mut host, mut client) = run_pair();
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && skiers(apps[0]) == 0
    });
    assert!(result(&mut host).is_none());
}

#[test]
fn the_run_is_over_when_the_only_other_player_leaves_after_you_finish() {
    let (mut host, mut client) = run_pair();
    put_at_finish(&mut host, hosts);
    update_until(&mut [&mut host, &mut client], |apps| {
        matches!(status(apps[0], hosts), Some(RunStatus::Finished { .. }))
    });
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Results)
    });
    assert_eq!(order(&result(&mut host).unwrap()), ["1st Player 1"]);
}

#[test]
fn skiers_are_gone_when_the_run_ends() {
    let (mut host, mut client) = run_pair();
    host.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| skiers(app) == 0 && slope(app).is_none())
    });
}

/// Where the joiner's skier is on each tick this app simulates, the first time it does: replays
/// during a rollback (which correct a wrong prediction) don't count.
#[derive(Resource, Default)]
struct FirstSimulated(BTreeMap<Tick, Vec3>);

fn record_first_simulated(
    timeline: Res<LocalTimeline>,
    rollback: Option<Res<Rollback>>,
    skiers: Query<(&Skier, &SkierState)>,
    mut first: ResMut<FirstSimulated>,
) {
    if rollback.is_some() {
        return;
    }
    if let Some((_, state)) = skiers.iter().find(|(skier, _)| joiners(skier.owner)) {
        first.0.entry(timeline.tick()).or_insert(state.position);
    }
}

/// Over a connection as slow as `--lag=average` on both ends, a joiner's own skier starts on the
/// same tick as on the host, and goes where the host says it does: steering, tucking and jumping
/// are predicted right.
#[test]
fn a_joiners_skier_is_predicted_right_over_an_average_connection() {
    let (mut host, mut client) = lagged_pair(LagPreset::Average);
    for app in [&mut host, &mut client] {
        app.0.insert_resource(FirstSimulated::default());
        app.0.add_systems(
            FixedUpdate,
            record_first_simulated.after(SkiingSystems::Bump),
        );
    }
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(10),
        |apps| {
            apps[1]
                .round_trip()
                .is_some_and(|rtt| rtt >= Duration::from_millis(70))
        },
    );
    hold(&mut client, KeyCode::KeyW);
    let (mut host, mut client) = start_run(
        host,
        client,
        RunRules {
            countdown: Duration::from_secs(1),
            ..AT_ONCE
        },
    );
    update_for(&mut [&mut host, &mut client], Duration::from_secs(2));
    hold(&mut client, KeyCode::KeyA);
    hold(&mut client, KeyCode::Space);
    update_for(&mut [&mut host, &mut client], Duration::from_secs(1));

    let on_host = &host.0.world().resource::<FirstSimulated>().0;
    let predicted = &client.0.world().resource::<FirstSimulated>().0;
    let gaps: Vec<(Tick, f32)> = predicted
        .iter()
        .filter_map(|(tick, position)| Some((*tick, position.distance(*on_host.get(tick)?))))
        .collect();
    let furthest = on_host.values().map(|at| -at.z).fold(0.0, f32::max);
    assert!(furthest > 8.0, "only got {furthest} m down");
    assert!(gaps.len() > 100, "too few ticks to compare: {}", gaps.len());
    let wrong: Vec<_> = gaps.iter().filter(|(_, gap)| *gap > 0.5).collect();
    assert!(
        wrong.is_empty(),
        "predicted wrong on {} ticks: {wrong:?}",
        wrong.len()
    );
}
