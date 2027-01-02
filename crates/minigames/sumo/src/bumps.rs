//! Belly-to-belly circle collisions in Sumo: weighty elastic shoves where charging wrestlers carry
//! heavier mass and launch rivals sliding toward the *tawara* edge.

use bevy::prelude::*;
use lightyear::prelude::{LocalTimeline, PeerId, Rollback};

use super::config::{
    BUMP_RESTITUTION, CHARGE_MASS, CHARGE_SHOVE_BONUS, CHARGE_SPEED, WRESTLER_RADIUS,
};
use super::round::SumoDirector;
use super::wrestler::{SumoWrestler, SumoWrestlerState};
use super::{PHASE, SumoSystems};
use smocka_shared::config::network::TICK_RATE;
use smocka_shared::network::Simulated;
use smocka_shared::party::PartyStats;

// Two wrestlers charging head-on must never tunnel past each other in a single tick.
const _: () = assert!(2.0 * CHARGE_SPEED as f64 / TICK_RATE < 2.0 * WRESTLER_RADIUS as f64);

/// Where two sumo wrestlers overlap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// From the second wrestler toward the first.
    pub normal: Dir2,
    /// Overlap depth in world units.
    pub depth: f32,
    /// Midpoint of contact in world units.
    pub point: Vec2,
}

/// Resulting states and closing speed of a belly-to-belly clash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bump {
    pub a: SumoWrestlerState,
    pub b: SumoWrestlerState,
    pub impact: f32,
    pub point: Vec2,
}

/// Local only: triggered once when two wrestlers first clash (suppressed during rollbacks).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SumoWrestlersClashed {
    pub impact: f32,
    pub position: Vec2,
}

/// Runs deterministic circle-to-circle clashes on the host and every player's machine.
pub struct SumoBumpPlugin;

impl Plugin for SumoBumpPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            bump_wrestlers
                .in_set(SumoSystems::Bump)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Where wrestlers `a` and `b` touch, if they do.
pub fn contact(a: SumoWrestlerState, b: SumoWrestlerState) -> Option<Contact> {
    let gap = a.position - b.position;
    let dist = gap.length();
    let depth = 2.0 * WRESTLER_RADIUS - dist;
    if depth <= 0.0 {
        return None;
    }
    let normal = Dir2::new(gap).unwrap_or_else(|_| Dir2::new_unchecked(Vec2::from_angle(a.facing)));
    let point = (a.position + b.position) * 0.5;
    Some(Contact {
        normal,
        depth,
        point,
    })
}

/// Wrestlers `a` and `b` after clashing, if they overlap. Normal wrestlers share equal weight; a
/// wrestler mid-Sumo Charge carries heavier effective mass ([`CHARGE_MASS`]) and adds
/// [`CHARGE_SHOVE_BONUS`] impulse so charging hits shove rivals far harder with less recoil.
pub fn bump(a: SumoWrestlerState, b: SumoWrestlerState) -> Option<Bump> {
    let Contact {
        normal,
        depth,
        point,
    } = contact(a, b)?;
    let inv_mass_a = if a.is_charging() {
        1.0 / CHARGE_MASS
    } else {
        1.0
    };
    let inv_mass_b = if b.is_charging() {
        1.0 / CHARGE_MASS
    } else {
        1.0
    };
    let inv_mass_sum = inv_mass_a + inv_mass_b;

    let mut a = SumoWrestlerState {
        position: a.position + normal * (depth * inv_mass_a / inv_mass_sum),
        ..a
    };
    let mut b = SumoWrestlerState {
        position: b.position - normal * (depth * inv_mass_b / inv_mass_sum),
        ..b
    };

    let impact = (b.total_velocity() - a.total_velocity())
        .dot(*normal)
        .max(0.0);
    if impact > 0.0 {
        let bonus = if a.is_charging() || b.is_charging() {
            CHARGE_SHOVE_BONUS
        } else {
            1.0
        };
        let impulse = (1.0 + BUMP_RESTITUTION) * impact * bonus / inv_mass_sum;
        a.knockback += normal * (impulse * inv_mass_a);
        b.knockback -= normal * (impulse * inv_mass_b);
        // Trim forward self-velocity pushed opposite the impact so rebounds feel weighty.
        if a.velocity.dot(*normal) < 0.0 {
            a.velocity *= 0.65;
        }
        if b.velocity.dot(*normal) > 0.0 {
            b.velocity *= 0.65;
        }
    }

    Some(Bump {
        a,
        b,
        impact,
        point,
    })
}

fn bump_wrestlers(
    rollback: Option<Res<Rollback>>,
    timeline: Res<LocalTimeline>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut director: Option<ResMut<SumoDirector>>,
    mut wrestlers: Query<(Entity, &SumoWrestler, &mut SumoWrestlerState), Simulated>,
    mut touching: Local<Vec<(Entity, Entity)>>,
    mut commands: Commands,
) {
    let mut order: Vec<(PeerId, Entity)> = wrestlers
        .iter()
        .map(|(entity, wrestler, _)| (wrestler.owner, entity))
        .collect();
    order.sort_unstable();
    let replaying = rollback.is_some();
    let mut now_touching = Vec::new();
    for (i, &(_, first)) in order.iter().enumerate() {
        for &(_, second) in &order[i + 1..] {
            let Ok([(_, a_info, mut a), (_, b_info, mut b)]) =
                wrestlers.get_many_mut([first, second])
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
            if let Some(director) = director.as_deref_mut() {
                let tick = timeline.tick();
                director.record_shove(a_info.owner, b_info.owner, tick);
                director.record_shove(b_info.owner, a_info.owner, tick);
            }
            if !replaying && !touching.contains(&pair) {
                debug!(
                    "Sumo clash: {} and {} (impact {:.0})",
                    a_info.name, b_info.name, result.impact
                );
                commands.trigger(SumoWrestlersClashed {
                    impact: result.impact,
                    position: result.point,
                });
                if let Some(stats) = party_stats.as_deref_mut() {
                    stats.record_bump(a_info.owner, b_info.owner);
                }
            }
        }
    }
    if !replaying {
        *touching = now_touching;
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use bevy::math::Vec2;

    use super::{SumoWrestlerState, bump};

    #[test]
    fn clashing_into_a_standing_wrestler_shoves_them_hard() {
        let rusher = SumoWrestlerState {
            position: Vec2::new(-12.0, 0.0),
            facing: 0.0,
            velocity: Vec2::new(145.0, 0.0),
            knockback: Vec2::ZERO,
            charge_remaining: 0.0,
            charge_cooldown: 0.0,
        };
        let target = SumoWrestlerState::standing(Vec2::ZERO, PI);
        let result = bump(rusher, target).expect("wrestlers overlap");
        assert!(result.impact > 140.0);
        assert!(result.b.knockback.x > 120.0, "target should be shoved back");
        assert!(result.a.total_velocity().x < rusher.velocity.x);
    }

    #[test]
    fn a_charging_wrestler_shoves_harder_and_takes_less_recoil() {
        let normal = SumoWrestlerState {
            position: Vec2::new(-12.0, 0.0),
            facing: 0.0,
            velocity: Vec2::new(145.0, 0.0),
            knockback: Vec2::ZERO,
            charge_remaining: 0.0,
            charge_cooldown: 0.0,
        };
        let charging = SumoWrestlerState {
            charge_remaining: 0.2,
            ..normal
        };
        let target = SumoWrestlerState::standing(Vec2::ZERO, PI);

        let normal_hit = bump(normal, target).expect("overlap");
        let charge_hit = bump(charging, target).expect("overlap");
        assert!(
            charge_hit.b.knockback.x > normal_hit.b.knockback.x * 1.3,
            "charge hit ({:.1}) should shove harder than normal ({:.1})",
            charge_hit.b.knockback.x,
            normal_hit.b.knockback.x
        );
        assert!(
            charge_hit.a.total_velocity().x > normal_hit.a.total_velocity().x,
            "charging wrestler should keep more momentum"
        );
    }
}
