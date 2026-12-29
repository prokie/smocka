//! How bots fight a Shootout: find someone, keep moving sideways while shooting at them, roll out
//! of the way of paint balls, and walk out from under paint bombs. Once they're out, they fire a
//! paint mortar at whoever is nearest to where it aims.

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use crate::ShootoutInput;
use crate::arena::ArenaId;
use crate::config::{
    ARENA_HALF_HEIGHT, ARENA_HALF_WIDTH, BOMB_FLIGHT, BOMB_REACH, GUNNER_RADIUS, PAINT_BALL_RADIUS,
    PAINT_BALL_SPEED,
};
use crate::gunner::{Gunner, GunnerState, Health};
use crate::mortar::{Mortar, MortarAim, PaintBomb};
use crate::pickups::Pickup;
use crate::roll::Roll;
use crate::shots::{PaintBall, PaintBallPosition, can_hit, wall_hit};
use crate::zone::SafeZone;
use smocka_shared::bots::map::WalkMap;
use smocka_shared::bots::play;
use smocka_shared::bots::senses::Speeds;
use smocka_shared::controls::AnalogAxis;
use smocka_shared::minigames::Minigame;

/// The size of the squares a bot's map of the arena has, in world units.
const SQUARE: f32 = 12.0;
/// How far a bot likes to be from whoever it's shooting at, in world units.
const DISTANCE: std::ops::Range<f32> = 90.0..220.0;
/// How far off a bot aims at most, in radians.
const AIM_ERROR: f32 = 0.11;
/// How long a bot keeps to one plan, in seconds.
const PLAN: std::ops::Range<f32> = 0.35..0.9;
/// A bot sees a paint ball coming this long before it hits, in seconds.
const FORESIGHT: f32 = 0.3;
/// How many of the paint balls it sees coming a bot reacts to.
const REACTS: f64 = 0.55;
/// A bot goes out of its way for a pickup this close, in world units.
const PICKUP_RANGE: f32 = 200.0;
/// How far inside the safe zone's edge a bot stays, in world units.
const ZONE_MARGIN: f32 = 16.0;
/// How far from where a paint bomb lands a bot wants to be, in world units.
const BOMB_CLEARANCE: f32 = BOMB_REACH + 8.0;

/// How far off a bot's paint bombs land at most, in world units.
const BOMB_ERROR: f32 = 45.0;
/// How long a bot waits before it fires a loaded mortar, in seconds.
const HOLDS_FOR: std::ops::Range<f32> = 0.2..2.0;
/// A bot fires with its mark this close to where it wants it, in world units.
const FIRE_WITHIN: f32 = 6.0;
/// Someone who moves further than this in a tick didn't walk there, in world units.
const TELEPORT: f32 = 60.0;

pub fn plugin(app: &mut App) {
    play(app, Minigame::Shootout, (shoot_it_out, fire_mortar));
}

/// What a bot remembers between ticks.
#[derive(Default)]
struct Mind {
    map: Option<(ArenaId, WalkMap)>,
    speeds: Speeds,
    /// How long until it makes a new plan, in seconds.
    plan_left: f32,
    /// Which way it goes round whoever it's shooting at: 1 or -1.
    side: f32,
    /// How far off it aims, in radians.
    aim_error: f32,
    /// Whether it reacts to paint balls and bombs coming at it while this plan lasts.
    alert: bool,
    /// Where it's walking to when nobody is in sight.
    way: Option<Vec2>,
}

type Me<'w> = (
    &'w Gunner,
    &'w GunnerState,
    &'w Roll,
    &'w mut ActionState<ShootoutInput>,
);

type Other<'w> = (Entity, &'w Gunner, &'w GunnerState, &'w Health);

#[allow(clippy::too_many_arguments)]
fn shoot_it_out(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    arena: Option<Single<&ArenaId>>,
    zone: Option<Single<&SafeZone>>,
    pickups: Query<&Pickup>,
    balls: Query<(&PaintBall, &PaintBallPosition)>,
    bombs: Query<&PaintBomb>,
    me: Single<Me, With<InputMarker<ShootoutInput>>>,
    others: Query<Other, Without<InputMarker<ShootoutInput>>>,
    mut mind: Local<Mind>,
) {
    let Some(arena) = arena.map(|arena| **arena) else {
        return;
    };
    let dt = time.delta_secs();
    let (gunner, state, roll, mut input) = me.into_inner();
    let me = state.position;
    let cover = arena.layout().cover;
    if mind.map.as_ref().is_none_or(|(id, _)| *id != arena) {
        mind.map = Some((arena, map_of(cover)));
    }
    mind.plan_left -= dt;
    let new_plan = mind.plan_left <= 0.0;
    if new_plan {
        let mut rng = rand::rng();
        mind.plan_left = rng.random_range(PLAN);
        mind.side = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
        mind.aim_error = rng.random_range(-AIM_ERROR..=AIM_ERROR);
        mind.alert = rng.random_bool(REACTS);
    }

    // Whoever is nearest, those in sight first.
    let mut target: Option<(bool, f32, Vec2, Vec2)> = None;
    for (entity, other, state, health) in &others {
        let at = state.position;
        let velocity = mind
            .speeds
            .see(entity, at.extend(0.0), TELEPORT, dt)
            .truncate();
        let friend = gunner.team.is_some() && gunner.team == other.team;
        if friend || health.remaining == 0 {
            continue;
        }
        let hidden = wall_hit(me, at, cover).is_some();
        let distance = me.distance(at);
        if target.is_none_or(|(h, d, ..)| (hidden, distance) < (h, d)) {
            target = Some((hidden, distance, at, velocity));
        }
    }

    let map = |mind: &Mind, to: Vec2| {
        let (_, map) = mind.map.as_ref()?;
        map.way(me, to)
    };
    let mut wanted = ShootoutInput::default();
    let mut walk = Vec2::ZERO;
    match target {
        Some((false, distance, at, velocity)) => {
            mind.way = None;
            let lead = at + velocity * (distance / PAINT_BALL_SPEED);
            wanted.aim = Some((lead - me).to_angle() + mind.aim_error);
            wanted.fire = true;
            let towards = (at - me).normalize_or_zero();
            let closer = if distance > DISTANCE.end {
                1.0
            } else if distance < DISTANCE.start {
                -1.0
            } else {
                0.0
            };
            walk = towards.perp() * mind.side + towards * closer;
            // Turn round rather than walk into a wall.
            if blocked(me + walk.normalize_or_zero() * 2.5 * GUNNER_RADIUS, cover) {
                mind.side = -mind.side;
            }
        }
        Some((true, _, at, _)) => {
            if new_plan || mind.way.is_none_or(|way| me.distance(way) < SQUARE) {
                let pickup = pickups
                    .iter()
                    .map(|pickup| pickup.position)
                    .filter(|pickup| pickup.distance(me) < PICKUP_RANGE)
                    .min_by_key(|pickup| FloatOrd(pickup.distance(me)));
                mind.way = map(&mind, pickup.unwrap_or(at));
            }
            walk = mind.way.map_or(Vec2::ZERO, |way| way - me);
            wanted.aim = Some(walk.to_angle());
        }
        None => {}
    }

    let safe = zone.is_none_or(|zone| {
        let inner = Vec2::new(zone.half_width, zone.half_height) - ZONE_MARGIN;
        !zone.active || me.abs().cmple(inner.max(Vec2::ZERO)).all()
    });
    if !safe {
        walk = map(&mind, Vec2::ZERO).map_or(-me, |way| way - me);
    }

    let tick = timeline.tick();
    let under = bombs
        .iter()
        .filter(|bomb| bomb.threatens(gunner) && tick < bomb.lands_at)
        .find(|bomb| bomb.target.distance(me) < BOMB_CLEARANCE);
    if let Some(bomb) = under.filter(|_| mind.alert) {
        walk = way_out(me, bomb.target, cover);
    }

    // The first paint ball about to hit it.
    let incoming = balls
        .iter()
        .filter(|(ball, _)| can_hit(ball, gunner))
        .find_map(|(ball, position)| dodge(me, position.0, ball.velocity));
    if let Some(aside) = incoming.filter(|_| mind.alert) {
        walk = aside;
        wanted.roll = roll.ready(tick);
    }

    let walk = walk.normalize_or_zero();
    wanted.walk_x = AnalogAxis::from_f32(walk.x);
    wanted.walk_y = AnalogAxis::from_f32(walk.y);
    input.0 = wanted;
}

/// Which way to walk to get out from under a paint bomb landing on `target`: straight away from
/// there, or as nearly as there's room for.
fn way_out(me: Vec2, target: Vec2, cover: &[Rect]) -> Vec2 {
    let away = (me - target).normalize_or(Vec2::X);
    [0.0, 0.8, -0.8, 1.6, -1.6]
        .into_iter()
        .map(|turn: f32| Vec2::from_angle(turn).rotate(away))
        .find(|direction| {
            [1.5, 3.0]
                .iter()
                .all(|steps| !blocked(me + direction * *steps * GUNNER_RADIUS, cover))
        })
        .unwrap_or(away)
}

type MyMortar<'w> = (
    &'w Mortar,
    &'w MortarAim,
    &'w mut ActionState<ShootoutInput>,
);

/// The next paint bomb of a bot that's out.
#[derive(Default)]
struct NextBomb {
    speeds: Speeds,
    /// How far off it lands.
    error: Vec2,
    /// How much longer the bot holds on to it once it's loaded, in seconds.
    holds_for: f32,
}

/// Once a bot is out: fire at whoever is nearest to its mark.
fn fire_mortar(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    me: Single<MyMortar, With<InputMarker<ShootoutInput>>>,
    gunners: Query<Other>,
    mut next: Local<NextBomb>,
) {
    let (mortar, aim, mut input) = me.into_inner();
    let dt = time.delta_secs();
    let mut rng = rand::rng();
    let loaded = aim.is_loaded(timeline.tick());
    if loaded {
        next.holds_for -= dt;
    } else {
        next.holds_for = rng.random_range(HOLDS_FOR);
    }
    let mut target: Option<Vec2> = None;
    for (entity, gunner, state, health) in &gunners {
        let at = state.position;
        let velocity = next.speeds.see(entity, at.extend(0.0), TELEPORT, dt);
        if health.remaining == 0 || (mortar.team.is_some() && mortar.team == gunner.team) {
            continue;
        }
        // They turn around before long.
        let there = at + velocity.truncate() * BOMB_FLIGHT.as_secs_f32() * 0.5;
        if target.is_none_or(|other| aim.mark.distance(there) < aim.mark.distance(other)) {
            target = Some(there);
        }
    }
    let Some(target) = target else {
        input.0 = ShootoutInput::default();
        return;
    };
    let off = target + next.error - aim.mark;
    let fires = loaded && next.holds_for <= 0.0 && off.length() < FIRE_WITHIN;
    // It slows down as it gets there.
    let steer = (off / (4.0 * FIRE_WITHIN)).clamp_length_max(1.0);
    input.0 = ShootoutInput {
        fire: fires,
        ..ShootoutInput::moving(steer)
    };
    if fires {
        let way = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU));
        next.error = way * rng.random_range(0.0..BOMB_ERROR);
    }
}

fn map_of(cover: &[Rect]) -> WalkMap {
    let area =
        Rect::from_center_half_size(Vec2::ZERO, Vec2::new(ARENA_HALF_WIDTH, ARENA_HALF_HEIGHT));
    WalkMap::new(area, SQUARE, |at| blocked(at, cover))
}

/// Whether a gunner can't stand at `position`.
fn blocked(position: Vec2, cover: &[Rect]) -> bool {
    position.x.abs() > ARENA_HALF_WIDTH - GUNNER_RADIUS
        || position.y.abs() > ARENA_HALF_HEIGHT - GUNNER_RADIUS
        || cover
            .iter()
            .any(|block| block.inflate(GUNNER_RADIUS).contains(position))
}

/// Which way to step for a paint ball at `ball` going at `velocity` to miss a gunner at `me`.
/// `None` if it misses anyway, or won't be there within [`FORESIGHT`].
fn dodge(me: Vec2, ball: Vec2, velocity: Vec2) -> Option<Vec2> {
    let to_me = me - ball;
    let direction = velocity.normalize_or_zero();
    let ahead = to_me.dot(direction);
    if ahead <= 0.0 || ahead > velocity.length() * FORESIGHT {
        return None;
    }
    let beside = to_me - direction * ahead;
    let clearance = GUNNER_RADIUS + PAINT_BALL_RADIUS;
    (beside.length() < clearance).then(|| beside.normalize_or(direction.perp()))
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{blocked, dodge, map_of, way_out};
    use crate::arena::ArenaId;
    use crate::config::{
        ARENA_HALF_HEIGHT, ARENA_HALF_WIDTH, COVER, GUNNER_RADIUS, PAINT_BALL_SPEED, SPAWNS,
    };

    #[test]
    fn a_bot_finds_its_way_between_any_two_starting_spots_in_every_arena() {
        for arena in ArenaId::ALL {
            let cover = arena.layout().cover;
            let map = map_of(cover);
            for from in SPAWNS {
                for to in SPAWNS {
                    let mut at = from;
                    let mut legs = 0;
                    while at != to {
                        at = map
                            .way(at, to)
                            .unwrap_or_else(|| panic!("{arena:?}: {from} to {to}"));
                        assert!(
                            at == to || !blocked(at, cover),
                            "{arena:?}: in cover at {at}"
                        );
                        legs += 1;
                        assert!(legs < 50, "{arena:?}: going in circles from {from} to {to}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_bot_steps_aside_for_a_ball_that_would_hit_it() {
        let speed = Vec2::X * PAINT_BALL_SPEED;
        let aside = dodge(Vec2::new(100.0, 4.0), Vec2::ZERO, speed).unwrap();
        assert!(aside.y > 0.9, "{aside}");
        assert_eq!(dodge(Vec2::new(100.0, 40.0), Vec2::ZERO, speed), None);
        assert_eq!(dodge(Vec2::new(-10.0, 0.0), Vec2::ZERO, speed), None);
    }

    #[test]
    fn a_bot_walks_out_from_under_a_bomb_and_not_into_a_wall() {
        let away = way_out(
            Vec2::new(105.0, 0.0),
            Vec2::new(100.0, 0.0),
            COVER.as_slice(),
        );
        assert!(away.distance(Vec2::X) < 1e-5, "{away}");
        let corner = Vec2::new(ARENA_HALF_WIDTH, ARENA_HALF_HEIGHT) - GUNNER_RADIUS - 1.0;
        let out = way_out(corner, corner - Vec2::X * 5.0, COVER.as_slice());
        assert!(out.y < -0.5, "along the wall: {out}");
    }
}
