//! Whoever is knocked out goes flying on every peer's screen: each shows one loose body of its own,
//! which is gone again in the lobby. Bodies are never replicated, or joiners would see two.

use std::time::Duration;

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::{LocalTimeline, PeerId};
use smocka::minigames::Minigame;
use smocka::minigames::dodge::HEARTS_SETTING;
use smocka::minigames::dodge::dodger::{Dodger, DodgerState};
use smocka::minigames::dodge::hazards::Bomb;
use smocka::minigames::dodge::launcher::spawn_hazard;
use smocka::minigames::dodge::round::DodgeRules;
use smocka::minigames::melee::body::{Fighter, Health, body_center_from_feet};
use smocka::minigames::melee::round::MeleeRules;
use smocka::minigames::obstacle_course::runner::{Runner, RunnerState};
use smocka::minigames::tumble::Tumble;
use smocka::session::{ReturnToLobby, SessionPhase};

use crate::common::{TestApp, update_for, update_until, update_until_within};
use crate::leaks::connected_visual_pair;

/// How many bodies an app has shown.
#[derive(Resource, Default)]
struct BodiesThrown(u32);

fn joiners(id: PeerId) -> bool {
    !matches!(id, PeerId::Local(_))
}

fn thrown(app: &TestApp) -> u32 {
    app.0.world().resource::<BodiesThrown>().0
}

fn count<C: Component>(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world.query::<&C>().iter(world).count()
}

/// Two apps that draw `game`, with a `C` for each of their players.
fn playing<C: Component>(game: Minigame, set_up: impl FnOnce(&mut TestApp)) -> (TestApp, TestApp) {
    let (mut host, mut client) = connected_visual_pair();
    for app in [&mut host, &mut client] {
        app.0.init_resource::<BodiesThrown>();
        app.0
            .add_observer(|_: On<Add<Tumble>>, mut seen: ResMut<BodiesThrown>| seen.0 += 1);
    }
    set_up(&mut host);
    host.start_minigame(game);
    let slow = Duration::from_secs(15);
    update_until_within(&mut [&mut host, &mut client], slow, |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Playing(game)) && count::<C>(app) == 2)
    });
    // For everyone to be drawn.
    update_for(&mut [&mut host, &mut client], Duration::from_millis(100));
    (host, client)
}

/// Wait until both show a body, and then see that they show only one, and none in the lobby.
fn each_shows_one_body(host: &mut TestApp, client: &mut TestApp) {
    let slow = Duration::from_secs(10);
    update_until_within(&mut [host, client], slow, |apps| {
        apps.iter().all(|app| thrown(app) > 0)
    });
    update_for(&mut [host, client], Duration::from_millis(300));
    assert_eq!((thrown(host), thrown(client)), (1, 1));

    ReturnToLobby.apply(host.0.world_mut());
    update_until(&mut [host, client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Lobby) && count::<Tumble>(app) == 0)
    });
}

#[test]
fn a_dodger_who_is_out_goes_flying_on_every_peer() {
    let (mut host, mut client) = playing::<Dodger>(Minigame::Dodge, |host| {
        host.set_setting(HEARTS_SETTING, 1);
        host.0.world_mut().insert_resource(DodgeRules {
            countdown: Duration::ZERO,
            hazards: false,
            ..default()
        });
    });
    let world = host.0.world_mut();
    let target = world
        .query::<(&Dodger, &DodgerState)>()
        .iter(world)
        .find(|(dodger, _)| joiners(dodger.owner))
        .map(|(_, state)| state.ground())
        .unwrap();
    let lands_at = world.resource::<LocalTimeline>().tick() + 40;
    spawn_hazard(&mut world.commands(), Bomb { target, lands_at });
    world.flush();
    each_shows_one_body(&mut host, &mut client);
}

#[test]
fn a_knight_who_is_out_goes_flying_on_every_peer() {
    let (mut host, mut client) = playing::<Fighter>(Minigame::Melee, |host| {
        host.0.world_mut().insert_resource(MeleeRules {
            countdown: Duration::ZERO,
            sudden_death_delay: Duration::ZERO,
            sudden_death_shrink: Duration::ZERO,
            ..default()
        });
    });
    // The fire ring gets the joiner, who is outside it with hardly any health left.
    let world = host.0.world_mut();
    for (fighter, mut position, mut health) in world
        .query::<(&Fighter, &mut Position, &mut Health)>()
        .iter_mut(world)
    {
        if joiners(fighter.owner) {
            position.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -12.0));
            health.remaining = 1;
        } else {
            position.0 = body_center_from_feet(Vec3::new(0.0, 1.4, 1.0));
        }
    }
    each_shows_one_body(&mut host, &mut client);
}

#[test]
fn a_runner_who_fell_tumbles_on_while_they_run_again() {
    let (mut host, mut client) = playing::<Runner>(Minigame::ObstacleCourse, |_| {});
    let world = host.0.world_mut();
    for (runner, mut state) in world.query::<(&Runner, &mut RunnerState)>().iter_mut(world) {
        if joiners(runner.owner) {
            // The joiner predicted otherwise, so this also takes a rollback.
            state.position = Vec3::new(25.0, -5.0, 0.0);
            state.velocity = Vec3::NEG_Y * 10.0;
            state.grounded = false;
        }
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| thrown(app) == 1)
    });
    // It goes away by itself, with the run still on.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| count::<Tumble>(app) == 0)
    });
    for app in [&host, &client] {
        assert_eq!(thrown(app), 1);
        assert_eq!(
            app.phase(),
            Some(SessionPhase::Playing(Minigame::ObstacleCourse))
        );
    }
}
