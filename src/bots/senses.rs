//! What bots work out from what they see, shared by the minigames' brains.

use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;

/// How fast something moves is averaged over about this long, in seconds. Everyone else's
/// positions only change once a frame, not every tick, so the speed over one tick means nothing.
const AVERAGED_OVER: f32 = 0.12;

/// Works out how fast things move from where they were, since joiners aren't told.
#[derive(Debug, Default)]
pub(super) struct Speeds {
    seen: EntityHashMap<(Vec3, Vec3)>,
}

impl Speeds {
    /// See `entity` at `position`, `dt` seconds after the last time, and return its velocity.
    /// A jump further than `teleport` (a respawn, say) isn't movement.
    pub(super) fn see(&mut self, entity: Entity, position: Vec3, teleport: f32, dt: f32) -> Vec3 {
        let (last, velocity) = self.seen.entry(entity).or_insert((position, Vec3::ZERO));
        let moved = position - *last;
        *last = position;
        if moved.length() > teleport || dt <= 0.0 {
            *velocity = Vec3::ZERO;
        } else {
            *velocity = velocity.lerp(moved / dt, (dt / AVERAGED_OVER).min(1.0));
        }
        *velocity
    }
}

/// Which way a ball flies, worked out from where it's been. Its speed doesn't matter for where it
/// ends up, so that isn't worked out.
#[derive(Debug, Default)]
pub(super) struct BallWatch {
    last: Option<Vec2>,
    direction: Option<Vec2>,
}

impl BallWatch {
    /// A ball has to move this far before its direction counts, in world units.
    const STEP: f32 = 3.0;
    /// Further than this at once and it was served again from the middle.
    const SERVED: f32 = 60.0;

    /// See the ball at `position`. Returns the direction it flies in, once that's known.
    pub(super) fn see(&mut self, position: Vec2) -> Option<Vec2> {
        let moved = position - *self.last.get_or_insert(position);
        if moved.length() > Self::SERVED {
            self.direction = None;
            self.last = Some(position);
        } else if moved.length() >= Self::STEP {
            self.direction = Some(moved.normalize());
            self.last = Some(position);
        }
        self.direction
    }
}

/// `value` bounced back and forth between `-limit` and `limit`, as a ball is by two walls.
pub(super) fn bounced(value: f32, limit: f32) -> f32 {
    let lap = (value + limit).rem_euclid(4.0 * limit);
    if lap <= 2.0 * limit {
        lap - limit
    } else {
        3.0 * limit - lap
    }
}

/// How hard to push to get from `from` to `to`, from -1 to 1: all the way until `slack` away, then
/// less and less, so it doesn't shake back and forth once it's there.
pub(super) fn push_towards(from: f32, to: f32, slack: f32) -> f32 {
    ((to - from) / slack).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{BallWatch, Speeds, bounced};

    #[test]
    fn a_ball_that_would_leave_comes_back_off_the_walls() {
        for (value, expected) in [
            (0.0, 0.0),
            (9.0, 9.0),
            (12.0, 8.0),
            (-13.0, -7.0),
            (31.0, -9.0),
            (45.0, 5.0),
        ] {
            let at = bounced(value, 10.0);
            assert!((at - expected).abs() < 1e-4, "{value} ended at {at}");
        }
    }

    #[test]
    fn the_balls_direction_is_known_once_it_has_moved_and_forgotten_when_its_served() {
        let mut watch = BallWatch::default();
        assert_eq!(watch.see(Vec2::ZERO), None);
        assert_eq!(watch.see(Vec2::new(1.0, 0.0)), None);
        assert_eq!(watch.see(Vec2::new(4.0, 0.0)), Some(Vec2::X));
        assert_eq!(watch.see(Vec2::new(200.0, 0.0)), None);
        assert_eq!(watch.see(Vec2::new(200.0, -5.0)), Some(Vec2::NEG_Y));
    }

    #[test]
    fn speeds_are_averaged_over_frames_and_a_respawn_isnt_movement() {
        let mut speeds = Speeds::default();
        let entity = Entity::from_raw_u32(1).unwrap();
        let dt = 1.0 / 128.0;
        let mut velocity = Vec3::ZERO;
        // 64 units a second, drawn at every other tick.
        for tick in 0..256 {
            let x = (tick / 2) as f32;
            velocity = speeds.see(entity, Vec3::X * x, 50.0, dt);
        }
        assert!((velocity.x - 64.0).abs() < 8.0, "{velocity}");
        assert_eq!(speeds.see(entity, Vec3::ZERO, 50.0, dt), Vec3::ZERO);
    }
}
