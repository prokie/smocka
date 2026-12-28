//! How bots fight a Shootout: find someone, keep moving sideways while shooting at them, and roll
//! out of the way of paint balls.

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use super::brain::play;
use super::map::WalkMap;
use super::senses::Speeds;
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::shootout::ShootoutInput;
use crate::minigames::shootout::arena::ArenaId;
use crate::minigames::shootout::config::{
    ARENA_HALF_HEIGHT, ARENA_HALF_WIDTH, GUNNER_RADIUS, PAINT_BALL_RADIUS, PAINT_BALL_SPEED,
};
use crate::minigames::shootout::gunner::{Gunner, GunnerState, Health};
use crate::minigames::shootout::pickups::Pickup;
use crate::minigames::shootout::roll::Roll;
use crate::minigames::shootout::shots::{PaintBall, PaintBallPosition, can_hit, wall_hit};
use crate::minigames::shootout::zone::SafeZone;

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

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::Shootout, shoot_it_out);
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
    /// Whether it reacts to paint balls coming at it while this plan lasts.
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
        let velocity = mind.speeds.see(entity, at.extend(0.0), 60.0, dt).truncate();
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

    // The first paint ball about to hit it.
    let incoming = balls
        .iter()
        .filter(|(ball, _)| can_hit(ball, gunner))
        .find_map(|(ball, position)| dodge(me, position.0, ball.velocity));
    if let Some(aside) = incoming.filter(|_| mind.alert) {
        walk = aside;
        wanted.roll = roll.ready(timeline.tick());
    }

    let walk = walk.normalize_or_zero();
    wanted.walk_x = AnalogAxis::from_f32(walk.x);
    wanted.walk_y = AnalogAxis::from_f32(walk.y);
    input.0 = wanted;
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

    use super::{blocked, dodge, map_of};
    use crate::minigames::shootout::arena::ArenaId;
    use crate::minigames::shootout::config::{PAINT_BALL_SPEED, SPAWNS};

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
}
