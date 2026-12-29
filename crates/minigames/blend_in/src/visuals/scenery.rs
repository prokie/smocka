//! The square: its paving, what stands on it, and the town around it. Nearly all of it is Blender
//! models, made by `tools/make_blend_in_models.py`.
//!
//! What's in people's way is where [`square`](crate::square) has it. The rest is only there to look
//! at, and stands where nobody can walk.

use std::f32::consts::{FRAC_PI_4, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::{above, facing, flat_on_ground};
use crate::PHASE;
use crate::square::{
    FOUNTAIN_RADIUS, FURNITURE, FurnitureKind, GATES, HALF_SIZE, Obstacle, Stop, TREES,
};
use smocka_shared::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh, load_glb_scene};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use smocka_shared::minigames::wind_sway::{WindSway, WindSwayTarget};

const GRASS_COLOR: Color = Color::srgb(0.46, 0.66, 0.34);
const JOINT_COLOR: Color = Color::srgb(0.52, 0.45, 0.37);
const PAVEMENT_COLOR: Color = Color::srgb(0.70, 0.66, 0.60);
const KERB_COLOR: Color = Color::srgb(0.82, 0.79, 0.72);
/// Paving stones are one of these.
const STONE_COLORS: [Color; 4] = [
    Color::srgb(0.80, 0.72, 0.60),
    Color::srgb(0.77, 0.69, 0.57),
    Color::srgb(0.83, 0.76, 0.65),
    Color::srgb(0.75, 0.68, 0.58),
];
/// And round the fountain one of these.
const RING_COLORS: [Color; 2] = [Color::srgb(0.70, 0.54, 0.44), Color::srgb(0.86, 0.80, 0.70)];

/// How large paving stones are, and the gap between them, in metres.
const STONE: Vec2 = Vec2::new(0.70, 0.65);
const JOINT: f32 = 0.022;
/// How far from the middle of the fountain the paving goes round it.
const RINGS_TO: f32 = 3.0;
const RINGS: usize = 5;
/// How wide the pavement round the square is, and how high.
const PAVEMENT: f32 = 0.95;
const PAVEMENT_HEIGHT: f32 = 0.06;
/// How far behind the edge of the square the fronts of the houses are.
const HOUSES_BACK: f32 = 0.65;

/// How fast the fountain's water goes round, in radians per second, and how much it rises and
/// falls.
const WATER_TURN: f32 = 0.35;
const WATER_SURGE: f32 = 0.045;

const HOUSE_COLORS: [Color; 6] = [
    Color::srgb(0.96, 0.88, 0.72),
    Color::srgb(0.95, 0.76, 0.66),
    Color::srgb(0.74, 0.86, 0.88),
    Color::srgb(0.96, 0.83, 0.52),
    Color::srgb(0.80, 0.88, 0.72),
    Color::srgb(0.92, 0.90, 0.86),
];

/// Something that's only there to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Dressing {
    HouseTimber,
    HouseShutters,
    HouseShop,
    TownHall,
    Hedge,
    Barrel,
    AppleCrate,
    Planter,
    FlowerPots,
    MilkChurns,
    FlourSacks,
    Bicycle,
    MenuBoard,
    Signpost,
    WaterPump,
    NewsStand,
    Bunting,
    Cat,
}

impl Dressing {
    const fn glb(self) -> &'static str {
        match self {
            Self::HouseTimber => "minigames/blend_in/house_timber.glb",
            Self::HouseShutters => "minigames/blend_in/house_shutters.glb",
            Self::HouseShop => "minigames/blend_in/house_shop.glb",
            Self::TownHall => "minigames/blend_in/town_hall.glb",
            Self::Hedge => "minigames/blend_in/hedge.glb",
            Self::Barrel => "minigames/blend_in/barrel.glb",
            Self::AppleCrate => "minigames/blend_in/apple_crate.glb",
            Self::Planter => "minigames/blend_in/planter.glb",
            Self::FlowerPots => "minigames/blend_in/flower_pots.glb",
            Self::MilkChurns => "minigames/blend_in/milk_churns.glb",
            Self::FlourSacks => "minigames/blend_in/flour_sacks.glb",
            Self::Bicycle => "minigames/blend_in/bicycle.glb",
            Self::MenuBoard => "minigames/blend_in/menu_board.glb",
            Self::Signpost => "minigames/blend_in/signpost.glb",
            Self::WaterPump => "minigames/blend_in/water_pump.glb",
            Self::NewsStand => "minigames/blend_in/news_stand.glb",
            Self::Bunting => "minigames/blend_in/bunting.glb",
            Self::Cat => "minigames/blend_in/cat.glb",
        }
    }
}

/// What stands along one side of the square: how far along it, how far behind its edge, how high
/// up, and how far it's turned from facing the square, in radians.
type Row = &'static [(Dressing, f32, f32, f32, f32)];

/// At the back, from left to right.
const BACK: Row = &[
    (Dressing::HouseShutters, -9.25, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseTimber, -6.15, HOUSES_BACK, 0.0, 0.0),
    (Dressing::TownHall, 0.0, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseShop, 6.15, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseShutters, 9.25, HOUSES_BACK, 0.0, 0.0),
    (Dressing::FlourSacks, -9.55, 0.32, 0.0, 0.2),
    (Dressing::Barrel, -10.25, 0.30, 0.0, 0.0),
    (Dressing::MilkChurns, -5.15, 0.32, 0.0, -0.1),
    (Dressing::Planter, -1.22, 0.32, 0.0, 0.0),
    (Dressing::Planter, 1.22, 0.32, 0.0, 0.7),
    (Dressing::FlowerPots, 5.15, 0.32, 0.0, 0.1),
    (Dressing::AppleCrate, 9.45, 0.32, 0.0, -0.2),
    (Dressing::Barrel, 10.2, 0.30, 0.0, 0.5),
    (Dressing::Bunting, 0.0, 0.42, 3.16, 0.0),
    (Dressing::Bunting, -7.6, 0.20, 3.70, 0.0),
    (Dressing::Bunting, 7.6, 0.20, 3.70, 0.0),
];
/// On the left, from the front to the back.
const LEFT: Row = &[
    (Dressing::HouseTimber, -7.35, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseShop, -4.2, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseShutters, -1.08, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseTimber, 5.35, HOUSES_BACK, 0.0, 0.0),
    (Dressing::FlowerPots, -6.0, 0.32, 0.0, 0.0),
    (Dressing::Bicycle, -3.35, 0.34, 0.0, 0.05),
    (Dressing::NewsStand, -0.10, 0.34, 0.0, 0.0),
    (Dressing::MenuBoard, 4.15, 0.36, 0.0, 0.3),
    (Dressing::Barrel, 5.95, 0.30, 0.0, 0.0),
    (Dressing::Bunting, -2.7, 0.30, 3.55, 0.0),
];
/// On the right, from the back to the front.
const RIGHT: Row = &[
    (Dressing::HouseShop, -5.35, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseTimber, 1.08, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseShutters, 4.2, HOUSES_BACK, 0.0, 0.0),
    (Dressing::HouseTimber, 7.35, HOUSES_BACK, 0.0, 0.0),
    (Dressing::MilkChurns, -5.9, 0.32, 0.0, 0.1),
    (Dressing::Barrel, -4.25, 0.30, 0.0, 0.0),
    (Dressing::Planter, 0.05, 0.32, 0.0, 0.0),
    (Dressing::WaterPump, 1.35, 0.42, 0.0, 0.0),
    (Dressing::Signpost, 3.15, 0.36, 0.0, 0.0),
    (Dressing::FlowerPots, 6.35, 0.30, 0.0, 0.0),
    (Dressing::Bunting, 2.7, 0.30, 3.55, 0.0),
];
/// At the front, from right to left, as it faces away from the camera.
const FRONT: Row = &[
    (Dressing::Hedge, -9.9, 0.55, 0.0, 0.0),
    (Dressing::Hedge, -6.6, 0.55, 0.0, 0.0),
    (Dressing::Hedge, -3.3, 0.55, 0.0, 0.0),
    (Dressing::Hedge, 0.0, 0.55, 0.0, 0.0),
    (Dressing::Hedge, 3.3, 0.55, 0.0, 0.0),
    (Dressing::Hedge, 6.6, 0.55, 0.0, 0.0),
    (Dressing::Hedge, 9.9, 0.55, 0.0, 0.0),
    (Dressing::Cat, -5.0, 0.55, 0.66, 3.4),
];

/// The water that spouts out of the fountain.
#[derive(Component)]
struct Spouting;

/// Puts the town there.
pub(super) struct SceneryPlugin;

impl Plugin for SceneryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(PHASE),
            (spawn_ground, spawn_obstacles, spawn_dressing),
        );
        app.add_systems(Update, spout.run_if(in_state(PHASE)).run_if(unfrozen));
    }
}

fn spawn_ground(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SurfaceGrainMaterial>>,
) {
    let mut material = |extension: SurfaceGrain| {
        materials.add(SurfaceGrainMaterial {
            base: StandardMaterial {
                perceptual_roughness: 0.92,
                reflectance: 0.2,
                ..default()
            },
            extension,
        })
    };
    let (stone, grass) = (
        material(SurfaceGrain::stone()),
        material(SurfaceGrain::grass()),
    );
    let mut lawn = Model::default();
    lawn.add(
        Rectangle::new(90.0, 70.0),
        GRASS_COLOR,
        Transform::from_xyz(0.0, -0.05, 0.0).with_rotation(flat_on_ground()),
    );
    for (model, material) in [(paving(), stone), (lawn, grass)] {
        commands.spawn((
            Mesh3d(meshes.add(model.build())),
            MeshMaterial3d(material),
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ));
    }
}

/// The square's stones, in rows and in rings round the fountain, and the pavement round it.
fn paving() -> Model {
    let mut model = Model::default();
    let mut rng = StdRng::seed_from_u64(17);
    let flat = |at: Vec2, height: f32| {
        Transform::from_translation(above(at, height)).with_rotation(flat_on_ground())
    };
    let whole = (HALF_SIZE + PAVEMENT) * 2.0;
    model.add(
        Rectangle::from_size(whole),
        JOINT_COLOR,
        flat(Vec2::ZERO, 0.0),
    );
    let middle = Stop::Fountain.landmark();
    let columns = (HALF_SIZE.x * 2.0 / STONE.x).round();
    let rows = (HALF_SIZE.y * 2.0 / STONE.y).round();
    let size = HALF_SIZE * 2.0 / Vec2::new(columns, rows);
    for row in 0..rows as i32 {
        // Every other row is half a stone further, with half a stone at both ends.
        let shifted = row % 2 != 0;
        for column in 0..=columns as i32 {
            let left = (column as f32 - if shifted { 0.5 } else { 0.0 }) * size.x;
            let (from, to) = (left.max(0.0), (left + size.x).min(HALF_SIZE.x * 2.0));
            if to - from < 0.05 {
                continue;
            }
            let at = Vec2::new((from + to) * 0.5, (row as f32 + 0.5) * size.y) - HALF_SIZE;
            if at.distance(middle) < RINGS_TO - size.y {
                continue;
            }
            let color = STONE_COLORS[rng.random_range(0..STONE_COLORS.len())];
            model.add(
                Rectangle::new(to - from - JOINT, size.y - JOINT),
                color,
                flat(at, 0.004),
            );
        }
    }

    // The rings cover the ragged edge the rows leave round the fountain.
    model.add(
        Circle::new(RINGS_TO + JOINT).mesh().resolution(64),
        JOINT_COLOR,
        flat(middle, 0.006),
    );
    let inner = FOUNTAIN_RADIUS - 0.1;
    let wide = (RINGS_TO - inner) / RINGS as f32;
    for ring in 0..RINGS {
        let (from, to) = (inner + wide * ring as f32, inner + wide * (ring + 1) as f32);
        let count = (TAU * to / 0.62).round();
        for stone in 0..count as i32 {
            let turn = (stone as f32 + 0.5 * (ring % 2) as f32) * TAU / count;
            let long = TAU * (from + to) * 0.5 / count - JOINT;
            let shade = rng.random_range(-0.02..0.02);
            let color = RING_COLORS[usize::from(ring % 2 == 0)].lighter(shade);
            let at = middle + Vec2::from_angle(turn) * (from + to) * 0.5;
            model.add(
                Rectangle::new(wide - JOINT, long),
                color,
                Transform::from_translation(above(at, 0.009))
                    .with_rotation(Quat::from_rotation_y(-turn) * flat_on_ground()),
            );
        }
    }

    for (side, along) in [
        (Vec2::NEG_Y, HALF_SIZE.x),
        (Vec2::Y, HALF_SIZE.x),
        (Vec2::NEG_X, HALF_SIZE.y),
        (Vec2::X, HALF_SIZE.y),
    ] {
        add_pavement(&mut model, side, along);
    }
    model
}

/// The pavement along the `side` of the square that's twice `along` long.
fn add_pavement(model: &mut Model, side: Vec2, along: f32) {
    let edge = side * HALF_SIZE;
    let place = |at: Vec2, size: Vec3| {
        let across = if side.x.abs() > 0.5 { size.zyx() } else { size };
        (
            Cuboid::from_size(across),
            above(at, PAVEMENT_HEIGHT - size.y * 0.5),
        )
    };
    // The corners belong to the sides at the back and the front.
    let reach = if side.x.abs() > 0.5 {
        along
    } else {
        along + PAVEMENT
    };
    let slabs = (reach * 2.0 / 0.95).round();
    let long = reach * 2.0 / slabs;
    for slab in 0..slabs as i32 {
        let off = (slab as f32 + 0.5) * long - reach;
        let at = side.perp().abs() * off;
        let shade = if slab % 2 == 0 { 0.012 } else { -0.012 };
        let (mesh, spot) = place(
            edge + side * (PAVEMENT + 0.14) * 0.5 + at,
            Vec3::new(long - JOINT, PAVEMENT_HEIGHT, PAVEMENT - 0.14 - JOINT),
        );
        model.add(
            mesh,
            PAVEMENT_COLOR.lighter(shade),
            Transform::from_translation(spot),
        );
        let (mesh, spot) = place(
            edge + side * 0.07 + at,
            Vec3::new(long - JOINT, PAVEMENT_HEIGHT + 0.01, 0.14),
        );
        model.add(mesh, KERB_COLOR, Transform::from_translation(spot));
    }
}

/// Put what's in people's way where they walk round it: a block in its place if its model is
/// missing.
fn spawn_obstacles(
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let plain = materials.add(StandardMaterial::from_color(Color::srgb(0.66, 0.58, 0.48)));
    let mut put = |glb: &str, at: Vec2, way: Vec2, obstacle: Obstacle, height: f32| -> Entity {
        let entity = commands
            .spawn((
                Transform::from_translation(above(at, 0.0)).with_rotation(facing(way)),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ))
            .id();
        attach_glb_or_mesh(
            &mut commands,
            &assets,
            entity,
            glb,
            TeamColorTint::NONE,
            || meshes.add(stand_in(obstacle, way, height)),
            plain.clone(),
        );
        entity
    };
    for stop in Stop::ALL {
        let (glb, way, height) = match stop {
            Stop::Fountain => ("minigames/blend_in/fountain.glb", Vec2::Y, 0.5),
            Stop::Bakery => ("minigames/blend_in/bakery_stall.glb", Vec2::Y, 0.9),
            Stop::Flowers => ("minigames/blend_in/flower_stall.glb", Vec2::Y, 0.9),
            Stop::NoticeBoard => ("minigames/blend_in/notice_board.glb", Vec2::X, 2.0),
            Stop::Statue => (
                "minigames/blend_in/statue.glb",
                Vec2::from_angle(3.0 * FRAC_PI_4),
                2.6,
            ),
            // Its back to the hedge would be to everyone watching, too.
            Stop::Postbox => ("minigames/blend_in/postbox.glb", Vec2::Y, 1.5),
        };
        put(glb, stop.landmark(), way, stop.obstacle(), height);
    }
    for piece in FURNITURE {
        let (glb, height) = match piece.kind {
            FurnitureKind::Bench => ("minigames/blend_in/bench.glb", 0.5),
            FurnitureKind::CafeTable => ("minigames/blend_in/cafe_table.glb", 0.75),
            FurnitureKind::FruitCart => ("minigames/blend_in/fruit_cart.glb", 0.8),
            FurnitureKind::Lamp => ("minigames/blend_in/street_lamp.glb", 3.0),
        };
        put(glb, piece.at, piece.faces, piece.obstacle(), height);
    }
    for gate in GATES {
        // Only a model says there's a gate here: without it, people walk in from beyond the edge.
        let nothing = Obstacle::Round {
            at: gate.at,
            radius: 0.01,
        };
        put(
            "minigames/blend_in/archway.glb",
            gate.at,
            -gate.out,
            nothing,
            0.01,
        );
    }
    let trees: Vec<Entity> = TREES
        .into_iter()
        .enumerate()
        .map(|(index, tree)| {
            let trunk = Obstacle::Round {
                at: tree.at,
                radius: 0.22,
            };
            // Each turned another way, so they don't look the same.
            let way = Vec2::from_angle(index as f32 * std::f32::consts::FRAC_PI_2);
            put(
                "minigames/blend_in/street_tree.glb",
                tree.at,
                way,
                trunk,
                3.0,
            )
        })
        .collect();
    for tree in trees {
        commands
            .entity(tree)
            .insert(WindSwayTarget(WindSway::tree()));
    }
    if let Some(water) = load_glb_scene(&assets, "minigames/blend_in/fountain_water.glb") {
        commands.spawn((
            Spouting,
            WorldAssetRoot(water),
            TeamColorTint::NONE.without_shadow(),
            Transform::from_translation(above(Stop::Fountain.landmark(), 0.0)),
            DespawnOnExit(PHASE),
        ));
    }
}

/// A block or a pillar as large as `obstacle`, for a model that faces `way`.
fn stand_in(obstacle: Obstacle, way: Vec2, height: f32) -> Mesh {
    let mesh = match obstacle {
        Obstacle::Round { radius, .. } => Cylinder::new(radius, height).mesh().build(),
        Obstacle::Block { half, .. } => {
            let half = if way.x.abs() > 0.5 { half.yx() } else { half };
            Cuboid::new(half.x * 2.0, height, half.y * 2.0).into()
        }
    };
    mesh.translated_by(Vec3::Y * height * 0.5)
}

fn spawn_dressing(assets: Res<AssetServer>, mut commands: Commands) {
    let mut house = 0;
    for (row, out) in [
        (BACK, Vec2::NEG_Y),
        (LEFT, Vec2::NEG_X),
        (RIGHT, Vec2::X),
        (FRONT, Vec2::Y),
    ] {
        for (what, along, back, height, turned) in row {
            let Some(scene) = load_glb_scene(&assets, what.glb()) else {
                continue;
            };
            let is_house = matches!(
                what,
                Dressing::HouseTimber | Dressing::HouseShutters | Dressing::HouseShop
            );
            let tint = if is_house {
                house += 1;
                TeamColorTint::new(HOUSE_COLORS[house % HOUSE_COLORS.len()])
            } else {
                TeamColorTint::NONE
            };
            let mut dressing = commands.spawn((
                WorldAssetRoot(scene),
                tint,
                place_in_row(out, *along, *back, *height, *turned),
                DespawnOnExit(PHASE),
            ));
            if *what == Dressing::Bunting {
                dressing.insert(WindSwayTarget(WindSway::banner()));
            }
        }
    }
}

/// Where something in a [`Row`] on the `out` side of the square goes.
fn place_in_row(out: Vec2, along: f32, back: f32, height: f32, turned: f32) -> Transform {
    // Left to right for someone who stands on the square and looks at it.
    let right = Vec2::new(-out.y, out.x);
    let at = out * (HALF_SIZE + back) + right * along;
    Transform::from_translation(above(at, height))
        .with_rotation(facing(-out) * Quat::from_rotation_y(turned))
}

fn spout(time: Res<Time>, mut water: Query<&mut Transform, With<Spouting>>) {
    let now = time.elapsed_secs();
    for mut water in &mut water {
        water.rotation = Quat::from_rotation_y(now * WATER_TURN % TAU);
        let surge = (now * 7.0).sin() * 0.6 + (now * 11.3).sin() * 0.4;
        water.scale = Vec3::new(
            1.0 - surge * 0.012,
            1.0 + surge * WATER_SURGE,
            1.0 - surge * 0.012,
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{BACK, Dressing, FRONT, LEFT, RIGHT, place_in_row};
    use crate::square::{GATE_HALF_WIDTH, GATES, HALF_SIZE};

    #[test]
    fn rows_run_from_left_to_right_for_whoever_looks_at_them() {
        let at = |out, along| place_in_row(out, along, 0.5, 0.0, 0.0).translation;
        assert!(at(Vec2::NEG_Y, 2.0).distance(Vec3::new(2.0, 0.0, -HALF_SIZE.y - 0.5)) < 1e-5);
        assert!(at(Vec2::NEG_X, 2.0).distance(Vec3::new(-HALF_SIZE.x - 0.5, 0.0, -2.0)) < 1e-5);
        assert!(at(Vec2::X, 2.0).distance(Vec3::new(HALF_SIZE.x + 0.5, 0.0, 2.0)) < 1e-5);
        assert!(at(Vec2::Y, 2.0).distance(Vec3::new(-2.0, 0.0, HALF_SIZE.y + 0.5)) < 1e-5);
    }

    #[test]
    fn nothing_to_look_at_is_on_the_square_or_in_front_of_a_gate() {
        for (row, out) in [
            (BACK, Vec2::NEG_Y),
            (LEFT, Vec2::NEG_X),
            (RIGHT, Vec2::X),
            (FRONT, Vec2::Y),
        ] {
            for (what, along, back, height, turned) in row {
                if *what == Dressing::Bunting {
                    assert!(*height > 2.5, "people walk under it");
                    continue;
                }
                let place = place_in_row(out, *along, *back, *height, *turned);
                let at = place.translation.xz();
                assert!(at.abs().cmpgt(HALF_SIZE).any(), "{what:?} at {at}");
                // Half as wide as it is, about.
                let half = match what {
                    Dressing::HouseTimber
                    | Dressing::HouseShutters
                    | Dressing::HouseShop
                    | Dressing::TownHall => 1.4,
                    Dressing::Bicycle => 0.8,
                    _ => 0.35,
                };
                for gate in GATES.into_iter().filter(|gate| gate.out == out) {
                    let off = (at - gate.at).dot(gate.out.perp()).abs();
                    assert!(
                        off > GATE_HALF_WIDTH + half,
                        "{what:?} is in front of {gate:?}"
                    );
                }
            }
        }
    }
}
