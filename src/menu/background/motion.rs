//! How everything that moves in the scene behind the menus moves.
//!
//! Where something is depends only on the time, so it can be checked for any moment, and is the
//! same in every picture `--shots` takes.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::island::{WATER_LEVEL, along, ground_height, path_radius, track_radius};
use crate::minigames::runner_figure::{RunnerLimbs, rotate_around};

/// How big the runners are, and how high the middle of `runner.glb`, which is its origin, is above
/// its feet at full size.
const RUNNER_SCALE: f32 = 0.82;
const RUNNER_MIDDLE: f32 = 0.75;
/// How far the runners' legs and arms swing, in radians, and how much of a swing they do per metre.
const LEG_SWING: f32 = 0.62;
const ARM_SWING: f32 = 0.55;
const STRIDE_PER_METRE: f32 = 4.6;
const STRIDE_BOB: f32 = 0.04;

/// The hurdles on the footpath, as angles around the island.
pub(super) const HURDLES: [f32; 7] = [0.15, 1.05, 2.0, 2.75, 3.75, 4.6, 5.45];
pub(super) const HURDLE_HEIGHT: f32 = 0.24;
/// How high the runners jump over them, and how far before and after them, in metres.
const JUMP_HEIGHT: f32 = 0.52;
const JUMP_REACH: f32 = 0.85;

const CAR_SCALE: f32 = 0.88;
/// Where on the clay the wrestlers' feet are, to each side.
const FOOT_APART: f32 = 0.22;
/// How long a knight takes from one blow to the next, in seconds.
const DUEL_SECS: f32 = 3.0;

/// What moves an entity. Replaces its [`Transform`] every frame.
#[derive(Component, Clone, Copy, Debug)]
#[require(Transform)]
pub(super) enum Motion {
    /// Drives around the road, `lane` metres outside its middle.
    Car { lane: f32, speed: f32, phase: f32 },
    /// Runs around the footpath, and jumps over the [`HURDLES`].
    Runner { speed: f32, phase: f32 },
    /// Stomps with one foot after the other, as sumo wrestlers do.
    Stomp { at: Transform, phase: f32 },
    /// Turns to one side and the other.
    Sway { at: Transform, by: f32, speed: f32 },
    /// A knight's sword arm, raised and brought down once every [`DUEL_SECS`].
    Strike { at: Transform, phase: f32 },
    /// A knight's shield arm, raised for the other's blow.
    Guard { at: Transform, phase: f32 },
    /// Turns around `axis` all the time, and rises and falls by `bob` metres.
    Spin {
        at: Transform,
        axis: Vec3,
        speed: f32,
        bob: f32,
    },
    /// Circles the island at sea or in the air, nose first, for models that face `+Z`.
    Circle {
        radius: f32,
        height: f32,
        speed: f32,
        phase: f32,
        scale: f32,
    },
    /// Rocks on the waves.
    Float { at: Transform, phase: f32 },
    /// A flame that flickers.
    Flicker { at: Transform, phase: f32 },
    /// A firefly that drifts around and up, and starts again at the bottom. It pulses.
    Firefly {
        angle: f32,
        radius: f32,
        height: f32,
        rise: f32,
        phase: f32,
    },
    /// Jumps for joy.
    Cheer { at: Transform, phase: f32 },
    /// Foam that washes up on the beach and back.
    Surf { phase: f32 },
}

/// Which way to turn a model that faces `+X` for it to face `toward`.
pub(super) fn facing_x(toward: Vec2) -> Quat {
    Quat::from_rotation_y((-toward.y).atan2(toward.x))
}

/// Which way to turn a model that faces `+Z` for it to face `toward`.
pub(super) fn facing_z(toward: Vec2) -> Quat {
    Quat::from_rotation_y(toward.x.atan2(toward.y))
}

/// How high above the footpath someone running along it is at `angle`, to clear the [`HURDLES`].
fn jump(angle: f32) -> f32 {
    let nearest = HURDLES
        .into_iter()
        .map(|hurdle| ((angle - hurdle + PI).rem_euclid(TAU) - PI).abs())
        .fold(f32::INFINITY, f32::min);
    let share = nearest * path_radius(angle) / JUMP_REACH;
    JUMP_HEIGHT * (1.0 - share * share).max(0.0)
}

/// How far a blow has got `turn` into it, from 0 to 1: from -1 with the sword raised to 1 with it
/// brought down, and 0 at rest.
fn blow(turn: f32) -> f32 {
    let ease = |from: f32, to: f32| {
        let share = ((turn - from) / (to - from)).clamp(0.0, 1.0);
        share * share * (3.0 - 2.0 * share)
    };
    -ease(0.05, 0.30) + 2.0 * ease(0.34, 0.42) - ease(0.50, 0.75)
}

impl Motion {
    pub(super) fn at(self, elapsed: f32) -> Transform {
        match self {
            Self::Car { lane, speed, phase } => {
                let angle = phase + elapsed * speed;
                let (place, onward) = along(|angle| track_radius(angle) + lane, angle);
                let rattle = 0.006 * (elapsed * 23.0 + phase * 3.0).sin();
                // Leans out of the turn.
                let roll = Quat::from_rotation_x(0.05);
                Transform::from_xyz(place.x, ground_height(place) + rattle.abs(), place.y)
                    .with_rotation(facing_x(onward * speed.signum()) * roll)
                    .with_scale(Vec3::splat(CAR_SCALE))
            }
            Self::Runner { speed, phase } => {
                let angle = phase + elapsed * speed;
                let (place, onward) = along(path_radius, angle);
                let jump = jump(angle);
                let bob = STRIDE_BOB * self.stride(elapsed).sin().abs();
                let height = ground_height(place) + RUNNER_MIDDLE * RUNNER_SCALE + jump + bob;
                Transform::from_xyz(place.x, height, place.y)
                    .with_rotation(facing_x(onward * speed.signum()))
                    .with_scale(Vec3::splat(RUNNER_SCALE))
            }
            Self::Stomp { at, phase } => {
                let sway = (elapsed * 1.9 + phase).sin();
                let lean = 0.24 * sway * sway.abs();
                // Around the foot that stays down, so that the other comes up.
                let foot = Vec3::Z * FOOT_APART * lean.signum();
                at * rotate_around(foot, Quat::from_rotation_x(lean))
            }
            Self::Sway { at, by, speed } => {
                at * Transform::from_rotation(Quat::from_rotation_y(by * (elapsed * speed).sin()))
            }
            Self::Strike { at, phase } => {
                let blow = blow((elapsed / DUEL_SECS + phase).rem_euclid(1.0));
                let swing = if blow < 0.0 { 1.0 } else { 0.75 };
                at * Transform::from_rotation(Quat::from_rotation_x(-blow * swing))
            }
            Self::Guard { at, phase } => {
                let raised = blow((elapsed / DUEL_SECS + phase).rem_euclid(1.0)).abs();
                at * Transform::from_xyz(0.16 * raised, 0.10 * raised, -0.12 * raised)
            }
            Self::Spin {
                at,
                axis,
                speed,
                bob,
            } => Transform {
                translation: at.translation + Vec3::Y * bob * (elapsed * 0.9 + speed * 40.0).sin(),
                rotation: at.rotation * Quat::from_axis_angle(axis, elapsed * speed),
                scale: at.scale,
            },
            Self::Circle {
                radius,
                height,
                speed,
                phase,
                scale,
            } => {
                let (place, onward) = along(|_| radius, phase + elapsed * speed);
                let bob = 0.25 * (elapsed * 0.6 + phase).sin();
                Transform::from_xyz(place.x, height + bob, place.y)
                    .with_rotation(facing_z(onward * speed.signum()))
                    .with_scale(Vec3::splat(scale))
            }
            Self::Float { at, phase } => {
                let rock = Quat::from_euler(
                    EulerRot::XYZ,
                    0.06 * (elapsed * 1.3 + phase).sin(),
                    0.0,
                    0.04 * (elapsed * 0.9 + phase).cos(),
                );
                let rise = Vec3::Y * 0.035 * (elapsed * 1.1 + phase).sin();
                Transform {
                    translation: at.translation + rise,
                    rotation: at.rotation * rock,
                    scale: at.scale,
                }
            }
            Self::Flicker { at, phase } => {
                let high = 1.0
                    + 0.16 * (elapsed * 11.0 + phase).sin()
                    + 0.08 * (elapsed * 17.3 + phase * 2.0).sin();
                let turn = Quat::from_rotation_y(elapsed * 2.0 + phase);
                Transform {
                    rotation: turn,
                    scale: at.scale * Vec3::new(1.0, high, 1.0),
                    ..at
                }
            }
            Self::Firefly {
                angle,
                radius,
                height,
                rise,
                phase,
            } => {
                let place = Vec2::from_angle(angle + elapsed * 0.12)
                    * (radius + 0.55 * (elapsed * 0.55 + phase).sin());
                let y = 0.6 + (height + rise * elapsed).rem_euclid(4.6);
                let pulse = 0.5 + 0.5 * (elapsed * 1.9 + phase).sin();
                Transform::from_xyz(place.x, y, place.y)
                    .with_scale(Vec3::splat(0.45 + 0.75 * pulse * pulse))
            }
            Self::Cheer { at, phase } => {
                let jump = 0.10 * (elapsed * 3.4 + phase).sin().max(0.0);
                at * Transform::from_xyz(0.0, jump, 0.0)
            }
            Self::Surf { phase } => {
                let wash = 0.5 + 0.5 * (elapsed * 0.75 + phase).sin();
                let spread = 1.0 + 0.022 * wash;
                Transform::from_xyz(0.0, WATER_LEVEL + 0.02, 0.0)
                    .with_scale(Vec3::new(spread, 1.0, spread))
            }
        }
    }

    /// How far a runner is into swinging its legs and arms, in radians.
    fn stride(self, elapsed: f32) -> f32 {
        match self {
            Self::Runner { speed, .. } => elapsed * speed.abs() * 5.0 * STRIDE_PER_METRE,
            _ => 0.0,
        }
    }

    /// How far a runner's left and right leg and left and right arm are swung forward, in radians.
    fn limbs(self, elapsed: f32) -> [f32; 4] {
        let Self::Runner { speed, phase } = self else {
            return [0.0; 4];
        };
        let swing = self.stride(elapsed).sin();
        let running = [
            swing * LEG_SWING,
            -swing * LEG_SWING,
            -swing * ARM_SWING,
            swing * ARM_SWING,
        ];
        // One leg stretched out over the hurdle and the other behind, with the arms up.
        let jumping = [1.15, -0.75, -0.5, 1.3];
        let share = jump(phase + elapsed * speed) / JUMP_HEIGHT;
        std::array::from_fn(|limb| running[limb].lerp(jumping[limb], share))
    }
}

pub(super) fn animate(time: Res<Time>, mut movers: Query<(&Motion, &mut Transform)>) {
    let elapsed = time.elapsed_secs();
    for (motion, mut transform) in &mut movers {
        *transform = motion.at(elapsed);
    }
}

/// Swing the arms and legs of the runners.
pub(super) fn animate_limbs(
    time: Res<Time>,
    runners: Query<(&Motion, &RunnerLimbs)>,
    mut parts: Query<&mut Transform, Without<Motion>>,
) {
    let elapsed = time.elapsed_secs();
    for (motion, limbs) in &runners {
        for ((pivot, entities), angle) in limbs.with_pivots().into_iter().zip(motion.limbs(elapsed))
        {
            let swung = rotate_around(pivot, Quat::from_rotation_z(angle));
            for &entity in entities {
                if let Ok(mut part) = parts.get_mut(entity) {
                    *part = swung;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use bevy::prelude::*;

    use super::super::island::{ARENA, DOHYO, ground_height};
    use super::super::scenery::props;
    use super::{FOOT_APART, HURDLE_HEIGHT, HURDLES, JUMP_HEIGHT, Motion, RUNNER_MIDDLE, jump};

    /// Half as wide as a runner and as a car.
    const RUNNER_REACH: f32 = 0.35;
    const CAR_REACH: f32 = 0.27;

    const RUNNER: Motion = Motion::Runner {
        speed: -0.40,
        phase: 0.0,
    };

    /// Moments all the way around the island and then some, for something going at `speed`.
    fn lap(speed: f32) -> impl Iterator<Item = f32> {
        (0..4000).map(move |step| step as f32 / 4000.0 * 1.2 * TAU / speed)
    }

    #[test]
    fn runners_keep_their_feet_on_the_ground() {
        for elapsed in lap(0.40) {
            let runner = RUNNER.at(elapsed);
            let feet = runner.transform_point(Vec3::NEG_Y * RUNNER_MIDDLE);
            let above = feet.y - ground_height(feet.xz());
            assert!(above > -1e-3, "{above} m into the ground at {feet}");
            assert!(above < JUMP_HEIGHT + 0.05, "{above} m up at {feet}");
        }
    }

    #[test]
    fn runners_face_the_way_they_run() {
        for elapsed in lap(0.40) {
            let (now, soon) = (RUNNER.at(elapsed), RUNNER.at(elapsed + 0.01));
            let onward = (soon.translation - now.translation).with_y(0.0).normalize();
            let facing = now.rotation * Vec3::X;
            assert!(facing.dot(onward) > 0.99, "faces {facing}, goes {onward}");
        }
    }

    #[test]
    fn runners_run_into_nothing() {
        let props = props();
        for elapsed in lap(0.40) {
            let at = RUNNER.at(elapsed).translation.xz();
            for prop in props.iter().filter(|prop| !prop.is_arch()) {
                let away = at.distance(prop.at) - prop.reach;
                assert!(away > RUNNER_REACH, "{away} m from {prop:?}");
            }
            for site in [DOHYO, ARENA] {
                assert!(at.distance(site.middle) - site.radius > RUNNER_REACH);
            }
        }
    }

    #[test]
    fn runners_clear_every_hurdle() {
        for hurdle in HURDLES {
            assert!(jump(hurdle) > HURDLE_HEIGHT + 0.1);
        }
        let on_foot = (0..1000)
            .filter(|step| jump(*step as f32 / 1000.0 * TAU) <= 0.0)
            .count();
        assert!(on_foot > 500, "they only run {on_foot} ‰ of the way");
    }

    #[test]
    fn cars_stay_on_the_road() {
        let props = props();
        for (lane, speed) in [(-0.35, 0.50), (0.35, 0.43)] {
            let car = Motion::Car {
                lane,
                speed,
                phase: 0.0,
            };
            for elapsed in lap(speed) {
                let at = car.at(elapsed).translation;
                assert!((at.y - ground_height(at.xz())).abs() < 0.02);
                for prop in props.iter().filter(|prop| !prop.is_arch()) {
                    let away = at.xz().distance(prop.at) - prop.reach;
                    assert!(away > CAR_REACH, "{away} m from {prop:?}");
                }
            }
        }
    }

    #[test]
    fn wrestlers_stand_on_the_clay() {
        let wrestler = Motion::Stomp {
            at: Transform::IDENTITY,
            phase: 0.0,
        };
        for step in 0..400 {
            let body = wrestler.at(step as f32 * 0.05);
            let feet = [-1.0, 1.0].map(|side| body.transform_point(Vec3::Z * FOOT_APART * side).y);
            let (lower, higher) = (feet[0].min(feet[1]), feet[0].max(feet[1]));
            assert!(lower.abs() < 1e-4, "stands {lower} m up");
            assert!((0.0..0.2).contains(&higher), "stomps from {higher} m up");
        }
    }
}
