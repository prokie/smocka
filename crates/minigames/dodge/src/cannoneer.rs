//! Cannoneers: whoever is knocked out takes over the free cannon nearest to where they went down,
//! and fires it at those still standing, so going out first isn't the end of the fun.
//!
//! They play with the controls they had: running moves a mark over the floor, and Jump fires at it.
//! Their cannonballs are like any other, with as much warning (see [`launcher`](super::launcher)).
//! A joiner predicts their own mark and reloading; the host alone fires.
//!
//! Every choice of hazards has them, even those without cannons that fire by themselves.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    ARENA_RADIUS, BALL_SPEED, CANNON_COUNT, CANNONS, CREW_FIRST_SHOT_AFTER, CREW_RELOAD, MARK_SPEED,
};
use super::dodge_input::DodgeInput;
use super::hazards::{Cannonball, cannon_position, difficulty, seconds_since};
use super::launcher::{Launcher, blend, spawn_hazard};
use super::round::{DodgeDirector, end_round};
use super::{DodgeSystems, PHASE};
use smocka_shared::minigames::countdown::{StartTick, countdown_ticks, has_started};
use smocka_shared::network::{Simulated, is_host};
use smocka_shared::players::{Player, local_peer_id};

/// A knocked-out player at their cannon. Set once at spawn, like
/// [`Dodger`](super::dodger::Dodger).
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Cannoneer {
    pub owner: PeerId,
    pub name: String,
    /// Colour index for [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
    /// Which cannon is theirs: see [`cannon_position`]. It no longer fires by itself.
    pub cannon: u8,
}

/// Where a [`Cannoneer`] aims, and when they can fire. Predicted by its own player, interpolated
/// for everyone else.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CannonAim {
    /// The point on the floor (x, z) their next cannonball flies over.
    pub mark: Vec2,
    /// The first tick they can fire again on.
    pub loaded_at: Tick,
}

impl CannonAim {
    /// The aim of a player taking over `cannon`, loaded on tick `loaded_at`: half way to the hub.
    fn taking_over(cannon: u8, loaded_at: Tick) -> Self {
        Self {
            mark: cannon_position(cannon) / 2.0,
            loaded_at,
        }
    }

    pub fn is_loaded(self, tick: Tick) -> bool {
        tick >= self.loaded_at
    }

    /// Which way it points from `cannon`, in radians from `+x` towards `+z`.
    pub fn direction_from(self, cannon: u8) -> f32 {
        (self.mark - cannon_position(cannon)).to_angle()
    }

    /// The aim after `dt` seconds with `input`, and whether it fires on `tick`, which takes
    /// `reload` ticks to do again. Holding Jump keeps firing. A pure function, so Lightyear can
    /// re-run it during rollback.
    fn step(self, input: DodgeInput, tick: Tick, reload: u32, dt: f32) -> (Self, bool) {
        let moved = self.mark + input.direction() * MARK_SPEED * dt;
        let fires = input.jump && self.is_loaded(tick);
        let aim = Self {
            mark: moved.clamp_length_max(ARENA_RADIUS),
            loaded_at: if fires {
                tick + reload as i32
            } else {
                self.loaded_at
            },
        };
        (aim, fires)
    }
}

impl Ease for CannonAim {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| CannonAim {
            mark: start.mark.lerp(end.mark, t),
            ..end
        })
    }
}

/// Puts knocked-out players at the cannons, and lets them fire.
pub struct CannoneerPlugin;

impl Plugin for CannoneerPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Cannoneer>().replicate();
        app.component::<CannonAim>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.add_systems(
            FixedUpdate,
            (
                aim_and_fire
                    .in_set(DodgeSystems::Launch)
                    .run_if(has_started),
                crew_cannons
                    .in_set(DodgeSystems::Finish)
                    // Nobody takes over a cannon in a round their knockout ended.
                    .after(end_round)
                    .run_if(is_host)
                    .run_if(resource_exists::<DodgeDirector>),
            )
                .run_if(in_state(PHASE)),
        );
        app.add_observer(log_new_cannoneer);
    }
}

/// Host only: give every player who has gone out a cannon, unless that ended the round or they've
/// left.
fn crew_cannons(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut director: ResMut<DodgeDirector>,
    crews: Query<&Cannoneer>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    if director.is_over() || !director.has_waiting() {
        return;
    }
    let mut taken: Vec<u8> = crews.iter().map(|crew| crew.cannon).collect();
    let loaded_at =
        timeline.tick() + countdown_ticks(CREW_FIRST_SHOT_AFTER, fixed.timestep()) as i32;
    for (dodger, spot) in director.take_waiting() {
        let Some((_, link)) = players.iter().find(|(player, _)| player.id == dodger.owner) else {
            continue;
        };
        let Some(cannon) = nearest_free_cannon(spot, &taken) else {
            continue;
        };
        taken.push(cannon);
        let owner = dodger.owner;
        commands.spawn((
            Cannoneer {
                owner,
                name: dodger.name,
                color: dodger.color,
                cannon,
            },
            CannonAim::taking_over(cannon, loaded_at),
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            PredictionTarget::to_clients(NetworkTarget::Single(owner)),
            // Not for the host either: see how dodgers are spawned.
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                [Some(owner), local_peer_id(&host)].into_iter().flatten(),
            )),
            // Despawned when its player's client disconnects, which frees the cannon.
            ControlledBy {
                owner: link.owner,
                lifetime: Lifetime::default(),
            },
        ));
    }
}

/// The cannon nearest to `spot` (x, z) that isn't `taken`.
fn nearest_free_cannon(spot: Vec2, taken: &[u8]) -> Option<u8> {
    let gap = |cannon: &u8| cannon_position(*cannon).distance_squared(spot);
    (0..CANNON_COUNT)
        .filter(|cannon| !taken.contains(cannon))
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

/// Logged on every peer, as with going out.
fn log_new_cannoneer(new: On<Add<Cannoneer>>, crews: Query<&Cannoneer>) {
    if let Ok(crew) = crews.get(new.entity) {
        info!(
            "{} ({:?}) takes over cannon {}",
            crew.name, crew.owner, crew.cannon
        );
    }
}

/// The cannoneers this peer simulates, and what each one's player is doing.
type SimulatedCannoneers<'w, 's> = Query<
    'w,
    's,
    (
        &'static Cannoneer,
        &'static mut CannonAim,
        Option<&'static ActionState<DodgeInput>>,
    ),
    Simulated,
>;

/// Runs on the host for every cannoneer, and on a joiner's machine for their own. Lightyear re-runs
/// it there during rollback, so only the host, which has a [`DodgeDirector`], fires a cannonball.
fn aim_and_fire(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    start: Single<&StartTick>,
    launcher: Option<Res<Launcher>>,
    director: Option<Res<DodgeDirector>>,
    mut crews: SimulatedCannoneers,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let dt = fixed.timestep().as_secs_f32();
    let in_ticks = |duration: Duration| countdown_ticks(duration, fixed.timestep());
    for (crew, mut aim, input) in &mut crews {
        let input = input.map(|input| input.0).unwrap_or_default();
        let (next, fires) = aim.step(input, tick, in_ticks(CREW_RELOAD), dt);
        aim.set_if_neq(next);
        if !fires || director.is_none() {
            continue;
        }
        // As hard to dodge as those the cannons fire by themselves right now.
        let elapsed = seconds_since(start.0, tick, fixed.timestep());
        let pace = launcher.as_ref().map_or(1.0, |launcher| launcher.pace());
        let hard = difficulty(elapsed * pace);
        let warning = Duration::from_secs_f32(blend(CANNONS.warning, hard));
        let ball = Cannonball {
            cannon: crew.cannon,
            direction: next.direction_from(crew.cannon),
            speed: blend(BALL_SPEED, hard),
            fires_at: tick + in_ticks(warning) as i32,
            fired_by: Some(crew.owner),
        };
        debug!("{} ({:?}) fires {ball:?}", crew.name, crew.owner);
        spawn_hazard(&mut commands, ball);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::input::native::ActionState;
    use lightyear::prelude::{Interpolated, LocalTimeline, PeerId, Tick};

    use super::{CannonAim, Cannoneer, aim_and_fire, nearest_free_cannon};
    use crate::config::{ARENA_RADIUS, CANNON_COUNT, CREW_RELOAD, MARK_SPEED};
    use crate::dodge_input::DodgeInput;
    use crate::hazards::{Cannonball, cannon_position};
    use crate::round::DodgeDirector;
    use smocka_shared::minigames::countdown::StartTick;

    const DT: f32 = 1.0 / 128.0;
    const RIGHT: DodgeInput = DodgeInput {
        run_x: smocka_shared::controls::AnalogAxis::FULL,
        run_y: smocka_shared::controls::AnalogAxis::ZERO,
        jump: false,
    };
    const FIRE: DodgeInput = DodgeInput {
        run_x: smocka_shared::controls::AnalogAxis::ZERO,
        run_y: smocka_shared::controls::AnalogAxis::ZERO,
        jump: true,
    };

    #[test]
    fn everyone_gets_the_nearest_cannon_nobody_has() {
        for cannon in 0..CANNON_COUNT {
            let beside = cannon_position(cannon) * 0.7;
            assert_eq!(nearest_free_cannon(beside, &[]), Some(cannon));
            let next = nearest_free_cannon(beside, &[cannon]).unwrap();
            let apart = (i16::from(next) - i16::from(cannon)).rem_euclid(8);
            assert!(apart == 1 || apart == 7, "{next} is beside {cannon}");
        }
        let all: Vec<u8> = (0..CANNON_COUNT).collect();
        assert_eq!(nearest_free_cannon(Vec2::ZERO, &all), None);
    }

    #[test]
    fn the_mark_moves_like_running_and_stays_in_the_arena() {
        let aim = CannonAim::taking_over(0, Tick(0));
        assert!(aim.mark.length() < ARENA_RADIUS);
        let straight = (-cannon_position(0)).to_angle();
        assert!((aim.direction_from(0) - straight).abs() < 1e-4);

        let (moved, fired) = aim.step(RIGHT, Tick(0), 10, 0.1);
        assert!(!fired);
        assert!((moved.mark - aim.mark).distance(Vec2::X * MARK_SPEED * 0.1) < 1e-4);
        let far = (0..1000).fold(aim, |aim, _| aim.step(RIGHT, Tick(0), 10, DT).0);
        assert!((far.mark.length() - ARENA_RADIUS).abs() < 1e-3);
    }

    #[test]
    fn firing_takes_a_loaded_cannon_and_empties_it() {
        let aim = CannonAim::taking_over(0, Tick(100));
        assert_eq!(aim.step(FIRE, Tick(99), 50, DT), (aim, false));
        let (fired, fires) = aim.step(FIRE, Tick(100), 50, DT);
        assert!(fires);
        assert_eq!(fired.loaded_at, Tick(150));
        // Held down, it fires again as soon as it's loaded.
        assert!(!fired.step(FIRE, Tick(149), 50, DT).1);
        assert!(fired.step(FIRE, Tick(150), 50, DT).1);
    }

    /// One who fires, on a peer that decides (`host`) or only predicts, and one it interpolates.
    fn after_firing(host: bool) -> World {
        let mut world = World::new();
        world.init_resource::<LocalTimeline>();
        world.insert_resource(Time::<Fixed>::from_hz(128.0));
        world.spawn(StartTick(Tick(0)));
        if host {
            world.init_resource::<DodgeDirector>();
        }
        let crew = |cannon: u8| {
            (
                Cannoneer {
                    owner: PeerId::Netcode(u64::from(cannon)),
                    name: String::new(),
                    color: cannon,
                    cannon,
                },
                CannonAim::taking_over(cannon, Tick(0)),
                ActionState(FIRE),
            )
        };
        world.spawn(crew(3));
        world.spawn((crew(4), Interpolated));
        for _ in 0..2 {
            world.run_system_once(aim_and_fire).unwrap();
        }
        world
    }

    #[test]
    fn only_the_host_fires_but_a_joiner_sees_their_own_reload() {
        let mut host = after_firing(true);
        let mut balls = host.query::<&Cannonball>();
        let balls: Vec<Cannonball> = balls.iter(&host).copied().collect();
        assert_eq!(balls.len(), 1, "one shot, not another until it's loaded");
        assert_eq!(balls[0].fired_by, Some(PeerId::Netcode(3)));
        assert_eq!(balls[0].cannon, 3);
        assert!(balls[0].fires_at > Tick(100), "with a warning");

        let mut joiner = after_firing(false);
        assert_eq!(joiner.query::<&Cannonball>().iter(&joiner).count(), 0);
        let mut crews = joiner.query::<(&Cannoneer, &CannonAim)>();
        for (crew, aim) in crews.iter(&joiner) {
            let reload = Tick(0) + (CREW_RELOAD.as_secs_f32() * 128.0) as i32;
            let expected = if crew.cannon == 3 { reload } else { Tick(0) };
            assert_eq!(aim.loaded_at, expected);
        }
    }
}
