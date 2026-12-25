//! Running, jumping and bumping: dodgers speed up quickly on the ground and steer less in the air,
//! stay between the hub and the rim, and push apart instead of standing inside each other.

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::config::{
    AIR_ACCELERATION, ARENA_RADIUS, GRAVITY, GROUND_ACCELERATION, HUB_RADIUS, JUMP_SPEED,
    PLAYER_RADIUS, RUN_SPEED, TURN_RATE,
};
use super::dodge_input::DodgeInput;
use super::dodger::{Dodger, DodgerState, Hearts};
use super::{DodgeSystems, PHASE};
use crate::minigames::countdown::has_started;
use crate::minigames::shootout::gunner::normalize_angle;

/// Separation passes per tick: resolves chains of dodgers pushed against each other or the rim.
const SEPARATION_PASSES: usize = 3;

/// Moves the dodgers each tick and keeps them from overlapping each other.
pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (move_dodgers, separate_dodgers)
                .chain()
                .in_set(DodgeSystems::Move)
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

/// The dodgers this peer simulates, and what each one's player is doing.
type SimulatedDodgers<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut DodgerState,
        &'static Hearts,
        Option<&'static ActionState<DodgeInput>>,
    ),
    Without<Interpolated>,
>;

/// Runs on the host for every dodger, and on each player's machine for their own (the one it
/// predicts). Everyone else's is interpolated there, so it's left alone. A dodger with no input
/// yet stands still, as does one a joiner predicts is out until the host says so. Lightyear re-runs
/// it during rollback, so it only reads the input and the state.
fn move_dodgers(time: Res<Time>, mut dodgers: SimulatedDodgers) {
    for (mut state, hearts, input) in &mut dodgers {
        let input = input
            .filter(|_| hearts.left > 0)
            .map(|input| input.0)
            .unwrap_or_default();
        let next = step(*state, input, time.delta_secs());
        state.set_if_neq(next);
    }
}

/// The dodger's state after `dt` seconds of running and jumping with `input`. A pure function, so
/// Lightyear can re-run it during rollback.
pub fn step(state: DodgerState, input: DodgeInput, dt: f32) -> DodgerState {
    let grounded = state.on_ground();
    let direction = input.direction();
    let acceleration = if grounded {
        GROUND_ACCELERATION
    } else {
        AIR_ACCELERATION
    };
    let mut running = state
        .velocity
        .xz()
        .move_towards(direction * RUN_SPEED, acceleration * dt);

    let jumping = grounded && input.jump && state.jump_ready;
    let mut rising = if jumping {
        JUMP_SPEED
    } else if grounded {
        0.0
    } else {
        state.velocity.y - GRAVITY * dt
    };

    let wanted = state.ground() + running * dt;
    let ground = keep_in_arena(wanted);
    if ground != wanted {
        // Slide along what it ran into.
        running = (ground - state.ground()) / dt;
    }
    let mut height = state.position.y + rising * dt;
    if height <= 0.0 && rising <= 0.0 {
        (height, rising) = (0.0, 0.0);
    }
    DodgerState {
        position: Vec3::new(ground.x, height, ground.y),
        velocity: Vec3::new(running.x, rising, running.y),
        facing: turn_towards(state.facing, direction, TURN_RATE * dt),
        // Let go in the air and pressed again, it jumps on landing.
        jump_ready: !jumping && (state.jump_ready || !input.jump),
    }
}

/// `facing` turned the short way towards `direction`, by at most `turn`. Without a direction it
/// stays.
fn turn_towards(facing: f32, direction: Vec2, turn: f32) -> f32 {
    if direction == Vec2::ZERO {
        return facing;
    }
    let left = normalize_angle(direction.to_angle() - facing);
    normalize_angle(facing + left.clamp(-turn, turn))
}

/// The nearest place to `ground` (x, z) where a dodger fits: inside the rim and out of the hub.
pub fn keep_in_arena(ground: Vec2) -> Vec2 {
    const NEAREST: f32 = HUB_RADIUS + PLAYER_RADIUS;
    const FURTHEST: f32 = ARENA_RADIUS - PLAYER_RADIUS;
    let distance = ground.length();
    if (NEAREST..=FURTHEST).contains(&distance) {
        return ground;
    }
    ground.try_normalize().unwrap_or(Vec2::X) * distance.clamp(NEAREST, FURTHEST)
}

/// Push overlapping dodgers apart so players can't stand inside each other.
///
/// On the host every dodger is simulated, so touching pairs share the push equally in a
/// deterministic order by [`Dodger::owner`]. On a joiner only this player's own dodger is
/// simulated while everyone else's is [`Interpolated`], so the local dodger is pushed out of
/// other dodgers without modifying interpolated components.
fn separate_dodgers(
    mut simulated: Query<(Entity, &Dodger, &mut DodgerState), Without<Interpolated>>,
    interpolated: Query<&DodgerState, With<Interpolated>>,
) {
    let mut order: Vec<(PeerId, Entity)> = simulated
        .iter()
        .map(|(entity, dodger, _)| (dodger.owner, entity))
        .collect();
    order.sort_by_key(|(owner, _)| *owner);
    let others: Vec<Vec3> = interpolated.iter().map(|state| state.position).collect();

    for _ in 0..SEPARATION_PASSES {
        for (index, &(_, first)) in order.iter().enumerate() {
            for &(_, second) in &order[index + 1..] {
                let Ok([(_, _, mut a), (_, _, mut b)]) = simulated.get_many_mut([first, second])
                else {
                    continue;
                };
                if let Some(push) = overlap(a.position, b.position) {
                    let (ground_a, ground_b) = (a.ground(), b.ground());
                    move_over_floor(&mut a, keep_in_arena(ground_a - push * 0.5));
                    move_over_floor(&mut b, keep_in_arena(ground_b + push * 0.5));
                }
            }
        }
        if others.is_empty() {
            continue;
        }
        for (_, _, mut state) in &mut simulated {
            for &other in &others {
                if let Some(push) = overlap(other, state.position) {
                    let ground = keep_in_arena(state.ground() + push);
                    move_over_floor(&mut state, ground);
                }
            }
        }
    }
}

/// Move a dodger to `ground` (x, z) at the height it's at.
fn move_over_floor(state: &mut DodgerState, ground: Vec2) {
    state.position.x = ground.x;
    state.position.z = ground.y;
}

/// Vertical separation required to clear another dodger in mid-air (a full jump peaks at ~1.44 m,
/// slightly under [`PLAYER_HEIGHT`]).
const JUMP_OVER_HEIGHT: f32 = 1.2;

/// How far (x, z) a dodger at `b` must move to stop overlapping one at `a`, or `None` if they
/// don't touch. One can jump over another.
fn overlap(a: Vec3, b: Vec3) -> Option<Vec2> {
    if (a.y - b.y).abs() >= JUMP_OVER_HEIGHT {
        return None;
    }
    let gap = b.xz() - a.xz();
    let distance = gap.length();
    let apart = 2.0 * PLAYER_RADIUS;
    (distance < apart).then(|| gap.try_normalize().unwrap_or(Vec2::X) * (apart - distance))
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{Interpolated, PeerId};

    use super::{keep_in_arena, overlap, separate_dodgers, step};
    use crate::minigames::dodge::config::{
        ARENA_RADIUS, HUB_RADIUS, PLAYER_HEIGHT, PLAYER_RADIUS, RUN_SPEED,
    };
    use crate::minigames::dodge::dodge_input::DodgeInput;
    use crate::minigames::dodge::dodger::{Dodger, DodgerState};

    const DT: f32 = 1.0 / 128.0;

    fn run(mut state: DodgerState, input: DodgeInput, seconds: f32) -> DodgerState {
        for _ in 0..(seconds / DT) as u32 {
            state = step(state, input, DT);
        }
        state
    }

    fn at(x: f32, z: f32) -> DodgerState {
        DodgerState::standing_at(Vec2::new(x, z))
    }

    const RIGHT: DodgeInput = DodgeInput {
        run_x: crate::controls::AnalogAxis::FULL,
        run_y: crate::controls::AnalogAxis::ZERO,
        jump: false,
    };
    const JUMP: DodgeInput = DodgeInput {
        run_x: crate::controls::AnalogAxis::ZERO,
        run_y: crate::controls::AnalogAxis::ZERO,
        jump: true,
    };

    #[test]
    fn runs_up_to_speed_and_stops() {
        let running = run(at(-4.0, 4.0), RIGHT, 0.5);
        assert!((running.velocity.x - RUN_SPEED).abs() < 1e-3, "{running:?}");
        assert!(running.position.x > -4.0 + 0.4 * RUN_SPEED);
        assert!(Vec2::from_angle(running.facing).distance(Vec2::X) < 1e-3);
        let stopped = run(running, DodgeInput::default(), 0.3);
        assert_eq!(stopped.velocity, Vec3::ZERO);
    }

    #[test]
    fn a_dodger_doing_nothing_does_not_change() {
        let state = at(3.0, 4.0);
        assert_eq!(step(state, DodgeInput::default(), DT), state);
    }

    #[test]
    fn jumps_well_over_a_metre_and_lands_where_it_started() {
        let mut state = at(3.0, 4.0);
        let (mut highest, mut ticks) = (0.0_f32, 0);
        loop {
            state = step(state, JUMP, DT);
            highest = highest.max(state.position.y);
            ticks += 1;
            if state.on_ground() {
                break;
            }
        }
        assert!((1.3..1.6).contains(&highest), "{highest}");
        assert!((0.7..0.8).contains(&(ticks as f32 * DT)), "{ticks} ticks");
        assert_eq!(state.position, at(3.0, 4.0).position);
    }

    #[test]
    fn holding_jump_jumps_once_and_pressing_again_in_the_air_jumps_on_landing() {
        let in_air = run(at(3.0, 4.0), JUMP, 0.3);
        assert!(!in_air.on_ground());
        let landed = run(in_air, JUMP, 1.0);
        assert!(landed.on_ground(), "{landed:?}");

        let let_go = step(in_air, DodgeInput::default(), DT);
        let again = run(let_go, JUMP, 0.6);
        assert!(!again.on_ground(), "{again:?}");
    }

    #[test]
    fn stays_between_the_hub_and_the_rim() {
        let at_rim = run(at(0.0, 4.0), RIGHT, 3.0);
        assert!(at_rim.position.xz().length() <= ARENA_RADIUS - PLAYER_RADIUS + 1e-3);
        // It slides along the rim, ever slower, to the far right.
        assert!(at_rim.velocity.length() < RUN_SPEED / 4.0, "{at_rim:?}");
        let further = run(at_rim, RIGHT, 3.0);
        assert!(further.position.z.abs() < 0.3, "{further:?}");

        let at_hub = run(at(-4.0, 0.0), RIGHT, 3.0);
        assert!(at_hub.position.x <= -(HUB_RADIUS + PLAYER_RADIUS) + 1e-3);
        assert!(keep_in_arena(Vec2::ZERO).length() > HUB_RADIUS);
    }

    #[test]
    fn slides_round_the_hub() {
        let past = run(at(-4.0, 0.8), RIGHT, 3.0);
        assert!(past.position.x > HUB_RADIUS, "{past:?}");
    }

    #[test]
    fn a_dodger_can_jump_over_another() {
        let floor = Vec3::new(3.0, 0.0, 0.0);
        assert_eq!(overlap(floor, floor + Vec3::X), None);
        assert_eq!(overlap(floor, floor + Vec3::Y * PLAYER_HEIGHT), None);
        let mut jumper = at(3.0, 0.0);
        let mut apex = 0.0_f32;
        for _ in 0..80 {
            jumper = step(jumper, JUMP, DT);
            apex = apex.max(jumper.position.y);
        }
        assert_eq!(overlap(floor, Vec3::new(3.0, apex, 0.0)), None);
        let push = overlap(floor, floor + Vec3::X * PLAYER_RADIUS).unwrap();
        assert!(push.distance(Vec2::X * PLAYER_RADIUS) < 1e-5);
    }

    fn separated(world: &mut World, dodgers: [Entity; 2]) -> [DodgerState; 2] {
        world.run_system_once(separate_dodgers).unwrap();
        dodgers.map(|entity| *world.get::<DodgerState>(entity).unwrap())
    }

    fn dodger(id: u64) -> Dodger {
        Dodger {
            owner: PeerId::Netcode(id),
            name: String::new(),
            color: 0,
        }
    }

    #[test]
    fn the_host_pushes_both_apart_and_a_joiner_only_its_own() {
        let mut world = World::new();
        let a = world.spawn((dodger(1), at(4.0, 0.0))).id();
        let b = world.spawn((dodger(2), at(4.4, 0.0))).id();
        let [pushed_a, pushed_b] = separated(&mut world, [a, b]);
        assert!(pushed_a.position.x < 4.0 && pushed_b.position.x > 4.4);
        let gap = pushed_b.position.x - pushed_a.position.x;
        assert!((gap - 2.0 * PLAYER_RADIUS).abs() < 1e-3, "{gap}");

        let mut world = World::new();
        let own = world.spawn((dodger(1), at(4.0, 0.0))).id();
        let other = world.spawn((dodger(2), at(4.4, 0.0), Interpolated)).id();
        let [pushed_own, still_other] = separated(&mut world, [own, other]);
        assert_eq!(still_other, at(4.4, 0.0));
        assert!((4.4 - pushed_own.position.x - 2.0 * PLAYER_RADIUS).abs() < 1e-3);
    }
}
