//! How bots play two-player Pong: work out where the ball will cross their side, and be there.

use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use rand::RngExt;

use super::brain::play;
use super::senses::{BallWatch, bounced, push_towards};
use crate::controls::AnalogAxis;
use crate::minigames::Minigame;
use crate::minigames::two_player_pong::PongInput;
use crate::minigames::two_player_pong::ball::BallPosition;
use crate::minigames::two_player_pong::config::{BALL_MAX_Y, BALL_SIZE, PADDLE_HEIGHT};
use crate::minigames::two_player_pong::paddles::PaddlePosition;

/// How far from its middle a bot may try to hit the ball with its paddle, as a share of how far
/// off it can be and still hit it. It never misses at 1...
const AIM_ERROR: f32 = 1.0;
/// ...but this much is added each time it hits the ball, as that gets faster and faster. So
/// rallies between bots end too.
const AIM_ERROR_PER_HIT: f32 = 0.1;
/// A bot slows down this close to where it wants its paddle, in world units.
const SLACK: f32 = 6.0;

pub(super) fn plugin(app: &mut App) {
    play(app, Minigame::TwoPlayerPong, play_pong);
}

/// What a bot remembers between ticks.
#[derive(Debug, Default)]
struct Mind {
    ball: BallWatch,
    /// Whether the ball was coming this way last tick.
    coming: bool,
    /// How often it has come this way since it was served.
    rally: u8,
    /// How far from the middle of its paddle it means to take the ball this time.
    off_centre: f32,
}

fn play_pong(
    ball: Option<Single<&BallPosition>>,
    paddle: Single<(&PaddlePosition, &mut ActionState<PongInput>), With<InputMarker<PongInput>>>,
    mut mind: Local<Mind>,
) {
    let (paddle, mut input) = paddle.into_inner();
    let ball = ball.map(|ball| ball.0);
    let crosses = ball.and_then(|ball| {
        let Some(direction) = mind.ball.see(ball) else {
            // Just served.
            mind.rally = 0;
            return None;
        };
        crossing_height(ball, direction, paddle.0.x)
    });
    if crosses.is_some() && !mind.coming {
        let error = AIM_ERROR + AIM_ERROR_PER_HIT * f32::from(mind.rally);
        let reach = error * (PADDLE_HEIGHT + BALL_SIZE) / 2.0;
        mind.rally = mind.rally.saturating_add(1);
        mind.off_centre = rand::rng().random_range(-reach..=reach);
    }
    mind.coming = crosses.is_some();
    // Wait near the middle while the ball goes the other way.
    let target = crosses.map_or(0.0, |y| y + mind.off_centre);
    input.0 = PongInput {
        y: AnalogAxis::from_f32(push_towards(paddle.0.y, target, SLACK)),
    };
}

/// How high a ball at `ball` flying in `direction` is when it gets to `x`, after bouncing off the
/// walls on the way. `None` if it flies away from there.
fn crossing_height(ball: Vec2, direction: Vec2, x: f32) -> Option<f32> {
    let away = x - ball.x;
    (direction.x * away > 0.0)
        .then(|| bounced(ball.y + direction.y / direction.x * away, BALL_MAX_Y))
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::crossing_height;
    use crate::minigames::two_player_pong::config::BALL_MAX_Y;

    #[test]
    fn the_ball_is_met_where_it_crosses_even_off_a_wall() {
        let at = crossing_height(Vec2::ZERO, Vec2::new(1.0, 0.5), 100.0).unwrap();
        assert!((at - 50.0).abs() < 1e-3, "{at}");
        // Straight for 10 above the top wall, so it's 10 below it.
        let steep = Vec2::new(1.0, (BALL_MAX_Y + 10.0) / 100.0);
        let at = crossing_height(Vec2::ZERO, steep, 100.0).unwrap();
        assert!((at - (BALL_MAX_Y - 10.0)).abs() < 1e-3, "{at}");
        assert_eq!(crossing_height(Vec2::ZERO, Vec2::NEG_X, 100.0), None);
    }
}
