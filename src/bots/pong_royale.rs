//! How bots play Pong Royale: guard their own side of the arena.

use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use rand::RngExt;

use super::brain::play;
use super::senses::{BallWatch, bounced, push_towards};
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::pong_royale::RoyaleInput;
use crate::minigames::pong_royale::arena::ArenaLayout;
use crate::minigames::pong_royale::config::{BALL_SIZE, PADDLE_LENGTH};
use crate::minigames::pong_royale::paddles::{Paddle, PaddlePosition};
use crate::minigames::pong_royale::play::{ArenaState, BallPosition};

/// How far from its middle a bot may try to hit the ball with its paddle, as a share of how far
/// off it can be and still hit it. A bit over 1, so it sometimes misses.
const AIM_ERROR: f32 = 1.25;
/// A bot slows down this close to where it wants its paddle, in world units.
const SLACK: f32 = 6.0;
/// While the ball isn't coming its way, a bot moves this share of the way from the middle of its
/// side towards the ball.
const SHADOWING: f32 = 0.4;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::PongRoyale, play_royale);
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    ball: BallWatch,
    /// Whether the ball was coming this way last tick.
    coming: bool,
    /// How far from the middle of its paddle it means to take the ball this time.
    off_centre: f32,
}

type Me<'w> = (
    &'w Paddle,
    &'w PaddlePosition,
    &'w mut ActionState<RoyaleInput>,
);

fn play_royale(
    arena: Option<Single<&ArenaState>>,
    ball: Option<Single<&BallPosition>>,
    paddle: Single<Me, With<InputMarker<RoyaleInput>>>,
    mut mind: Local<Mind>,
) {
    let (paddle, along, mut input) = paddle.into_inner();
    let (Some(arena), Some(ball)) = (arena, ball) else {
        return;
    };
    let (layout, ball) = (arena.layout(), ball.0);
    let crosses = mind
        .ball
        .see(ball)
        .and_then(|direction| crossing_point(layout, paddle.seat, ball, direction));
    if crosses.is_some() && !mind.coming {
        let reach = AIM_ERROR * (PADDLE_LENGTH + BALL_SIZE) / 2.0;
        mind.off_centre = rand::rng().random_range(-reach..=reach);
    }
    mind.coming = crosses.is_some();
    let target = match crosses {
        Some(point) => point + mind.off_centre,
        None => ball.dot(layout.seat_tangent(paddle.seat)) * SHADOWING,
    };
    input.0 = RoyaleInput {
        x: AnalogAxis::from_f32(push_towards(along.0, target, SLACK)),
    };
}

/// How far along `seat`'s side a ball at `ball` flying in `direction` gets to its paddle. `None`
/// if it doesn't: it flies away, or into another side first.
fn crossing_point(layout: ArenaLayout, seat: u8, ball: Vec2, direction: Vec2) -> Option<f32> {
    let (normal, tangent) = (layout.seat_normal(seat), layout.seat_tangent(seat));
    let outwards = direction.dot(normal);
    if outwards <= 0.05 {
        return None;
    }
    let to_go = (layout.paddle_distance() - ball.dot(normal)) / outwards;
    if to_go < 0.0 {
        return None;
    }
    let mut along = ball.dot(tangent) + direction.dot(tangent) * to_go;
    if !layout.wall_normals().is_empty() {
        along = bounced(along, layout.wall_reach());
    }
    (along.abs() <= layout.goal_half_width() + BALL_SIZE).then_some(along)
}

#[cfg(test)]
mod tests {
    use super::crossing_point;
    use crate::minigames::pong_royale::arena::ArenaLayout;

    #[test]
    fn only_the_player_the_ball_flies_at_goes_for_it() {
        for players in 2..=8 {
            let layout = ArenaLayout::for_players(players);
            for target in 0..players {
                let direction = layout.seat_normal(target);
                for seat in 0..players {
                    let at = crossing_point(layout, seat, direction * 10.0, direction);
                    assert_eq!(
                        at.is_some(),
                        seat == target,
                        "{players} players, seat {seat}"
                    );
                    assert!(at.is_none_or(|along| along.abs() < 1e-3));
                }
            }
        }
    }
}
