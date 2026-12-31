//! Embers: what the frostborn swallowed on their way here, and leave behind when they fall. An
//! ember flies home, to somewhere the heroes can reach, and whoever picks it up gets its warmth.

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use super::body::{Deeds, Hero, Vitals, body_center};
use super::config::{BLAZE_SECS, PLAYER_HEIGHT, WARMTH_HEALTH, WARMTH_HEARTFIRE, WARMTH_RANGE};
use super::foes::FoeKind;
use super::fortress::{HALF_X, SPAWNS, WALL_FRONT, ground, is_solid, is_walkable};
use super::happenings::{Happening, Herald};
use super::round::Siege;
use super::{KeepSystems, PHASE};
use smocka_shared::network::is_host;

/// How long one is in the air, and how long it lies there afterwards, in seconds.
pub const FLIGHT_SECS: f32 = 1.1;
pub const LASTS_SECS: f32 = 18.0;
/// How close to one a hero has to come.
const PICKUP_RANGE: f32 = 1.4;
/// How many a champion leaves behind.
const CHAMPION_EMBERS: usize = 2;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmberKind {
    /// Strike twice as hard for a while.
    Blaze,
    /// Heals everyone nearby, and feeds the Heartfire.
    Warmth,
    /// The second attack is ready again at once.
    SecondWind,
}

impl EmberKind {
    pub const ALL: [Self; 3] = [Self::Blaze, Self::Warmth, Self::SecondWind];
}

#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Ember {
    pub kind: EmberKind,
    pub from: Vec3,
    /// Where it comes down, on the ground.
    pub to: Vec3,
    pub born: Tick,
}

impl Ember {
    pub const fn new(kind: EmberKind, from: Vec3, to: Vec3, born: Tick) -> Self {
        Self {
            kind,
            from,
            to,
            born,
        }
    }

    /// Where it is `secs` after it was let go.
    pub fn at(&self, secs: f32) -> Vec3 {
        let t = (secs / FLIGHT_SECS).clamp(0.0, 1.0);
        let arc = 2.5 + 0.15 * self.from.distance(self.to);
        self.from.lerp(self.to, t) + Vec3::Y * arc * 4.0 * t * (1.0 - t)
    }

    /// All the host spawns.
    pub fn bundle(self) -> impl Bundle {
        (
            self,
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        )
    }
}

/// The embers one of `kind` leaves behind.
pub fn drops(kind: FoeKind, champion: bool, rng: &mut impl RngExt) -> Vec<EmberKind> {
    let chance = match kind {
        FoeKind::Nibbler => 0.05,
        FoeKind::Spitter | FoeKind::Rimewing => 0.09,
        FoeKind::Rumbler => 0.12,
        FoeKind::Brute => 0.25,
        FoeKind::Chanter => 0.35,
        FoeKind::Colossus => 0.0,
    };
    let count = if champion {
        CHAMPION_EMBERS
    } else {
        usize::from(rng.random_bool(chance))
    };
    EmberKind::ALL.sample(rng, count).copied().collect()
}

/// Where an ember let go at `from` comes down: right there inside the keep, or else close to one of
/// the heroes whose `feet` are given.
pub fn landing(from: Vec3, feet: &[Vec3], rng: &mut impl RngExt) -> Vec3 {
    let floor = |at: Vec3| at.with_y(ground(at.xz(), at.y));
    let open = |at: Vec3| at.x.abs() < HALF_X - 0.8 && !is_solid(at + Vec3::Y * 0.7, true);
    if from.z > WALL_FRONT && open(floor(from)) {
        return floor(from);
    }
    let near = feet.choose(rng).copied().unwrap_or(SPAWNS[0]);
    let near = if near.z > WALL_FRONT {
        near
    } else {
        // Nobody should have to go out for it.
        SPAWNS[0]
    };
    (0..12)
        .map(|_| {
            let out = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU));
            let out = out * rng.random_range(2.0..4.0);
            floor(near + Vec3::new(out.x, 0.0, out.y))
        })
        .find(|at| at.z > WALL_FRONT && open(*at) && is_walkable(near, *at, true))
        .unwrap_or(floor(near))
}

pub struct EmbersPlugin;

impl Plugin for EmbersPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Ember>().replicate();
        app.add_systems(
            FixedUpdate,
            pick_up.in_set(KeepSystems::Missiles).run_if(is_host),
        );
    }
}

type Finder<'w> = (&'w Hero, &'w Position, &'w mut Vitals, &'w mut Deeds);

fn pick_up(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    embers: Query<(Entity, &Ember)>,
    mut siege: Single<&mut Siege>,
    mut heroes: Query<Finder>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    for (entity, ember) in &embers {
        let secs = (tick - ember.born).max(0) as f32 * dt;
        if secs < FLIGHT_SECS {
            continue;
        }
        if secs > FLIGHT_SECS + LASTS_SECS {
            commands.entity(entity).despawn();
            continue;
        }
        let gap = |position: &Position| position.0.distance(body_center(ember.to));
        let finder = heroes
            .iter()
            .filter(|(_, position, vitals, _)| {
                let level = (position.0.y - body_center(ember.to).y).abs() < PLAYER_HEIGHT * 0.7;
                vitals.is_up() && level && gap(position) < PICKUP_RANGE
            })
            .min_by(|a, b| gap(a.1).total_cmp(&gap(b.1)))
            .map(|(hero, position, ..)| (hero.owner, position.0));
        let Some((finder, center)) = finder else {
            continue;
        };
        commands.entity(entity).despawn();
        for (hero, position, mut vitals, mut deeds) in &mut heroes {
            let own = hero.owner == finder;
            match ember.kind {
                EmberKind::Blaze if own => {
                    vitals.blaze_until = Some(tick + (BLAZE_SECS / dt) as i32);
                }
                EmberKind::SecondWind if own => deeds.special = None,
                EmberKind::Warmth
                    if vitals.is_up() && position.0.distance(center) < WARMTH_RANGE =>
                {
                    vitals.health = (vitals.health + WARMTH_HEALTH).min(vitals.max);
                }
                _ => {}
            }
        }
        if ember.kind == EmberKind::Warmth {
            siege.heart = (siege.heart + WARMTH_HEARTFIRE).min(siege.heart_max);
        }
        debug!("{finder:?} picked up a {:?}", ember.kind);
        herald.tell(Happening::EmberTaken {
            hero: finder,
            kind: ember.kind,
            at: center,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fortress::{HORDE_Z, TERRACE_TOP, WALL_TOP};

    #[test]
    fn embers_come_down_where_heroes_can_walk_to_them() {
        let rng = &mut rand::rng();
        let feet = [
            Vec3::new(5.0, WALL_TOP, -0.7),
            Vec3::new(0.0, 0.0, 8.0),
            Vec3::new(-4.0, TERRACE_TOP, 24.0),
        ];
        for _ in 0..200 {
            let from = Vec3::new(
                rng.random_range(-20.0..20.0),
                0.0,
                rng.random_range(HORDE_Z..-3.0),
            );
            let at = landing(from, &feet, rng);
            assert!(
                feet.iter().any(|feet| is_walkable(*feet, at, true)),
                "{from} to {at}"
            );
        }
        // Whoever stands out on the lake doesn't keep them there.
        let at = landing(
            Vec3::new(0.0, 0.0, -12.0),
            &[Vec3::new(0.0, 0.0, -9.0)],
            rng,
        );
        assert!(at.z > 0.0, "{at}");
    }

    #[test]
    fn one_that_falls_in_the_keep_stays_where_it_fell() {
        let rng = &mut rand::rng();
        for (from, to) in [
            (Vec3::new(3.0, 0.0, 9.0), Vec3::new(3.0, 0.0, 9.0)),
            // From up in the air, too.
            (Vec3::new(6.0, 4.0, 11.0), Vec3::new(6.0, 0.0, 11.0)),
        ] {
            assert!(landing(from, &[], rng).distance(to) < 1e-4);
        }
    }

    #[test]
    fn champions_always_leave_different_embers() {
        for _ in 0..50 {
            let left = drops(FoeKind::Brute, true, &mut rand::rng());
            assert_eq!(left.len(), CHAMPION_EMBERS);
            assert_ne!(left[0], left[1]);
        }
    }

    #[test]
    fn an_ember_flies_from_where_it_was_let_go_to_where_it_lies() {
        let (from, to) = (Vec3::new(2.0, 1.0, -12.0), Vec3::new(4.0, 5.0, 0.0));
        let ember = Ember::new(EmberKind::Blaze, from, to, Tick(0));
        assert!(ember.at(0.0).distance(from) < 1e-4);
        assert!(ember.at(FLIGHT_SECS / 2.0).y > WALL_TOP + 1.0);
        for secs in [FLIGHT_SECS, 9.0] {
            assert!(ember.at(secs).distance(to) < 1e-4);
        }
    }
}
