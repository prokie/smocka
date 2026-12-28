//! How bots wrestle: get between a rival and the middle of the ring, then charge. Once out, they
//! throw cushions at whoever is closest to going out too.

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use rand::RngExt;

use crate::SumoInput;
use crate::config::{CUSHION_FLIGHT, INITIAL_RADIUS, KNOCKBACK_DECELERATION, WRESTLER_RADIUS};
use crate::cushions::CushionAim;
use crate::round::SumoPlatform;
use crate::wrestler::{SumoWrestler, SumoWrestlerState};
use smocka_shared::bots::play;
use smocka_shared::controls::AnalogAxis;
use smocka_shared::minigames::Minigame;

/// How close to the edge a bot dares go, in world units.
const EDGE: f32 = 26.0;
/// How far a charge takes a wrestler that hits nobody, about, in world units.
const CHARGE_LENGTH: f32 = 90.0;
/// How far away a rival can be for a bot to charge, in world units.
const CHARGE_RANGE: f32 = 80.0;
/// How long a bot waits between charges at least, on top of the time it takes to get its breath
/// back, in seconds.
const HESITATION: std::ops::Range<f32> = 0.0..1.2;

/// How far a bot's cushions land off where it wants them at most, in world units.
const THROW_ERROR: f32 = 26.0;
/// How close to there its mark has to be for it to throw, in world units.
const THROW_WITHIN: f32 = 8.0;
/// How long a bot holds on to a cushion it could throw, in seconds, so they don't all throw at
/// once.
const HOLDS_FOR: std::ops::Range<f32> = 0.0..2.5;

pub fn plugin(app: &mut App) {
    play(app, Minigame::Sumo, (wrestle, throw_cushions));
}

fn wrestle(
    time: Res<Time>,
    platform: Option<Single<&SumoPlatform>>,
    me: Single<(&SumoWrestlerState, &mut ActionState<SumoInput>), With<InputMarker<SumoInput>>>,
    rivals: Query<&SumoWrestlerState, (With<SumoWrestler>, Without<InputMarker<SumoInput>>)>,
    mut hesitating: Local<f32>,
) {
    let Some(platform) = platform else {
        return;
    };
    let (me, mut input) = me.into_inner();
    let mut wanted = fight(
        *me,
        &rivals.iter().copied().collect::<Vec<_>>(),
        platform.radius,
    );
    if *hesitating > 0.0 && !in_danger(*me, platform.radius) {
        *hesitating -= time.delta_secs();
        wanted.dash = false;
    }
    if wanted.dash && me.charge_cooldown <= 0.0 {
        *hesitating = rand::rng().random_range(HESITATION);
    }
    input.0 = wanted;
}

type MySeat<'w> = (&'w CushionAim, &'w mut ActionState<SumoInput>);

/// The next cushion of a bot that's out.
#[derive(Default)]
struct NextThrow {
    /// How far off it lands.
    error: Vec2,
    /// How much longer the bot holds on to it once it has it, in seconds.
    holds_for: f32,
}

/// Once a bot is out: throw at the wrestler nearest the edge.
fn throw_cushions(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    me: Single<MySeat, With<InputMarker<SumoInput>>>,
    wrestlers: Query<&SumoWrestlerState, With<SumoWrestler>>,
    mut next: Local<NextThrow>,
) {
    let (aim, mut input) = me.into_inner();
    let mut rng = rand::rng();
    let has_one = aim.is_ready(timeline.tick());
    if has_one {
        next.holds_for -= time.delta_secs();
    } else {
        next.holds_for = rng.random_range(HOLDS_FOR);
    }
    let wrestlers: Vec<SumoWrestlerState> = wrestlers.iter().copied().collect();
    let Some(target) = cushion_target(&wrestlers) else {
        input.0 = SumoInput::default();
        return;
    };
    let off = target + next.error - aim.mark;
    let throws = has_one && next.holds_for <= 0.0 && off.length() < THROW_WITHIN;
    // It slows down as it gets there.
    let direction = (off / (2.0 * THROW_WITHIN)).clamp_length_max(1.0);
    input.0 = SumoInput {
        move_x: AnalogAxis::from_f32(direction.x),
        move_y: AnalogAxis::from_f32(direction.y),
        dash: throws,
    };
    if throws {
        next.error = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU))
            * rng.random_range(0.0..THROW_ERROR);
    }
}

/// Where to throw a cushion to shove the outermost of `wrestlers` out: just inside of where
/// they'll be once it lands.
fn cushion_target(wrestlers: &[SumoWrestlerState]) -> Option<Vec2> {
    let there = |state: &SumoWrestlerState| {
        // They turn around before long.
        state.position + state.velocity * CUSHION_FLIGHT.as_secs_f32() * 0.5
    };
    let outermost = wrestlers
        .iter()
        .map(there)
        .max_by_key(|there| FloatOrd(there.length()))?;
    let inwards = -outermost.normalize_or_zero();
    Some((outermost + inwards * WRESTLER_RADIUS).clamp_length_max(INITIAL_RADIUS))
}

/// Where a shoved wrestler comes to a stop.
fn drifts_to(state: SumoWrestlerState) -> Vec2 {
    let shove = state.knockback;
    state.position + shove * shove.length() / (2.0 * KNOCKBACK_DECELERATION)
}

/// Whether a wrestler has to get away from the edge before anything else.
fn in_danger(state: SumoWrestlerState, radius: f32) -> bool {
    drifts_to(state).length() > radius - EDGE.min(radius * 0.4)
}

fn fight(me: SumoWrestlerState, rivals: &[SumoWrestlerState], radius: f32) -> SumoInput {
    let head = |towards: Vec2, dash: bool| {
        let direction = towards.normalize_or_zero();
        SumoInput {
            move_x: AnalogAxis::from_f32(direction.x),
            move_y: AnalogAxis::from_f32(direction.y),
            dash,
        }
    };
    if in_danger(me, radius) {
        // A charge stops the shove that's taking it out.
        let going_out = drifts_to(me).length() > radius - WRESTLER_RADIUS;
        return head(-me.position, going_out);
    }
    // The rival that's nearest, or almost out already.
    let Some(rival) = rivals.iter().min_by_key(|rival| {
        let to_edge = radius - rival.position.length();
        FloatOrd(rival.position.distance(me.position) + 0.7 * to_edge)
    }) else {
        return head(-me.position, false);
    };
    let there = rival.position + rival.total_velocity() * 0.12;
    let outwards = there.normalize_or(Vec2::X);
    let to_rival = there - me.position;
    let gap = to_rival.length();
    // How well a shove from here sends the rival out: 1 is straight out.
    let aim = to_rival.normalize_or_zero().dot(outwards);
    if aim < 0.2 && gap > 3.0 * WRESTLER_RADIUS {
        // Go round to the rival's inside first.
        return head(
            there - outwards * 3.0 * WRESTLER_RADIUS - me.position,
            false,
        );
    }
    let lands = me.position + to_rival.normalize_or_zero() * CHARGE_LENGTH;
    let safe = lands.length() < radius - WRESTLER_RADIUS || gap < CHARGE_LENGTH * 0.5;
    head(to_rival, gap < CHARGE_RANGE && aim > 0.2 && safe)
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{cushion_target, fight};
    use crate::config::CUSHION_REACH;
    use crate::wrestler::{SumoWrestlerState, step_wrestler};

    fn standing(x: f32, y: f32) -> SumoWrestlerState {
        SumoWrestlerState::standing(Vec2::new(x, y), 0.0)
    }

    #[test]
    fn a_bot_beside_the_ring_throws_at_whoever_is_nearest_the_edge_to_shove_them_out() {
        let (inner, outer) = (standing(20.0, 0.0), standing(0.0, 140.0));
        let target = cushion_target(&[inner, outer]).unwrap();
        let away = outer.position - target;
        assert!(away.length() < CUSHION_REACH && away.y > 0.0, "{target}");
        assert_eq!(cushion_target(&[]), None);
    }

    #[test]
    fn a_bot_shoved_towards_the_edge_saves_itself() {
        let mut me = standing(120.0, 0.0);
        me.knockback = Vec2::X * 150.0;
        for _ in 0..256 {
            me = step_wrestler(me, fight(me, &[], 172.0), 1.0 / 128.0);
            assert!(me.position.length() < 172.0, "{me:?}");
        }
        assert!(me.position.length() < 100.0, "{me:?}");
    }

    #[test]
    fn a_bot_charges_a_rival_thats_between_it_and_the_edge_but_not_one_thats_further_in() {
        let near_edge = fight(standing(60.0, 0.0), &[standing(110.0, 0.0)], 172.0);
        assert!(near_edge.dash && near_edge.direction().x > 0.9);
        let further_in = fight(standing(110.0, 0.0), &[standing(60.0, 0.0)], 172.0);
        assert!(!further_in.dash);
    }
}
