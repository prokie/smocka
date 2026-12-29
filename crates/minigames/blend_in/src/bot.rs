//! How bots play Blend In: run their errands at the pace of the townsfolk, with a detour now and
//! then, and keep an eye on who's about when a bell rings. Whoever was there too often, or was seen
//! pouncing, gets pounced on.
//!
//! A bot only goes by what any player can see. On the host, that takes some care: who's who and
//! everyone's errands are right there.

use std::collections::HashMap;
use std::ops::Range;

use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};
use rand::seq::IndexedRandom;
use rand::{Rng, RngExt};

use crate::blend_input::{BlendInput, IsOwn};
use crate::config::ERRAND_TIME;
use crate::errands::{Errand, ErrandDone};
use crate::figure::{Figure, FigureState, Unmasked};
use crate::pounce::mark_ahead;
use crate::square::{Stop, is_hidden, random_spot};
use crate::stroll::Stroll;
use smocka_shared::bots::play;
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::countdown::has_started;
use smocka_shared::players::local_peer_id;

/// How long a bot stands about between two walks, and at a stop that isn't its errand, in seconds.
const DAWDLE: Range<f32> = 0.3..2.2;
const LOOK_AROUND: Range<f32> = 0.8..3.0;
/// How much longer than it has to it stands where its errand is, in seconds.
const LINGER: Range<f32> = 0.2..1.6;
/// How often it goes somewhere else than where its errand is, to look like it only lives here.
const DETOUR: f64 = 0.32;
/// How often a second it stops on its way, as the townsfolk do, and for how long.
const HESITATE: f64 = 0.05;
const HESITATION: Range<f32> = 0.2..0.8;

/// How often it looks up when a bell rings, and how suspicious it is to be the only one there. One
/// bell isn't enough: they may have rung it and left.
const NOTICE: f64 = 0.6;
const ALONE_AT_A_BELL: f32 = 0.7;
/// How often a second it takes someone for whoever they brush past, and how near that is.
const MIX_UP: f64 = 0.4;
const BRUSH_PAST: f32 = 0.85;
/// How suspicious a second of pouncing, getting up or seeing stars is.
const CAUGHT_IN_THE_ACT: f32 = 0.9;
/// How long it takes to forget half of what it suspects, in seconds.
const FORGET_HALF: f32 = 14.0;
/// How sure it has to be to go after someone. It's another each time it comes back as someone else:
/// the reckless ones pounce on one of two people at a bell.
const SURE: Range<f32> = 0.33..1.0;
/// How sure it still is after giving up on someone, next to that.
const NOT_SO_SURE: f32 = 0.4;
/// How long it goes after someone, in seconds, and how often it looks where they are.
const CHASE_FOR: f32 = 9.0;
const LOOK_EVERY: f32 = 0.3;
/// How long it has someone right ahead before it pounces, in seconds.
const REACTION: Range<f32> = 0.12..0.45;
/// How long after its own errand a bell there is its own, in seconds.
const OWN_BELL: f32 = 1.0;

pub fn plugin(app: &mut App) {
    play(app, Minigame::BlendIn, blend_in.run_if(has_started));
}

/// Everyone who's still a secret, or was this bot all along.
type People<'w, 's> = Query<
    'w,
    's,
    (
        &'static Figure,
        &'static FigureState,
        Has<InputMarker<BlendInput>>,
    ),
    Without<Unmasked>,
>;

#[allow(clippy::too_many_arguments)]
fn blend_in(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    people: People,
    errands: Query<&Errand>,
    bells: Query<&ErrandDone, Added<ErrandDone>>,
    mut own: Query<(&Figure, &FigureState, &mut ActionState<BlendInput>), IsOwn>,
    mut mind: Local<Mind>,
) {
    let dt = fixed.timestep().as_secs_f32();
    let rng = &mut rand::rng();
    let others: Vec<(u16, FigureState)> = people
        .iter()
        .filter(|(.., own)| !own)
        .map(|(figure, state, _)| (figure.number, *state))
        .collect();
    let local = local_peer_id(&local_client);
    let errand = errands.iter().find(|errand| Some(errand.player) == local);
    let progress = errand.map_or(0.0, |errand| {
        errand.progress(timeline.tick(), fixed.timestep())
    });
    mind.keep_own_bell_in_mind(errand.map(|errand| errand.stop), progress, dt);
    for bell in &bells {
        if !mind.is_own_bell(bell.stop) && rng.random_bool(NOTICE) {
            mind.suspects.hear_bell(bell.stop, &others);
        }
    }
    mind.suspects.watch(&others, dt);
    mind.suspects.mix_up(&others, dt, rng);

    let Some((figure, state, mut input)) = own.iter_mut().next() else {
        mind.chase = None;
        return;
    };
    mind.become_someone(figure.number, rng);
    input.0 = if state.is_strolling() {
        mind.play(state, &others, errand.map(|errand| errand.stop), dt, rng)
    } else {
        BlendInput::still_pouncing(state).unwrap_or_default()
    };
}

/// What a bot has in its head.
#[derive(Debug, Default)]
struct Mind {
    /// The number of its figure, and how sure it has to be to go after someone as them.
    me: Option<u16>,
    sure: f32,
    plan: Plan,
    chase: Option<Chase>,
    suspects: Suspects,
    /// Where it nearly finished its errand, and for how many more seconds a bell there is its own.
    own_bell: Option<(Stop, f32)>,
}

#[derive(Debug)]
enum Plan {
    /// Stand here for this many more seconds.
    Stand { left: f32 },
    /// Walk there, and then stand there for this many seconds.
    Walk { stroll: Stroll, stand: f32 },
}

impl Default for Plan {
    fn default() -> Self {
        Self::Stand { left: 0.0 }
    }
}

/// Going after someone.
#[derive(Debug)]
struct Chase {
    number: u16,
    stroll: Stroll,
    /// For how many more seconds, and how long until it looks where they are again.
    left: f32,
    look_in: f32,
    /// How long it still has to have them right ahead before it pounces.
    reaction: f32,
}

impl Mind {
    /// Start afresh as figure `number`, unless it's been them all along.
    fn become_someone(&mut self, number: u16, rng: &mut impl Rng) {
        if self.me.replace(number) != Some(number) {
            self.sure = rng.random_range(SURE);
            self.plan = Plan::default();
            self.chase = None;
        }
    }

    /// Remember where it's running its errand, which is `progress` done.
    fn keep_own_bell_in_mind(&mut self, stop: Option<Stop>, progress: f32, dt: f32) {
        if let Some(stop) = stop
            && progress > 0.7
        {
            self.own_bell = Some((stop, OWN_BELL));
        } else if let Some((_, left)) = &mut self.own_bell {
            *left -= dt;
            if *left <= 0.0 {
                self.own_bell = None;
            }
        }
    }

    fn is_own_bell(&self, stop: Stop) -> bool {
        self.own_bell.is_some_and(|(own, _)| own == stop)
    }

    /// What to do for the next `dt` seconds as someone in `state`, with an errand at `errand`.
    fn play(
        &mut self,
        state: &FigureState,
        others: &[(u16, FigureState)],
        errand: Option<Stop>,
        dt: f32,
        rng: &mut impl Rng,
    ) -> BlendInput {
        if self.chase.is_none()
            && let Some((number, there)) = self.suspects.prime(others, self.sure)
        {
            self.chase = Some(Chase {
                number,
                stroll: Stroll::to(there, rng),
                left: CHASE_FOR,
                look_in: LOOK_EVERY,
                reaction: rng.random_range(REACTION),
            });
        }
        if let Some(chase) = &mut self.chase {
            if let Some(input) = chase.go_on(state, others, dt, rng) {
                if input.pounce {
                    // If that wasn't it, they're not the one.
                    self.suspects.clear(chase.number);
                    self.chase = None;
                    self.plan = Plan::default();
                }
                return input;
            }
            self.suspects.doubt(chase.number, self.sure * NOT_SO_SURE);
            self.chase = None;
            self.plan = Plan::default();
        }
        self.plan.go_on(state.position, errand, dt, rng)
    }
}

impl Chase {
    /// Walk up to them, and pounce once they're right ahead. `None` if it gives up.
    fn go_on(
        &mut self,
        state: &FigureState,
        others: &[(u16, FigureState)],
        dt: f32,
        rng: &mut impl Rng,
    ) -> Option<BlendInput> {
        self.left -= dt;
        self.look_in -= dt;
        let (_, them) = others.iter().find(|(number, _)| *number == self.number)?;
        if self.left <= 0.0 {
            return None;
        }
        if self.look_in <= 0.0 {
            self.look_in = LOOK_EVERY;
            self.stroll.head_for(them.position);
        }
        let ahead = mark_ahead(
            state,
            others.iter().map(|(number, it)| (*number, it.position)),
        );
        let mut input = self.stroll.walk(state.position, dt, rng);
        input.mark = ahead;
        if ahead == Some(self.number) {
            self.reaction -= dt;
            input.pounce = self.reaction <= 0.0;
        }
        Some(input)
    }
}

impl Plan {
    /// Carry on for someone at `at` with an errand at `errand`.
    fn go_on(&mut self, at: Vec2, errand: Option<Stop>, dt: f32, rng: &mut impl Rng) -> BlendInput {
        match self {
            Self::Stand { left } => {
                *left -= dt;
                if *left <= 0.0 {
                    *self = Self::next(errand, rng);
                }
                BlendInput::default()
            }
            Self::Walk { stroll, stand } => {
                if rng.random_bool(HESITATE * f64::from(dt)) {
                    *self = Self::Stand {
                        left: rng.random_range(HESITATION),
                    };
                    return BlendInput::default();
                }
                let input = stroll.walk(at, dt, rng);
                if stroll.is_there() {
                    *self = Self::Stand { left: *stand };
                }
                input
            }
        }
    }

    /// Where to go next.
    fn next(errand: Option<Stop>, rng: &mut impl Rng) -> Self {
        let dawdle = rng.random_range(DAWDLE);
        let (to, stand) = match errand {
            Some(stop) if !rng.random_bool(DETOUR) => (
                stop.random_spot(rng),
                ERRAND_TIME.as_secs_f32() + rng.random_range(LINGER),
            ),
            _ => match Stop::ALL.choose(rng) {
                Some(stop) if rng.random_bool(0.6) => {
                    (stop.random_spot(rng), rng.random_range(LOOK_AROUND))
                }
                _ => (random_spot(rng), dawdle),
            },
        };
        Self::Walk {
            stroll: Stroll::to(to, rng),
            stand,
        }
    }
}

/// How much a bot suspects everyone of being a player, by the number of their figure.
#[derive(Debug, Default)]
struct Suspects(HashMap<u16, f32>);

impl Suspects {
    /// A bell rang at `stop`. It was one of those who are there now.
    fn hear_bell(&mut self, stop: Stop, others: &[(u16, FigureState)]) {
        let there: Vec<u16> = others
            .iter()
            .filter(|(_, state)| stop.is_at(state.position))
            .map(|(number, _)| *number)
            .collect();
        for number in &there {
            *self.0.entry(*number).or_default() += ALONE_AT_A_BELL / there.len() as f32;
        }
    }

    /// Look at everyone for `dt` seconds: see who does what no local would, forget a little, and
    /// lose track of whoever is behind a tree or gone.
    fn watch(&mut self, others: &[(u16, FigureState)], dt: f32) {
        let kept = 0.5_f32.powf(dt / FORGET_HALF);
        self.0.retain(|number, suspicion| {
            *suspicion *= kept;
            others
                .iter()
                .any(|(other, state)| other == number && !is_hidden(state.position))
        });
        for (number, state) in others {
            if !state.is_strolling() && !is_hidden(state.position) {
                *self.0.entry(*number).or_default() += CAUGHT_IN_THE_ACT * dt;
            }
        }
    }

    /// Lose track of who's who among those who are right next to each other: whatever it had against
    /// one of them, it now has against the other.
    fn mix_up(&mut self, others: &[(u16, FigureState)], dt: f32, rng: &mut impl Rng) {
        let suspects: Vec<u16> = self.0.keys().copied().collect();
        for number in suspects {
            let Some((_, state)) = others.iter().find(|(other, _)| *other == number) else {
                continue;
            };
            let beside = others.iter().find(|(other, there)| {
                *other != number && there.position.distance(state.position) < BRUSH_PAST
            });
            if let Some((beside, _)) = beside
                && rng.random_bool(MIX_UP * f64::from(dt))
            {
                let suspicion = self.0.remove(&number).unwrap_or_default();
                let instead = self.0.insert(*beside, suspicion).unwrap_or_default();
                self.0.insert(number, instead);
            }
        }
    }

    /// Whom it's more than `sure` about, and where they are.
    fn prime(&self, others: &[(u16, FigureState)], sure: f32) -> Option<(u16, Vec2)> {
        let (number, _) = self
            .0
            .iter()
            .filter(|(_, suspicion)| **suspicion > sure)
            .max_by(|(_, a), (_, b)| a.total_cmp(b))?;
        others
            .iter()
            .find(|(other, _)| other == number)
            .map(|(number, state)| (*number, state.position))
    }

    fn clear(&mut self, number: u16) {
        self.0.remove(&number);
    }

    /// They got away: be at most this sure about them.
    fn doubt(&mut self, number: u16, still: f32) {
        if let Some(suspicion) = self.0.get_mut(&number) {
            *suspicion = suspicion.min(still);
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

    use super::{Mind, Suspects};
    use crate::figure::{Doing, FigureState};
    use crate::movement::step;
    use crate::square::Stop;

    const DT: f32 = 1.0 / 64.0;
    const TIMESTEP: Duration = Duration::from_micros(15_625);

    fn at(place: Vec2) -> FigureState {
        FigureState::standing_at(place, Vec2::X)
    }

    #[test]
    fn a_bell_makes_those_around_it_suspicious_and_the_fewer_the_more() {
        let (bakery, elsewhere) = (Stop::Bakery.spot().0, Stop::Statue.spot().0);
        let mut suspects = Suspects::default();
        let crowd = [(1, at(bakery)), (2, at(bakery)), (3, at(elsewhere))];
        suspects.hear_bell(Stop::Bakery, &crowd);
        assert_eq!(suspects.prime(&crowd, 0.9), None);
        // The next time, only one of them is there.
        let crowd = [(1, at(elsewhere)), (2, at(Stop::Flowers.spot().0))];
        assert_eq!(suspects.prime(&crowd, 0.9), None);
        suspects.hear_bell(Stop::Flowers, &crowd);
        assert_eq!(
            suspects.prime(&crowd, 0.9).map(|(number, _)| number),
            Some(2)
        );
    }

    #[test]
    fn seeing_stars_is_suspicious_until_they_are_out_of_sight() {
        let open = Stop::Postbox.spot().0;
        let mut dazed = at(open);
        dazed.doing = Doing::Dazed { until: Tick(900) };
        let mut suspects = Suspects::default();
        for _ in 0..128 {
            suspects.watch(&[(7, dazed), (8, at(open))], DT);
        }
        let now = [(7, at(open)), (8, at(open))];
        assert_eq!(suspects.prime(&now, 0.9).map(|(number, _)| number), Some(7));
        suspects.watch(&[(8, at(open))], DT);
        assert_eq!(suspects.prime(&now, 0.9), None);
    }

    #[test]
    fn a_bot_loses_track_of_who_is_who_in_a_crowd() {
        let mut rng = StdRng::seed_from_u64(4);
        let mut suspects = Suspects::default();
        suspects.0.insert(1, 2.0);
        let apart = [(1, at(Vec2::ZERO)), (2, at(Vec2::X * 3.0))];
        for _ in 0..2000 {
            suspects.mix_up(&apart, DT, &mut rng);
        }
        assert_eq!(
            suspects.prime(&apart, 0.9).map(|(number, _)| number),
            Some(1)
        );
        let together = [(1, at(Vec2::ZERO)), (2, at(Vec2::X * 0.7))];
        let mixed_up = (0..2000).any(|_| {
            suspects.mix_up(&together, DT, &mut rng);
            suspects.prime(&together, 0.9).map(|(number, _)| number) == Some(2)
        });
        assert!(mixed_up);
    }

    #[test]
    fn a_bot_gets_to_its_errands_and_stands_there_long_enough() {
        let mut rng = StdRng::seed_from_u64(5);
        for stop in Stop::ALL {
            let mut mind = Mind::default();
            let mut state = at(Vec2::new(-2.0, 3.0));
            let mut stood = 0.0;
            let done = (0..(90.0 / DT) as u32).any(|tick| {
                let input = mind.play(&state, &[], Some(stop), DT, &mut rng);
                let still = input.direction() == Vec2::ZERO && stop.is_at(state.position);
                stood = if still { stood + DT } else { 0.0 };
                state = step(state, input, |_| None, Tick(tick), TIMESTEP);
                stood >= 1.5
            });
            assert!(done, "never ran its errand at the {}", stop.name());
        }
    }

    #[test]
    fn a_bot_walks_up_to_a_suspect_and_pounces() {
        let mut rng = StdRng::seed_from_u64(6);
        let mut mind = Mind::default();
        let mut state = at(Vec2::new(-6.0, 3.2));
        let them = (4, at(Vec2::new(1.6, 3.4)));
        mind.suspects.0.insert(4, 2.0);
        let pounced = (0..(8.0 / DT) as u32).find_map(|tick| {
            let input = mind.play(&state, &[them], None, DT, &mut rng);
            state = step(state, input, |_| None, Tick(tick), TIMESTEP);
            input.pounce.then_some(input)
        });
        assert_eq!(pounced.and_then(|input| input.mark), Some(4));
        assert!(mind.suspects.0.is_empty());
    }
}
