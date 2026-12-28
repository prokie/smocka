//! Cushion throwers: whoever is shoved out sits down beside the ring and throws seat cushions at
//! those still in it, as the crowd does after an upset in real sumo (*zabuton*). A cushion nudges
//! everyone near where it lands away from there, so going out first isn't the end of the fun.
//!
//! They play with the controls they had: moving moves a mark over the ring, and the Sumo Charge
//! throws at it. Everyone sees where a cushion is about to land. A joiner predicts their own mark;
//! the host alone throws. But a cushion says where and when it lands well before it does, so every
//! peer predicts its shove along with the wrestlers.

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    CUSHION_FLIGHT, CUSHION_KEPT_FOR, CUSHION_REACH, CUSHION_RELOAD, CUSHION_SHOVE,
    FIRST_CUSHION_AFTER, INITIAL_RADIUS, MARK_SPEED, SEAT_ROWS, SEAT_SIDE,
};
use super::round::{SumoDirector, SumoPlatform, end_or_advance_round};
use super::sumo_input::SumoInput;
use super::wrestler::{SumoWrestler, SumoWrestlerState};
use super::{PHASE, SumoSystems};
use smocka_shared::minigames::countdown::{StartTick, countdown_ticks};
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};

/// How many can sit beside the ring: everyone but one.
pub const SEATS: u8 = 2 * SEAT_ROWS.len() as u8;

/// A shoved-out player beside the ring, until the next round. Set once at spawn, like
/// [`SumoWrestler`].
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CushionThrower {
    pub owner: PeerId,
    pub name: String,
    /// Index into [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
    /// Where they sit: see [`seat_position`].
    pub seat: u8,
}

/// Where a [`CushionThrower`] aims, and when they can throw. Predicted by its own player,
/// interpolated for everyone else.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CushionAim {
    /// Where in the ring their next cushion lands.
    pub mark: Vec2,
    /// The first tick they can throw again on.
    pub ready_at: Tick,
}

impl CushionAim {
    /// The aim of a player sitting down on `seat`, who can throw from tick `ready_at`.
    fn sitting_down(seat: u8, ready_at: Tick) -> Self {
        Self {
            mark: seat_position(seat) / 2.0,
            ready_at,
        }
    }

    pub fn is_ready(self, tick: Tick) -> bool {
        tick >= self.ready_at
    }

    /// The aim after `dt` seconds with `input`, and whether it throws on `tick`, if it `may_throw`
    /// at all. It takes `reload` ticks to do again. A pure function, so Lightyear can re-run it
    /// during rollback.
    fn step(
        self,
        input: SumoInput,
        tick: Tick,
        may_throw: bool,
        reload: u32,
        dt: f32,
    ) -> (Self, bool) {
        let throws = may_throw && input.dash && self.is_ready(tick);
        let moved = self.mark + input.direction() * MARK_SPEED * dt;
        let aim = Self {
            mark: moved.clamp_length_max(INITIAL_RADIUS),
            ready_at: if throws {
                tick + reload as i32
            } else {
                self.ready_at
            },
        };
        (aim, throws)
    }
}

impl Ease for CushionAim {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| CushionAim {
            mark: start.mark.lerp(end.mark, t),
            ..end
        })
    }
}

/// A cushion in the air, or just landed.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Cushion {
    pub thrown_by: PeerId,
    /// Its thrower's colour.
    pub color: u8,
    /// Its thrower's seat.
    pub seat: u8,
    /// Where in the ring it lands.
    pub target: Vec2,
    pub lands_at: Tick,
}

impl Cushion {
    /// The knockback it gives a wrestler at `position` as it lands, if they're near enough: away
    /// from where it lands, and harder the nearer they are.
    pub fn shove(self, position: Vec2) -> Option<Vec2> {
        let away = position - self.target;
        let distance = away.length();
        if distance >= CUSHION_REACH {
            return None;
        }
        // Right on top of them, it pushes them the way it flew.
        let flight = (self.target - seat_position(self.seat)).normalize_or(Vec2::X);
        let direction = away.normalize_or(flight);
        let (near, far) = CUSHION_SHOVE;
        Some(direction * near.lerp(far, distance / CUSHION_REACH))
    }
}

/// Where `seat` is beside the ring: rows of them to its left and right, where there's room on the
/// screen.
pub fn seat_position(seat: u8) -> Vec2 {
    let row = SEAT_ROWS[usize::from(seat / 2) % SEAT_ROWS.len()];
    let side = if seat.is_multiple_of(2) { -1.0 } else { 1.0 };
    Vec2::new(side * SEAT_SIDE, row)
}

/// Seats shoved-out players beside the ring, and lets them throw.
pub struct CushionPlugin;

impl Plugin for CushionPlugin {
    fn build(&self, app: &mut App) {
        app.component::<CushionThrower>().replicate();
        app.component::<CushionAim>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Cushion>().replicate();
        app.add_systems(
            FixedUpdate,
            (
                (aim_and_throw, land_cushions)
                    .chain()
                    .in_set(SumoSystems::Throw),
                (clear_ringside, seat_throwers)
                    .chain()
                    .in_set(SumoSystems::Finish)
                    // Nobody sits down in a round that their going out ended.
                    .after(end_or_advance_round)
                    .run_if(is_host)
                    .run_if(resource_exists::<SumoDirector>),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: seat everyone who has gone out, unless that ended the round or they've left.
fn seat_throwers(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut director: ResMut<SumoDirector>,
    throwers: Query<&CushionThrower>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    if !director.is_round_on() || !director.has_waiting() {
        return;
    }
    let mut taken: Vec<u8> = throwers.iter().map(|thrower| thrower.seat).collect();
    let ready_at = timeline.tick() + countdown_ticks(FIRST_CUSHION_AFTER, fixed.timestep()) as i32;
    for (wrestler, spot) in director.take_waiting() {
        let owner = wrestler.owner;
        let Some((_, link)) = players.iter().find(|(player, _)| player.id == owner) else {
            continue;
        };
        let Some(seat) = nearest_free_seat(spot, &taken) else {
            continue;
        };
        taken.push(seat);
        debug!("{} ({owner:?}) sits down on seat {seat}", wrestler.name);
        commands.spawn((
            CushionThrower {
                owner,
                name: wrestler.name,
                color: wrestler.color,
                seat,
            },
            CushionAim::sitting_down(seat, ready_at),
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            PredictionTarget::to_clients(NetworkTarget::Single(owner)),
            // Not for the host either, which has the real one.
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                [Some(owner), local_peer_id(&host)].into_iter().flatten(),
            )),
            // Despawned when its player's client disconnects, which frees the seat.
            ControlledBy {
                owner: link.owner,
                lifetime: Lifetime::default(),
            },
        ));
    }
}

/// The seat nearest to `spot` that isn't `taken`.
fn nearest_free_seat(spot: Vec2, taken: &[u8]) -> Option<u8> {
    let gap = |seat: &u8| seat_position(*seat).distance_squared(spot);
    (0..SEATS)
        .filter(|seat| !taken.contains(seat))
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

/// Host only: take away cushions a while after they land, and everything beside the ring once a
/// new round has everyone back in it.
fn clear_ringside(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    director: Res<SumoDirector>,
    throwers: Query<Entity, With<CushionThrower>>,
    cushions: Query<(Entity, &Cushion)>,
    mut commands: Commands,
) {
    let new_round = director.is_everyone_in();
    let kept_for = countdown_ticks(CUSHION_KEPT_FOR, fixed.timestep()) as i32;
    let spent = cushions
        .iter()
        .filter(|(_, cushion)| new_round || timeline.tick() - cushion.lands_at > kept_for)
        .map(|(entity, _)| entity);
    for entity in spent.chain(throwers.iter().filter(|_| new_round)) {
        commands.entity(entity).despawn();
    }
}

/// The throwers this peer simulates, and what each one's player is doing.
type SimulatedThrowers<'w, 's> = Query<
    'w,
    's,
    (
        &'static CushionThrower,
        &'static mut CushionAim,
        Option<&'static ActionState<SumoInput>>,
    ),
    Without<Interpolated>,
>;

/// Runs on the host for every thrower, and on a joiner's machine for their own. Lightyear re-runs
/// it there during rollback, so only the host, which has a [`SumoDirector`], throws a cushion.
fn aim_and_throw(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    round: Option<Single<(&StartTick, &SumoPlatform)>>,
    director: Option<Res<SumoDirector>>,
    mut throwers: SimulatedThrowers,
    mut commands: Commands,
) {
    let Some(round) = round else {
        return;
    };
    let (start, platform) = *round;
    let tick = timeline.tick();
    // Not once somebody has won the round.
    let may_throw = start.has_started(tick) && platform.round_note.is_none();
    let reload = countdown_ticks(CUSHION_RELOAD, fixed.timestep());
    let dt = fixed.timestep().as_secs_f32();
    for (thrower, mut aim, input) in &mut throwers {
        let input = input.map(|input| input.0).unwrap_or_default();
        let (next, throws) = aim.step(input, tick, may_throw, reload, dt);
        aim.set_if_neq(next);
        if !throws || director.is_none() {
            continue;
        }
        let cushion = Cushion {
            thrown_by: thrower.owner,
            color: thrower.color,
            seat: thrower.seat,
            target: next.mark,
            lands_at: tick + countdown_ticks(CUSHION_FLIGHT, fixed.timestep()) as i32,
        };
        debug!("{} throws {cushion:?}", thrower.name);
        commands.spawn((
            cushion,
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
}

/// Shove the wrestlers near a cushion as it lands. Every peer runs it for the wrestlers it
/// predicts, also during rollback, so it only reads the tick, the cushions and the wrestlers. The
/// host remembers who threw it.
fn land_cushions(
    timeline: Res<LocalTimeline>,
    cushions: Query<&Cushion>,
    mut wrestlers: Query<(&SumoWrestler, &mut SumoWrestlerState), Without<Interpolated>>,
    mut director: Option<ResMut<SumoDirector>>,
) {
    let tick = timeline.tick();
    let mut landing: Vec<&Cushion> = cushions
        .iter()
        .filter(|cushion| cushion.lands_at == tick)
        .collect();
    // In the same order on every peer, for the same sum down to the last bit.
    landing.sort_unstable_by_key(|cushion| cushion.seat);
    for cushion in landing {
        for (wrestler, mut state) in &mut wrestlers {
            let Some(shove) = cushion.shove(state.position) else {
                continue;
            };
            state.knockback += shove;
            if let Some(director) = director.as_deref_mut() {
                director.record_shove(cushion.thrown_by, wrestler.owner, tick);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::input::native::ActionState;
    use lightyear::prelude::{Interpolated, LocalTimeline, PeerId, Tick};

    use super::{
        Cushion, CushionAim, CushionThrower, SEATS, aim_and_throw, land_cushions,
        nearest_free_seat, seat_position,
    };
    use crate::config::{CUSHION_REACH, INITIAL_RADIUS, MARK_SPEED, MAX_PLAYERS, WRESTLER_RADIUS};
    use crate::round::{SumoDirector, SumoPlatform};
    use crate::sumo_input::SumoInput;
    use crate::wrestler::{SumoWrestler, SumoWrestlerState, step_wrestler};
    use smocka_shared::minigames::countdown::StartTick;

    const DT: f32 = 1.0 / 128.0;

    fn throwing() -> SumoInput {
        SumoInput::from_actions(false, false, false, false, true)
    }

    fn cushion(target: Vec2, lands_at: Tick) -> Cushion {
        Cushion {
            thrown_by: PeerId::Netcode(3),
            color: 2,
            seat: 0,
            target,
            lands_at,
        }
    }

    #[test]
    fn everyone_who_can_be_out_gets_a_seat_of_their_own_clear_of_the_ring() {
        assert!(usize::from(SEATS) >= MAX_PLAYERS - 1);
        let mut taken = Vec::new();
        while let Some(seat) = nearest_free_seat(Vec2::new(-150.0, 20.0), &taken) {
            let clear = seat_position(seat).length() - INITIAL_RADIUS;
            assert!(clear > 2.0 * WRESTLER_RADIUS, "seat {seat}: {clear}");
            for &other in &taken {
                let gap = seat_position(seat).distance(seat_position(other));
                assert!(gap > 3.0 * WRESTLER_RADIUS, "{seat} and {other}: {gap}");
            }
            taken.push(seat);
        }
        assert_eq!(taken.len(), usize::from(SEATS));
        assert!(seat_position(taken[0]).x < 0.0, "on the side they fell");
    }

    #[test]
    fn the_mark_moves_like_a_wrestler_and_stays_in_the_ring() {
        let aim = CushionAim::sitting_down(0, Tick(0));
        let right = SumoInput::from_actions(false, false, false, true, false);
        let (moved, threw) = aim.step(right, Tick(0), true, 10, 0.1);
        assert!(!threw);
        let expected = aim.mark + Vec2::X * MARK_SPEED * 0.1;
        assert!(moved.mark.distance(expected) < 1e-3);
        let far = (0..1000).fold(aim, |aim, _| aim.step(right, Tick(0), true, 10, DT).0);
        assert!((far.mark.length() - INITIAL_RADIUS).abs() < 1e-2);
    }

    #[test]
    fn throwing_takes_a_cushion_and_a_round_to_throw_it_in() {
        let aim = CushionAim::sitting_down(0, Tick(100));
        assert_eq!(
            aim.step(throwing(), Tick(99), true, 50, DT),
            (aim, false),
            "too soon"
        );
        assert_eq!(
            aim.step(throwing(), Tick(100), false, 50, DT),
            (aim, false),
            "the round is over"
        );
        let (thrown, throws) = aim.step(throwing(), Tick(100), true, 50, DT);
        assert!(throws);
        assert!(!thrown.step(throwing(), Tick(149), true, 50, DT).1);
        assert!(thrown.step(throwing(), Tick(150), true, 50, DT).1);
    }

    #[test]
    fn a_cushion_shoves_away_from_where_it_lands_and_harder_up_close() {
        let landed = cushion(Vec2::new(50.0, 0.0), Tick(0));
        let near = landed.shove(Vec2::new(55.0, 0.0)).unwrap();
        let far = landed
            .shove(Vec2::new(50.0 - CUSHION_REACH * 0.9, 0.0))
            .unwrap();
        assert!(near.x > 0.0 && far.x < 0.0);
        assert!(near.length() > far.length() && far.length() > 0.0);
        assert_eq!(landed.shove(Vec2::new(50.0, CUSHION_REACH)), None);
        // Seat 0 is on the left.
        assert!(landed.shove(landed.target).unwrap().x > 0.0);
    }

    /// Enough to finish off someone at the edge who does nothing, but not from the middle.
    #[test]
    fn a_cushion_alone_only_takes_out_those_at_the_edge() {
        let slides_to = |x: f32| {
            let landed = cushion(Vec2::new(x - 1.0, 0.0), Tick(0));
            let mut state = SumoWrestlerState::standing(Vec2::new(x, 0.0), 0.0);
            state.knockback += landed.shove(state.position).unwrap();
            for _ in 0..256 {
                state = step_wrestler(state, SumoInput::default(), DT);
            }
            state.position.x
        };
        assert!(slides_to(INITIAL_RADIUS - WRESTLER_RADIUS) > INITIAL_RADIUS);
        let slide = slides_to(0.0);
        assert!((WRESTLER_RADIUS..3.0 * WRESTLER_RADIUS).contains(&slide));
    }

    fn world(tick: i32, round_note: Option<String>) -> World {
        let mut world = World::new();
        let mut timeline = LocalTimeline::default();
        timeline.apply_delta(tick);
        world.insert_resource(timeline);
        world.insert_resource(Time::<Fixed>::from_duration(Duration::from_nanos(
            7_812_500,
        )));
        world.spawn((
            StartTick(Tick(0)),
            SumoPlatform {
                round_note,
                ..SumoPlatform::default()
            },
        ));
        world
    }

    /// How many cushions fly after someone tries to throw for two ticks.
    fn thrown(world: &mut World) -> usize {
        world.spawn((
            CushionThrower {
                owner: PeerId::Netcode(3),
                name: "Cy".into(),
                color: 2,
                seat: 1,
            },
            CushionAim::sitting_down(1, Tick(0)),
            ActionState(throwing()),
        ));
        for _ in 0..2 {
            world.run_system_once(aim_and_throw).unwrap();
        }
        world.query::<&Cushion>().iter(world).count()
    }

    #[test]
    fn only_the_host_throws_and_only_while_the_round_is_on() {
        let mut host = world(10, None);
        host.init_resource::<SumoDirector>();
        assert_eq!(thrown(&mut host), 1, "one, not another until it's ready");

        let mut between_rounds = world(10, Some("Ada wins Round 1!".into()));
        between_rounds.init_resource::<SumoDirector>();
        assert_eq!(thrown(&mut between_rounds), 0);

        let mut joiner = world(10, None);
        assert_eq!(thrown(&mut joiner), 0);
        let aim = joiner.query::<&CushionAim>().single(&joiner).unwrap();
        assert!(!aim.is_ready(Tick(11)), "but sees their own reload");
    }

    #[test]
    fn a_landing_cushion_shoves_once_and_its_thrower_gets_the_credit() {
        let mut world = world(10, None);
        world.init_resource::<SumoDirector>();
        let wrestler = |id: u64| {
            (
                SumoWrestler {
                    owner: PeerId::Netcode(id),
                    name: String::new(),
                    color: 0,
                },
                SumoWrestlerState::standing(Vec2::new(10.0, 0.0), 0.0),
            )
        };
        let ada = world.spawn(wrestler(1)).id();
        let watched = world.spawn((wrestler(2), Interpolated)).id();
        world.spawn(cushion(Vec2::ZERO, Tick(11)));
        for expected in [false, true, true] {
            world.run_system_once(land_cushions).unwrap();
            let shoved = world.get::<SumoWrestlerState>(ada).unwrap().knockback.x > 0.0;
            assert_eq!(shoved, expected);
            world.resource_mut::<LocalTimeline>().apply_delta(1);
        }
        let shove = cushion(Vec2::ZERO, Tick(11)).shove(Vec2::X * 10.0).unwrap();
        let after = world.get::<SumoWrestlerState>(ada).unwrap().knockback;
        assert_eq!(after, shove, "just once");
        let other = world.get::<SumoWrestlerState>(watched).unwrap();
        assert_eq!(other.knockback, Vec2::ZERO);

        let by = world.resource::<SumoDirector>().shoved_out_by(
            PeerId::Netcode(1),
            Tick(20),
            Duration::from_nanos(7_812_500),
        );
        assert_eq!(by, Some(PeerId::Netcode(3)));
    }
}
