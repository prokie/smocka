//! Pong's sounds: the ball hitting a paddle or a wall, and goals. A fast paddle hit also shakes the
//! camera a little. [`BallBounced`] and [`GoalSeen`] tell the visuals when to show them.
//!
//! Only the host simulates the ball, so every peer works bounces out from where it draws the ball:
//! a bounce is heard when the ball is seen to turn, even on a joiner whose ball is a moment behind
//! the host's. Goals come from the replicated [`PongScore`].

use bevy::prelude::*;

use super::PHASE;
use super::ball::Ball;
use super::config::{BALL_MAX_SPEED, BALL_MAX_Y, PADDLE_X_OFFSET};
use super::paddles::Side;
use super::score::PongScore;
use crate::minigames::impact::{Impact, fast_hit_shake};
use crate::minigames::tabletop::from_world;
use crate::sound::{play_sound, play_varied_sound};

const PADDLE_HIT_SOUND: &str = "minigames/two_player_pong/paddle_hit.wav";
const WALL_BOUNCE_SOUND: &str = "minigames/two_player_pong/wall_bounce.wav";
const GOAL_SOUND: &str = "minigames/two_player_pong/goal.wav";

const PADDLE_HIT_VOLUME: f32 = 0.5;
const WALL_BOUNCE_VOLUME: f32 = 0.4;
const GOAL_VOLUME: f32 = 0.5;

/// The ball only turns back along x at a paddle, so turning further out than this is a paddle hit.
/// Halfway leaves room for the ball being drawn a little short of the paddle on the frame it turns.
const PADDLE_ZONE_X: f32 = PADDLE_X_OFFSET / 2.0;
/// Likewise along y at a wall.
const WALL_ZONE_Y: f32 = BALL_MAX_Y / 2.0;
/// A ball that moved further than this in a frame was served again from the centre: not a bounce.
/// As far as the fastest ball moves in a frame at 15 frames per second.
const SERVE_JUMP: f32 = BALL_MAX_SPEED / 15.0;

/// What the ball bounced off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bounce {
    Paddle,
    Wall,
}

/// Local only: triggered as the ball is seen to bounce.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct BallBounced {
    pub off: Bounce,
    /// Where it turned, in world units.
    pub position: Vec2,
    /// How fast it came in, in world units per second.
    pub speed: f32,
}

/// Local only: triggered as a goal is seen to count.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct GoalSeen {
    pub scorer: Side,
    /// How far along the goal line the ball was.
    pub y: f32,
}

/// Where the ball was drawn on the last frame, and which way it last moved along each axis: -1, 1,
/// or 0 before it has.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct BallTrack {
    last: Vec2,
    heading: Vec2,
    /// How fast it last moved, in world units per second. Leaves out the frame it bounced in, as
    /// it's drawn turning back partway through that one.
    speed: f32,
}

impl BallTrack {
    pub fn new(position: Vec2) -> Self {
        Self {
            last: position,
            heading: Vec2::ZERO,
            speed: 0.0,
        }
    }

    /// The track once the ball is drawn at `position`, `dt` seconds after the last frame, and what
    /// it bounced off since then, if anything. A ball that turned back at its last position bounced there: along x
    /// near a paddle, along y near a wall. A ball behind a paddle has got past it, so coming
    /// back from there is the ball being served again after a goal, not a bounce.
    pub fn moved_to(self, position: Vec2, dt: f32) -> (Self, Option<Bounce>) {
        let step = position - self.last;
        if step.length() > SERVE_JUMP {
            return (Self::new(position), None);
        }
        let turned = |step: f32, heading: f32| step * heading < 0.0;
        let bounce = if self.last.x.abs() > PADDLE_X_OFFSET {
            None
        } else if turned(step.x, self.heading.x) && self.last.x.abs() > PADDLE_ZONE_X {
            Some(Bounce::Paddle)
        } else if turned(step.y, self.heading.y) && self.last.y.abs() > WALL_ZONE_Y {
            Some(Bounce::Wall)
        } else {
            None
        };
        let heading = |step: f32, heading: f32| {
            if step == 0.0 { heading } else { step.signum() }
        };
        let speed = if bounce.is_some() || step == Vec2::ZERO || dt <= 0.0 {
            self.speed
        } else {
            step.length() / dt
        };
        let track = Self {
            last: position,
            heading: Vec2::new(
                heading(step.x, self.heading.x),
                heading(step.y, self.heading.y),
            ),
            speed,
        };
        (track, bounce)
    }
}

#[derive(Resource)]
struct PongSounds {
    paddle_hit: Handle<AudioSource>,
    wall_bounce: Handle<AudioSource>,
    goal: Handle<AudioSource>,
}

/// Plays Pong's sounds on every peer.
pub struct PongSoundsPlugin;

impl Plugin for PongSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_systems(
            Update,
            (hear_and_feel_bounces, play_goal_sound).run_if(in_state(PHASE)),
        );
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(PongSounds {
        paddle_hit: assets.load(PADDLE_HIT_SOUND),
        wall_bounce: assets.load(WALL_BOUNCE_SOUND),
        goal: assets.load(GOAL_SOUND),
    });
}

/// Follow where the ball is drawn (its `Transform`) and play a sound when it bounces, a little
/// higher or lower each time so a long rally doesn't repeat one sound. The faster a paddle hits it
/// back, the more the camera shakes.
fn hear_and_feel_bounces(
    time: Res<Time>,
    mut balls: Query<(Entity, &Transform, Option<&mut BallTrack>), With<Ball>>,
    sounds: Res<PongSounds>,
    mut impact: ResMut<Impact>,
    mut commands: Commands,
) {
    for (entity, transform, track) in &mut balls {
        let position = from_world(transform.translation);
        let Some(mut track) = track else {
            commands.entity(entity).insert(BallTrack::new(position));
            continue;
        };
        let turned_at = track.last;
        let bounce;
        (*track, bounce) = track.moved_to(position, time.delta_secs());
        if let Some(off) = bounce {
            commands.trigger(BallBounced {
                off,
                position: turned_at,
                speed: track.speed,
            });
        }
        match bounce {
            Some(Bounce::Paddle) => {
                play_varied_sound(&mut commands, &sounds.paddle_hit, PADDLE_HIT_VOLUME);
                if let Some(shake) = fast_hit_shake(track.speed, BALL_MAX_SPEED) {
                    impact.shake(shake);
                }
            }
            Some(Bounce::Wall) => {
                play_varied_sound(&mut commands, &sounds.wall_bounce, WALL_BOUNCE_VOLUME);
            }
            None => {}
        }
    }
}

/// Play the goal sound, and trigger [`GoalSeen`], when either side's score goes up. `seen` is the
/// score this peer last saw, so a new game's 0 – 0 makes no sound.
fn play_goal_sound(
    score: Option<Single<&PongScore>>,
    balls: Query<&BallTrack>,
    sounds: Res<PongSounds>,
    mut seen: Local<Option<PongScore>>,
    mut commands: Commands,
) {
    let Some(score) = score.map(|score| **score) else {
        return;
    };
    let scorer = seen.and_then(|seen| {
        [Side::Left, Side::Right]
            .into_iter()
            .find(|&side| score.of(side) > seen.of(side))
    });
    if let Some(scorer) = scorer {
        play_sound(&mut commands, &sounds.goal, GOAL_VOLUME);
        let y = balls.iter().next().map_or(0.0, |track| track.last.y);
        commands.trigger(GoalSeen { scorer, y });
    }
    *seen = Some(score);
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::{BallTrack, Bounce};
    use crate::minigames::two_player_pong::config::{BALL_MAX_Y, GOAL_X, PADDLE_X_OFFSET};

    /// What `BallTrack` heard while the ball was drawn at each of `positions` in turn.
    fn bounces(positions: &[Vec2]) -> Vec<Option<Bounce>> {
        let mut track = BallTrack::new(positions[0]);
        positions[1..]
            .iter()
            .map(|&position| {
                let bounce;
                (track, bounce) = track.moved_to(position, 0.01);
                bounce
            })
            .collect()
    }

    #[test]
    fn a_ball_moving_straight_on_makes_no_sound() {
        let path = [Vec2::ZERO, Vec2::new(5.0, 2.0), Vec2::new(10.0, 4.0)];
        assert_eq!(bounces(&path), [None, None]);
    }

    #[test]
    fn turning_back_at_a_paddle_is_a_paddle_hit() {
        let x = PADDLE_X_OFFSET - 10.0;
        let path = [
            Vec2::new(x - 10.0, 0.0),
            Vec2::new(x, 2.0),
            Vec2::new(x - 10.0, 4.0),
            Vec2::new(x - 20.0, 6.0),
        ];
        assert_eq!(bounces(&path), [None, Some(Bounce::Paddle), None]);
    }

    #[test]
    fn a_hits_speed_is_how_fast_the_ball_came_in() {
        let x = PADDLE_X_OFFSET - 5.0;
        let mut track = BallTrack::new(Vec2::new(x - 10.0, 0.0));
        let mut bounce = None;
        // 5 units in 0.01 s is 500 units/s. It turns back during the last frame, so is only drawn
        // 1 unit further.
        for next in [x - 5.0, x, x - 1.0] {
            assert_eq!(bounce, None);
            (track, bounce) = track.moved_to(Vec2::new(next, 0.0), 0.01);
        }
        assert_eq!(bounce, Some(Bounce::Paddle));
        assert!((track.speed - 500.0).abs() < 0.1, "{track:?}");
    }

    #[test]
    fn turning_back_at_a_wall_is_a_wall_bounce() {
        let y = -BALL_MAX_Y;
        let path = [
            Vec2::new(0.0, y + 5.0),
            Vec2::new(5.0, y),
            Vec2::new(10.0, y + 5.0),
        ];
        assert_eq!(bounces(&path), [None, Some(Bounce::Wall)]);
    }

    #[test]
    fn a_frame_where_the_ball_stays_put_doesnt_count_as_turning() {
        let x = PADDLE_X_OFFSET - 10.0;
        let path = [
            Vec2::new(x - 10.0, 0.0),
            Vec2::new(x, 0.0),
            Vec2::new(x, 0.0),
            Vec2::new(x - 10.0, 0.0),
        ];
        assert_eq!(bounces(&path), [None, None, Some(Bounce::Paddle)]);
    }

    #[test]
    fn being_served_again_after_a_goal_is_not_a_bounce() {
        // The host puts the ball back in the centre on the tick it goes out, so it's last drawn
        // short of the goal line, down by the wall. Then it's served from the centre: going
        // the other way along x, and along y.
        let near_goal = |x: f32| Vec2::new(x, -BALL_MAX_Y + 5.0);
        let served = [Vec2::ZERO, Vec2::new(-5.0, 2.0), Vec2::new(-10.0, 4.0)];
        let on_host = [near_goal(GOAL_X - 10.0), near_goal(GOAL_X - 2.0)];
        assert_eq!(bounces(&[on_host.as_slice(), &served].concat()), [None; 4]);
        // A joiner draws it sliding back to the centre.
        let on_joiner = [
            near_goal(GOAL_X - 10.0),
            near_goal(GOAL_X - 2.0),
            Vec2::new(GOAL_X / 2.0, -BALL_MAX_Y / 2.0),
        ];
        assert_eq!(
            bounces(&[on_joiner.as_slice(), &served].concat()),
            [None; 5]
        );
    }

    #[test]
    fn jumping_back_to_centre_after_a_goal_freeze_is_not_a_paddle_hit() {
        let mut track = BallTrack::new(Vec2::new(PADDLE_X_OFFSET - 80.0, 0.0));
        let bounce;
        (track, bounce) = track.moved_to(Vec2::new(PADDLE_X_OFFSET - 30.0, 0.0), 0.01);
        assert_eq!(bounce, None);
        // Goal freeze hid the ball leaving the table; next visible frame is back at centre.
        let (_, bounce) = track.moved_to(Vec2::ZERO, 0.01);
        assert_eq!(bounce, None);
    }
}
