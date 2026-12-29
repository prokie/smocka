//! The townsfolk: a crowd the host walks about, for players to disappear in. They go from stop to
//! stop, stand there for about as long as an errand takes, dawdle, change their minds, and now and
//! then go home.
//!
//! They hold the same keys players do (see [`BlendInput`]), and are sent the same way.

use std::ops::Range;
use std::time::Duration;

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::*;
use rand::seq::IndexedRandom;
use rand::{Rng, RngExt};

use super::blend_input::BlendInput;
use super::figure::{FigureState, Unmasked};
use super::square::{GATES, Gate, Stop, random_spot};
use super::stroll::Stroll;
use super::{BlendInSystems, PHASE};
use smocka_shared::minigames::countdown::{countdown_ticks, has_started};
use smocka_shared::network::is_host;

/// How long they stand around at first, at a stop, and anywhere else, in seconds.
const FIRST_STAND: Range<f32> = 0.0..2.6;
const STAND_AT_STOP: Range<f32> = 1.2..4.2;
const STAND_ELSEWHERE: Range<f32> = 0.2..2.6;
/// How often they go to a stop next, rather than anywhere else.
const GO_TO_STOP: f64 = 0.68;
/// How often a second they stop on their way, for how many seconds, and how often they then go
/// somewhere else instead.
const HESITATE: f64 = 0.07;
const HESITATION: Range<f32> = 0.2..1.1;
const CHANGE_OF_MIND: f64 = 0.4;
/// How far from the end of an archway they're gone.
const OUT_OF_SIGHT: f32 = 0.6;

/// Host only: one of the townsfolk, and what they do this tick. Never sent.
#[derive(Component, Debug)]
pub struct Townsperson {
    pub input: BlendInput,
    plan: Plan,
}

#[derive(Debug)]
enum Plan {
    /// Stand here until this tick.
    Stand { until: Tick },
    /// Walk there, and then stand there for this many seconds.
    Walk { stroll: Stroll, stand: f32 },
    /// Walk out through a gate.
    Leave { stroll: Stroll },
}

fn in_a_while(now: Tick, seconds: f32, timestep: Duration) -> Tick {
    now + countdown_ticks(Duration::from_secs_f32(seconds), timestep) as i32
}

impl Townsperson {
    /// Someone who's been here for a while as play starts on tick `start`.
    pub fn standing_about(start: Tick, timestep: Duration, rng: &mut impl Rng) -> Self {
        Self {
            input: BlendInput::default(),
            plan: Plan::Stand {
                until: in_a_while(start, rng.random_range(FIRST_STAND), timestep),
            },
        }
    }

    /// Someone who's just come in.
    pub fn arriving(rng: &mut impl Rng) -> Self {
        Self {
            input: BlendInput::default(),
            plan: Plan::next(None, rng),
        }
    }

    /// Go home, out of the gate nearest to `at`.
    pub fn go_home(&mut self, at: Vec2, rng: &mut impl Rng) {
        let gate = GATES
            .into_iter()
            .min_by_key(|gate| FloatOrd(gate.at.distance(at)))
            .map_or(at, Gate::threshold);
        self.plan = Plan::Leave {
            stroll: Stroll::to(gate, rng),
        };
    }

    pub fn is_leaving(&self) -> bool {
        matches!(self.plan, Plan::Leave { .. })
    }

    /// Decide what to do on tick `now` for someone at `at`. Returns whether they're gone.
    fn think(&mut self, at: Vec2, now: Tick, timestep: Duration, rng: &mut impl Rng) -> bool {
        let dt = timestep.as_secs_f32();
        self.input = BlendInput::default();
        match &mut self.plan {
            Plan::Stand { until } => {
                if now >= *until {
                    self.plan = Plan::next(Some(at), rng);
                }
            }
            Plan::Walk { stroll, stand } => {
                if rng.random_bool(HESITATE * f64::from(dt)) {
                    let pause = in_a_while(now, rng.random_range(HESITATION), timestep);
                    if rng.random_bool(CHANGE_OF_MIND) {
                        self.plan = Plan::Stand { until: pause };
                    }
                    return false;
                }
                self.input = stroll.walk(at, dt, rng);
                if stroll.is_there() {
                    self.plan = Plan::Stand {
                        until: in_a_while(now, *stand, timestep),
                    };
                }
            }
            Plan::Leave { stroll } => {
                self.input = stroll.walk(at, dt, rng);
                return at.distance(stroll.goal()) < OUT_OF_SIGHT;
            }
        }
        false
    }
}

impl Plan {
    /// Where to go next for someone at `at`, or who's just come in.
    fn next(at: Option<Vec2>, rng: &mut impl Rng) -> Self {
        let here = at.and_then(Stop::around);
        let others: Vec<Stop> = Stop::ALL
            .into_iter()
            .filter(|stop| Some(*stop) != here)
            .collect();
        let stop = others
            .choose(rng)
            .copied()
            .filter(|_| rng.random_bool(GO_TO_STOP));
        let (to, stand) = match stop {
            Some(stop) => (stop.random_spot(rng), STAND_AT_STOP),
            None => (random_spot(rng), STAND_ELSEWHERE),
        };
        Self::Walk {
            stroll: Stroll::to(to, rng),
            stand: rng.random_range(stand),
        }
    }
}

/// Walks the townsfolk about on the host.
pub struct TownsfolkPlugin;

impl Plugin for TownsfolkPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            mind_their_business
                .in_set(BlendInSystems::Think)
                .run_if(is_host)
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

fn mind_their_business(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut townsfolk: Query<(Entity, &FigureState, &mut Townsperson), Without<Unmasked>>,
    mut commands: Commands,
) {
    let mut rng = rand::rng();
    for (entity, state, mut townsperson) in &mut townsfolk {
        let gone = townsperson.think(state.position, timeline.tick(), fixed.timestep(), &mut rng);
        if gone {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;
    use lightyear::prelude::Tick;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::Townsperson;
    use crate::config::{ERRAND_TIME, WALK_SPEED};
    use crate::figure::FigureState;
    use crate::movement::step;
    use crate::square::{GATES, Stop};

    const TIMESTEP: Duration = Duration::from_micros(7_812);

    #[test]
    fn townsfolk_look_like_they_run_errands_all_over_the_square() {
        let mut rng = StdRng::seed_from_u64(8);
        let errand = (ERRAND_TIME.as_secs_f32() / TIMESTEP.as_secs_f32()) as u32;
        let minutes = 10;
        let mut stood_at = [0; Stop::ALL.len()];
        let (mut state, mut still, mut walked) = (
            FigureState::standing_at(Vec2::new(-2.0, 3.0), Vec2::X),
            0,
            0,
        );
        let mut someone = Townsperson::standing_about(Tick(0), TIMESTEP, &mut rng);
        for tick in 0..minutes * 60 * 128 {
            let gone = someone.think(state.position, Tick(tick), TIMESTEP, &mut rng);
            assert!(!gone, "nobody told them to go home");
            assert!(!someone.input.pounce && someone.input.mark.is_none());
            state = step(state, someone.input, |_| None, Tick(tick), TIMESTEP);
            if someone.input.direction() == Vec2::ZERO {
                still += 1;
                if still == errand
                    && let Some(stop) = Stop::around(state.position)
                {
                    stood_at[stop as usize] += 1;
                }
            } else {
                still = 0;
                walked += 1;
            }
        }
        // As if they'd run a few errands a minute, everywhere.
        let total: u32 = stood_at.iter().sum();
        assert!((minutes * 3..minutes * 12).contains(&total), "{stood_at:?}");
        assert!(stood_at.iter().all(|times| *times >= 3), "{stood_at:?}");
        let share = walked as f32 / (minutes * 60 * 128) as f32;
        assert!((0.35..0.85).contains(&share), "walking {share} of the time");
    }

    #[test]
    fn whoever_goes_home_leaves_through_a_gate() {
        let mut rng = StdRng::seed_from_u64(9);
        let mut state = FigureState::standing_at(Vec2::new(2.0, 3.0), Vec2::X);
        let mut someone = Townsperson::arriving(&mut rng);
        assert!(!someone.is_leaving());
        someone.go_home(state.position, &mut rng);
        assert!(someone.is_leaving());
        let longest = (30.0 / WALK_SPEED / TIMESTEP.as_secs_f32()) as u32;
        let gone = (0..longest).any(|tick| {
            let gone = someone.think(state.position, Tick(tick), TIMESTEP, &mut rng);
            state = step(state, someone.input, |_| None, Tick(tick), TIMESTEP);
            gone
        });
        assert!(gone, "still at {}", state.position);
        let near = |at: Vec2| GATES.iter().any(|gate| gate.threshold().distance(at) < 0.8);
        assert!(near(state.position), "{}", state.position);
    }
}
