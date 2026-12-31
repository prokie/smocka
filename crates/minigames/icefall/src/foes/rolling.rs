//! How Rumblers roll, and what's left of whoever falls: a Rumbler's burst, and embers.

use bevy::prelude::*;
use lightyear::prelude::*;

use super::{Act, FoeKind, FoeState, FoeStats, Heroes, Mind, hurt_hero, is_solid_for, turned};
use crate::body::body_center;
use crate::combat::{Blow, FoeRow, points_share, strike_foe};
use crate::config::SPLASH_FOES;
use crate::embers::{Ember, drops, landing};
use crate::fortress::{GATE, HEARTFIRE, HEARTFIRE_RADIUS};
use crate::happenings::{Happening, Herald};
use crate::round::{Siege, Watch};

/// How fast they get, and how much faster every second.
const TOP_SPEED: f32 = 9.5;
const GAIN: f32 = 5.0;
/// They walk onto the lake before they curl up, this far.
const CURLS_FROM: f32 = -23.0;
/// How far a burst reaches, and what it does to other frostborn.
pub const RUMBLE_RADIUS: f32 = 3.4;
const RUMBLE_DAMAGE: f32 = 70.0;

/// Host only: someone who's gone since the last tick.
#[derive(Debug, Clone, Copy)]
pub struct Fallen {
    pub kind: FoeKind,
    pub champion: bool,
    pub at: Vec3,
    pub by: Option<PeerId>,
    /// A Rumbler that got where it wanted, rather than one that was struck down.
    pub arrived: bool,
}

/// Whether a Rumbler rolls yet.
pub(super) fn has_curled_up(state: &FoeState, mind: &Mind) -> bool {
    mind.rolls > 0.0 || state.position.z > CURLS_FROM
}

/// Moves a Rumbler on by `dt`, `haste` times as fast as usual. Returns whether it bursts.
pub(super) fn roll(
    next: &mut FoeState,
    mind: &mut Mind,
    stats: &FoeStats,
    haste: f32,
    standing: &[(Entity, Vec3)],
    gate: bool,
    dt: f32,
) -> bool {
    next.act = Act::Roll;
    mind.rolls = (mind.rolls + GAIN * dt).min(TOP_SPEED);
    let goal = mind.route[mind.leg];
    if goal.xz().distance(next.position.xz()) < 0.9 && mind.leg + 1 < mind.route.len() {
        mind.leg += 1;
    }
    next.yaw = turned(next.yaw, (goal - next.position).xz(), 5.0 * dt);
    let ahead = Quat::from_rotation_y(next.yaw) * Vec3::NEG_Z;
    let to = next.position + ahead * mind.rolls * haste * dt;
    let into_someone = standing.iter().any(|(_, feet)| {
        feet.xz().distance(to.xz()) < stats.radius + 0.7 && (feet.y - to.y).abs() < 1.5
    });
    let into_fire = to.distance(HEARTFIRE) < HEARTFIRE_RADIUS + stats.radius + 0.4;
    if into_someone || into_fire || is_solid_for(to, ahead * stats.radius, gate) {
        return true;
    }
    next.position = to;
    false
}

/// A Rumbler that got to the keep hurts whoever and whatever is around it, one that was struck down
/// its own side. Whoever carried an ember drops it.
pub(super) fn settle_fallen(
    timeline: Res<LocalTimeline>,
    mut siege: Single<&mut Siege>,
    mut heroes: Heroes,
    mut foes: Query<FoeRow>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let rng = &mut rand::rng();
    for fallen in std::mem::take(&mut watch.fallen) {
        let Fallen { kind, at, by, .. } = fallen;
        let feet: Vec<Vec3> = heroes
            .iter()
            .filter(|(_, _, _, vitals, ..)| vitals.is_up())
            .map(|(_, _, position, ..)| position.0 - body_center(Vec3::ZERO))
            .collect();
        for ember in drops(kind, fallen.champion, rng) {
            let to = landing(at, &feet, rng);
            commands.spawn(Ember::new(ember, at + Vec3::Y * 0.8, to, tick).bundle());
        }
        if kind != FoeKind::Rumbler {
            continue;
        }
        herald.tell(Happening::Rumbled { at });
        let stats = kind.stats();
        let middle = at + Vec3::Y * stats.radius;
        if fallen.arrived {
            for (_, hero, position, mut vitals, mut ledger, mut body) in &mut heroes {
                let gap = position.0 - middle;
                if gap.length() < RUMBLE_RADIUS {
                    let push = gap.with_y(0.0).normalize_or_zero() * 8.0;
                    hurt_hero(
                        hero,
                        position.0,
                        &mut vitals,
                        &mut ledger,
                        &mut body,
                        stats.damage,
                        push,
                        tick,
                        &mut herald,
                    );
                }
            }
            let siege_damage = stats.damage * stats.siege;
            if middle.distance(middle.clamp(GATE.min, GATE.max)) < stats.radius + 1.2 {
                siege.hurt_gate(siege_damage, &mut herald);
            } else if at.distance(HEARTFIRE) < HEARTFIRE_RADIUS + stats.radius + 1.0 {
                siege.hurt_heart(siege_damage, &mut herald);
            }
            continue;
        }
        let reach = |foe: &super::Foe, state: &FoeState| {
            let gap = state.position - at;
            (gap.length() < RUMBLE_RADIUS + foe.stats().radius).then_some(gap)
        };
        let caught = foes
            .iter()
            .filter(|(_, foe, state, ..)| reach(foe, state).is_some())
            .count();
        for mut row in &mut foes {
            if let Some(gap) = reach(row.1, row.2) {
                let blow = Blow {
                    by,
                    damage: RUMBLE_DAMAGE,
                    push: gap.with_y(0.0).normalize_or_zero() * 9.0,
                    stun: 0.6,
                    worth: points_share(caught, SPLASH_FOES, feet.len()),
                };
                strike_foe(&mut row, blow, &mut watch, &mut herald, &mut commands);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::gate_route;
    use super::*;

    const DT: f32 = 1.0 / 128.0;

    /// Rolls one from the lake until it bursts, and returns where that was.
    fn rolled(standing: &[(Entity, Vec3)], gate: bool) -> Vec3 {
        let stats = FoeKind::Rumbler.stats();
        let mut state = FoeState {
            position: Vec3::new(12.0, 0.0, -22.0),
            yaw: std::f32::consts::PI,
            ..default()
        };
        let mut mind = Mind {
            route: gate_route(0.6),
            ..default()
        };
        for _ in 0..128 * 20 {
            if roll(&mut state, &mut mind, &stats, 1.0, standing, gate, DT) {
                return state.position;
            }
            let floor = crate::fortress::ground(state.position.xz(), state.position.y);
            state.position.y = floor;
        }
        panic!("it never got anywhere: {state:?}");
    }

    #[test]
    fn it_bursts_on_the_gate_or_rolls_on_to_the_heartfire() {
        let at = rolled(&[], true);
        assert!(at.z < GATE.min.z && at.z > -3.0, "{at}");
        assert!(at.x.abs() < GATE.max.x, "{at}");
        assert!(rolled(&[], false).distance(HEARTFIRE) < 3.5);
    }

    #[test]
    fn it_bursts_on_a_hero_in_the_way() {
        let hero = (Entity::from_raw_u32(3).unwrap(), Vec3::new(1.3, 0.0, 7.0));
        assert!(rolled(&[hero], false).distance(hero.1) < 2.0);
    }
}
