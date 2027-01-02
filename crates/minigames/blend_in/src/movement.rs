//! Walking, pouncing and squeezing past each other. Players and townsfolk go through the same
//! [`step`] with the same kind of input, so nothing about how someone moves says which they are.

use std::collections::HashMap;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;

use super::blend_input::BlendInput;
use super::config::{
    FIGURE_RADIUS, POUNCE_RANGE, POUNCE_SLACK, POUNCE_SPEED, POUNCE_TIME, SQUEEZE, TURN_RATE,
    WALK_SPEED,
};
use super::figure::{Doing, Figure, FigureState, Unmasked};
use super::square::keep_walkable;
use super::townsfolk::Townsperson;
use super::{BlendInSystems, PHASE};
use smocka_shared::minigames::countdown::{countdown_ticks, has_started};
use smocka_shared::minigames::util::normalize_angle;
use smocka_shared::network::Simulated;

/// Moves everyone each tick.
pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (move_figures, squeeze_past)
                .chain()
                .in_set(BlendInSystems::Move)
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

/// The figures this peer simulates, and what each is doing.
type SimulatedFigures<'w, 's> = Query<
    'w,
    's,
    (
        &'static Figure,
        &'static mut FigureState,
        Option<&'static ActionState<BlendInput>>,
        Option<&'static Townsperson>,
    ),
    (Simulated, Without<Unmasked>),
>;

/// The figures this peer sees a little in the past.
type InterpolatedFigures<'w, 's> =
    Query<'w, 's, (&'static Figure, &'static FigureState), (With<Interpolated>, Without<Unmasked>)>;

/// Runs on the host for everyone, and on each player's machine for their own figure (the one it
/// predicts). Everyone else's is interpolated there, so it's left alone. A player with no input yet
/// stands still. Lightyear re-runs it during rollback, so it only reads the input and the state.
fn move_figures(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    interpolated: InterpolatedFigures,
    mut figures: SimulatedFigures,
) {
    let pounced_on = |input: &BlendInput| input.mark.filter(|_| input.pounce);
    let input_of = |player: Option<&ActionState<BlendInput>>, townsperson: Option<&Townsperson>| {
        townsperson
            .map(|townsperson| townsperson.input)
            .or(player.map(|player| player.0))
            .unwrap_or_default()
    };
    // Only looked up when someone is after someone.
    let anyone_pouncing = figures.iter().any(|(_, state, player, townsperson)| {
        !state.is_strolling() || pounced_on(&input_of(player, townsperson)).is_some()
    });
    let places: HashMap<u16, Vec2> = if anyone_pouncing {
        figures
            .iter()
            .map(|(figure, state, _, _)| (figure.number, state.position))
            .chain(
                interpolated
                    .iter()
                    .map(|(figure, state)| (figure.number, state.position)),
            )
            .collect()
    } else {
        HashMap::new()
    };
    let (now, timestep) = (timeline.tick(), fixed.timestep());
    for (figure, mut state, player, townsperson) in &mut figures {
        let input = input_of(player, townsperson);
        let place = |number: u16| {
            places
                .get(&number)
                .copied()
                .filter(|_| number != figure.number)
        };
        let next = step(*state, input, place, now, timestep);
        state.set_if_neq(next);
    }
}

/// The figure's state after a tick with `input`. `place` says where each of the others is. A pure
/// function, so Lightyear can re-run it during rollback.
pub fn step(
    state: FigureState,
    input: BlendInput,
    place: impl Fn(u16) -> Option<Vec2>,
    now: Tick,
    timestep: Duration,
) -> FigureState {
    let dt = timestep.as_secs_f32();
    let mut state = state.settled(now, timestep);
    if state.is_strolling() && input.pounce && state.pounce_ready {
        let in_reach = |at: &Vec2| at.distance(state.position) <= POUNCE_RANGE + POUNCE_SLACK;
        let at = input
            .mark
            .filter(|number| place(*number).as_ref().is_some_and(in_reach));
        if at.is_none() && input.direction() != Vec2::ZERO {
            state.facing = input.direction().to_angle();
        }
        state.doing = Doing::Pouncing {
            until: now + countdown_ticks(POUNCE_TIME, timestep) as i32,
            at,
        };
    }
    state.pounce_ready = !input.pounce;

    match state.doing {
        Doing::Pouncing { at, .. } => {
            let way = at
                .and_then(place)
                .and_then(|at| (at - state.position).try_normalize());
            if let Some(way) = way {
                state.facing = normalize_angle(way.to_angle());
            }
            let ahead = Vec2::from_angle(state.facing) * POUNCE_SPEED * dt;
            state.position = keep_walkable(state.position + ahead);
        }
        Doing::Strolling => {
            let direction = input.direction();
            if direction != Vec2::ZERO {
                state.position = keep_walkable(state.position + direction * WALK_SPEED * dt);
                let left = normalize_angle(direction.to_angle() - state.facing);
                let turn = TURN_RATE * dt;
                state.facing = normalize_angle(state.facing + left.clamp(-turn, turn));
            }
        }
        Doing::Recovering { .. } | Doing::Dazed { .. } => {}
    }
    state
}

/// Let people who overlap make way for each other, a little each tick. Not someone flying at
/// someone else, who'd be shoved off course.
///
/// On the host everyone is simulated, so both give way. On a joiner only this player's own figure
/// is, while everyone else's is [`Interpolated`], so only that one does.
fn squeeze_past(interpolated: InterpolatedFigures, mut figures: SimulatedFigures) {
    let mut places: Vec<(u16, Vec2, Vec2)> = figures
        .iter()
        .filter(|(_, state, ..)| gives_way(state))
        .map(|(figure, state, ..)| (figure.number, state.position, Vec2::ZERO))
        .collect();
    // The order adds up to the same on every tick.
    places.sort_unstable_by_key(|(number, ..)| *number);
    for index in 0..places.len() {
        for other in index + 1..places.len() {
            if let Some(push) = overlap(places[index].1, places[other].1) {
                places[index].2 -= push * SQUEEZE * 0.5;
                places[other].2 += push * SQUEEZE * 0.5;
            }
        }
    }
    for (_, at, shift) in &mut places {
        for (_, other) in interpolated.iter().filter(|(_, state)| gives_way(state)) {
            if let Some(push) = overlap(other.position, *at) {
                *shift += push * SQUEEZE * 0.5;
            }
        }
    }
    for (figure, mut state, ..) in &mut figures {
        let moved = places
            .binary_search_by_key(&figure.number, |(number, ..)| *number)
            .map(|index| places[index].2);
        if let Ok(shift) = moved
            && shift != Vec2::ZERO
        {
            state.position = keep_walkable(state.position + shift);
        }
    }
}

fn gives_way(state: &FigureState) -> bool {
    !matches!(state.doing, Doing::Pouncing { .. })
}

/// How far someone at `b` must move to stop overlapping someone at `a`, or `None` if they don't
/// touch.
fn overlap(a: Vec2, b: Vec2) -> Option<Vec2> {
    let gap = b - a;
    let (distance, apart) = (gap.length(), 2.0 * FIGURE_RADIUS);
    (distance < apart).then(|| gap.try_normalize().unwrap_or(Vec2::X) * (apart - distance))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{Interpolated, Tick};

    use super::{squeeze_past, step};
    use crate::blend_input::BlendInput;
    use crate::config::{CATCH_REACH, FIGURE_RADIUS, POUNCE_RANGE, WALK_SPEED};
    use crate::figure::{Doing, Figure, FigureState};
    use crate::square::HALF_SIZE;

    const TIMESTEP: Duration = Duration::from_micros(7_812);

    /// Clear of everything on the square, with nothing to the right for a while.
    const START: Vec2 = Vec2::new(-3.0, 3.0);

    const RIGHT: BlendInput = BlendInput {
        x: 1,
        z: 0,
        pounce: false,
        mark: None,
    };

    fn at(position: Vec2) -> FigureState {
        FigureState::standing_at(position, Vec2::Y)
    }

    fn run(mut state: FigureState, input: BlendInput, from: u32, ticks: u32) -> FigureState {
        for tick in from..from + ticks {
            state = step(state, input, |_| None, Tick(tick), TIMESTEP);
        }
        state
    }

    #[test]
    fn everyone_walks_at_one_speed_and_turns_to_where_they_go() {
        let walked = run(at(START), RIGHT, 0, 128);
        assert!((walked.position.x - START.x - WALK_SPEED).abs() < 0.01);
        assert!(walked.facing.abs() < 1e-3, "{walked:?}");
        let diagonal = run(at(START), BlendInput { z: -1, ..RIGHT }, 0, 64);
        let distance = diagonal.position.distance(START);
        assert!((distance - WALK_SPEED / 2.0).abs() < 0.01, "{distance}");
        // Standing still changes nothing at all, not even which way they look.
        assert_eq!(run(walked, BlendInput::default(), 200, 50), walked);
    }

    #[test]
    fn walls_stop_people() {
        let walked = run(at(START), RIGHT, 0, 128 * 12);
        assert!(walked.position.x <= HALF_SIZE.x - FIGURE_RADIUS + 1e-4);
    }

    #[test]
    fn a_pounce_flies_at_whoever_was_marked_even_if_they_walk_away() {
        let pounce = BlendInput {
            pounce: true,
            mark: Some(7),
            ..default()
        };
        let place = |tick: u32| {
            let walked = Vec2::X * WALK_SPEED * TIMESTEP.as_secs_f32() * tick as f32;
            Some(START + Vec2::X * POUNCE_RANGE + walked)
        };
        let mut state = at(START);
        let mut nearest = f32::MAX;
        for tick in 0..60 {
            let there = |number: u16| place(tick).filter(|_| number == 7);
            state = step(state, pounce, there, Tick(tick), TIMESTEP);
            nearest = nearest.min(state.position.distance(place(tick).unwrap()));
        }
        assert!(nearest < CATCH_REACH, "{nearest}");
    }

    #[test]
    fn someone_too_far_away_can_not_be_pounced_on() {
        let pounce = BlendInput {
            pounce: true,
            mark: Some(7),
            ..RIGHT
        };
        let far = |_: u16| Some(START - Vec2::X * 3.0 * POUNCE_RANGE);
        let state = step(at(START), pounce, far, Tick(0), TIMESTEP);
        assert!(
            matches!(state.doing, Doing::Pouncing { at: None, .. }),
            "{state:?}"
        );
        assert!(state.position.x > START.x, "the way they were going");
    }

    #[test]
    fn holding_the_control_pounces_once() {
        let hold = BlendInput {
            pounce: true,
            ..RIGHT
        };
        // Long enough to pounce, get up and walk on.
        let done = run(at(START), hold, 0, 300);
        assert!(done.is_strolling(), "{done:?}");
        let let_go = run(done, BlendInput::default(), 300, 1);
        assert!(!run(let_go, hold, 301, 1).is_strolling());
    }

    #[test]
    fn someone_getting_up_does_not_walk() {
        let up = FigureState {
            doing: Doing::Dazed { until: Tick(50) },
            ..at(START)
        };
        assert_eq!(run(up, RIGHT, 0, 50).position, START);
        assert!(run(up, RIGHT, 0, 60).position.x > START.x);
    }

    #[test]
    fn people_squeeze_past_each_other_and_a_joiner_moves_only_its_own() {
        let figures = |world: &mut World| {
            let near = START + Vec2::X * 0.3;
            let a = world.spawn((Figure { number: 0 }, at(START))).id();
            let b = world.spawn((Figure { number: 1 }, at(near))).id();
            (a, b)
        };
        let place = |world: &World, entity| world.get::<FigureState>(entity).unwrap().position;

        let mut world = World::new();
        let (a, b) = figures(&mut world);
        world.run_system_once(squeeze_past).unwrap();
        let gap = place(&world, b).x - place(&world, a).x;
        assert!(gap > 0.31 && gap < 0.4, "a little at a time: {gap}");
        for _ in 0..200 {
            world.run_system_once(squeeze_past).unwrap();
        }
        let gap = place(&world, b).x - place(&world, a).x;
        assert!((gap - 2.0 * FIGURE_RADIUS).abs() < 0.01, "{gap}");

        let mut world = World::new();
        let (own, other) = figures(&mut world);
        world.entity_mut(other).insert(Interpolated);
        world.run_system_once(squeeze_past).unwrap();
        assert!(place(&world, own).x < START.x);
        assert_eq!(place(&world, other), START + Vec2::X * 0.3);
    }
}
