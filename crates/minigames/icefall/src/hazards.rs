//! What the night has in store besides the waves: blocks of ice off the falls, blizzards, pits that
//! open in the courtyard, and embers from the Heartfire. The host decides; what comes down
//! somewhere is marked there for everyone a moment before.

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use rand::seq::{IndexedRandom, IteratorRandom, SliceRandom};
use serde::{Deserialize, Serialize};

use super::body::{Hero, HeroState, Ledger, Vitals, body_center};
use super::combat::{Blow, FoeRow, strike_foe};
use super::config::WAVES;
use super::embers::{Ember, EmberKind, landing};
use super::foes::{Arrival, Foe, FoeHealth, FoeKind, FoeState, Mind, hurt_hero};
use super::fortress::{HALF_X, HEARTFIRE, ground, is_solid};
use super::happenings::{Happening, Herald};
use super::round::{Siege, Watch, crowd};
use super::{KeepSystems, PHASE};
use smocka_shared::minigames::countdown::has_started;
use smocka_shared::network::is_host;

/// How long a marked spot is shown before ice comes down there, or something out, in seconds.
const ICE_WARNING_SECS: f32 = 1.5;
const PIT_WARNING_SECS: f32 = 3.0;
/// How close to a block of ice it hurts, and how much. The horde can be lured under it.
pub const ICE_RADIUS: f32 = 2.0;
const ICE_DAMAGE: f32 = 28.0;
const ICE_DAMAGE_TO_FOES: f32 = 150.0;
pub const PIT_RADIUS: f32 = 1.7;
/// How many blocks come down, and how long after one another, in seconds.
const ICE_BLOCKS: u32 = 7;
const ICE_BLOCKS_PER_HERO: u32 = 3;
const ICE_GAP: std::ops::Range<f32> = 0.25..0.6;
const BLIZZARD_SECS: f32 = 22.0;
/// Where pits open.
const PITS: [Vec3; 6] = [
    Vec3::new(-7.5, 0.0, 7.0),
    Vec3::new(7.5, 0.0, 7.0),
    Vec3::new(-8.0, 0.0, 15.5),
    Vec3::new(8.0, 0.0, 15.5),
    Vec3::new(0.0, 0.0, 11.5),
    Vec3::new(17.5, 0.0, 12.0),
];
/// Below these shares of its health, the Colossus roars.
const ROARS_AT: [f32; 2] = [0.66, 0.33];

/// Something that happens to the keep itself.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Omen {
    /// Ice breaks off the falls.
    Icefall,
    /// Nobody sees far, and the horde has the wind at its back.
    Blizzard,
    /// Frostborn dig their way up into the courtyard.
    Burrow,
    /// The Heartfire throws out embers.
    Flare,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HazardKind {
    /// A block of ice off the falls.
    Ice,
    /// Where a boulder the Colossus threw comes down. That one does the damage itself.
    Boulder,
    /// The ground gives way.
    Pit,
}

/// A marked spot where something is about to happen.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Hazard {
    pub kind: HazardKind,
    pub at: Vec3,
    pub radius: f32,
    pub set: Tick,
    pub due: Tick,
}

impl Hazard {
    pub const fn new(kind: HazardKind, at: Vec3, radius: f32, set: Tick, due: Tick) -> Self {
        Self {
            kind,
            at,
            radius,
            set,
            due,
        }
    }

    /// How close it is, from 0 to 1, `now` in ticks.
    pub fn nears(&self, now: Tick) -> f32 {
        let lasts = (self.due - self.set).max(1) as f32;
        ((now - self.set) as f32 / lasts).clamp(0.0, 1.0)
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

/// Which omens come during wave `wave`, never the one that came `last` first.
pub fn omens(wave: u32, last: Option<Omen>, rng: &mut impl RngExt) -> Vec<Omen> {
    // The Colossus brings its own.
    if wave >= WAVES {
        return vec![Omen::Flare];
    }
    let count = match wave {
        0..2 => 0,
        2..5 => 1,
        _ => 2,
    };
    let mut omens = [Omen::Icefall, Omen::Blizzard, Omen::Burrow]
        .into_iter()
        .filter(|omen| Some(*omen) != last)
        .sample(rng, count);
    // Something good now and then.
    if wave == 5 {
        omens.push(Omen::Flare);
    }
    omens
}

/// How many pits open against `heroes` heroes.
const fn pits(heroes: usize) -> usize {
    match heroes {
        0..=3 => 1,
        4..=6 => 2,
        _ => 3,
    }
}

/// Who digs their way up in each pit in wave `wave`.
fn diggers(wave: u32, heroes: usize, strength: f32) -> Vec<FoeKind> {
    let nibblers = (2.6 + 0.8 * wave as f32) * crowd(heroes) * strength / pits(heroes) as f32;
    let mut foes = vec![FoeKind::Nibbler; (nibblers.round() as usize).max(2)];
    if wave >= 5 {
        foes.push(FoeKind::Brute);
    }
    foes
}

pub struct HazardsPlugin;

impl Plugin for HazardsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Hazard>().replicate();
        app.add_systems(
            FixedUpdate,
            (stir_the_colossus, bring_omens, break_ice, settle_hazards)
                .chain()
                .in_set(KeepSystems::Night)
                .run_if(has_started)
                .run_if(is_host),
        );
    }
}

/// The Colossus roars as it weakens, and the keep shakes.
fn stir_the_colossus(
    mut foes: Query<(&Foe, &FoeState, &FoeHealth, &mut Mind)>,
    heroes: Query<(), With<Hero>>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
) {
    for (foe, state, health, mut mind) in &mut foes {
        let Some(below) = ROARS_AT.get(mind.roars as usize) else {
            continue;
        };
        if foe.kind != FoeKind::Colossus || health.0 > foe.max_health * below {
            continue;
        }
        mind.roars += 1;
        info!("The Glacier Colossus roars");
        herald.tell(Happening::Roar { at: state.position });
        if mind.roars == 1 {
            watch
                .omens
                .extend([(1.2, Omen::Icefall), (7.0, Omen::Burrow)]);
        } else {
            watch.omens.push((1.0, Omen::Blizzard));
            let wings = (3.0 * crowd(heroes.iter().len()) * watch.strength).round() as usize;
            let wings = std::iter::repeat_n(Arrival::new(FoeKind::Rimewing), wings.max(2));
            watch.rising.extend(wings);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn bring_omens(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    heroes: Query<(&Position, &Vitals), With<Hero>>,
    mut siege: Single<&mut Siege>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    let rng = &mut rand::rng();
    watch.blizzard_left -= dt;
    if siege.blizzard && watch.blizzard_left <= 0.0 {
        info!("The blizzard is over");
        siege.blizzard = false;
    }
    for (left, _) in &mut watch.omens {
        *left -= dt;
    }
    let Some(due) = watch.omens.iter().position(|(left, _)| *left <= 0.0) else {
        return;
    };
    let (_, omen) = watch.omens.swap_remove(due);
    let party = heroes.iter().len();
    match omen {
        Omen::Icefall => watch.ice_blocks += ICE_BLOCKS + ICE_BLOCKS_PER_HERO * party as u32,
        Omen::Blizzard => {
            siege.blizzard = true;
            watch.blizzard_left = BLIZZARD_SECS;
        }
        Omen::Burrow => {
            let due = tick + (PIT_WARNING_SECS / dt) as i32;
            for at in PITS.sample(rng, pits(party)) {
                commands.spawn(Hazard::new(HazardKind::Pit, *at, PIT_RADIUS, tick, due).bundle());
            }
        }
        Omen::Flare => {
            let feet: Vec<Vec3> = heroes
                .iter()
                .filter(|(_, vitals)| vitals.is_up())
                .map(|(position, _)| position.0 - body_center(Vec3::ZERO))
                .collect();
            let from = HEARTFIRE + Vec3::Y * 2.0;
            for i in 0..=party {
                // One each, thrown to them like those from the lake.
                let near = feet.get(i % feet.len().max(1)).copied();
                let to = landing(Vec3::NEG_Z * 20.0, near.as_slice(), rng);
                let kind = EmberKind::ALL[i % EmberKind::ALL.len()];
                commands.spawn(Ember::new(kind, from, to, tick).bundle());
            }
        }
    }
    info!("Omen in wave {}: {omen:?}", siege.wave);
    herald.tell(Happening::Omen(omen));
}

/// Blocks of ice come down around heroes, one after another.
fn break_ice(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    heroes: Query<(&Position, &Vitals), With<Hero>>,
    mut watch: ResMut<Watch>,
    mut commands: Commands,
) {
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    watch.next_block -= dt;
    if watch.ice_blocks == 0 || watch.next_block > 0.0 {
        return;
    }
    let rng = &mut rand::rng();
    // The more of them there are, the less time between two.
    let party = heroes.iter().len().max(1) as f32;
    watch.next_block = rng.random_range(ICE_GAP) / party.sqrt();
    watch.ice_blocks -= 1;
    let Some((position, _)) = heroes
        .iter()
        .filter(|(_, vitals)| vitals.is_up())
        .choose(rng)
    else {
        return;
    };
    let out = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU));
    let out = out * rng.random_range(0.0..3.8);
    let feet = position.0 - body_center(Vec3::ZERO);
    let at = feet + Vec3::new(out.x, 0.0, out.y);
    let at = at.with_x(at.x.clamp(1.0 - HALF_X, HALF_X - 1.0));
    let at = at.with_y(ground(at.xz(), at.y));
    if !is_solid(at + Vec3::Y * 0.7, true) {
        let due = tick + (ICE_WARNING_SECS / dt) as i32;
        commands.spawn(Hazard::new(HazardKind::Ice, at, ICE_RADIUS, tick, due).bundle());
    }
}

type Struck<'w> = (
    &'w Hero,
    &'w Position,
    &'w mut Vitals,
    &'w mut Ledger,
    &'w mut HeroState,
);

#[allow(clippy::too_many_arguments)]
fn settle_hazards(
    timeline: Res<LocalTimeline>,
    hazards: Query<(Entity, &Hazard)>,
    siege: Single<&Siege>,
    mut heroes: Query<Struck, Without<Foe>>,
    mut foes: Query<FoeRow>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    for (entity, hazard) in &hazards {
        if tick - hazard.due < 0 {
            continue;
        }
        commands.entity(entity).despawn();
        let at = hazard.at;
        match hazard.kind {
            HazardKind::Boulder => {}
            HazardKind::Pit => {
                herald.tell(Happening::PitOpened { at });
                let party = heroes.iter().len();
                let foes = diggers(siege.wave, party, watch.strength);
                watch
                    .rising
                    .extend(foes.into_iter().map(|kind| Arrival::from_pit(kind, at)));
                // Out of all of them at once, rather than one after the other.
                watch.rising.make_contiguous().shuffle(&mut rand::rng());
            }
            HazardKind::Ice => {
                herald.tell(Happening::IceFell { at });
                for (hero, position, mut vitals, mut ledger, mut body) in &mut heroes {
                    let gap = position.0 - body_center(at);
                    if gap.xz().length() < hazard.radius && gap.y.abs() < 2.0 {
                        hurt_hero(
                            hero,
                            position.0,
                            &mut vitals,
                            &mut ledger,
                            &mut body,
                            ICE_DAMAGE,
                            gap.with_y(0.0).normalize_or_zero() * 6.0,
                            tick,
                            &mut herald,
                        );
                    }
                }
                for mut row in &mut foes {
                    let gap = row.2.position - at;
                    let reach = hazard.radius + row.1.stats().radius;
                    if gap.xz().length() < reach && gap.y.abs() < 3.0 {
                        let blow = Blow {
                            by: None,
                            damage: ICE_DAMAGE_TO_FOES,
                            push: gap.with_y(0.0).normalize_or_zero() * 6.0,
                            stun: 0.8,
                            worth: 0.0,
                        };
                        strike_foe(&mut row, blow, &mut watch, &mut herald, &mut commands);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fortress::{SPAWNS, is_walkable};

    #[test]
    fn pits_open_in_the_courtyard_on_open_ground() {
        for pit in PITS {
            assert!(ground(pit.xz(), pit.y).abs() < 1e-4, "{pit}");
            for turn in 0..8 {
                let out = Vec2::from_angle(turn as f32 * std::f32::consts::TAU / 8.0) * PIT_RADIUS;
                let edge = pit + Vec3::new(out.x, 0.7, out.y);
                assert!(!is_solid(edge, true), "{pit}");
            }
            assert!(
                SPAWNS.iter().any(|spawn| is_walkable(*spawn, pit, true)),
                "{pit}"
            );
        }
    }

    #[test]
    fn omens_start_with_the_second_wave_and_never_repeat_at_once() {
        let rng = &mut rand::rng();
        assert!(omens(1, None, rng).is_empty());
        for wave in 2..WAVES {
            for last in [Omen::Icefall, Omen::Blizzard, Omen::Burrow] {
                let omens = omens(wave, Some(last), rng);
                assert!(!omens.is_empty());
                assert!(!omens.contains(&last));
            }
        }
        assert_eq!(omens(WAVES, None, rng), [Omen::Flare]);
    }

    #[test]
    fn a_hazard_nears_from_when_it_was_set_until_its_due() {
        let hazard = Hazard::new(HazardKind::Ice, Vec3::ZERO, 2.0, Tick(100), Tick(300));
        for (tick, nears) in [(50, 0.0), (100, 0.0), (200, 0.5), (300, 1.0), (900, 1.0)] {
            assert!((hazard.nears(Tick(tick)) - nears).abs() < 1e-5, "{tick}");
        }
    }
}
