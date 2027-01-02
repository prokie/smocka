//! Icefall Keep integration tests: the heroes players picked, climbing back up the wall, shooting the frostborn, breaking and
//! mending the gate, getting friends up, the Great Bell, what the night has in store besides the
//! waves, embers, and how a night ends.

use std::f32::consts::PI;
use std::time::Duration;

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::icefall::body::{Hero, Tally, Vitals, aim_origin, body_center};
use smocka::minigames::icefall::embers::{Ember, EmberKind};
use smocka::minigames::icefall::foes::{Arrival, Foe, FoeHealth, FoeKind, FoeState, Mind};
use smocka::minigames::icefall::fortress::{
    BELL, GateCollider, LADDERS, PARAPET_BACK, WALL_FRONT, WALL_TOP,
};
use smocka::minigames::icefall::happenings::{Happened, Happening};
use smocka::minigames::icefall::hazards::{Hazard, HazardKind, Omen};
use smocka::minigames::icefall::heroes::{HeroKind, PickHero, PlayerHero};
use smocka::minigames::icefall::keep_input::LookAngles;
use smocka::minigames::icefall::round::{Siege, SiegeRules, Watch};
use smocka::minigames::outcome::MinigameResult;
use smocka::players::Player;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_for, update_until};

/// What an app was told happened in the keep, in order.
#[derive(Resource, Default)]
struct Heard(Vec<Happening>);

fn heard(app: &TestApp, wanted: impl Fn(&Happening) -> bool) -> bool {
    app.0.world().resource::<Heard>().0.iter().any(wanted)
}

fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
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

/// A host as the Warden and a joiner as Kestrel, in the keep on a night that lasts `night`. No
/// waves come: tests bring the foes they need.
fn keep_pair(night: Duration) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.players() == 2)
    });
    for (app, hero) in [
        (&mut host, HeroKind::Warden),
        (&mut client, HeroKind::Kestrel),
    ] {
        app.0.init_resource::<Heard>();
        app.0
            .add_observer(|happened: On<Happened>, mut heard: ResMut<Heard>| {
                heard.0.push(happened.0);
            });
        app.0.world_mut().commands().queue(PickHero(hero));
        app.0.world_mut().flush();
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            world
                .query::<(&Player, &PlayerHero)>()
                .iter(world)
                .filter(|(player, pick)| {
                    let hero = if hosts(player.id) {
                        HeroKind::Warden
                    } else {
                        HeroKind::Kestrel
                    };
                    pick.0 == hero
                })
                .count()
                == 2
        })
    });
    *host.0.world_mut().resource_mut::<SiegeRules>() = SiegeRules {
        countdown: Duration::ZERO,
        night: Some(night),
        waves: false,
    };
    host.start_minigame(Minigame::IcefallKeep);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::IcefallKeep))
                && heroes(app).len() == 2
                && siege(app).is_some()
                && gates(app) == 1
        })
    });
    (host, client)
}

fn long_night() -> (TestApp, TestApp) {
    keep_pair(Duration::from_secs(300))
}

fn heroes(app: &mut TestApp) -> Vec<(Hero, Vitals, Tally)> {
    let world = app.0.world_mut();
    world
        .query::<(&Hero, &Vitals, &Tally)>()
        .iter(world)
        .map(|(hero, vitals, tally)| (hero.clone(), *vitals, *tally))
        .collect()
}

/// How the host's hero is doing, or the joiner's.
fn hero(app: &mut TestApp, of_host: bool) -> (Vitals, Tally) {
    heroes(app)
        .into_iter()
        .find(|(hero, ..)| hosts(hero.owner) == of_host)
        .map(|(_, vitals, tally)| (vitals, tally))
        .expect("both players have a hero")
}

fn siege(app: &mut TestApp) -> Option<Siege> {
    let world = app.0.world_mut();
    world.query::<&Siege>().iter(world).next().copied()
}

fn change_siege(host: &mut TestApp, change: impl Fn(&mut Siege)) {
    let world = host.0.world_mut();
    for mut siege in world.query::<&mut Siege>().iter_mut(world) {
        change(&mut siege);
    }
}

fn gates(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world
        .query_filtered::<(), With<GateCollider>>()
        .iter(world)
        .count()
}

fn foes(app: &mut TestApp) -> usize {
    let world = app.0.world_mut();
    world.query::<&Foe>().iter(world).count()
}

/// Put the host's hero, or the joiner's, with their feet at `feet`.
fn place(host: &mut TestApp, of_host: bool, feet: Vec3) {
    let world = host.0.world_mut();
    for (hero, mut position) in world.query::<(&Hero, &mut Position)>().iter_mut(world) {
        if hosts(hero.owner) == of_host {
            position.0 = body_center(feet);
        }
    }
}

/// Where the feet of the host's hero are, or the joiner's.
fn feet(app: &mut TestApp, of_host: bool) -> Vec3 {
    let world = app.0.world_mut();
    world
        .query::<(&Hero, &Position)>()
        .iter(world)
        .find(|(hero, _)| hosts(hero.owner) == of_host)
        .map(|(_, position)| position.0 - body_center(Vec3::ZERO))
        .expect("both players have a hero")
}

/// Knock out the host's hero, or the joiner's.
fn knock_out(host: &mut TestApp, of_host: bool) {
    let world = host.0.world_mut();
    for (hero, mut vitals) in world.query::<(&Hero, &mut Vitals)>().iter_mut(world) {
        if hosts(hero.owner) == of_host {
            vitals.health = 0.0;
        }
    }
}

/// Bring a foe to `feet`, stunned for `stunned` seconds.
fn bring(host: &mut TestApp, client: &mut TestApp, kind: FoeKind, feet: Vec3, stunned: f32) {
    let before = foes(host);
    {
        let mut watch = host.0.world_mut().resource_mut::<Watch>();
        watch.next_arrival = 0.0;
        watch.waiting.push_back(Arrival::new(kind));
    }
    update_until(&mut [host, client], |apps| foes(apps[0]) > before);
    let world = host.0.world_mut();
    for (mut state, mut mind) in world.query::<(&mut FoeState, &mut Mind)>().iter_mut(world) {
        state.position = feet;
        mind.stunned = stunned;
    }
}

fn result(app: &mut TestApp) -> MinigameResult {
    let world = app.0.world_mut();
    world
        .query::<&MinigameResult>()
        .single(world)
        .unwrap()
        .clone()
}

fn until_results(host: &mut TestApp, client: &mut TestApp) {
    update_until(&mut [host, client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
}

#[test]
fn every_peer_sees_the_heroes_picked_and_each_predicts_only_their_own() {
    let (mut host, mut client) = long_night();
    for app in [&mut host, &mut client] {
        for (hero, vitals, tally) in heroes(app) {
            let kind = if hosts(hero.owner) {
                HeroKind::Warden
            } else {
                HeroKind::Kestrel
            };
            assert_eq!(hero.kind, kind);
            assert!((vitals.health - kind.stats().health).abs() < 1e-3);
            assert_eq!(tally, Tally::default());
        }
    }
    let world = client.0.world_mut();
    for (hero, predicted, interpolated) in world
        .query::<(&Hero, Has<Predicted>, Has<Interpolated>)>()
        .iter(world)
    {
        assert_eq!(predicted, !hosts(hero.owner));
        assert_eq!(interpolated, hosts(hero.owner));
    }
}

#[test]
fn whoever_jumped_off_the_wall_climbs_back_up_a_ladder_and_nowhere_else() {
    let (mut host, mut client) = long_night();
    let [_, ladder] = LADDERS;
    // Both run at the wall at an angle, but only the joiner gets to a ladder there.
    place(&mut host, true, ladder + Vec3::new(3.0, 0.0, -1.5));
    place(&mut host, false, ladder - Vec3::new(1.0, 0.0, 1.5));
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| feet(app, false).distance(ladder) < 2.5)
    });
    for app in [&mut host, &mut client] {
        *app.0.world_mut().resource_mut::<LookAngles>() = LookAngles {
            yaw: PI + 0.5,
            pitch: 0.0,
            initialized: true,
        };
        hold(app, KeyCode::KeyW);
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let feet = feet(app, false);
            feet.z > PARAPET_BACK && (feet.y - WALL_TOP).abs() < 0.1
        })
    });
    let beside = feet(&mut host, true);
    assert!(beside.y < 0.1 && beside.z < WALL_FRONT, "{beside}");
}

#[test]
fn a_joiners_arrows_kill_a_nibbler_and_score_for_it_alone() {
    let (mut host, mut client) = long_night();
    let shooter = Vec3::new(0.0, 0.0, -20.0);
    let target = Vec3::new(0.0, 0.0, -14.0);
    place(&mut host, false, shooter);
    bring(&mut host, &mut client, FoeKind::Nibbler, target, 60.0);
    update_until(&mut [&mut host, &mut client], |apps| foes(apps[1]) == 1);
    // Turned around to the keep. Arrows start over the shoulder, and drop a little.
    let from = aim_origin(body_center(shooter), PI);
    let aim = target + Vec3::Y * 0.5 - from;
    *client.0.world_mut().resource_mut::<LookAngles>() = LookAngles {
        yaw: (-aim.x).atan2(-aim.z),
        pitch: aim.y.atan2(aim.xz().length()),
        initialized: true,
    };
    client
        .0
        .world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| foes(app) == 0)
    });
    for app in [&mut host, &mut client] {
        assert!(heard(app, |happening| matches!(
            happening,
            Happening::FoeHurt { kind: FoeKind::Nibbler, killed: true, by: Some(by), .. }
                if !hosts(*by)
        )));
    }
    let (_, tally) = hero(&mut host, false);
    assert_eq!(tally.kills, 1);
    assert!(tally.points > 0);
    assert_eq!(hero(&mut host, true).1, Tally::default());
}

#[test]
fn a_brute_breaks_the_gate_and_a_joiner_raises_it_again_on_every_peer() {
    let (mut host, mut client) = long_night();
    // Out of its sight, up on the wall.
    place(&mut host, true, Vec3::new(18.0, WALL_TOP, 0.0));
    place(&mut host, false, Vec3::new(-18.0, WALL_TOP, 0.0));
    change_siege(&mut host, |siege| siege.gate = 1.0);
    bring(
        &mut host,
        &mut client,
        FoeKind::Brute,
        Vec3::new(0.0, 0.0, -3.0),
        0.0,
    );
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| gates(app) == 0 && siege(app).is_some_and(|siege| !siege.gate_stands()))
    });

    // With the Brute gone, and nearly enough of the gate mended already.
    let world = host.0.world_mut();
    let gone: Vec<Entity> = world
        .query_filtered::<Entity, With<Foe>>()
        .iter(world)
        .collect();
    for foe in gone {
        world.despawn(foe);
    }
    change_siege(&mut host, |siege| siege.gate = siege.gate_max * 0.23);
    place(&mut host, false, Vec3::new(0.0, 0.0, 2.8));
    hold(&mut client, KeyCode::KeyE);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| gates(app) == 1 && siege(app).is_some_and(|siege| siege.gate_stands()))
    });
    release(&mut client, KeyCode::KeyE);
    for app in [&mut host, &mut client] {
        assert!(heard(app, |happening| *happening == Happening::GateBroke));
        assert!(heard(app, |happening| *happening == Happening::GateStands));
    }
    assert!(hero(&mut host, false).1.points > 0, "mending earns points");
}

#[test]
fn a_joiner_gets_the_host_back_up() {
    let (mut host, mut client) = long_night();
    place(&mut host, true, Vec3::new(0.0, 0.0, 8.0));
    place(&mut host, false, Vec3::new(1.0, 0.0, 8.0));
    knock_out(&mut host, true);
    update_until(&mut [&mut host, &mut client], |apps| {
        !hero(apps[1], true).0.is_up()
    });
    hold(&mut client, KeyCode::KeyE);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| hero(app, true).0.is_up())
    });
    release(&mut client, KeyCode::KeyE);
    let (_, tally) = hero(&mut host, false);
    assert_eq!(tally.revives, 1);
    assert!(heard(&client, |happening| matches!(
        happening,
        Happening::HeroUp { by: Some(by), .. } if !hosts(*by)
    )));
    assert_eq!(
        host.phase(),
        Some(SessionPhase::Playing(Minigame::IcefallKeep))
    );
}

#[test]
fn the_great_bell_brings_an_avalanche_onto_the_lake_but_not_into_the_keep() {
    let (mut host, mut client) = long_night();
    let inside = Vec3::new(10.0, 0.0, 8.0);
    bring(&mut host, &mut client, FoeKind::Spitter, inside, 60.0);
    // Bringing one puts all of them there, so the one inside goes back in afterwards.
    let world = host.0.world_mut();
    let first = world
        .query_filtered::<Entity, With<Foe>>()
        .single(world)
        .unwrap();
    bring(
        &mut host,
        &mut client,
        FoeKind::Brute,
        Vec3::new(0.0, 0.0, -20.0),
        60.0,
    );
    host.0
        .world_mut()
        .get_mut::<FoeState>(first)
        .unwrap()
        .position = inside;

    // It doesn't ring before it's charged.
    place(&mut host, false, BELL + Vec3::new(-1.0, 0.0, -1.0));
    hold(&mut client, KeyCode::KeyE);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(300));
    assert!(!heard(&host, |happening| matches!(
        happening,
        Happening::BellRang { .. }
    )));
    change_siege(&mut host, |siege| siege.bell = 1.0);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| heard(app, |happening| *happening == Happening::Avalanche))
    });
    release(&mut client, KeyCode::KeyE);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| foes(app) == 1)
    });
    assert!(host.0.world().get_entity(first).is_ok());
    assert!(siege(&mut client).is_some_and(|siege| siege.bell < 1.0));
}

/// How much health every foe has left, by kind.
fn health(app: &mut TestApp, kind: FoeKind) -> Vec<f32> {
    let world = app.0.world_mut();
    world
        .query::<(&Foe, &FoeHealth)>()
        .iter(world)
        .filter(|(foe, _)| foe.kind == kind)
        .map(|(_, health)| health.0)
        .collect()
}

fn hurt(host: &mut TestApp, kind: FoeKind, left: f32) {
    let world = host.0.world_mut();
    for (foe, mut health) in world.query::<(&Foe, &mut FoeHealth)>().iter_mut(world) {
        if foe.kind == kind {
            health.0 = left;
        }
    }
}

fn soon(host: &mut TestApp, omen: Omen) {
    let mut watch = host.0.world_mut().resource_mut::<Watch>();
    watch.omens.push((0.0, omen));
}

/// Both heroes up on the wall, out of everyone's way.
fn up_on_the_wall(host: &mut TestApp) {
    place(host, true, Vec3::new(18.0, WALL_TOP, 0.0));
    place(host, false, Vec3::new(-18.0, WALL_TOP, 0.0));
}

#[test]
fn a_rumbler_rolls_into_the_gate_and_every_peer_sees_what_that_costs() {
    let (mut host, mut client) = long_night();
    up_on_the_wall(&mut host);
    let on_lake = Vec3::new(0.0, 0.0, -14.0);
    bring(&mut host, &mut client, FoeKind::Rumbler, on_lake, 0.0);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let gate = siege(app).map_or(1.0, |siege| siege.gate_share());
            foes(app) == 0
                && gate < 0.95
                && heard(app, |happening| {
                    matches!(happening, Happening::Rumbled { .. })
                })
        })
    });
    // Nobody shot it.
    assert_eq!(hero(&mut host, true).1.kills, 0);
}

#[test]
fn a_rimewing_flies_over_the_wall_and_hurts_whoever_is_behind_it() {
    let (mut host, mut client) = long_night();
    // The only one it can reach. The other one is knocked out.
    place(&mut host, true, Vec3::new(0.0, 0.0, 9.0));
    knock_out(&mut host, false);
    let on_lake = Vec3::new(0.0, 9.0, -16.0);
    bring(&mut host, &mut client, FoeKind::Rimewing, on_lake, 0.0);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let (vitals, _) = hero(app, true);
            vitals.health < vitals.max
        })
    });
    assert!(siege(&mut host).is_some_and(|siege| siege.gate_share() >= 1.0));
}

#[test]
fn a_chanter_mends_and_hurries_whoever_hears_it() {
    let (mut host, mut client) = long_night();
    up_on_the_wall(&mut host);
    let on_lake = Vec3::new(0.0, 0.0, -16.0);
    bring(&mut host, &mut client, FoeKind::Brute, on_lake, 60.0);
    hurt(&mut host, FoeKind::Brute, 50.0);
    // Bringing one stuns everyone for as long.
    bring(&mut host, &mut client, FoeKind::Chanter, on_lake, 0.0);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let mended = health(app, FoeKind::Brute).iter().all(|left| *left > 80.0);
            let world = app.0.world_mut();
            let hurried = world
                .query::<(&Foe, &FoeState)>()
                .iter(world)
                .any(|(foe, state)| foe.kind == FoeKind::Brute && state.hurried);
            mended && hurried
        })
    });
}

#[test]
fn ice_off_the_falls_is_marked_for_every_peer_before_it_hurts_heroes_and_foes() {
    let (mut host, mut client) = long_night();
    soon(&mut host, Omen::Icefall);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            let marked = world
                .query::<&Hazard>()
                .iter(world)
                .any(|hazard| hazard.kind == HazardKind::Ice);
            marked && heard(app, |told| *told == Happening::Omen(Omen::Icefall))
        })
    });
    assert!(!heard(&host, |told| matches!(
        told,
        Happening::IceFell { .. }
    )));
    // One right on a hero and on a Nibbler next to them.
    let at = Vec3::new(0.0, 0.0, 9.0);
    place(&mut host, true, at);
    bring(&mut host, &mut client, FoeKind::Nibbler, at + Vec3::X, 60.0);
    let world = host.0.world_mut();
    for mut hazard in world.query::<&mut Hazard>().iter_mut(world) {
        hazard.at = at;
    }
    update_until(&mut [&mut host, &mut client], |apps| {
        let (vitals, _) = hero(apps[1], true);
        vitals.health < vitals.max && health(apps[1], FoeKind::Nibbler).is_empty()
    });
}

#[test]
fn frostborn_dig_their_way_into_the_courtyard_with_the_gate_still_whole() {
    let (mut host, mut client) = long_night();
    up_on_the_wall(&mut host);
    soon(&mut host, Omen::Burrow);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            let world = app.0.world_mut();
            let inside = world
                .query::<&FoeState>()
                .iter(world)
                .filter(|state| state.position.z > WALL_FRONT)
                .count();
            inside >= 2 && heard(app, |told| matches!(told, Happening::PitOpened { .. }))
        })
    });
    assert!(siege(&mut client).is_some_and(|siege| siege.gate_stands()));
}

#[test]
fn a_blizzard_blows_for_every_peer_and_passes() {
    let (mut host, mut client) = long_night();
    soon(&mut host, Omen::Blizzard);
    let blows = |app: &mut TestApp| siege(app).is_some_and(|siege| siege.blizzard);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| blows(app))
    });
    host.0.world_mut().resource_mut::<Watch>().blizzard_left = 0.1;
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| !blows(app))
    });
}

#[test]
fn a_joiner_picks_up_an_ember_and_burns_with_it_on_every_peer() {
    let (mut host, mut client) = long_night();
    let at = Vec3::new(3.0, 0.0, 9.0);
    place(&mut host, false, at);
    place(&mut host, true, Vec3::new(-5.0, 0.0, 9.0));
    let world = host.0.world_mut();
    let now = world.resource::<lightyear::prelude::LocalTimeline>().tick();
    world.spawn(Ember::new(EmberKind::Blaze, at + Vec3::Y * 3.0, at, now).bundle());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            hero(app, false).0.blaze_until.is_some()
                && heard(app, |told| {
                    matches!(
                        told,
                        Happening::EmberTaken { hero, kind: EmberKind::Blaze, .. } if !hosts(*hero)
                    )
                })
        })
    });
    for app in [&mut host, &mut client] {
        assert!(hero(app, true).0.blaze_until.is_none());
        let world = app.0.world_mut();
        assert_eq!(world.query::<&Ember>().iter(world).count(), 0);
    }
}

#[test]
fn the_colossus_roars_once_it_has_lost_a_third_of_its_health() {
    let (mut host, mut client) = long_night();
    up_on_the_wall(&mut host);
    let on_lake = Vec3::new(0.0, 0.0, -20.0);
    bring(&mut host, &mut client, FoeKind::Colossus, on_lake, 60.0);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(200));
    let roars = |app: &TestApp| {
        let told = &app.0.world().resource::<Heard>().0;
        told.iter()
            .filter(|told| matches!(told, Happening::Roar { .. }))
            .count()
    };
    assert_eq!(roars(&host), 0);
    let most = FoeKind::Colossus.stats().health;
    hurt(&mut host, FoeKind::Colossus, most * 0.6);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| roars(app) == 1)
    });
    update_for(&mut [&mut host, &mut client], Duration::from_millis(200));
    assert_eq!(roars(&host), 1);
    hurt(&mut host, FoeKind::Colossus, most * 0.3);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| roars(app) == 2)
    });
}

#[test]
fn dawn_ends_the_night_and_whoever_scored_most_wins() {
    let (mut host, mut client) = keep_pair(Duration::from_secs(2));
    let world = host.0.world_mut();
    for (hero, mut tally) in world.query::<(&Hero, &mut Tally)>().iter_mut(world) {
        tally.points = if hosts(hero.owner) { 40 } else { 70 };
    }
    until_results(&mut host, &mut client);
    for app in [&mut host, &mut client] {
        let result = result(app);
        assert!(result.summary.contains("Dawn"), "{}", result.summary);
        assert_eq!(result.placements.len(), 2);
        assert!(!hosts(result.placements[0].player));
        assert_eq!(result.placements[0].place, 1);
        assert_eq!(result.placements[0].note, "70 pts");
        assert!(hosts(result.placements[1].player));
        assert_eq!(result.placements[1].place, 2);
    }
}

#[test]
fn the_keep_falls_when_the_heartfire_goes_out() {
    let (mut host, mut client) = long_night();
    change_siege(&mut host, |siege| siege.heart = 0.0);
    until_results(&mut host, &mut client);
    let result = result(&mut client);
    assert!(result.summary.contains("Heartfire"), "{}", result.summary);
}

#[test]
fn the_keep_falls_when_every_hero_is_down_but_not_before() {
    let (mut host, mut client) = long_night();
    knock_out(&mut host, false);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(300));
    assert_eq!(
        host.phase(),
        Some(SessionPhase::Playing(Minigame::IcefallKeep))
    );
    knock_out(&mut host, true);
    until_results(&mut host, &mut client);
    let result = result(&mut client);
    assert!(result.summary.contains("Every hero"), "{}", result.summary);
}

#[test]
fn the_waves_come_over_the_lake_for_every_peer() {
    let (mut host, mut client) = long_night();
    host.0.world_mut().resource_mut::<SiegeRules>().waves = true;
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| foes(app) > 0 && siege(app).is_some_and(|siege| siege.wave == 1))
    });
    assert!(heard(&client, |happening| matches!(
        happening,
        Happening::Wave { number: 1, .. }
    )));
}

#[test]
fn whoever_is_left_holds_the_keep_when_a_joiner_leaves() {
    let (mut host, mut client) = long_night();
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        heroes(apps[0]).len() == 1
    });
    update_for(&mut [&mut host], Duration::from_millis(200));
    assert_eq!(
        host.phase(),
        Some(SessionPhase::Playing(Minigame::IcefallKeep))
    );
    assert!(hero(&mut host, true).0.is_up());
}
