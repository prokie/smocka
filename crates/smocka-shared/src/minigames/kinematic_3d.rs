//! Shared 3D arena geometry ([`Block`], [`Ramp`]), bot-terrain conversion, kinematic
//! [`MoveAndSlide`] movement, and deterministic capsule separation for first/third-person 3D
//! minigames (`shooter3d`, `melee`).

use std::time::Duration;

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::PeerId;

use crate::bots::terrain::{Solid, Terrain};
use crate::controls::{AnalogAxis, analog_vec2};

/// Separation passes per tick to resolve chains of overlapping players.
const SEPARATION_PASSES: usize = 3;
/// Small upward lift when starting a downward ground shape cast so flush contact never starts
/// penetrating.
const GROUND_PROBE_LIFT: f32 = 0.04;

/// What kind of surface a [`Block`] is, which decides how arena visuals dress it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Floor,
    Wall,
    Cover,
    Platform,
}

/// An axis-aligned solid box in an arena, spanning `min` to `max` (in metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub min: Vec3,
    pub max: Vec3,
    pub kind: BlockKind,
}

impl Block {
    pub const fn new(min: Vec3, max: Vec3, kind: BlockKind) -> Self {
        Self { min, max, kind }
    }

    /// World-space centre of the block.
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Full extents along X, Y and Z.
    pub fn size(self) -> Vec3 {
        self.max - self.min
    }

    /// The corners of each of the six sides, counter-clockwise seen from outside.
    pub fn faces(self) -> Vec<Vec<Vec3>> {
        let half = self.size() * 0.5;
        // Two directions along each side, so that `along` × `up` points out of it.
        [
            (Vec3::Y, Vec3::Z),
            (Vec3::Z, Vec3::Y),
            (Vec3::Z, Vec3::X),
            (Vec3::X, Vec3::Z),
            (Vec3::X, Vec3::Y),
            (Vec3::Y, Vec3::X),
        ]
        .into_iter()
        .map(|(along, up)| {
            [-along - up, along - up, along + up, -along + up]
                .map(|corner| self.center() + (along.cross(up) + corner) * half)
                .into()
        })
        .collect()
    }
}

/// Which way a flat face looks, given its corners counter-clockwise from the front, as
/// [`Block::faces`] and [`Ramp::faces`] produce them.
pub fn face_normal(face: &[Vec3]) -> Vec3 {
    (face[1] - face[0]).cross(face[2] - face[0]).normalize()
}

/// Which horizontal axis a [`Ramp`] climbs toward its high edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampDirection {
    /// Low at `min.x`, high at `max.x`.
    PosX,
    /// Low at `max.x`, high at `min.x`.
    NegX,
    /// Low at `min.z`, high at `max.z`.
    PosZ,
    /// Low at `max.z`, high at `min.z`.
    NegZ,
}

/// A solid right-triangular prism rising from `min.y` at its low edge to `max.y` at its high edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    pub min: Vec3,
    pub max: Vec3,
    pub rise: RampDirection,
}

impl Ramp {
    pub const fn new(min: Vec3, max: Vec3, rise: RampDirection) -> Self {
        Self { min, max, rise }
    }

    /// The six corner vertices of this wedge, relative to its bounding-box centre ([`Self::center`]).
    ///
    /// Order:
    /// - `0`, `1`: low edge (bottom), right-to-left when facing up the slope
    /// - `2`, `3`: high edge (bottom), matching `0`, `1`
    /// - `4`, `5`: high edge (top), directly above `2`, `3`
    ///
    /// Both the Avian3d [`Collider::convex_hull`] and 3D meshes (via [`Self::faces`]) are built
    /// from these exact vertices so visuals and physics match vertex-for-vertex.
    pub fn local_vertices(self) -> [Vec3; 6] {
        let half = (self.max - self.min) * 0.5;
        let (x, y, z) = (half.x, half.y, half.z);
        match self.rise {
            RampDirection::PosX => [
                Vec3::new(-x, -y, z),
                Vec3::new(-x, -y, -z),
                Vec3::new(x, -y, z),
                Vec3::new(x, -y, -z),
                Vec3::new(x, y, z),
                Vec3::new(x, y, -z),
            ],
            RampDirection::NegX => [
                Vec3::new(x, -y, -z),
                Vec3::new(x, -y, z),
                Vec3::new(-x, -y, -z),
                Vec3::new(-x, -y, z),
                Vec3::new(-x, y, -z),
                Vec3::new(-x, y, z),
            ],
            RampDirection::PosZ => [
                Vec3::new(-x, -y, -z),
                Vec3::new(x, -y, -z),
                Vec3::new(-x, -y, z),
                Vec3::new(x, -y, z),
                Vec3::new(-x, y, z),
                Vec3::new(x, y, z),
            ],
            RampDirection::NegZ => [
                Vec3::new(x, -y, z),
                Vec3::new(-x, -y, z),
                Vec3::new(x, -y, -z),
                Vec3::new(-x, -y, -z),
                Vec3::new(x, y, -z),
                Vec3::new(-x, y, -z),
            ],
        }
    }

    /// The corners of the slope, the back and the two sides, counter-clockwise seen from outside.
    /// The bottom is left out: it's always on the floor or a platform.
    pub fn faces(self) -> Vec<Vec<Vec3>> {
        let corners = self.local_vertices().map(|corner| self.center() + corner);
        [&[0, 4, 5, 1][..], &[2, 3, 5, 4], &[0, 2, 4], &[1, 5, 3]]
            .into_iter()
            .map(|face| face.iter().map(|&index| corners[index]).collect())
            .collect()
    }

    /// World-space centre of this ramp's bounding box.
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Avian3d convex hull collider matching [`Self::local_vertices`], centred on [`Self::center`].
    /// Spawn with `Position(ramp.center())`.
    pub fn collider(self) -> Collider {
        let verts = self.local_vertices();
        Collider::convex_hull(&verts).expect("ramp vertices form a valid convex prism")
    }
}

/// Convert arena [`Block`]s and [`Ramp`]s into a bot navigation [`Terrain`].
pub fn arena_to_bot_terrain(
    half_extents: Vec2,
    blocks: impl Iterator<Item = Block>,
    ramps: &[Ramp],
) -> Terrain {
    let blocks = blocks.map(|block| Solid::block(block.min, block.max));
    let ramps = ramps.iter().map(|ramp| {
        let climbs = match ramp.rise {
            RampDirection::PosX => Vec2::X,
            RampDirection::NegX => Vec2::NEG_X,
            RampDirection::PosZ => Vec2::Y,
            RampDirection::NegZ => Vec2::NEG_Y,
        };
        Solid::ramp(ramp.min, ramp.max, climbs)
    });
    Terrain::new(half_extents, blocks.chain(ramps).collect())
}

/// Tight downward landing probe used while airborne so flush floor contact registers without
/// grounding falling bodies prematurely in mid-air.
pub const DEFAULT_LANDING_PROBE_DISTANCE: f32 = 0.02;

/// Per-minigame physics constants for [`step_kinematic_body`].
#[derive(Debug, Clone, Copy)]
pub struct KinematicConfig {
    /// Downward gravitational acceleration (m/s²).
    pub gravity: f32,
    /// Steepest walkable surface angle from horizontal (radians).
    pub max_slope_angle: f32,
    /// Downward probe reach when standing still while already grounded (metres).
    pub ground_probe_distance: f32,
    /// Tight downward probe reach used while airborne to confirm flush landings (metres).
    pub landing_probe_distance: f32,
    /// Downward probe reach while moving horizontally so walking downhill snaps cleanly to ramps.
    pub ramp_snap_distance: f32,
}

/// Result of one [`step_kinematic_body`] tick.
#[derive(Debug, Clone, Copy)]
pub struct KinematicStepResult {
    pub position: Vec3,
    /// Horizontal controllable velocity after sliding against non-walkable walls.
    pub walk_vel: Vec2,
    pub vertical_speed: f32,
    pub grounded: bool,
}

/// Whether a surface with `normal` counts as walkable ground under `max_slope_angle`.
pub fn is_walkable(normal: Vec3, max_slope_angle: f32) -> bool {
    normal.y >= max_slope_angle.cos()
}

/// Horizontal wish velocity on the XZ plane for analog stick/keyboard axes relative to `yaw`
/// (CCW around +Y from `-Z`). Preserves partial deflection while capping diagonals at `speed`.
pub fn horizontal_wish_velocity(
    move_x: AnalogAxis,
    move_z: AnalogAxis,
    yaw: f32,
    speed: f32,
) -> Vec3 {
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let wish = analog_vec2(move_x, move_z);
    (right * wish.x + forward * wish.y) * speed
}

/// Cast `probe_shape` straight down from slightly above `center` to find walkable ground within
/// `max_below` metres.
pub fn probe_ground(
    spatial_query: &SpatialQuery,
    probe_shape: &Collider,
    center: Vec3,
    max_below: f32,
    filter: &SpatialQueryFilter,
    max_slope_angle: f32,
) -> Option<ShapeHitData> {
    let origin = center + Vec3::Y * GROUND_PROBE_LIFT;
    let cast = ShapeCastConfig::from_max_distance(GROUND_PROBE_LIFT + max_below);
    spatial_query
        .cast_shape(
            probe_shape,
            origin,
            Quat::IDENTITY,
            Dir3::NEG_Y,
            &cast,
            filter,
        )
        .filter(|hit| is_walkable(hit.normal1, max_slope_angle))
}

/// One deterministic fixed-tick kinematic step against static arena colliders using Avian3d's
/// [`MoveAndSlide`].
///
/// `walk_vel` is the player's controllable horizontal velocity (projected against non-walkable
/// walls on contact); `extra_horiz` is any external horizontal motion for this tick (e.g. melee
/// lunge + knockback, or [`Vec2::ZERO`]).
#[allow(clippy::too_many_arguments)]
pub fn step_kinematic_body(
    move_and_slide: &MoveAndSlide,
    collider: &Collider,
    arena_filter: &SpatialQueryFilter,
    config: KinematicConfig,
    position: Vec3,
    mut walk_vel: Vec2,
    extra_horiz: Vec2,
    mut vertical_speed: f32,
    mut grounded: bool,
    delta: Duration,
) -> KinematicStepResult {
    let dt = delta.as_secs_f32();
    let slide_config = MoveAndSlideConfig::default();
    let horiz = Vec3::new(walk_vel.x + extra_horiz.x, 0.0, walk_vel.y + extra_horiz.y);
    let mut pos = position;

    if grounded {
        // Move horizontally along floors, walls and upward ramps without applying downward gravity
        // so standing still on a ramp never slides downward.
        let mut climbed_slope = false;
        if horiz != Vec3::ZERO {
            let output = move_and_slide.move_and_slide(
                collider,
                pos,
                Quat::IDENTITY,
                horiz,
                delta,
                &slide_config,
                arena_filter,
                |hit| {
                    if is_walkable(**hit.normal, config.max_slope_angle) {
                        climbed_slope = true;
                    } else if let Some(wall) = Vec2::new(hit.normal.x, hit.normal.z).try_normalize()
                    {
                        let into = walk_vel.dot(wall);
                        if into < 0.0 {
                            walk_vel -= wall * into;
                        }
                    }
                    MoveAndSlideHitResponse::Accept
                },
            );
            pos = output.position;
        }

        if climbed_slope && pos.y > position.y + 1e-4 {
            // Climbing a walkable ramp: stay grounded without pulling back down into the slope.
            vertical_speed = 0.0;
            grounded = true;
        } else {
            // Check ground below (including snapping cleanly down ramps when walking downhill).
            let snap_dist = if horiz != Vec3::ZERO {
                config.ramp_snap_distance
            } else {
                config.ground_probe_distance
            };
            if let Some(hit) = probe_ground(
                &move_and_slide.spatial_query,
                collider,
                pos,
                snap_dist,
                arena_filter,
                config.max_slope_angle,
            ) {
                let drop = (hit.distance - GROUND_PROBE_LIFT - slide_config.skin_width).max(0.0);
                pos.y -= drop;
                vertical_speed = 0.0;
                grounded = true;
            } else {
                grounded = false;
            }
        }
    } else {
        vertical_speed -= config.gravity * dt;
        let was_falling = vertical_speed <= 0.0;
        let step_vel = Vec3::new(horiz.x, vertical_speed, horiz.z);
        let mut landed_on_walkable = false;
        let output = move_and_slide.move_and_slide(
            collider,
            pos,
            Quat::IDENTITY,
            step_vel,
            delta,
            &slide_config,
            arena_filter,
            |hit| {
                if is_walkable(**hit.normal, config.max_slope_angle) {
                    if was_falling {
                        landed_on_walkable = true;
                    }
                } else if let Some(wall) = Vec2::new(hit.normal.x, hit.normal.z).try_normalize() {
                    let into = walk_vel.dot(wall);
                    if into < 0.0 {
                        walk_vel -= wall * into;
                    }
                }
                MoveAndSlideHitResponse::Accept
            },
        );
        pos = output.position;
        vertical_speed = output.projected_velocity.y;

        if landed_on_walkable
            || (vertical_speed <= 0.0
                && probe_ground(
                    &move_and_slide.spatial_query,
                    collider,
                    pos,
                    config.landing_probe_distance,
                    arena_filter,
                    config.max_slope_angle,
                )
                .is_some())
        {
            grounded = true;
            vertical_speed = 0.0;
        }
    }

    if walk_vel.length_squared() < 1e-8 {
        walk_vel = Vec2::ZERO;
    }

    KinematicStepResult {
        position: pos,
        walk_vel,
        vertical_speed,
        grounded,
    }
}

/// Push overlapping capsules apart horizontally (when their heights overlap), depenetrating
/// against `arena_filter` so nobody is pushed into walls or cover.
///
/// Sorts `players` by [`PeerId`] so simulated pairs separate identically across peers; `others`
/// are read-only interpolated opponents that a joiner pushes its own predicted body out of.
/// Returns `true` if any position in `players` changed.
pub fn separate_capsules(
    move_and_slide: &MoveAndSlide,
    players: &mut [(PeerId, Entity, Vec3, Collider)],
    others: &[Vec3],
    player_radius: f32,
    player_height: f32,
    arena_filter: &SpatialQueryFilter,
) -> bool {
    if players.len() < 2 && others.is_empty() {
        return false;
    }
    players.sort_by_key(|(owner, _, _, _)| *owner);
    let depen_config = (&MoveAndSlideConfig::default()).into();

    let mut changed = false;
    for _ in 0..SEPARATION_PASSES {
        for i in 0..players.len() {
            for j in (i + 1)..players.len() {
                let (a_pos, b_pos) = (players[i].2, players[j].2);
                if let Some((next_a, next_b)) =
                    separate_horizontal_pair(a_pos, b_pos, player_radius, player_height)
                {
                    let corr_a = move_and_slide.depenetrate(
                        &players[i].3,
                        next_a,
                        Quat::IDENTITY,
                        &depen_config,
                        arena_filter,
                    );
                    let corr_b = move_and_slide.depenetrate(
                        &players[j].3,
                        next_b,
                        Quat::IDENTITY,
                        &depen_config,
                        arena_filter,
                    );
                    players[i].2 = next_a + corr_a;
                    players[j].2 = next_b + corr_b;
                    changed = true;
                }
            }
        }
        if !others.is_empty() {
            for (_, _, pos, collider) in players.iter_mut() {
                for &other in others {
                    if let Some(pushed) =
                        push_out_horizontal(*pos, other, player_radius, player_height)
                    {
                        let corr = move_and_slide.depenetrate(
                            collider,
                            pushed,
                            Quat::IDENTITY,
                            &depen_config,
                            arena_filter,
                        );
                        *pos = pushed + corr;
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

/// If two capsules at `a` and `b` overlap in both height and XZ, return their horizontally pushed
/// positions (half the push each).
pub fn separate_horizontal_pair(
    a: Vec3,
    b: Vec3,
    player_radius: f32,
    player_height: f32,
) -> Option<(Vec3, Vec3)> {
    if (a.y - b.y).abs() >= player_height {
        return None;
    }
    let gap = Vec2::new(b.x - a.x, b.z - a.z);
    let min_dist = 2.0 * player_radius;
    let dist = gap.length();
    if dist >= min_dist {
        return None;
    }
    let dir = gap.try_normalize().unwrap_or(Vec2::X);
    let half = dir * ((min_dist - dist) * 0.5);
    Some((
        Vec3::new(a.x - half.x, a.y, a.z - half.y),
        Vec3::new(b.x + half.x, b.y, b.z + half.y),
    ))
}

/// Push `position` horizontally out of `other` if their capsules overlap.
pub fn push_out_horizontal(
    position: Vec3,
    other: Vec3,
    player_radius: f32,
    player_height: f32,
) -> Option<Vec3> {
    if (position.y - other.y).abs() >= player_height {
        return None;
    }
    let gap = Vec2::new(position.x - other.x, position.z - other.z);
    let min_dist = 2.0 * player_radius;
    let dist = gap.length();
    if dist >= min_dist {
        return None;
    }
    let dir = gap.try_normalize().unwrap_or(Vec2::X);
    let pushed = Vec2::new(other.x, other.z) + dir * min_dist;
    Some(Vec3::new(pushed.x, position.y, pushed.y))
}
