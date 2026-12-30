//! How bots fight in Medieval Melee: walk up to the nearest rival, trade blows for as long as
//! their breath lasts, guard against some of the rival's, and step back to get their breath back.

use std::ops::Range;
use std::sync::OnceLock;

use avian3d::prelude::Position;
use bevy::math::FloatOrd;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;
use rand::seq::IndexedRandom;

use crate::arena::{ArenaId, ArenaLayout, PickupOffer, RampDirection};
use crate::body::{CombatState, Fighter, FighterState, Gear, Health, SwingPhase, eye_position};
use crate::config::{
    ARENA_HALF_X, ARENA_HALF_Z, PICKUP_CLOSE_RANGE, PLAYER_CAPSULE_LENGTH, PLAYER_HEIGHT,
    PLAYER_RADIUS,
};
use crate::loadout::{Loadout, PickMeleeLoadout};
use crate::melee_input::MeleeInput;
use crate::pickups::WeaponRack;
use crate::wizard::{SpellKind, WizardState, wizard_aim_at};
use crate::zone::FireRing;
use smocka_shared::bots::look::Look;
use smocka_shared::bots::terrain::{Solid, Terrain, Walker};
use smocka_shared::bots::{crowd_avoidance, play};
use smocka_shared::minigames::Minigame;
use smocka_shared::session::SessionPhase;

/// How fast a bot turns at most, in radians a second.
const TURN_SPEED: f32 = 7.0;
/// Share of a swing's windup after which a bot commits its aim so early sidesteps actually dodge.
const WINDUP_COMMIT_POINT: f32 = 0.45;
/// Share of [`TURN_SPEED`] kept during early windup before committing.
const EARLY_WINDUP_TURN_SHARE: f32 = 0.35;
/// Share of [`TURN_SPEED`] kept during swing recovery.
const RECOVERY_TURN_SHARE: f32 = 0.40;
/// How long a bot waits between two of its blows, on top of what the weapon takes, in seconds.
const HESITATION: Range<f32> = 0.05..0.7;
/// How often a bot tries to guard against a blow it sees coming.
const GUARDS: f64 = 0.55;
/// How long it takes to raise the guard after a rival starts a swing, in seconds: about as long as
/// a swing takes to land, so now and then it's a parry.
const REACTION: Range<f32> = 0.08..0.24;
/// How long a guard stays up, in seconds.
const GUARD_TIME: f32 = 0.5;
/// A bot out of breath steps back until it has this share of it again.
const RESTED: f32 = 0.7;
/// How close to the fire a bot dares go, in metres.
const HEAT: f32 = 1.5;
/// How far it goes for better gear, and how far off every rival has to be meanwhile, in metres.
const WORTH_FETCHING: f32 = 9.0;
const UNDISTURBED: f32 = 7.0;
/// Preferred horizontal spacing from other fighters (besides the active duel target) so multiple
/// bots fan out around a rival instead of dogpiling one spot (metres).
const CROWD_SPACING: f32 = 2.4;
/// Blend weight for [`crowd_avoidance`] steering.
const CROWD_AVOID_WEIGHT: f32 = 0.85;

pub fn plugin(app: &mut App) {
    play(app, Minigame::Melee, fight);
    app.add_systems(
        OnEnter(SessionPhase::Setup(Minigame::Melee)),
        pick_a_loadout,
    );
}

fn pick_a_loadout(mut commands: Commands) {
    if let Some(&loadout) = Loadout::ALL.choose(&mut rand::rng()) {
        commands.queue(PickMeleeLoadout(loadout));
    }
}

/// What a bot has in mind.
#[derive(Default)]
struct Mind {
    walker: Walker,
    look: Look,
    /// The [`FighterState::life`] `look` is for: a respawn turns the head.
    life: Option<u16>,
    rival: Option<Entity>,
    /// Each rival's last swing it saw, to notice new ones.
    swings: HashMap<Entity, Option<Tick>>,
    /// Raise the guard in this long, and lower it again after this long, in seconds.
    guard: Option<Range<f32>>,
    /// How long until it strikes again, in seconds.
    hesitates: f32,
    /// Delay before a dead bot casts its next wizard spell, in seconds.
    wizard_wait: f32,
    /// Whether it's stepping back to get its breath back.
    winded: bool,
    /// Which way it circles its rival (1 is right), and for how much longer, in seconds.
    circles: (f32, f32),
}

type Rivals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Fighter,
        &'static Position,
        &'static CombatState,
        &'static Health,
    ),
    Without<InputMarker<MeleeInput>>,
>;

type Me<'w> = (
    &'w Fighter,
    &'w Position,
    &'w FighterState,
    &'w CombatState,
    &'w Gear,
    &'w Health,
    &'w WizardState,
    &'w mut ActionState<MeleeInput>,
);

#[allow(clippy::too_many_arguments)]
fn fight(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    arena: Option<Single<&ArenaId>>,
    ring: Option<Single<&FireRing>>,
    me: Single<Me, With<InputMarker<MeleeInput>>>,
    rivals: Rivals,
    racks: Query<&WeaponRack>,
    mut mind: Local<Mind>,
) {
    let Some(arena) = arena else {
        return;
    };
    let (fighter, position, state, combat, gear, health, wizard, mut input) = me.into_inner();
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    let Mind {
        walker,
        look,
        life,
        rival,
        swings,
        guard,
        hesitates,
        wizard_wait,
        winded,
        circles,
    } = &mut *mind;
    let terrain = terrain(**arena);
    // A new round starts a new body, which may count its lives from the same number again.
    if life.replace(state.life) != Some(state.life) || !health.is_alive() {
        if health.is_alive() {
            *look = Look {
                yaw: state.yaw,
                pitch: state.pitch,
            };
        }
        *walker = Walker::default();
        *guard = None;
        *winded = false;
    }
    let before = input.0;
    let still = |look: Look| MeleeInput {
        yaw: look.yaw,
        pitch: look.pitch,
        ..default()
    };
    input.0 = still(*look);
    if !health.is_alive() {
        if !wizard.active {
            return;
        }
        // Eliminated bot hovers above the arena and casts chaotic spells at living fighters!
        let target_pos = rivals
            .iter()
            .filter(|(_, _, _, _, h)| h.is_alive())
            .min_by_key(|(_, _, at, ..)| FloatOrd(at.distance(wizard.position)))
            .map(|(_, _, at, ..)| at.0);
        let Some(target_pos) = target_pos else {
            return;
        };
        let horiz = (target_pos - wizard.position).xz().length();
        let (yaw, pitch) = wizard_aim_at(wizard.position, target_pos);
        look.turn_towards(Look { yaw, pitch }, TURN_SPEED * 0.7, dt);
        *wizard_wait -= dt;
        let mut strike = false;
        let mut block = false;
        let mut interact = false;
        if *wizard_wait <= 0.0 && !before.strike && !before.block && !before.interact {
            let mut rng = rand::rng();
            let ready: Vec<SpellKind> = SpellKind::ALL
                .into_iter()
                .filter(|&s| wizard.is_ready(s, tick))
                .collect();
            if let Some(&spell) = ready.choose(&mut rng) {
                match spell {
                    SpellKind::Meteor => strike = true,
                    SpellKind::Vortex => block = true,
                    SpellKind::Frostquake => interact = true,
                }
                *wizard_wait = rng.random_range(1.6..3.4);
            }
        }
        input.0 = MeleeInput {
            move_x: smocka_shared::controls::AnalogAxis::from_f32(circles.0 * 0.45),
            move_z: smocka_shared::controls::AnalogAxis::from_f32(if horiz > 11.0 {
                0.5
            } else {
                0.0
            }),
            yaw: look.yaw,
            pitch: crate::body::clamp_wizard_pitch(look.pitch),
            jump: wizard.position.y < 6.0,
            strike,
            block,
            interact,
        };
        return;
    }

    let feet = position.0 - Vec3::Y * PLAYER_HEIGHT / 2.0;
    let stats = gear.weapon.stats();
    let nearest = rivals
        .iter()
        .filter(|(_, other, .., health)| {
            let friend = fighter.team.is_some() && fighter.team == other.team;
            health.is_alive() && !friend
        })
        .min_by_key(|(entity, _, at, ..)| {
            let effort = if *rival == Some(*entity) { 0.7 } else { 1.0 };
            FloatOrd(at.distance(position.0) * effort)
        })
        .map(|(entity, _, at, combat, _)| (entity, at.0, *combat));
    *rival = nearest.map(|(entity, ..)| entity);

    // Look out for blows that would reach it.
    for (entity, other, at, combat, _) in &rivals {
        let last = swings.insert(entity, combat.swing_start);
        let new = last.is_some_and(|last| last != combat.swing_start);
        let reaches = combat.swing_weapon.stats().reach + 2.0 * PLAYER_RADIUS + 0.6;
        let friend = fighter.team.is_some() && fighter.team == other.team;
        if new
            && !friend
            && combat.swing_start.is_some()
            && at.distance(position.0) < reaches
            && guard.is_none()
            && rand::rng().random_bool(GUARDS)
        {
            let raise = rand::rng().random_range(REACTION);
            *guard = Some(raise..raise + GUARD_TIME);
        }
    }
    let mut block = false;
    if let Some(when) = guard {
        when.start -= dt;
        when.end -= dt;
        block = when.start <= 0.0;
        if when.end <= 0.0 {
            *guard = None;
        }
    }
    *hesitates -= dt;
    circles.1 -= dt;
    if circles.1 <= 0.0 {
        let mut rng = rand::rng();
        let side = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
        *circles = (side, rng.random_range(0.5..1.6));
    }
    if !combat.has_stamina_for(stats.stamina_cost) {
        *winded = true;
    } else if combat.stamina_fraction() > RESTED {
        *winded = false;
    }

    // As far from the middle as it goes: into the outer walls while there's no fire.
    let safe = ring
        .filter(|ring| ring.active)
        .map_or(f32::INFINITY, |ring| (ring.radius - HEAT).max(1.0));
    let burning = position.xz().length() > safe;
    let gap = nearest.map_or(f32::INFINITY, |(_, at, _)| at.distance(position.0));
    let rack = racks
        .iter()
        .filter(|rack| rack.item.is_some_and(|item| is_better(item, *gear)))
        .filter(|rack| rack.position.distance(feet) < WORTH_FETCHING)
        .filter(|rack| rack.position.xz().length() < safe)
        .min_by_key(|rack| FloatOrd(rack.position.distance(feet)))
        .filter(|_| gap > UNDISTURBED);

    let (mut way, mut jump) = (Vec2::ZERO, false);
    let mut goal = *look;
    let (mut strike, mut interact) = (false, false);
    if burning {
        (way, jump) = walker.walk(terrain, feet, state.grounded, Vec3::ZERO, dt);
        goal = Look::along(way);
    } else if let Some(rack) = rack {
        (way, jump) = walker.walk(terrain, feet, state.grounded, rack.position, dt);
        goal = Look::along(way);
        // A press counts as it starts, so let go of it in between.
        interact = rack.position.distance(feet) < PICKUP_CLOSE_RANGE && !before.interact;
    } else if let Some((_, there, _)) = nearest {
        let eye = eye_position(position.0);
        let chest = there + Vec3::Y * PLAYER_CAPSULE_LENGTH * 0.5;
        let towards = (there - position.0).xz().normalize_or(Vec2::NEG_Y);
        let reach = stats.reach + PLAYER_RADIUS;
        let level = terrain.is_walkable(feet, there - Vec3::Y * PLAYER_HEIGHT / 2.0);
        if gap > 2.0 * reach || !level {
            let target = there - Vec3::Y * PLAYER_HEIGHT / 2.0;
            (way, jump) = walker.walk(terrain, feet, state.grounded, target, dt);
            goal = if way == Vec2::ZERO || level {
                Look::at(eye, chest)
            } else {
                Look::along(way)
            };
        } else {
            goal = Look::at(eye, chest);
            // Close in to strike, and stay just out of reach while catching its breath.
            let nearer = if *winded || combat.is_staggered(tick) {
                if gap < 1.8 * reach { -1.0 } else { 0.0 }
            } else if gap > 0.8 * reach {
                1.0
            } else if gap < 0.45 * reach {
                -0.5
            } else {
                0.0
            };
            way = (towards * nearer + towards.perp() * circles.0 * 0.5).normalize_or_zero();
        }
        let aimed =
            look.angle_to(Look::at(eye, chest)) < 0.6 * stats.cone_half_angle_deg.to_radians();
        let ready = combat.can_swing(tick, dt) && !*winded && *hesitates <= 0.0 && !block;
        if ready && aimed && eye.distance(chest) < 0.95 * reach && terrain.is_visible(eye, chest) {
            strike = !before.strike;
            *hesitates = stats.total_secs() + rand::rng().random_range(HESITATION);
        }
    }
    // Fan out from other fighters so multiple bots chasing the same target flank instead of
    // crowding one spot.
    let target_entity = nearest.map(|(entity, ..)| entity);
    let avoidance = crowd_avoidance(
        position.0.xz(),
        rivals
            .iter()
            .filter(|(entity, _, _, _, health)| health.is_alive() && Some(*entity) != target_entity)
            .map(|(_, _, at, ..)| at.0.xz()),
        CROWD_SPACING,
    );
    if avoidance != Vec2::ZERO {
        let spread = (way + avoidance * CROWD_AVOID_WEIGHT).normalize_or_zero();
        let spread_next = feet + Vec3::new(spread.x, 0.0, spread.y);
        if !state.grounded || terrain.is_walkable(feet, spread_next) {
            way = spread;
        }
    }
    // Never step into the fire, or off somewhere there's no ground.
    let next = feet + Vec3::new(way.x, 0.0, way.y);
    if !burning && next.xz().length() > safe {
        way = -position.xz().normalize_or_zero();
    }
    let turn_speed = swing_turn_speed(combat.swing_phase(tick, dt));
    look.turn_towards(goal, turn_speed, dt);
    let (move_x, move_z) = look.steer(way);
    input.0 = MeleeInput {
        move_x,
        move_z,
        jump,
        strike,
        block,
        interact,
        ..still(*look)
    };
}

/// Maximum turn rate for a bot during `phase`: slows during early windup, locks once the swing
/// commits through the active strike so sidestepping dodges cleanly, and eases back in recovery.
fn swing_turn_speed(phase: Option<SwingPhase>) -> f32 {
    match phase {
        None => TURN_SPEED,
        Some(SwingPhase::Windup(t)) if t < WINDUP_COMMIT_POINT => {
            TURN_SPEED * EARLY_WINDUP_TURN_SHARE
        }
        Some(SwingPhase::Windup(_) | SwingPhase::Active(_)) => 0.0,
        Some(SwingPhase::Recovery(_)) => TURN_SPEED * RECOVERY_TURN_SHARE,
    }
}

/// Whether `offer` beats what a bot has: a shield if it has none and a hand free, or a weapon
/// that hits much harder.
fn is_better(offer: PickupOffer, gear: Gear) -> bool {
    match offer {
        PickupOffer::Shield(_) => gear.shield.is_none() && !gear.weapon.is_two_handed(),
        PickupOffer::Weapon(weapon) => weapon.stats().damage > gear.weapon.stats().damage + 10,
    }
}

/// The map of `arena`. Worked out once, for every bot in this process: it takes several ticks.
fn terrain(arena: ArenaId) -> &'static Terrain {
    static MAPS: [OnceLock<Terrain>; ArenaId::ALL.len()] =
        [const { OnceLock::new() }; ArenaId::ALL.len()];
    MAPS[arena as usize].get_or_init(|| map(arena.layout()))
}

fn map(layout: &ArenaLayout) -> Terrain {
    let blocks = layout
        .blocks()
        .map(|block| Solid::block(block.min, block.max));
    let ramps = layout.ramps.iter().map(|ramp| {
        let climbs = match ramp.rise {
            RampDirection::PosX => Vec2::X,
            RampDirection::NegX => Vec2::NEG_X,
            RampDirection::PosZ => Vec2::Y,
            RampDirection::NegZ => Vec2::NEG_Y,
        };
        Solid::ramp(ramp.min, ramp.max, climbs)
    });
    Terrain::new(
        Vec2::new(ARENA_HALF_X, ARENA_HALF_Z),
        blocks.chain(ramps).collect(),
    )
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{TURN_SPEED, map, swing_turn_speed};
    use crate::arena::{ArenaLayout, CASTLE_YARD, COLOSSEUM};
    use crate::body::SwingPhase;

    fn hops(layout: &ArenaLayout, from: Vec3, to: Vec3) -> Option<usize> {
        let terrain = map(layout);
        let mut feet = from;
        (0..60).find(|_| {
            if feet.distance(to) < 0.5 {
                return true;
            }
            if let Some(step) = terrain.way(feet, to) {
                feet = step.to;
            }
            false
        })
    }

    #[test]
    fn theres_a_way_from_every_start_to_every_rack_and_every_other_start() {
        for layout in [&CASTLE_YARD, &COLOSSEUM] {
            let start = layout.spawns[0];
            for &(rack, _) in layout.pickup_spots {
                assert!(
                    hops(layout, start, rack).is_some(),
                    "{} {rack}",
                    layout.name
                );
                assert!(
                    hops(layout, rack, start).is_some(),
                    "{} {rack}",
                    layout.name
                );
            }
            for &spawn in layout.spawns {
                assert!(
                    hops(layout, start, spawn).is_some(),
                    "{} {spawn}",
                    layout.name
                );
            }
        }
    }

    #[test]
    fn bot_turning_locks_during_committed_windup_and_active_swing() {
        assert_eq!(swing_turn_speed(None), TURN_SPEED);
        let early = swing_turn_speed(Some(SwingPhase::Windup(0.2)));
        assert!(early > 0.0 && early < TURN_SPEED);
        assert_eq!(swing_turn_speed(Some(SwingPhase::Windup(0.5))), 0.0);
        assert_eq!(swing_turn_speed(Some(SwingPhase::Active(0.3))), 0.0);
        let recovery = swing_turn_speed(Some(SwingPhase::Recovery(0.5)));
        assert!(recovery > 0.0 && recovery < TURN_SPEED);
    }
}
