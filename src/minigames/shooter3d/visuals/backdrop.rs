//! What's beyond an arena's walls, each its own: green hills, a bay with a bridge, a city at night,
//! or a desert. Only to look at: it's all outside the walls, casts no shadows on the arena, and is
//! the same for everyone.
//!
//! The sun never moves, so its light is painted on, which makes all this much cheaper to draw.
//!
//! The arena's haze (see [`scenery`](super::scenery)) covers more of it the further away it is, so
//! it never stands out like a player does.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::scenery::{SKY_BRIGHTNESS, look};
use crate::minigames::model::{Model, Rounded};
use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::arena::ArenaId;
use crate::minigames::shooter3d::config::{ARENA_HALF_X, ARENA_HALF_Z};

/// How high the ground out there is: under the arena's floor, so they never fight over the same
/// place (metres).
const GROUND: f32 = -0.5;
/// How far it goes. The haze has hidden it long before.
const GROUND_RADIUS: f32 = 380.0;
/// How far away stars are: just in front of the sky (metres).
const STAR_DISTANCE: f32 = 390.0;
/// How fast clouds go round the arena (radians per second).
const CLOUD_SPEED: f32 = 0.004;

/// Everything beyond one arena's walls.
struct Backdrop {
    /// Things lit by the sun, and the ground.
    lit: Model,
    /// Things that shine by themselves, whatever the light and the haze.
    shining: Model,
    clouds: Model,
}

impl Backdrop {
    fn new(ground: Color) -> Self {
        // There's none under the arena, where nobody would see it.
        let hole = ARENA_HALF_X.min(ARENA_HALF_Z);
        let ring = Annulus::new(hole, GROUND_RADIUS).mesh().resolution(64);
        let flat = Quat::from_rotation_x(-FRAC_PI_2);
        let mut lit = Model::default();
        lit.add(
            ring,
            ground,
            Transform::from_xyz(0.0, GROUND, 0.0).with_rotation(flat),
        );
        Self {
            lit,
            shining: Model::default(),
            clouds: Model::default(),
        }
    }

    fn of(arena: ArenaId) -> Self {
        // Any seed will do, as long as everyone has the same.
        let mut rng = StdRng::seed_from_u64(arena as u64 + 1);
        let mut backdrop = match arena {
            ArenaId::Courtyard => hills(&mut rng),
            ArenaId::Bridge => bay(&mut rng),
            ArenaId::Pillars => city(&mut rng),
            ArenaId::Pyramid => desert(&mut rng),
        };
        backdrop.lit.light(|normal| look(arena).light_on(normal));
        backdrop
    }
}

/// Marker on what's drawn beyond the walls.
#[derive(Component)]
struct BackdropMesh;

/// Marker on the clouds, which drift.
#[derive(Component)]
struct Clouds;

/// Draws what's beyond the walls.
pub(super) struct BackdropPlugin;

impl Plugin for BackdropPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                build_backdrop.run_if(not(any_with_component::<BackdropMesh>)),
                drift_clouds,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

/// Draw the backdrop once the round's [`ArenaId`] is known.
fn build_backdrop(
    arena: Option<Single<&ArenaId>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(arena) = arena else {
        return;
    };
    let backdrop = Backdrop::of(**arena);
    let mut spawn = |model: Model, hazy: bool| {
        let material = materials.add(StandardMaterial {
            unlit: true,
            fog_enabled: hazy,
            ..default()
        });
        commands
            .spawn((
                BackdropMesh,
                Mesh3d(meshes.add(model.build())),
                MeshMaterial3d(material),
                NotShadowCaster,
                DespawnOnExit(PHASE),
            ))
            .id()
    };
    spawn(backdrop.lit, true);
    if !backdrop.shining.positions.is_empty() {
        spawn(backdrop.shining, false);
    }
    if !backdrop.clouds.positions.is_empty() {
        let clouds = spawn(backdrop.clouds, false);
        commands.entity(clouds).insert(Clouds);
    }
}

fn drift_clouds(time: Res<Time>, mut clouds: Query<&mut Transform, With<Clouds>>) {
    for mut transform in &mut clouds {
        transform.rotate_y(CLOUD_SPEED * time.delta_secs());
    }
}

/// `count` places on the ground, evenly round the arena but not too neatly, between `near` and
/// `far` from its middle (metres).
fn around(rng: &mut StdRng, count: usize, near: f32, far: f32) -> Vec<Vec3> {
    let start = rng.random_range(0.0..TAU);
    (0..count)
        .map(|index| {
            let turn = (index as f32 + rng.random_range(-0.4..=0.4)) / count as f32 * TAU;
            let (sin, cos) = (start + turn).sin_cos();
            Vec3::new(cos, 0.0, sin) * rng.random_range(near..=far) + Vec3::Y * GROUND
        })
        .collect()
}

/// A ball with few corners, for things far away. Stretch it with its [`Transform`].
fn blob() -> Mesh {
    Sphere::new(1.0).mesh().uv(14, 8)
}

fn at(place: Vec3, scale: Vec3) -> Transform {
    Transform::from_translation(place).with_scale(scale)
}

/// `color`, up to `by` lighter or darker (0.1 is a tenth).
fn vary(rng: &mut StdRng, color: Color, by: f32) -> LinearRgba {
    color.to_linear() * rng.random_range(1.0 - by..=1.0 + by)
}

/// Rolling hills right round the arena.
fn add_hills(rng: &mut StdRng, model: &mut Model, count: usize, height: f32, color: Color) {
    for place in around(rng, count, 88.0, 118.0) {
        let height = height * rng.random_range(0.6..=1.0);
        let width = rng.random_range(23.0..=33.0);
        let mut hill = Model::default();
        let smooth = Sphere::new(1.0).mesh().uv(28, 16);
        hill.add(
            smooth,
            vary(rng, color, 0.12),
            at(place, Vec3::new(width, height, width)),
        );
        hill.shade(GROUND, height);
        model.append(hill);
    }
}

/// `count` clouds, `light` on top and `dark` underneath, stretched sideways by `stretch`.
fn add_clouds(
    rng: &mut StdRng,
    model: &mut Model,
    count: usize,
    stretch: f32,
    light: Color,
    dark: Color,
) {
    for place in around(rng, count, 210.0, 300.0) {
        let middle = place + Vec3::Y * rng.random_range(62.0..=135.0);
        let size = rng.random_range(8.0..=14.0);
        let along = Vec3::Y.cross(place.with_y(0.0)).normalize();
        for puff in -2..=2 {
            // Biggest in the middle, and all as low.
            let radius = size * (1.0 - 0.2 * (puff as f32).abs()) * rng.random_range(0.8..=1.15);
            let height = radius / stretch;
            let side = along * (puff as f32 * size * 0.75 * stretch);
            let turned = Quat::from_rotation_arc(Vec3::X, along);
            model.add(
                blob(),
                LinearRgba::WHITE,
                at(
                    middle + side + Vec3::Y * height * 0.6,
                    Vec3::new(radius * stretch, height, radius),
                )
                .with_rotation(turned),
            );
        }
    }
    let (light, dark) = (light.to_linear(), dark.to_linear());
    model.light(|normal| dark.mix(&light, normal.y * 0.5 + 0.5) * SKY_BRIGHTNESS);
}

/// Green hills under a blue sky, with woods and hot-air balloons.
fn hills(rng: &mut StdRng) -> Backdrop {
    let grass = Color::srgb(0.42, 0.66, 0.34);
    let mut backdrop = Backdrop::new(grass);
    let lit = &mut backdrop.lit;
    add_hills(rng, lit, 15, 29.0, Color::srgb(0.36, 0.62, 0.34));
    for place in around(rng, 44, 42.0, 78.0) {
        add_tree(rng, lit, place);
    }
    let cream = Color::srgb(0.98, 0.93, 0.82);
    for (place, main, band) in [
        (
            Vec3::new(-44.0, 26.0, -54.0),
            Color::srgb(0.90, 0.32, 0.28),
            cream,
        ),
        (
            Vec3::new(62.0, 32.0, -32.0),
            cream,
            Color::srgb(0.95, 0.62, 0.18),
        ),
        (
            Vec3::new(26.0, 24.0, 64.0),
            Color::srgb(0.28, 0.50, 0.82),
            cream,
        ),
        (
            Vec3::new(-68.0, 34.0, 34.0),
            Color::srgb(0.96, 0.74, 0.22),
            Color::srgb(0.72, 0.28, 0.42),
        ),
        (
            Vec3::new(8.0, 38.0, -72.0),
            Color::srgb(0.30, 0.72, 0.60),
            cream,
        ),
        (
            Vec3::new(56.0, 28.0, 48.0),
            Color::srgb(0.84, 0.38, 0.68),
            cream,
        ),
    ] {
        add_balloon(lit, place, main, band);
    }
    let shade = Color::srgb(0.70, 0.82, 0.95);
    add_clouds(rng, &mut backdrop.clouds, 14, 1.5, Color::WHITE, shade);
    backdrop
}

fn add_tree(rng: &mut StdRng, model: &mut Model, place: Vec3) {
    let height = rng.random_range(8.5..=14.0);
    let mut tree = Model::default();
    let crown = place + Vec3::Y * height * 0.66;
    tree.add_stick(place, crown, height * 0.035, Color::srgb(0.42, 0.29, 0.20));
    let color = vary(rng, Color::srgb(0.27, 0.56, 0.25), 0.22);
    let size = height * 0.26;
    tree.add(blob(), color, at(crown, Vec3::splat(size * 1.15)));
    let turn = rng.random_range(0.0..TAU);
    for puff in 0..3 {
        let (sin, cos) = (turn + puff as f32 * TAU / 3.0).sin_cos();
        let aside = Vec3::new(cos * 0.75, -0.25, sin * 0.75) * size;
        tree.add(blob(), color, at(crown + aside, Vec3::splat(size * 0.8)));
    }
    let top = crown + Vec3::Y * size * 0.75;
    tree.add(blob(), color, at(top, Vec3::splat(size * 0.75)));
    tree.shade(crown.y - size, crown.y + size);
    model.append(tree);
}

fn add_balloon(model: &mut Model, place: Vec3, main: Color, band: Color) {
    const RADIUS: f32 = 4.4;
    let basket = place - Vec3::Y * RADIUS * 1.85;
    let smooth = || Sphere::new(1.0).mesh().uv(28, 18);
    model.add(smooth(), main, at(place, Vec3::splat(RADIUS)));
    // Narrower towards the basket.
    let cone = Cone::new(RADIUS * 0.80, RADIUS * 1.25)
        .mesh()
        .resolution(28);
    let upside_down = Quat::from_rotation_x(std::f32::consts::PI);
    model.add(
        cone,
        main,
        Transform::from_translation(place - Vec3::Y * RADIUS * 1.10).with_rotation(upside_down),
    );
    let ring = Vec3::new(RADIUS * 1.012, RADIUS * 0.26, RADIUS * 1.012);
    model.add(
        Cylinder::new(1.0, 1.0).mesh().resolution(28),
        band,
        at(place, ring),
    );
    let cap = place + Vec3::Y * RADIUS * 0.80;
    model.add(
        smooth(),
        band,
        at(cap, Vec3::new(0.62, 0.24, 0.62) * RADIUS),
    );
    let wood = Color::srgb(0.50, 0.33, 0.20);
    model.add(
        Cuboid::new(1.3, 1.0, 1.3),
        wood,
        Transform::from_translation(basket),
    );
    for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        let corner = Vec3::new(x, 0.0, z);
        let up = basket + corner * 0.95 + Vec3::Y * 1.8;
        model.add_stick(basket + corner * 0.55, up, 0.045, wood);
    }
}

/// A bay at sunset, with a suspension bridge across it and mountains behind.
fn bay(rng: &mut StdRng) -> Backdrop {
    let mut backdrop = Backdrop::new(Color::srgb(0.30, 0.27, 0.46));
    let lit = &mut backdrop.lit;
    for (count, near, height, color) in [
        (17, 118.0, 56.0, Color::srgb(0.38, 0.27, 0.50)),
        (15, 86.0, 30.0, Color::srgb(0.27, 0.18, 0.36)),
    ] {
        for place in around(rng, count, near, near + 16.0) {
            let height = height * rng.random_range(0.6..=1.0);
            let width = height * rng.random_range(0.75..=1.05);
            let peak = Cone::new(width, height).mesh().resolution(7);
            let turned = Quat::from_rotation_y(rng.random_range(0.0..TAU));
            lit.add_flat(
                peak,
                vary(rng, color, 0.1),
                Transform::from_translation(place + Vec3::Y * height / 2.0).with_rotation(turned),
            );
        }
    }
    // Islands with pines on them.
    for place in around(rng, 13, 52.0, 68.0) {
        let size = rng.random_range(6.0..=9.0);
        let rock = Color::srgb(0.34, 0.25, 0.34);
        lit.add(blob(), rock, at(place, Vec3::new(size, size * 0.35, size)));
        for _ in 0..4 {
            let (sin, cos) = rng.random_range(0.0..TAU).sin_cos();
            let aside = Vec3::new(cos, 0.0, sin) * size * rng.random_range(0.1..=0.6);
            add_pine(rng, lit, place + aside + Vec3::Y * size * 0.2);
        }
    }
    add_bridge(lit, &mut backdrop.shining);
    let (light, dark) = (Color::srgb(1.0, 0.74, 0.62), Color::srgb(0.72, 0.42, 0.56));
    add_clouds(rng, &mut backdrop.clouds, 15, 2.6, light, dark);
    backdrop
}

fn add_pine(rng: &mut StdRng, model: &mut Model, place: Vec3) {
    let height = rng.random_range(9.0..=16.0);
    let color = vary(rng, Color::srgb(0.20, 0.23, 0.28), 0.2);
    let mut pine = Model::default();
    let top = place + Vec3::Y * height * 0.5;
    pine.add_stick(place, top, height * 0.025, Color::srgb(0.25, 0.17, 0.18));
    for (up, width) in [(0.36, 0.22), (0.58, 0.17), (0.79, 0.11)] {
        let cone = Cone::new(height * width, height * 0.42)
            .mesh()
            .resolution(9);
        let layer = place + Vec3::Y * height * up;
        pine.add(cone, color, Transform::from_translation(layer));
    }
    model.append(pine);
}

/// A suspension bridge running along X, north of the arena.
fn add_bridge(model: &mut Model, shining: &mut Model) {
    const TOWERS: [f32; 2] = [-54.0, 18.0];
    const Z: f32 = -76.0;
    const DECK: f32 = 10.0;
    const TOP: f32 = 36.0;
    const HALF_WIDTH: f32 = 2.2;
    /// How many straight pieces the cable is made of between two towers.
    const PIECES: i32 = 16;
    let paint = Color::srgb(0.52, 0.20, 0.20);
    let span = TOWERS[1] - TOWERS[0];
    let between = (TOWERS[0] + TOWERS[1]) / 2.0;
    model.add(
        Cuboid::new(span * 2.0, 1.0, HALF_WIDTH * 2.0 + 0.7),
        paint,
        Transform::from_xyz(between, DECK, Z),
    );
    let lamp_glow = LinearRgba::rgb(3.2, 2.0, 0.9);
    let beacon_glow = LinearRgba::rgb(3.8, 0.5, 0.4);
    for tower in TOWERS {
        for side in [-HALF_WIDTH, HALF_WIDTH] {
            let leg = Vec3::new(1.7, TOP - GROUND, 1.1);
            model.add(
                Cuboid::from_size(leg),
                paint,
                Transform::from_xyz(tower, (TOP + GROUND) / 2.0, Z + side),
            );
            shining.add(
                blob(),
                beacon_glow,
                at(Vec3::new(tower, TOP + 0.7, Z + side), Vec3::splat(0.55)),
            );
        }
        for beam in [17.0, 26.0, TOP - 0.7] {
            model.add(
                Cuboid::new(1.2, 1.3, HALF_WIDTH * 2.0),
                paint,
                Transform::from_xyz(tower, beam, Z),
            );
        }
    }
    for i in -8..=8 {
        let lx = between + i as f32 * 8.0;
        shining.add(
            blob(),
            lamp_glow,
            at(
                Vec3::new(lx, DECK + 1.1, Z + HALF_WIDTH + 0.2),
                Vec3::splat(0.35),
            ),
        );
    }
    // The cables hang lowest half way between the towers, and end half a span beyond them.
    let cable = |x: f32, side: f32| {
        let off = (x - between).abs() / (span / 2.0);
        let height = if off <= 1.0 {
            (DECK + 2.0).lerp(TOP, off * off)
        } else {
            TOP.lerp(DECK, off - 1.0)
        };
        Vec3::new(x, height, Z + side)
    };
    for side in [-HALF_WIDTH, HALF_WIDTH] {
        let step = span / PIECES as f32;
        for piece in -PIECES..PIECES {
            let (from, to) = (piece as f32 * step, (piece + 1) as f32 * step);
            let (from, to) = (cable(between + from, side), cable(between + to, side));
            model.add_stick(from, to, 0.24, paint);
            model.add_stick(from.with_y(DECK), from, 0.08, paint);
        }
    }
}

/// A city at night, with its windows lit and stars above.
fn city(rng: &mut StdRng) -> Backdrop {
    let mut backdrop = Backdrop::new(Color::srgb(0.10, 0.10, 0.18));
    for (count, near, far, tallest) in [(18, 56.0, 74.0, 34.0), (26, 90.0, 126.0, 68.0)] {
        for place in around(rng, count, near, far) {
            add_building(rng, &mut backdrop, place, tallest);
        }
    }
    for _ in 0..340 {
        let mut any = || rng.random_range(-1.0..=1.0_f32);
        let way = Vec3::new(any(), any().abs() + 0.12, any()).normalize_or(Vec3::Y);
        let (size, light) = (rng.random_range(0.5..=1.3), rng.random_range(0.9..=3.4));
        let warmth = rng.random_range(0.75..=1.0);
        backdrop.shining.add(
            Rectangle::from_length(size),
            LinearRgba::rgb(light * warmth, light * 0.92, light),
            Transform::from_translation(way * STAR_DISTANCE).with_rotation(
                Quat::from_rotation_arc(Vec3::Z, -way) * Quat::from_rotation_z(FRAC_PI_4),
            ),
        );
    }
    backdrop
}

/// A block of flats or offices up to `tallest`, facing the arena.
fn add_building(rng: &mut StdRng, backdrop: &mut Backdrop, place: Vec3, tallest: f32) {
    /// How far apart windows are, and how big (metres).
    const APART: Vec2 = Vec2::new(2.2, 3.0);
    const WINDOW: Vec2 = Vec2::new(1.1, 1.4);
    let size = Vec3::new(
        rng.random_range(9.0..=16.0),
        tallest * rng.random_range(0.45..=1.0),
        rng.random_range(9.0..=14.0),
    );
    // Its `+Z` side faces the arena, more or less.
    let toward = Quat::from_rotation_y((-place.x).atan2(-place.z) + rng.random_range(-0.5..=0.5));
    let stands = Transform::from_translation(place).with_rotation(toward);
    let color = vary(rng, Color::srgb(0.17, 0.17, 0.30), 0.3);
    let middle = stands * Transform::from_xyz(0.0, size.y / 2.0, 0.0);
    backdrop.lit.add(Cuboid::from_size(size), color, middle);
    let roof = size * Vec3::new(0.5, 0.0, 0.5) + Vec3::Y * 3.0;
    let on_top = stands * Transform::from_xyz(0.0, size.y + 1.5, 0.0);
    backdrop.lit.add(Cuboid::from_size(roof), color, on_top);

    let lights = [
        LinearRgba::rgb(1.9, 1.35, 0.62),
        LinearRgba::rgb(1.7, 1.45, 0.95),
        LinearRgba::rgb(0.65, 1.15, 1.75),
    ];
    let glow = lights[rng.random_range(0..lights.len())];
    // The side facing the arena, and the ones next to it.
    for (turn, width, depth) in [
        (0.0, size.x, size.z),
        (FRAC_PI_2, size.z, size.x),
        (-FRAC_PI_2, size.z, size.x),
    ] {
        let side = stands * Transform::from_rotation(Quat::from_rotation_y(turn));
        let (columns, rows) = (
            ((width - 1.0) / APART.x) as i32,
            ((size.y - 2.0) / APART.y) as i32,
        );
        for (column, row) in (0..columns).flat_map(|c| (0..rows).map(move |r| (c, r))) {
            // Most people are asleep.
            if rng.random_bool(0.66) {
                continue;
            }
            let x = (column as f32 - (columns - 1) as f32 / 2.0) * APART.x;
            let y = (row as f32 + 1.0) * APART.y;
            backdrop.shining.add(
                Rectangle::from_size(WINDOW),
                glow * rng.random_range(0.35..=1.0),
                side * Transform::from_xyz(x, y, depth / 2.0 + 0.05),
            );
        }
    }
    // Some have a sign down the front, or a mast with a light on it.
    if rng.random_bool(0.35) {
        let neon = [
            LinearRgba::rgb(3.6, 0.5, 2.6),
            LinearRgba::rgb(0.4, 2.6, 3.4),
        ][rng.random_range(0..2)];
        let edge = Transform::from_xyz(size.x / 2.0 - 0.5, size.y * 0.55, size.z / 2.0 + 0.2);
        let sign = Cuboid::new(0.5, size.y * 0.6, 0.3);
        backdrop.shining.add(sign, neon, stands * edge);
    } else if rng.random_bool(0.4) {
        let from = stands * Vec3::new(0.0, size.y + 3.0, 0.0);
        let to = from + Vec3::Y * 7.0;
        backdrop.lit.add_stick(from, to, 0.18, color);
        let light = LinearRgba::rgb(4.0, 0.4, 0.35);
        backdrop
            .shining
            .add(blob(), light, at(to, Vec3::splat(0.5)));
    }
}

/// A desert with great pyramids, rocks and palms.
fn desert(rng: &mut StdRng) -> Backdrop {
    let sand = Color::srgb(0.86, 0.70, 0.46);
    let mut backdrop = Backdrop::new(sand);
    let lit = &mut backdrop.lit;
    add_hills(rng, lit, 12, 14.0, Color::srgb(0.84, 0.66, 0.43));
    for (place, height) in [
        (Vec3::new(-52.0, GROUND, -78.0), 48.0),
        (Vec3::new(10.0, GROUND, -90.0), 38.0),
        (Vec3::new(80.0, GROUND, 46.0), 44.0),
        (Vec3::new(-42.0, GROUND, 88.0), 36.0),
    ] {
        // Four corners make a cone a pyramid.
        let pyramid = Cone::new(height * 0.98, height).mesh().resolution(4);
        lit.add_flat(
            pyramid,
            vary(rng, Color::srgb(0.80, 0.60, 0.38), 0.06),
            Transform::from_translation(place + Vec3::Y * height / 2.0)
                .with_rotation(Quat::from_rotation_y(rng.random_range(0.2..=0.6))),
        );
    }
    for place in around(rng, 8, 98.0, 120.0) {
        let height = rng.random_range(19.0..=32.0);
        let wide = rng.random_range(9.0..=14.0);
        let rock = vary(rng, Color::srgb(0.70, 0.40, 0.26), 0.1);
        for (up, width) in [(0.0, 1.35), (0.45, 1.0)] {
            let layer = Rounded::new(
                Vec3::new(wide * width, height * 0.30, wide * width * 0.8),
                0.3,
                0.6,
            );
            lit.add(
                layer,
                rock,
                Transform::from_translation(place + Vec3::Y * height * (up + 0.25)),
            );
        }
    }
    for place in around(rng, 22, 42.0, 68.0) {
        add_palm(rng, lit, place);
    }
    let (light, dark) = (Color::srgb(1.0, 0.95, 0.88), Color::srgb(0.90, 0.76, 0.66));
    add_clouds(rng, &mut backdrop.clouds, 7, 2.4, light, dark);
    backdrop
}

fn add_palm(rng: &mut StdRng, model: &mut Model, place: Vec3) {
    /// How many pieces the trunk bends in.
    const PIECES: usize = 5;
    let height = rng.random_range(8.5..=13.0);
    let turn = rng.random_range(0.0..TAU);
    let lean = Vec3::new(turn.cos(), 0.0, turn.sin()) * rng.random_range(0.5..=2.2);
    let trunk = |piece: usize| {
        let up = piece as f32 / PIECES as f32;
        place + Vec3::Y * height * up + lean * up * up
    };
    let bark = Color::srgb(0.55, 0.40, 0.27);
    for piece in 0..PIECES {
        let radius = 0.30 - 0.03 * piece as f32;
        model.add_stick(trunk(piece), trunk(piece + 1), radius, bark);
    }
    let top = trunk(PIECES);
    let green = vary(rng, Color::srgb(0.33, 0.54, 0.26), 0.18);
    for leaf in 0..9 {
        let around = Quat::from_rotation_y(turn + leaf as f32 * TAU / 9.0);
        // Out and up from the top, then hanging down.
        for (droop, out, down, long) in [(0.15, 1.1, 0.15, 1.4), (-0.75, 2.75, -0.55, 1.3)] {
            let place = Transform::from_xyz(out, down, 0.0)
                .with_rotation(Quat::from_rotation_z(droop))
                .with_scale(Vec3::new(long, 0.09, 0.42));
            let leaf = Transform::from_translation(top).with_rotation(around) * place;
            model.add(Sphere::new(1.0).mesh().uv(8, 6), green, leaf);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::Backdrop;
    use crate::minigames::shooter3d::arena::ArenaId;
    use crate::minigames::shooter3d::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_THICKNESS};

    #[test]
    fn it_all_stays_outside_the_walls() {
        let walls = Vec2::new(ARENA_HALF_X, ARENA_HALF_Z) + WALL_THICKNESS;
        for arena in ArenaId::ALL {
            let Backdrop {
                lit,
                shining,
                clouds,
                ..
            } = Backdrop::of(arena);
            for model in [lit, shining, clouds] {
                for corners in model.indices.chunks(3) {
                    let corners = [0, 1, 2].map(|corner| model.positions[corners[corner] as usize]);
                    // Every triangle is past one of the walls, or below the floor.
                    let past = |side: &dyn Fn(Vec3) -> f32| {
                        corners.iter().all(|&corner| side(corner) > 0.0)
                    };
                    assert!(
                        past(&|p| p.x - walls.x)
                            || past(&|p| -p.x - walls.x)
                            || past(&|p| p.z - walls.y)
                            || past(&|p| -p.z - walls.y)
                            || past(&|p| -0.1 - p.y)
                            || past(&|p| p.y - 20.0),
                        "{arena:?} has {corners:?} inside its walls"
                    );
                }
            }
        }
    }

    #[test]
    fn everyone_sees_the_same() {
        for arena in ArenaId::ALL {
            let [a, b] = [(); 2].map(|()| Backdrop::of(arena));
            assert_eq!(a.lit.positions, b.lit.positions);
            assert_eq!(a.shining.positions, b.shining.positions);
            assert_eq!(a.clouds.positions, b.clouds.positions);
        }
    }

    #[test]
    fn it_is_cheap_enough_to_draw() {
        for arena in ArenaId::ALL {
            let Backdrop {
                lit,
                shining,
                clouds,
                ..
            } = Backdrop::of(arena);
            let triangles: usize = [lit, shining, clouds]
                .iter()
                .map(|model| model.indices.len() / 3)
                .sum();
            assert!(triangles < 90_000, "{arena:?} has {triangles} triangles");
        }
    }
}
