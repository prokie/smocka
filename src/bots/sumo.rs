//! How bots wrestle: get between a rival and the middle of the ring, then charge.

use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use rand::RngExt;

use super::brain::play;
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::sumo::SumoInput;
use crate::minigames::sumo::config::{KNOCKBACK_DECELERATION, WRESTLER_RADIUS};
use crate::minigames::sumo::round::SumoPlatform;
use crate::minigames::sumo::wrestler::{SumoWrestler, SumoWrestlerState};

/// How close to the edge a bot dares go, in world units.
const EDGE: f32 = 26.0;
/// How far a charge takes a wrestler that hits nobody, about, in world units.
const CHARGE_LENGTH: f32 = 90.0;
/// How far away a rival can be for a bot to charge, in world units.
const CHARGE_RANGE: f32 = 80.0;
/// How long a bot waits between charges at least, on top of the time it takes to get its breath
/// back, in seconds.
const HESITATION: std::ops::Range<f32> = 0.0..1.2;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::Sumo, wrestle);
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

    use super::fight;
    use crate::minigames::sumo::wrestler::{SumoWrestlerState, step_wrestler};

    fn standing(x: f32, y: f32) -> SumoWrestlerState {
        SumoWrestlerState::standing(Vec2::new(x, y), 0.0)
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
