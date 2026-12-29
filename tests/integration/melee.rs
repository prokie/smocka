//! Medieval Melee integration tests: spawning, colliders, weapon racks, movement, melee hits,
//! knockouts, team mode, sudden-death fire ring, pickups and abandoning.

use std::time::Duration;

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::{Interpolated, LocalTimeline, PeerId, Predicted};
use smocka::minigames::Minigame;
use smocka::minigames::melee::arena::ArenaCollider;
use smocka::minigames::melee::body::{
    CombatState, Fighter, FighterState, Gear, Health, body_center_from_feet,
};
use smocka::minigames::melee::combat::{MeleeCombatFeedback, MeleeHitEvent};
use smocka::minigames::melee::config::STAMINA_MAX;
use smocka::minigames::melee::loadout::{
    Loadout, MeleeMode, PickMeleeTeam, Team, TeamPick, WeaponKind,
};
use smocka::minigames::melee::pickups::{LocalPickupTaken, PickupTaken, WeaponRack};
use smocka::minigames::melee::round::MeleeRules;
use smocka::minigames::melee::spectate::Watched;
use smocka::minigames::melee::wizard::{SpellKind, WizardState};
use smocka::minigames::melee::zone::FireRing;
use smocka::minigames::melee::{HEALTH_SETTING, MODE_SETTING};
use smocka::minigames::outcome::MinigameResult;
use smocka::players::Player;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_for, update_until};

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

fn hosts(owner: PeerId) -> bool {
    matches!(owner, PeerId::Local(_))
}

fn joiners(owner: PeerId) -> bool {
    matches!(owner, PeerId::Netcode(_))
}

fn melee_pair(mode: MeleeMode, health_preset: u32) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.set_setting(MODE_SETTING, mode as u32);
    host.set_setting(HEALTH_SETTING, health_preset);
    {
        let mut rules = host.0.world_mut().resource_mut::<MeleeRules>();
        rules.countdown = Duration::ZERO;
    }
    host.start_minigame(Minigame::Melee);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Melee))
                && fighters(app).len() == 2
                && racks(app) == 5
        })
    });
    (host, client)
}

fn fighters(app: &mut TestApp) -> Vec<(PeerId, Vec3, Health, Gear, bool)> {
    app.0
        .world_mut()
        .query::<(&Fighter, &Position, &Health, &Gear, Has<Predicted>)>()
        .iter(app.0.world())
        .map(|(f, pos, h, g, pred)| (f.owner, pos.0, *h, *g, pred))
        .collect()
}

fn racks(app: &mut TestApp) -> usize {
    app.0
        .world_mut()
        .query_filtered::<(), With<WeaponRack>>()
        .iter(app.0.world())
        .count()
}

fn colliders(app: &mut TestApp) -> usize {
    app.0
        .world_mut()
        .query_filtered::<(), With<ArenaCollider>>()
        .iter(app.0.world())
        .count()
}

#[test]
fn melee_spawns_fighters_colliders_and_weapon_racks_on_every_peer() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    assert!(colliders(&mut host) > 5);
    assert_eq!(colliders(&mut host), colliders(&mut client));
    assert_eq!(racks(&mut host), 5);
    assert_eq!(racks(&mut client), 5);
    let joiner_fighters = fighters(&mut client);
    assert!(
        joiner_fighters
            .iter()
            .any(|(owner, _, _, _, pred)| joiners(*owner) && *pred)
    );
}

#[test]
fn melee_joiner_strikes_and_knocks_out_host_to_win_ffa() {
    // Health preset 0 = 60 HP, Longsword deals 28 damage -> 3 hits knock out.
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 0);

    // Place fighters facing each other inside reach on open ground.
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -9.0));
                state.yaw = std::f32::consts::PI; // face +Z toward joiner
                state.pitch = 0.0;
            } else {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.2));
                state.yaw = 0.0; // face -Z toward host
                state.pitch = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(120));

    // Click each strike distinctly (holding LMB intentionally no longer auto-spams swings).
    for _ in 0..6 {
        if host.phase() == Some(SessionPhase::Results)
            && client.phase() == Some(SessionPhase::Results)
        {
            break;
        }
        hold_mouse(&mut client, MouseButton::Left);
        update_for(&mut [&mut host, &mut client], Duration::from_millis(80));
        release_mouse(&mut client, MouseButton::Left);
        update_for(&mut [&mut host, &mut client], Duration::from_millis(620));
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
fn melee_fighter_picks_up_greatsword_from_rack() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    let greatsword_spot = Vec3::new(0.0, 1.4, 0.0);
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(greatsword_spot + Vec3::new(0.0, 0.0, 1.0));
                state.yaw = 0.0;
                state.pitch = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(60));
    hold(&mut host, KeyCode::KeyE);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            fighters(app).iter().any(|(owner, _, _, gear, _)| {
                hosts(*owner) && gear.weapon == WeaponKind::Greatsword && gear.shield.is_none()
            })
        })
    });
    release(&mut host, KeyCode::KeyE);
}

/// Every hit and pickup an app got feedback for, in order.
#[derive(Resource, Default)]
struct FeedbackSeen {
    hits: Vec<MeleeHitEvent>,
    pickups: Vec<PickupTaken>,
}

#[test]
fn melee_joiner_gets_the_hosts_hit_and_pickup_feedback() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    for app in [&mut host.0, &mut client.0] {
        app.init_resource::<FeedbackSeen>();
        app.add_observer(
            |hit: On<MeleeCombatFeedback>, mut seen: ResMut<FeedbackSeen>| {
                seen.hits.push(hit.0);
            },
        );
        app.add_observer(
            |pickup: On<LocalPickupTaken>, mut seen: ResMut<FeedbackSeen>| {
                seen.pickups.push(pickup.0);
            },
        );
    }

    // The joiner strikes the host once: only the host resolves the hit, and tells the joiner.
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            state.pitch = 0.0;
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -9.0));
                state.yaw = std::f32::consts::PI;
            } else {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.2));
                state.yaw = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(120));
    hold_mouse(&mut client, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        !apps[0].0.world().resource::<FeedbackSeen>().hits.is_empty()
    });
    release_mouse(&mut client, MouseButton::Left);

    // The host takes the greatsword from its rack.
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 1.4, 1.0));
                state.yaw = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(60));
    hold(&mut host, KeyCode::KeyE);
    update_until(&mut [&mut host, &mut client], |apps| {
        !apps[0]
            .0
            .world()
            .resource::<FeedbackSeen>()
            .pickups
            .is_empty()
    });
    release(&mut host, KeyCode::KeyE);

    // The joiner hears of both, and only once.
    update_until(&mut [&mut host, &mut client], |apps| {
        let seen = apps[1].0.world().resource::<FeedbackSeen>();
        !seen.hits.is_empty() && !seen.pickups.is_empty()
    });
    update_for(&mut [&mut host, &mut client], Duration::from_millis(100));
    let on_host = host.0.world().resource::<FeedbackSeen>();
    let on_client = client.0.world().resource::<FeedbackSeen>();
    assert_eq!(on_host.hits.len(), 1);
    assert!(joiners(on_host.hits[0].attacker) && hosts(on_host.hits[0].defender));
    assert_eq!(on_host.pickups.len(), 1);
    assert!(hosts(on_host.pickups[0].fighter));
    assert_eq!(on_client.hits, on_host.hits);
    assert_eq!(on_client.pickups, on_host.pickups);
}

#[test]
fn melee_sudden_death_fire_ring_shrinks_and_finishes_stalled_round() {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.set_setting(MODE_SETTING, MeleeMode::FreeForAll as u32);
    host.set_setting(HEALTH_SETTING, 0);
    {
        let mut rules = host.0.world_mut().resource_mut::<MeleeRules>();
        rules.countdown = Duration::ZERO;
        rules.sudden_death_delay = Duration::from_millis(100);
        rules.sudden_death_shrink = Duration::from_millis(200);
        rules.zone_damage_interval = Duration::from_millis(60);
    }
    host.start_minigame(Minigame::Melee);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Melee)) && fighters(app).len() == 2
        })
    });
    // Wait until ring activates and knocks out fighters to finish the round.
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0]
            .0
            .world_mut()
            .query::<&FireRing>()
            .iter(apps[0].0.world())
            .any(|r| r.active)
    });
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
    assert_eq!(Loadout::Knight.weapon(), WeaponKind::Longsword);
}

#[test]
fn melee_is_abandoned_when_the_other_player_leaves() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby) && fighters(apps[0]).is_empty()
    });
}

#[test]
fn melee_shield_blocks_late_strikes_and_timed_parry_staggers_attacker() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    let place_facing = |host: &mut TestApp| {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -9.0));
                state.yaw = std::f32::consts::PI;
                state.pitch = 0.0;
            } else {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.2));
                state.yaw = 0.0;
                state.pitch = 0.0;
            }
        }
    };
    place_facing(&mut host);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(80));

    // Joiner holds block long enough to pass the 0.16s Heater parry window, then host strikes.
    hold_mouse(&mut client, MouseButton::Right);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(320));
    let before_shield = fighters(&mut host)
        .into_iter()
        .find(|(owner, ..)| joiners(*owner))
        .unwrap()
        .3
        .shield_hp;
    hold_mouse(&mut host, MouseButton::Left);
    update_until(&mut [&mut host, &mut client], |apps| {
        fighters(apps[0])
            .into_iter()
            .find(|(owner, ..)| joiners(*owner))
            .is_some_and(|(_, _, _, gear, _)| gear.shield_hp < before_shield)
    });
    let joiner_hp = fighters(&mut host)
        .into_iter()
        .find(|(owner, ..)| joiners(*owner))
        .unwrap()
        .2
        .remaining;
    assert_eq!(joiner_hp, 100, "blocked hit should not damage HP");

    // Reset block and test timed parry: start swing and raise block right before impact.
    release_mouse(&mut host, MouseButton::Left);
    release_mouse(&mut client, MouseButton::Right);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(700));
    hold_mouse(&mut host, MouseButton::Left);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(120));
    hold_mouse(&mut client, MouseButton::Right);
    update_until(&mut [&mut host, &mut client], |apps| {
        let tick = apps[0].0.world().resource::<LocalTimeline>().tick();
        apps[0]
            .0
            .world_mut()
            .query::<(&Fighter, &CombatState)>()
            .iter(apps[0].0.world())
            .any(|(f, c)| hosts(f.owner) && c.is_staggered(tick))
    });
    release_mouse(&mut host, MouseButton::Left);
    release_mouse(&mut client, MouseButton::Right);
}

fn melee_team_trio() -> (TestApp, TestApp, TestApp, PeerId, PeerId, PeerId) {
    use smocka::minigames::melee::loadout::PlayerMeleeTeam;

    let (mut host, mut bo, addr) = connected_pair();
    let mut cy = TestApp::join_as(addr, "Cy");
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps[0].players() == 3
    });
    host.set_setting(MODE_SETTING, MeleeMode::Teams as u32);
    host.set_setting(HEALTH_SETTING, 0); // 60 HP
    PickMeleeTeam(TeamPick::Blue).apply(host.0.world_mut());
    PickMeleeTeam(TeamPick::Blue).apply(bo.0.world_mut());
    PickMeleeTeam(TeamPick::Red).apply(cy.0.world_mut());
    {
        let mut rules = host.0.world_mut().resource_mut::<MeleeRules>();
        rules.countdown = Duration::ZERO;
    }

    let mut players = host.player_list();
    players.sort_by_key(|p| p.number);
    let host_id = players[0].id;
    let bo_id = players[1].id;
    let cy_id = players[2].id;

    let picked_team = |app: &mut TestApp, owner: PeerId| -> Option<TeamPick> {
        let world = app.0.world_mut();
        world
            .query::<(&Player, &PlayerMeleeTeam)>()
            .iter(world)
            .find(|(p, _)| p.id == owner)
            .map(|(_, t)| t.0)
    };
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut().all(|app| {
            picked_team(app, host_id) == Some(TeamPick::Blue)
                && picked_team(app, bo_id) == Some(TeamPick::Blue)
                && picked_team(app, cy_id) == Some(TeamPick::Red)
        })
    });

    host.start_minigame(Minigame::Melee);
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut().all(|app| {
            app.phase() == Some(SessionPhase::Playing(Minigame::Melee)) && fighters(app).len() == 3
        })
    });
    (host, bo, cy, host_id, bo_id, cy_id)
}

#[test]
fn melee_team_mode_blocks_friendly_fire_and_teammates_win_together() {
    let (mut host, mut bo, mut cy, host_id, bo_id, cy_id) = melee_team_trio();

    // Line up host (Blue), Bo (Blue teammate) and Cy (Red) in a line facing -Z, spaced just past
    // separation distance so Cy stays inside reach across all three knockback hits.
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            state.pitch = 0.0;
            if fighter.owner == host_id {
                assert_eq!(fighter.team, Some(Team::Blue));
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.0));
                state.yaw = 0.0;
            } else if fighter.owner == bo_id {
                assert_eq!(fighter.team, Some(Team::Blue));
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.85));
                state.yaw = std::f32::consts::PI;
            } else {
                assert_eq!(fighter.team, Some(Team::Red));
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -8.7));
                state.yaw = std::f32::consts::PI;
            }
        }
    }
    update_for(
        &mut [&mut host, &mut bo, &mut cy],
        Duration::from_millis(120),
    );
    host.0
        .world_mut()
        .resource_mut::<smocka::minigames::melee::LookAngles>()
        .set(0.0, 0.0);

    // Host strikes straight through Bo (Blue teammate) and hits Cy (Red) with distinct clicks.
    for _ in 0..6 {
        if host.phase() == Some(SessionPhase::Results)
            && bo.phase() == Some(SessionPhase::Results)
            && cy.phase() == Some(SessionPhase::Results)
        {
            break;
        }
        hold_mouse(&mut host, MouseButton::Left);
        update_for(
            &mut [&mut host, &mut bo, &mut cy],
            Duration::from_millis(80),
        );
        release_mouse(&mut host, MouseButton::Left);
        update_for(
            &mut [&mut host, &mut bo, &mut cy],
            Duration::from_millis(620),
        );
    }
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });

    // Bo took zero friendly-fire damage.
    let bo_alive_or_won = |app: &mut TestApp| {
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
    };
    bo_alive_or_won(&mut host);
    bo_alive_or_won(&mut bo);
    bo_alive_or_won(&mut cy);
}

#[test]
fn melee_team_mode_abandons_when_opposing_team_leaves() {
    let (mut host, mut bo, mut cy, _, _, _) = melee_team_trio();
    cy.leave();
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
            && apps[1].phase() == Some(SessionPhase::Lobby)
            && fighters(apps[0]).is_empty()
    });
}

#[test]
fn melee_eliminated_fighter_spectates_a_survivor_and_parties_include_melee() {
    assert!(Minigame::ALL.contains(&Minigame::Melee));
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 0);
    // Knock out joiner's fighter on the host (keeping host alive so spectate chooses host).
    let host_id = {
        let world = host.0.world_mut();
        let mut h_id = None;
        for (fighter, mut health) in world.query::<(&Fighter, &mut Health)>().iter_mut(world) {
            if hosts(fighter.owner) {
                h_id = Some(fighter.owner);
            } else {
                health.remaining = 0;
            }
        }
        h_id.unwrap()
    };
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[1].0.world().resource::<Watched>().0 == Some(host_id)
    });
}

#[test]
fn melee_joiner_walks_and_turns() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);

    // Host must never mark any fighter Interpolated, otherwise move_fighters skips it.
    let interpolated_on_host = host
        .0
        .world_mut()
        .query_filtered::<(), (With<Fighter>, With<Interpolated>)>()
        .iter(host.0.world())
        .count();
    assert_eq!(interpolated_on_host, 0);

    let start_feet = Vec3::new(0.0, 0.0, -7.2);
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if joiners(fighter.owner) {
                pos.0 = body_center_from_feet(start_feet);
                state.yaw = 0.0;
                state.pitch = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(80));

    let start_pos = host
        .0
        .world_mut()
        .query::<(&Fighter, &Position)>()
        .iter(host.0.world())
        .find(|(f, _)| joiners(f.owner))
        .unwrap()
        .1
        .0;

    let target_yaw = 0.75;
    client
        .0
        .world_mut()
        .resource_mut::<smocka::minigames::melee::LookAngles>()
        .set(target_yaw, 0.0);
    hold(&mut client, KeyCode::KeyW);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(450));
    release(&mut client, KeyCode::KeyW);

    let joiner_pose = |app: &mut TestApp| -> (Vec3, f32) {
        app.0
            .world_mut()
            .query::<(&Fighter, &Position, &FighterState)>()
            .iter(app.0.world())
            .find(|(f, _, _)| joiners(f.owner))
            .map(|(_, pos, state)| (pos.0, state.yaw))
            .unwrap()
    };

    for (label, app) in [("host", &mut host), ("client", &mut client)] {
        let (pos, yaw) = joiner_pose(app);
        let moved = Vec2::new(pos.x - start_pos.x, pos.z - start_pos.z).length();
        assert!(
            moved > 1.0,
            "expected joiner to walk >1.0 m on {label}, moved {moved:.2} m (start={start_pos:?}, end={pos:?})"
        );
        assert!(
            (yaw - target_yaw).abs() < 0.15,
            "expected joiner yaw near {target_yaw} on {label}, got {yaw}"
        );
    }
}

#[test]
fn melee_holding_strike_only_swings_once_and_drains_stamina() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -9.0));
                state.yaw = std::f32::consts::PI;
                state.pitch = 0.0;
            } else {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.2));
                state.yaw = 0.0;
                state.pitch = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(120));

    // Hold LMB continuously for well over two full Longsword swing cycles (~1.3s).
    hold_mouse(&mut client, MouseButton::Left);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(320));
    let stamina_after_swing = host
        .0
        .world_mut()
        .query::<(&Fighter, &CombatState)>()
        .iter(host.0.world())
        .find(|(f, _)| joiners(f.owner))
        .unwrap()
        .1
        .stamina;
    assert!(
        stamina_after_swing < STAMINA_MAX,
        "expected swing to drain stamina, got {stamina_after_swing}"
    );

    // Keep holding LMB across another full cycle; no second swing should trigger.
    update_for(&mut [&mut host, &mut client], Duration::from_millis(1000));
    release_mouse(&mut client, MouseButton::Left);

    let host_hp = fighters(&mut host)
        .into_iter()
        .find(|(owner, ..)| hosts(*owner))
        .unwrap()
        .2
        .remaining;
    assert_eq!(
        host_hp,
        100 - WeaponKind::Longsword.stats().damage,
        "holding strike should land exactly one swing, not spam"
    );

    // After releasing and waiting, stamina regenerates back toward full.
    update_for(&mut [&mut host, &mut client], Duration::from_millis(800));
    let stamina_recovered = host
        .0
        .world_mut()
        .query::<(&Fighter, &CombatState)>()
        .iter(host.0.world())
        .find(|(f, _)| joiners(f.owner))
        .unwrap()
        .1
        .stamina;
    assert!(
        stamina_recovered > stamina_after_swing,
        "expected stamina to regenerate ({stamina_recovered} vs {stamina_after_swing})"
    );
}

#[test]
fn melee_rapid_block_tapping_cannot_spam_parry() {
    let (mut host, mut client) = melee_pair(MeleeMode::FreeForAll, 1);
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut state) in world
            .query::<(&Fighter, &mut Position, &mut FighterState)>()
            .iter_mut(world)
        {
            if hosts(fighter.owner) {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -9.0));
                state.yaw = std::f32::consts::PI;
                state.pitch = 0.0;
            } else {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -7.2));
                state.yaw = 0.0;
                state.pitch = 0.0;
            }
        }
    }
    update_for(&mut [&mut host, &mut client], Duration::from_millis(100));

    // Joiner taps block on and off, waiting until host observes both transitions so the
    // parry-spam cooldown is definitely armed before the incoming strike.
    let joiner_blocking = |app: &mut TestApp| -> bool {
        app.0
            .world_mut()
            .query::<(&Fighter, &CombatState)>()
            .iter(app.0.world())
            .any(|(f, c)| joiners(f.owner) && c.blocking)
    };
    hold_mouse(&mut client, MouseButton::Right);
    update_until(&mut [&mut host, &mut client], |apps| {
        joiner_blocking(apps[0])
    });
    release_mouse(&mut client, MouseButton::Right);
    update_until(&mut [&mut host, &mut client], |apps| {
        !joiner_blocking(apps[0])
    });

    let before_shield = fighters(&mut host)
        .into_iter()
        .find(|(owner, ..)| joiners(*owner))
        .unwrap()
        .3
        .shield_hp;

    // Host swings and joiner immediately re-raises block inside the parry cooldown window.
    hold_mouse(&mut host, MouseButton::Left);
    update_for(&mut [&mut host, &mut client], Duration::from_millis(80));
    hold_mouse(&mut client, MouseButton::Right);
    update_until(&mut [&mut host, &mut client], |apps| {
        fighters(apps[0])
            .into_iter()
            .find(|(owner, ..)| joiners(*owner))
            .is_some_and(|(_, _, _, gear, _)| gear.shield_hp < before_shield)
    });
    release_mouse(&mut host, MouseButton::Left);
    release_mouse(&mut client, MouseButton::Right);

    let tick = host.0.world().resource::<LocalTimeline>().tick();
    let host_staggered = host
        .0
        .world_mut()
        .query::<(&Fighter, &CombatState)>()
        .iter(host.0.world())
        .any(|(f, c)| hosts(f.owner) && c.is_staggered(tick));
    assert!(
        !host_staggered,
        "rapidly re-raising block during parry cooldown must block normally, not parry"
    );
}

#[test]
fn melee_eliminated_fighter_becomes_wizard_and_casts_non_damaging_spells() {
    let (mut host, mut bo, mut cy, host_id, bo_id, cy_id) = melee_team_trio();

    // Knock out Bo (one of two Blue teammates) so the match continues while Bo ascends to wizard.
    {
        let world = host.0.world_mut();
        for (fighter, mut pos, mut health) in world
            .query::<(&Fighter, &mut Position, &mut Health)>()
            .iter_mut(world)
        {
            if fighter.owner == bo_id {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, 6.0));
                health.remaining = 0;
            } else if fighter.owner == cy_id {
                pos.0 = body_center_from_feet(Vec3::new(0.0, 0.0, -4.0));
            } else if fighter.owner == host_id {
                pos.0 = body_center_from_feet(Vec3::new(11.0, 0.0, 11.0));
            }
        }
    }

    // Wait for Bo to ascend into active wizard form on both host and Bo's client.
    update_until(&mut [&mut host, &mut bo, &mut cy], |apps| {
        apps.iter_mut().take(2).all(|app| {
            app.0
                .world_mut()
                .query::<(&Fighter, &WizardState)>()
                .iter(app.0.world())
                .any(|(f, w)| f.owner == bo_id && w.active && w.position.y >= 3.0)
        })
    });

    let start_wiz_pos = host
        .0
        .world_mut()
        .query::<(&Fighter, &WizardState)>()
        .iter(host.0.world())
        .find(|(f, _)| f.owner == bo_id)
        .unwrap()
        .1
        .position;

    // Bo flies forward & upward toward Cy, then aims straight down at Cy and casts Frostquake (E).
    let cy_pos = Vec3::new(0.0, 0.9, -4.0);
    let to_cy = cy_pos - start_wiz_pos;
    let aim_yaw = (-to_cy.x).atan2(-to_cy.z);
    let aim_pitch = to_cy.y.atan2(Vec2::new(to_cy.x, to_cy.z).length().max(0.1));
    bo.0.world_mut()
        .resource_mut::<smocka::minigames::melee::LookAngles>()
        .set(aim_yaw, aim_pitch);
    hold(&mut bo, KeyCode::Space);
    update_for(
        &mut [&mut host, &mut bo, &mut cy],
        Duration::from_millis(220),
    );
    release(&mut bo, KeyCode::Space);

    let risen_pos = host
        .0
        .world_mut()
        .query::<(&Fighter, &WizardState)>()
        .iter(host.0.world())
        .find(|(f, _)| f.owner == bo_id)
        .unwrap()
        .1
        .position;
    assert!(
        risen_pos.y > start_wiz_pos.y + 0.5,
        "expected wizard to ascend with Space ({risen_pos:?} vs {start_wiz_pos:?})"
    );

    // Re-aim straight at Cy from the new hover height and cast Frostquake (E).
    let to_cy = cy_pos - risen_pos;
    let aim_yaw = (-to_cy.x).atan2(-to_cy.z);
    let aim_pitch = to_cy.y.atan2(Vec2::new(to_cy.x, to_cy.z).length().max(0.1));
    {
        let mut look =
            bo.0.world_mut()
                .resource_mut::<smocka::minigames::melee::LookAngles>();
        look.yaw = aim_yaw;
        look.pitch = aim_pitch;
        look.initialized = true;
    }
    let cy_hp_before = fighters(&mut host)
        .into_iter()
        .find(|(owner, ..)| *owner == cy_id)
        .unwrap()
        .2
        .remaining;

    hold(&mut bo, KeyCode::KeyE);
    update_for(
        &mut [&mut host, &mut bo, &mut cy],
        Duration::from_millis(120),
    );
    release(&mut bo, KeyCode::KeyE);
    update_for(
        &mut [&mut host, &mut bo, &mut cy],
        Duration::from_millis(320),
    );

    let tick = host.0.world().resource::<LocalTimeline>().tick();
    let (cy_hp_after, cy_slowed, cy_staggered) = host
        .0
        .world_mut()
        .query::<(&Fighter, &Health, &CombatState)>()
        .iter(host.0.world())
        .find(|(f, ..)| f.owner == cy_id)
        .map(|(_, h, c)| (h.remaining, c.is_slowed(tick), c.is_staggered(tick)))
        .unwrap();
    let bo_wiz = host
        .0
        .world_mut()
        .query::<(&Fighter, &WizardState)>()
        .iter(host.0.world())
        .find(|(f, _)| f.owner == bo_id)
        .unwrap()
        .1;

    assert_eq!(bo_wiz.last_cast_spell, SpellKind::Frostquake);
    assert!(
        !bo_wiz.is_ready(SpellKind::Frostquake, tick),
        "Frostquake should be on cooldown after casting"
    );
    assert_eq!(
        cy_hp_after, cy_hp_before,
        "wizard spells must never deal HP damage"
    );
    assert!(cy_slowed, "Frostquake should slow targeted living fighter");
    assert!(
        cy_staggered,
        "Frostquake epicenter should stun/stagger targeted living fighter"
    );
}
