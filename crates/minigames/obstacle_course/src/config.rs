//! Tuning constants and host setting types for Obstacle Course.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Maximum simultaneous runners on the course.
pub const MAX_PLAYERS: usize = 8;
/// Horizontal spacing between starting slots on the Start Deck and checkpoints, in metres.
pub const START_SPACING: f32 = 1.05;

/// Labels for [`super::LENGTH_SETTING`].
pub const LENGTH_LABELS: [&str; 3] = ["Short", "Medium", "Long"];
/// Labels for [`super::HAZARDS_SETTING`].
pub const HAZARD_LABELS: [&str; 3] = ["Calm", "Normal", "Wild"];
/// Labels for [`super::BUMPS_SETTING`].
pub const BUMPS_LABELS: [&str; 2] = ["Off", "On"];

/// Number of obstacle stages in the gauntlet.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CourseLength {
    Short = 0,
    #[default]
    Medium = 1,
    Long = 2,
}

impl CourseLength {
    pub fn from_setting(value: u32) -> Self {
        match value {
            0 => Self::Short,
            2 => Self::Long,
            _ => Self::Medium,
        }
    }

    pub const fn stages(self) -> usize {
        match self {
            Self::Short => 4,
            Self::Medium => 6,
            Self::Long => 8,
        }
    }
}

/// Multiplier on moving obstacle and platform speeds.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HazardSpeed {
    Calm = 0,
    #[default]
    Normal = 1,
    Wild = 2,
}

impl HazardSpeed {
    pub fn from_setting(value: u32) -> Self {
        match value {
            0 => Self::Calm,
            2 => Self::Wild,
            _ => Self::Normal,
        }
    }

    pub const fn multiplier(self) -> f32 {
        match self {
            Self::Calm => 0.75,
            Self::Normal => 1.0,
            Self::Wild => 1.35,
        }
    }
}

/// Runner horizontal collision radius in metres.
pub const RUNNER_RADIUS: f32 = 0.36;
/// Runner standing height in metres.
pub const RUNNER_HEIGHT: f32 = 1.25;

/// Maximum ground sprint speed in m/s.
pub const RUN_SPEED: f32 = 8.4;
/// Horizontal acceleration on normal ground (m/s²).
pub const GROUND_ACCEL: f32 = 42.0;
/// Horizontal air-steering acceleration (m/s²).
pub const AIR_ACCEL: f32 = 20.0;
/// Reduced traction on slippery downhill slides (m/s²).
pub const SLIDE_ACCEL: f32 = 10.0;
/// Downward gravity acceleration (m/s²).
pub const GRAVITY: f32 = 28.0;
/// Upward jump impulse (m/s) — peaks at ~2.08 m, air time ~0.77 s, flat reach ~6.4 m.
pub const JUMP_SPEED: f32 = 10.8;

/// Grace window after walking off a ledge where Jump still fires (seconds).
pub const COYOTE_TIME: f32 = 0.11;
/// Window before landing where pressing Jump queues an instant jump on touch-down (seconds).
pub const JUMP_BUFFER: f32 = 0.10;

/// Forward lunge speed during an air/ground Dive (m/s).
pub const DIVE_SPEED: f32 = 12.2;
/// Small upward hop applied when starting a Dive (m/s).
pub const DIVE_HOP: f32 = 3.6;
/// Duration of active dive lunge (seconds).
pub const DIVE_DURATION: f32 = 0.32;
/// Cooldown between dives (seconds).
pub const DIVE_COOLDOWN: f32 = 1.15;

/// Brief reduced-control knockback duration after getting hit by a hazard (seconds).
pub const STUMBLE_DURATION: f32 = 0.38;
/// Post-respawn blink duration (seconds).
pub const RESPAWN_FLASH: f32 = 0.9;
/// Distance below the runner's current checkpoint Y that triggers instant cloud respawn (metres).
pub const FALL_OFFSET_Y: f32 = -6.5;

/// Physics substeps per 128 Hz fixed tick.
pub const PHYSICS_SUBSTEPS: usize = 2;

/// Grace countdown after the first runner finishes before the run wraps up.
pub const FINISH_GRACE: Duration = Duration::from_secs(15);
