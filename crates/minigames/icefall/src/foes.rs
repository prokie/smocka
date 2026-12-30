//! The frostborn: what comes over the lake every night. The host alone decides what they do;
//! everyone else sees them a moment later.
//!
//! They don't use the physics engine. A foe follows a route of points through the keep, stands on
//! [`ground`], and leaves it for a hero it can walk straight up to.

use std::f32::consts::TAU;

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::body::{Hero, Ledger, Vitals, body_center, lerp_angle};
use super::config::MOST_FOES;
use super::fortress::{
    HALF_X, HEARTFIRE, HEARTFIRE_RADIUS, HORDE_Z, TERRACE_TOP, WALL_FRONT, WALL_TOP, ground,
    is_clear, is_walkable,
};
use super::happenings::{Happening, Herald};
use super::missiles::{Missile, MissileKind};
use super::round::{Siege, Watch};
use super::{KeepSystems, PHASE};
use smocka_shared::network::is_host;
use smocka_shared::players::local_peer_id;

/// The kinds of frostborn.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoeKind {
    /// A knee-high scuttler with a glowing belly. Fast, and some climb straight up the wall.
    Nibbler,
    /// Squats at a distance and lobs balls of slush.
    Spitter,
    /// A hunched lump of ice and rock that breaks gates.
    Brute,
    /// A walking piece of the glacier. Comes last.
    Colossus,
}

/// A foe's numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoeStats {
    pub health: f32,
    pub speed: f32,
    pub radius: f32,
    pub height: f32,
    pub damage: f32,
    /// How much more it hurts the gate and the Heartfire than a hero.
    pub siege: f32,
    pub reach: f32,
    /// From raising its claws until they land, and until it can do that again.
    pub windup_secs: f32,
    pub strike_secs: f32,
    /// Share of a push it feels.
    pub lightness: f32,
    /// How far away it notices heroes.
    pub sight: f32,
    /// Points for all of its health.
    pub worth: f32,
    /// How much of a wave it takes up.
    pub cost: u32,
}

impl FoeKind {
    pub const ALL: [Self; 4] = [Self::Nibbler, Self::Spitter, Self::Brute, Self::Colossus];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Nibbler => "Nibbler",
            Self::Spitter => "Spitter",
            Self::Brute => "Brute",
            Self::Colossus => "Glacier Colossus",
        }
    }

    pub const fn stats(self) -> FoeStats {
        match self {
            Self::Nibbler => FoeStats {
                health: 34.0,
                speed: 4.4,
                radius: 0.45,
                height: 0.9,
                damage: 7.0,
                siege: 1.0,
                reach: 1.1,
                windup_secs: 0.28,
                strike_secs: 0.95,
                lightness: 1.0,
                sight: 8.0,
                worth: 10.0,
                cost: 1,
            },
            Self::Spitter => FoeStats {
                health: 52.0,
                speed: 2.7,
                radius: 0.6,
                height: 1.3,
                damage: 11.0,
                siege: 1.2,
                reach: 19.0,
                windup_secs: 0.55,
                strike_secs: 2.6,
                lightness: 0.8,
                sight: 21.0,
                worth: 18.0,
                cost: 2,
            },
            Self::Brute => FoeStats {
                health: 210.0,
                speed: 2.3,
                radius: 0.95,
                height: 2.5,
                damage: 24.0,
                siege: 1.7,
                reach: 1.7,
                windup_secs: 0.65,
                strike_secs: 1.8,
                lightness: 0.3,
                sight: 7.0,
                worth: 45.0,
                cost: 5,
            },
            Self::Colossus => FoeStats {
                health: 1500.0,
                speed: 1.7,
                radius: 1.7,
                height: 5.4,
                damage: 42.0,
                siege: 3.2,
                reach: 3.0,
                windup_secs: 1.0,
                strike_secs: 2.6,
                lightness: 0.03,
                sight: 9.0,
                worth: 260.0,
                cost: 0,
            },
        }
    }
}

/// Which foe this is. Set as it spawns.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Foe {
    pub kind: FoeKind,
    pub max_health: f32,
}

/// What a foe is doing, for how it's drawn.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Act {
    #[default]
    Walk,
    Climb,
    Strike,
    Stunned,
}

/// Where a foe is (its feet) and what it's up to.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct FoeState {
    pub position: Vec3,
    pub yaw: f32,
    pub act: Act,
    /// Goes up with every strike, so each can be told apart.
    pub strikes: u8,
}

impl Ease for FoeState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| FoeState {
            position: start.position.lerp(end.position, t),
            yaw: lerp_angle(start.yaw, end.yaw, t),
            ..if t < 0.5 { start } else { end }
        })
    }
}

/// How much health a foe has left.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct FoeHealth(pub f32);

/// Host only: what a foe has in mind.
#[derive(Component, Debug, Clone)]
pub struct Mind {
    route: Vec<Vec3>,
    leg: usize,
    prey: Option<Entity>,
    /// When it looks around again, in seconds.
    looks_in: f32,
    /// How far into a strike it is, in seconds, and at what.
    strike: Option<(f32, Mark)>,
    pub rests: f32,
    pub stunned: f32,
    pub push: Vec3,
    fall: f32,
}

/// What a strike is meant for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mark {
    Hero(Entity),
    Gate,
    Heart,
}

/// The way through the gate to the Heartfire, `aside` from the middle (-1 to 1).
fn gate_route(aside: f32) -> Vec<Vec3> {
    vec![
        Vec3::new(aside * 2.2, 0.0, -2.6),
        Vec3::new(aside * 2.2, 0.0, 4.0),
        Vec3::new(aside * 2.6, 0.0, 13.5),
        Vec3::new(aside * 2.6, TERRACE_TOP, 21.0),
        HEARTFIRE + Vec3::new(aside * 2.0, 0.0, -2.2),
    ]
}

/// The way straight up the wall at `x`, and down the nearer ramp.
fn wall_route(x: f32, aside: f32) -> Vec<Vec3> {
    let ramp = 13.0_f32.copysign(x);
    let mut route = vec![
        Vec3::new(x, 0.0, WALL_FRONT - 0.5),
        Vec3::new(x, WALL_TOP + 0.9, WALL_FRONT - 0.5),
        Vec3::new(x, WALL_TOP, 0.0),
        Vec3::new(ramp, WALL_TOP, 0.8),
        Vec3::new(ramp, 0.0, 11.0),
    ];
    route.extend(&gate_route(aside)[2..]);
    route
}

/// What spawning a foe takes.
pub struct Arrival {
    pub kind: FoeKind,
    /// How many times its usual health it has.
    pub toughness: f32,
}

impl Arrival {
    /// The foe itself, somewhere at the far end of the lake. `host` is the host's own player.
    fn foe(&self, host: Option<PeerId>, rng: &mut impl RngExt) -> impl Bundle {
        let aside = rng.random_range(-1.0..1.0_f32);
        let x = match self.kind {
            FoeKind::Colossus => 0.0,
            _ => rng.random_range(-0.8..0.8) * HALF_X,
        };
        let climbs = self.kind == FoeKind::Nibbler && rng.random_bool(0.4);
        let route = match self.kind {
            FoeKind::Colossus => gate_route(0.0),
            // Clear of the gateway and of the ends of the wall.
            _ if climbs => wall_route((5.0 + x.abs() * 0.75).copysign(x), aside),
            _ => gate_route(aside),
        };
        let max_health = self.kind.stats().health * self.toughness;
        (
            Foe {
                kind: self.kind,
                max_health,
            },
            FoeHealth(max_health),
            FoeState {
                position: Vec3::new(x, 0.0, HORDE_Z + rng.random_range(-1.0..1.5)),
                yaw: TAU / 2.0,
                act: Act::Walk,
                strikes: 0,
            },
            Mind {
                route,
                leg: 0,
                prey: None,
                looks_in: rng.random_range(0.0..0.3),
                strike: None,
                rests: 0.0,
                stunned: 0.0,
                push: Vec3::ZERO,
                fall: 0.0,
            },
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(host)),
        )
    }
}

pub struct FoesPlugin;

impl Plugin for FoesPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Foe>().replicate();
        app.component::<FoeState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<FoeHealth>().replicate();
        app.add_systems(
            FixedUpdate,
            (spawn_arrivals, run_foes, separate_foes)
                .chain()
                .in_set(KeepSystems::Foes)
                .run_if(is_host),
        );
    }
}

/// Let in whoever waits on the lake, as long as there aren't too many about.
fn spawn_arrivals(
    time: Res<Time<Fixed>>,
    foes: Query<(), With<Foe>>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut watch: ResMut<Watch>,
    mut commands: Commands,
) {
    watch.next_arrival -= time.delta_secs();
    let boss = |arrival: &Arrival| arrival.kind == FoeKind::Colossus;
    let full = foes.iter().len() >= MOST_FOES && !watch.waiting.front().is_some_and(boss);
    if watch.next_arrival > 0.0 || full {
        return;
    }
    if let Some(arrival) = watch.waiting.pop_front() {
        watch.next_arrival = watch.arrival_gap;
        if arrival.kind == FoeKind::Colossus {
            info!("The Glacier Colossus walks onto the lake");
        }
        commands.spawn(arrival.foe(local_peer_id(&host), &mut rand::rng()));
    }
}

/// Turn `yaw` to face along `way`, at most `most` radians.
fn turned(yaw: f32, way: Vec2, most: f32) -> f32 {
    if way.length_squared() < 1e-6 {
        return yaw;
    }
    let wanted = (-way.x).atan2(-way.y);
    let off = super::body::normalize_angle(wanted - yaw);
    super::body::normalize_angle(yaw + off.clamp(-most, most))
}

type Heroes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Hero,
        &'static avian3d::prelude::Position,
        &'static mut Vitals,
        &'static mut Ledger,
        &'static mut super::body::HeroState,
    ),
    Without<Foe>,
>;

#[allow(clippy::too_many_arguments)]
fn run_foes(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut siege: Single<&mut Siege>,
    mut heroes: Heroes,
    mut foes: Query<(&Foe, &mut FoeState, &mut Mind)>,
    mut herald: Herald,
    mut commands: Commands,
) {
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    let mut rng = rand::rng();
    let gate_stands = siege.gate_stands();
    let standing: Vec<(Entity, Vec3)> = heroes
        .iter()
        .filter(|(_, _, _, vitals, ..)| vitals.is_up())
        .map(|(entity, _, position, ..)| (entity, position.0 - body_center(Vec3::ZERO)))
        .collect();
    let feet_of = |prey: Entity| {
        standing
            .iter()
            .find(|(entity, _)| *entity == prey)
            .map(|p| p.1)
    };

    for (foe, mut state, mut mind) in &mut foes {
        let stats = foe.kind.stats();
        let mind = &mut *mind;
        let mut next = *state;
        mind.rests -= dt;

        // Being pushed, and falling.
        if mind.push != Vec3::ZERO {
            let to = next.position + mind.push * dt;
            let to = Vec3::new(
                to.x.clamp(-HALF_X + 0.6, HALF_X - 0.6),
                to.y,
                to.z.max(HORDE_Z - 1.5),
            );
            if is_clear(
                next.position + Vec3::Y * 0.7,
                to + Vec3::Y * 0.7,
                gate_stands,
            ) {
                next.position = to;
            }
            mind.push *= (-6.0 * dt).exp();
            if mind.push.length_squared() < 0.05 {
                mind.push = Vec3::ZERO;
            }
        }
        let climbing = mind.leg == 1 && mind.route[1].y > mind.route[0].y + 1.0;
        if !climbing {
            let floor = ground(next.position.xz(), next.position.y);
            if next.position.y > floor + 0.35 {
                mind.fall += 20.0 * dt;
                next.position.y = (next.position.y - mind.fall * dt).max(floor);
            } else {
                mind.fall = 0.0;
                next.position.y = floor;
            }
        }

        if mind.stunned > 0.0 {
            mind.stunned -= dt;
            mind.strike = None;
            next.act = Act::Stunned;
            if climbing {
                // Lost its grip: back to the foot of the wall.
                mind.leg = 0;
            }
            state.set_if_neq(next);
            continue;
        }

        // A strike under way lands on whatever is still there.
        if let Some((elapsed, mark)) = mind.strike {
            let now = elapsed + dt;
            mind.strike = Some((now, mark));
            if elapsed < stats.windup_secs && now >= stats.windup_secs {
                let mouth = next.position + Vec3::Y * stats.height * 0.75;
                if foe.kind == FoeKind::Spitter {
                    let at = match mark {
                        Mark::Hero(prey) => feet_of(prey).map(|feet| feet + Vec3::Y * 0.9),
                        Mark::Gate => Some(Vec3::new(next.position.x.clamp(-2.0, 2.0), 1.8, -0.4)),
                        Mark::Heart => Some(HEARTFIRE + Vec3::Y * 1.2),
                    };
                    if let Some(at) = at {
                        commands.spawn(
                            Missile::lobbed(MissileKind::Slush, mouth, at, tick).bundle(
                                None,
                                stats.damage,
                                1.4,
                                2.0,
                            ),
                        );
                    }
                } else {
                    land_strike(
                        foe.kind,
                        next,
                        mark,
                        &mut siege,
                        &mut heroes,
                        &mut herald,
                        tick,
                    );
                }
            }
            if now >= stats.windup_secs + 0.35 {
                mind.strike = None;
                mind.rests = stats.strike_secs - stats.windup_secs - 0.35;
            }
            next.act = Act::Strike;
            state.set_if_neq(next);
            continue;
        }

        mind.looks_in -= dt;
        if mind.looks_in <= 0.0 && !climbing {
            mind.looks_in = rng.random_range(0.2..0.35);
            let ranged = foe.kind == FoeKind::Spitter;
            mind.prey = standing
                .iter()
                .filter(|(_, feet)| feet.distance(next.position) < stats.sight)
                .filter(|(_, feet)| {
                    if ranged {
                        // It lobs, so it looks from above its head.
                        is_clear(
                            next.position + Vec3::Y * 2.2,
                            *feet + Vec3::Y * 1.5,
                            gate_stands,
                        )
                    } else {
                        is_walkable(next.position, *feet, gate_stands)
                    }
                })
                .min_by_key(|(_, feet)| FloatOrd(feet.distance(next.position)))
                .map(|(entity, _)| *entity);
        }
        let prey = mind.prey.and_then(|prey| Some((prey, feet_of(prey)?)));

        // What's close enough to strike?
        let gate_ahead = gate_stands && next.position.z < 0.0 && next.position.y < 1.0;
        let gate_reach = if foe.kind == FoeKind::Spitter {
            13.0
        } else {
            0.6 + stats.reach
        };
        let at_gate = gate_ahead
            && next.position.x.abs() < 3.6 + stats.reach.min(4.0)
            && -0.5 - next.position.z - stats.radius < gate_reach;
        let to_heart = next.position.distance(HEARTFIRE);
        let at_heart = next.position.y > TERRACE_TOP - 0.3
            && to_heart < HEARTFIRE_RADIUS + stats.radius + stats.reach.min(8.0) + 0.3;
        let in_reach = |feet: Vec3| {
            feet.xz().distance(next.position.xz()) < stats.reach + stats.radius
                && (feet.y - next.position.y).abs() < stats.height.max(1.4)
                || foe.kind == FoeKind::Spitter
        };
        let mark = match prey {
            Some((prey, feet)) if in_reach(feet) => Some((Mark::Hero(prey), feet)),
            None if at_heart => Some((Mark::Heart, HEARTFIRE)),
            None if at_gate => Some((Mark::Gate, Vec3::new(next.position.x, 0.0, 0.0))),
            _ => None,
        };
        let mut way = Vec3::ZERO;
        if let Some((mark, at)) = mark {
            next.yaw = turned(next.yaw, (at - next.position).xz(), 6.0 * dt);
            if mind.rests <= 0.0 {
                mind.strike = Some((0.0, mark));
                next.strikes = next.strikes.wrapping_add(1);
            }
        } else if let Some((_, feet)) = prey {
            way = feet - next.position;
        } else {
            let last = mind.route.len() - 1;
            let goal = mind.route[mind.leg];
            let near = if climbing || mind.leg == 0 { 0.25 } else { 0.9 };
            let left = if climbing {
                (goal.y - next.position.y).max(0.0)
            } else {
                goal.xz().distance(next.position.xz())
            };
            if left < near && mind.leg < last {
                mind.leg += 1;
            }
            // It strayed off its route after a hero: pick it up again where it can.
            if mind.looks_in > 0.19 && !climbing && mind.leg > 0 {
                let ahead = (mind.leg..=last)
                    .rev()
                    .find(|leg| is_walkable(next.position, mind.route[*leg], gate_stands));
                mind.leg = ahead.unwrap_or(mind.leg);
            }
            way = goal - next.position;
        }

        if climbing {
            next.act = Act::Climb;
            next.yaw = turned(next.yaw, Vec2::Y, 8.0 * dt);
            next.position.y += stats.speed * 0.55 * dt;
        } else {
            next.act = Act::Walk;
            let ahead = way.with_y(0.0).clamp_length_max(1.0);
            // The crest of the wall is the only step this high it takes.
            let over_crest = mind.leg == 2 && mind.route[1].y > WALL_TOP;
            let mut to = next.position + ahead * stats.speed * dt;
            to.x = to.x.clamp(
                -HALF_X + stats.radius.min(1.0),
                HALF_X - stats.radius.min(1.0),
            );
            let blocked =
                !over_crest && is_solid_for(to, ahead * stats.radius.min(1.0), gate_stands);
            if !blocked {
                next.position = to;
            } else if mark.is_none() {
                // Slide along whatever it is, towards the gateway.
                let aside = -next.position.x.signum() * stats.speed * 0.6 * dt;
                next.position.x += aside;
            }
            if ahead != Vec3::ZERO {
                next.yaw = turned(next.yaw, ahead.xz(), 5.0 * dt);
            }
        }
        state.set_if_neq(next);
    }
}

fn is_solid_for(to: Vec3, ahead: Vec3, gate: bool) -> bool {
    super::fortress::is_solid(to + ahead + Vec3::Y * 0.75, gate)
}

/// `state`'s strike hits what it was meant for, if that's still in reach.
#[allow(clippy::too_many_arguments)]
fn land_strike(
    kind: FoeKind,
    state: FoeState,
    mark: Mark,
    siege: &mut Siege,
    heroes: &mut Heroes,
    herald: &mut Herald,
    tick: Tick,
) {
    let stats = kind.stats();
    let ahead = Quat::from_rotation_y(state.yaw) * Vec3::NEG_Z;
    match mark {
        Mark::Gate => siege.hurt_gate(stats.damage * stats.siege, herald),
        Mark::Heart => siege.hurt_heart(stats.damage * stats.siege, herald),
        Mark::Hero(prey) => {
            // The big ones hit everyone in front of them.
            let sweeps = matches!(kind, FoeKind::Brute | FoeKind::Colossus);
            for (entity, hero, position, mut vitals, mut ledger, mut body) in heroes.iter_mut() {
                let gap = (position.0 - body_center(state.position)).with_y(0.0);
                let near = gap.length() < stats.reach + stats.radius + 0.6
                    && (position.0.y - state.position.y - 0.9).abs() < stats.height.max(1.4);
                let faced = gap.normalize_or(ahead).dot(ahead) > 0.2;
                if near && faced && (sweeps || entity == prey) {
                    let push = gap.normalize_or(ahead) * stats.damage * 0.22;
                    hurt_hero(
                        hero,
                        position.0,
                        &mut vitals,
                        &mut ledger,
                        &mut body,
                        stats.damage,
                        push,
                        tick,
                        herald,
                    );
                }
            }
        }
    }
    if kind == FoeKind::Colossus {
        herald.tell(Happening::Slam {
            at: state.position + ahead * 3.0,
        });
    }
}

/// Host only: take `damage` from a hero, and tell everyone.
#[allow(clippy::too_many_arguments)]
pub fn hurt_hero(
    hero: &Hero,
    at: Vec3,
    vitals: &mut Vitals,
    ledger: &mut Ledger,
    body: &mut super::body::HeroState,
    damage: f32,
    push: Vec3,
    tick: Tick,
    herald: &mut Herald,
) {
    if !vitals.is_up() || vitals.is_safe(tick) {
        return;
    }
    vitals.health = (vitals.health - damage).max(0.0);
    vitals.revival = 0.0;
    ledger.unhurt_secs = 0.0;
    body.knockback += push;
    herald.tell(Happening::HeroHurt {
        hero: hero.owner,
        at,
        damage,
    });
    if !vitals.is_up() {
        info!(
            "{} ({:?}) was knocked out defending the keep",
            hero.name, hero.owner
        );
        herald.tell(Happening::HeroDown {
            hero: hero.owner,
            at,
        });
    }
}

/// Keep foes from standing inside each other.
fn separate_foes(mut foes: Query<(&Foe, &mut FoeState, &Mind)>) {
    let mut pairs = foes.iter_combinations_mut::<2>();
    while let Some([(a, mut a_state, a_mind), (b, mut b_state, b_mind)]) = pairs.fetch_next() {
        let climbs = a_mind.leg == 1 || b_mind.leg == 1;
        if climbs || (a_state.position.y - b_state.position.y).abs() > 1.5 {
            continue;
        }
        let gap = b_state.position.xz() - a_state.position.xz();
        let room = (a.kind.stats().radius + b.kind.stats().radius) * 0.9;
        let overlap = room - gap.length();
        if overlap <= 0.0 {
            continue;
        }
        let way = gap.try_normalize().unwrap_or(Vec2::X);
        // The lighter one makes way. A few ticks apart is soon enough, and looks softer.
        let (la, lb) = (a.kind.stats().lightness, b.kind.stats().lightness);
        let push = way * overlap * 0.12;
        let (pa, pb) = (push * la / (la + lb), push * lb / (la + lb));
        for (state, by) in [(&mut a_state, -pa), (&mut b_state, pb)] {
            let to = state.position + Vec3::new(by.x, 0.0, by.y);
            if !super::fortress::is_solid(to + Vec3::Y * 0.75, false) && to.x.abs() < HALF_X - 0.5 {
                state.position = to;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every leg of every route can be walked once the gate is down, but the two over the wall.
    #[test]
    fn routes_lead_to_the_heartfire() {
        for aside in [-1.0, 0.0, 1.0] {
            let route = gate_route(aside);
            for leg in route.windows(2) {
                assert!(is_walkable(leg[0], leg[1], false), "{leg:?}");
            }
            for x in [-17.0, -6.0, 6.0, 17.0] {
                let route = wall_route(x, aside);
                for leg in route[2..].windows(2) {
                    assert!(is_walkable(leg[0], leg[1], true), "{leg:?}");
                }
            }
        }
    }

    #[test]
    fn a_foe_turns_the_short_way_and_only_so_far() {
        assert!((turned(0.0, Vec2::new(-1.0, 0.0), 10.0) - TAU / 4.0).abs() < 1e-4);
        assert!((turned(0.0, Vec2::new(-1.0, 0.0), 0.1) - 0.1).abs() < 1e-4);
        assert!((turned(0.3, Vec2::ZERO, 1.0) - 0.3).abs() < 1e-6);
    }
}
