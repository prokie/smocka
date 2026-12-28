//! Pong Royale's sizes, speeds and rules. Sizes are in world units, speeds in world units per
//! second, and angles in radians.
//!
//! The arena is a regular polygon with one goal per player (3–8 players), or a square with two
//! opposing goals and two side walls for 2 players. Each elimination removes a side and shrinks
//! the polygon down to the remaining players.

use std::time::Duration;

use smocka_shared::config::network::TICK_RATE;

/// The fewest players Pong Royale can start with.
pub const MIN_PLAYERS: usize = 2;
/// The most players who can play Pong Royale at once (an octagon).
pub const MAX_PLAYERS: usize = 8;

/// How thick the side walls are in the 2-player square arena. They stand just inside the side
/// edges.
pub const WALL_THICKNESS: f32 = 6.0;

/// How far inward from each goal line a paddle's centre sits.
pub const PADDLE_INSET: f32 = 12.0;
/// Paddle length (along its side) and thickness.
pub const PADDLE_LENGTH: f32 = 48.0;
pub const PADDLE_THICKNESS: f32 = 8.0;
pub const PADDLE_SPEED: f32 = 380.0;

/// Ball width and height.
pub const BALL_SIZE: f32 = 8.0;
/// Ball speed when it's served from the centre.
pub const BALL_SERVE_SPEED: f32 = 160.0;
/// A serve goes towards a player's goal, between these angles off straight at it, to either side.
pub const BALL_SERVE_MIN_ANGLE: f32 = 10.0_f32.to_radians();
pub const BALL_SERVE_MAX_ANGLE: f32 = 30.0_f32.to_radians();
/// Each paddle hit multiplies the ball's speed by this, up to [`BALL_MAX_SPEED`].
pub const BALL_HIT_SPEEDUP: f32 = 1.08;
/// The ball never gets faster than this. Keep it below `(PADDLE_THICKNESS + BALL_SIZE) *
/// TICK_RATE`, or it can jump through a paddle in one tick: `step_ball` checks.
pub const BALL_MAX_SPEED: f32 = 480.0;
/// The steepest angle the ball leaves a paddle at, off straight back across the arena. Hitting the
/// ball with a paddle's end sends it towards a neighbour's goal.
pub const BALL_MAX_BOUNCE_ANGLE: f32 = 45.0_f32.to_radians();

/// How long play pauses after a knockout or disconnect while the polygon shrinks and cameras turn.
pub const RESHAPE_PAUSE: Duration = Duration::from_millis(750);

/// Lives each player starts with, unless the host picks another number in the lobby.
pub const LIVES: u32 = 3;
pub const MIN_LIVES: u32 = 1;
pub const MAX_LIVES: u32 = 9;

// The ball can't skip through a paddle in one tick.
const _: () = assert!(BALL_MAX_SPEED < (PADDLE_THICKNESS + BALL_SIZE) * TICK_RATE as f32);
