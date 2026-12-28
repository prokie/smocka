//! How bots ski: look ahead down the slope and go whichever way gets furthest without a fall.

use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use rand::RngExt;

use super::brain::play;
use crate::minigames::Minigame;
use crate::minigames::skiing::SkiInput;
use crate::minigames::skiing::movement::autopilot;
use crate::minigames::skiing::skier::SkierState;
use crate::minigames::skiing::slope::Course;

/// How long a bot sticks with what it picked, in ticks. The longer, the later it sees a tree.
const THINK_EVERY: std::ops::RangeInclusive<u32> = 10..=26;
/// How often a bot stands up although it could stay in its tuck.
const STANDS_UP: f64 = 0.2;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::Skiing, ski);
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    wanted: SkiInput,
    /// How many ticks until it thinks again.
    think_in: u32,
}

fn ski(
    course: Option<Single<&Course>>,
    skier: Single<(&SkierState, &mut ActionState<SkiInput>), With<InputMarker<SkiInput>>>,
    mut mind: Local<Mind>,
) {
    let Some(course) = course else {
        return;
    };
    let (state, mut input) = skier.into_inner();
    if mind.think_in == 0 {
        let mut rng = rand::rng();
        mind.think_in = rng.random_range(THINK_EVERY);
        mind.wanted = autopilot::choose(*state, &course);
        mind.wanted.tuck &= !rng.random_bool(STANDS_UP);
    }
    mind.think_in -= 1;
    input.0 = mind.wanted;
}
