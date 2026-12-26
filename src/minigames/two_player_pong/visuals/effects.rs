//! What Pong's hits and goals look like: sparks off the paddles and walls, and a burst in the goal
//! in the colour of whoever scored. A goal also holds the picture for a moment and shakes the
//! camera (see [`impact`](crate::minigames::impact)). All local to each peer.

use bevy::prelude::*;

use crate::config::display::VIEW_WIDTH;
use crate::minigames::bursts::{Bursts, Throw};
use crate::minigames::impact::Impact;
use crate::minigames::lighting::brighter;
use crate::minigames::paddle_model::ball_height;
use crate::minigames::tabletop::to_world;
use crate::minigames::two_player_pong::config::{BALL_MAX_SPEED, BALL_SIZE};
use crate::minigames::two_player_pong::paddles::Paddle;
use crate::minigames::two_player_pong::sounds::{BallBounced, Bounce, GoalSeen};
use crate::players::player_color;

const WALL_SPARK_COLOR: Color = Color::srgb(0.40, 0.70, 1.0);
/// How much brighter than their colours these are, to glow.
const SPARK_GLOW: f32 = 6.0;
const FLASH_GLOW: f32 = 4.0;
/// How many sparks the slowest and fastest paddle hits throw, and any hit on a wall.
const PADDLE_SPARKS: (f32, f32) = (7.0, 20.0);
const WALL_SPARKS: usize = 5;

const GOAL_SHARDS: usize = 34;
const GOAL_SHAKE: f32 = 0.6;

/// Shows effects for what the ball does.
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(show_bounce);
        app.add_observer(show_goal);
    }
}

fn show_bounce(bounced: On<BallBounced>, paddles: Query<&Paddle>, mut bursts: Bursts) {
    let at = to_world(bounced.position, ball_height(BALL_SIZE));
    match bounced.off {
        Bounce::Paddle => {
            // Only the paddle on this half can have hit it.
            let color = paddles
                .iter()
                .find(|paddle| paddle.side.x_pos() * bounced.position.x > 0.0)
                .map_or(Color::WHITE, |paddle| player_color(paddle.color));
            let hard = (bounced.speed / BALL_MAX_SPEED).clamp(0.0, 1.0);
            let throw = Throw {
                count: PADDLE_SPARKS.0.lerp(PADDLE_SPARKS.1, hard) as usize,
                speed: 3.0 + 5.0 * hard,
                towards: Vec2::X * -bounced.position.x.signum(),
                lasts: 0.4,
            };
            bursts.shards(at, brighter(color, SPARK_GLOW), throw);
            let flash = brighter(color.with_alpha(0.7), FLASH_GLOW);
            bursts.light(at, flash, (0.14, 0.34 + 0.3 * hard), 0.18);
            if hard > 0.35 {
                bursts.flash_light(at + Vec3::Y * 0.35, color, 45_000.0 * hard, 5.0, 0.22);
            }
        }
        Bounce::Wall => {
            let throw = Throw {
                count: WALL_SPARKS,
                speed: 2.6,
                towards: Vec2::Y * -bounced.position.y.signum(),
                lasts: 0.3,
            };
            bursts.shards(at, brighter(WALL_SPARK_COLOR, SPARK_GLOW), throw);
        }
    }
}

fn show_goal(
    goal: On<GoalSeen>,
    paddles: Query<&Paddle>,
    mut bursts: Bursts,
    mut impact: ResMut<Impact>,
) {
    let color = paddles
        .iter()
        .find(|paddle| paddle.side == goal.scorer)
        .map_or(Color::WHITE, |paddle| player_color(paddle.color));
    // It goes in at the other end.
    let end = goal.scorer.opponent().x_pos().signum();
    let position = Vec2::new(end * VIEW_WIDTH / 2.0, goal.y);
    let at = to_world(position, 0.25);
    let throw = Throw {
        count: GOAL_SHARDS,
        speed: 9.0,
        towards: Vec2::X * -end,
        lasts: 0.85,
    };
    bursts.shards(at, brighter(color, SPARK_GLOW), throw);
    let flash = brighter(color.with_alpha(0.75), FLASH_GLOW);
    bursts.light(at, flash, (0.3, 1.5), 0.4);
    let ring = to_world(position, 0.05);
    bursts.ring(ring, flash, (0.4, 3.4), 0.55);
    bursts.flash_light(to_world(position, 0.75), color, 110_000.0, 9.0, 0.45);
    impact.knockout(GOAL_SHAKE);
}
