//! Deterministic procedural multi-stage 3D Obstacle Course generator and analytic geometry.
//!
//! The host replicates only a tiny [`CourseSpec`] (seed, length, hazard speed, bumps). Every peer
//! deterministically builds the exact same [`BuiltCourse`] from it, and both physics
//! ([`super::movement`]) and 3D rendering ([`super::ObstacleCourseVisualsPlugin`]) read from the
//! same platforms, hazards, and pure time-based motion functions.

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{RngExt, SeedableRng};
use serde::{Deserialize, Serialize};

use super::config::{CourseLength, HazardSpeed, START_SPACING};

/// Replicated blueprint of the current obstacle course run, spawned alongside
/// [`StartTick`](smocka_shared::minigames::countdown::StartTick).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CourseSpec {
    pub seed: u64,
    pub length: CourseLength,
    pub hazards: HazardSpeed,
    pub bumps: bool,
}

/// Geometry shape of a walkable platform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlatformShape {
    /// Axis-aligned box with `half_size` extents.
    Box { half_size: Vec3 },
    /// Horizontal circular disc (e.g. Spinning Turntable).
    Disc { radius: f32, half_height: f32 },
}

/// Functional behavior of a walkable platform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlatformKind {
    Normal,
    Start,
    Checkpoint {
        index: u8,
    },
    Finish,
    /// Conveyor belt pushing grounded runners at `velocity` (m/s).
    Conveyor {
        velocity: Vec3,
    },
    /// High-speed boost pad pushing grounded runners forward at `velocity` (m/s).
    BoostPad {
        velocity: Vec3,
    },
    /// Trampoline launching runners upward at `launch_vy` (m/s).
    BouncePad {
        launch_vy: f32,
    },
    /// Low-friction downhill slide sloping along Z (`y(z) = top_y + slope_z * (z - center.z)`).
    Slide {
        slope_z: f32,
    },
    /// Oscillating moving platform gliding smoothly between `start` and `end`.
    Moving {
        start: Vec3,
        end: Vec3,
        speed: f32,
        phase: f32,
    },
    /// Rotating circular disc spinning around +Y at `omega` rad/s.
    Turntable {
        omega: f32,
    },
}

/// One static or animated walkable platform on the course.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Platform {
    pub center: Vec3,
    pub shape: PlatformShape,
    pub kind: PlatformKind,
    /// Visual palette accent index (`0..=3`).
    pub color_variant: u8,
}

impl Platform {
    /// Deterministic `(center, linear_velocity, omega_y)` of this platform at `time` (seconds).
    pub fn pose_at(&self, time: f32) -> (Vec3, Vec3, f32) {
        match self.kind {
            PlatformKind::Moving {
                start,
                end,
                speed,
                phase,
            } => {
                let (pos, vel) = oscillating_pose(start, end, speed, phase, time);
                (pos, vel, 0.0)
            }
            PlatformKind::Turntable { omega } => (self.center, Vec3::ZERO, omega),
            _ => (self.center, Vec3::ZERO, 0.0),
        }
    }

    /// Top surface Y, carry velocity (m/s), and kind if `(x, z)` is horizontally within `pad` of
    /// this platform at `time`.
    pub fn support_at(
        &self,
        x: f32,
        z: f32,
        pad: f32,
        time: f32,
    ) -> Option<(f32, Vec3, PlatformKind)> {
        let (center, lin_vel, omega_y) = self.pose_at(time);
        match self.shape {
            PlatformShape::Box { half_size } => {
                if (x - center.x).abs() > half_size.x + pad
                    || (z - center.z).abs() > half_size.z + pad
                {
                    return None;
                }
                let mut top_y = center.y + half_size.y;
                if let PlatformKind::Slide { slope_z } = self.kind {
                    let dz = (z - center.z).clamp(-half_size.z, half_size.z);
                    top_y += slope_z * dz;
                }
                let carry = match self.kind {
                    PlatformKind::Conveyor { velocity } | PlatformKind::BoostPad { velocity } => {
                        lin_vel + velocity
                    }
                    _ => lin_vel,
                };
                Some((top_y, carry, self.kind))
            }
            PlatformShape::Disc {
                radius,
                half_height,
            } => {
                let dx = x - center.x;
                let dz = z - center.z;
                if dx * dx + dz * dz > (radius + pad) * (radius + pad) {
                    return None;
                }
                let top_y = center.y + half_height;
                let tang = Vec3::new(omega_y * dz, 0.0, -omega_y * dx);
                Some((top_y, lin_vel + tang, self.kind))
            }
        }
    }
}

/// Deterministic animated knockback hazard evaluated purely from `run_time` (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hazard {
    /// Horizontal rotating sweeper beam spinning around vertical +Y at `pivot`.
    Sweeper {
        pivot: Vec3,
        half_length: f32,
        half_width: f32,
        half_height: f32,
        omega: f32,
        phase: f32,
    },
    /// Wall piston oscillating horizontally between `retracted` and `extended`.
    Piston {
        retracted: Vec3,
        extended: Vec3,
        half_size: Vec3,
        speed: f32,
        phase: f32,
    },
    /// Swinging pendulum hammer pivoting in the XY plane around `anchor`.
    Pendulum {
        anchor: Vec3,
        arm_length: f32,
        bob_radius: f32,
        max_angle: f32,
        speed: f32,
        phase: f32,
    },
    /// Stationary bouncy bumper pillar.
    Bumper {
        base: Vec3,
        radius: f32,
        height: f32,
    },
}

/// Pure sinusoidal pose & instantaneous velocity between `a` and `b` at `time` (seconds).
pub fn oscillating_pose(a: Vec3, b: Vec3, speed: f32, phase: f32, time: f32) -> (Vec3, Vec3) {
    let angle = phase + speed * time;
    let alpha = 0.5 + 0.5 * angle.sin();
    let d_alpha = 0.5 * speed * angle.cos();
    let delta = b - a;
    (a + delta * alpha, delta * d_alpha)
}

/// Rotation angle (radians) of a sweeper or turntable at `time` (seconds).
pub fn rotor_angle(omega: f32, phase: f32, time: f32) -> f32 {
    phase + omega * time
}

/// Swing angle (radians), bob center position, and bob linear velocity of a [`Hazard::Pendulum`].
pub fn pendulum_pose(
    anchor: Vec3,
    arm_length: f32,
    max_angle: f32,
    speed: f32,
    phase: f32,
    time: f32,
) -> (f32, Vec3, Vec3) {
    let t = phase + speed * time;
    let angle = max_angle * t.sin();
    let omega = max_angle * speed * t.cos();
    let (s, c) = angle.sin_cos();
    let pos = anchor + Vec3::new(arm_length * s, -arm_length * c, 0.0);
    let vel = Vec3::new(arm_length * c * omega, arm_length * s * omega, 0.0);
    (angle, pos, vel)
}

/// Respawn checkpoint along the course.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Checkpoint {
    pub index: u8,
    pub z: f32,
    pub y: f32,
    pub spawn_center: Vec3,
}

/// The 7 distinct obstacle stage archetypes mixed into every run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageKind {
    SweeperDeck,
    PistonAlley,
    SteppingStones,
    PendulumBridge,
    ConveyorGauntlet,
    Turntables,
    BounceCanyon,
}

impl StageKind {
    pub const ALL: [Self; 7] = [
        Self::SweeperDeck,
        Self::PistonAlley,
        Self::SteppingStones,
        Self::PendulumBridge,
        Self::ConveyorGauntlet,
        Self::Turntables,
        Self::BounceCanyon,
    ];
}

/// Local derived course built deterministically from [`CourseSpec`].
#[derive(Component, Debug, Clone, PartialEq)]
pub struct BuiltCourse {
    pub spec: CourseSpec,
    pub platforms: Vec<Platform>,
    pub hazards: Vec<Hazard>,
    pub checkpoints: Vec<Checkpoint>,
    pub finish_z: f32,
    pub finish_y: f32,
}

impl BuiltCourse {
    /// Generate a complete, jumpable multi-stage course deterministically from `spec`.
    pub fn generate(spec: CourseSpec) -> Self {
        let mut rng = StdRng::seed_from_u64(spec.seed);
        let speed_mul = spec.hazards.multiplier();

        let mut platforms = Vec::new();
        let mut hazards = Vec::new();
        let mut checkpoints = Vec::new();

        // Start Deck: z in [-6.0, 2.0], top at y = 0.0.
        platforms.push(Platform {
            center: Vec3::new(0.0, -0.4, -2.0),
            shape: PlatformShape::Box {
                half_size: Vec3::new(5.0, 0.4, 4.0),
            },
            kind: PlatformKind::Start,
            color_variant: 0,
        });
        checkpoints.push(Checkpoint {
            index: 0,
            z: 0.0,
            y: 0.0,
            spawn_center: Vec3::new(0.0, 0.0, 0.0),
        });

        let mut cursor_z = -6.0_f32;
        let cursor_y = 0.0_f32;

        // Build shuffled bag of stages without back-to-back duplicates.
        let stage_count = spec.length.stages();
        let mut stages = Vec::with_capacity(stage_count);
        let mut last_stage: Option<StageKind> = None;
        while stages.len() < stage_count {
            let mut bag = StageKind::ALL.to_vec();
            bag.shuffle(&mut rng);
            if last_stage == bag.first().copied() && bag.len() > 1 {
                bag.swap(0, 1);
            }
            for kind in bag {
                if stages.len() < stage_count {
                    stages.push(kind);
                    last_stage = Some(kind);
                }
            }
        }

        for (stage_idx, stage) in stages.into_iter().enumerate() {
            let flip = if rng.random_bool(0.5) { 1.0_f32 } else { -1.0 };
            let phase: f32 = rng.random_range(0.0..std::f32::consts::TAU);

            match stage {
                StageKind::SweeperDeck => {
                    // Two wide decks with counter-rotating sweeper beams.
                    let len = 18.0;
                    let mid_z = cursor_z - len * 0.5;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, cursor_y - 0.4, mid_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(4.6, 0.4, len * 0.5),
                        },
                        kind: PlatformKind::Normal,
                        color_variant: 1,
                    });
                    for (offset, dir) in [(-4.8_f32, 1.0_f32), (-13.2, -1.0)] {
                        hazards.push(Hazard::Sweeper {
                            pivot: Vec3::new(0.0, cursor_y + 0.55, cursor_z + offset),
                            half_length: 4.3,
                            half_width: 0.28,
                            half_height: 0.24,
                            omega: 1.55 * speed_mul * dir * flip,
                            phase: phase + offset * 0.3,
                        });
                    }
                    cursor_z -= len;
                }
                StageKind::PistonAlley => {
                    // Narrower gauntlet with 4 alternating wall pushers.
                    let len = 20.0;
                    let mid_z = cursor_z - len * 0.5;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, cursor_y - 0.4, mid_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(3.2, 0.4, len * 0.5),
                        },
                        kind: PlatformKind::Normal,
                        color_variant: 2,
                    });
                    for i in 0..4 {
                        let side = if i % 2 == 0 { flip } else { -flip };
                        let z = cursor_z - 3.0 - i as f32 * 4.5;
                        hazards.push(Hazard::Piston {
                            retracted: Vec3::new(side * 4.2, cursor_y + 0.65, z),
                            extended: Vec3::new(side * 1.1, cursor_y + 0.65, z),
                            half_size: Vec3::new(1.15, 0.65, 0.72),
                            speed: 2.0 * speed_mul,
                            phase: phase + i as f32 * 1.35,
                        });
                    }
                    cursor_z -= len;
                }
                StageKind::SteppingStones => {
                    // 3 rows of stepping pads + 2 horizontal moving platforms over the sky.
                    cursor_z -= 2.2;
                    for row in 0..2 {
                        let z = cursor_z - 1.5;
                        for lane in [-2.8_f32, 0.0, 2.8] {
                            platforms.push(Platform {
                                center: Vec3::new(lane, cursor_y - 0.35, z),
                                shape: PlatformShape::Box {
                                    half_size: Vec3::new(1.05, 0.35, 1.5),
                                },
                                kind: PlatformKind::Normal,
                                color_variant: ((row + 1) % 4) as u8,
                            });
                        }
                        cursor_z -= 5.2;
                    }
                    for m in 0..2 {
                        let z = cursor_z - 1.6;
                        let side = if m % 2 == 0 { flip } else { -flip };
                        platforms.push(Platform {
                            center: Vec3::new(0.0, cursor_y - 0.35, z),
                            shape: PlatformShape::Box {
                                half_size: Vec3::new(1.85, 0.35, 1.6),
                            },
                            kind: PlatformKind::Moving {
                                start: Vec3::new(-2.4 * side, cursor_y - 0.35, z),
                                end: Vec3::new(2.4 * side, cursor_y - 0.35, z),
                                speed: 1.5 * speed_mul,
                                phase: phase + m as f32 * 1.7,
                            },
                            color_variant: 3,
                        });
                        cursor_z -= 5.2;
                    }
                }
                StageKind::PendulumBridge => {
                    // Long bridge crossed by 3 swinging pendulum hammers.
                    let len = 19.0;
                    let mid_z = cursor_z - len * 0.5;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, cursor_y - 0.4, mid_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(3.1, 0.4, len * 0.5),
                        },
                        kind: PlatformKind::Normal,
                        color_variant: 0,
                    });
                    for i in 0..3 {
                        let z = cursor_z - 4.0 - i as f32 * 5.4;
                        hazards.push(Hazard::Pendulum {
                            anchor: Vec3::new(0.0, cursor_y + 5.2, z),
                            arm_length: 4.15,
                            bob_radius: 0.72,
                            max_angle: 0.92,
                            speed: 1.75 * speed_mul,
                            phase: phase + i as f32 * 1.6 * flip,
                        });
                    }
                    cursor_z -= len;
                }
                StageKind::ConveyorGauntlet => {
                    // Center reverse conveyor flanked by fast boost lanes + bumper pillars.
                    let len = 18.0;
                    let mid_z = cursor_z - len * 0.5;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, cursor_y - 0.4, mid_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(2.2, 0.4, len * 0.5),
                        },
                        kind: PlatformKind::Conveyor {
                            velocity: Vec3::new(0.0, 0.0, 3.6 * speed_mul),
                        },
                        color_variant: 2,
                    });
                    for side in [-3.4_f32, 3.4] {
                        platforms.push(Platform {
                            center: Vec3::new(side, cursor_y - 0.4, mid_z),
                            shape: PlatformShape::Box {
                                half_size: Vec3::new(1.2, 0.4, len * 0.5),
                            },
                            kind: PlatformKind::BoostPad {
                                velocity: Vec3::new(0.0, 0.0, -4.6),
                            },
                            color_variant: 1,
                        });
                    }
                    for &(bx, bz) in &[
                        (-3.4_f32, -5.5_f32),
                        (3.4, -5.5),
                        (0.0, -9.0),
                        (-3.4, -12.8),
                        (3.4, -12.8),
                    ] {
                        hazards.push(Hazard::Bumper {
                            base: Vec3::new(bx, cursor_y, cursor_z + bz),
                            radius: 0.58,
                            height: 1.4,
                        });
                    }
                    cursor_z -= len;
                }
                StageKind::Turntables => {
                    // Three giant alternating spinning discs.
                    cursor_z -= 1.2;
                    for i in 0..3 {
                        let radius = 3.5;
                        let z = cursor_z - radius;
                        let dir = if i % 2 == 0 { flip } else { -flip };
                        platforms.push(Platform {
                            center: Vec3::new(0.0, cursor_y - 0.35, z),
                            shape: PlatformShape::Disc {
                                radius,
                                half_height: 0.35,
                            },
                            kind: PlatformKind::Turntable {
                                omega: 1.15 * speed_mul * dir,
                            },
                            color_variant: ((i + 1) % 4) as u8,
                        });
                        if i == 1 {
                            hazards.push(Hazard::Bumper {
                                base: Vec3::new(0.0, cursor_y, z),
                                radius: 0.65,
                                height: 1.4,
                            });
                        }
                        cursor_z -= radius * 2.0 + 1.4;
                    }
                }
                StageKind::BounceCanyon => {
                    // Trampoline pad launches up onto an elevated deck, then a fast downhill slide!
                    let pad_z = cursor_z - 2.6;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, cursor_y - 0.4, pad_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(3.6, 0.4, 2.6),
                        },
                        kind: PlatformKind::BouncePad { launch_vy: 14.2 },
                        color_variant: 3,
                    });
                    // Elevated upper platform (+2.2 m up).
                    let upper_y = cursor_y + 2.2;
                    let upper_z = cursor_z - 9.2;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, upper_y - 0.4, upper_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(4.2, 0.4, 2.8),
                        },
                        kind: PlatformKind::Normal,
                        color_variant: 1,
                    });
                    // Downhill slippery slide returning smoothly from upper_y back to cursor_y!
                    let slide_len = 9.0;
                    let slide_mid_z = upper_z - 2.8 - slide_len * 0.5;
                    let slide_mid_y = (upper_y + cursor_y) * 0.5;
                    let slope_z = (upper_y - cursor_y) / slide_len;
                    platforms.push(Platform {
                        center: Vec3::new(0.0, slide_mid_y - 0.4, slide_mid_z),
                        shape: PlatformShape::Box {
                            half_size: Vec3::new(3.6, 0.4, slide_len * 0.5),
                        },
                        kind: PlatformKind::Slide { slope_z },
                        color_variant: 0,
                    });
                    cursor_z = upper_z - 2.8 - slide_len;
                }
            }

            // Place a Checkpoint deck between stages (not after the final stage).
            if stage_idx + 1 < stage_count {
                let cp_index = (stage_idx + 1) as u8;
                let cp_len = 5.6;
                let cp_mid_z = cursor_z - cp_len * 0.5;
                platforms.push(Platform {
                    center: Vec3::new(0.0, cursor_y - 0.4, cp_mid_z),
                    shape: PlatformShape::Box {
                        half_size: Vec3::new(4.5, 0.4, cp_len * 0.5),
                    },
                    kind: PlatformKind::Checkpoint { index: cp_index },
                    color_variant: 0,
                });
                checkpoints.push(Checkpoint {
                    index: cp_index,
                    z: cp_mid_z,
                    y: cursor_y,
                    spawn_center: Vec3::new(0.0, cursor_y, cp_mid_z),
                });
                cursor_z -= cp_len;
            }
        }

        // Grand Finish Plaza.
        let finish_len = 8.4;
        let finish_mid_z = cursor_z - finish_len * 0.5;
        let finish_z = cursor_z - 1.6;
        platforms.push(Platform {
            center: Vec3::new(0.0, cursor_y - 0.4, finish_mid_z),
            shape: PlatformShape::Box {
                half_size: Vec3::new(5.5, 0.4, finish_len * 0.5),
            },
            kind: PlatformKind::Finish,
            color_variant: 0,
        });

        Self {
            spec,
            platforms,
            hazards,
            checkpoints,
            finish_z,
            finish_y: cursor_y,
        }
    }

    /// Non-overlapping spawn position for runner `slot` of `total` on `checkpoint`.
    pub fn checkpoint_spawn(&self, checkpoint: u8, slot: usize, total: usize) -> Vec3 {
        let cp = self
            .checkpoints
            .get(usize::from(checkpoint))
            .copied()
            .unwrap_or(self.checkpoints[0]);
        let x = (slot as f32 - (total.max(1) - 1) as f32 * 0.5) * START_SPACING;
        Vec3::new(x.clamp(-3.8, 3.8), cp.y, cp.spawn_center.z)
    }

    /// Distance down the course from Start (`z = 0`) in metres.
    pub fn distance(&self, pos: Vec3) -> f32 {
        (-pos.z).clamp(0.0, -self.finish_z)
    }

    /// Normalized `[0.0, 1.0]` course progress toward the finish line.
    pub fn progress(&self, pos: Vec3) -> f32 {
        if self.finish_z >= -1e-3 {
            return 0.0;
        }
        (pos.z / self.finish_z).clamp(0.0, 1.0)
    }
}

/// Registers [`CourseSpec`] replication and builds [`BuiltCourse`] locally when it arrives.
pub struct CoursePlugin;

impl Plugin for CoursePlugin {
    fn build(&self, app: &mut App) {
        app.component::<CourseSpec>().replicate();
        app.add_observer(build_course_on_spec);
    }
}

fn build_course_on_spec(
    trigger: On<Add<CourseSpec>>,
    specs: Query<&CourseSpec>,
    mut commands: Commands,
) {
    if let Ok(&spec) = specs.get(trigger.entity) {
        commands
            .entity(trigger.entity)
            .insert(BuiltCourse::generate(spec));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_spec_generates_identical_course() {
        let spec = CourseSpec {
            seed: 42,
            length: CourseLength::Medium,
            hazards: HazardSpeed::Normal,
            bumps: true,
        };
        let a = BuiltCourse::generate(spec);
        let b = BuiltCourse::generate(spec);
        assert_eq!(a, b);
        assert_eq!(a.checkpoints.len(), CourseLength::Medium.stages());
        assert!(a.finish_z < -80.0);
    }

    #[test]
    fn checkpoints_are_monotonic_and_sit_on_valid_platforms() {
        for length in [
            CourseLength::Short,
            CourseLength::Medium,
            CourseLength::Long,
        ] {
            let course = BuiltCourse::generate(CourseSpec {
                seed: 7,
                length,
                hazards: HazardSpeed::Normal,
                bumps: true,
            });
            for pair in course.checkpoints.windows(2) {
                assert!(pair[1].z < pair[0].z, "checkpoints must advance along -Z");
            }
            for cp in &course.checkpoints {
                let spawn = course.checkpoint_spawn(cp.index, 0, 4);
                let supported = course
                    .platforms
                    .iter()
                    .any(|p| p.support_at(spawn.x, spawn.z, 0.0, 0.0).is_some());
                assert!(
                    supported,
                    "checkpoint {} spawn must be on a platform",
                    cp.index
                );
            }
            let finish_supported = course
                .platforms
                .iter()
                .any(|p| p.support_at(0.0, course.finish_z, 0.0, 0.0).is_some());
            assert!(finish_supported, "finish line must sit on the finish plaza");
        }
    }
}
