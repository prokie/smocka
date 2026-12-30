//! A night at the keep: the waves, the gate, the Heartfire and the Great Bell, and how it ends.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::body::{Hero, Tally, Vitals};
use super::combat::{Blow, FoeRow, strike_foe};
use super::config::{
    GATE_HEALTH, HEARTFIRE_HEALTH, HORDE_STRENGTHS, NIGHT_LENGTHS, RAISED_SHARE, WAVES,
};
use super::foes::{Arrival, FoeKind};
use super::fortress::{GateCollider, WALL_FRONT, gate_collider};
use super::happenings::{Happening, Herald};
use super::{HORDE_SETTING, KeepSystems, NIGHT_SETTING, PHASE};
use smocka_shared::minigames::countdown::{
    START_COUNTDOWN, StartTick, countdown_ticks, has_started,
};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;

/// How much the horde has to lose, in points for each hero, before the bell can be rung.
const BELL_TOLL: f32 = 170.0;
/// Share of the time between two waves over which one arrives.
const WAVE_SPREAD: f32 = 0.55;

/// Host only: the rules of the night, which tests change.
#[derive(Resource, Debug, Clone, Copy)]
pub struct SiegeRules {
    pub countdown: Duration,
    /// Instead of what the host picked.
    pub night: Option<Duration>,
    /// Whether any waves come.
    pub waves: bool,
}

impl Default for SiegeRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            night: None,
            waves: true,
        }
    }
}

/// When dawn breaks: how many ticks after the [`StartTick`].
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Night {
    pub ticks: u32,
}

impl Night {
    /// How much of the night is over on `now`, from 0 to 1.
    pub fn passed(self, start: StartTick, now: Tick) -> f32 {
        ((now - start.0).max(0) as f32 / self.ticks.max(1) as f32).min(1.0)
    }
}

/// How the keep is doing.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Siege {
    /// The wave that came last, from 1, or 0 before any.
    pub wave: u32,
    pub gate: f32,
    pub gate_max: f32,
    /// Whether the gate broke, and lies open until enough of it is mended to stand again.
    pub gate_broken: bool,
    pub heart: f32,
    pub heart_max: f32,
    /// How charged the Great Bell is, from 0 to 1.
    pub bell: f32,
}

impl Siege {
    const NEW: Self = Self {
        wave: 0,
        gate: GATE_HEALTH,
        gate_max: GATE_HEALTH,
        gate_broken: false,
        heart: HEARTFIRE_HEALTH,
        heart_max: HEARTFIRE_HEALTH,
        bell: 0.0,
    };

    /// Whether the gate is in the way.
    pub fn gate_stands(&self) -> bool {
        !self.gate_broken
    }

    /// How whole the gate is, from 0 to 1, or how close it is to standing again if it's broken.
    pub fn gate_share(&self) -> f32 {
        let whole = if self.gate_broken { RAISED_SHARE } else { 1.0 };
        (self.gate / (self.gate_max * whole)).clamp(0.0, 1.0)
    }

    /// Host only.
    pub fn hurt_gate(&mut self, damage: f32, herald: &mut Herald) {
        if self.gate_broken {
            return;
        }
        self.gate = (self.gate - damage).max(0.0);
        if self.gate > 0.0 {
            herald.tell(Happening::GateHit);
        } else {
            self.gate_broken = true;
            info!("The gate broke in wave {}", self.wave);
            herald.tell(Happening::GateBroke);
        }
    }

    /// Host only.
    pub fn hurt_heart(&mut self, damage: f32, herald: &mut Herald) {
        self.heart = (self.heart - damage).max(0.0);
        herald.tell(Happening::HeartHit);
    }

    /// Host only: mend the gate by `amount`. False if it needs none.
    pub fn mend(&mut self, amount: f32, herald: &mut Herald) -> bool {
        if self.gate >= self.gate_max {
            return false;
        }
        self.gate = (self.gate + amount).min(self.gate_max);
        if self.gate_broken && self.gate_share() >= 1.0 {
            self.gate_broken = false;
            info!("The gate stands again");
            herald.tell(Happening::GateStands);
        }
        true
    }
}

/// Host only: what the night has in store.
#[derive(Resource, Default)]
pub struct Watch {
    pub waiting: VecDeque<Arrival>,
    /// How long until the next foe, and between two, in seconds.
    pub next_arrival: f32,
    pub arrival_gap: f32,
    /// Points earned this tick, by whom, and whether with a kill.
    pub earned: Vec<(PeerId, f32, bool)>,
    /// How much the horde lost since the bell last rang, in points.
    pub toll: f32,
    pub avalanche_in: Option<f32>,
    strength: f32,
    over: bool,
}

/// How many times the foes one hero would meet come for `heroes` of them. Slightly more than their
/// share if there are few, as there's always a gate to hold.
fn crowd(heroes: usize) -> f32 {
    0.1 + 0.56 * heroes as f32
}

/// Which foes come in wave `wave` of [`WAVES`], for `heroes` heroes and a horde of `strength`.
pub fn wave(wave: u32, heroes: usize, strength: f32, rng: &mut impl RngExt) -> Vec<FoeKind> {
    let mut budget = ((6.0 + 4.0 * wave as f32) * crowd(heroes) * strength).round() as u32;
    let mut foes = Vec::new();
    if wave >= WAVES {
        foes.push(FoeKind::Colossus);
    }
    while budget > 0 {
        let kind = match rng.random_range(0..10) {
            0..2 if wave >= 3 => FoeKind::Brute,
            2..5 if wave >= 2 => FoeKind::Spitter,
            _ => FoeKind::Nibbler,
        };
        let kind = if kind.stats().cost > budget {
            FoeKind::Nibbler
        } else {
            kind
        };
        budget -= kind.stats().cost;
        foes.push(kind);
    }
    foes
}

/// Everyone's places by their points, the most first. Whoever has as many shares a place.
pub fn placements(mut heroes: Vec<(Hero, Tally)>) -> Vec<Placement> {
    heroes.sort_by_key(|(hero, tally)| (std::cmp::Reverse(tally.points), hero.owner));
    heroes
        .iter()
        .map(|(hero, tally)| Placement {
            player: hero.owner,
            name: hero.name.clone(),
            color: hero.color,
            place: 1 + heroes
                .iter()
                .filter(|(_, other)| other.points > tally.points)
                .count() as u32,
            note: format!("{} pts", tally.points),
        })
        .collect()
}

pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Night>().replicate();
        app.component::<Siege>().replicate();
        app.init_resource::<SiegeRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<Watch>();
        });
        app.add_systems(
            FixedUpdate,
            swing_gate.before(KeepSystems::Move).run_if(in_state(PHASE)),
        );
        app.add_systems(
            FixedUpdate,
            (
                (send_waves, charge_bell, bring_avalanche)
                    .chain()
                    .run_if(has_started),
                end_round,
            )
                .chain()
                .in_set(KeepSystems::Night)
                .run_if(is_host),
        );
    }
}

/// Host only.
pub fn start_round(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<SiegeRules>,
    settings: Res<MinigameSettings>,
    participants: Single<&Participants>,
    mut commands: Commands,
) {
    let pick = |setting| settings.get(setting) as usize;
    let night = rules
        .night
        .or(NIGHT_LENGTHS.get(pick(NIGHT_SETTING)).copied())
        .unwrap_or(NIGHT_LENGTHS[1]);
    let strength = HORDE_STRENGTHS
        .get(pick(HORDE_SETTING))
        .copied()
        .unwrap_or(1.0);
    info!(
        "Night falls over Icefall Keep: {} heroes hold it for {} s against a horde {strength}x as strong as usual",
        participants.0.len(),
        night.as_secs()
    );
    commands.insert_resource(Watch {
        strength,
        ..default()
    });
    commands.spawn((
        StartTick::after(timeline.tick(), rules.countdown, fixed.timestep()),
        Night {
            ticks: countdown_ticks(night, fixed.timestep()),
        },
        Siege::NEW,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

/// The gate is only in the way while it stands, on every peer.
fn swing_gate(
    siege: Option<Single<&Siege>>,
    gates: Query<Entity, With<GateCollider>>,
    mut commands: Commands,
) {
    let stands = siege.is_some_and(|siege| siege.gate_stands());
    if stands && gates.is_empty() {
        commands.spawn(gate_collider());
    } else if !stands {
        for gate in &gates {
            commands.entity(gate).despawn();
        }
    }
}

type Clock<'w> = (&'w StartTick, &'w Night, &'w mut Siege);

fn send_waves(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    rules: Res<SiegeRules>,
    heroes: Query<(), With<Hero>>,
    clock: Single<Clock>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
) {
    let (start, night, mut siege) = clock.into_inner();
    let due = (night.passed(*start, timeline.tick()) * WAVES as f32) as u32 + 1;
    if !rules.waves || watch.over || siege.wave >= due.min(WAVES) {
        return;
    }
    siege.wave += 1;
    let count = heroes.iter().len();
    let foes = wave(siege.wave, count, watch.strength, &mut rand::rng());
    info!("Wave {} of {WAVES}: {} frostborn", siege.wave, foes.len());
    let between = night.ticks as f32 * time.delta_secs() / WAVES as f32;
    watch.arrival_gap = between * WAVE_SPREAD / foes.len().max(1) as f32;
    let strength = watch.strength;
    for kind in foes {
        if kind == FoeKind::Colossus {
            // More heroes meet more foes, but only ever one Colossus. It doesn't wait its turn.
            let toughness = crowd(count) * strength;
            watch.waiting.push_front(Arrival { kind, toughness });
        } else {
            let toughness = 1.0;
            watch.waiting.push_back(Arrival { kind, toughness });
        }
    }
    herald.tell(Happening::Wave(siege.wave));
}

fn charge_bell(
    heroes: Query<(), With<Hero>>,
    mut siege: Single<&mut Siege>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
) {
    let earned = std::mem::take(&mut watch.toll);
    if earned <= 0.0 || siege.bell >= 1.0 || watch.avalanche_in.is_some() {
        return;
    }
    let needed = BELL_TOLL * heroes.iter().len().max(1) as f32;
    siege.bell = (siege.bell + earned / needed).min(1.0);
    if siege.bell >= 1.0 {
        info!("The Great Bell is ready");
        herald.tell(Happening::BellReady);
    }
}

/// The avalanche buries whatever is out on the lake, and startles the rest.
fn bring_avalanche(
    time: Res<Time<Fixed>>,
    mut foes: Query<FoeRow>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let Some(left) = &mut watch.avalanche_in else {
        return;
    };
    *left -= time.delta_secs();
    if *left > 0.0 {
        return;
    }
    watch.avalanche_in = None;
    herald.tell(Happening::Avalanche);
    for mut row in &mut foes {
        let buried = row.2.position.z < WALL_FRONT;
        let blow = Blow {
            by: None,
            damage: if buried { 320.0 } else { 0.0 },
            push: Vec3::ZERO,
            stun: 2.5,
            worth: 0.0,
        };
        strike_foe(&mut row, blow, &mut watch, &mut herald, &mut commands);
    }
}

fn end_round(
    timeline: Res<LocalTimeline>,
    clock: Single<(&StartTick, &Night, &Siege)>,
    heroes: Query<(&Hero, &Tally, &Vitals)>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    if watch.over {
        return;
    }
    let (start, night, siege) = clock.into_inner();
    if heroes.is_empty() {
        info!("Abandoning Icefall Keep: nobody is left to defend it");
        watch.over = true;
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }
    let dawn = start.has_started(timeline.tick()) && night.passed(*start, timeline.tick()) >= 1.0;
    let all_down = heroes.iter().all(|(.., vitals)| !vitals.is_up());
    let (summary, happening) = if siege.heart <= 0.0 {
        (
            format!("The Heartfire went out in wave {}", siege.wave),
            Happening::Fell,
        )
    } else if all_down {
        (
            format!("Every hero fell in wave {}", siege.wave),
            Happening::Fell,
        )
    } else if dawn {
        (
            "Dawn breaks: the keep still stands!".into(),
            Happening::Dawn,
        )
    } else {
        return;
    };
    let tallies: Vec<String> = heroes
        .iter()
        .map(|(hero, tally, _)| {
            let kind = hero.kind.name();
            let Tally {
                points,
                kills,
                revives,
            } = tally;
            format!(
                "{} the {kind}: {points} points, {kills} kills, {revives} revived",
                hero.name
            )
        })
        .collect();
    info!("Icefall Keep over: {summary} {}", tallies.join("; "));
    watch.over = true;
    herald.tell(happening);
    let heroes = heroes
        .iter()
        .map(|(hero, tally, _)| (hero.clone(), *tally))
        .collect();
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements: placements(heroes),
        summary,
    }));
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::heroes::HeroKind;

    #[test]
    fn waves_grow_with_the_night_and_the_number_of_heroes() {
        let mut rng = rand::rng();
        let cost = |foes: &[FoeKind]| foes.iter().map(|foe| foe.stats().cost).sum::<u32>();
        let mut size = |n, heroes| cost(&wave(n, heroes, 1.0, &mut rng));
        for n in 1..WAVES {
            assert!(size(n + 1, 2) > size(n, 2), "wave {n}");
            assert!(size(n, 6) > size(n, 2), "wave {n}");
        }
    }

    #[test]
    fn a_broken_gate_takes_some_work_to_stand_again() {
        let mut world = World::new();
        world
            .run_system_once(|mut herald: Herald| {
                let mut siege = Siege::NEW;
                siege.hurt_gate(GATE_HEALTH + 50.0, &mut herald);
                assert!(!siege.gate_stands());
                assert_eq!(siege.gate_share(), 0.0);
                // Not before a quarter of it is back, and then not at the first blow again.
                assert!(siege.mend(GATE_HEALTH * RAISED_SHARE * 0.9, &mut herald));
                assert!(!siege.gate_stands());
                siege.hurt_gate(100.0, &mut herald);
                assert!(siege.gate_share() > 0.85, "nobody hurts a gate that's open");
                siege.mend(GATE_HEALTH * RAISED_SHARE * 0.2, &mut herald);
                assert!(siege.gate_stands());
                siege.hurt_gate(20.0, &mut herald);
                assert!(siege.gate_stands());
                siege.mend(GATE_HEALTH, &mut herald);
                assert_eq!(siege.gate_share(), 1.0);
                assert!(!siege.mend(1.0, &mut herald), "it's whole");
            })
            .unwrap();
    }

    #[test]
    fn only_the_last_wave_brings_the_colossus_and_the_first_only_nibblers() {
        let mut rng = rand::rng();
        let first = wave(1, 4, 1.0, &mut rng);
        assert!(first.iter().all(|foe| *foe == FoeKind::Nibbler));
        for n in 1..=WAVES {
            let colossi = wave(n, 4, 1.0, &mut rng)
                .iter()
                .filter(|foe| **foe == FoeKind::Colossus)
                .count();
            assert_eq!(colossi, usize::from(n == WAVES), "wave {n}");
        }
    }

    #[test]
    fn places_follow_points_and_ties_share_one() {
        let hero = |id, points| {
            let hero = Hero {
                owner: PeerId::Netcode(id),
                name: format!("P{id}"),
                color: 0,
                kind: HeroKind::Warden,
            };
            (
                hero,
                Tally {
                    points,
                    ..default()
                },
            )
        };
        let places: Vec<_> = placements(vec![hero(1, 50), hero(2, 90), hero(3, 50), hero(4, 10)])
            .into_iter()
            .map(|placement| (placement.name, placement.place))
            .collect();
        let expected = [("P2", 1), ("P1", 2), ("P3", 2), ("P4", 4)];
        assert_eq!(
            places,
            expected.map(|(name, place)| (name.to_string(), place))
        );
    }

    #[test]
    fn the_night_passes_from_the_start_tick() {
        let night = Night { ticks: 200 };
        let start = StartTick(Tick(1000));
        for (tick, passed) in [
            (900, 0.0),
            (1000, 0.0),
            (1100, 0.5),
            (1200, 1.0),
            (1500, 1.0),
        ] {
            assert!(
                (night.passed(start, Tick(tick)) - passed).abs() < 1e-5,
                "{tick}"
            );
        }
    }
}
