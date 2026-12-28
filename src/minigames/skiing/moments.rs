//! What just happened to a skier, for everyone's screen and speakers: worked out on each peer from
//! how the skiers it sees change, so nothing is sent.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::config::{GRADE, LANDING_HUMP_AIR_SECS};
use super::skier::{Skier, SkierState};
use super::{PHASE, SkiInput};

/// How long a skier must have been in the air for landing to be worth noticing, in seconds.
const AIR_FROM: f32 = 0.18;
/// How fast they must leave the snow for it to be a jump rather than a bump in it, in metres per
/// second.
const JUMP_FROM: f32 = 2.5;

/// Something that happens to a skier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Moment {
    /// Left the snow, by jumping or off a ramp.
    Jumped,
    /// Came down after this many seconds.
    Landed(f32),
    /// Hit something.
    Crashed,
    /// Went through a gate, or onto a ramp.
    Boosted,
    /// Stomped a clean straight landing after big air or a humpback.
    CleanLanding,
    /// Landed sideways after big air, scrubbing speed.
    CrookedLanding,
}

/// A [`Moment`] of one skier's. Triggered locally on every peer that draws the run.
#[derive(Event, Debug, Clone, Copy)]
pub(super) struct SkierMoment {
    pub moment: Moment,
    /// Whether it's this machine's player's.
    pub own: bool,
    pub state: SkierState,
}

/// How a skier was last frame.
#[derive(Component, Debug, Clone, Copy)]
struct LastSeen {
    state: SkierState,
    /// How long they've been in the air.
    air: f32,
}

impl LastSeen {
    /// What happened to a skier who's now `state`, `dt` seconds later.
    fn moments(&mut self, state: SkierState, dt: f32) -> impl Iterator<Item = Moment> + use<> {
        let before = *self;
        let crashed = state.tumble > before.state.tumble + 0.2;
        // Compared to the slope, which drops away under them.
        let leaving = state.rising + GRADE * state.velocity().y;
        let jumped = before.state.grounded && !state.grounded && leaving > JUMP_FROM && !crashed;
        let landed = !before.state.grounded && state.grounded && before.air >= AIR_FROM;
        let clean_landing =
            landed && before.air >= LANDING_HUMP_AIR_SECS && state.boost > before.state.boost + 0.2;
        let crooked_landing = landed
            && before.air >= LANDING_HUMP_AIR_SECS
            && !crashed
            && before.state.speed > 1.0
            && state.speed < before.state.speed * 0.90;
        *self = Self {
            state,
            air: if state.grounded { 0.0 } else { before.air + dt },
        };
        [
            jumped.then_some(Moment::Jumped),
            landed.then_some(Moment::Landed(before.air)),
            crashed.then_some(Moment::Crashed),
            // It only runs down, except when something tops it up.
            (!clean_landing && state.boost > before.state.boost + 0.2).then_some(Moment::Boosted),
            clean_landing.then_some(Moment::CleanLanding),
            crooked_landing.then_some(Moment::CrookedLanding),
        ]
        .into_iter()
        .flatten()
    }
}

/// Triggers [`SkierMoment`]s.
pub(super) struct MomentsPlugin;

impl Plugin for MomentsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, notice_moments.run_if(in_state(PHASE)));
    }
}

type SeenSkier = (
    Entity,
    &'static Skier,
    &'static SkierState,
    Option<&'static mut LastSeen>,
    Has<InputMarker<SkiInput>>,
);

fn notice_moments(time: Res<Time>, mut skiers: Query<SeenSkier>, mut commands: Commands) {
    for (entity, skier, &state, seen, own) in &mut skiers {
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(LastSeen { state, air: 0.0 });
            continue;
        };
        for moment in seen.moments(state, time.delta_secs()) {
            if own {
                debug!(
                    "You ({}) {moment:?} {:.0} m down, going {:.0} m/s",
                    skier.name,
                    state.down(),
                    state.speed
                );
            }
            commands.trigger(SkierMoment { moment, own, state });
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{LastSeen, Moment};
    use crate::minigames::skiing::config::{GATE_BOOST_TIME, TUMBLE_TIME};
    use crate::minigames::skiing::skier::SkierState;

    const SKIING: SkierState = SkierState {
        position: Vec3::ZERO,
        heading: 0.0,
        speed: 20.0,
        shove: 0.0,
        rising: -6.8,
        grounded: true,
        air_time: 0.0,
        boost: 0.0,
        tumble: 0.0,
        safe: 0.0,
        jump_ready: true,
    };

    fn moments(frames: &[SkierState]) -> Vec<Moment> {
        let mut seen = LastSeen {
            state: SKIING,
            air: 0.0,
        };
        frames
            .iter()
            .flat_map(|state| seen.moments(*state, 0.125).collect::<Vec<_>>())
            .collect()
    }

    #[test]
    fn a_jump_and_its_landing_are_noticed_once() {
        let up = SkierState {
            rising: -0.8,
            grounded: false,
            ..SKIING
        };
        assert_eq!(
            moments(&[SKIING, up, up, SKIING, SKIING]),
            [Moment::Jumped, Moment::Landed(0.25)]
        );
    }

    #[test]
    fn leaving_the_snow_over_a_bump_is_not_a_jump() {
        let off = SkierState {
            grounded: false,
            ..SKIING
        };
        assert_eq!(moments(&[off, SKIING]), []);
    }

    #[test]
    fn crashes_and_boosts_are_noticed_as_they_start() {
        let crashed = |tumble| SkierState {
            tumble,
            grounded: false,
            rising: 3.0,
            ..SKIING
        };
        assert_eq!(
            moments(&[crashed(TUMBLE_TIME), crashed(0.9)]),
            [Moment::Crashed]
        );
        let boosted = |boost| SkierState { boost, ..SKIING };
        assert_eq!(
            moments(&[boosted(GATE_BOOST_TIME), boosted(0.5)]),
            [Moment::Boosted]
        );
    }
}
