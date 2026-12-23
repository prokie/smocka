//! Medieval Melee arena layouts and their static Avian3d colliders.
//!
//! Both [`CASTLE_YARD`] and [`COLOSSEUM`] are plain data shared by the headless simulation and the
//! 3D arena builder, so visuals and collisions always match.

use avian3d::prelude::*;
use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::prelude::*;
use lightyear::prelude::AppComponentExt;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT, WALL_THICKNESS};
use super::loadout::{ShieldKind, WeaponKind};
use crate::physics::{pause_physics, unpause_physics};

/// Item offered on an arena weapon rack.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PickupOffer {
    Weapon(WeaponKind),
    Shield(ShieldKind),
}

impl PickupOffer {
    /// Short display name for HUD pickup prompts.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Weapon(w) => w.name(),
            Self::Shield(s) => s.name(),
        }
    }
}

/// Which arena layout a Medieval Melee round is played on.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArenaId {
    /// Stone courtyard with a raised central dais, opposing ramps and corner pillars.
    #[default]
    CastleYard,
    /// Sand pit ringed by columns and raised side galleries.
    Colosseum,
}

impl ArenaId {
    /// Every arena layout, in setup-screen setting order.
    pub const ALL: [ArenaId; 2] = [ArenaId::CastleYard, ArenaId::Colosseum];

    /// Display labels for the host's Arena setting.
    pub const NAMES: [&'static str; 2] = ["Castle Yard", "Colosseum"];

    /// Arena for an [`ARENA_SETTING`](super::ARENA_SETTING) index.
    pub fn from_setting(value: u32) -> Self {
        Self::ALL.get(value as usize).copied().unwrap_or_default()
    }

    /// Short display name for menus and logs.
    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// Static geometry, spawn points and weapon rack spots for this arena.
    pub const fn layout(self) -> &'static ArenaLayout {
        match self {
            ArenaId::CastleYard => &CASTLE_YARD,
            ArenaId::Colosseum => &COLOSSEUM,
        }
    }
}

/// What kind of surface a [`Block`] represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Floor,
    Wall,
    Cover,
    Platform,
}

/// An axis-aligned solid box in metres.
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

    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn size(self) -> Vec3 {
        self.max - self.min
    }
}

/// Which horizontal axis a [`Ramp`] ascends along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampDirection {
    PosX,
    NegX,
    PosZ,
    NegZ,
}

/// A walkable wedge sloping from `min.y` to `max.y` along `rise`.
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

    /// Build a convex wedge collider matching this ramp's exact bounds.
    pub fn collider(self) -> Collider {
        let Vec3 {
            x: x0,
            y: y0,
            z: z0,
        } = self.min;
        let Vec3 {
            x: x1,
            y: y1,
            z: z1,
        } = self.max;
        let points = match self.rise {
            RampDirection::PosX => vec![
                Vec3::new(x0, y0, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
                Vec3::new(x0, y0, z1),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
            ],
            RampDirection::NegX => vec![
                Vec3::new(x0, y0, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y1, z0),
                Vec3::new(x0, y1, z1),
            ],
            RampDirection::PosZ => vec![
                Vec3::new(x0, y0, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y1, z1),
                Vec3::new(x1, y1, z1),
            ],
            RampDirection::NegZ => vec![
                Vec3::new(x0, y0, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
            ],
        };
        Collider::convex_hull(&points).expect("ramp convex hull is valid")
    }
}

/// Outer perimeter floor and walls shared by both arenas.
const SHELL: [Block; 5] = [
    Block::new(
        Vec3::new(-ARENA_HALF_X, -1.0, -ARENA_HALF_Z),
        Vec3::new(ARENA_HALF_X, 0.0, ARENA_HALF_Z),
        BlockKind::Floor,
    ),
    Block::new(
        Vec3::new(-ARENA_HALF_X, 0.0, -ARENA_HALF_Z - WALL_THICKNESS),
        Vec3::new(ARENA_HALF_X, WALL_HEIGHT, -ARENA_HALF_Z),
        BlockKind::Wall,
    ),
    Block::new(
        Vec3::new(-ARENA_HALF_X, 0.0, ARENA_HALF_Z),
        Vec3::new(ARENA_HALF_X, WALL_HEIGHT, ARENA_HALF_Z + WALL_THICKNESS),
        BlockKind::Wall,
    ),
    Block::new(
        Vec3::new(-ARENA_HALF_X - WALL_THICKNESS, 0.0, -ARENA_HALF_Z),
        Vec3::new(-ARENA_HALF_X, WALL_HEIGHT, ARENA_HALF_Z),
        BlockKind::Wall,
    ),
    Block::new(
        Vec3::new(ARENA_HALF_X, 0.0, -ARENA_HALF_Z),
        Vec3::new(ARENA_HALF_X + WALL_THICKNESS, WALL_HEIGHT, ARENA_HALF_Z),
        BlockKind::Wall,
    ),
];

/// Complete layout for one Medieval Melee arena.
pub struct ArenaLayout {
    pub name: &'static str,
    pub thumbnail: &'static str,
    pub sand_floor: bool,
    inner: &'static [Block],
    pub ramps: &'static [Ramp],
    /// Eight spawn points (feet positions): first 4 are on the `-Z` half, last 4 on `+Z`.
    pub spawns: &'static [Vec3; 8],
    /// Five weapon/shield rack positions (feet height) and the item each spawns.
    pub pickup_spots: &'static [(Vec3, PickupOffer)],
}

impl ArenaLayout {
    /// Iterator over the outer shell and inner arena blocks.
    pub fn blocks(&self) -> impl Iterator<Item = Block> + '_ {
        SHELL.iter().chain(self.inner).copied()
    }
}

/// First arena: stone courtyard with a raised central dais and four corner pillars.
pub const CASTLE_YARD: ArenaLayout = ArenaLayout {
    name: "Castle Yard",
    thumbnail: "minigames/melee/castle_yard_thumbnail.png",
    sand_floor: false,
    inner: &[
        // Raised central dais (1.4 m high) with ramps on -X and +X.
        Block::new(
            Vec3::new(-3.5, 0.0, -3.5),
            Vec3::new(3.5, 1.4, 3.5),
            BlockKind::Platform,
        ),
        // Four stone courtyard pillars (symmetric 180°).
        Block::new(
            Vec3::new(-9.5, 0.0, -9.5),
            Vec3::new(-7.5, 4.2, -7.5),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(7.5, 0.0, 7.5),
            Vec3::new(9.5, 4.2, 9.5),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(7.5, 0.0, -9.5),
            Vec3::new(9.5, 4.2, -7.5),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(-9.5, 0.0, 7.5),
            Vec3::new(-7.5, 4.2, 9.5),
            BlockKind::Cover,
        ),
    ],
    ramps: &[
        Ramp::new(
            Vec3::new(-6.5, 0.0, -1.8),
            Vec3::new(-3.5, 1.4, 1.8),
            RampDirection::PosX,
        ),
        Ramp::new(
            Vec3::new(3.5, 0.0, -1.8),
            Vec3::new(6.5, 1.4, 1.8),
            RampDirection::NegX,
        ),
    ],
    // First 4 on -Z side (Blue), last 4 on +Z side (Red).
    spawns: &[
        Vec3::new(-4.5, 0.0, -12.0),
        Vec3::new(4.5, 0.0, -12.0),
        Vec3::new(-12.5, 0.0, -5.0),
        Vec3::new(12.5, 0.0, -5.0),
        Vec3::new(4.5, 0.0, 12.0),
        Vec3::new(-4.5, 0.0, 12.0),
        Vec3::new(12.5, 0.0, 5.0),
        Vec3::new(-12.5, 0.0, 5.0),
    ],
    pickup_spots: &[
        (
            Vec3::new(0.0, 1.4, 0.0),
            PickupOffer::Weapon(WeaponKind::Greatsword),
        ),
        (
            Vec3::new(-12.0, 0.0, 0.0),
            PickupOffer::Weapon(WeaponKind::BattleAxe),
        ),
        (
            Vec3::new(12.0, 0.0, 0.0),
            PickupOffer::Weapon(WeaponKind::Spear),
        ),
        (
            Vec3::new(0.0, 0.0, -10.0),
            PickupOffer::Shield(ShieldKind::Tower),
        ),
        (
            Vec3::new(0.0, 0.0, 10.0),
            PickupOffer::Shield(ShieldKind::Heater),
        ),
    ],
};

/// Second arena: open sand pit flanked by raised stone galleries and four columns.
pub const COLOSSEUM: ArenaLayout = ArenaLayout {
    name: "Colosseum",
    thumbnail: "minigames/melee/colosseum_thumbnail.png",
    sand_floor: true,
    inner: &[
        // Side stone galleries (1.2 m high) along -X and +X.
        Block::new(
            Vec3::new(-16.0, 0.0, -5.0),
            Vec3::new(-12.0, 1.2, 5.0),
            BlockKind::Platform,
        ),
        Block::new(
            Vec3::new(12.0, 0.0, -5.0),
            Vec3::new(16.0, 1.2, 5.0),
            BlockKind::Platform,
        ),
        // Four pit columns.
        Block::new(
            Vec3::new(-7.0, 0.0, -7.0),
            Vec3::new(-5.4, 4.4, -5.4),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(5.4, 0.0, 5.4),
            Vec3::new(7.0, 4.4, 7.0),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(5.4, 0.0, -7.0),
            Vec3::new(7.0, 4.4, -5.4),
            BlockKind::Cover,
        ),
        Block::new(
            Vec3::new(-7.0, 0.0, 5.4),
            Vec3::new(-5.4, 4.4, 7.0),
            BlockKind::Cover,
        ),
    ],
    ramps: &[
        Ramp::new(
            Vec3::new(-15.5, 0.0, -8.0),
            Vec3::new(-12.5, 1.2, -5.0),
            RampDirection::PosZ,
        ),
        Ramp::new(
            Vec3::new(12.5, 0.0, 5.0),
            Vec3::new(15.5, 1.2, 8.0),
            RampDirection::NegZ,
        ),
    ],
    spawns: &[
        Vec3::new(-3.5, 0.0, -12.5),
        Vec3::new(3.5, 0.0, -12.5),
        Vec3::new(-10.0, 0.0, -10.5),
        Vec3::new(10.0, 0.0, -10.5),
        Vec3::new(3.5, 0.0, 12.5),
        Vec3::new(-3.5, 0.0, 12.5),
        Vec3::new(10.0, 0.0, 10.5),
        Vec3::new(-10.0, 0.0, 10.5),
    ],
    pickup_spots: &[
        (
            Vec3::new(0.0, 0.0, 0.0),
            PickupOffer::Weapon(WeaponKind::Halberd),
        ),
        (
            Vec3::new(-14.0, 1.2, 0.0),
            PickupOffer::Weapon(WeaponKind::Greatsword),
        ),
        (
            Vec3::new(14.0, 1.2, 0.0),
            PickupOffer::Weapon(WeaponKind::Mace),
        ),
        (
            Vec3::new(0.0, 0.0, -9.5),
            PickupOffer::Shield(ShieldKind::Tower),
        ),
        (
            Vec3::new(0.0, 0.0, 9.5),
            PickupOffer::Shield(ShieldKind::Buckler),
        ),
    ],
};

/// Collision layers for Medieval Melee physics.
#[derive(PhysicsLayer, Default)]
pub enum MeleeLayer {
    #[default]
    Arena,
    Fighter,
}

/// Marker on spawned static arena collider entities so they despawn cleanly on exit.
#[derive(Component)]
pub struct ArenaCollider;

/// Replicates [`ArenaId`], manages physics pause state and spawns static arena colliders.
pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.component::<ArenaId>().replicate();
        app.add_systems(OnEnter(PHASE), unpause_physics);
        app.add_systems(OnExit(PHASE), pause_physics);
        // Spawn colliders before FixedUpdate runs on both host and joiners.
        app.add_systems(
            RunFixedMainLoop,
            spawn_arena_colliders
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_arena_colliders(
    arena: Option<Single<&ArenaId, Added<ArenaId>>>,
    existing: Query<Entity, With<ArenaCollider>>,
    mut commands: Commands,
) {
    let Some(arena) = arena else {
        return;
    };
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let layout = arena.layout();
    debug!("Spawning Medieval Melee colliders for {}", layout.name);
    let layers = CollisionLayers::new(MeleeLayer::Arena, LayerMask::ALL);
    for block in layout.blocks() {
        let size = block.size();
        commands.spawn((
            ArenaCollider,
            DespawnOnExit(PHASE),
            RigidBody::Static,
            Collider::cuboid(size.x, size.y, size.z),
            layers,
            Position(block.center()),
            Transform::from_translation(block.center()),
        ));
    }
    for &ramp in layout.ramps {
        commands.spawn((
            ArenaCollider,
            DespawnOnExit(PHASE),
            RigidBody::Static,
            ramp.collider(),
            layers,
            Position(Vec3::ZERO),
            Transform::IDENTITY,
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{ArenaId, BlockKind, Ramp, RampDirection};
    use crate::minigames::melee::config::{GRAVITY, JUMP_SPEED, MAX_SLOPE_ANGLE, PLAYER_RADIUS};

    fn turned(v: Vec3) -> Vec3 {
        Vec3::new(-v.x, v.y, -v.z)
    }

    fn turned_box(min: Vec3, max: Vec3) -> (Vec3, Vec3) {
        (
            Vec3::new(-max.x, min.y, -max.z),
            Vec3::new(-min.x, max.y, -min.z),
        )
    }

    #[test]
    fn every_arena_is_symmetric_turned_half_way_round() {
        let same = |a: Vec3, b: Vec3| a.abs_diff_eq(b, 1e-4);
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            for block in layout.blocks() {
                let (min, max) = turned_box(block.min, block.max);
                assert!(
                    layout.blocks().any(|other| same(other.min, min)
                        && same(other.max, max)
                        && other.kind == block.kind),
                    "{arena:?}: missing opposite for {block:?}"
                );
            }
            for &ramp in layout.ramps {
                let (min, max) = turned_box(ramp.min, ramp.max);
                let rise = match ramp.rise {
                    RampDirection::PosX => RampDirection::NegX,
                    RampDirection::NegX => RampDirection::PosX,
                    RampDirection::PosZ => RampDirection::NegZ,
                    RampDirection::NegZ => RampDirection::PosZ,
                };
                assert!(
                    layout.ramps.iter().any(|other| same(other.min, min)
                        && same(other.max, max)
                        && other.rise == rise),
                    "{arena:?}: missing opposite for {ramp:?}"
                );
            }
            for &spawn in layout.spawns {
                assert!(
                    layout.spawns.iter().any(|&s| same(s, turned(spawn))),
                    "{arena:?}: missing opposite spawn for {spawn}"
                );
            }
        }
    }

    #[test]
    fn every_ramp_is_walkable_and_connects_solid_surfaces() {
        for arena in ArenaId::ALL {
            for &Ramp { min, max, rise } in arena.layout().ramps {
                let center = (min + max) * 0.5;
                let (run, low, high) = match rise {
                    RampDirection::PosX => (max.x - min.x, min.with_z(center.z), Vec3::X),
                    RampDirection::NegX => (max.x - min.x, max.with_z(center.z), Vec3::NEG_X),
                    RampDirection::PosZ => (max.z - min.z, min.with_x(center.x), Vec3::Z),
                    RampDirection::NegZ => (max.z - min.z, max.with_x(center.x), Vec3::NEG_Z),
                };
                let slope = ((max.y - min.y) / run).atan();
                assert!(slope < MAX_SLOPE_ANGLE, "{arena:?}: steep ramp at {center}");
                for end in [
                    low.with_y(min.y) - high * 0.1,
                    low.with_y(max.y) + high * (run + 0.1),
                ] {
                    assert!(
                        arena.layout().blocks().any(|block| {
                            (block.max.y - end.y).abs() < 1e-4
                                && (block.min.x..=block.max.x).contains(&end.x)
                                && (block.min.z..=block.max.z).contains(&end.z)
                        }),
                        "{arena:?}: ramp at {center} disconnected at {end}"
                    );
                }
            }
        }
    }

    #[test]
    fn nobody_can_jump_over_the_outer_walls() {
        let jump = JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY);
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            let mut highest = layout.ramps.iter().map(|r| r.max.y).fold(0.0, f32::max);
            while let Some(higher) = layout
                .blocks()
                .filter(|b| b.kind != BlockKind::Wall)
                .map(|b| b.max.y)
                .find(|&top| top > highest && top <= highest + jump)
            {
                highest = higher;
            }
            let wall_top = layout
                .blocks()
                .filter(|b| b.kind == BlockKind::Wall)
                .map(|b| b.max.y)
                .fold(f32::INFINITY, f32::min);
            assert!(
                highest + jump + PLAYER_RADIUS < wall_top,
                "{arena:?}: reachable {:.2}m vs wall {wall_top:.2}m",
                highest + jump + PLAYER_RADIUS
            );
        }
    }

    #[test]
    fn spawns_and_pickup_spots_rest_on_solid_surfaces() {
        for arena in ArenaId::ALL {
            let layout = arena.layout();
            for &spawn in layout.spawns {
                assert!(
                    layout.blocks().any(|b| {
                        (b.max.y - spawn.y).abs() < 1e-4
                            && (b.min.x..=b.max.x).contains(&spawn.x)
                            && (b.min.z..=b.max.z).contains(&spawn.z)
                    }),
                    "{arena:?}: spawn {spawn} not on a surface"
                );
            }
            for &(spot, _) in layout.pickup_spots {
                assert!(
                    layout.blocks().any(|b| {
                        (b.max.y - spot.y).abs() < 1e-4
                            && (b.min.x..=b.max.x).contains(&spot.x)
                            && (b.min.z..=b.max.z).contains(&spot.z)
                    }),
                    "{arena:?}: pickup {spot} not on a surface"
                );
            }
        }
    }
}
