//! Car-to-car bumping in Sumo: capsule collision physics adapted from Racing with punchier
//! restitution so rams send rivals sliding toward the edge of the platform.

use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Rollback};

use super::car::{SumoCar, SumoCarState};
use super::config::{BUMP_RESTITUTION, CAR_LENGTH, CAR_WIDTH, MAX_REVERSE_SPEED, MAX_SPEED};
use super::{PHASE, SumoSystems};
use crate::config::network::TICK_RATE;

const _: () = assert!(CAR_LENGTH > CAR_WIDTH);
const _: () = assert!(2.0 * MAX_SPEED as f64 / TICK_RATE < CAR_WIDTH as f64);

const RADIUS: f32 = CAR_WIDTH / 2.0;
const HALF_SPINE: f32 = (CAR_LENGTH - CAR_WIDTH) / 2.0;

/// Where two Sumo cars overlap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// From the second car toward the first.
    pub normal: Dir2,
    /// Overlap depth in world units.
    pub depth: f32,
}

/// Resulting states and closing speed of a car-to-car bump.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bump {
    pub a: SumoCarState,
    pub b: SumoCarState,
    pub impact: f32,
}

/// Local only: triggered once when two Sumo cars first collide (suppressed during rollbacks).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SumoCarsBumped {
    pub impact: f32,
}

/// Runs deterministic car-to-car bumping on the host and every driver's machine.
pub struct SumoBumpPlugin;

impl Plugin for SumoBumpPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            bump_cars.in_set(SumoSystems::Bump).run_if(in_state(PHASE)),
        );
    }
}

/// Where Sumo cars `a` and `b` touch, if they do.
pub fn contact(a: SumoCarState, b: SumoCarState) -> Option<Contact> {
    let (on_a, on_b) = closest_points(spine(a), spine(b));
    let gap = on_a - on_b;
    let depth = 2.0 * RADIUS - gap.length();
    if depth <= 0.0 {
        return None;
    }
    let normal = Dir2::new(gap)
        .or_else(|_| Dir2::new(a.position - b.position))
        .unwrap_or_else(|_| Dir2::new_unchecked(Vec2::from_angle(a.heading).perp()));
    Some(Contact { normal, depth })
}

/// Cars `a` and `b` after bumping into each other, if they overlap. Equal weights push apart and
/// exchange momentum at [`BUMP_RESTITUTION`].
pub fn bump(a: SumoCarState, b: SumoCarState) -> Option<Bump> {
    let Contact { normal, depth } = contact(a, b)?;
    let push = normal * (depth / 2.0);
    let mut a = SumoCarState {
        position: a.position + push,
        ..a
    };
    let mut b = SumoCarState {
        position: b.position - push,
        ..b
    };
    let impact = (b.velocity() - a.velocity()).dot(*normal).max(0.0);
    if impact > 0.0 {
        let kick = normal * ((1.0 + BUMP_RESTITUTION) * impact / 2.0);
        a = kicked(a, kick);
        b = kicked(b, -kick);
    }
    Some(Bump { a, b, impact })
}

fn kicked(car: SumoCarState, change: Vec2) -> SumoCarState {
    let forward = Vec2::from_angle(car.heading);
    let top = MAX_SPEED.max(car.speed);
    let speed = (car.speed + change.dot(forward)).clamp(-MAX_REVERSE_SPEED, top);
    SumoCarState {
        speed,
        slide: car.slide + change - forward * (speed - car.speed),
        ..car
    }
}

fn spine(car: SumoCarState) -> (Vec2, Vec2) {
    let half = Vec2::from_angle(car.heading) * HALF_SPINE;
    (car.position - half, car.position + half)
}

fn closest_points((p1, q1): (Vec2, Vec2), (p2, q2): (Vec2, Vec2)) -> (Vec2, Vec2) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.length_squared();
    let e = d2.length_squared();
    let b = d1.dot(d2);
    let c = d1.dot(r);
    let f = d2.dot(r);
    let denominator = a * e - b * b;
    let s = if denominator > f32::EPSILON * a * e {
        ((b * f - c * e) / denominator).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let t = (b * s + f) / e;
    let (s, t) = if t < 0.0 {
        ((-c / a).clamp(0.0, 1.0), 0.0)
    } else if t > 1.0 {
        (((b - c) / a).clamp(0.0, 1.0), 1.0)
    } else {
        (s, t)
    };
    (p1 + d1 * s, p2 + d2 * t)
}

fn bump_cars(
    rollback: Option<Res<Rollback>>,
    mut cars: Query<(Entity, &SumoCar, &mut SumoCarState), Without<Interpolated>>,
    mut touching: Local<Vec<(Entity, Entity)>>,
    mut commands: Commands,
) {
    let mut order: Vec<(PeerId, Entity)> = cars
        .iter()
        .map(|(entity, car, _)| (car.owner, entity))
        .collect();
    order.sort_unstable();
    let replaying = rollback.is_some();
    let mut now_touching = Vec::new();
    for (i, &(_, first)) in order.iter().enumerate() {
        for &(_, second) in &order[i + 1..] {
            let Ok([(_, car_a, mut a), (_, car_b, mut b)]) = cars.get_many_mut([first, second])
            else {
                continue;
            };
            let Some(result) = bump(*a, *b) else {
                continue;
            };
            a.set_if_neq(result.a);
            b.set_if_neq(result.b);
            let pair = if first < second {
                (first, second)
            } else {
                (second, first)
            };
            now_touching.push(pair);
            if !replaying && !touching.contains(&pair) {
                debug!(
                    "Sumo bump: {} and {} (impact {:.0})",
                    car_a.name, car_b.name, result.impact
                );
                commands.trigger(SumoCarsBumped {
                    impact: result.impact,
                });
            }
        }
    }
    if !replaying {
        *touching = now_touching;
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use bevy::math::Vec2;

    use super::{SumoCarState, bump};

    #[test]
    fn ramming_a_parked_car_sideways_shoves_it_into_a_slide() {
        let rammer = SumoCarState {
            position: Vec2::new(-10.0, 0.0),
            heading: 0.0,
            speed: 200.0,
            slide: Vec2::ZERO,
        };
        let target = SumoCarState::parked(Vec2::ZERO, FRAC_PI_2);
        let result = bump(rammer, target).expect("cars overlap");
        assert!(result.impact > 190.0);
        assert!(result.b.slide.x > 150.0, "target should slide away hard");
        assert!(result.a.velocity().x < rammer.speed);
    }
}
