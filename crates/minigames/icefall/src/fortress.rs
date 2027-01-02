//! Icefall Keep itself: a walled fortress in front of a frozen waterfall. Plain data shared by the
//! headless simulation, the bots and the 3D builder, so what's seen and what's hit always match.
//!
//! The frozen lake the horde crosses is towards `-Z`. Behind the wall come the courtyard, and then
//! the terrace with the Heartfire, which the keep falls without.

use avian3d::prelude::*;
use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::prelude::*;

use super::PHASE;
pub use smocka_shared::minigames::kinematic_3d::{Block, BlockKind, Ramp, RampDirection};
use smocka_shared::physics::{pause_physics, unpause_physics};

/// Half the size of the playing field along X and Z, in metres.
pub const HALF_X: f32 = 22.0;
pub const HALF_Z: f32 = 32.0;
/// How high the wall's walkway and the terrace are.
pub const WALL_TOP: f32 = 5.0;
pub const TERRACE_TOP: f32 = 3.0;
/// How high the top of the parapet is.
pub const PARAPET_TOP: f32 = WALL_TOP + 0.8;
/// The wall's outer and inner face.
pub const WALL_FRONT: f32 = -2.0;
pub const WALL_BACK: f32 = 2.0;
/// The parapet's inner face.
pub const PARAPET_BACK: f32 = WALL_FRONT + 0.4;
/// Half as wide as the gateway, and how high it is.
pub const GATE_HALF_WIDTH: f32 = 3.0;
pub const GATE_HEIGHT: f32 = 4.0;
/// Where the Heartfire burns (its foot), and how wide its bowl is.
pub const HEARTFIRE: Vec3 = Vec3::new(0.0, TERRACE_TOP, 26.0);
pub const HEARTFIRE_RADIUS: f32 = 1.3;
/// Where the Great Bell hangs (the ground under it), and how close one has to be to ring it.
pub const BELL: Vec3 = Vec3::new(12.0, TERRACE_TOP, 26.0);
pub const BELL_RANGE: f32 = 3.0;
/// How far out on the lake the horde appears.
pub const HORDE_Z: f32 = -30.0;

const CLIFF_HEIGHT: f32 = 14.0;

const fn block(min: [f32; 3], max: [f32; 3], kind: BlockKind) -> Block {
    Block::new(Vec3::from_array(min), Vec3::from_array(max), kind)
}

/// Everything solid but the gate.
pub const BLOCKS: [Block; 11] = [
    block(
        [-HALF_X, -1.0, -HALF_Z],
        [HALF_X, 0.0, HALF_Z],
        BlockKind::Floor,
    ),
    // The cliffs on either side, the open lake's far edge, and the waterfall.
    block(
        [-HALF_X - 1.0, 0.0, -HALF_Z],
        [-HALF_X, CLIFF_HEIGHT, HALF_Z],
        BlockKind::Wall,
    ),
    block(
        [HALF_X, 0.0, -HALF_Z],
        [HALF_X + 1.0, CLIFF_HEIGHT, HALF_Z],
        BlockKind::Wall,
    ),
    block(
        [-HALF_X, 0.0, -HALF_Z - 1.0],
        [HALF_X, CLIFF_HEIGHT, -HALF_Z],
        BlockKind::Wall,
    ),
    block(
        [-HALF_X, 0.0, HALF_Z],
        [HALF_X, CLIFF_HEIGHT, HALF_Z + 1.0],
        BlockKind::Wall,
    ),
    // The wall on both sides of the gateway, and the walkway over it.
    block(
        [-HALF_X, 0.0, WALL_FRONT],
        [-GATE_HALF_WIDTH, WALL_TOP, WALL_BACK],
        BlockKind::Platform,
    ),
    block(
        [GATE_HALF_WIDTH, 0.0, WALL_FRONT],
        [HALF_X, WALL_TOP, WALL_BACK],
        BlockKind::Platform,
    ),
    block(
        [-GATE_HALF_WIDTH, GATE_HEIGHT, WALL_FRONT],
        [GATE_HALF_WIDTH, WALL_TOP, WALL_BACK],
        BlockKind::Platform,
    ),
    // Its parapet, low enough to shoot over.
    block(
        [-HALF_X, WALL_TOP, WALL_FRONT],
        [HALF_X, PARAPET_TOP, PARAPET_BACK],
        BlockKind::Cover,
    ),
    // The terrace, and the Heartfire's bowl on it.
    block(
        [-HALF_X, 0.0, 20.0],
        [HALF_X, TERRACE_TOP, HALF_Z],
        BlockKind::Platform,
    ),
    block(
        [-1.0, TERRACE_TOP, 25.0],
        [1.0, TERRACE_TOP + 1.3, 27.0],
        BlockKind::Cover,
    ),
];

/// Two ways up the wall, and the stairs to the terrace.
pub const RAMPS: [Ramp; 3] = [
    Ramp::new(
        Vec3::new(-15.0, 0.0, WALL_BACK),
        Vec3::new(-11.0, WALL_TOP, 10.0),
        RampDirection::NegZ,
    ),
    Ramp::new(
        Vec3::new(11.0, 0.0, WALL_BACK),
        Vec3::new(15.0, WALL_TOP, 10.0),
        RampDirection::NegZ,
    ),
    Ramp::new(
        Vec3::new(-3.5, 0.0, 14.0),
        Vec3::new(3.5, TERRACE_TOP, 20.0),
        RampDirection::PosZ,
    ),
];

/// Where ladders hang down the outside of the wall (the middle of their foot), for heroes who
/// jumped off it or were thrown. Between two merlons each. They aren't ramps, as the horde would
/// come up those too.
pub const LADDERS: [Vec3; 2] = [
    Vec3::new(-11.0, 0.0, WALL_FRONT),
    Vec3::new(11.0, 0.0, WALL_FRONT),
];
/// How far to the side of a ladder's middle, and from the wall, someone still gets hold of it.
const LADDER_HALF_WIDTH: f32 = 0.7;
const LADDER_REACH: f32 = 0.75;

/// The ladder that someone whose feet are at `feet` is right in front of, or over the top of.
pub fn ladder_at(feet: Vec3) -> Option<Vec3> {
    LADDERS.into_iter().find(|ladder| {
        (feet.x - ladder.x).abs() < LADDER_HALF_WIDTH
            && (WALL_FRONT - LADDER_REACH..WALL_FRONT).contains(&feet.z)
    })
}

/// The ladder that someone whose feet are at `feet` can hold on to.
pub fn ladder_in_reach(feet: Vec3) -> Option<Vec3> {
    ladder_at(feet).filter(|_| feet.y < PARAPET_TOP)
}

/// The gate while it stands.
pub const GATE: Block = block(
    [-GATE_HALF_WIDTH, 0.0, -0.5],
    [GATE_HALF_WIDTH, GATE_HEIGHT, 0.5],
    BlockKind::Cover,
);

/// Where heroes start, and come back after being knocked out: in the courtyard, feet position.
pub const SPAWNS: [Vec3; 8] = [
    Vec3::new(-2.0, 0.0, 9.0),
    Vec3::new(2.0, 0.0, 9.0),
    Vec3::new(-5.0, 0.0, 9.0),
    Vec3::new(5.0, 0.0, 9.0),
    Vec3::new(-2.0, 0.0, 12.0),
    Vec3::new(2.0, 0.0, 12.0),
    Vec3::new(-5.0, 0.0, 12.0),
    Vec3::new(5.0, 0.0, 12.0),
];

/// How high the ground is at `at` for someone whose feet are at height `feet`: the highest thing
/// they could step onto.
pub fn ground(at: Vec2, feet: f32) -> f32 {
    const STEP: f32 = 0.6;
    let inside =
        |min: Vec3, max: Vec3| (min.x..=max.x).contains(&at.x) && (min.z..=max.z).contains(&at.y);
    let blocks = BLOCKS
        .iter()
        .filter(|block| matches!(block.kind, BlockKind::Floor | BlockKind::Platform))
        .filter(|block| inside(block.min, block.max))
        .map(|block| block.max.y);
    let ramps = RAMPS
        .iter()
        .filter(|ramp| inside(ramp.min, ramp.max))
        .map(|ramp| {
            let along = (at.y - ramp.min.z) / (ramp.max.z - ramp.min.z);
            let share = match ramp.rise {
                RampDirection::NegZ => 1.0 - along,
                _ => along,
            };
            ramp.min.y + (ramp.max.y - ramp.min.y) * share
        });
    blocks
        .chain(ramps)
        .filter(|top| *top <= feet + STEP)
        .fold(0.0, f32::max)
}

/// Whether something solid is at `at`. The gate only counts while it stands (`gate`).
pub fn is_solid(at: Vec3, gate: bool) -> bool {
    let within = |block: &Block| at.cmpgt(block.min).all() && at.cmplt(block.max).all();
    if BLOCKS.iter().any(within) || (gate && within(&GATE)) {
        return true;
    }
    RAMPS.iter().any(|ramp| {
        at.cmpgt(ramp.min).all() && at.cmplt(ramp.max).all() && at.y < ground(at.xz(), ramp.max.y)
    })
}

/// Whether nothing solid is in the way straight from `from` to `to`.
pub fn is_clear(from: Vec3, to: Vec3, gate: bool) -> bool {
    let steps = (from.distance(to) / 0.35).ceil().max(1.0) as u32;
    (1..steps).all(|i| !is_solid(from.lerp(to, i as f32 / steps as f32), gate))
}

/// Whether one can walk straight from `from` to `to` (positions of one's feet) without a jump or a
/// drop.
pub fn is_walkable(from: Vec3, to: Vec3, gate: bool) -> bool {
    let steps = (from.xz().distance(to.xz()) / 0.4).ceil().max(1.0) as u32;
    let mut feet = from.y;
    for i in 1..=steps {
        let at = from.xz().lerp(to.xz(), i as f32 / steps as f32);
        let next = ground(at, feet);
        if (next - feet).abs() > 0.6 || is_solid(Vec3::new(at.x, next + 0.7, at.y), gate) {
            return false;
        }
        feet = next;
    }
    (feet - to.y).abs() < 0.8
}

/// Collision layers of Icefall Keep.
#[derive(PhysicsLayer, Default)]
pub enum KeepLayer {
    #[default]
    Keep,
    Hero,
}

/// On every static collider of the keep.
#[derive(Component)]
pub struct KeepCollider;

/// On the gate's collider, which is gone while the gate is down.
#[derive(Component)]
pub struct GateCollider;

pub struct FortressPlugin;

impl Plugin for FortressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), unpause_physics);
        app.add_systems(OnExit(PHASE), pause_physics);
        app.add_systems(
            RunFixedMainLoop,
            spawn_colliders
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop)
                .run_if(in_state(PHASE)),
        );
    }
}

fn solid(collider: Collider, center: Vec3) -> impl Bundle {
    (
        KeepCollider,
        DespawnOnExit(PHASE),
        RigidBody::Static,
        collider,
        CollisionLayers::new(KeepLayer::Keep, LayerMask::ALL),
        Position(center),
        Transform::from_translation(center),
    )
}

fn spawn_colliders(existing: Query<(), With<KeepCollider>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    debug!("Spawning Icefall Keep's colliders");
    for block in BLOCKS {
        let size = block.size();
        commands.spawn(solid(
            Collider::cuboid(size.x, size.y, size.z),
            block.center(),
        ));
    }
    for ramp in RAMPS {
        commands.spawn(solid(ramp.collider(), ramp.center()));
    }
}

/// What [`GateCollider`] is spawned with.
pub fn gate_collider() -> impl Bundle {
    let size = GATE.size();
    (
        GateCollider,
        solid(Collider::cuboid(size.x, size.y, size.z), GATE.center()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heroes_start_on_open_ground() {
        for spawn in SPAWNS {
            assert!(
                (ground(spawn.xz(), spawn.y) - spawn.y).abs() < 1e-4,
                "{spawn}"
            );
            for block in BLOCKS.iter().filter(|block| block.kind != BlockKind::Floor) {
                let inside = spawn.x > block.min.x - 0.5
                    && spawn.x < block.max.x + 0.5
                    && spawn.z > block.min.z - 0.5
                    && spawn.z < block.max.z + 0.5;
                assert!(!inside, "{spawn} is in {block:?}");
            }
        }
    }

    #[test]
    fn the_gate_is_only_in_the_way_while_it_stands() {
        let (lake, yard) = (Vec3::new(0.0, 0.0, -6.0), Vec3::new(0.0, 0.0, 6.0));
        assert!(!is_walkable(lake, yard, true));
        assert!(is_walkable(lake, yard, false));
        // The wall always is, and so is the drop from it.
        let beside = Vec3::new(8.0, 0.0, 0.0);
        assert!(!is_walkable(lake + beside, yard + beside, false));
        assert!(!is_walkable(
            Vec3::new(8.0, WALL_TOP, 0.0),
            yard + beside,
            false
        ));
        // Up the stairs to the terrace.
        assert!(is_walkable(yard, Vec3::new(0.0, TERRACE_TOP, 22.0), true));
        // Shots go over the parapet.
        let eye = Vec3::new(8.0, WALL_TOP + 1.6, -1.2);
        assert!(is_clear(eye, Vec3::new(8.0, 0.6, -16.0), true));
        assert!(!is_clear(
            Vec3::new(8.0, 1.0, 6.0),
            Vec3::new(8.0, 1.0, -6.0),
            true
        ));
    }

    #[test]
    fn ladders_reach_the_top_of_the_wall_for_heroes_alone() {
        for ladder in LADDERS {
            let foot = ladder - Vec3::Z * 0.5;
            let climbable = |feet: Vec3| ladder_in_reach(feet) == Some(ladder);
            assert!(climbable(foot), "{ladder}");
            assert!(climbable(foot.with_y(PARAPET_TOP - 0.1)), "{ladder}");
            assert!(!climbable(foot.with_y(PARAPET_TOP)), "{ladder}");
            assert!(!climbable(foot + Vec3::X), "{ladder}");
            assert!(!climbable(foot - Vec3::Z), "{ladder}");
            // Nor by someone on the wall, or behind it.
            assert!(!climbable(ladder.with_y(WALL_TOP) + Vec3::Z));
            // The horde goes wherever it can walk.
            let top = ladder.with_y(WALL_TOP) + Vec3::Z * 1.5;
            assert!(!is_walkable(foot, top, false), "{ladder}");
        }
    }

    #[test]
    fn the_ground_follows_the_ramps_up_to_the_wall_and_the_terrace() {
        assert!(ground(Vec2::new(0.0, 5.0), 0.0).abs() < 1e-4);
        assert!((ground(Vec2::new(0.0, 17.0), 1.4) - 1.5).abs() < 1e-3);
        assert!((ground(Vec2::new(0.0, 22.0), 3.0) - TERRACE_TOP).abs() < 1e-4);
        assert!((ground(Vec2::new(13.0, 6.0), 2.4) - 2.5).abs() < 1e-3);
        // From below, the walkway over the gateway isn't the ground.
        assert!(ground(Vec2::new(0.0, 0.0), 0.0).abs() < 1e-4);
        assert!((ground(Vec2::new(0.0, 0.0), 5.0) - WALL_TOP).abs() < 1e-4);
    }
}
