//! What flies about: arrows, sparks and slush. A [`Missile`] is replicated once, as it's fired, and
//! where it is follows from how long ago that was. Only the host decides what it hits.

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::body::{Hero, HeroState, Ledger, Vitals};
use super::combat::{Blow, FoeRow, points_share, strike_foe};
use super::config::{PLAYER_HEIGHT, PLAYER_RADIUS, SPLASH_FOES};
use super::foes::{Foe, FoeState, hurt_hero};
use super::fortress::{GATE, HEARTFIRE, HEARTFIRE_RADIUS, is_solid};
use super::happenings::{Happening, Herald};
use super::round::{Siege, Watch};
use super::{KeepSystems, PHASE};
use smocka_shared::network::is_host;

/// How long a missile flies at most, in seconds.
const LIFE_SECS: f32 = 3.5;
/// How hard slush falls.
const SLUSH_DROP: f32 = 12.0;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MissileKind {
    /// Kestrel's.
    Arrow,
    /// Tempest's.
    Spark,
    /// What spitters lob.
    Slush,
    /// What the Colossus throws.
    Boulder,
}

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Missile {
    pub kind: MissileKind,
    pub from: Vec3,
    pub velocity: Vec3,
    pub drop: f32,
    pub fired: Tick,
}

/// Host only: what it does when it hits.
#[derive(Component, Clone, Copy, Debug)]
pub struct Payload {
    owner: Option<PeerId>,
    damage: f32,
    splash: f32,
    push: f32,
}

impl Missile {
    /// One thrown in an arc that comes down at `to`.
    pub fn lobbed(kind: MissileKind, from: Vec3, to: Vec3, fired: Tick) -> Self {
        let secs = Self::lob_secs(from, to);
        let velocity = (to - from) / secs + Vec3::Y * 0.5 * SLUSH_DROP * secs;
        Self {
            kind,
            from,
            velocity,
            drop: SLUSH_DROP,
            fired,
        }
    }

    /// How long one thrown in an arc takes.
    fn lob_secs(from: Vec3, to: Vec3) -> f32 {
        (from.distance(to) / 15.0).max(0.45)
    }

    /// How long this one takes to where it was [`lobbed`](Self::lobbed).
    pub fn secs_to(&self, to: Vec3) -> f32 {
        Self::lob_secs(self.from, to)
    }

    /// Where it is `secs` after it was fired.
    pub fn at(&self, secs: f32) -> Vec3 {
        self.from + self.velocity * secs + Vec3::NEG_Y * 0.5 * self.drop * secs * secs
    }

    /// Which way it goes by then.
    pub fn heading(&self, secs: f32) -> Vec3 {
        self.velocity + Vec3::NEG_Y * self.drop * secs
    }

    /// All the host spawns. Without an `owner`, it's meant for the heroes.
    pub fn bundle(self, owner: Option<PeerId>, damage: f32, splash: f32, push: f32) -> impl Bundle {
        (
            self,
            Payload {
                owner,
                damage,
                splash,
                push,
            },
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        )
    }
}

pub struct MissilesPlugin;

impl Plugin for MissilesPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Missile>().replicate();
        app.add_systems(
            FixedUpdate,
            fly.in_set(KeepSystems::Missiles).run_if(is_host),
        );
    }
}

/// How far the point `at` is from the upright line from `foot` up to `foot + height`.
fn to_upright(at: Vec3, foot: Vec3, height: f32) -> f32 {
    let nearest = foot.with_y(at.y.clamp(foot.y, foot.y + height));
    at.distance(nearest)
}

type Targets<'w, 's> = Query<
    'w,
    's,
    (
        &'static Hero,
        &'static avian3d::prelude::Position,
        &'static mut Vitals,
        &'static mut Ledger,
        &'static mut HeroState,
    ),
    Without<Foe>,
>;

#[allow(clippy::too_many_arguments)]
fn fly(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    missiles: Query<(Entity, &Missile, &Payload)>,
    mut foes: Query<FoeRow>,
    mut heroes: Targets,
    mut siege: Single<&mut Siege>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    let party = heroes.iter().len();
    for (entity, missile, payload) in &missiles {
        let secs = (tick - missile.fired).max(0) as f32 * dt;
        let (from, to) = (missile.at((secs - dt).max(0.0)), missile.at(secs));
        let friendly = payload.owner.is_some();
        // A few steps along the way, so that nothing thin is skipped.
        let steps = (from.distance(to) / 0.2).ceil().max(1.0) as u32;
        let mut hit = None;
        'way: for i in 1..=steps {
            let at = from.lerp(to, i as f32 / steps as f32);
            if friendly {
                for (foe_entity, foe, state, ..) in &foes {
                    let stats = foe.stats();
                    if to_upright(at, state.position, stats.height) < stats.radius + 0.18 {
                        hit = Some((at, Some(foe_entity)));
                        break 'way;
                    }
                }
            } else {
                for (_, position, vitals, ..) in &heroes {
                    let foot = position.0 - Vec3::Y * PLAYER_HEIGHT / 2.0;
                    if vitals.is_up() && to_upright(at, foot, PLAYER_HEIGHT) < PLAYER_RADIUS + 0.25
                    {
                        hit = Some((at, None));
                        break 'way;
                    }
                }
            }
            if at.y < 0.0 || is_solid(at, siege.gate_stands()) {
                hit = Some((at, None));
                break;
            }
        }
        if secs > LIFE_SECS {
            hit = hit.or(Some((to, None)));
        }
        let Some((at, struck)) = hit else {
            continue;
        };
        commands.entity(entity).despawn();
        herald.tell(Happening::Burst {
            kind: missile.kind,
            at,
        });
        let heading = missile.heading(secs).with_y(0.0).normalize_or_zero();
        if let Some(owner) = payload.owner {
            // How far the edge of a foe is from where it hit, if it reaches that far.
            let reach = |entity: Entity, foe: &Foe, state: &FoeState| {
                let direct = struck == Some(entity);
                let stats = foe.stats();
                let gap = to_upright(at, state.position, stats.height) - stats.radius;
                (direct || (payload.splash > 0.0 && gap <= payload.splash)).then_some((direct, gap))
            };
            let caught = foes
                .iter()
                .filter(|(entity, foe, state, ..)| reach(*entity, foe, state).is_some())
                .count();
            for mut row in &mut foes {
                let Some((direct, gap)) = reach(row.0, row.1, row.2) else {
                    continue;
                };
                // Splashes hurt less further out.
                let share = if direct {
                    1.0
                } else {
                    1.0 - 0.6 * gap.max(0.0) / payload.splash
                };
                let blow = Blow {
                    by: Some(owner),
                    damage: payload.damage * share,
                    push: heading * payload.push,
                    stun: 0.0,
                    worth: points_share(caught, SPLASH_FOES, party),
                };
                strike_foe(&mut row, blow, &mut watch, &mut herald, &mut commands);
            }
            continue;
        }
        for (hero, position, mut vitals, mut ledger, mut body) in &mut heroes {
            if position.0.distance(at) < payload.splash + 0.5 {
                let push = heading * payload.push;
                hurt_hero(
                    hero,
                    position.0,
                    &mut vitals,
                    &mut ledger,
                    &mut body,
                    payload.damage,
                    push,
                    tick,
                    &mut herald,
                );
            }
        }
        if siege.gate_stands() && at.z > GATE.min.z - 0.8 && at.z < 0.0 && at.x.abs() < GATE.max.x {
            siege.hurt_gate(payload.damage, &mut herald);
        } else if at.distance(HEARTFIRE + Vec3::Y) < HEARTFIRE_RADIUS + 1.0 {
            siege.hurt_heart(payload.damage, &mut herald);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lobbed_missile_comes_down_where_it_was_meant_to() {
        let (from, to) = (Vec3::new(3.0, 1.0, -20.0), Vec3::new(8.0, 6.0, -1.0));
        let missile = Missile::lobbed(MissileKind::Slush, from, to, Tick(10));
        let secs = missile.secs_to(to);
        assert!(missile.at(secs).distance(to) < 1e-3);
        assert!(missile.at(0.0).distance(from) < 1e-6);
        assert!(missile.at(secs / 2.0).y > from.y.max(to.y));
    }
}
