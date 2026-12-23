//! What Pong Royale's hits and lost lives look like: sparks off the paddles and walls, a burst in
//! the goal of whoever loses a life, and a bigger one when they go out. How they shake the camera
//! is in [`sounds`](crate::minigames::pong_royale::sounds). All local to each peer.

use bevy::prelude::*;

use super::labels::SideLabel;
use crate::minigames::bursts::{Bursts, Throw};
use crate::minigames::lighting::brighter;
use crate::minigames::paddle_model::ball_height;
use crate::minigames::pong_royale::arena::Side;
use crate::minigames::pong_royale::config::{ARENA_HALF, BALL_MAX_SPEED, BALL_SIZE};
use crate::minigames::pong_royale::paddles::Paddle;
use crate::minigames::pong_royale::sounds::{BallBounced, Bounce, LifeLost, WentOut};
use crate::minigames::tabletop::{from_world, to_world};
use crate::players::player_color;

const WALL_SPARK_COLOR: Color = Color::srgb(0.72, 0.48, 1.0);
/// How much brighter than their colours these are, to glow.
const SPARK_GLOW: f32 = 6.0;
const FLASH_GLOW: f32 = 4.0;
/// How many sparks the slowest and fastest paddle hits throw, and any hit on a wall.
const PADDLE_SPARKS: (f32, f32) = (7.0, 20.0);
const WALL_SPARKS: usize = 5;

/// Shows effects for what the ball does.
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(show_bounce);
        app.add_observer(show_lost_life);
        app.add_observer(show_going_out);
    }
}

fn show_bounce(
    bounced: On<BallBounced>,
    paddles: Query<(&Paddle, &Transform)>,
    mut bursts: Bursts,
) {
    let at = to_world(bounced.position, ball_height(BALL_SIZE));
    let inward = -bounced.position;
    if bounced.off == Bounce::Wall {
        let throw = Throw {
            count: WALL_SPARKS,
            speed: 2.6,
            towards: inward,
            lasts: 0.3,
        };
        bursts.shards(at, brighter(WALL_SPARK_COLOR, SPARK_GLOW), throw);
        return;
    }
    let from = |place: &Transform| from_world(place.translation).distance(bounced.position);
    let paddle = paddles
        .iter()
        .min_by(|(_, a), (_, b)| from(a).total_cmp(&from(b)))
        .map(|(paddle, _)| paddle);
    let color = paddle.map_or(Color::WHITE, |paddle| player_color(paddle.color));
    let hard = (bounced.speed / BALL_MAX_SPEED).clamp(0.0, 1.0);
    let throw = Throw {
        count: PADDLE_SPARKS.0.lerp(PADDLE_SPARKS.1, hard) as usize,
        speed: 3.0 + 5.0 * hard,
        towards: paddle.map_or(inward, |paddle| -paddle.side.normal()),
        lasts: 0.4,
    };
    bursts.shards(at, brighter(color, SPARK_GLOW), throw);
    let flash = brighter(color.with_alpha(0.7), FLASH_GLOW);
    bursts.light(at, flash, (0.14, 0.34 + 0.3 * hard), 0.18);
}

/// A burst `along` the goal line of `side`, `size` times the usual.
fn burst_in_goal(bursts: &mut Bursts, side: Side, along: f32, color: Color, size: f32) {
    let position = side.normal() * ARENA_HALF + side.tangent() * along;
    let throw = Throw {
        count: (24.0 * size) as usize,
        speed: 6.5 * size,
        towards: -side.normal(),
        lasts: 0.7 * size,
    };
    let at = to_world(position, 0.25);
    bursts.shards(at, brighter(color, SPARK_GLOW), throw);
    let flash = brighter(color.with_alpha(0.75), FLASH_GLOW);
    bursts.light(at, flash, (0.25, 1.1 * size), 0.36);
    bursts.ring(to_world(position, 0.05), flash, (0.3, 2.4 * size), 0.5);
}

fn show_lost_life(lost: On<LifeLost>, mut bursts: Bursts) {
    let color = player_color(lost.color);
    burst_in_goal(&mut bursts, lost.side, lost.along, color, 1.0);
}

/// Their paddle may be gone already, but their label stays.
fn show_going_out(out: On<WentOut>, labels: Query<&SideLabel>, mut bursts: Bursts) {
    let color = labels
        .iter()
        .find(|label| label.side == out.side)
        .map_or(Color::WHITE, |label| player_color(label.color));
    burst_in_goal(&mut bursts, out.side, 0.0, color, 1.5);
}
