//! The night over Icefall Keep: stars, an aurora and the moon, which give way to the morning as
//! the night passes. The moon and the sun are one light, so the shadows turn with the hours.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{EnvironmentMapLight, FogVolume, NotShadowCaster};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::view::ColorGrading;
use lightyear::prelude::LocalTimeline;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::FollowHero;
use crate::PHASE;
use crate::happenings::{Happened, Happening};
use crate::round::{Night, Siege};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::impact::ShakeCameras;
use smocka_shared::minigames::lighting::{
    Glow, LightShafts, brighter, color_grading, fill_light, shadows, sunlight,
};
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::sky::SkyDome;
use smocka_shared::minigames::surroundings::{Surroundings, SurroundingsSystems};

/// How far away the sky is drawn: anything further than the mountains will do.
const SKY_DISTANCE: f32 = 620.0;
const STACKS: u32 = 24;
const SECTORS: u32 = 48;
/// Where the moon is, and where the sun comes up: over the lake, behind the horde.
const TOWARD_MOON: Vec3 = Vec3::new(-0.55, 0.62, -0.48);
const TOWARD_SUN: Vec3 = Vec3::new(0.36, 0.17, -1.0);
/// The share of the night after which it gets light.
const FIRST_LIGHT: f32 = 0.62;
/// How much of the morning there is right before dawn. The rest breaks when the night is over.
const BEFORE_DAWN: f32 = 0.72;
/// How long that takes, in seconds.
const DAWN_SECS: f32 = 1.3;
/// How far one sees on a clear night, from where it gets hazy to where there's nothing, and in a
/// blizzard, in metres.
const CLEAR_VIEW: (f32, f32) = (26.0, 190.0);
const STORM_VIEW: (f32, f32) = (3.0, 27.0);
/// How long a blizzard takes to close in or blow over, in seconds.
const STORM_COMES_SECS: f32 = 2.4;
/// How far away the snow hides the sky.
const WHITEOUT_DISTANCE: f32 = 150.0;
/// From where to where the light shows in the air. It comes in over the wall, and between what
/// stands on it. Out on the lake nothing is in its way, so it would only make it hazy.
const AIR: (Vec3, Vec3) = (Vec3::new(-34.0, -1.0, -4.0), Vec3::new(34.0, 9.0, 36.0));
/// The sky is only painted again when it changed at least this much.
const REPAINT_STEP: f32 = 0.004;

/// What everything outdoors is lit by, at one moment.
#[derive(Debug, Clone, Copy)]
struct Hour {
    zenith: Color,
    mid_sky: Color,
    horizon: Color,
    ground: Color,
    sun: Color,
    sun_light: f32,
    fill: Color,
    fill_light: f32,
    ambient: Color,
    ambient_light: f32,
    fog: Color,
    /// How bright the light is in the frosty air.
    shafts: f32,
    /// How much light the mountains catch.
    peaks: Color,
}

const NIGHT: Hour = Hour {
    zenith: Color::srgb(0.020, 0.035, 0.115),
    mid_sky: Color::srgb(0.045, 0.095, 0.235),
    horizon: Color::srgb(0.130, 0.255, 0.420),
    ground: Color::srgb(0.06, 0.10, 0.18),
    sun: Color::srgb(0.68, 0.82, 1.0),
    sun_light: 5_200.0,
    fill: Color::srgb(0.36, 0.50, 0.95),
    fill_light: 900.0,
    ambient: Color::srgb(0.50, 0.66, 1.0),
    ambient_light: 330.0,
    fog: Color::srgb(0.095, 0.190, 0.330),
    shafts: 1.0,
    peaks: Color::srgb(0.34, 0.46, 0.68),
};

/// When the horizon starts to glow.
const DAYBREAK: Hour = Hour {
    zenith: Color::srgb(0.085, 0.120, 0.330),
    mid_sky: Color::srgb(0.360, 0.290, 0.520),
    horizon: Color::srgb(0.950, 0.500, 0.400),
    ground: Color::srgb(0.16, 0.16, 0.24),
    sun: Color::srgb(1.0, 0.66, 0.46),
    sun_light: 5_600.0,
    fill: Color::srgb(0.52, 0.56, 0.95),
    fill_light: 1_300.0,
    ambient: Color::srgb(0.74, 0.70, 0.94),
    ambient_light: 400.0,
    fog: Color::srgb(0.500, 0.350, 0.420),
    shafts: 3.0,
    peaks: Color::srgb(0.74, 0.55, 0.66),
};

const MORNING: Hour = Hour {
    zenith: Color::srgb(0.200, 0.400, 0.760),
    mid_sky: Color::srgb(0.560, 0.660, 0.880),
    horizon: Color::srgb(1.000, 0.800, 0.540),
    ground: Color::srgb(0.36, 0.34, 0.38),
    sun: Color::srgb(1.0, 0.84, 0.58),
    sun_light: 11_500.0,
    fill: Color::srgb(0.62, 0.72, 1.0),
    fill_light: 2_200.0,
    ambient: Color::srgb(0.94, 0.90, 0.94),
    ambient_light: 520.0,
    fog: Color::srgb(0.840, 0.690, 0.580),
    shafts: 3.0,
    peaks: Color::srgb(1.0, 0.86, 0.74),
};

impl Hour {
    fn mix(self, other: Self, t: f32) -> Self {
        let color = |a: Color, b: Color| Color::from(a.to_linear().mix(&b.to_linear(), t));
        Self {
            zenith: color(self.zenith, other.zenith),
            mid_sky: color(self.mid_sky, other.mid_sky),
            horizon: color(self.horizon, other.horizon),
            ground: color(self.ground, other.ground),
            sun: color(self.sun, other.sun),
            sun_light: self.sun_light.lerp(other.sun_light, t),
            fill: color(self.fill, other.fill),
            fill_light: self.fill_light.lerp(other.fill_light, t),
            ambient: color(self.ambient, other.ambient),
            ambient_light: self.ambient_light.lerp(other.ambient_light, t),
            fog: color(self.fog, other.fog),
            shafts: self.shafts.lerp(other.shafts, t),
            peaks: color(self.peaks, other.peaks),
        }
    }

    /// With `light` of the morning, from 0 (deep night) to 1 (the sun is up).
    fn at(light: f32) -> Self {
        const GLOW_AT: f32 = 0.55;
        if light < GLOW_AT {
            NIGHT.mix(DAYBREAK, light / GLOW_AT)
        } else {
            DAYBREAK.mix(MORNING, (light - GLOW_AT) / (1.0 - GLOW_AT))
        }
    }

    fn dome(self, toward_sun: Vec3) -> SkyDome {
        SkyDome {
            zenith: self.zenith,
            mid_sky: self.mid_sky,
            horizon: self.horizon,
            ground: self.ground,
            sun_color: self.sun,
            toward_sun,
            brightness: 1.0,
            horizon_seed: 0,
            horizon_layers: &[],
            clouds: None,
        }
    }
}

/// How much of the morning there is with `passed` of the night over, and `dawn` of the dawn.
fn morning(passed: f32, dawn: f32) -> f32 {
    let before = ((passed - FIRST_LIGHT) / (1.0 - FIRST_LIGHT)).clamp(0.0, 1.0);
    before.powf(1.25) * BEFORE_DAWN + dawn * (1.0 - BEFORE_DAWN)
}

/// Where the light comes from with `light` of the morning: from the moon until it's gone, and then
/// from where the sun comes up.
fn toward_light(light: f32) -> Vec3 {
    let t = ((light - 0.10) / 0.55).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    TOWARD_MOON
        .normalize()
        .lerp(TOWARD_SUN.normalize(), t)
        .normalize()
}

/// How far dawn has come: 0 all night, and 1 a moment after the keep has held.
#[derive(Resource, Default)]
pub(super) struct Daylight {
    broke: bool,
    dawn: f32,
    /// How much of the morning there is.
    pub light: f32,
    painted: Option<f32>,
}

/// How hard the blizzard blows, from 0 to 1.
#[derive(Resource, Default)]
pub(super) struct Storm(pub f32);

/// What hides the sky in a blizzard.
#[derive(Component)]
struct Whiteout;

#[derive(Component)]
struct Dome;

#[derive(Component)]
struct Peaks;

#[derive(Component)]
struct Stars(f32);

#[derive(Component)]
struct Moon;

#[derive(Component)]
struct Sun;

/// A curtain of the aurora: which of them it is.
#[derive(Component)]
struct Curtain(usize);

/// Everything that stays around the camera.
#[derive(Component)]
struct Skybound {
    /// Whether it follows the camera up and down too.
    up: bool,
}

#[derive(Component)]
struct MainLight;

#[derive(Component)]
struct FillLight;

pub(super) struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Daylight>();
        app.init_resource::<Storm>();
        app.add_systems(OnEnter(PHASE), (reset, raise_the_sky).chain());
        app.add_observer(break_of_dawn);
        app.add_systems(
            Update,
            (
                (pass_the_night, blow),
                (paint_the_sky, light_the_keep, wave_the_aurora),
            )
                .chain()
                .before(SurroundingsSystems)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            stay_around_the_camera
                .after(FollowHero)
                .after(ShakeCameras)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

/// What the camera needs for the night: how things glow, fade into the distance and are lit.
pub(super) fn look() -> impl Bundle {
    (
        Glow {
            above: 1.35,
            strength: 0.34,
        },
        LightShafts,
        grading(),
        Camera {
            clear_color: ClearColorConfig::Custom(NIGHT.fog),
            ..default()
        },
        DistanceFog {
            color: NIGHT.fog,
            falloff: view(0.0),
            ..default()
        },
        AmbientLight {
            color: NIGHT.ambient,
            brightness: NIGHT.ambient_light,
            ..default()
        },
        SURROUNDINGS,
    )
}

fn grading() -> ColorGrading {
    color_grading(-0.015, 1.10, 1.05)
}

/// What the ice and the copper reflect.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: NIGHT.mid_sky,
    horizon: NIGHT.horizon,
    walls: NIGHT.fog,
    ground: Color::srgb(0.20, 0.28, 0.42),
    wall_height: 0.22,
    sun_glow: Color::linear_rgb(0.30, 0.42, 0.62),
    toward_sun: TOWARD_MOON,
};

fn reset(mut daylight: ResMut<Daylight>, mut storm: ResMut<Storm>) {
    *daylight = Daylight::default();
    storm.0 = 0.0;
}

/// How far one sees with the blizzard blowing as hard as `storm`.
fn view(storm: f32) -> FogFalloff {
    // The far end comes in a lot further, and would seem to do nothing until the last moment.
    let near = |clear: f32, blown: f32| clear * (blown / clear).powf(storm);
    FogFalloff::Linear {
        start: near(CLEAR_VIEW.0, STORM_VIEW.0),
        end: near(CLEAR_VIEW.1, STORM_VIEW.1),
    }
}

/// The colour of the air: that of the hour, but paler with more snow in it.
fn air(hour: Hour, storm: f32) -> Color {
    let snowy = hour.fog.mix(&Color::srgb(0.60, 0.70, 0.84), 0.30);
    hour.fog.mix(&snowy, storm)
}

/// The blizzard comes and goes.
fn blow(
    time: Res<Time>,
    siege: Option<Single<&Siege>>,
    daylight: Res<Daylight>,
    whiteout: Single<(&MeshMaterial3d<StandardMaterial>, &mut Visibility), With<Whiteout>>,
    mut storm: ResMut<Storm>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let blows = !daylight.broke && siege.is_some_and(|siege| siege.blizzard);
    let step = time.delta_secs() / STORM_COMES_SECS;
    let wanted = if blows {
        storm.0 + step
    } else {
        storm.0 - step
    }
    .clamp(0.0, 1.0);
    let (material, mut visibility) = whiteout.into_inner();
    visibility.set_if_neq(if wanted > 0.0 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if wanted <= 0.0 && storm.0 <= 0.0 {
        return;
    }
    storm.0 = wanted;
    if let Some(mut material) = materials.get_mut(&material.0) {
        material.base_color = air(Hour::at(daylight.light), wanted).with_alpha(wanted.powf(0.7));
    }
}

fn break_of_dawn(trigger: On<Happened>, mut daylight: ResMut<Daylight>) {
    if trigger.event().0 == Happening::Dawn {
        daylight.broke = true;
    }
}

fn mesh_that_changes(positions: Vec<Vec3>, colors: Vec<[f32; 4]>, indices: Vec<u32>) -> Mesh {
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

/// Which way each corner of the dome is.
fn dome_directions() -> impl Iterator<Item = Vec3> {
    (0..=STACKS).flat_map(|stack| {
        let (height, across) = (PI * (stack as f32 / STACKS as f32 - 0.5)).sin_cos();
        (0..=SECTORS).map(move |sector| {
            let (z, x) = (TAU * sector as f32 / SECTORS as f32).sin_cos();
            Vec3::new(x * across, height, z * across)
        })
    })
}

fn dome_colors(light: f32) -> Vec<[f32; 4]> {
    let dome = Hour::at(light).dome(toward_light(light));
    dome_directions()
        .map(|direction| dome.color(direction).to_f32_array())
        .collect()
}

/// The dome seen from inside.
fn dome_mesh() -> Mesh {
    let positions = dome_directions().map(|way| way * SKY_DISTANCE).collect();
    let row = SECTORS + 1;
    let indices = (0..STACKS)
        .flat_map(|stack| (0..SECTORS).map(move |sector| stack * row + sector))
        .flat_map(|corner| {
            let above = corner + row;
            [corner, corner + 1, above, corner + 1, above + 1, above]
        })
        .collect();
    mesh_that_changes(positions, dome_colors(0.0), indices)
}

/// Small squares facing the middle, most of them faint. More of them near a band across the sky.
fn star_mesh(count: usize, seed: u64) -> Mesh {
    let mut rng = StdRng::seed_from_u64(seed);
    let band = Vec3::new(0.55, 0.62, 0.35).normalize();
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    while positions.len() < count * 4 {
        let way = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(0.03..1.0),
            rng.random_range(-1.0..1.0),
        );
        let in_reach = (0.1..1.0).contains(&way.length_squared());
        let way = way.normalize_or(Vec3::Y);
        let off_band = way.dot(band).abs();
        if !in_reach || rng.random_range(0.0..1.0) > 0.35 + 0.65 * (-off_band * 5.0).exp() {
            continue;
        }
        let shine = rng.random_range(0.0_f32..1.0).powi(4);
        let size = 0.7 + 1.5 * shine;
        let (side, up) = way.any_orthonormal_pair();
        let first = positions.len() as u32;
        for (x, y) in [(-1.0, 0.0), (0.0, -1.0), (1.0, 0.0), (0.0, 1.0)] {
            positions.push(way * SKY_DISTANCE * 0.95 + (side * x + up * y) * size);
        }
        let warm = rng.random_range(0.0..1.0);
        let tint = LinearRgba::rgb(0.75, 0.88, 1.15).mix(&LinearRgba::rgb(1.1, 0.95, 0.8), warm);
        let color = (tint * (0.35 + 2.4 * shine)).with_alpha(0.55 + 0.45 * shine);
        colors.extend([color.to_f32_array(); 4]);
        indices.extend([first, first + 2, first + 1, first, first + 3, first + 2]);
    }
    mesh_that_changes(positions, colors, indices)
}

/// Mountains all around the lake, highest behind the keep. White, for its material to tint.
fn peaks_mesh() -> Mesh {
    const AROUND: usize = 150;
    let mut rng = StdRng::seed_from_u64(0x01CE_FA11);
    let mut model = Model::default();
    for (distance, height, haze) in [(430.0, 150.0, 0.62), (300.0, 82.0, 0.30)] {
        let shifts: [f32; 4] = [0; 4].map(|_| rng.random_range(0.0..TAU));
        let crest = |turn: f32| {
            let folds = [(4.0, 0.9), (9.0, 0.8), (17.0, 0.55), (31.0, 0.32)];
            let sum: f32 = folds
                .iter()
                .zip(shifts)
                .map(|((f, a), shift)| a * (1.0 - (f * turn * 0.5 + shift).sin().abs()))
                .sum();
            // Lower towards the lake, where the sun comes up.
            let lake = (0.5 - 0.5 * turn.sin()).powi(3);
            height * (0.16 + 0.42 * sum) * (1.0 - 0.55 * lake)
        };
        let mut corners = Vec::new();
        for col in 0..=AROUND {
            let turn = (col % AROUND) as f32 / AROUND as f32 * TAU;
            let top = crest(turn);
            let column: Vec<Vec3> = [0.0_f32, 0.35, 0.68, 1.0]
                .into_iter()
                .enumerate()
                .map(|(row, share)| {
                    let sway = if (1..3).contains(&row) { 1.0 } else { 0.0 };
                    let out = distance
                        + share * height * 0.5
                        + sway * (turn * 53.0 + row as f32).sin() * height * 0.09;
                    let turn = turn + sway * 0.012 * (turn * 37.0).cos();
                    Vec3::new(
                        turn.cos() * out,
                        -8.0 + share * (top + 8.0),
                        turn.sin() * out,
                    )
                })
                .collect();
            corners.push(column);
        }
        for pair in corners.windows(2) {
            for row in 0..3 {
                let quad = [
                    pair[0][row],
                    pair[1][row],
                    pair[1][row + 1],
                    pair[0][row + 1],
                ];
                let snowy = [0.42, 0.72, 1.0][row];
                for corners in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                    let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
                    let normal = if normal.dot(corners[0]) > 0.0 {
                        -normal
                    } else {
                        normal
                    };
                    let lit = 0.5 + 0.5 * normal.normalize_or_zero().dot(TOWARD_MOON.normalize());
                    let shade = (0.28 + 0.72 * lit * lit) * snowy;
                    let color = LinearRgba::gray(shade).mix(&LinearRgba::gray(0.42), haze);
                    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::all())
                        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners.to_vec())
                        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![normal; 3])
                        .with_inserted_indices(Indices::U32(vec![0, 1, 2]));
                    model.add(mesh, color, Transform::IDENTITY);
                }
            }
        }
    }
    model.build()
}

const CURTAINS: usize = 3;
const FOLDS: usize = 72;
/// How high up each row of a curtain is, and how bright.
const CURTAIN_ROWS: [(f32, f32); 5] = [
    (0.0, 0.0),
    (0.10, 1.0),
    (0.32, 0.55),
    (0.65, 0.20),
    (1.0, 0.0),
];

/// Where curtain `index` of the aurora hangs `now`, and how it shines there.
fn curtain(index: usize, now: f32) -> (Vec<Vec3>, Vec<[f32; 4]>) {
    let shift = index as f32 * 2.1;
    let depth = 330.0 + 70.0 * index as f32;
    let base = 120.0 + 34.0 * index as f32;
    let (mut positions, mut colors) = (Vec::new(), Vec::new());
    for i in 0..=FOLDS {
        let across = i as f32 / FOLDS as f32;
        let wave = (across * 9.0 + now * 0.16 + shift).sin() * 0.55
            + (across * 21.0 - now * 0.23 + shift * 2.0).sin() * 0.25
            + (across * 47.0 + now * 0.41).sin() * 0.08;
        let turn = -PI * (0.12 + 0.76 * across) + wave * 0.09;
        let out = depth + wave * 46.0;
        // Bright and dim stretches run along it, and it fades out at both ends.
        let pulse = 0.55 + 0.45 * (across * 13.0 - now * 0.5 + shift).sin();
        let flicker = 0.80 + 0.20 * (across * 90.0 + now * 1.3).sin();
        // At the far end the sine comes out just below nothing, which has no such power.
        let ends = (across * PI).sin().max(0.0).powf(0.7);
        let height = 118.0 * (0.72 + 0.28 * (across * 17.0 + now * 0.3 + shift).sin());
        let green = LinearRgba::rgb(0.10, 0.95, 0.55);
        let violet = LinearRgba::rgb(0.50, 0.22, 0.95);
        for (up, shine) in CURTAIN_ROWS {
            positions.push(Vec3::new(
                turn.cos() * out,
                base + up * height,
                turn.sin() * out,
            ));
            let color = green.mix(&violet, (up * 1.5).min(1.0));
            colors.push(
                (color * 1.25)
                    .with_alpha(shine * pulse * flicker * ends * 0.62)
                    .to_f32_array(),
            );
        }
    }
    (positions, colors)
}

fn curtain_mesh(index: usize) -> Mesh {
    let rows = CURTAIN_ROWS.len() as u32;
    let (positions, colors) = curtain(index, 0.0);
    let indices = (0..FOLDS as u32)
        .flat_map(|fold| (0..rows - 1).map(move |row| fold * rows + row))
        .flat_map(|corner| {
            let next = corner + rows;
            [corner, next, corner + 1, next, next + 1, corner + 1]
        })
        .collect();
    mesh_that_changes(positions, colors, indices)
}

/// For what's in the sky: the colours it's given, whatever the light or the fog.
fn heavenly(color: Color, alpha_mode: AlphaMode) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        unlit: true,
        fog_enabled: false,
        cull_mode: None,
        alpha_mode,
        ..default()
    }
}

fn raise_the_sky(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let sky = || (NotShadowCaster, NoFrustumCulling, DespawnOnExit(PHASE));
    commands.spawn((
        Dome,
        Skybound { up: true },
        Mesh3d(meshes.add(dome_mesh())),
        MeshMaterial3d(materials.add(heavenly(Color::WHITE, AlphaMode::Opaque))),
        sky(),
    ));
    commands.spawn((
        Peaks,
        Skybound { up: false },
        Mesh3d(meshes.add(peaks_mesh())),
        MeshMaterial3d(materials.add(heavenly(NIGHT.peaks, AlphaMode::Opaque))),
        sky(),
    ));
    for (count, seed, shift) in [(620, 11, 0.0), (420, 12, 2.4)] {
        commands.spawn((
            Stars(shift),
            Skybound { up: true },
            Mesh3d(meshes.add(star_mesh(count, seed))),
            MeshMaterial3d(materials.add(heavenly(Color::WHITE, AlphaMode::Add))),
            sky(),
        ));
    }
    for index in 0..CURTAINS {
        commands.spawn((
            Curtain(index),
            Skybound { up: true },
            Mesh3d(meshes.add(curtain_mesh(index))),
            MeshMaterial3d(materials.add(heavenly(Color::WHITE, AlphaMode::Add))),
            sky(),
        ));
    }
    commands.spawn((
        Whiteout,
        Skybound { up: true },
        Mesh3d(meshes.add(Sphere::new(WHITEOUT_DISTANCE).mesh().uv(24, 14))),
        MeshMaterial3d(materials.add(heavenly(NIGHT.fog.with_alpha(0.0), AlphaMode::Blend))),
        Visibility::Hidden,
        sky(),
    ));
    let disc = meshes.add(Sphere::new(1.0).mesh().uv(28, 18));
    let place = |toward: Vec3, radius: f32| {
        Transform::from_translation(toward.normalize() * SKY_DISTANCE * 0.86)
            .with_scale(Vec3::splat(radius))
    };
    let moon = brighter(Color::srgb(0.86, 0.93, 1.0), 2.1);
    let sun = brighter(Color::srgb(1.0, 0.82, 0.52), 5.0);
    // Each hangs from something that stays around the camera.
    commands
        .spawn((
            Skybound { up: true },
            Transform::default(),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .with_children(|sky| {
            sky.spawn((
                Moon,
                Mesh3d(disc.clone()),
                MeshMaterial3d(materials.add(heavenly(moon, AlphaMode::Blend))),
                place(TOWARD_MOON, 17.0),
                NotShadowCaster,
                NoFrustumCulling,
            ));
            sky.spawn((
                Sun,
                Mesh3d(disc),
                MeshMaterial3d(materials.add(heavenly(sun, AlphaMode::Opaque))),
                place(TOWARD_SUN.with_y(-0.1), 24.0),
                NotShadowCaster,
                NoFrustumCulling,
            ));
        });
    commands.spawn((
        MainLight,
        sunlight(
            NIGHT.sun,
            NIGHT.sun_light,
            TOWARD_MOON * 40.0,
            shadows(12.0, 58.0),
        ),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        FillLight,
        // Off the ice, from where the light doesn't come.
        fill_light(NIGHT.fill, NIGHT.fill_light, Vec3::new(14.0, 9.0, 16.0)),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((frosty_air(), DespawnOnExit(PHASE)));
}

/// The frosty air that [`LightShafts`] show in.
fn frosty_air() -> impl Bundle {
    (
        FogVolume {
            density_factor: 0.03,
            absorption: 0.0,
            scattering: 0.3,
            scattering_asymmetry: 0.5,
            light_intensity: NIGHT.shafts,
            ..default()
        },
        Transform::from_translation(AIR.0.midpoint(AIR.1)).with_scale(AIR.1 - AIR.0),
    )
}

fn pass_the_night(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    clock: Option<Single<(&StartTick, &Night)>>,
    mut daylight: ResMut<Daylight>,
) {
    if daylight.broke {
        daylight.dawn = (daylight.dawn + time.delta_secs() / DAWN_SECS).min(1.0);
    }
    let passed = clock.map_or(0.0, |clock| {
        let (start, night) = clock.into_inner();
        night.passed(*start, timeline.tick())
    });
    daylight.light = morning(passed, daylight.dawn);
}

type MoonRow<'w> = (&'w MeshMaterial3d<StandardMaterial>, &'w mut Transform);

#[allow(clippy::too_many_arguments)]
fn paint_the_sky(
    time: Res<Time>,
    mut daylight: ResMut<Daylight>,
    dome: Single<&Mesh3d, With<Dome>>,
    peaks: Single<&MeshMaterial3d<StandardMaterial>, With<Peaks>>,
    stars: Query<(&Stars, &MeshMaterial3d<StandardMaterial>)>,
    mut moon: Single<MoonRow, (With<Moon>, Without<Sun>)>,
    mut sun: Single<&mut Transform, (With<Sun>, Without<Moon>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let light = daylight.light;
    // The stars go out early, and the moon goes down.
    let dark = (1.0 - light / 0.55).clamp(0.0, 1.0);
    let now = time.elapsed_secs();
    for (Stars(shift), material) in &stars {
        if let Some(mut material) = materials.get_mut(&material.0) {
            let twinkle = 0.82 + 0.18 * (now * 1.7 + shift).sin();
            material.base_color = Color::linear_rgba(1.0, 1.0, 1.0, dark * twinkle);
        }
    }
    let fresh = daylight
        .painted
        .is_some_and(|painted| (painted - light).abs() < REPAINT_STEP && light < 1.0);
    if fresh {
        return;
    }
    daylight.painted = Some(light);
    if let Some(mut mesh) = meshes.get_mut(&dome.0) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, dome_colors(light));
    }
    if let Some(mut material) = materials.get_mut(&peaks.0) {
        material.base_color = Hour::at(light).peaks;
    }
    let (material, place) = &mut *moon;
    if let Some(mut material) = materials.get_mut(&material.0) {
        material.base_color.set_alpha(dark.powf(0.6));
    }
    let set = TOWARD_MOON.normalize() - Vec3::Y * 0.35 * light;
    place.translation = set.normalize() * SKY_DISTANCE * 0.86;
    // The sun only clears the mountains as the dawn breaks.
    let height = (-0.10_f32).lerp(TOWARD_SUN.y, ((light - 0.45) / 0.55).clamp(0.0, 1.0));
    sun.translation = TOWARD_SUN.with_y(height).normalize() * SKY_DISTANCE * 0.86;
}

type Outdoors<'w> = (
    &'w mut DistanceFog,
    &'w mut AmbientLight,
    &'w mut Camera,
    Option<&'w mut EnvironmentMapLight>,
);

type LightRow<'w> = (&'w mut DirectionalLight, &'w mut Transform);

fn light_the_keep(
    daylight: Res<Daylight>,
    storm: Res<Storm>,
    mut cameras: Query<Outdoors, With<GameplayCamera>>,
    main: Single<LightRow, (With<MainLight>, Without<FillLight>)>,
    mut fill: Single<&mut DirectionalLight, (With<FillLight>, Without<MainLight>)>,
    mut frosty_air: Single<&mut FogVolume>,
) {
    let light = daylight.light;
    let hour = Hour::at(light);
    let (mut main, mut place) = main.into_inner();
    main.color = hour.sun;
    // Between the moon and the sun there's a moment with little of either.
    let dip = 1.0 - 0.45 * (1.0 - ((light - 0.38) / 0.28).abs()).clamp(0.0, 1.0);
    main.illuminance = hour.sun_light * dip * (1.0 - 0.55 * storm.0);
    *place =
        Transform::from_translation(toward_light(light) * 40.0).looking_at(Vec3::ZERO, Vec3::Y);
    fill.color = hour.fill;
    fill.illuminance = hour.fill_light;
    // There are no shadows in a blizzard, so no shafts either.
    frosty_air.light_intensity = hour.shafts * (1.0 - storm.0);
    for (mut fog, mut ambient, mut camera, surroundings) in &mut cameras {
        fog.color = air(hour, storm.0);
        fog.falloff = view(storm.0);
        camera.clear_color = ClearColorConfig::Custom(fog.color);
        // In high quality, the surroundings light the keep instead. They're made once, as the
        // screen goes dark for a moment while they are, and only get brighter.
        if let Some(mut surroundings) = surroundings {
            surroundings.intensity = hour.ambient_light * hour.ambient.to_linear().luminance();
        } else {
            ambient.color = hour.ambient;
            ambient.brightness = hour.ambient_light;
        }
    }
}

fn wave_the_aurora(
    time: Res<Time>,
    daylight: Res<Daylight>,
    curtains: Query<(&Curtain, &Mesh3d, &MeshMaterial3d<StandardMaterial>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let dark = (1.0 - daylight.light / 0.5).clamp(0.0, 1.0);
    for (Curtain(index), mesh, material) in &curtains {
        if let Some(mut material) = materials.get_mut(&material.0) {
            material.base_color = Color::linear_rgba(1.0, 1.0, 1.0, dark);
        }
        if dark > 0.0
            && let Some(mut mesh) = meshes.get_mut(&mesh.0)
        {
            let (positions, colors) = curtain(*index, time.elapsed_secs());
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        }
    }
}

fn stay_around_the_camera(
    camera: Single<&Transform, (With<GameplayCamera>, Without<Skybound>)>,
    mut sky: Query<(&Skybound, &mut Transform)>,
) {
    for (skybound, mut place) in &mut sky {
        let at = camera.translation;
        place.translation = if skybound.up { at } else { at.with_y(0.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_only_gets_light_late_in_the_night_and_the_dawn_does_the_rest() {
        assert!(morning(0.0, 0.0).abs() < 1e-6);
        assert!(morning(FIRST_LIGHT, 0.0).abs() < 1e-6);
        assert!((morning(1.0, 0.0) - BEFORE_DAWN).abs() < 1e-5);
        assert!((morning(1.0, 1.0) - 1.0).abs() < 1e-5);
        let mut last = 0.0;
        for i in 0..=20 {
            let light = morning(i as f32 / 20.0, 0.0);
            assert!(light >= last);
            last = light;
        }
    }

    #[test]
    fn a_blizzard_leaves_the_wall_in_sight_but_not_the_far_end_of_the_lake() {
        let far = |storm| match view(storm) {
            FogFalloff::Linear { start, end } => {
                assert!(start < end);
                end
            }
            _ => unreachable!("the fog is linear"),
        };
        assert!((far(0.0) - CLEAR_VIEW.1).abs() < 1e-3);
        assert!((far(1.0) - STORM_VIEW.1).abs() < 1e-3);
        assert!(far(1.0) < -crate::fortress::HORDE_Z);
        assert!(far(0.5) < far(0.2));
    }

    #[test]
    fn the_light_goes_from_the_moon_to_the_sun_and_never_from_below() {
        assert!(toward_light(0.0).distance(TOWARD_MOON.normalize()) < 1e-5);
        assert!(toward_light(1.0).distance(TOWARD_SUN.normalize()) < 1e-5);
        for i in 0..=20 {
            assert!(toward_light(i as f32 / 20.0).y > 0.1);
        }
    }

    #[test]
    fn a_curtain_of_the_aurora_keeps_its_number_of_corners() {
        for index in 0..CURTAINS {
            let (positions, colors) = curtain(index, 12.3);
            assert_eq!(positions.len(), (FOLDS + 1) * CURTAIN_ROWS.len());
            assert_eq!(positions.len(), colors.len());
            assert!(positions.iter().all(|at| at.y > 50.0));
            assert!(
                colors
                    .iter()
                    .flatten()
                    .all(|part| (0.0..2.0).contains(part)),
                "it goes black where a colour isn't a number"
            );
        }
    }
}
