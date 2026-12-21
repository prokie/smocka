//! 3D Shooter arena layouts and their static Avian3d colliders.
//!
//! Arenas are plain data ([`Block`]s, [`Ramp`]s and spawn points) so both the core plugin (which
//! spawns static physics colliders for headless simulation and tests) and
//! [`Shooter3dVisualsPlugin`](super::Shooter3dVisualsPlugin) (which spawns matching 3D meshes)
//! build from the exact same geometry.

use avian3d::prelude::*;
use bevy::prelude::*;

use super::PHASE;
use super::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT, WALL_THICKNESS};
use crate::physics::{pause_physics, unpause_physics};

/// What kind of surface a [`Block`] is, used to colour its material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Floor,
    Wall,
    Cover,
    Platform,
}

/// An axis-aligned solid box in the arena, spanning `min` to `max` (in metres).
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
    /// Both the Avian3d [`Collider::convex_hull`] and the 3D mesh are built from these exact
    /// vertices so visuals and physics match vertex-for-vertex.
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
    /// The bottom is left out: it's always on the floor.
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

    /// Avian3d convex hull collider matching [`Self::local_vertices`].
    pub fn collider(self) -> Collider {
        let verts = self.local_vertices();
        Collider::convex_hull(&verts).expect("ramp vertices form a valid convex prism")
    }
}

/// One complete arena layout: solid blocks, ramps, and 8 player spawn positions (feet coordinates).
pub struct ArenaLayout {
    pub thumbnail: &'static str,
    pub blocks: &'static [Block],
    pub ramps: &'static [Ramp],
    pub spawns: &'static [Vec3; 8],
}

/// The default courtyard arena: a 32×24 m floor, four perimeter walls, five cover blocks, and two
/// raised end platforms with walkable ramps.
pub const COURTYARD: ArenaLayout = ArenaLayout {
    thumbnail: "minigames/shooter3d/thumbnail.png",
    blocks: &[
        // Floor slab (top surface at y = 0).
        Block::new(
            Vec3::new(-ARENA_HALF_X, -WALL_THICKNESS, -ARENA_HALF_Z),
            Vec3::new(ARENA_HALF_X, 0.0, ARENA_HALF_Z),
            BlockKind::Floor,
        ),
        // Four outer perimeter walls.
        Block::new(
            Vec3::new(
                -(ARENA_HALF_X + WALL_THICKNESS),
                0.0,
                -(ARENA_HALF_Z + WALL_THICKNESS),
            ),
            Vec3::new(ARENA_HALF_X + WALL_THICKNESS, WALL_HEIGHT, -ARENA_HALF_Z),
            BlockKind::Wall,
        ),
        Block::new(
            Vec3::new(-(ARENA_HALF_X + WALL_THICKNESS), 0.0, ARENA_HALF_Z),
            Vec3::new(
                ARENA_HALF_X + WALL_THICKNESS,
                WALL_HEIGHT,
                ARENA_HALF_Z + WALL_THICKNESS,
            ),
            BlockKind::Wall,
        ),
        Block::new(
            Vec3::new(-(ARENA_HALF_X + WALL_THICKNESS), 0.0, -ARENA_HALF_Z),
            Vec3::new(-ARENA_HALF_X, WALL_HEIGHT, ARENA_HALF_Z),
            BlockKind::Wall,
        ),
        Block::new(
            Vec3::new(ARENA_HALF_X, 0.0, -ARENA_HALF_Z),
            Vec3::new(ARENA_HALF_X + WALL_THICKNESS, WALL_HEIGHT, ARENA_HALF_Z),
            BlockKind::Wall,
        ),
        // Two raised platforms on the west and east ends (top surface at y = 2).
        Block::new(
            Vec3::new(-14.0, 0.0, -4.0),
            Vec3::new(-10.0, 2.0, 4.0),
            BlockKind::Platform,
        ),
        Block::new(
            Vec3::new(10.0, 0.0, -4.0),
            Vec3::new(14.0, 2.0, 4.0),
            BlockKind::Platform,
        ),
        // Central sightline breaker.
        Block::new(
            Vec3::new(-1.5, 0.0, -2.5),
            Vec3::new(1.5, 2.2, 2.5),
            BlockKind::Cover,
        ),
        // Four quadrant cover blocks.
        Block::new(
            Vec3::new(-7.0, 0.0, -8.5),
            Vec3::new(-4.0, 1.8, -6.5),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(4.0, 0.0, -8.5),
            Vec3::new(7.0, 1.8, -6.5),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(-7.0, 0.0, 6.5),
            Vec3::new(-4.0, 1.8, 8.5),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(4.0, 0.0, 6.5),
            Vec3::new(7.0, 1.8, 8.5),
            BlockKind::Cover,
        ),
    ],
    ramps: &[
        // West platform ramp (climbs toward -X, flush with x = -10).
        Ramp::new(
            Vec3::new(-10.0, 0.0, -2.0),
            Vec3::new(-5.5, 2.0, 2.0),
            RampDirection::NegX,
        ),
        // East platform ramp (climbs toward +X, flush with x = +10).
        Ramp::new(
            Vec3::new(5.5, 0.0, -2.0),
            Vec3::new(10.0, 2.0, 2.0),
            RampDirection::PosX,
        ),
    ],
    spawns: &[
        Vec3::new(-13.0, 0.0, -9.0),
        Vec3::new(13.0, 0.0, 9.0),
        Vec3::new(13.0, 0.0, -9.0),
        Vec3::new(-13.0, 0.0, 9.0),
        Vec3::new(0.0, 0.0, -9.5),
        Vec3::new(0.0, 0.0, 9.5),
        Vec3::new(-12.0, 2.0, 0.0),
        Vec3::new(12.0, 2.0, 0.0),
    ],
};

/// Avian3d collision layers separating static arena geometry from player capsules.
#[derive(PhysicsLayer, Clone, Copy, Debug, Default)]
pub enum ShooterLayer {
    /// Floors, walls, cover blocks, platforms and ramps.
    #[default]
    Arena,
    /// Player capsules.
    Player,
}

/// Marker for static arena collider entities spawned for the current 3D Shooter round.
#[derive(Component)]
pub struct ArenaCollider;

/// Spawns static Avian3d arena colliders while in [`PHASE`] and unpauses 3D physics for the round.
pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), (unpause_physics, spawn_arena_colliders));
        app.add_systems(OnExit(PHASE), pause_physics);
    }
}

fn spawn_arena_colliders(mut commands: Commands) {
    spawn_layout_colliders(&mut commands, &COURTYARD);
}

/// Spawn static Avian3d colliders for every block and ramp in `layout`, despawned when leaving
/// [`PHASE`].
pub fn spawn_layout_colliders(commands: &mut Commands, layout: &ArenaLayout) {
    let arena_layers = CollisionLayers::new(ShooterLayer::Arena, LayerMask::ALL);
    for &block in layout.blocks {
        let size = block.size();
        commands.spawn((
            ArenaCollider,
            RigidBody::Static,
            Collider::cuboid(size.x, size.y, size.z),
            arena_layers,
            Position(block.center()),
            Rotation::IDENTITY,
            DespawnOnExit(PHASE),
        ));
    }
    for &ramp in layout.ramps {
        commands.spawn((
            ArenaCollider,
            RigidBody::Static,
            ramp.collider(),
            arena_layers,
            Position(ramp.center()),
            Rotation::IDENTITY,
            DespawnOnExit(PHASE),
        ));
    }
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::*;
    use bevy::prelude::*;

    use super::{ArenaCollider, COURTYARD, spawn_layout_colliders};
    use crate::minigames::shooter3d::config::{
        ARENA_HALF_X, ARENA_HALF_Z, PLAYER_HEIGHT, PLAYER_RADIUS,
    };
    use crate::network::NetworkPlugin;
    use crate::physics::PhysicsPlugin;

    #[test]
    fn every_spawn_is_inside_the_arena_and_distinct() {
        for (i, &spawn) in COURTYARD.spawns.iter().enumerate() {
            assert!(
                spawn.x.abs() + PLAYER_RADIUS < ARENA_HALF_X,
                "spawn {i} too close to X wall: {spawn}"
            );
            assert!(
                spawn.z.abs() + PLAYER_RADIUS < ARENA_HALF_Z,
                "spawn {i} too close to Z wall: {spawn}"
            );
            assert!(spawn.y >= 0.0, "spawn {i} below floor: {spawn}");
            for (j, &other) in COURTYARD.spawns.iter().enumerate().skip(i + 1) {
                assert!(
                    spawn.distance(other) > PLAYER_RADIUS * 4.0,
                    "spawns {i} and {j} are too close: {spawn} vs {other}"
                );
            }
        }
    }

    #[test]
    fn spawns_do_not_overlap_any_arena_collider_and_stand_on_solid_ground() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();

        // Unpause physics so Avian updates its spatial query acceleration tree.
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        spawn_layout_colliders(&mut app.world_mut().commands(), &COURTYARD);
        app.update();
        // Run one fixed physics tick so the spatial query BVH indexes every static collider.
        app.world_mut().run_schedule(FixedPostUpdate);

        let collider_count = app
            .world_mut()
            .query_filtered::<(), With<ArenaCollider>>()
            .iter(app.world())
            .count();
        assert_eq!(
            collider_count,
            COURTYARD.blocks.len() + COURTYARD.ramps.len()
        );

        let player_capsule = Collider::capsule(PLAYER_RADIUS, PLAYER_HEIGHT - 2.0 * PLAYER_RADIUS);
        let mut system_state = bevy::ecs::system::SystemState::<SpatialQuery>::new(app.world_mut());
        let query = system_state.get(app.world()).unwrap();

        for (i, &spawn) in COURTYARD.spawns.iter().enumerate() {
            // Stand just slightly above the surface (2 cm) so touching the floor isn't counted as
            // penetrating it.
            let center = spawn + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.02);
            let hits = query.shape_intersections(
                &player_capsule,
                center,
                Quat::IDENTITY,
                &SpatialQueryFilter::default(),
            );
            assert!(
                hits.is_empty(),
                "spawn {i} at {spawn} overlaps arena colliders: {hits:?}"
            );

            // Ray straight down from knee height should hit the floor or platform right at spawn.y.
            let ray_origin = spawn + Vec3::Y * 0.5;
            let ground = query.cast_ray(
                ray_origin,
                Dir3::NEG_Y,
                1.0,
                true,
                &SpatialQueryFilter::default(),
            );
            let hit = ground.unwrap_or_else(|| panic!("spawn {i} at {spawn} has no ground"));
            assert!(
                (hit.distance - 0.5).abs() < 0.02,
                "spawn {i} at {spawn} ground distance was {}",
                hit.distance
            );
        }
    }
}
