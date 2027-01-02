//! Heroes at work: attacks and second attacks, mending the gate, getting friends up, and ringing
//! the Great Bell.

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::KeepSystems;
use super::body::{
    Deeds, Hero, HeroState, Ledger, Tally, Vitals, aim_origin, body_center, look_direction,
};
use super::config::{
    CLOSE_SHARE, HEAL_DELAY_SECS, HEAL_PER_SEC, MEND_PER_SEC, MEND_POINTS, MEND_RANGE,
    RALLY_POINTS, RETURN_SECS, REVIVE_POINTS, REVIVE_RANGE, REVIVE_SECS, REVIVED_HEALTH, SAFE_SECS,
    THUNDER_FOES,
};
use super::foes::{Fallen, Foe, FoeHealth, FoeState, Mind};
use super::fortress::{BELL, BELL_RANGE, GATE, SPAWNS};
use super::happenings::{Happening, Herald};
use super::heroes::{Attack, HeroKind};
use super::keep_input::KeepInput;
use super::missiles::{Missile, MissileKind};
use super::round::{Siege, Watch};
use smocka_shared::minigames::countdown::countdown_ticks;
use smocka_shared::network::{Simulated, is_host};

/// How far Rally, Thunderclap and Toll reach.
pub const RALLY_RADIUS: f32 = 9.0;
pub const THUNDER_RADIUS: f32 = 4.6;
pub const TOLL_RADIUS: f32 = 7.0;
/// How far ahead Thunderclap can strike.
const THUNDER_RANGE: f32 = 34.0;
const RALLY_HEAL: f32 = 45.0;
const VOLLEY_ARROWS: i32 = 7;
const VOLLEY_SPREAD: f32 = 0.055;

/// Host only: something that hurts a foe.
#[derive(Debug, Clone, Copy)]
pub struct Blow {
    /// Nobody for the avalanche.
    pub by: Option<PeerId>,
    pub damage: f32,
    pub push: Vec3,
    /// In seconds.
    pub stun: f32,
    /// How many times the usual points it earns.
    pub worth: f32,
}

/// How much of its usual points each of `caught` foes earns, if they're worth at most `most` foes
/// divided by the number of `heroes`.
pub fn points_share(caught: usize, most: f32, heroes: usize) -> f32 {
    (most / (heroes.max(1) * caught.max(1)) as f32).min(1.0)
}

/// A foe as the host hurts it.
pub type FoeRow<'w> = (
    Entity,
    &'w Foe,
    &'w FoeState,
    &'w mut FoeHealth,
    &'w mut Mind,
);

/// Host only: `blow` lands on a foe. Whoever struck it gets points for the share of its health they
/// took, so helping with a big one is worth as much as finishing it.
pub fn strike_foe(
    (entity, foe, state, health, mind): &mut <FoeRow as bevy::ecs::query::QueryData>::Item<'_, '_>,
    blow: Blow,
    watch: &mut Watch,
    herald: &mut Herald,
    commands: &mut Commands,
) {
    if health.0 <= 0.0 {
        return;
    }
    let stats = foe.stats();
    let dealt = blow.damage.min(health.0);
    health.0 -= dealt;
    mind.push += blow.push * stats.lightness;
    if blow.stun > 0.0 {
        // The heavier, the shorter.
        mind.stunned = mind
            .stunned
            .max(blow.stun * (0.35 + 0.65 * stats.lightness));
    }
    let killed = health.0 <= 0.0;
    if let Some(by) = blow.by {
        watch.earned.push((
            by,
            blow.worth * stats.worth * dealt / foe.max_health,
            killed,
        ));
        watch.toll += stats.worth * dealt / foe.max_health;
    }
    herald.tell(Happening::FoeHurt {
        kind: foe.kind,
        at: state.position + Vec3::Y * stats.height * 0.6,
        damage: dealt,
        by: blow.by,
        killed,
    });
    if killed {
        watch.fallen.push(Fallen {
            kind: foe.kind,
            champion: foe.champion,
            at: state.position,
            by: blow.by,
            arrived: false,
        });
        commands.entity(*entity).despawn();
    }
}

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                start_attacks,
                (land_attacks, use_specials, help_out, get_up, pay_out)
                    .chain()
                    .run_if(is_host),
            )
                .chain()
                .in_set(KeepSystems::Heroes),
        );
    }
}

/// On the host and for one's own hero: note when an attack starts.
fn start_attacks(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut heroes: Query<(&Hero, &Vitals, &mut Deeds, &ActionState<KeepInput>), Simulated>,
) {
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    for (hero, vitals, mut deeds, action) in &mut heroes {
        if !vitals.is_up() {
            continue;
        }
        if action.0.special && deeds.can_use_special(hero.kind, tick, dt) {
            deeds.special = Some(tick);
        } else if action.0.attack && deeds.can_attack(hero.kind, tick, dt) {
            deeds.attack = Some(tick);
        }
    }
}

type Fighter<'w> = (&'w Hero, &'w Position, &'w HeroState, &'w Deeds, &'w Vitals);

/// Attacks take effect a moment after they start.
#[allow(clippy::too_many_arguments)]
fn land_attacks(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    heroes: Query<Fighter, Without<Foe>>,
    mut foes: Query<FoeRow>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    for (hero, position, state, deeds, vitals) in &heroes {
        let stats = hero.kind.stats();
        let windup = countdown_ticks(
            std::time::Duration::from_secs_f32(stats.windup_secs),
            time.timestep(),
        );
        let lands = deeds
            .attack
            .is_some_and(|start| tick - start == windup as i32);
        if !lands || !vitals.is_up() {
            continue;
        }
        let strikes_for = stats.damage * vitals.might(tick);
        match stats.attack {
            Attack::Shot {
                speed,
                drop,
                splash,
            } => {
                let kind = match hero.kind {
                    HeroKind::Tempest => MissileKind::Spark,
                    _ => MissileKind::Arrow,
                };
                let missile = Missile {
                    kind,
                    from: aim_origin(position.0, state.yaw),
                    velocity: look_direction(state.yaw, state.pitch) * speed,
                    drop,
                    fired: tick,
                };
                commands.spawn(missile.bundle(
                    Some(hero.owner),
                    strikes_for,
                    splash,
                    stats.knockback,
                ));
            }
            Attack::Swing { reach, half_angle } => {
                let ahead = look_direction(state.yaw, 0.0);
                for mut row in &mut foes {
                    let foe = row.1.stats();
                    let gap = (row.2.position - position.0).with_y(0.0);
                    let level = position.0.y + 1.4 > row.2.position.y
                        && position.0.y - 1.6 < row.2.position.y + foe.height;
                    let way = gap.normalize_or(ahead);
                    // What's touching the hero is hit whichever side it's on, or nearly.
                    let faced =
                        way.dot(ahead) > half_angle.cos() || gap.length() < foe.radius + 0.5;
                    if level && faced && gap.length() < reach + foe.radius {
                        let blow = Blow {
                            by: Some(hero.owner),
                            damage: strikes_for,
                            push: way * stats.knockback,
                            stun: 0.0,
                            worth: CLOSE_SHARE,
                        };
                        strike_foe(&mut row, blow, &mut watch, &mut herald, &mut commands);
                    }
                }
            }
        }
    }
}

/// Where the view from `from` along `way` first meets a foe, the ground or the keep.
pub fn aimed_at<'a>(
    from: Vec3,
    way: Vec3,
    foes: impl Iterator<Item = (&'a Foe, &'a FoeState)> + Clone,
    gate: bool,
) -> Vec3 {
    let mut at = from;
    let step = 0.4;
    for _ in 0..(THUNDER_RANGE / step) as u32 {
        at += way * step;
        let near_foe = foes.clone().any(|(foe, state)| {
            let stats = foe.stats();
            let foot = state
                .position
                .with_y(at.y.clamp(state.position.y, state.position.y + stats.height));
            at.distance(foot) < stats.radius + 0.3
        });
        if near_foe || at.y <= 0.0 || super::fortress::is_solid(at, gate) {
            break;
        }
    }
    at.with_y(at.y.max(0.0))
}

type Healed<'w> = (
    &'w Hero,
    &'w Position,
    &'w HeroState,
    &'w Deeds,
    &'w mut Vitals,
);

#[allow(clippy::too_many_arguments)]
fn use_specials(
    timeline: Res<LocalTimeline>,
    siege: Single<&Siege>,
    mut heroes: Query<Healed, Without<Foe>>,
    mut foes: Query<FoeRow>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let used: Vec<(PeerId, HeroKind, Vec3, HeroState, f32)> = heroes
        .iter()
        .filter(|(.., deeds, vitals)| deeds.special == Some(tick) && vitals.is_up())
        .map(|(hero, position, state, _, vitals)| {
            let might = vitals.might(tick);
            (hero.owner, hero.kind, position.0, *state, might)
        })
        .collect();
    let party = heroes.iter().len();
    for (owner, kind, center, state, might) in used {
        let from = aim_origin(center, state.yaw);
        // Everything within `radius` of `at` is hurt, pushed away and stunned.
        let (at, blast) = match kind {
            HeroKind::Kestrel => {
                let half = VOLLEY_ARROWS / 2;
                for i in -half..=half {
                    let yaw = state.yaw + i as f32 * VOLLEY_SPREAD;
                    let missile = Missile {
                        kind: MissileKind::Arrow,
                        from,
                        velocity: look_direction(yaw, state.pitch) * 48.0,
                        drop: 5.0,
                        fired: tick,
                    };
                    commands.spawn(missile.bundle(Some(owner), 34.0 * might, 0.0, 4.0));
                }
                (from, None)
            }
            HeroKind::Tempest => {
                let way = look_direction(state.yaw, state.pitch);
                let seen = foes
                    .iter()
                    .map(|(_, foe, state, ..)| (foe, state))
                    .collect::<Vec<_>>();
                let at = aimed_at(from, way, seen.iter().copied(), siege.gate_stands());
                (at, Some((THUNDER_RADIUS, 75.0, 5.0, 1.4)))
            }
            HeroKind::Warden => {
                for (friend, position, _, _, mut vitals) in &mut heroes {
                    if vitals.is_up() && position.0.distance(center) < RALLY_RADIUS {
                        let healed = RALLY_HEAL.min(vitals.max - vitals.health);
                        vitals.health += healed;
                        if friend.owner != owner {
                            watch.earned.push((owner, healed * RALLY_POINTS, false));
                        }
                    }
                }
                (center, Some((3.6, 22.0, 11.0, 0.7)))
            }
            HeroKind::Bellringer => (center, Some((TOLL_RADIUS, 48.0, 10.0, 2.2))),
        };
        herald.tell(Happening::Special {
            hero: owner,
            kind,
            at,
        });
        let Some((radius, damage, push, stun)) = blast else {
            continue;
        };
        // From the middle of the blast to a foe, if it's caught in it.
        let reach = |foe: &Foe, state: &FoeState| {
            let stats = foe.stats();
            let gap = state.position + Vec3::Y * (stats.height * 0.5).min(1.2) - at;
            (gap.length() < radius + stats.radius).then_some(gap)
        };
        let worth = if kind == HeroKind::Tempest {
            let caught = foes
                .iter()
                .filter(|(_, foe, state, ..)| reach(foe, state).is_some())
                .count();
            points_share(caught, THUNDER_FOES, party)
        } else {
            CLOSE_SHARE
        };
        for mut row in &mut foes {
            if let Some(gap) = reach(row.1, row.2) {
                let away = gap.with_y(0.0).normalize_or_zero();
                let blow = Blow {
                    by: Some(owner),
                    damage: damage * might,
                    push: away * push,
                    stun,
                    worth,
                };
                strike_foe(&mut row, blow, &mut watch, &mut herald, &mut commands);
            }
        }
    }
}

/// What the help button would do for a hero standing at `center`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Help {
    Revive(PeerId),
    RingBell,
    Mend,
}

/// What's nearest to hand, the most urgent first. `downed` are the others knocked out.
pub fn help_at(
    center: Vec3,
    siege: &Siege,
    downed: impl Iterator<Item = (PeerId, Vec3)>,
) -> Option<Help> {
    let friend = downed
        .map(|(id, at)| (id, at.distance(center)))
        .filter(|(_, gap)| *gap < REVIVE_RANGE)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((friend, _)) = friend {
        return Some(Help::Revive(friend));
    }
    if siege.bell >= 1.0 && center.distance(body_center(BELL)) < BELL_RANGE {
        return Some(Help::RingBell);
    }
    let gate = center.clamp(GATE.min, GATE.max);
    (siege.gate < siege.gate_max && center.distance(gate) < MEND_RANGE).then_some(Help::Mend)
}

type Helper<'w> = (
    &'w Hero,
    &'w Position,
    &'w mut Vitals,
    &'w mut Ledger,
    &'w mut Tally,
    &'w ActionState<KeepInput>,
);

fn help_out(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut siege: Single<&mut Siege>,
    mut heroes: Query<Helper>,
    foes: Query<&FoeState>,
    mut watch: ResMut<Watch>,
    mut herald: Herald,
) {
    let dt = time.delta_secs();
    let tick = timeline.tick();
    let downed: Vec<(PeerId, Vec3)> = heroes
        .iter()
        .filter(|(_, _, vitals, ..)| !vitals.is_up())
        .map(|(hero, position, ..)| (hero.owner, position.0))
        .collect();
    let mut helped: Vec<(PeerId, PeerId)> = Vec::new();
    for (hero, position, vitals, mut ledger, mut tally, action) in &mut heroes {
        if !vitals.is_up() || !action.0.help {
            continue;
        }
        match help_at(position.0, &siege, downed.iter().copied()) {
            Some(Help::Revive(friend)) => helped.push((hero.owner, friend)),
            Some(Help::RingBell) => {
                info!("{} ({:?}) rang the Great Bell", hero.name, hero.owner);
                siege.bell = 0.0;
                watch.avalanche_in = Some(AVALANCHE_DELAY_SECS);
                tally.points += BELL_POINTS;
                herald.tell(Happening::BellRang { by: hero.owner });
            }
            Some(Help::Mend) => {
                let before = siege.gate;
                // A broken gate only goes up again with nothing standing in it.
                let clear = siege.gate_stands()
                    || !foes
                        .iter()
                        .any(|foe| foe.position.z.abs() < 2.5 && foe.position.y < 1.0);
                if clear && siege.mend(MEND_PER_SEC * dt, &mut herald) {
                    let share = (siege.gate - before).max(0.0) / siege.gate_max;
                    ledger.loose_points += share * 100.0 * MEND_POINTS;
                }
            }
            None => {}
        }
    }
    for (by, friend) in helped {
        let mut up = false;
        for (hero, position, mut vitals, mut ledger, ..) in &mut heroes {
            if hero.owner == friend && !vitals.is_up() {
                vitals.revival += dt / REVIVE_SECS;
                if vitals.revival >= 1.0 {
                    vitals.health = vitals.max * REVIVED_HEALTH;
                    vitals.revival = 0.0;
                    vitals.safe_until = Some(tick + (SAFE_SECS / dt) as i32);
                    *ledger = Ledger::default();
                    up = true;
                    info!("{by:?} got {} ({friend:?}) back up", hero.name);
                    herald.tell(Happening::HeroUp {
                        hero: friend,
                        at: position.0,
                        by: Some(by),
                    });
                }
            }
        }
        if up {
            for (hero, _, _, _, mut tally, _) in &mut heroes {
                if hero.owner == by {
                    tally.points += REVIVE_POINTS;
                    tally.revives += 1;
                }
            }
        }
    }
}

/// How long after the bell the avalanche comes down, and what ringing it is worth.
const AVALANCHE_DELAY_SECS: f32 = 1.6;
const BELL_POINTS: u32 = 30;

type Returning<'w> = (
    &'w Hero,
    &'w mut Position,
    &'w mut HeroState,
    &'w mut Vitals,
    &'w mut Ledger,
);

/// Heal whoever hasn't been hurt for a while, and bring back whoever nobody helped up.
fn get_up(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut heroes: Query<Returning>,
    mut herald: Herald,
) {
    let dt = time.delta_secs();
    for ((hero, mut position, mut state, mut vitals, mut ledger), spawn) in
        heroes.iter_mut().zip(SPAWNS.into_iter().cycle())
    {
        ledger.unhurt_secs += dt;
        if vitals.is_up() {
            if ledger.unhurt_secs > HEAL_DELAY_SECS && vitals.health < vitals.max {
                vitals.health = (vitals.health + HEAL_PER_SEC * dt).min(vitals.max);
            }
            continue;
        }
        // Whoever stops helping halfway starts over, slowly.
        if vitals.revival > 0.0 {
            vitals.revival = (vitals.revival - 0.3 * dt / REVIVE_SECS).max(0.0);
        }
        if ledger.unhurt_secs < RETURN_SECS {
            continue;
        }
        info!("{} ({:?}) is back in the keep", hero.name, hero.owner);
        position.0 = body_center(spawn);
        *state = HeroState {
            life: state.life.wrapping_add(1),
            ..HeroState::START
        };
        *vitals = Vitals {
            safe_until: Some(timeline.tick() + (SAFE_SECS / dt) as i32),
            ..Vitals::full(vitals.max)
        };
        *ledger = Ledger::default();
        herald.tell(Happening::HeroUp {
            hero: hero.owner,
            at: position.0,
            by: None,
        });
    }
}

/// Hand out the points earned this tick.
fn pay_out(mut heroes: Query<(&Hero, &mut Ledger, &mut Tally)>, mut watch: ResMut<Watch>) {
    let earned = std::mem::take(&mut watch.earned);
    for (hero, mut ledger, mut tally) in &mut heroes {
        for (_, points, killed) in earned.iter().filter(|(by, ..)| *by == hero.owner) {
            ledger.loose_points += points;
            tally.kills += u32::from(*killed);
        }
        if ledger.loose_points >= 1.0 {
            tally.points += ledger.loose_points as u32;
            ledger.loose_points = ledger.loose_points.fract();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn siege() -> Siege {
        Siege {
            wave: 1,
            gate: 100.0,
            gate_max: 700.0,
            gate_broken: false,
            heart: 1.0,
            heart_max: 1.0,
            bell: 1.0,
            blizzard: false,
        }
    }

    #[test]
    fn a_blast_into_a_crowd_earns_the_points_of_a_few() {
        assert_eq!(points_share(0, 12.0, 4), 1.0);
        assert_eq!(points_share(3, 12.0, 4), 1.0);
        assert!((points_share(9, 12.0, 4) * 9.0 - 3.0).abs() < 1e-5);
        assert!((points_share(9, 12.0, 8) * 9.0 - 1.5).abs() < 1e-5);
    }

    #[test]
    fn a_friend_comes_before_the_gate_and_the_bell() {
        let friend = PeerId::Netcode(7);
        let by_gate = Vec3::new(0.0, 0.9, 2.0);
        let help = |at, downed: &[(PeerId, Vec3)]| help_at(at, &siege(), downed.iter().copied());
        assert_eq!(help(by_gate, &[]), Some(Help::Mend));
        assert_eq!(
            help(by_gate, &[(friend, by_gate + Vec3::X)]),
            Some(Help::Revive(friend))
        );
        assert_eq!(
            help(by_gate, &[(friend, by_gate + Vec3::X * 5.0)]),
            Some(Help::Mend)
        );
        assert_eq!(
            help(body_center(BELL) - Vec3::X * 2.0, &[]),
            Some(Help::RingBell)
        );
        assert_eq!(help(Vec3::new(0.0, 0.9, 12.0), &[]), None);
    }

    #[test]
    fn a_whole_gate_and_a_silent_bell_need_no_help() {
        let siege = Siege {
            gate: 700.0,
            bell: 0.4,
            ..siege()
        };
        for at in [Vec3::new(0.0, 0.9, 2.0), body_center(BELL)] {
            assert_eq!(help_at(at, &siege, std::iter::empty()), None);
        }
    }

    #[test]
    fn thunder_strikes_the_ground_or_the_first_foe_in_the_way() {
        let from = Vec3::new(0.0, 6.5, -1.0);
        let down = Vec3::new(0.0, -0.4, -1.0).normalize();
        let ground = aimed_at(from, down, std::iter::empty(), true);
        assert!(ground.y < 0.2 && ground.z < -14.0, "{ground}");
        let foe = Foe {
            kind: super::super::foes::FoeKind::Brute,
            max_health: 1.0,
            champion: false,
            born: Tick(0),
        };
        let state = FoeState {
            position: Vec3::new(0.0, 0.0, -12.5),
            ..default()
        };
        let struck = aimed_at(from, down, [(&foe, &state)].into_iter(), true);
        assert!(struck.z > ground.z + 1.0, "{struck}");
    }
}
