//! Single-source-of-truth 3D geometry for the 9-hole Minigolf course.
//!
//! Both deterministic ball physics ([`super::physics`]) and procedural 3D course rendering
//! ([`super::MinigolfVisualsPlugin`]) read directly from [`HoleLayout`] so walls, ramps, sand traps, water
//! hazards, bumpers, and animated obstacles match pixel-for-pixel.

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;

/// How high the grass round the course is: a little below the ponds, and half a metre below the
/// lowest decks. Only for show, as balls leave the course at [`HoleLayout::water_y`].
pub const GROUND_Y: f32 = -0.55;

/// Kind of rollable deck surface, governing friction, visual styling, and boost behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    /// Standard striped emerald fairway turf.
    Turf,
    /// Slightly smoother putting green around the cup.
    Green,
    /// Golden sand bunker with heavy rolling drag.
    Sand,
    /// Timber bridge or boardwalk planks.
    Wood,
    /// Directional speed booster pad accelerating along `boost`.
    Boost,
}

/// An axis-aligned horizontal rectangle with an optional planar slope along X or Z.
///
/// Height at `(x, z)` is `y_at_min + slope_x * (x - min_x) + slope_z * (z - min_z)`.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceRect {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
    pub y_at_min: f32,
    pub slope_x: f32,
    pub slope_z: f32,
    pub kind: SurfaceKind,
    /// Horizontal acceleration (m/s²) applied on [`SurfaceKind::Boost`] pads.
    pub boost: Vec2,
}

impl SurfaceRect {
    /// A flat horizontal surface at height `y`.
    pub const fn flat(
        min_x: f32,
        max_x: f32,
        min_z: f32,
        max_z: f32,
        y: f32,
        kind: SurfaceKind,
    ) -> Self {
        Self {
            min_x,
            max_x,
            min_z,
            max_z,
            y_at_min: y,
            slope_x: 0.0,
            slope_z: 0.0,
            kind,
            boost: Vec2::ZERO,
        }
    }

    /// A ramp sloping along Z from `y_at_min_z` (at `min_z`) to `y_at_max_z` (at `max_z`).
    pub const fn ramp_z(
        min_x: f32,
        max_x: f32,
        min_z: f32,
        max_z: f32,
        y_at_min_z: f32,
        y_at_max_z: f32,
        kind: SurfaceKind,
    ) -> Self {
        Self {
            min_x,
            max_x,
            min_z,
            max_z,
            y_at_min: y_at_min_z,
            slope_x: 0.0,
            slope_z: (y_at_max_z - y_at_min_z) / (max_z - min_z),
            kind,
            boost: Vec2::ZERO,
        }
    }

    /// A ramp sloping along X from `y_at_min_x` (at `min_x`) to `y_at_max_x` (at `max_x`).
    pub const fn ramp_x(
        min_x: f32,
        max_x: f32,
        min_z: f32,
        max_z: f32,
        y_at_min_x: f32,
        y_at_max_x: f32,
        kind: SurfaceKind,
    ) -> Self {
        Self {
            min_x,
            max_x,
            min_z,
            max_z,
            y_at_min: y_at_min_x,
            slope_x: (y_at_max_x - y_at_min_x) / (max_x - min_x),
            slope_z: 0.0,
            kind,
            boost: Vec2::ZERO,
        }
    }

    /// A flat or sloped boost pad accelerating along `boost` (m/s²).
    pub const fn boost_ramp_z(
        min_x: f32,
        max_x: f32,
        min_z: f32,
        max_z: f32,
        y_at_min_z: f32,
        y_at_max_z: f32,
        boost: Vec2,
    ) -> Self {
        Self {
            min_x,
            max_x,
            min_z,
            max_z,
            y_at_min: y_at_min_z,
            slope_x: 0.0,
            slope_z: (y_at_max_z - y_at_min_z) / (max_z - min_z),
            kind: SurfaceKind::Boost,
            boost,
        }
    }

    /// Whether `(x, z)` lies within this rectangle.
    pub fn contains(&self, x: f32, z: f32) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z
    }

    /// Analytic surface height at `(x, z)`.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.y_at_min + self.slope_x * (x - self.min_x) + self.slope_z * (z - self.min_z)
    }

    /// Analytic upward unit normal of this planar surface.
    pub fn normal(&self) -> Vec3 {
        Vec3::new(-self.slope_x, 1.0, -self.slope_z).normalize()
    }
}

/// Visual style of a border rail or interior wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallKind {
    Timber,
    Stone,
    Castle,
}

/// A 3D border rail or bank wall running from `a` to `b` (baseline heights may differ for ramps).
#[derive(Debug, Clone, Copy)]
pub struct WallSegment {
    pub a: Vec3,
    pub b: Vec3,
    pub half_thickness: f32,
    pub height: f32,
    pub kind: WallKind,
}

impl WallSegment {
    /// Standard timber rail (`half_thickness = 0.09`, `height = 0.26`).
    pub const fn timber(a: Vec3, b: Vec3) -> Self {
        Self {
            a,
            b,
            half_thickness: 0.09,
            height: 0.26,
            kind: WallKind::Timber,
        }
    }

    /// Stone ruin wall (`half_thickness = 0.12`, `height = 0.34`).
    pub const fn stone(a: Vec3, b: Vec3) -> Self {
        Self {
            a,
            b,
            half_thickness: 0.12,
            height: 0.34,
            kind: WallKind::Stone,
        }
    }

    /// Castle battlement wall (`half_thickness = 0.14`, `height = 0.42`).
    pub const fn castle(a: Vec3, b: Vec3) -> Self {
        Self {
            a,
            b,
            half_thickness: 0.14,
            height: 0.42,
            kind: WallKind::Castle,
        }
    }
}

/// Bouncy circular post (pinball-style bumper) on the course.
#[derive(Debug, Clone, Copy)]
pub struct BumperPost {
    pub base: Vec3,
    pub radius: f32,
    pub height: f32,
    pub restitution: f32,
}

/// Deterministic time-driven moving obstacle evaluated purely from `hole_time` (seconds).
#[derive(Debug, Clone, Copy)]
pub enum ObstacleMotion {
    /// Rotating windmill sails sweeping across a vertical plane perpendicular to `shaft_xz`.
    Windmill {
        hub: Vec3,
        /// Unit horizontal direction the shaft points along (blades sweep perpendicular to this).
        shaft_xz: Vec2,
        blade_length: f32,
        blade_half_width: f32,
        blade_half_thickness: f32,
        blade_count: u8,
        /// Angular velocity in radians/sec.
        omega: f32,
        phase: f32,
    },
    /// Rectangular barrier oscillating smoothly between `start` and `end`.
    Slider {
        start: Vec3,
        end: Vec3,
        half_size: Vec3,
        /// Oscillation frequency in radians/sec.
        speed: f32,
        phase: f32,
    },
    /// Horizontal rotating turnstile bar spinning around vertical +Y at `pivot`.
    Spinner {
        pivot: Vec3,
        half_length: f32,
        half_width: f32,
        height: f32,
        /// Angular velocity in radians/sec.
        omega: f32,
        phase: f32,
    },
}

/// Center position and instantaneous linear velocity of a [`ObstacleMotion::Slider`] at `time` (s).
pub fn slider_pose(start: Vec3, end: Vec3, speed: f32, phase: f32, time: f32) -> (Vec3, Vec3) {
    let angle = phase + speed * time;
    let alpha = 0.5 + 0.5 * angle.sin();
    let d_alpha = 0.5 * speed * angle.cos();
    let delta = end - start;
    (start + delta * alpha, delta * d_alpha)
}

/// Rotation angle (radians) of a windmill or spinner at `time` (s).
pub fn rotor_angle(omega: f32, phase: f32, time: f32) -> f32 {
    phase + omega * time
}

/// A water hazard pond or stream plane.
#[derive(Debug, Clone, Copy)]
pub struct WaterRect {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
    pub y: f32,
}

impl WaterRect {
    pub fn contains(&self, x: f32, z: f32) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z
    }
}

/// Decorative adventure set-piece placed around or straddling a hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKind {
    WindmillTower,
    CastleArch,
    TimberArch,
    Pine,
    Boulder,
    Lantern,
    FlowerBed,
}

/// Placement of one decorative prop in world space.
#[derive(Debug, Clone, Copy)]
pub struct PropPlacement {
    pub kind: PropKind,
    pub pos: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

/// Complete description of one Minigolf hole.
#[derive(Debug, Clone, Copy)]
pub struct HoleLayout {
    pub number: u8,
    pub name: &'static str,
    pub par: u8,
    /// Tee surface point (ball spawns `BALL_RADIUS` above this).
    pub tee: Vec3,
    /// Initial horizontal aim yaw in radians (`0.0` = `-Z` forward).
    pub tee_yaw: f32,
    /// Cup center on the green surface.
    pub cup: Vec3,
    /// Focal point and distance for Course Overview camera mode.
    pub overview_focus: Vec3,
    pub overview_distance: f32,
    /// Global fall-out-of-bounds height.
    pub water_y: f32,
    pub surfaces: &'static [SurfaceRect],
    pub walls: &'static [WallSegment],
    pub bumpers: &'static [BumperPost],
    pub obstacles: &'static [ObstacleMotion],
    pub waters: &'static [WaterRect],
    pub props: &'static [PropPlacement],
}

impl HoleLayout {
    /// Highest surface containing `(x, z)` that is at or below `max_y`.
    pub fn surface_below(&self, x: f32, z: f32, max_y: f32) -> Option<(SurfaceRect, f32)> {
        let mut best: Option<(SurfaceRect, f32)> = None;
        for &surf in self.surfaces {
            if !surf.contains(x, z) {
                continue;
            }
            let y = surf.height_at(x, z);
            if y <= max_y && best.is_none_or(|(_, best_y)| y > best_y) {
                best = Some((surf, y));
            }
        }
        best
    }
}

// ============================================================================
// Hole 1 — Welcome Green (Par 2)
// ============================================================================
const HOLE_1_SURFACES: &[SurfaceRect] = &[
    SurfaceRect::flat(-1.5, 1.5, 2.0, 6.5, 0.0, SurfaceKind::Turf),
    SurfaceRect::ramp_z(-1.5, 1.5, 0.0, 2.0, 0.24, 0.0, SurfaceKind::Turf),
    SurfaceRect::ramp_z(-1.5, 1.5, -2.0, 0.0, 0.0, 0.24, SurfaceKind::Turf),
    SurfaceRect::flat(-1.5, 1.5, -6.5, -2.0, 0.0, SurfaceKind::Green),
];

const HOLE_1_WALLS: &[WallSegment] = &[
    // Left rail (follows gentle central hill)
    WallSegment::timber(Vec3::new(-1.5, 0.0, 6.5), Vec3::new(-1.5, 0.0, 2.0)),
    WallSegment::timber(Vec3::new(-1.5, 0.0, 2.0), Vec3::new(-1.5, 0.24, 0.0)),
    WallSegment::timber(Vec3::new(-1.5, 0.24, 0.0), Vec3::new(-1.5, 0.0, -2.0)),
    WallSegment::timber(Vec3::new(-1.5, 0.0, -2.0), Vec3::new(-1.5, 0.0, -5.6)),
    // Right rail
    WallSegment::timber(Vec3::new(1.5, 0.0, 6.5), Vec3::new(1.5, 0.0, 2.0)),
    WallSegment::timber(Vec3::new(1.5, 0.0, 2.0), Vec3::new(1.5, 0.24, 0.0)),
    WallSegment::timber(Vec3::new(1.5, 0.24, 0.0), Vec3::new(1.5, 0.0, -2.0)),
    WallSegment::timber(Vec3::new(1.5, 0.0, -2.0), Vec3::new(1.5, 0.0, -5.6)),
    // Back tee rail & angled cup corners
    WallSegment::timber(Vec3::new(-1.5, 0.0, 6.5), Vec3::new(1.5, 0.0, 6.5)),
    WallSegment::timber(Vec3::new(-1.5, 0.0, -5.6), Vec3::new(-0.6, 0.0, -6.5)),
    WallSegment::timber(Vec3::new(1.5, 0.0, -5.6), Vec3::new(0.6, 0.0, -6.5)),
    WallSegment::timber(Vec3::new(-0.6, 0.0, -6.5), Vec3::new(0.6, 0.0, -6.5)),
];

const HOLE_1_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(-2.1, GROUND_Y, 5.2),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(2.1, GROUND_Y, 5.2),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-3.6, GROUND_Y, -2.2),
        yaw: 0.4,
        scale: 1.15,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(3.5, GROUND_Y, 0.8),
        yaw: 1.2,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::FlowerBed,
        pos: Vec3::new(-2.4, GROUND_Y, -5.8),
        yaw: 0.2,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::FlowerBed,
        pos: Vec3::new(2.4, GROUND_Y, -5.8),
        yaw: -0.3,
        scale: 1.0,
    },
];

// ============================================================================
// Hole 2 — Dogleg Timber (Par 3)
// ============================================================================
const HOLE_2_SURFACES: &[SurfaceRect] = &[
    // Vertical leg from tee toward elbow
    SurfaceRect::flat(-1.6, 1.6, -5.2, 6.0, 0.0, SurfaceKind::Turf),
    // Inner sand bunker at the elbow
    SurfaceRect::flat(1.6, 3.2, -2.2, -0.8, 0.0, SurfaceKind::Sand),
    // Horizontal leg after 90-degree right turn
    SurfaceRect::flat(1.6, 4.6, -5.2, -2.2, 0.0, SurfaceKind::Turf),
    // Gentle uphill ramp to green
    SurfaceRect::ramp_x(4.6, 6.8, -5.2, -2.2, 0.0, 0.36, SurfaceKind::Turf),
    // Elevated putting green
    SurfaceRect::flat(6.8, 10.0, -5.2, -2.2, 0.36, SurfaceKind::Green),
];

const HOLE_2_WALLS: &[WallSegment] = &[
    // Tee back & left outer wall
    WallSegment::timber(Vec3::new(-1.6, 0.0, 6.0), Vec3::new(1.6, 0.0, 6.0)),
    WallSegment::timber(Vec3::new(-1.6, 0.0, 6.0), Vec3::new(-1.6, 0.0, -3.5)),
    // 45-degree wooden bank board at outer elbow!
    WallSegment::timber(Vec3::new(-1.6, 0.0, -3.5), Vec3::new(0.1, 0.0, -5.2)),
    // North wall along right leg + ramp + green
    WallSegment::timber(Vec3::new(0.1, 0.0, -5.2), Vec3::new(4.6, 0.0, -5.2)),
    WallSegment::timber(Vec3::new(4.6, 0.0, -5.2), Vec3::new(6.8, 0.36, -5.2)),
    WallSegment::timber(Vec3::new(6.8, 0.36, -5.2), Vec3::new(10.0, 0.36, -5.2)),
    // Right inner wall from tee to sand bunker & around sand
    WallSegment::timber(Vec3::new(1.6, 0.0, 6.0), Vec3::new(1.6, 0.0, -0.8)),
    WallSegment::timber(Vec3::new(1.6, 0.0, -0.8), Vec3::new(3.2, 0.0, -0.8)),
    WallSegment::timber(Vec3::new(3.2, 0.0, -0.8), Vec3::new(3.2, 0.0, -2.2)),
    // South wall of right leg + ramp + green
    WallSegment::timber(Vec3::new(3.2, 0.0, -2.2), Vec3::new(4.6, 0.0, -2.2)),
    WallSegment::timber(Vec3::new(4.6, 0.0, -2.2), Vec3::new(6.8, 0.36, -2.2)),
    WallSegment::timber(Vec3::new(6.8, 0.36, -2.2), Vec3::new(10.0, 0.36, -2.2)),
    // Far right end rail behind cup
    WallSegment::timber(Vec3::new(10.0, 0.36, -5.2), Vec3::new(10.0, 0.36, -2.2)),
];

const HOLE_2_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::Boulder,
        pos: Vec3::new(3.8, GROUND_Y, 1.4),
        yaw: 0.5,
        scale: 1.2,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-3.4, GROUND_Y, -4.6),
        yaw: 0.9,
        scale: 1.25,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(5.6, GROUND_Y, 1.8),
        yaw: 2.1,
        scale: 1.1,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(10.5, GROUND_Y, -5.5),
        yaw: 0.0,
        scale: 1.0,
    },
];

// ============================================================================
// Hole 3 — Old Windmill (Par 3)
// ============================================================================
const HOLE_3_SURFACES: &[SurfaceRect] = &[
    SurfaceRect::flat(-1.8, 1.8, -2.4, 6.2, 0.0, SurfaceKind::Turf),
    SurfaceRect::ramp_z(-1.8, 1.8, -5.4, -2.4, 0.55, 0.0, SurfaceKind::Turf),
    SurfaceRect::flat(-2.2, 2.2, -9.6, -5.4, 0.55, SurfaceKind::Green),
];

const HOLE_3_WALLS: &[WallSegment] = &[
    // Tee back & approach rails
    WallSegment::timber(Vec3::new(-1.8, 0.0, 6.2), Vec3::new(1.8, 0.0, 6.2)),
    WallSegment::timber(Vec3::new(-1.8, 0.0, 6.2), Vec3::new(-1.8, 0.0, -2.4)),
    WallSegment::timber(Vec3::new(1.8, 0.0, 6.2), Vec3::new(1.8, 0.0, -2.4)),
    // Windmill stone archway side cheeks (leaving a 1.3 m central passage!)
    WallSegment::stone(Vec3::new(-1.8, 0.0, -0.5), Vec3::new(-0.65, 0.0, -0.5)),
    WallSegment::stone(Vec3::new(0.65, 0.0, -0.5), Vec3::new(1.8, 0.0, -0.5)),
    // Ramp rails
    WallSegment::timber(Vec3::new(-1.8, 0.0, -2.4), Vec3::new(-1.8, 0.55, -5.4)),
    WallSegment::timber(Vec3::new(1.8, 0.0, -2.4), Vec3::new(1.8, 0.55, -5.4)),
    // Green step-out & perimeter
    WallSegment::timber(Vec3::new(-1.8, 0.55, -5.4), Vec3::new(-2.2, 0.55, -5.4)),
    WallSegment::timber(Vec3::new(1.8, 0.55, -5.4), Vec3::new(2.2, 0.55, -5.4)),
    WallSegment::timber(Vec3::new(-2.2, 0.55, -5.4), Vec3::new(-2.2, 0.55, -9.6)),
    WallSegment::timber(Vec3::new(2.2, 0.55, -5.4), Vec3::new(2.2, 0.55, -9.6)),
    WallSegment::timber(Vec3::new(-2.2, 0.55, -9.6), Vec3::new(2.2, 0.55, -9.6)),
];

const HOLE_3_OBSTACLES: &[ObstacleMotion] = &[ObstacleMotion::Windmill {
    hub: Vec3::new(0.0, 1.05, -0.25),
    shaft_xz: Vec2::Y, // shaft along +Z, blades sweep in XY right in front of the arch!
    blade_length: 1.02,
    blade_half_width: 0.14,
    blade_half_thickness: 0.07,
    blade_count: 2,
    omega: 1.55,
    phase: 0.3,
}];

const HOLE_3_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::WindmillTower,
        pos: Vec3::new(0.0, 0.0, -0.55),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-3.8, GROUND_Y, 2.0),
        yaw: 0.7,
        scale: 1.2,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(3.9, GROUND_Y, -3.0),
        yaw: 2.0,
        scale: 1.3,
    },
    PropPlacement {
        kind: PropKind::FlowerBed,
        pos: Vec3::new(-2.8, GROUND_Y, -0.5),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::FlowerBed,
        pos: Vec3::new(2.8, GROUND_Y, -0.5),
        yaw: 0.0,
        scale: 1.0,
    },
];

// ============================================================================
// Hole 4 — Island Hopper (Par 3)
// ============================================================================
const HOLE_4_SURFACES: &[SurfaceRect] = &[
    // Starting peninsula
    SurfaceRect::flat(-2.8, 1.8, 1.5, 6.2, 0.0, SurfaceKind::Turf),
    // Central boost jump ramp launching over the pond!
    SurfaceRect::boost_ramp_z(-1.1, 1.1, -0.4, 1.5, 0.56, 0.0, Vec2::new(0.0, -20.0)),
    // Safe left timber side-bridge around the pond
    SurfaceRect::flat(-3.2, -2.0, -4.5, 1.5, 0.0, SurfaceKind::Wood),
    // Island green across the pond
    SurfaceRect::flat(-3.2, 2.4, -9.4, -4.0, 0.0, SurfaceKind::Green),
];

const HOLE_4_WALLS: &[WallSegment] = &[
    // Starting tee rails
    WallSegment::timber(Vec3::new(-2.8, 0.0, 6.2), Vec3::new(1.8, 0.0, 6.2)),
    WallSegment::timber(Vec3::new(1.8, 0.0, 6.2), Vec3::new(1.8, 0.0, 1.5)),
    WallSegment::timber(Vec3::new(1.8, 0.0, 1.5), Vec3::new(1.1, 0.0, 1.5)),
    WallSegment::timber(Vec3::new(-2.8, 0.0, 6.2), Vec3::new(-2.8, 0.0, 1.5)),
    WallSegment::timber(Vec3::new(-2.8, 0.0, 1.5), Vec3::new(-3.2, 0.0, 1.5)),
    // Jump ramp side guide rails
    WallSegment::timber(Vec3::new(-1.1, 0.0, 1.5), Vec3::new(-1.1, 0.56, -0.4)),
    WallSegment::timber(Vec3::new(1.1, 0.0, 1.5), Vec3::new(1.1, 0.56, -0.4)),
    // Left side-bridge outer rail (inner edge open to water for adventure!)
    WallSegment::timber(Vec3::new(-3.2, 0.0, 1.5), Vec3::new(-3.2, 0.0, -9.4)),
    // Low front catch curb on island green (airborne jump clears it, rebounds stay on island)
    WallSegment {
        a: Vec3::new(-2.0, 0.0, -4.0),
        b: Vec3::new(2.4, 0.0, -4.0),
        half_thickness: 0.08,
        height: 0.14,
        kind: WallKind::Timber,
    },
    // Island green rails (tall back catch wall so jump landings stay on the island)
    WallSegment::timber(Vec3::new(2.4, 0.0, -4.0), Vec3::new(2.4, 0.0, -9.4)),
    WallSegment {
        a: Vec3::new(-3.2, 0.0, -9.4),
        b: Vec3::new(2.4, 0.0, -9.4),
        half_thickness: 0.12,
        height: 0.65,
        kind: WallKind::Stone,
    },
];

const HOLE_4_WATERS: &[WaterRect] = &[WaterRect {
    min_x: -5.5,
    max_x: 5.5,
    min_z: -5.6,
    max_z: 2.2,
    y: -0.45,
}];

const HOLE_4_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::TimberArch,
        pos: Vec3::new(-2.6, 0.0, -1.8),
        yaw: 0.0,
        scale: 0.72,
    },
    PropPlacement {
        kind: PropKind::Boulder,
        pos: Vec3::new(3.6, GROUND_Y, -2.0),
        yaw: 0.8,
        scale: 1.4,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(4.2, GROUND_Y, -7.8),
        yaw: 1.5,
        scale: 1.25,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(2.9, GROUND_Y, -6.2),
        yaw: 0.0,
        scale: 1.0,
    },
];

// ============================================================================
// Hole 5 — Twin Bridges (Par 3)
// ============================================================================
const HOLE_5_SURFACES: &[SurfaceRect] = &[
    // Starting deck
    SurfaceRect::flat(-2.8, 2.8, 2.2, 6.2, 0.0, SurfaceKind::Turf),
    // Left narrow bridge with boost pad
    SurfaceRect::flat(-2.8, -1.5, -5.2, 2.2, 0.0, SurfaceKind::Wood),
    SurfaceRect::boost_ramp_z(-2.65, -1.65, -2.8, 0.2, 0.01, 0.01, Vec2::new(0.0, -12.0)),
    // Right wider bridge (guarded by sliding gate)
    SurfaceRect::flat(0.9, 2.8, -5.2, 2.2, 0.0, SurfaceKind::Wood),
    // Far green
    SurfaceRect::flat(-2.8, 2.8, -10.2, -5.2, 0.0, SurfaceKind::Green),
];

const HOLE_5_WALLS: &[WallSegment] = &[
    // Outer perimeter
    WallSegment::timber(Vec3::new(-2.8, 0.0, 6.2), Vec3::new(2.8, 0.0, 6.2)),
    WallSegment::timber(Vec3::new(-2.8, 0.0, 6.2), Vec3::new(-2.8, 0.0, -10.2)),
    WallSegment::timber(Vec3::new(2.8, 0.0, 6.2), Vec3::new(2.8, 0.0, -10.2)),
    WallSegment::timber(Vec3::new(-2.8, 0.0, -10.2), Vec3::new(2.8, 0.0, -10.2)),
    // Inner canyon divider lip on tee & green
    WallSegment::timber(Vec3::new(-1.5, 0.0, 2.2), Vec3::new(0.9, 0.0, 2.2)),
    WallSegment::timber(Vec3::new(-1.5, 0.0, -5.2), Vec3::new(0.9, 0.0, -5.2)),
    // 45-degree bank wall on far left to aim boost-bridge shots toward the cup!
    WallSegment::timber(Vec3::new(-2.8, 0.0, -8.2), Vec3::new(-0.8, 0.0, -10.2)),
];

const HOLE_5_OBSTACLES: &[ObstacleMotion] = &[ObstacleMotion::Slider {
    start: Vec3::new(1.25, 0.18, -1.5),
    end: Vec3::new(2.45, 0.18, -1.5),
    half_size: Vec3::new(0.32, 0.18, 0.18),
    speed: 2.1,
    phase: 0.0,
}];

const HOLE_5_WATERS: &[WaterRect] = &[WaterRect {
    min_x: -5.5,
    max_x: 5.5,
    min_z: -5.5,
    max_z: 2.5,
    y: -0.5,
}];

const HOLE_5_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(-3.3, GROUND_Y, 3.0),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(3.3, GROUND_Y, 3.0),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-4.8, GROUND_Y, -7.2),
        yaw: 0.3,
        scale: 1.2,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(4.8, GROUND_Y, -7.8),
        yaw: 1.8,
        scale: 1.15,
    },
];

// ============================================================================
// Hole 6 — Pinball Ruins (Par 3)
// ============================================================================
const HOLE_6_SURFACES: &[SurfaceRect] = &[
    SurfaceRect::flat(-3.6, 3.6, -4.5, 5.8, 0.0, SurfaceKind::Turf),
    SurfaceRect::flat(-3.6, 3.6, -8.8, -4.5, 0.0, SurfaceKind::Green),
];

const HOLE_6_WALLS: &[WallSegment] = &[
    // Back tee rail & side walls
    WallSegment::stone(Vec3::new(-2.0, 0.0, 5.8), Vec3::new(2.0, 0.0, 5.8)),
    WallSegment::stone(Vec3::new(-2.0, 0.0, 5.8), Vec3::new(-3.6, 0.0, 3.8)),
    WallSegment::stone(Vec3::new(2.0, 0.0, 5.8), Vec3::new(3.6, 0.0, 3.8)),
    WallSegment::stone(Vec3::new(-3.6, 0.0, 3.8), Vec3::new(-3.6, 0.0, -6.6)),
    WallSegment::stone(Vec3::new(3.6, 0.0, 3.8), Vec3::new(3.6, 0.0, -6.6)),
    // Angled funnel walls behind the green
    WallSegment::stone(Vec3::new(-3.6, 0.0, -6.6), Vec3::new(-1.4, 0.0, -8.8)),
    WallSegment::stone(Vec3::new(3.6, 0.0, -6.6), Vec3::new(1.4, 0.0, -8.8)),
    WallSegment::stone(Vec3::new(-1.4, 0.0, -8.8), Vec3::new(1.4, 0.0, -8.8)),
];

const HOLE_6_BUMPERS: &[BumperPost] = &[
    BumperPost {
        base: Vec3::new(0.0, 0.0, 1.8),
        radius: 0.42,
        height: 0.36,
        restitution: 1.25,
    },
    BumperPost {
        base: Vec3::new(-1.7, 0.0, -0.4),
        radius: 0.40,
        height: 0.36,
        restitution: 1.25,
    },
    BumperPost {
        base: Vec3::new(1.7, 0.0, -0.4),
        radius: 0.40,
        height: 0.36,
        restitution: 1.25,
    },
    BumperPost {
        base: Vec3::new(-1.1, 0.0, -3.1),
        radius: 0.38,
        height: 0.36,
        restitution: 1.25,
    },
    BumperPost {
        base: Vec3::new(1.1, 0.0, -3.1),
        radius: 0.38,
        height: 0.36,
        restitution: 1.25,
    },
];

const HOLE_6_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::Boulder,
        pos: Vec3::new(-4.8, GROUND_Y, 1.2),
        yaw: 0.3,
        scale: 1.3,
    },
    PropPlacement {
        kind: PropKind::Boulder,
        pos: Vec3::new(4.9, GROUND_Y, -2.5),
        yaw: 1.9,
        scale: 1.2,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-5.0, GROUND_Y, -6.0),
        yaw: 0.6,
        scale: 1.2,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(5.2, GROUND_Y, 4.2),
        yaw: 2.3,
        scale: 1.1,
    },
];

// ============================================================================
// Hole 7 — Spiral Ramp (Par 4)
// ============================================================================
const HOLE_7_SURFACES: &[SurfaceRect] = &[
    // Lower left tee deck
    SurfaceRect::flat(-3.4, -0.8, 2.0, 6.4, 0.0, SurfaceKind::Turf),
    // Uphill left ramp to upper level
    SurfaceRect::ramp_z(-3.4, -0.8, -3.0, 2.0, 0.95, 0.0, SurfaceKind::Wood),
    // Upper turnaround terrace
    SurfaceRect::flat(-3.4, 3.4, -6.2, -3.0, 0.95, SurfaceKind::Turf),
    // Downhill right return ramp
    SurfaceRect::ramp_z(0.8, 3.4, -3.0, 2.0, 0.95, 0.0, SurfaceKind::Wood),
    // Lower right green
    SurfaceRect::flat(0.8, 3.4, 2.0, 6.4, 0.0, SurfaceKind::Green),
    // Flanking sand bunker on the right side of the green
    SurfaceRect::flat(3.4, 4.5, 2.6, 5.4, 0.0, SurfaceKind::Sand),
];

const HOLE_7_WALLS: &[WallSegment] = &[
    // Left lower + ramp + upper outer wall
    WallSegment::timber(Vec3::new(-3.4, 0.0, 6.4), Vec3::new(-0.8, 0.0, 6.4)),
    WallSegment::timber(Vec3::new(-3.4, 0.0, 6.4), Vec3::new(-3.4, 0.0, 2.0)),
    WallSegment::timber(Vec3::new(-3.4, 0.0, 2.0), Vec3::new(-3.4, 0.95, -3.0)),
    WallSegment::timber(Vec3::new(-3.4, 0.95, -3.0), Vec3::new(-3.4, 0.95, -4.8)),
    // Banked corners on upper U-turn
    WallSegment::timber(Vec3::new(-3.4, 0.95, -4.8), Vec3::new(-2.0, 0.95, -6.2)),
    WallSegment::timber(Vec3::new(-2.0, 0.95, -6.2), Vec3::new(2.0, 0.95, -6.2)),
    WallSegment::timber(Vec3::new(2.0, 0.95, -6.2), Vec3::new(3.4, 0.95, -4.8)),
    // Right upper + ramp + green outer wall (with sand pocket)
    WallSegment::timber(Vec3::new(3.4, 0.95, -4.8), Vec3::new(3.4, 0.95, -3.0)),
    WallSegment::timber(Vec3::new(3.4, 0.95, -3.0), Vec3::new(3.4, 0.0, 2.0)),
    WallSegment::timber(Vec3::new(3.4, 0.0, 2.0), Vec3::new(3.4, 0.0, 2.6)),
    WallSegment::timber(Vec3::new(3.4, 0.0, 2.6), Vec3::new(4.5, 0.0, 2.6)),
    WallSegment::timber(Vec3::new(4.5, 0.0, 2.6), Vec3::new(4.5, 0.0, 5.4)),
    WallSegment::timber(Vec3::new(4.5, 0.0, 5.4), Vec3::new(3.4, 0.0, 5.4)),
    WallSegment::timber(Vec3::new(3.4, 0.0, 5.4), Vec3::new(3.4, 0.0, 6.4)),
    WallSegment::timber(Vec3::new(0.8, 0.0, 6.4), Vec3::new(3.4, 0.0, 6.4)),
    // Inner walls along the gap between the two ramps
    WallSegment::timber(Vec3::new(-0.8, 0.0, 6.4), Vec3::new(-0.8, 0.0, 2.0)),
    WallSegment::timber(Vec3::new(-0.8, 0.0, 2.0), Vec3::new(-0.8, 0.95, -3.0)),
    WallSegment::timber(Vec3::new(-0.8, 0.95, -3.0), Vec3::new(0.8, 0.95, -3.0)),
    WallSegment::timber(Vec3::new(0.8, 0.95, -3.0), Vec3::new(0.8, 0.0, 2.0)),
    WallSegment::timber(Vec3::new(0.8, 0.0, 2.0), Vec3::new(0.8, 0.0, 6.4)),
];

const HOLE_7_OBSTACLES: &[ObstacleMotion] = &[ObstacleMotion::Slider {
    start: Vec3::new(0.0, 1.13, -5.6),
    end: Vec3::new(0.0, 1.13, -3.6),
    half_size: Vec3::new(0.22, 0.18, 0.42),
    speed: 1.9,
    phase: 0.4,
}];

const HOLE_7_PROPS: &[PropPlacement] = &[
    PropPlacement {
        // Just past the sliding barrier, which would go through its posts.
        kind: PropKind::TimberArch,
        pos: Vec3::new(0.75, 0.95, -4.6),
        yaw: FRAC_PI_2,
        scale: 1.1,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-5.2, GROUND_Y, -2.0),
        yaw: 0.5,
        scale: 1.3,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(5.8, GROUND_Y, -1.5),
        yaw: 1.6,
        scale: 1.2,
    },
];

// ============================================================================
// Hole 8 — Sand & Streams (Par 4)
// ============================================================================
const HOLE_8_SURFACES: &[SurfaceRect] = &[
    // Starting fairway (south-west)
    SurfaceRect::flat(-4.4, -1.4, 2.0, 7.0, 0.0, SurfaceKind::Turf),
    // Sand bunker guarding the first turn
    SurfaceRect::flat(-4.4, -3.0, 0.2, 2.0, 0.0, SurfaceKind::Sand),
    // Diagonal/horizontal mid-corridor going east
    SurfaceRect::flat(-3.0, 1.6, -1.2, 2.0, 0.0, SurfaceKind::Turf),
    // Stream crossing timber bridge
    SurfaceRect::flat(1.6, 4.4, -3.6, 1.4, 0.0, SurfaceKind::Wood),
    // Sand trap beside northern green approach
    SurfaceRect::flat(0.2, 1.6, -6.2, -3.6, 0.0, SurfaceKind::Sand),
    // Northern green
    SurfaceRect::flat(1.6, 4.6, -8.8, -3.6, 0.0, SurfaceKind::Green),
];

const HOLE_8_WALLS: &[WallSegment] = &[
    // South tee & west wall
    WallSegment::stone(Vec3::new(-4.4, 0.0, 7.0), Vec3::new(-1.4, 0.0, 7.0)),
    WallSegment::stone(Vec3::new(-4.4, 0.0, 7.0), Vec3::new(-4.4, 0.0, 0.2)),
    WallSegment::stone(Vec3::new(-4.4, 0.0, 0.2), Vec3::new(-3.0, 0.0, -1.2)),
    // North edge of mid-corridor
    WallSegment::stone(Vec3::new(-3.0, 0.0, -1.2), Vec3::new(1.6, 0.0, -1.2)),
    // East edge of tee leg & south edge of mid-corridor
    WallSegment::stone(Vec3::new(-1.4, 0.0, 7.0), Vec3::new(-1.4, 0.0, 2.0)),
    WallSegment::stone(Vec3::new(-1.4, 0.0, 2.0), Vec3::new(1.6, 0.0, 2.0)),
    WallSegment::stone(Vec3::new(1.6, 0.0, 2.0), Vec3::new(1.6, 0.0, 1.4)),
    // Bridge & green east wall (with angled bank at south-east corner)
    WallSegment::stone(Vec3::new(1.6, 0.0, 1.4), Vec3::new(3.2, 0.0, 1.4)),
    WallSegment::stone(Vec3::new(3.2, 0.0, 1.4), Vec3::new(4.4, 0.0, 0.2)),
    WallSegment::stone(Vec3::new(4.4, 0.0, 0.2), Vec3::new(4.4, 0.0, -3.6)),
    WallSegment::stone(Vec3::new(4.4, 0.0, -3.6), Vec3::new(4.6, 0.0, -3.6)),
    WallSegment::stone(Vec3::new(4.6, 0.0, -3.6), Vec3::new(4.6, 0.0, -8.8)),
    // Green north & west walls (wrapping sand pocket)
    WallSegment::stone(Vec3::new(1.6, 0.0, -8.8), Vec3::new(4.6, 0.0, -8.8)),
    WallSegment::stone(Vec3::new(1.6, 0.0, -8.8), Vec3::new(1.6, 0.0, -6.2)),
    WallSegment::stone(Vec3::new(1.6, 0.0, -6.2), Vec3::new(0.2, 0.0, -6.2)),
    WallSegment::stone(Vec3::new(0.2, 0.0, -6.2), Vec3::new(0.2, 0.0, -3.6)),
    WallSegment::stone(Vec3::new(0.2, 0.0, -3.6), Vec3::new(1.6, 0.0, -3.6)),
    WallSegment::stone(Vec3::new(1.6, 0.0, -3.6), Vec3::new(1.6, 0.0, -1.2)),
];

const HOLE_8_OBSTACLES: &[ObstacleMotion] = &[ObstacleMotion::Slider {
    start: Vec3::new(2.1, 0.18, -2.0),
    end: Vec3::new(3.9, 0.18, -2.0),
    half_size: Vec3::new(0.42, 0.18, 0.18),
    speed: 2.0,
    phase: 1.1,
}];

const HOLE_8_WATERS: &[WaterRect] = &[WaterRect {
    min_x: -6.0,
    max_x: 7.0,
    min_z: -3.8,
    max_z: -1.1,
    y: -0.4,
}];

const HOLE_8_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::Boulder,
        pos: Vec3::new(-0.8, GROUND_Y, -2.5),
        yaw: 0.4,
        scale: 1.3,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-5.8, GROUND_Y, 3.8),
        yaw: 1.2,
        scale: 1.25,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(6.2, GROUND_Y, -6.0),
        yaw: 2.4,
        scale: 1.3,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(4.9, GROUND_Y, -8.5),
        yaw: 0.0,
        scale: 1.0,
    },
];

// ============================================================================
// Hole 9 — Castle Courtyard (Par 4)
// ============================================================================
const HOLE_9_SURFACES: &[SurfaceRect] = &[
    // Outer approach before moat drawbridge
    SurfaceRect::flat(-1.8, 1.8, 5.2, 9.2, 0.0, SurfaceKind::Turf),
    // Drawbridge ramp rising into castle courtyard
    SurfaceRect::ramp_z(-1.6, 1.6, 1.8, 5.2, 0.68, 0.0, SurfaceKind::Wood),
    // Grand castle courtyard
    SurfaceRect::flat(-4.0, 4.0, -6.4, 1.8, 0.68, SurfaceKind::Turf),
    // Short ramp to crowned royal green
    SurfaceRect::ramp_z(-2.2, 2.2, -8.0, -6.4, 0.98, 0.68, SurfaceKind::Turf),
    // Royal green
    SurfaceRect::flat(-2.2, 2.2, -11.4, -8.0, 0.98, SurfaceKind::Green),
];

const HOLE_9_WALLS: &[WallSegment] = &[
    // Approach & drawbridge rails
    WallSegment::castle(Vec3::new(-1.8, 0.0, 9.2), Vec3::new(1.8, 0.0, 9.2)),
    WallSegment::castle(Vec3::new(-1.8, 0.0, 9.2), Vec3::new(-1.8, 0.0, 5.2)),
    WallSegment::castle(Vec3::new(1.8, 0.0, 9.2), Vec3::new(1.8, 0.0, 5.2)),
    WallSegment::timber(Vec3::new(-1.6, 0.0, 5.2), Vec3::new(-1.6, 0.68, 1.8)),
    WallSegment::timber(Vec3::new(1.6, 0.0, 5.2), Vec3::new(1.6, 0.68, 1.8)),
    // Courtyard front walls
    WallSegment::castle(Vec3::new(-4.0, 0.68, 1.8), Vec3::new(-1.6, 0.68, 1.8)),
    WallSegment::castle(Vec3::new(1.6, 0.68, 1.8), Vec3::new(4.0, 0.68, 1.8)),
    // Courtyard side walls & angled battlements
    WallSegment::castle(Vec3::new(-4.0, 0.68, 1.8), Vec3::new(-4.0, 0.68, -4.6)),
    WallSegment::castle(Vec3::new(4.0, 0.68, 1.8), Vec3::new(4.0, 0.68, -4.6)),
    WallSegment::castle(Vec3::new(-4.0, 0.68, -4.6), Vec3::new(-2.2, 0.68, -6.4)),
    WallSegment::castle(Vec3::new(4.0, 0.68, -4.6), Vec3::new(2.2, 0.68, -6.4)),
    // Royal green ramp & perimeter
    WallSegment::castle(Vec3::new(-2.2, 0.68, -6.4), Vec3::new(-2.2, 0.98, -8.0)),
    WallSegment::castle(Vec3::new(2.2, 0.68, -6.4), Vec3::new(2.2, 0.98, -8.0)),
    WallSegment::castle(Vec3::new(-2.2, 0.98, -8.0), Vec3::new(-2.2, 0.98, -11.4)),
    WallSegment::castle(Vec3::new(2.2, 0.98, -8.0), Vec3::new(2.2, 0.98, -11.4)),
    WallSegment::castle(Vec3::new(-2.2, 0.98, -11.4), Vec3::new(2.2, 0.98, -11.4)),
];

const HOLE_9_BUMPERS: &[BumperPost] = &[
    BumperPost {
        base: Vec3::new(-2.4, 0.68, -0.4),
        radius: 0.36,
        height: 0.36,
        restitution: 1.2,
    },
    BumperPost {
        base: Vec3::new(2.4, 0.68, -0.4),
        radius: 0.36,
        height: 0.36,
        restitution: 1.2,
    },
];

const HOLE_9_OBSTACLES: &[ObstacleMotion] = &[ObstacleMotion::Spinner {
    pivot: Vec3::new(0.0, 0.68, -2.5),
    half_length: 2.1,
    half_width: 0.16,
    height: 0.32,
    omega: 1.35,
    phase: 0.0,
}];

const HOLE_9_WATERS: &[WaterRect] = &[WaterRect {
    min_x: -6.0,
    max_x: 6.0,
    min_z: 1.6,
    max_z: 5.4,
    y: -0.45,
}];

const HOLE_9_PROPS: &[PropPlacement] = &[
    PropPlacement {
        kind: PropKind::CastleArch,
        pos: Vec3::new(0.0, 0.68, 1.8),
        yaw: 0.0,
        scale: 1.0,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(-2.6, GROUND_Y, -11.4),
        yaw: 0.0,
        scale: 1.1,
    },
    PropPlacement {
        kind: PropKind::Lantern,
        pos: Vec3::new(2.6, GROUND_Y, -11.4),
        yaw: 0.0,
        scale: 1.1,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(-5.8, GROUND_Y, -3.0),
        yaw: 0.8,
        scale: 1.35,
    },
    PropPlacement {
        kind: PropKind::Pine,
        pos: Vec3::new(5.8, GROUND_Y, -3.5),
        yaw: 2.2,
        scale: 1.35,
    },
];

/// All 9 handcrafted holes of the Minigolf course, in order.
pub const HOLES: [HoleLayout; 9] = [
    HoleLayout {
        number: 1,
        name: "Welcome Green",
        par: 2,
        tee: Vec3::new(0.0, 0.0, 5.2),
        tee_yaw: 0.0,
        cup: Vec3::new(0.0, 0.0, -5.0),
        overview_focus: Vec3::new(0.0, 0.0, 0.0),
        overview_distance: 14.5,
        water_y: -1.4,
        surfaces: HOLE_1_SURFACES,
        walls: HOLE_1_WALLS,
        bumpers: &[],
        obstacles: &[],
        waters: &[],
        props: HOLE_1_PROPS,
    },
    HoleLayout {
        number: 2,
        name: "Dogleg Timber",
        par: 3,
        tee: Vec3::new(0.0, 0.0, 4.8),
        tee_yaw: 0.0,
        cup: Vec3::new(8.6, 0.36, -3.7),
        overview_focus: Vec3::new(3.8, 0.2, 0.4),
        overview_distance: 17.0,
        water_y: -1.4,
        surfaces: HOLE_2_SURFACES,
        walls: HOLE_2_WALLS,
        bumpers: &[],
        obstacles: &[],
        waters: &[],
        props: HOLE_2_PROPS,
    },
    HoleLayout {
        number: 3,
        name: "Old Windmill",
        par: 3,
        tee: Vec3::new(0.0, 0.0, 4.8),
        tee_yaw: 0.0,
        cup: Vec3::new(0.0, 0.55, -7.8),
        overview_focus: Vec3::new(0.0, 0.3, -1.8),
        overview_distance: 17.5,
        water_y: -1.4,
        surfaces: HOLE_3_SURFACES,
        walls: HOLE_3_WALLS,
        bumpers: &[],
        obstacles: HOLE_3_OBSTACLES,
        waters: &[],
        props: HOLE_3_PROPS,
    },
    HoleLayout {
        number: 4,
        name: "Island Hopper",
        par: 3,
        tee: Vec3::new(0.0, 0.0, 4.8),
        tee_yaw: 0.0,
        cup: Vec3::new(0.0, 0.0, -7.2),
        overview_focus: Vec3::new(-0.4, 0.0, -1.6),
        overview_distance: 18.0,
        water_y: -1.4,
        surfaces: HOLE_4_SURFACES,
        walls: HOLE_4_WALLS,
        bumpers: &[],
        obstacles: &[],
        waters: HOLE_4_WATERS,
        props: HOLE_4_PROPS,
    },
    HoleLayout {
        number: 5,
        name: "Twin Bridges",
        par: 3,
        tee: Vec3::new(0.0, 0.0, 4.8),
        tee_yaw: 0.0,
        cup: Vec3::new(0.0, 0.0, -8.2),
        overview_focus: Vec3::new(0.0, 0.0, -2.0),
        overview_distance: 18.5,
        water_y: -1.4,
        surfaces: HOLE_5_SURFACES,
        walls: HOLE_5_WALLS,
        bumpers: &[],
        obstacles: HOLE_5_OBSTACLES,
        waters: HOLE_5_WATERS,
        props: HOLE_5_PROPS,
    },
    HoleLayout {
        number: 6,
        name: "Pinball Ruins",
        par: 3,
        tee: Vec3::new(0.0, 0.0, 4.6),
        tee_yaw: 0.0,
        cup: Vec3::new(0.0, 0.0, -7.2),
        overview_focus: Vec3::new(0.0, 0.0, -1.5),
        overview_distance: 17.5,
        water_y: -1.4,
        surfaces: HOLE_6_SURFACES,
        walls: HOLE_6_WALLS,
        bumpers: HOLE_6_BUMPERS,
        obstacles: &[],
        waters: &[],
        props: HOLE_6_PROPS,
    },
    HoleLayout {
        number: 7,
        name: "Spiral Ramp",
        par: 4,
        tee: Vec3::new(-2.1, 0.0, 5.0),
        tee_yaw: 0.0,
        cup: Vec3::new(2.1, 0.0, 5.0),
        overview_focus: Vec3::new(0.0, 0.5, 0.0),
        overview_distance: 18.5,
        water_y: -1.4,
        surfaces: HOLE_7_SURFACES,
        walls: HOLE_7_WALLS,
        bumpers: &[],
        obstacles: HOLE_7_OBSTACLES,
        waters: &[],
        props: HOLE_7_PROPS,
    },
    HoleLayout {
        number: 8,
        name: "Sand & Streams",
        par: 4,
        tee: Vec3::new(-2.9, 0.0, 5.6),
        tee_yaw: 0.0,
        cup: Vec3::new(3.1, 0.0, -7.2),
        overview_focus: Vec3::new(0.2, 0.0, -0.8),
        overview_distance: 19.5,
        water_y: -1.4,
        surfaces: HOLE_8_SURFACES,
        walls: HOLE_8_WALLS,
        bumpers: &[],
        obstacles: HOLE_8_OBSTACLES,
        waters: HOLE_8_WATERS,
        props: HOLE_8_PROPS,
    },
    HoleLayout {
        number: 9,
        name: "Castle Courtyard",
        par: 4,
        tee: Vec3::new(0.0, 0.0, 7.8),
        tee_yaw: 0.0,
        cup: Vec3::new(0.0, 0.98, -10.0),
        overview_focus: Vec3::new(0.0, 0.6, -1.2),
        overview_distance: 22.0,
        water_y: -1.4,
        surfaces: HOLE_9_SURFACES,
        walls: HOLE_9_WALLS,
        bumpers: HOLE_9_BUMPERS,
        obstacles: HOLE_9_OBSTACLES,
        waters: HOLE_9_WATERS,
        props: HOLE_9_PROPS,
    },
];

/// Return the [`HoleLayout`] for 0-based `index`, clamped safely to the last hole.
pub fn hole_layout(index: u8) -> &'static HoleLayout {
    &HOLES[(index as usize).min(HOLES.len() - 1)]
}

/// Direction unit vector in XZ corresponding to horizontal `yaw` (`0.0` = `-Z` forward).
pub fn yaw_dir_xz(yaw: f32) -> Vec2 {
    let (sin, cos) = yaw.sin_cos();
    Vec2::new(-sin, -cos)
}

/// Shortest-arc angular difference wrapped to `(-π, π]`.
pub fn normalize_angle(angle: f32) -> f32 {
    let mut wrapped = (angle + PI).rem_euclid(std::f32::consts::TAU) - PI;
    if wrapped <= -PI {
        wrapped += std::f32::consts::TAU;
    }
    wrapped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CUP_RADIUS;

    fn dist_point_to_segment_xz(p: Vec2, a: Vec2, b: Vec2) -> f32 {
        let ab = b - a;
        let len_sq = ab.length_squared();
        if len_sq < 1e-6 {
            return p.distance(a);
        }
        let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
        p.distance(a + ab * t)
    }

    #[test]
    fn every_hole_has_valid_tee_and_cup_on_playable_surfaces() {
        for (idx, hole) in HOLES.iter().enumerate() {
            assert_eq!(hole.number as usize, idx + 1);
            assert!(hole.par >= 2 && hole.par <= 5);

            let (tee_surf, tee_y) = hole
                .surface_below(hole.tee.x, hole.tee.z, hole.tee.y + 0.05)
                .unwrap_or_else(|| panic!("Hole {} tee has no surface", hole.number));
            assert!(
                (tee_y - hole.tee.y).abs() < 0.02,
                "Hole {} tee y mismatch: {tee_y} vs {}",
                hole.number,
                hole.tee.y
            );
            assert_ne!(tee_surf.kind, SurfaceKind::Sand);
            assert_ne!(tee_surf.kind, SurfaceKind::Boost);

            let (cup_surf, cup_y) = hole
                .surface_below(hole.cup.x, hole.cup.z, hole.cup.y + 0.05)
                .unwrap_or_else(|| panic!("Hole {} cup has no surface", hole.number));
            assert!(
                (cup_y - hole.cup.y).abs() < 0.02,
                "Hole {} cup y mismatch: {cup_y} vs {}",
                hole.number,
                hole.cup.y
            );
            assert_eq!(
                cup_surf.kind,
                SurfaceKind::Green,
                "Hole {} cup should sit on Green",
                hole.number
            );
        }
    }

    #[test]
    fn every_holes_cup_is_clear_of_walls_and_bumpers() {
        for hole in &HOLES {
            let cup_xz = Vec2::new(hole.cup.x, hole.cup.z);
            for wall in hole.walls {
                let d = dist_point_to_segment_xz(
                    cup_xz,
                    Vec2::new(wall.a.x, wall.a.z),
                    Vec2::new(wall.b.x, wall.b.z),
                );
                assert!(
                    d > CUP_RADIUS + wall.half_thickness + 0.15,
                    "Hole {} cup too close to wall ({d:.2} m)",
                    hole.number
                );
            }
            for bumper in hole.bumpers {
                let d = cup_xz.distance(Vec2::new(bumper.base.x, bumper.base.z));
                assert!(
                    d > CUP_RADIUS + bumper.radius + 0.25,
                    "Hole {} cup too close to bumper ({d:.2} m)",
                    hole.number
                );
            }
        }
    }

    #[test]
    fn gates_stand_on_the_course_and_everything_else_on_the_grass_beside_it() {
        for hole in &HOLES {
            for prop in hole.props {
                let Vec3 { x, y, z } = prop.pos;
                let at = format!("Hole {}'s {:?} at {}", hole.number, prop.kind, prop.pos);
                match prop.kind {
                    PropKind::WindmillTower | PropKind::CastleArch | PropKind::TimberArch => {
                        let deck = hole.surface_below(x, z, y + 0.05).map(|(_, deck)| deck);
                        assert!(
                            deck.is_some_and(|deck| (deck - y).abs() < 0.01),
                            "{at} isn't on the deck ({deck:?})"
                        );
                    }
                    PropKind::Pine
                    | PropKind::Boulder
                    | PropKind::Lantern
                    | PropKind::FlowerBed => {
                        assert_eq!(y, GROUND_Y, "{at} isn't on the grass");
                        assert!(
                            !hole.surfaces.iter().any(|surf| surf.contains(x, z)),
                            "{at} is under the course"
                        );
                        assert!(
                            prop.kind == PropKind::Boulder
                                || !hole.waters.iter().any(|water| water.contains(x, z)),
                            "{at} is in the water"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn water_and_decks_are_above_the_grass() {
        for hole in &HOLES {
            for water in hole.waters {
                assert!(water.y > GROUND_Y, "Hole {}'s water", hole.number);
            }
            for surf in hole.surfaces {
                let lowest = surf
                    .height_at(surf.min_x, surf.min_z)
                    .min(surf.height_at(surf.max_x, surf.max_z));
                assert!(lowest > GROUND_Y, "Hole {}'s {:?}", hole.number, surf.kind);
            }
        }
    }

    #[test]
    fn hole_layout_clamps_out_of_range_indices() {
        assert_eq!(hole_layout(0).number, 1);
        assert_eq!(hole_layout(8).number, 9);
        assert_eq!(hole_layout(99).number, 9);
    }

    #[test]
    fn yaw_zero_points_along_neg_z() {
        let dir = yaw_dir_xz(0.0);
        assert!(dir.distance(Vec2::NEG_Y) < 1e-5);
    }
}
