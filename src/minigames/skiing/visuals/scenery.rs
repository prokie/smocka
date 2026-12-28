//! The mountain: the snow, the forest on both sides, everything on the run, and the peaks and the
//! sky beyond. All of it is built once, from the run's [`Course`], when that arrives.
//!
//! It's drawn in pieces of [`PIECE`] metres down the slope, so only those in view cost anything.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Range;

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::FollowSkiers;
use super::props::{LoadingProps, PropAssets, Props, in_color, is_lamplight, load_props, pine_at};
use crate::camera::GameplayCamera;
use crate::display::DisplaySettings;
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::lighting::{brighter, fill_light, shadows, sunlight};
use crate::minigames::mipmaps::add_mipmaps;
use crate::minigames::model::{Model, Rounded};
use crate::minigames::skiing::PHASE;
use crate::minigames::skiing::config::{
    GATE_HALF_WIDTH, PISTE_HALF_WIDTH, POWDER_WIDTH, RAMP_HALF_WIDTH, RAMP_LENGTH, RUN_OUT,
};
use crate::minigames::skiing::slope::{Course, Gate, Obstacle, ObstacleKind, Ramp};
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::surroundings::Surroundings;
use crate::minigames::wind_sway::{WindSway, WindSwayMaterial};

/// How long each piece of the mountain is.
const PIECE: f32 = 60.0;
/// How far the mountain is drawn above the start, and below the finish.
const ABOVE: f32 = 60.0;
const BELOW: f32 = 360.0;
/// How far apart rows of the snow's corners are.
const ROW: f32 = 2.0;
/// How far from the middle of the run the corners of the groomed snow are apart.
const COLUMN: f32 = 1.3;
/// Where the corners of the snow beside it are, from the middle of the run.
const BESIDE: [f32; 11] = [
    PISTE_HALF_WIDTH,
    14.5,
    16.0,
    18.0,
    20.0,
    22.0,
    25.0,
    30.0,
    38.0,
    52.0,
    80.0,
];
/// How wide the snow's textures are.
const TEXTURE_SIZE: f32 = 4.0;
/// The same in pixels.
const TEXELS: u32 = 256;

/// How bright the sky and the haze are, as a multiple of their colours: drawing them on the screen
/// dulls them.
const SKY_BRIGHTNESS: f32 = 1.5;
const SKY_DISTANCE: f32 = 600.0;
const ZENITH: Color = Color::srgb(0.13, 0.40, 0.80);
const HORIZON: Color = Color::srgb(0.76, 0.87, 0.97);
/// How quickly the haze hides things in the distance.
const HAZE_DENSITY: f32 = 0.0047;

const TOWARD_SUN: Vec3 = Vec3::new(-0.74, 0.70, 0.20);
const SUN_COLOR: Color = Color::srgb(1.0, 0.97, 0.91);
const SUNLIGHT: f32 = 14_500.0;
const SHADE_COLOR: Color = Color::srgb(0.62, 0.76, 1.0);
const SHADE_BRIGHTNESS: f32 = 1_100.0;
/// Light off the slopes opposite the sun, which gives what's in the shade its shape.
const FILL_FROM: Vec3 = Vec3::new(0.74, 0.18, -0.25);
const FILL_ILLUMINANCE: f32 = 1_500.0;
const SHADOW_DISTANCE: f32 = 95.0;
const SHARP_SHADOW_DISTANCE: f32 = 22.0;

/// What lights the skiers from all around: the sky, the forest and the peaks, and the snow, which
/// also shines on them from below.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: ZENITH,
    horizon: HORIZON,
    walls: Color::srgb(0.48, 0.57, 0.64),
    ground: DEEP_SNOW,
    wall_height: 0.2,
    sun_glow: Color::linear_rgb(1.6, 1.5, 1.35),
    toward_sun: TOWARD_SUN,
};

const GROOMED: Color = Color::srgb(0.91, 0.945, 1.0);
const DEEP_SNOW: Color = Color::srgb(0.83, 0.90, 1.0);
const SNOW: Color = Color::srgb(0.94, 0.96, 1.0);
const PINE: Color = Color::srgb(0.13, 0.33, 0.24);
const FAR_PINE: Color = Color::srgb(0.12, 0.28, 0.25);
const BARK: Color = Color::srgb(0.34, 0.22, 0.14);
const STONE: Color = Color::srgb(0.40, 0.42, 0.47);
const WOOD: Color = Color::srgb(0.47, 0.29, 0.16);
const CUT_WOOD: Color = Color::srgb(0.82, 0.62, 0.38);
const RAMP_LIGHT: Color = Color::srgb(0.60, 0.82, 1.0);
const RAMP_DARK: Color = Color::srgb(0.22, 0.52, 0.92);
const LIP: Color = Color::srgb(1.0, 0.42, 0.06);
const LAMPLIGHT: Color = Color::srgb(1.0, 0.72, 0.30);
/// How much brighter than their colours the ends of ramps and the cabins' windows are, to glow.
const LIP_GLOW: f32 = 9.0;
const LAMPLIGHT_GLOW: f32 = 9.0;
const RED: Color = Color::srgb(0.88, 0.14, 0.16);
const BLUE: Color = Color::srgb(0.12, 0.34, 0.90);
const EDGE_POLE: Color = Color::srgb(1.0, 0.45, 0.10);
const DARK: Color = Color::srgb(0.10, 0.11, 0.15);

/// Marker on everything the mountain is made of.
#[derive(Component)]
struct Mountain;

/// Marker on the sky and the peaks, which are so far away that they stay put as the camera moves.
#[derive(Component)]
struct Sky;

/// Marker on the procedural sky dome mesh, hidden when high-quality [`Atmosphere`] draws the sky.
#[derive(Component)]
struct SkyDome;

/// Draws the mountain, its sun and its sky.
pub(super) struct SceneryPlugin;

impl Plugin for SceneryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_props);
        app.add_systems(OnExit(PHASE), forget_props);
        app.add_systems(
            Update,
            (
                build_mountain.run_if(not(any_with_component::<Mountain>)),
                sync_sky_dome_visibility,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            keep_sky_around_camera
                .after(FollowSkiers)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

/// The light from the sky, the forest and the snow, for skiing's camera.
pub(super) fn light_from_all_around() -> impl Bundle {
    (
        AmbientLight {
            color: SHADE_COLOR,
            brightness: SHADE_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
    )
}

/// The sun.
pub(super) fn sun() -> impl Bundle {
    sunlight(
        SUN_COLOR,
        SUNLIGHT,
        TOWARD_SUN,
        shadows(SHARP_SHADOW_DISTANCE, SHADOW_DISTANCE),
    )
}

/// Light off the slopes opposite the [`sun`].
pub(super) fn light_from_opposite() -> impl Bundle {
    fill_light(SHADE_COLOR, FILL_ILLUMINANCE, FILL_FROM)
}

/// The snow on the run.
pub(super) fn groomed_snow(texture: Option<Handle<Image>>) -> SurfaceGrainMaterial {
    SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color_texture: texture,
            perceptual_roughness: 0.42,
            reflectance: 0.55,
            clearcoat: 0.28,
            clearcoat_perceptual_roughness: 0.30,
            ..default()
        },
        extension: SurfaceGrain::snow(),
    }
}

/// The snow beside it.
pub(super) fn deep_snow(texture: Option<Handle<Image>>) -> SurfaceGrainMaterial {
    SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color_texture: texture,
            perceptual_roughness: 0.78,
            reflectance: 0.30,
            ..default()
        },
        extension: SurfaceGrain::snow(),
    }
}

/// For what's on the mountain, which has its colours at its corners.
pub(super) fn painted() -> StandardMaterial {
    StandardMaterial {
        perceptual_roughness: 0.85,
        reflectance: 0.2,
        ..default()
    }
}

/// The same for what sways in the wind.
pub(super) fn swaying() -> WindSwayMaterial {
    WindSwayMaterial {
        base: painted(),
        extension: WindSway::pine(),
    }
}

/// For the sky and the peaks.
pub(super) fn sky() -> StandardMaterial {
    StandardMaterial {
        unlit: true,
        fog_enabled: false,
        ..default()
    }
}

/// The haze everything fades into in the distance: the sky's colour at the horizon.
pub(super) fn haze() -> DistanceFog {
    DistanceFog {
        color: horizon_light().into(),
        falloff: FogFalloff::ExponentialSquared {
            density: HAZE_DENSITY,
        },
        ..default()
    }
}

fn horizon_light() -> LinearRgba {
    // Multiplying a colour also multiplies its alpha, which is how much the haze can hide.
    (HORIZON.to_linear() * SKY_BRIGHTNESS).with_alpha(1.0)
}

fn forget_props(mut commands: Commands) {
    commands.remove_resource::<LoadingProps>();
}

/// Build the mountain once the [`Course`] is known, immediately on the host, and on a joiner as
/// soon as the run arrives, and the [`Props`] on it have loaded.
#[allow(clippy::too_many_arguments)]
fn build_mountain(
    course: Option<Single<&Course>>,
    prop_assets: PropAssets,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut wind_materials: ResMut<Assets<WindSwayMaterial>>,
    mut effects: ResMut<EffectMaterials>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(course) = course else {
        return;
    };
    let Some(props) = prop_assets.props(&meshes) else {
        return;
    };
    let course: &Course = &course;
    let mut rng = StdRng::seed_from_u64(course.slope().seed ^ 0x5eed);

    let groomed_texture = images.add(groomed_texture(&mut rng));
    let groomed = grain_materials.add(groomed_snow(Some(groomed_texture)));
    let deep_texture = images.add(deep_texture(&mut rng));
    let deep = grain_materials.add(deep_snow(Some(deep_texture)));
    let painted = materials.add(painted());
    let swaying = wind_materials.add(swaying());

    let on_piste: Vec<f32> = {
        let columns = (PISTE_HALF_WIDTH / COLUMN).round() as i32;
        (-columns..=columns)
            .map(|column| column as f32 * COLUMN)
            .collect()
    };
    let right: Vec<f32> = BESIDE.to_vec();
    let left: Vec<f32> = BESIDE.iter().rev().map(|offset| -offset).collect();
    let (things, swaying_things, glowing) = things_on(course, &props, &mut rng);
    for (index, (things, sway_piece)) in things.into_iter().zip(swaying_things).enumerate() {
        let from = index as f32 * PIECE - ABOVE;
        let rows = from..from + PIECE;
        for (offsets, material) in [(&on_piste, &groomed), (&left, &deep), (&right, &deep)] {
            commands.spawn((
                Mountain,
                Mesh3d(meshes.add(snow_mesh(course, rows.clone(), offsets, &mut rng))),
                MeshMaterial3d(material.clone()),
                DespawnOnExit(PHASE),
            ));
        }
        if !things.positions.is_empty() {
            commands.spawn((
                Mountain,
                Mesh3d(meshes.add(things.build())),
                MeshMaterial3d(painted.clone()),
                DespawnOnExit(PHASE),
            ));
        }
        if !sway_piece.positions.is_empty() {
            commands.spawn((
                Mountain,
                Mesh3d(meshes.add(sway_piece.build())),
                MeshMaterial3d(swaying.clone()),
                DespawnOnExit(PHASE),
            ));
        }
    }

    commands.spawn((
        Mountain,
        Mesh3d(meshes.add(glowing.build())),
        // White, for the model to colour.
        MeshMaterial3d(effects.glowing(&mut materials, Color::WHITE)),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));

    commands.spawn((sun(), DespawnOnExit(PHASE)));
    commands.spawn((light_from_opposite(), DespawnOnExit(PHASE)));
    let sky = materials.add(sky());
    commands.spawn((
        Sky,
        SkyDome,
        Mesh3d(meshes.add(sky_mesh())),
        MeshMaterial3d(sky.clone()),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        Sky,
        Mesh3d(meshes.add(peaks(&mut rng).build())),
        MeshMaterial3d(sky),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));
}

fn sync_sky_dome_visibility(
    display: Option<Res<DisplaySettings>>,
    mut domes: Query<&mut Visibility, With<SkyDome>>,
) {
    let wanted = if display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality
    {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut domes {
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

fn keep_sky_around_camera(
    camera: Single<&Transform, (With<GameplayCamera>, Without<Sky>)>,
    mut sky: Query<&mut Transform, With<Sky>>,
) {
    for mut transform in &mut sky {
        transform.translation = camera.translation;
    }
}

/// The snow between two places down the slope, with corners `offsets` from the middle of the run.
pub(super) fn snow_mesh(
    course: &Course,
    rows: Range<f32>,
    offsets: &[f32],
    rng: &mut StdRng,
) -> Mesh {
    const NEAR: f32 = 0.25;
    let count = ((rows.end - rows.start) / ROW).round() as u32;
    let width = offsets.len() as u32;
    let (mut positions, mut normals, mut uvs, mut colors) = (vec![], vec![], vec![], vec![]);
    for row in 0..=count {
        let down = rows.start + row as f32 * ROW;
        let middle = course.middle(down);
        for &offset in offsets {
            let x = middle + offset;
            positions.push(Vec3::new(x, course.snow(x, down), -down));
            let across = course.snow(x + NEAR, down) - course.snow(x - NEAR, down);
            let along = course.snow(x, down + NEAR) - course.snow(x, down - NEAR);
            normals.push(Vec3::new(-across, 2.0 * NEAR, along).normalize());
            uvs.push(Vec2::new(offset, down) / TEXTURE_SIZE);
            // The two kinds of snow meet at the edge, and pieces meet at their ends, so corners
            // there can't vary.
            let edge = offset.abs() - PISTE_HALF_WIDTH;
            let inside = row > 0 && row < count && edge.abs() > 0.1;
            let vary = if inside {
                rng.random_range(0.965..1.0)
            } else {
                0.985
            };
            let forest = ((offset.abs() - 17.0) / 12.0).clamp(0.0, 1.0);
            let color = if offsets.len() == BESIDE.len() {
                DEEP_SNOW
            } else {
                GROOMED
            };
            let light = vary * (1.0 - 0.22 * forest);
            colors.push((color.to_linear() * light).with_alpha(1.0).to_f32_array());
        }
    }
    let indices = (0..count)
        .flat_map(|row| (0..width - 1).map(move |column| row * width + column))
        .flat_map(|corner| {
            let below = corner + width;
            [corner, corner + 1, below, corner + 1, below + 1, below]
        })
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

/// A texture that repeats, as bright as `light` says at each pixel, from 0 to 1.
fn texture(light: impl Fn(u32, u32) -> f32) -> Image {
    let data = (0..TEXELS)
        .flat_map(|y| (0..TEXELS).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let light = light(x, y).clamp(0.0, 1.0);
            // The darker, the bluer.
            let blue = light + (1.0 - light) * 0.45;
            [light, light + (1.0 - light) * 0.15, blue, 1.0].map(|c| (c * 255.0).round() as u8)
        })
        .collect();
    let mut image = Image::new(
        Extent3d {
            width: TEXELS,
            height: TEXELS,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    add_mipmaps(&mut image);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        anisotropy_clamp: 8,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// Smooth random bumps from 0 to 1, `cells` to a side, that repeat without a seam.
fn bumps(rng: &mut StdRng, cells: usize) -> impl Fn(u32, u32) -> f32 + use<> {
    let heights: Vec<f32> = (0..cells * cells)
        .map(|_| rng.random_range(0.0..1.0))
        .collect();
    move |x, y| {
        let at = |texel: u32| {
            let place = texel as f32 / TEXELS as f32 * cells as f32;
            let part = place.fract();
            (place as usize, part * part * (3.0 - 2.0 * part))
        };
        let ((column, right), (row, down)) = (at(x), at(y));
        let height = |x: usize, y: usize| heights[(y % cells) * cells + x % cells];
        let near = height(column, row).lerp(height(column + 1, row), right);
        let far = height(column, row + 1).lerp(height(column + 1, row + 1), right);
        near.lerp(far, down)
    }
}

/// Snow rolled into fine grooves down the slope, as piste machines leave it.
fn groomed_texture(rng: &mut StdRng) -> Image {
    /// How many grooves there are across it.
    const GROOVES: f32 = 20.0;
    let (rough, fine) = (bumps(rng, 8), bumps(rng, 64));
    texture(move |x, y| {
        let groove = (x as f32 / TEXELS as f32 * GROOVES * TAU).sin() * 0.5 + 0.5;
        0.89 + 0.05 * groove + 0.04 * rough(x, y) + 0.02 * fine(x, y)
    })
}

/// Untouched snow, blown into soft bumps.
fn deep_texture(rng: &mut StdRng) -> Image {
    let (soft, rough, fine) = (bumps(rng, 4), bumps(rng, 12), bumps(rng, 80));
    texture(move |x, y| 0.84 + 0.08 * soft(x, y) + 0.06 * rough(x, y) + 0.02 * fine(x, y))
}

/// What's on each piece of the mountain, split into static props, wind-swaying pines/gates, and
/// everything on it that glows.
fn things_on(course: &Course, props: &Props, rng: &mut StdRng) -> (Vec<Model>, Vec<Model>, Model) {
    let mut glowing = Model::default();
    let pieces = ((ABOVE + course.length() + BELOW) / PIECE).ceil() as usize;
    let mut things = vec![Model::default(); pieces];
    let mut swaying = vec![Model::default(); pieces];
    let mut add = |down: f32, thing: Model| {
        let piece = ((down + ABOVE) / PIECE).max(0.0) as usize;
        things[piece.min(pieces - 1)].append(thing);
    };
    let mut add_swaying = |down: f32, thing: Model| {
        let piece = ((down + ABOVE) / PIECE).max(0.0) as usize;
        swaying[piece.min(pieces - 1)].append(thing);
    };
    for obstacle in course.obstacles() {
        let model = obstacle_model(course, props, *obstacle, rng);
        if obstacle.kind == ObstacleKind::Tree {
            add_swaying(obstacle.down, model);
        } else {
            add(obstacle.down, model);
        }
    }
    for (index, gate) in course.gates().iter().enumerate() {
        let color = if index % 2 == 0 { RED } else { BLUE };
        add_swaying(gate.down, gate_model(course, props, *gate, color));
    }
    for ramp in course.ramps() {
        add(ramp.down, ramp_model(course, *ramp, &mut glowing));
    }
    let end = course.length() + BELOW - 1.0;

    // The forest beyond where anyone can ski.
    let mut down = 1.0 - ABOVE;
    while down < end {
        for side in [-1.0, 1.0] {
            for reach in [0.0, 12.0, 27.0] {
                let down = down + rng.random_range(-2.0..2.0);
                let out = PISTE_HALF_WIDTH + POWDER_WIDTH + 2.0 + reach;
                let x = course.middle(down) + side * (out + rng.random_range(0.0..12.0));
                let place = Vec3::new(x, course.snow(x, down) - 0.2, -down);
                let height = rng.random_range(8.0..14.0);
                let mut tree = Model::default();
                add_tree(
                    &mut tree,
                    props,
                    rng,
                    place,
                    height,
                    height * 0.17,
                    FAR_PINE,
                );
                add_swaying(down, tree);
            }
        }
        down += 4.5;
    }

    // Poles along both edges of the run.
    let mut down = -30.0;
    while down < course.length() + RUN_OUT {
        for side in [-1.0, 1.0] {
            let x = course.middle(down) + side * (PISTE_HALF_WIDTH + 0.3);
            let foot = Vec3::new(x, course.snow(x, down), -down);
            let mut pole = Model::default();
            pole.add_stick(foot, foot + Vec3::Y * 1.0, 0.045, DARK);
            pole.add_stick(foot + Vec3::Y * 0.7, foot + Vec3::Y * 1.25, 0.06, EDGE_POLE);
            add(down, pole);
        }
        down += 12.0;
    }

    // Taller amber crest markers on both edges at every humpback crest so players spot launches early.
    let crest_glow = brighter(LAMPLIGHT, 4.5);
    for hump in course.humpbacks() {
        let down = hump.crest();
        for side in [-1.0, 1.0] {
            let x = course.middle(down) + side * (PISTE_HALF_WIDTH + 0.35);
            let foot = Vec3::new(x, course.snow(x, down), -down);
            let mut pole = Model::default();
            pole.add_stick(foot, foot + Vec3::Y * 1.9, 0.065, DARK);
            pole.add_stick(foot + Vec3::Y * 1.2, foot + Vec3::Y * 2.15, 0.09, LIP);
            add(down, pole);
            glowing.add_stick(
                foot + Vec3::Y * 2.15,
                foot + Vec3::Y * 2.45,
                0.11,
                crest_glow,
            );
        }
    }

    add(0.0, start_model(course));
    add(course.length(), finish_model(course));
    for (side, past) in [(-1.0, 20.0), (1.0, 27.0)] {
        let down = course.length() + past;
        let x = course.middle(down) + side * (PISTE_HALF_WIDTH + 9.0);
        let place = Vec3::new(x, course.snow(x, down), -down);
        add(down, cabin(props, place, side, &mut glowing));
    }
    for (side, past) in [(1.0, 10.0), (1.0, 14.0), (-1.0, 9.0), (-1.0, 46.0)] {
        let down = course.length() + past;
        let x = course.middle(down) + side * (PISTE_HALF_WIDTH + 2.2);
        let place = Vec3::new(x, course.snow(x, down), -down);
        add(down, snowman(place, -side * 0.8));
    }
    (things, swaying, glowing)
}

fn obstacle_model(course: &Course, props: &Props, obstacle: Obstacle, rng: &mut StdRng) -> Model {
    let Obstacle { x, down, scale, .. } = obstacle;
    let place = Vec3::new(x, course.snow(x, down), -down);
    let mut model = Model::default();
    match obstacle.kind {
        ObstacleKind::Tree => {
            let sunk = place - Vec3::Y * 0.15;
            add_tree(
                &mut model,
                props,
                rng,
                sunk,
                6.2 * scale,
                1.25 * scale,
                PINE,
            );
        }
        ObstacleKind::Rock => {
            let turned = Quat::from_rotation_y(rng.random_range(0.0..TAU));
            let radius = obstacle.radius();
            if let Some(rock) = &props.rock {
                let at = Transform {
                    translation: place,
                    rotation: turned,
                    scale: Vec3::new(radius, obstacle.height(), radius),
                };
                let light = rng.random_range(0.9..1.1);
                rock.add_to(&mut model, at, |_, color| Some(color * light));
                return model;
            }
            for (color, up, size) in [
                (STONE, 0.05, Vec3::new(1.0, 0.95, 1.0)),
                (SNOW, 0.34, Vec3::new(0.8, 0.70, 0.8)),
            ] {
                let color = color.to_linear() * rng.random_range(0.9..1.1);
                model.add_flat(
                    Sphere::new(1.0).mesh().uv(8, 5),
                    color,
                    Transform {
                        translation: place + Vec3::Y * up * radius,
                        rotation: turned,
                        scale: size * Vec3::new(radius, obstacle.height(), radius),
                    },
                );
            }
        }
        ObstacleKind::Log => {
            let (radius, half) = (obstacle.radius(), obstacle.half_length());
            let ends = [-half, half].map(|side| {
                let x = x + side;
                Vec3::new(x, course.snow(x, down) + radius * 0.75, -down)
            });
            model.add_stick(ends[0], ends[1], radius, WOOD);
            let past = (ends[1] - ends[0]).normalize() * 0.02;
            model.add_stick(ends[0] - past, ends[1] + past, radius * 0.8, CUT_WOOD);
            // Snow lies along the top of most of it.
            let up = Vec3::Y * radius * 0.45;
            let (from, to) = (ends[0].lerp(ends[1], 0.12), ends[0].lerp(ends[1], 0.83));
            model.add_stick(from + up, to + up, radius * 0.72, SNOW);
            for branch in [-0.45, 0.35] {
                let foot = ends[0].lerp(ends[1], 0.5 + branch);
                let tip = foot + Vec3::new(branch * 0.5, radius * 2.3, 0.1);
                model.add_stick(foot, tip, radius * 0.22, WOOD);
            }
        }
    }
    model
}

/// A pine with snow on every layer.
fn add_tree(
    model: &mut Model,
    props: &Props,
    rng: &mut StdRng,
    place: Vec3,
    height: f32,
    width: f32,
    color: Color,
) {
    let color = color.to_linear() * rng.random_range(0.8..1.2);
    let turned = Quat::from_rotation_y(rng.random_range(0.0..TAU));
    let mut tree = Model::default();
    if let Some(pine) = &props.pine {
        let at = pine_at(place, turned, height, width);
        pine.add_to(&mut tree, at, |material, own| {
            Some(if material == "Foliage" { color } else { own })
        });
        tree.shade(place.y, place.y + height * 0.75);
        model.append(tree);
        return;
    }
    let up = |share: f32| place + Vec3::Y * height * share;
    tree.add_stick(place, up(0.4), height * 0.028, BARK);
    for (bottom, tall, wide) in [(0.14, 0.44, 1.0), (0.38, 0.38, 0.78), (0.62, 0.38, 0.52)] {
        let (tall, wide) = (height * tall, width * wide);
        // The snow is the same cone's top part, just outside it.
        for (part, color, out) in [(1.0, color, 0.0), (0.62, SNOW.to_linear(), 0.05)] {
            let cone = Cone::new(wide * part, tall * part).mesh().resolution(8);
            let middle = up(bottom) + Vec3::Y * (tall * (1.0 - part / 2.0) + out);
            tree.add(
                cone,
                color,
                Transform::from_translation(middle).with_rotation(turned),
            );
        }
    }
    tree.shade(place.y, place.y + height * 0.75);
    model.append(tree);
}

/// Two flags with a line painted on the snow between them, and arrows down the slope to it.
fn gate_model(course: &Course, props: &Props, gate: Gate, color: Color) -> Model {
    let mut model = Model::default();
    for side in [-1.0, 1.0] {
        let [inner, outer] = [GATE_HALF_WIDTH, GATE_HALF_WIDTH + 1.15].map(|out| {
            let x = gate.x + side * out;
            Vec3::new(x, course.snow(x, gate.down), -gate.down)
        });
        if let Some(flag) = &props.gate_flag {
            let at = Transform::from_translation(inner.midpoint(outer));
            flag.add_to(&mut model, at, in_color(color));
            continue;
        }
        let top = Vec3::Y * 2.1;
        for foot in [inner, outer] {
            model.add_stick(foot, foot + top, 0.05, color);
        }
        let middle = (inner + outer) / 2.0 + Vec3::Y * 1.5;
        let width = (outer - inner).with_y(0.0).length();
        model.add(
            Cuboid::new(width, 0.95, 0.04),
            color,
            Transform::from_translation(middle),
        );
        model.add(
            Cuboid::new(width, 0.22, 0.05),
            SNOW,
            Transform::from_translation(middle),
        );
    }
    let half = GATE_HALF_WIDTH;
    add_paint(&mut model, course, color, |across, along| {
        let x = gate.x + across.lerp(-half, half);
        (x, gate.down + along.lerp(-0.25, 0.25))
    });
    // Arrows: each half of one is a band slanting down towards its middle.
    for before in [4.6, 3.0, 1.4] {
        for side in [-1.0, 1.0] {
            add_paint(&mut model, course, color, |across, along| {
                let out = if side > 0.0 { across } else { 1.0 - across };
                let x = gate.x + side * out * 1.1;
                (x, gate.down - before - out * 0.9 + along * 0.5)
            });
        }
    }
    model
}

/// Paint on the snow: `at` says where (x, down) each part of it goes, from 0 to 1 across (to the
/// right) and along (down the slope).
fn add_paint(
    model: &mut Model,
    course: &Course,
    color: Color,
    at: impl Fn(f32, f32) -> (f32, f32),
) {
    const PIECES: u32 = 6;
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD,
    );
    let positions: Vec<Vec3> = (0..=PIECES)
        .flat_map(|piece| [(piece, 0.0), (piece, 1.0)])
        .map(|(piece, along)| {
            let (x, down) = at(piece as f32 / PIECES as f32, along);
            Vec3::new(x, course.snow(x, down) + 0.04, -down)
        })
        .collect();
    let indices = (0..PIECES)
        .map(|piece| piece * 2)
        .flat_map(|corner| {
            let [below, right] = [corner + 1, corner + 2];
            [corner, right, below, below, right, right + 1]
        })
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![Vec3::Y; positions.len()]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_indices(Indices::U32(indices));
    model.add(mesh, color, Transform::IDENTITY);
}

/// A wedge of snow in stripes, with a `glowing` lip.
fn ramp_model(course: &Course, ramp: Ramp, glowing: &mut Model) -> Model {
    const STRIPES: u32 = 7;
    const ACROSS: [f32; 6] = [-1.0, -0.79, -0.3, 0.3, 0.79, 1.0];
    let mut model = Model::default();
    let corner = |across: f32, along: f32| {
        let (x, down) = (
            ramp.x + across * RAMP_HALF_WIDTH,
            ramp.down + along * RAMP_LENGTH,
        );
        Vec3::new(x, course.snow(x, down) + ramp.height(x, down) + 0.02, -down)
    };
    let mut add = |rings: &[Vec<Vec3>], color: Color| {
        let width = rings[0].len() as u32;
        let indices = (0..rings.len() as u32 - 1)
            .flat_map(|row| (0..width - 1).map(move |column| row * width + column))
            .flat_map(|corner| {
                let below = corner + width;
                [corner, corner + 1, below, corner + 1, below + 1, below]
            })
            .collect();
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, rings.concat())
        .with_inserted_indices(Indices::U32(indices));
        model.add_flat(mesh, color, Transform::IDENTITY);
    };
    for stripe in 0..STRIPES {
        let ends = [stripe, stripe + 1].map(|end| end as f32 / STRIPES as f32);
        // `Ramp::height` is 0 past the lip, which rounding may put the last corners.
        let rows = ends.map(|along| ACROSS.map(|x| corner(x, along.min(0.9999))).to_vec());
        let color = if stripe % 2 == 0 {
            RAMP_LIGHT
        } else {
            RAMP_DARK
        };
        add(&rows, color);
    }
    // The drop at its end.
    let top = ACROSS.map(|x| corner(x, 0.9999)).to_vec();
    let bottom = ACROSS.map(|x| corner(x, 1.0001)).to_vec();
    add(&[top, bottom], RAMP_DARK);
    let lip = [-0.79, 0.79].map(|x| corner(x, 0.985) + Vec3::Y * 0.03);
    glowing.add_stick(lip[0], lip[1], 0.07, brighter(LIP, LIP_GLOW));
    model
}

/// A line to start from, between flags.
fn start_model(course: &Course) -> Model {
    let mut model = Model::default();
    let half = PISTE_HALF_WIDTH - 1.5;
    for (color, ahead) in [(RED, 0.55), (DARK, 0.95)] {
        for piece in 0..8 {
            add_paint(&mut model, course, color, |across, along| {
                let x = -half + (piece as f32 + across) * half / 4.0;
                (x, ahead + along * 0.25)
            });
        }
    }
    for side in [-1.0, 1.0] {
        let x = side * (half + 0.4);
        let foot = Vec3::new(x, course.snow(x, 0.7), -0.7);
        model.add_stick(foot, foot + Vec3::Y * 3.6, 0.07, DARK);
        for (color, up) in [(RED, 2.9), (SNOW, 2.2), (RED, 1.5)] {
            model.add(
                Cuboid::new(1.3, 0.7, 0.05),
                color,
                Transform::from_translation(foot + Vec3::new(side * 0.7, up, 0.0)),
            );
        }
    }
    model
}

/// A checkered arch over a checkered line.
fn finish_model(course: &Course) -> Model {
    let mut model = Model::default();
    let down = course.length();
    let middle = course.middle(down);
    let half = PISTE_HALF_WIDTH + 0.6;
    let top = course.snow(middle, down) + 7.2;
    for side in [-1.0, 1.0] {
        let x = middle + side * half;
        let foot = course.snow(x, down) - 0.5;
        let tall = top + 1.6 - foot;
        model.add(
            Rounded::new(Vec3::new(0.55, tall / 2.0, 0.55), 0.2, 0.3),
            RED,
            Transform::from_xyz(x, foot + tall / 2.0, -down),
        );
    }
    const SQUARES: usize = 26;
    let size = 2.0 * half / SQUARES as f32;
    for square in 0..SQUARES {
        for row in 0..3 {
            let color = if (square + row) % 2 == 0 { DARK } else { SNOW };
            model.add(
                Cuboid::new(size, 0.62, 0.5),
                color,
                Transform::from_xyz(
                    middle - half + (square as f32 + 0.5) * size,
                    top + row as f32 * 0.62,
                    -down,
                ),
            );
        }
        for row in 0..3 {
            if (square + row) % 2 == 0 {
                add_paint(&mut model, course, DARK, |across, along| {
                    let x = middle - half + (square as f32 + across) * size;
                    (x, down + (row as f32 + along) * 0.8)
                });
            }
        }
    }
    model
}

/// A log cabin with snow on its roof, its door and its `glowing` windows towards the run. `side` is
/// which side it's on.
fn cabin(props: &Props, place: Vec3, side: f32, glowing: &mut Model) -> Model {
    let mut model = Model::default();
    if let Some(cabin) = &props.cabin {
        // Its door is on the right.
        let turned = Quat::from_rotation_y(if side > 0.0 { PI } else { 0.0 });
        let at = Transform::from_translation(place).with_rotation(turned);
        cabin.add_to(&mut model, at, |material, color| {
            (!is_lamplight(material)).then_some(color)
        });
        let light = brighter(LAMPLIGHT, LAMPLIGHT_GLOW).to_linear();
        cabin.add_to(glowing, at, |material, _| {
            is_lamplight(material).then_some(light)
        });
        return model;
    }
    let at = |x: f32, y: f32, z: f32| Transform::from_translation(place + Vec3::new(x, y, z));
    let facing = -side;
    model.add(Cuboid::new(5.0, 5.4, 6.6), WOOD, at(0.0, 0.9, 0.0));
    for log in 0..5 {
        let up = 0.55 + log as f32 * 0.62;
        for end in [-3.32, 3.32] {
            let from = place + Vec3::new(-2.8, up, end);
            model.add_stick(from, from + Vec3::X * 5.6, 0.2, WOOD);
        }
    }
    model.add(
        Cuboid::new(0.1, 2.0, 1.1),
        CUT_WOOD,
        at(facing * 2.52, 1.4, 0.0),
    );
    for window in [-2.0, 2.0] {
        glowing.add(
            Cuboid::new(0.1, 0.9, 1.0),
            brighter(LAMPLIGHT, LAMPLIGHT_GLOW),
            at(facing * 2.52, 1.9, window),
        );
    }
    for slope in [-1.0, 1.0] {
        for (color, up, thick) in [(BARK, 0.0, 0.2), (SNOW, 0.26, 0.42)] {
            let roof = at(slope * 1.65, 4.45 + up, 0.0)
                .with_rotation(Quat::from_rotation_z(-slope * 0.62));
            model.add(
                Rounded::new(Vec3::new(2.3, thick / 2.0 + 0.05, 4.0), 0.3, 0.15),
                color,
                roof,
            );
        }
    }
    model.add(Cuboid::new(0.8, 2.2, 0.8), STONE, at(-0.9, 5.4, -1.8));
    model.add(Cuboid::new(0.95, 0.25, 0.95), SNOW, at(-0.9, 6.55, -1.8));
    model
}

/// A snowman turned `turn` from looking up the slope.
fn snowman(place: Vec3, turn: f32) -> Model {
    let mut model = Model::default();
    let turned = Quat::from_rotation_y(turn);
    let ball = |radius: f32| Rounded::ball(Vec3::splat(radius));
    for (up, radius) in [(0.5, 0.62), (1.32, 0.45), (1.98, 0.31)] {
        model.add(
            ball(radius),
            SNOW,
            Transform::from_translation(place + Vec3::Y * up),
        );
    }
    let at = |x: f32, y: f32, z: f32| place + turned * Vec3::new(x, y, z);
    for (x, y, z) in [
        (-0.11, 2.07, 0.27),
        (0.11, 2.07, 0.27),
        (0.0, 1.45, 0.43),
        (0.0, 1.2, 0.43),
    ] {
        model.add(ball(0.045), DARK, Transform::from_translation(at(x, y, z)));
    }
    model.add(
        Cone::new(0.06, 0.42).mesh().resolution(8),
        EDGE_POLE,
        Transform::from_translation(at(0.0, 1.98, 0.45))
            .with_rotation(turned * Quat::from_rotation_x(FRAC_PI_2)),
    );
    for side in [-1.0, 1.0] {
        model.add_stick(
            at(side * 0.4, 1.4, 0.0),
            at(side * 1.05, 1.8, 0.1),
            0.03,
            BARK,
        );
    }
    model.add(
        Torus::new(0.2, 0.36),
        RED,
        Transform::from_translation(at(0.0, 1.7, 0.0)),
    );
    model
}

/// Two ranges of snowy mountains all round the horizon, lit by the sun, their feet lost in the haze
/// of the valleys below.
fn peaks(rng: &mut StdRng) -> Model {
    /// How many pieces each range is made of, around and from its feet to its crest.
    const AROUND: usize = 150;
    const UP: usize = 7;
    const FEET: f32 = -170.0;
    let mut model = Model::default();
    for (distance, height, haziness) in [(560.0, 135.0, 0.40), (410.0, 58.0, 0.22)] {
        // Sharp crests: waves folded where they cross zero.
        let folds: Vec<(f32, f32, f32)> = [(3, 0.8), (7, 1.0), (13, 0.75), (23, 0.45), (41, 0.25)]
            .map(|(times, tall)| (times as f32, tall, rng.random_range(0.0..TAU)))
            .to_vec();
        let whole: f32 = folds.iter().map(|(_, tall, _)| tall).sum();
        let crest = |turn: f32| {
            let share: f32 = folds
                .iter()
                .map(|(times, tall, shift)| tall * (1.0 - (times * turn / 2.0 + shift).sin().abs()))
                .sum();
            // `times / 2` waves folded: as many crests as `times`, meeting where they started.
            height * (0.12 + 1.5 * share / whole)
        };
        let corners: Vec<Vec<Vec3>> = (0..AROUND)
            .map(|column| {
                let turn = column as f32 / AROUND as f32 * TAU;
                let top = crest(turn);
                (0..=UP)
                    .map(|row| {
                        let share = row as f32 / UP as f32;
                        let rough = if row == UP { 0.0 } else { 1.0 };
                        let turn = turn + rough * rng.random_range(-0.014..0.014);
                        let out = distance
                            + share * height * 1.1
                            + rough * rng.random_range(-0.13..0.13) * height;
                        let up = FEET.lerp(top, share.powf(0.8));
                        Vec3::new(turn.cos() * out, up, turn.sin() * out)
                    })
                    .collect()
            })
            .collect();
        let (mut snow, mut rock) = (Vec::new(), Vec::new());
        for column in 0..AROUND {
            let [left, right] = [column, (column + 1) % AROUND].map(|column| &corners[column]);
            for row in 0..UP {
                for face in [
                    [left[row], right[row], left[row + 1]],
                    [right[row], right[row + 1], left[row + 1]],
                ] {
                    let normal = (face[1] - face[0])
                        .cross(face[2] - face[0])
                        .normalize_or(Vec3::Y);
                    // Too steep for snow to stay on, here and there.
                    let bare = normal.y < rng.random_range(0.22..0.42);
                    if bare { &mut rock } else { &mut snow }.extend(face);
                }
            }
        }
        for (faces, color) in [(snow, SNOW), (rock, STONE)] {
            let corners = faces.len() as u32;
            let mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::MAIN_WORLD,
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, faces)
            .with_inserted_indices(Indices::U32((0..corners).collect()));
            let mut range = Model::default();
            range.add_flat(mesh, color, Transform::IDENTITY);
            range.light(|normal| {
                let sun = normal.dot(TOWARD_SUN.normalize()).max(0.0);
                let light = SHADE_COLOR.to_linear() * 0.42 + SUN_COLOR.to_linear() * sun * 1.15;
                light * SKY_BRIGHTNESS
            });
            range.fade_to(horizon_light(), |at| {
                let clear = ((at.y + 75.0) / (height + 75.0)).clamp(0.0, 1.0);
                1.0_f32.lerp(haziness, clear)
            });
            model.append(range);
        }
    }
    model
}

/// The colour of the sky towards `direction` (of length 1).
fn sky_color(direction: Vec3) -> LinearRgba {
    let up = direction.y.max(0.0).powf(0.6);
    let near_sun = direction.dot(TOWARD_SUN.normalize()).max(0.0);
    let glow = 0.25 * near_sun.powi(8) + 0.6 * near_sun.powi(200);
    let sky = HORIZON.to_linear().mix(&ZENITH.to_linear(), up);
    let light = sky.mix(&SUN_COLOR.to_linear(), glow) * SKY_BRIGHTNESS;
    light.with_alpha(1.0)
}

/// A ball around the camera, seen from the inside, coloured at its corners.
fn sky_mesh() -> Mesh {
    const SECTORS: u32 = 48;
    const STACKS: u32 = 32;
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for stack in 0..=STACKS {
        let (height, across) = (PI * (stack as f32 / STACKS as f32 - 0.5)).sin_cos();
        for sector in 0..=SECTORS {
            let (z, x) = (TAU * sector as f32 / SECTORS as f32).sin_cos();
            let direction = Vec3::new(x * across, height, z * across);
            positions.push(direction * SKY_DISTANCE);
            colors.push(sky_color(direction).to_f32_array());
        }
    }
    let row = SECTORS + 1;
    let indices = (0..STACKS)
        .flat_map(|stack| (0..SECTORS).map(move |sector| stack * row + sector))
        .flat_map(|corner| {
            let above = corner + row;
            [corner, corner + 1, above, corner + 1, above + 1, above]
        })
        .collect();
    let normals: Vec<Vec3> = positions.iter().map(|at| -at.normalize()).collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::super::props::Props;
    use super::super::props::tests::load_real_props;
    use super::{PIECE, haze, sky_color, things_on};
    use crate::minigames::skiing::config::{Obstacles, RunLength};
    use crate::minigames::skiing::slope::{Course, Slope};

    #[test]
    fn everything_is_on_the_piece_of_the_mountain_it_stands_on() {
        let course = Course::new(Slope {
            seed: 5,
            length: RunLength::Long,
            obstacles: Obstacles::Many,
            avalanche: true,
        });
        // Built in code, and with the Blender models.
        for props in [Props::default(), load_real_props()] {
            let (static_pieces, swaying_pieces, _) =
                things_on(&course, &props, &mut StdRng::seed_from_u64(1));
            for (index, (static_piece, swaying_piece)) in
                static_pieces.iter().zip(&swaying_pieces).enumerate()
            {
                assert!(
                    !static_piece.positions.is_empty() || !swaying_piece.positions.is_empty(),
                    "nothing on piece {index}"
                );
                let down = |corner: &Vec3| -corner.z;
                let first = static_piece
                    .positions
                    .iter()
                    .chain(&swaying_piece.positions)
                    .map(down)
                    .fold(f32::MAX, f32::min);
                let last = static_piece
                    .positions
                    .iter()
                    .chain(&swaying_piece.positions)
                    .map(down)
                    .fold(f32::MIN, f32::max);
                assert!(
                    last - first < PIECE + 20.0,
                    "piece {index}: {first} to {last}"
                );
            }
        }
    }

    #[test]
    fn the_haze_meets_the_sky_at_the_horizon() {
        // Away from the sun, which lights up the sky around it.
        let sky = sky_color(Vec3::new(1.0, 0.0, -1.0).normalize());
        let haze = haze().color.to_linear();
        assert!(sky.to_vec3().distance(haze.to_vec3()) < 1e-3);
    }
}
