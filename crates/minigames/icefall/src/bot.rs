//! How bots defend Icefall Keep. The shooters man the wall and the fighters the courtyard, until a
//! friend, the gate or the Great Bell needs them.

use std::sync::OnceLock;

use avian3d::prelude::Position;
use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;
use rand::seq::IndexedRandom;

use crate::body::{Deeds, Hero, HeroState, Vitals, aim_origin, body_center};
use crate::combat::{Help, help_at};
use crate::config::REVIVE_RANGE;
use crate::foes::{Foe, FoeKind, FoeState};
use crate::fortress::{BELL, BLOCKS, HALF_X, HALF_Z, HEARTFIRE, RAMPS, WALL_TOP, is_clear};
use crate::heroes::{Attack, HeroKind, PickHero};
use crate::keep_input::KeepInput;
use crate::round::Siege;
use smocka_shared::bots::look::Look;
use smocka_shared::bots::play;
use smocka_shared::bots::terrain::{Terrain, Walker};
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::kinematic_3d::arena_to_bot_terrain;
use smocka_shared::session::SessionPhase;

const TURN_SPEED: f32 = 7.5;
/// How far from its post a fighter goes after a foe, in metres.
const LEASH: f32 = 15.0;
/// The gate is worth mending below this share of its health.
const SHABBY: f32 = 0.75;

pub fn plugin(app: &mut App) {
    play(app, Minigame::IcefallKeep, defend);
    app.add_systems(
        OnEnter(SessionPhase::Setup(Minigame::IcefallKeep)),
        pick_a_hero,
    );
}

fn pick_a_hero(mut commands: Commands) {
    if let Some(&hero) = HeroKind::ALL.choose(&mut rand::rng()) {
        commands.queue(PickHero(hero));
    }
}

#[derive(Default)]
struct Mind {
    walker: Walker,
    look: Look,
    life: Option<u16>,
    /// Where it stands when there's nothing else to do, and for how much longer, in seconds.
    post: Option<(Vec3, f32)>,
    /// How far off its aim is, in metres, and for how much longer.
    wobble: (Vec3, f32),
}

type Me<'w> = (
    &'w Hero,
    &'w Position,
    &'w HeroState,
    &'w Deeds,
    &'w Vitals,
    &'w mut ActionState<KeepInput>,
);

fn post(kind: HeroKind) -> Vec3 {
    let mut rng = rand::rng();
    match kind.stats().attack {
        Attack::Shot { .. } => Vec3::new(rng.random_range(-9.0..9.0), WALL_TOP, -0.7),
        Attack::Swing { .. } => {
            Vec3::new(rng.random_range(-4.0..4.0), 0.0, rng.random_range(4.0..8.0))
        }
    }
}

fn defend(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    siege: Option<Single<&Siege>>,
    me: Single<Me, With<InputMarker<KeepInput>>>,
    friends: Query<(&Hero, &Position, &Vitals), Without<InputMarker<KeepInput>>>,
    foes: Query<(&Foe, &FoeState)>,
    mut mind: Local<Mind>,
) {
    let Some(siege) = siege else {
        return;
    };
    let (hero, position, state, deeds, vitals, mut input) = me.into_inner();
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    let Mind {
        walker,
        look,
        life,
        post: stand,
        wobble,
    } = &mut *mind;
    if life.replace(state.life) != Some(state.life) {
        *look = Look {
            yaw: state.yaw,
            pitch: state.pitch,
        };
        *walker = Walker::default();
        *stand = None;
    }
    let before = input.0;
    input.0 = KeepInput {
        yaw: look.yaw,
        pitch: look.pitch,
        ..default()
    };
    if !vitals.is_up() {
        return;
    }
    let stats = hero.kind.stats();
    let feet = position.0 - body_center(Vec3::ZERO);
    let eye = aim_origin(position.0, look.yaw);
    let gate = siege.gate_stands();
    let terrain = terrain();

    let (at, left) =
        stand.get_or_insert_with(|| (post(hero.kind), rand::rng().random_range(5.0..12.0)));
    *left -= dt;
    let at = *at;
    if *left <= 0.0 {
        *stand = None;
    }
    wobble.1 -= dt;
    if wobble.1 <= 0.0 {
        let mut rng = rand::rng();
        let mut off = || rng.random_range(-0.35..0.35);
        *wobble = (Vec3::new(off(), off(), off()), 0.5);
    }

    // Whoever is closest to the Heartfire is the most pressing.
    let middle =
        |foe: &Foe, state: &FoeState| state.position + Vec3::Y * foe.kind.stats().height * 0.55;
    let shoots = matches!(stats.attack, Attack::Shot { .. });
    let target = foes
        .iter()
        .filter(|(foe, state)| {
            let there = middle(foe, state);
            if shoots {
                there.distance(eye) < 34.0 && is_clear(eye, there, gate)
            } else {
                // Or over the wall already.
                let reachable =
                    !gate || state.position.z > 0.0 || state.position.y > WALL_TOP - 1.5;
                reachable && there.distance(position.0) < LEASH && state.position.z > -4.0
            }
        })
        .min_by_key(|(_, state)| {
            FloatOrd(state.position.distance(position.0) + 0.4 * state.position.distance(HEARTFIRE))
        });

    let downed = friends
        .iter()
        .filter(|(_, _, vitals)| !vitals.is_up())
        .map(|(friend, at, _)| (friend.owner, at.0));
    let hard_pressed = target.is_some_and(|(_, state)| state.position.distance(feet) < 4.0);
    let friend = downed
        .clone()
        .map(|(_, at)| at)
        .filter(|at| at.distance(position.0) < 20.0)
        .min_by_key(|at| FloatOrd(at.distance(position.0)));
    let on_lake = foes
        .iter()
        .filter(|(_, state)| state.position.z < -3.0)
        .count();
    let ringer = siege.bell >= 1.0
        && (on_lake >= 6 || foes.iter().any(|(foe, _)| foe.kind == FoeKind::Colossus))
        && !friends
            .iter()
            .any(|(_, at, vitals)| vitals.is_up() && at.distance(BELL) < position.distance(BELL));
    let mends = !shoots && siege.gate < siege.gate_max * SHABBY;

    let help = help_at(position.0, &siege, downed);
    let mut goal = at;
    let mut near = 0.6;
    let mut helps = false;
    if let Some(friend) = friend.filter(|_| !hard_pressed) {
        goal = friend - body_center(Vec3::ZERO);
        near = REVIVE_RANGE * 0.6;
        helps = matches!(help, Some(Help::Revive(_)));
    } else if ringer {
        goal = BELL - Vec3::Z * 1.6;
        helps = help == Some(Help::RingBell);
    } else if let Some((foe, state)) = target.filter(|_| !shoots) {
        goal = state.position;
        near = foe.kind.stats().radius + 1.3;
    } else if mends {
        goal = Vec3::new(at.x.clamp(-2.0, 2.0), 0.0, 2.0);
        helps = help == Some(Help::Mend);
    }

    let (mut way, jump) = if feet.distance(goal) > near {
        walker.walk(terrain, feet, state.grounded, goal, dt)
    } else {
        (Vec2::ZERO, false)
    };
    if helps {
        way = Vec2::ZERO;
    }
    let mut attack = false;
    let mut special = false;
    if let Some((foe, state)) = target.filter(|_| !helps) {
        let there = middle(foe, state) + wobble.0;
        let gap = there.distance(eye);
        let aim = match stats.attack {
            // Over it by as much as the arrow drops, and ahead of it by as far as it walks.
            Attack::Shot { speed, drop, .. } => {
                let secs = gap / speed;
                let walked =
                    Quat::from_rotation_y(state.yaw) * Vec3::NEG_Z * foe.kind.stats().speed;
                there + walked * secs * 0.8 + Vec3::Y * 0.5 * drop * secs * secs
            }
            Attack::Swing { .. } => there,
        };
        let wanted = Look::at(eye, aim);
        let off = look.angle_to(wanted);
        look.turn_towards(wanted, TURN_SPEED, dt);
        let reach = match stats.attack {
            Attack::Shot { .. } => f32::INFINITY,
            Attack::Swing { reach, .. } => reach + foe.kind.stats().radius - 0.2,
        };
        let flat = state.position.xz().distance(feet.xz());
        attack = flat < reach && off < if shoots { 0.05 } else { 0.7 };
        let crowd = foes
            .iter()
            .filter(|(_, other)| {
                let around = if hero.kind == HeroKind::Tempest {
                    state.position
                } else {
                    feet
                };
                other.position.distance(around) < 6.0
            })
            .count();
        let hurt = hero.kind == HeroKind::Warden && vitals.health < vitals.max * 0.55;
        let big = matches!(foe.kind, FoeKind::Brute | FoeKind::Colossus) && flat < 20.0;
        special = attack
            && !before.special
            && (crowd >= 3 || big || hurt)
            && deeds.can_use_special(hero.kind, tick, dt);
    } else {
        let ahead = if way == Vec2::ZERO {
            Look::at(eye, eye - Vec3::Z)
        } else {
            Look::along(way)
        };
        look.turn_towards(ahead, TURN_SPEED * 0.6, dt);
    }
    let (move_x, move_z) = look.steer(way);
    input.0 = KeepInput {
        move_x,
        move_z,
        yaw: look.yaw,
        pitch: look.pitch,
        jump,
        attack: attack && !special,
        special,
        help: helps,
    };
}

/// The map of the keep. Worked out once for every bot in this process.
fn terrain() -> &'static Terrain {
    static MAP: OnceLock<Terrain> = OnceLock::new();
    MAP.get_or_init(|| arena_to_bot_terrain(Vec2::new(HALF_X, HALF_Z), BLOCKS.into_iter(), &RAMPS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fortress::{SPAWNS, TERRACE_TOP};

    #[test]
    fn bots_find_their_way_from_every_spawn_to_wherever_they_are_needed() {
        let places = [
            Vec3::new(0.0, WALL_TOP, -0.7),
            Vec3::new(-9.0, WALL_TOP, -0.7),
            Vec3::new(0.0, 0.0, 2.0),
            BELL - Vec3::Z * 1.6,
            Vec3::new(3.0, TERRACE_TOP, 24.0),
        ];
        for spawn in SPAWNS {
            for place in places {
                assert!(terrain().way(spawn, place).is_some(), "{spawn} to {place}");
            }
        }
    }
}
