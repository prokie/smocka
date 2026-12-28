//! Looking and walking in first person, shared by the 3D minigames' brains. Both measure where one
//! looks the same way: a yaw counter-clockwise from -Z, and a pitch up from level.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use crate::controls::AnalogAxis;

/// Where someone looks, in radians.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Look {
    pub yaw: f32,
    pub pitch: f32,
}

/// `angle` as the short way round, from -π to π.
fn short_way(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Look {
    /// From an eye at `from` straight at `to`.
    pub fn at(from: Vec3, to: Vec3) -> Self {
        let there = to - from;
        Self {
            yaw: (-there.x).atan2(-there.z),
            pitch: there.y.atan2(there.xz().length()),
        }
    }

    /// Along `way`, as x and z, and level.
    pub fn along(way: Vec2) -> Self {
        Self::at(Vec3::ZERO, Vec3::new(way.x, 0.0, way.y))
    }

    /// How far the head has to turn from here to `other`, in radians.
    pub fn angle_to(self, other: Self) -> f32 {
        short_way(other.yaw - self.yaw).hypot(other.pitch - self.pitch)
    }

    /// Turn towards `goal` for `dt` seconds: quickly while it's far off, at most `speed` radians a
    /// second, then slower and slower, as a hand on a mouse does.
    pub fn turn_towards(&mut self, goal: Self, speed: f32, dt: f32) {
        let turn = |off: f32| (off * 12.0).clamp(-speed, speed) * dt;
        self.yaw = short_way(self.yaw + turn(short_way(goal.yaw - self.yaw)));
        self.pitch += turn(goal.pitch - self.pitch);
    }

    /// The controls (right, and forwards) that walk along `way`, as x and z, while looking here.
    pub fn steer(self, way: Vec2) -> (AnalogAxis, AnalogAxis) {
        let (sin, cos) = self.yaw.sin_cos();
        (
            AnalogAxis::from_f32(way.dot(Vec2::new(cos, -sin))),
            AnalogAxis::from_f32(way.dot(Vec2::new(-sin, -cos))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Look;

    #[test]
    fn turning_goes_the_short_way_and_arrives() {
        let mut look = Look {
            yaw: 3.0,
            pitch: 0.0,
        };
        let goal = Look {
            yaw: -3.0,
            pitch: 0.4,
        };
        for _ in 0..64 {
            look.turn_towards(goal, 6.0, 1.0 / 128.0);
            assert!(look.yaw.abs() > 2.9, "the long way round: {look:?}");
        }
        assert!(look.angle_to(goal) < 0.01, "{look:?}");
    }
}
