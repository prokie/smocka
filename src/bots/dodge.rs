//! How bots play Dodge: imagine running every way, with and without a jump, and pick one where
//! nothing hits them. Once out, they fire their cannon at whoever is left.

use bevy::ecs::system::SystemParam;
use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use super::brain::play;
use super::senses::Speeds;
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::countdown::StartTick;
use crate::minigames::dodge::DodgeInput;
use crate::minigames::dodge::cannoneer::{CannonAim, Cannoneer};
use crate::minigames::dodge::config::{ARENA_RADIUS, HUB_RADIUS};
use crate::minigames::dodge::dodger::{Dodger, DodgerState, Hearts};
use crate::minigames::dodge::hazards::{Bomb, Cannonball, Lasers, cannon_position, seconds_since};
use crate::minigames::dodge::heart_pickups::HeartPickup;
use crate::minigames::dodge::movement::step;

/// How often a bot changes its mind, in ticks.
const THINK_EVERY: u32 = 8;
/// How far ahead a bot imagines, in steps of [`STEP`] seconds: a bit over a second.
const STEPS: usize = 36;
const STEP: f32 = 1.0 / 32.0;
/// How many of those steps from now a bot considers jumping. `None` is not at all.
const JUMPS: [Option<usize>; 5] = [None, Some(0), Some(4), Some(9), Some(15)];
/// How often, each time a bot thinks, its mind wanders off instead...
const LAPSE_CHANCE: f64 = 0.035;
/// ...for this many ticks.
const LAPSE: std::ops::Range<u32> = 30..75;
/// How far from the middle a bot likes to be: with room to step either way.
const HOME: f32 = 0.5 * (ARENA_RADIUS + HUB_RADIUS);
/// How long a cannonball takes from a bot pressing fire to reaching a dodger, about, in seconds.
const CANNON_LEAD: f32 = 1.1;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::Dodge, (dodge, fire_cannon));
}

/// Everything there is to dodge, now.
#[derive(SystemParam)]
struct Dangers<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    start: Query<'w, 's, &'static StartTick>,
    lasers: Query<'w, 's, &'static Lasers>,
    balls: Query<'w, 's, &'static Cannonball>,
    bombs: Query<'w, 's, &'static Bomb>,
}

impl Dangers<'_, '_> {
    fn look(&self) -> Option<Outlook> {
        let since = |start| seconds_since(start, self.timeline.tick(), self.fixed.timestep());
        let elapsed = since(self.start.iter().next()?.0);
        Some(Outlook {
            lasers: self.lasers.iter().map(|it| (*it, elapsed)).collect(),
            balls: self
                .balls
                .iter()
                .map(|it| (*it, since(it.fires_at)))
                .collect(),
            bombs: self
                .bombs
                .iter()
                .map(|it| (*it, since(it.lands_at)))
                .collect(),
        })
    }
}

/// The dangers a bot sees coming, each with the time on its own clock, in seconds.
#[derive(Debug, Default)]
struct Outlook {
    lasers: Vec<(Lasers, f32)>,
    balls: Vec<(Cannonball, f32)>,
    bombs: Vec<(Bomb, f32)>,
}

impl Outlook {
    /// Whether anything hits a dodger with its feet at `feet`, `later` seconds from now.
    fn hits(&self, later: f32, feet: Vec3) -> bool {
        self.lasers
            .iter()
            .any(|(lasers, since)| lasers.hit(since + later, feet).is_some())
            || self
                .balls
                .iter()
                .any(|(ball, since)| ball.hit(since + later, feet).is_some())
            || self
                .bombs
                .iter()
                .any(|(bomb, since)| bomb.hit(since + later, feet).is_some())
    }

    /// What to do for a dodger in `state` that would like to be at `goal` (x, z).
    fn best_input(&self, state: DodgerState, goal: Vec2) -> DodgeInput {
        let ways = std::iter::once(Vec2::ZERO).chain(
            (0..12).map(|index| Vec2::from_angle(index as f32 / 12.0 * std::f32::consts::TAU)),
        );
        let mut best = (f32::NEG_INFINITY, DodgeInput::default());
        for way in ways {
            for jump in JUMPS {
                let score = self.judge(state, way, jump, goal);
                if score > best.0 {
                    best = (score, run(way, jump == Some(0)));
                }
            }
        }
        best.1
    }

    /// How well it goes to run `way` and jump on step `jump`: above all, how long until something
    /// hits.
    fn judge(&self, mut state: DodgerState, way: Vec2, jump: Option<usize>, goal: Vec2) -> f32 {
        for index in 0..STEPS {
            state = step(state, run(way, jump == Some(index)), STEP);
            let later = (index + 1) as f32 * STEP;
            if self.hits(later, state.position) {
                return -100.0 + 10.0 * later;
            }
        }
        let effort = if jump.is_some() { 0.6 } else { 0.0 };
        -state.ground().distance(goal) - effort
    }
}

/// The input to run `way` over the floor (x, z).
fn run(way: Vec2, jump: bool) -> DodgeInput {
    DodgeInput {
        run_x: AnalogAxis::from_f32(way.x),
        // Up the screen is `-z`.
        run_y: AnalogAxis::from_f32(-way.y),
        jump,
    }
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    ticks: u32,
    wanted: DodgeInput,
    /// How many more ticks its mind wanders.
    lapse: u32,
}

type Me<'w> = (&'w DodgerState, &'w Hearts, &'w mut ActionState<DodgeInput>);

fn dodge(
    dangers: Dangers,
    hearts: Query<&HeartPickup>,
    me: Single<Me, (With<Dodger>, With<InputMarker<DodgeInput>>)>,
    mut mind: Local<Mind>,
) {
    let Some(outlook) = dangers.look() else {
        return;
    };
    let (state, my_hearts, mut input) = me.into_inner();
    mind.ticks = mind.ticks.wrapping_add(1);
    mind.lapse = mind.lapse.saturating_sub(1);
    if mind.lapse == 0 && mind.ticks.is_multiple_of(THINK_EVERY) {
        let mut rng = rand::rng();
        if rng.random_bool(LAPSE_CHANCE) {
            mind.lapse = rng.random_range(LAPSE);
        }
        let ground = state.ground();
        let heart = hearts
            .iter()
            .filter(|heart| my_hearts.is_missing_any() && heart.is_there(dangers.timeline.tick()))
            .map(|heart| heart.spot)
            .min_by_key(|spot| FloatOrd(spot.distance(ground)));
        let goal = heart.unwrap_or(ground.normalize_or(Vec2::X) * HOME);
        mind.wanted = outlook.best_input(*state, goal);
    }
    input.0 = mind.wanted;
}

type MyCannon<'w> = (
    &'w Cannoneer,
    &'w CannonAim,
    &'w mut ActionState<DodgeInput>,
);

/// Aim a knocked-out bot's cannon at where the nearest dodger will be, and fire when it's there.
fn fire_cannon(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    dodgers: Query<(Entity, &DodgerState), With<Dodger>>,
    me: Single<MyCannon, With<InputMarker<DodgeInput>>>,
    mut speeds: Local<Speeds>,
) {
    let (crew, aim, mut input) = me.into_inner();
    let cannon = cannon_position(crew.cannon);
    let dt = time.delta_secs();
    let target = dodgers
        .iter()
        .map(|(entity, state)| {
            let velocity = speeds.see(entity, state.position, 3.0, dt);
            state.ground() + velocity.xz() * CANNON_LEAD
        })
        .min_by_key(|spot| FloatOrd(spot.distance(cannon)));
    let Some(target) = target.map(|spot| spot.clamp_length_max(ARENA_RADIUS)) else {
        return;
    };
    let off = target - aim.mark;
    let on_target = off.length() < 0.8;
    input.0 = run(
        off.clamp_length_max(1.0),
        on_target && aim.is_loaded(timeline.tick()),
    );
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{HOME, Outlook, STEP, THINK_EVERY};
    use crate::minigames::dodge::DodgeInput;
    use crate::minigames::dodge::dodger::DodgerState;
    use crate::minigames::dodge::hazards::{Bomb, Cannonball, Lasers};
    use crate::minigames::dodge::movement::step;

    const DT: f32 = 1.0 / 128.0;

    /// Let a bot whose mind never wanders dodge `outlook` for `seconds`, and return whether it was
    /// hit.
    fn is_hit(mut outlook: Outlook, seconds: f32) -> bool {
        let mut state = DodgerState::standing_at(Vec2::new(HOME, 0.0));
        let mut input = DodgeInput::default();
        for tick in 0..(seconds / DT) as u32 {
            if tick % THINK_EVERY == 0 {
                input = outlook.best_input(state, state.ground().normalize() * HOME);
            }
            state = step(state, input, DT);
            for (_, since) in &mut outlook.lasers {
                *since += DT;
            }
            for (_, since) in &mut outlook.balls {
                *since += DT;
            }
            for (_, since) in &mut outlook.bombs {
                *since += DT;
            }
            if outlook.hits(0.0, state.position) {
                return true;
            }
        }
        false
    }

    #[test]
    fn an_attentive_bot_jumps_lasers_for_a_minute_and_a_half() {
        for reversed in [false, true] {
            let lasers = Lasers {
                angle: 1.0,
                reversed,
                pace: 1.0,
            };
            let outlook = Outlook {
                lasers: vec![(lasers, 0.0)],
                ..default()
            };
            assert!(!is_hit(outlook, 90.0));
        }
    }

    #[test]
    fn a_bot_gets_out_of_the_way_of_cannonballs_and_bombs() {
        let ball = Cannonball {
            cannon: 0,
            direction: std::f32::consts::PI * 1.06,
            speed: 10.0,
            fires_at: Tick(0),
            fired_by: None,
        };
        let bomb = Bomb {
            target: Vec2::new(HOME, 0.0),
            lands_at: Tick(0),
        };
        for _ in 0..4 {
            let outlook = Outlook {
                balls: vec![(ball, -1.0)],
                bombs: vec![(bomb, -1.0)],
                ..default()
            };
            assert!(!is_hit(outlook, 3.0));
        }
        // It does have to move for that one.
        let standing = DodgerState::standing_at(Vec2::new(HOME, 0.0));
        let outlook = Outlook {
            bombs: vec![(bomb, -STEP)],
            ..default()
        };
        assert!(outlook.hits(2.0 * STEP, standing.position));
    }
}
