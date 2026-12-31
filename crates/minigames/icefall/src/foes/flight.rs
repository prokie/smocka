//! How Rimewings fly: around a hero until they've had a good look, down at where that hero stands,
//! and low over the ground for a moment before they're up again.

use bevy::prelude::*;
use rand::RngExt;
use rand::seq::IndexedRandom;

use super::{Act, FoeState, FoeStats, Mark, Mind, turned};
use crate::fortress::{HALF_X, HALF_Z, HEARTFIRE, HORDE_Z, WALL_TOP, is_clear};

/// How far out, and how far above a hero's feet, they circle.
const CIRCLE: f32 = 5.5;
const ALTITUDE: f32 = 4.4;
/// How far over the wall they stay when they cross it.
const OVER_WALL: f32 = WALL_TOP + 2.8;
const DIVE_SPEED: f32 = 15.0;
/// From how far away they dive.
const DIVE_RANGE: f32 = 10.0;
/// How long one stays within reach of a sword after a dive, in seconds.
const LOW_SECS: f32 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) enum Flight {
    #[default]
    Circling,
    /// Down at where its prey was, and whether it has hit someone on the way.
    Diving { to: Vec3, hit: bool },
    /// Flapping about near the ground, for so many seconds more.
    Low(f32),
}

/// Where on the circle around `focus` one wants to be.
fn around(focus: Vec3, turn: f32) -> Vec3 {
    let at = focus.xz() + Vec2::from_angle(turn) * CIRCLE;
    Vec3::new(
        at.x.clamp(4.0 - HALF_X, HALF_X - 4.0),
        focus.y + ALTITUDE,
        at.y.clamp(HORDE_Z, HALF_Z - 4.0),
    )
}

/// Moves a Rimewing on by `dt`. `standing` are the heroes on their feet, and where those are.
/// Returns whom it hits.
#[allow(clippy::too_many_arguments)]
pub(super) fn fly(
    next: &mut FoeState,
    mind: &mut Mind,
    stats: &FoeStats,
    speed: f32,
    standing: &[(Entity, Vec3)],
    gate: bool,
    dt: f32,
    rng: &mut impl RngExt,
) -> Option<Entity> {
    match mind.flight {
        Flight::Circling => {
            next.act = Act::Walk;
            let known = |prey: Entity| standing.iter().find(|(entity, _)| *entity == prey);
            let prey = mind.prey.and_then(known).or_else(|| standing.choose(rng));
            let focus = prey.map_or(HEARTFIRE, |(_, feet)| *feet);
            mind.prey = prey.map(|(entity, _)| *entity);
            let gap = focus - next.position;
            if let (Some((elapsed, mark)), Some(_)) = (mind.strike, prey) {
                // It rears up and screeches first.
                next.act = Act::Strike;
                next.yaw = turned(next.yaw, gap.xz(), 8.0 * dt);
                next.position.y += 0.9 * dt;
                mind.strike = Some((elapsed + dt, mark));
                if elapsed + dt >= stats.windup_secs {
                    mind.strike = None;
                    mind.flight = Flight::Diving {
                        to: focus + Vec3::Y * 0.45,
                        hit: false,
                    };
                }
                return None;
            }
            mind.strike = None;
            mind.turn += dt * speed / CIRCLE;
            let mut goal = around(focus, mind.turn);
            if next.position.z.abs() < 6.0 {
                goal.y = goal.y.max(OVER_WALL);
            }
            let way = (goal - next.position).clamp_length_max(1.0);
            next.position += way * speed * dt;
            next.yaw = turned(next.yaw, way.xz(), 4.0 * dt);
            if mind.rests <= 0.0
                && let Some((entity, feet)) = prey
            {
                let ready = gap.xz().length() < DIVE_RANGE
                    && -gap.y > 2.5
                    && is_clear(next.position, *feet + Vec3::Y * 0.9, gate);
                if ready {
                    mind.strike = Some((0.0, Mark::Hero(*entity)));
                    next.strikes = next.strikes.wrapping_add(1);
                } else {
                    mind.rests = 0.25;
                }
            }
            None
        }
        Flight::Diving { to, hit } => {
            next.act = Act::Strike;
            let way = to - next.position;
            let step = DIVE_SPEED * dt;
            next.yaw = turned(next.yaw, way.xz(), 10.0 * dt);
            if way.length() <= step {
                next.position = to;
                mind.flight = Flight::Low(LOW_SECS);
            } else {
                next.position += way.normalize() * step;
            }
            let body = next.position + Vec3::Y * stats.height * 0.5;
            let struck = standing
                .iter()
                .find(|(_, feet)| (*feet + Vec3::Y * 0.9).distance(body) < stats.reach)
                .filter(|_| !hit)?;
            if let Flight::Diving { hit, .. } = &mut mind.flight {
                *hit = true;
            }
            Some(struck.0)
        }
        Flight::Low(left) => {
            next.act = Act::Walk;
            next.position.y += 0.3 * dt;
            mind.flight = Flight::Low(left - dt);
            if left <= dt {
                mind.flight = Flight::Circling;
                mind.rests = stats.strike_secs * rng.random_range(0.6..1.2);
                // Someone else's turn, perhaps.
                mind.prey = None;
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foes::FoeKind;

    const DT: f32 = 1.0 / 128.0;

    /// Flies one at a hero who stands at `feet` for `secs`, and returns how low it went and how
    /// often it hit.
    fn hunt(feet: Vec3, secs: f32) -> (f32, usize) {
        let stats = FoeKind::Rimewing.stats();
        let mut state = FoeState {
            position: Vec3::new(4.0, 11.0, -29.0),
            ..default()
        };
        let mut mind = Mind::default();
        let hero = Entity::from_raw_u32(7).unwrap();
        let (mut lowest, mut hits) = (f32::INFINITY, 0);
        for _ in 0..(secs / DT) as u32 {
            mind.rests -= DT;
            let hit = fly(
                &mut state,
                &mut mind,
                &stats,
                stats.speed,
                &[(hero, feet)],
                true,
                DT,
                &mut rand::rng(),
            );
            assert!(state.position.is_finite());
            lowest = lowest.min(state.position.y);
            if let Some(hit) = hit {
                assert_eq!(hit, hero);
                hits += 1;
            }
        }
        (lowest, hits)
    }

    #[test]
    fn it_gets_at_heroes_on_the_wall_and_behind_it() {
        for feet in [
            Vec3::new(3.0, WALL_TOP, -0.7),
            Vec3::new(0.0, 0.0, 9.0),
            Vec3::new(-2.0, 3.0, 23.0),
        ] {
            let (lowest, hits) = hunt(feet, 25.0);
            assert!((2..12).contains(&hits), "{hits} hits at {feet}");
            // Low enough for a sword.
            assert!(lowest < feet.y + 1.0, "{lowest} at {feet}");
        }
    }

    #[test]
    fn whoever_steps_aside_gets_away() {
        let stats = FoeKind::Rimewing.stats();
        let mut state = FoeState {
            position: Vec3::new(4.0, 5.0, 9.0),
            ..default()
        };
        let mut mind = Mind {
            flight: Flight::Diving {
                to: Vec3::new(0.0, 0.45, 9.0),
                hit: false,
            },
            ..default()
        };
        let hero = Entity::from_raw_u32(7).unwrap();
        let aside = Vec3::new(-1.0, 0.0, 11.5);
        while matches!(mind.flight, Flight::Diving { .. }) {
            let hit = fly(
                &mut state,
                &mut mind,
                &stats,
                stats.speed,
                &[(hero, aside)],
                true,
                DT,
                &mut rand::rng(),
            );
            assert_eq!(hit, None);
        }
    }
}
