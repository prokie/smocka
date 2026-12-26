//! What Pong Royale's hits and lost lives look like: sparks off the paddles, walls, and corner
//! posts, a burst in the goal of whoever loses a life, and a bigger one when they go out. How they
//! shake the camera is in [`sounds`](crate::minigames::pong_royale::sounds). All local to each
//! peer.

use bevy::prelude::*;

use crate::minigames::bursts::{Bursts, Throw};
use crate::minigames::lighting::brighter;
use crate::minigames::paddle_model::ball_height;
use crate::minigames::pong_royale::config::{BALL_MAX_SPEED, BALL_SIZE};
use crate::minigames::pong_royale::paddles::Paddle;
use crate::minigames::pong_royale::sounds::{BallBounced, Bounce, LifeLost, WentOut};
use crate::minigames::tabletop::{from_world, to_world};
use crate::players::player_color;

const WALL_SPARK_COLOR: Color = Color::srgb(0.72, 0.48, 1.0);
/// How much brighter than their colours these are, to glow.
const SPARK_GLOW: f32 = 6.0;
const FLASH_GLOW: f32 = 4.0;
/// How many sparks the slowest and fastest paddle hits throw, and any hit on a wall or post.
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
    let nearest = paddles
        .iter()
        .min_by(|(_, a), (_, b)| from(a).total_cmp(&from(b)));
    let color = nearest.map_or(Color::WHITE, |(paddle, _)| player_color(paddle.color));
    let towards = nearest.map_or(inward, |(_, place)| {
        -from_world(place.translation).normalize_or(inward)
    });
    let hard = (bounced.speed / BALL_MAX_SPEED).clamp(0.0, 1.0);
    let throw = Throw {
        count: PADDLE_SPARKS.0.lerp(PADDLE_SPARKS.1, hard) as usize,
        speed: 3.0 + 5.0 * hard,
        towards,
        lasts: 0.4,
    };
    bursts.shards(at, brighter(color, SPARK_GLOW), throw);
    let flash = brighter(color.with_alpha(0.7), FLASH_GLOW);
    bursts.light(at, flash, (0.14, 0.34 + 0.3 * hard), 0.18);
    if hard > 0.35 {
        bursts.flash_light(at + Vec3::Y * 0.35, color, 45_000.0 * hard, 5.0, 0.22);
    }
}

/// A burst at `position` along a goal line, throwing sparks along `inward`, `size` times the usual.
fn burst_in_goal(bursts: &mut Bursts, position: Vec2, inward: Vec2, color: Color, size: f32) {
    let throw = Throw {
        count: (24.0 * size) as usize,
        speed: 6.5 * size,
        towards: inward,
        lasts: 0.7 * size,
    };
    let at = to_world(position, 0.25);
    bursts.shards(at, brighter(color, SPARK_GLOW), throw);
    let flash = brighter(color.with_alpha(0.75), FLASH_GLOW);
    bursts.light(at, flash, (0.25, 1.1 * size), 0.36);
    bursts.ring(to_world(position, 0.05), flash, (0.3, 2.4 * size), 0.5);
    bursts.flash_light(
        to_world(position, 0.75),
        color,
        90_000.0 * size,
        7.5 * size,
        0.4 * size,
    );
}

fn show_lost_life(lost: On<LifeLost>, mut bursts: Bursts) {
    let color = player_color(lost.color);
    burst_in_goal(&mut bursts, lost.position, lost.inward, color, 1.0);
}

fn show_going_out(out: On<WentOut>, mut bursts: Bursts) {
    let color = player_color(out.color);
    burst_in_goal(&mut bursts, out.position, out.inward, color, 1.5);
}
