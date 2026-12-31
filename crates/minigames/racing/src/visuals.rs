//! Local-only 3D visuals for Racing: an angled diorama of the textured track ground plane with
//! perimeter guardrails, a checkered start/finish gantry arch, trackside trees, corner tire stacks
//! and spectator grandstands, stylized 3D arcade race cars with cosmetic pitch and body roll, 3D
//! `F3` track gizmos, and the screen-space lap/position/status HUD.
//!
//! Simulation stays 2D (`Vec2`); this module maps `(x, y)` to `(x, 0, -y)` scaled by
//! [`WORLD_SCALE`] so nothing in the netcode or physics changes.

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::{WorldAsset, WorldAssetRoot};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, DisableReplicateHierarchy, LocalId};

use super::LAPS_SETTING;
use super::PHASE;
use super::RacingInput;
use super::boost_visuals::BoostVisualsPlugin;
use super::bump_visuals::BumpVisualsPlugin;
use super::camera::RacingCameraPlugin;
use super::car::{Car, CarState};
use super::checkpoint_guide::CheckpointGuidePlugin;
use super::minimap::MinimapPlugin;
use super::progress::{RaceProgress, lap_label, position_label, running_order};
use super::race::{RaceStatus, status_label};
use super::skid_marks::SkidMarksPlugin;
use super::sounds::RacingSoundsPlugin;
use super::track::{Track, TrackId};
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::gltf_models::{MaterialFinish, TeamColorTint, load_glb_scene};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::settings::PublishedSettings;
use smocka_shared::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use smocka_shared::minigames::wind_sway::{WindSway, WindSwayTarget};
use smocka_shared::players::{local_peer_id, player_color};

/// Metres per 2D world unit (20 2D units = 1.0 m).
pub(super) const WORLD_SCALE: f32 = 0.05;

const CAR_GLB_PATH: &str = "minigames/racing/car.glb";
const TREE_GLB_PATH: &str = "minigames/racing/tree.glb";
const GRANDSTAND_GLB_PATH: &str = "minigames/racing/grandstand.glb";
const TIRE_STACK_GLB_PATH: &str = "minigames/racing/tire_stack.glb";

/// Toggles [`TrackGizmos`].
const TRACK_GIZMOS_KEY: KeyCode = KeyCode::F3;
const GIZMO_Y: f32 = 0.08;
const ROAD_EDGE_GIZMO_COLOR: Color = Color::srgb(1.0, 0.9, 0.2);
const START_LINE_GIZMO_COLOR: Color = Color::srgb(1.0, 0.3, 1.0);
const CHECKPOINT_GIZMO_COLOR: Color = Color::srgb(0.3, 0.9, 1.0);
const BOOST_PAD_GIZMO_COLOR: Color = Color::srgb(1.0, 0.5, 0.1);

/// Lap counter in the top-left corner, in screen pixels.
const LAP_TEXT_SIZE: f32 = 28.0;
const LAP_TEXT_MARGIN: f32 = 16.0;
/// How long the race has left, in the middle of the screen, in screen pixels.
const STATUS_TEXT_SIZE: f32 = 72.0;

const MEADOW_COLOR: Color = Color::srgb(0.32, 0.65, 0.29);
/// For the track's picture, with fine asphalt and coarser grass, and for the meadow around it, so
/// that the grass is the same on both.
const GROUND_GRAIN: SurfaceGrain = SurfaceGrain::new(1.5, 0.08, 0.08)
    .with_relief(44.0, 0.15)
    .with_grass_relief(28.0, 0.25);
const RAIL_COLOR: Color = Color::srgb(0.76, 0.79, 0.84);
const POST_RED_COLOR: Color = Color::srgb(0.84, 0.22, 0.20);
const POST_WHITE_COLOR: Color = Color::srgb(0.95, 0.95, 0.97);
const GANTRY_DARK_COLOR: Color = Color::srgb(0.14, 0.16, 0.22);
const TRUNK_COLOR: Color = Color::srgb(0.42, 0.27, 0.16);
const FOLIAGE_COLORS: [Color; 3] = [
    Color::srgb(0.16, 0.48, 0.22),
    Color::srgb(0.20, 0.56, 0.25),
    Color::srgb(0.25, 0.60, 0.27),
];
const GRANDSTAND_BASE_COLOR: Color = Color::srgb(0.72, 0.74, 0.78);
const GRANDSTAND_ROOF_COLOR: Color = Color::srgb(0.86, 0.24, 0.22);

const CANOPY_COLOR: Color = Color::srgb(0.08, 0.10, 0.16);
const TIRE_COLOR: Color = Color::srgb(0.12, 0.12, 0.15);
const RIM_COLOR: Color = Color::srgb(0.82, 0.85, 0.90);
const HEADLIGHT_COLOR: Color = Color::srgb(1.0, 0.96, 0.76);
const TAILLIGHT_COLOR: Color = Color::srgb(1.0, 0.18, 0.16);
/// How much brighter than their colour the tail lights are, to glow.
const TAILLIGHT_GLOW: f32 = 13.0;
const SHADOW_COLOR: Color = Color::srgba(0.02, 0.03, 0.04, 0.52);

const BOOST_PITCH_RAD: f32 = 0.06;
const MAX_ROLL_RAD: f32 = 0.12;
const ROLL_PER_SLIDE: f32 = 0.0008;
const ROLL_PER_TURN_SPEED: f32 = 0.015;
const TILT_RATE: f32 = 12.0;

/// Maps a 2D simulation position to 3D diorama coordinates at height `y`.
pub(super) fn to_world(pos: Vec2, y: f32) -> Vec3 {
    Vec3::new(pos.x * WORLD_SCALE, y, -pos.y * WORLD_SCALE)
}

/// Maps a 3D diorama coordinate back to 2D simulation coordinates.
pub(super) fn from_world(pos: Vec3) -> Vec2 {
    Vec2::new(pos.x / WORLD_SCALE, -pos.z / WORLD_SCALE)
}

/// Converts a 2D anticlockwise heading (`0` = `+x`) to a 3D Y-axis rotation.
pub(super) fn car_rotation(heading: f32) -> Quat {
    Quat::from_rotation_y(heading)
}

/// Lies a flat 2D primitive mesh (such as `Circle` or `Annulus`) flat on the XZ floor.
pub(super) fn flat_on_floor() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// Marker on the spawned 3D track root so [`spawn_track`] runs once the [`TrackId`] arrives.
#[derive(Component)]
pub struct TrackWorld;

/// Shows the lap this player's car is on.
#[derive(Component)]
pub struct LapText;

/// Shows where this player's car is in the running order, e.g. "2nd / 4".
#[derive(Component)]
pub struct PositionText;

/// Shows how long until the race ends, once someone has finished.
#[derive(Component)]
pub struct StatusText;

/// Whether to draw the track's road edges, start line, checkpoints and boost pads in 3D, to check
/// the art lines up with the simulation.
#[derive(Resource, Debug, Default)]
pub struct TrackGizmos(pub bool);

/// Procedural fallback meshes and materials for cars when `car.glb` isn't present.
struct ProceduralCarAssets {
    body: Handle<Mesh>,
    nose: Handle<Mesh>,
    stripe: Handle<Mesh>,
    canopy: Handle<Mesh>,
    spoiler_wing: Handle<Mesh>,
    spoiler_strut: Handle<Mesh>,
    wheel: Handle<Mesh>,
    rim: Handle<Mesh>,
    light: Handle<Mesh>,
    stripe_mat: Handle<StandardMaterial>,
    canopy_mat: Handle<StandardMaterial>,
    tire_mat: Handle<StandardMaterial>,
    rim_mat: Handle<StandardMaterial>,
    headlight_mat: Handle<StandardMaterial>,
    taillight_mat: Handle<StandardMaterial>,
}

enum CarModel {
    Glb(Handle<WorldAsset>),
    Procedural(Box<ProceduralCarAssets>),
}

/// Shared meshes and materials for spawning 3D arcade race cars.
#[derive(Resource)]
struct RacingCarAssets {
    model: CarModel,
    shadow: Handle<Mesh>,
    local_ring: Handle<Mesh>,
    shadow_mat: Handle<StandardMaterial>,
    local_ring_mat: Handle<StandardMaterial>,
}

/// Local visual state on each car entity for cosmetic body pitch and roll.
#[derive(Component)]
struct CarVisual {
    body_pivot: Entity,
    prev_heading: f32,
    pitch: f32,
    roll: f32,
}

/// Local-only 3D visuals, text and sounds for racing.
pub struct RacingVisualsPlugin;

impl Plugin for RacingVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            RacingCameraPlugin,
            MinimapPlugin,
            SkidMarksPlugin,
            RacingSoundsPlugin,
            CheckpointGuidePlugin,
            BoostVisualsPlugin,
            BumpVisualsPlugin,
        ));
        app.init_resource::<TrackGizmos>();
        app.add_systems(
            OnEnter(PHASE),
            (
                load_car_assets,
                spawn_lap_text,
                spawn_position_text,
                spawn_status_text,
            ),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<RacingCarAssets>();
        });
        app.add_systems(
            Update,
            (
                spawn_track,
                attach_car_visuals,
                update_car_tilt,
                toggle_track_gizmos,
                draw_track_gizmos.run_if(|show: Res<TrackGizmos>| show.0),
                update_lap_text,
                update_position_text,
                update_status_text,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<CarState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            sync_car_transform
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn load_car_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let model = match load_glb_scene(&asset_server, CAR_GLB_PATH) {
        Some(scene) => CarModel::Glb(scene),
        None => CarModel::Procedural(Box::new(ProceduralCarAssets {
            body: meshes.add(Cuboid::new(0.62, 0.14, 0.40)),
            nose: meshes.add(Cuboid::new(0.22, 0.09, 0.34)),
            stripe: meshes.add(Cuboid::new(0.76, 0.012, 0.09)),
            canopy: meshes.add(Cuboid::new(0.32, 0.12, 0.28)),
            spoiler_wing: meshes.add(Cuboid::new(0.11, 0.03, 0.44)),
            spoiler_strut: meshes.add(Cuboid::new(0.05, 0.11, 0.035)),
            wheel: meshes.add(Cylinder::new(0.095, 0.09).mesh().resolution(14)),
            rim: meshes.add(Cylinder::new(0.05, 0.095).mesh().resolution(10)),
            light: meshes.add(Cuboid::new(0.03, 0.045, 0.085)),
            stripe_mat: materials.add(StandardMaterial {
                base_color: Color::srgb(0.96, 0.96, 0.98),
                perceptual_roughness: 0.35,
                ..default()
            }),
            canopy_mat: materials.add(StandardMaterial {
                base_color: CANOPY_COLOR,
                metallic: 0.45,
                perceptual_roughness: 0.18,
                ..default()
            }),
            tire_mat: materials.add(StandardMaterial {
                base_color: TIRE_COLOR,
                perceptual_roughness: 0.92,
                ..default()
            }),
            rim_mat: materials.add(StandardMaterial {
                base_color: RIM_COLOR,
                metallic: 0.65,
                perceptual_roughness: 0.32,
                ..default()
            }),
            headlight_mat: materials.add(StandardMaterial {
                base_color: HEADLIGHT_COLOR,
                unlit: true,
                ..default()
            }),
            taillight_mat: materials.add(StandardMaterial {
                base_color: brighter(TAILLIGHT_COLOR, TAILLIGHT_GLOW),
                unlit: true,
                ..default()
            }),
        })),
    };
    commands.insert_resource(RacingCarAssets {
        model,
        shadow: meshes.add(Circle::new(0.45)),
        local_ring: meshes.add(Annulus::new(0.50, 0.58).mesh().resolution(48)),
        shadow_mat: materials.add(StandardMaterial {
            base_color: SHADOW_COLOR,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        }),
        local_ring_mat: materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..default()
        }),
    });
}

/// Build the 3D track world once its [`TrackId`] is known: textured track ground plane, green
/// meadow skirt, perimeter guardrails, start/finish gantry arch, trees, tire stacks and stands.
fn spawn_track(
    track_id: Option<Single<&TrackId>>,
    drawn: Query<(), With<TrackWorld>>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut commands: Commands,
) {
    let Some(track_id) = track_id.map(|id| **id) else {
        return;
    };
    if !drawn.is_empty() {
        return;
    }
    let track = track_id.track();
    let layout = track.layout();
    let size_3d = layout.size * WORLD_SCALE;
    debug!("Building the 3D {} track", track_id.name());

    let track_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color_texture: Some(assets.load(layout.image)),
            perceptual_roughness: 0.92,
            ..default()
        },
        extension: GROUND_GRAIN,
    });
    let meadow_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color: MEADOW_COLOR,
            perceptual_roughness: 0.96,
            ..default()
        },
        extension: GROUND_GRAIN,
    });
    let rail_mat = materials.add(StandardMaterial {
        base_color: RAIL_COLOR,
        metallic: 0.65,
        perceptual_roughness: 0.30,
        ..default()
    });
    let post_red = materials.add(StandardMaterial {
        base_color: POST_RED_COLOR,
        perceptual_roughness: 0.7,
        ..default()
    });
    let post_white = materials.add(StandardMaterial {
        base_color: POST_WHITE_COLOR,
        perceptual_roughness: 0.7,
        ..default()
    });
    let gantry_dark = materials.add(StandardMaterial {
        base_color: GANTRY_DARK_COLOR,
        perceptual_roughness: 0.65,
        metallic: 0.25,
        ..default()
    });

    commands.spawn((
        TrackWorld,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(size_3d.x, size_3d.y))),
        MeshMaterial3d(track_mat),
        Transform::from_xyz(0.0, 0.0, 0.0),
        DespawnOnExit(PHASE),
    ));

    // Wide surrounding meadow skirt so the chase camera never sees void before the horizon haze.
    let skirt_x = (layout.size.x + 8000.0) * WORLD_SCALE;
    let skirt_y = (layout.size.y + 8000.0) * WORLD_SCALE;
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(skirt_x, skirt_y))),
        MeshMaterial3d(meadow_mat),
        NotShadowCaster,
        Transform::from_xyz(0.0, -0.05, 0.0),
        DespawnOnExit(PHASE),
    ));

    spawn_guardrails(
        &mut commands,
        &mut meshes,
        size_3d,
        rail_mat,
        post_red.clone(),
        post_white.clone(),
    );
    spawn_start_gantry(
        &mut commands,
        &mut meshes,
        track,
        gantry_dark,
        post_white.clone(),
    );
    spawn_scenery(
        &mut commands,
        &assets,
        &mut meshes,
        &mut materials,
        track,
        post_red,
        post_white,
    );
}

fn spawn_guardrails(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    size_3d: Vec2,
    rail_mat: Handle<StandardMaterial>,
    post_red: Handle<StandardMaterial>,
    post_white: Handle<StandardMaterial>,
) {
    let half_x = size_3d.x * 0.5;
    let half_z = size_3d.y * 0.5;
    let rail_h = 0.28;
    let rail_x_mesh = meshes.add(Cuboid::new(size_3d.x + 0.3, 0.14, 0.14));
    let rail_z_mesh = meshes.add(Cuboid::new(0.14, 0.14, size_3d.y + 0.3));
    for z in [-half_z, half_z] {
        commands.spawn((
            Mesh3d(rail_x_mesh.clone()),
            MeshMaterial3d(rail_mat.clone()),
            Transform::from_xyz(0.0, rail_h, z),
            DespawnOnExit(PHASE),
        ));
    }
    for x in [-half_x, half_x] {
        commands.spawn((
            Mesh3d(rail_z_mesh.clone()),
            MeshMaterial3d(rail_mat.clone()),
            Transform::from_xyz(x, rail_h, 0.0),
            DespawnOnExit(PHASE),
        ));
    }

    let post_mesh = meshes.add(Cuboid::new(0.18, 0.44, 0.18));
    let step = 3.2_f32;
    let count_x = (size_3d.x / step).round() as i32;
    for i in 0..=count_x {
        let x = -half_x + (i as f32 / count_x as f32) * size_3d.x;
        let mat = if i % 2 == 0 {
            post_red.clone()
        } else {
            post_white.clone()
        };
        for z in [-half_z, half_z] {
            commands.spawn((
                Mesh3d(post_mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_xyz(x, 0.22, z),
                DespawnOnExit(PHASE),
            ));
        }
    }
    let count_z = (size_3d.y / step).round() as i32;
    for i in 1..count_z {
        let z = -half_z + (i as f32 / count_z as f32) * size_3d.y;
        let mat = if i % 2 == 0 {
            post_red.clone()
        } else {
            post_white.clone()
        };
        for x in [-half_x, half_x] {
            commands.spawn((
                Mesh3d(post_mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_xyz(x, 0.22, z),
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn spawn_start_gantry(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    track: &Track,
    dark_mat: Handle<StandardMaterial>,
    white_mat: Handle<StandardMaterial>,
) {
    let layout = track.layout();
    let half_span = (layout.road_half_width + 6.0) * WORLD_SCALE;
    let arch_h = 2.65;
    let root = commands
        .spawn((
            Transform::from_translation(to_world(layout.start_line, 0.0))
                .with_rotation(car_rotation(layout.start_heading)),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .id();

    let pillar_mesh = meshes.add(Cuboid::new(0.28, arch_h, 0.28));
    for side in [-1.0_f32, 1.0] {
        commands.spawn((
            Mesh3d(pillar_mesh.clone()),
            MeshMaterial3d(dark_mat.clone()),
            Transform::from_xyz(0.0, arch_h * 0.5, side * half_span),
            ChildOf(root),
        ));
    }

    let beam_span = half_span * 2.0 + 0.34;
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(0.32, 0.34, beam_span))),
        MeshMaterial3d(dark_mat.clone()),
        Transform::from_xyz(0.0, arch_h, 0.0),
        ChildOf(root),
    ));

    // Checkered alternating blocks along both faces of the overhead gantry beam.
    let tiles = 12usize;
    let tile_w = beam_span / tiles as f32;
    let tile_mesh = meshes.add(Cuboid::new(0.36, 0.14, tile_w));
    for i in 0..tiles {
        let z = -beam_span * 0.5 + (i as f32 + 0.5) * tile_w;
        for row in 0..2 {
            let mat = if (i + row) % 2 == 0 {
                white_mat.clone()
            } else {
                dark_mat.clone()
            };
            let y = arch_h - 0.07 + row as f32 * 0.14;
            commands.spawn((
                Mesh3d(tile_mesh.clone()),
                MeshMaterial3d(mat),
                Transform::from_xyz(0.0, y, z),
                ChildOf(root),
            ));
        }
    }
}

fn spawn_scenery(
    commands: &mut Commands,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    track: &Track,
    tire_red: Handle<StandardMaterial>,
    tire_white: Handle<StandardMaterial>,
) {
    let layout = track.layout();
    let half_road = layout.road_half_width;
    let tree_glb = load_glb_scene(assets, TREE_GLB_PATH);
    let tire_stack_glb = load_glb_scene(assets, TIRE_STACK_GLB_PATH);
    let grandstand_glb = load_glb_scene(assets, GRANDSTAND_GLB_PATH);

    // Stylized low-poly trees scattered deterministically across grass and outer meadow.
    let tree_fallback = tree_glb.is_none().then(|| {
        (
            meshes.add(Cylinder::new(0.11, 0.58).mesh().resolution(8)),
            meshes.add(Cone::new(0.56, 0.95).mesh().resolution(9)),
            meshes.add(Cone::new(0.42, 0.80).mesh().resolution(9)),
            materials.add(StandardMaterial {
                base_color: TRUNK_COLOR,
                perceptual_roughness: 0.95,
                ..default()
            }),
            FOLIAGE_COLORS.map(|color| {
                materials.add(StandardMaterial {
                    base_color: color,
                    perceptual_roughness: 0.88,
                    ..default()
                })
            }),
        )
    });

    let bounds_x = layout.size.x * 0.5 + 520.0;
    let bounds_y = layout.size.y * 0.5 + 460.0;
    let cell = 84.0_f32;
    let cols = (2.0 * bounds_x / cell) as i32;
    let rows = (2.0 * bounds_y / cell) as i32;
    let mut tree_count = 0usize;

    for r in 0..=rows {
        for c in 0..=cols {
            let seed =
                ((r as u32).wrapping_mul(73_856_093)) ^ ((c as u32).wrapping_mul(19_349_663));
            let jx = ((seed & 0xFF) as f32 / 255.0 - 0.5) * 34.0;
            let jy = (((seed >> 8) & 0xFF) as f32 / 255.0 - 0.5) * 34.0;
            let pos = Vec2::new(
                -bounds_x + c as f32 * cell + jx,
                -bounds_y + r as f32 * cell + jy,
            );
            if ((seed >> 16) & 0x3) == 0 {
                continue;
            }
            // Keep trees clear of the road in every direction so the chase camera swings cleanly
            // around bends without clipping through trunks or foliage.
            let dist = track.distance_from_centre_line(pos);
            if dist < half_road + 32.0 {
                continue;
            }
            // Avoid crowding the trackside grandstands north of the start straight.
            let stand_zone = layout.start_line + Vec2::new(0.0, half_road + 46.0);
            if pos.distance(stand_zone) < 95.0 {
                continue;
            }
            // Avoid clipping right onto the perimeter fence.
            let on_fence_x = (pos.x.abs() - layout.size.x * 0.5).abs() < 16.0
                && pos.y.abs() <= layout.size.y * 0.5 + 16.0;
            let on_fence_y = (pos.y.abs() - layout.size.y * 0.5).abs() < 16.0
                && pos.x.abs() <= layout.size.x * 0.5 + 16.0;
            if on_fence_x || on_fence_y {
                continue;
            }

            let scale = 0.80 + (((seed >> 20) & 0xFF) as f32 / 255.0) * 0.60;
            let base = to_world(pos, 0.0);
            if let Some(scene) = &tree_glb {
                commands.spawn((
                    bevy::world_serialization::WorldAssetRoot(scene.clone()),
                    WindSwayTarget(WindSway::tree()),
                    Transform::from_translation(base).with_scale(Vec3::splat(scale)),
                    Visibility::default(),
                    DespawnOnExit(PHASE),
                ));
            } else if let Some((trunk_mesh, canopy_low, canopy_high, trunk_mat, foliage_mats)) =
                &tree_fallback
            {
                let foliage = foliage_mats[tree_count % foliage_mats.len()].clone();
                commands.spawn((
                    Transform::from_translation(base).with_scale(Vec3::splat(scale)),
                    Visibility::default(),
                    DespawnOnExit(PHASE),
                    children![
                        (
                            Mesh3d(trunk_mesh.clone()),
                            MeshMaterial3d(trunk_mat.clone()),
                            Transform::from_xyz(0.0, 0.29, 0.0),
                        ),
                        (
                            Mesh3d(canopy_low.clone()),
                            MeshMaterial3d(foliage.clone()),
                            Transform::from_xyz(0.0, 0.90, 0.0),
                        ),
                        (
                            Mesh3d(canopy_high.clone()),
                            MeshMaterial3d(foliage),
                            Transform::from_xyz(0.0, 1.38, 0.0),
                        ),
                    ],
                ));
            }
            tree_count += 1;
        }
    }

    // Trackside red/white tire stacks tucked outside the road outline.
    let tire_mesh = tire_stack_glb
        .is_none()
        .then(|| meshes.add(Cylinder::new(0.20, 0.16).mesh().resolution(12)));
    let outline = track.outline(half_road + 11.5, 42.0);
    for (i, &pos) in outline.iter().enumerate() {
        if i % 3 != 0 {
            continue;
        }
        if track.distance_from_centre_line(pos) < half_road + 9.0 {
            continue;
        }
        if pos.distance(layout.start_line) < 60.0 {
            continue;
        }
        if layout.crossing.is_some_and(|c| pos.distance(c) < 68.0) {
            continue;
        }
        let mat = if (i / 3) % 2 == 0 {
            tire_red.clone()
        } else {
            tire_white.clone()
        };
        let base = to_world(pos, 0.0);
        if let Some(scene) = &tire_stack_glb {
            commands.spawn((
                bevy::world_serialization::WorldAssetRoot(scene.clone()),
                Transform::from_translation(base),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ));
        } else if let Some(tire_mesh) = &tire_mesh {
            commands.spawn((
                Mesh3d(tire_mesh.clone()),
                MeshMaterial3d(mat),
                Transform::from_xyz(base.x, 0.08, base.z),
                DespawnOnExit(PHASE),
            ));
            commands.spawn((
                Mesh3d(tire_mesh.clone()),
                MeshMaterial3d(if (i / 3) % 2 == 0 {
                    tire_white.clone()
                } else {
                    tire_red.clone()
                }),
                Transform::from_xyz(base.x, 0.24, base.z),
                DespawnOnExit(PHASE),
            ));
        }
    }

    // A pair of spectator grandstands just north of the start straight (behind the cars).
    let stand_fallback = grandstand_glb.is_none().then(|| {
        (
            materials.add(StandardMaterial {
                base_color: GRANDSTAND_BASE_COLOR,
                perceptual_roughness: 0.82,
                ..default()
            }),
            materials.add(StandardMaterial {
                base_color: GRANDSTAND_ROOF_COLOR,
                perceptual_roughness: 0.65,
                ..default()
            }),
            meshes.add(Cuboid::new(3.6, 0.9, 1.4)),
            meshes.add(Cuboid::new(3.9, 0.14, 1.65)),
        )
    });
    let north = Vec2::from_angle(layout.start_heading).perp();
    for along_offset in [-56.0_f32, 34.0] {
        let pos = layout.start_line
            + Vec2::from_angle(layout.start_heading) * along_offset
            + north * (half_road + 42.0);
        if track.distance_from_centre_line(pos) < half_road + 28.0 {
            continue;
        }
        if let Some(scene) = &grandstand_glb {
            commands.spawn((
                bevy::world_serialization::WorldAssetRoot(scene.clone()),
                Transform::from_translation(to_world(pos, 0.0))
                    .with_rotation(car_rotation(layout.start_heading)),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ));
        } else if let Some((stand_base, stand_roof, stand_body_mesh, stand_roof_mesh)) =
            &stand_fallback
        {
            commands.spawn((
                Transform::from_translation(to_world(pos, 0.0))
                    .with_rotation(car_rotation(layout.start_heading)),
                Visibility::default(),
                DespawnOnExit(PHASE),
                children![
                    (
                        Mesh3d(stand_body_mesh.clone()),
                        MeshMaterial3d(stand_base.clone()),
                        Transform::from_xyz(0.0, 0.45, 0.0),
                    ),
                    (
                        Mesh3d(stand_roof_mesh.clone()),
                        MeshMaterial3d(stand_roof.clone()),
                        Transform::from_xyz(0.0, 1.38, 0.0),
                    ),
                ],
            ));
        }
    }
}

fn attach_car_visuals(
    cars: Query<(Entity, &Car, &CarState), Without<CarVisual>>,
    assets: Option<Res<RacingCarAssets>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let local_id = local_peer_id(&local_client);

    for (entity, car, state) in &cars {
        let color = player_color(car.color);
        let pivot = commands
            .spawn((
                Transform::default(),
                Visibility::default(),
                DisableReplicateHierarchy,
            ))
            .id();

        match &assets.model {
            CarModel::Glb(scene) => {
                commands.entity(pivot).insert((
                    WorldAssetRoot(scene.clone()),
                    TeamColorTint::new(color).with_finish(MaterialFinish::GlossyPaint),
                ));
            }
            CarModel::Procedural(fb) => {
                let hull_mat = materials.add(StandardMaterial {
                    base_color: color,
                    perceptual_roughness: 0.28,
                    metallic: 0.22,
                    clearcoat: 0.75,
                    clearcoat_perceptual_roughness: 0.14,
                    ..default()
                });

                let mut add_part =
                    |mesh: Handle<Mesh>, mat: Handle<StandardMaterial>, transform: Transform| {
                        commands.spawn((
                            Mesh3d(mesh),
                            MeshMaterial3d(mat),
                            transform,
                            ChildOf(pivot),
                            DisableReplicateHierarchy,
                        ));
                    };

                // Main chassis, tapered nose, center racing stripe, and cockpit canopy.
                add_part(
                    fb.body.clone(),
                    hull_mat.clone(),
                    Transform::from_xyz(-0.04, 0.145, 0.0),
                );
                add_part(
                    fb.nose.clone(),
                    hull_mat.clone(),
                    Transform::from_xyz(0.30, 0.115, 0.0),
                );
                add_part(
                    fb.stripe.clone(),
                    fb.stripe_mat.clone(),
                    Transform::from_xyz(-0.01, 0.218, 0.0),
                );
                add_part(
                    fb.canopy.clone(),
                    fb.canopy_mat.clone(),
                    Transform::from_xyz(-0.05, 0.255, 0.0),
                );

                // Raised rear wing spoiler on twin struts.
                add_part(
                    fb.spoiler_wing.clone(),
                    hull_mat,
                    Transform::from_xyz(-0.34, 0.30, 0.0),
                );
                for side in [-1.0_f32, 1.0] {
                    add_part(
                        fb.spoiler_strut.clone(),
                        fb.canopy_mat.clone(),
                        Transform::from_xyz(-0.33, 0.24, side * 0.14),
                    );
                }

                // Four chunky rubber wheels with metallic hubs (axles along Z).
                let wheel_rot = Quat::from_rotation_x(FRAC_PI_2);
                for (wx, wz) in [(-0.21, -0.21), (0.21, -0.21), (-0.21, 0.21), (0.21, 0.21)] {
                    add_part(
                        fb.wheel.clone(),
                        fb.tire_mat.clone(),
                        Transform::from_xyz(wx, 0.095, wz).with_rotation(wheel_rot),
                    );
                    add_part(
                        fb.rim.clone(),
                        fb.rim_mat.clone(),
                        Transform::from_xyz(wx, 0.095, wz).with_rotation(wheel_rot),
                    );
                }

                // Headlights (+X) and taillights (-X).
                for side in [-1.0_f32, 1.0] {
                    add_part(
                        fb.light.clone(),
                        fb.headlight_mat.clone(),
                        Transform::from_xyz(0.41, 0.125, side * 0.115),
                    );
                    add_part(
                        fb.light.clone(),
                        fb.taillight_mat.clone(),
                        Transform::from_xyz(-0.355, 0.155, side * 0.13),
                    );
                }
            }
        }

        // Grounded blob shadow.
        let shadow = commands
            .spawn((
                Mesh3d(assets.shadow.clone()),
                MeshMaterial3d(assets.shadow_mat.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, 0.015, 0.0)
                    .with_rotation(flat_on_floor())
                    .with_scale(Vec3::new(1.12, 0.78, 1.0)),
                DisableReplicateHierarchy,
            ))
            .id();

        commands
            .entity(entity)
            .insert((
                CarVisual {
                    body_pivot: pivot,
                    prev_heading: state.heading,
                    pitch: 0.0,
                    roll: 0.0,
                },
                Transform::from_translation(to_world(state.position, 0.0))
                    .with_rotation(car_rotation(state.heading)),
                Visibility::default(),
                EmoteAnchor::head_3d(car.owner, 0.95),
            ))
            .add_children(&[pivot, shadow]);

        if local_id == Some(car.owner) {
            commands.spawn((
                Mesh3d(assets.local_ring.clone()),
                MeshMaterial3d(assets.local_ring_mat.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, 0.02, 0.0).with_rotation(flat_on_floor()),
                ChildOf(entity),
                DisableReplicateHierarchy,
            ));
        }
    }
}

fn update_car_tilt(
    time: Res<Time>,
    mut cars: Query<(&CarState, &mut CarVisual), With<Car>>,
    mut pivots: Query<&mut Transform, Without<Car>>,
) {
    let dt = time.delta_secs();
    let alpha = 1.0 - (-TILT_RATE * dt.max(0.0)).exp();
    for (state, mut visual) in &mut cars {
        let turn_rate = if dt > 1e-4 {
            Vec2::from_angle(visual.prev_heading).angle_to(Vec2::from_angle(state.heading)) / dt
        } else {
            0.0
        };
        visual.prev_heading = state.heading;

        let forward = Vec2::from_angle(state.heading);
        let right = Vec2::new(forward.y, -forward.x);
        let slide_right = state.slide.dot(right);
        let target_pitch = if state.boost > 0.0 {
            BOOST_PITCH_RAD
        } else {
            0.0
        };
        let target_roll = (slide_right * ROLL_PER_SLIDE
            + turn_rate * state.speed.abs() * ROLL_PER_TURN_SPEED * 0.01)
            .clamp(-MAX_ROLL_RAD, MAX_ROLL_RAD);
        visual.pitch += (target_pitch - visual.pitch) * alpha;
        visual.roll += (target_roll - visual.roll) * alpha;
        if let Ok(mut pivot) = pivots.get_mut(visual.body_pivot) {
            pivot.rotation =
                Quat::from_rotation_z(visual.pitch) * Quat::from_rotation_x(visual.roll);
        }
    }
}

fn spawn_lap_text(mut commands: Commands) {
    commands.spawn((
        LapText,
        DespawnOnExit(PHASE),
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(LAP_TEXT_SIZE),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: px(LAP_TEXT_MARGIN),
            left: px(LAP_TEXT_MARGIN),
            ..default()
        },
    ));
}

/// Show the lap of this player's own car: the one that takes this machine's input. Empty until
/// the host's [`PublishedSettings`] (with the race's laps) arrive.
fn update_lap_text(
    own_car: Query<&RaceProgress, With<InputMarker<RacingInput>>>,
    settings: Option<Single<&PublishedSettings>>,
    mut text: Single<&mut Text, With<LapText>>,
) {
    let shown = match (own_car.single(), settings) {
        (Ok(progress), Some(settings)) => lap_label(*progress, settings.get(LAPS_SETTING)),
        _ => String::new(),
    };
    if text.0 != shown {
        if !shown.is_empty() {
            debug!("Your lap counter: {shown}");
        }
        text.0 = shown;
    }
}

fn spawn_position_text(mut commands: Commands) {
    commands.spawn((
        PositionText,
        DespawnOnExit(PHASE),
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(LAP_TEXT_SIZE),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: px(LAP_TEXT_MARGIN),
            right: px(LAP_TEXT_MARGIN),
            ..default()
        },
    ));
}

/// Each car's progress and state, and whether it's this player's own.
type CarStandings = (
    &'static RaceProgress,
    &'static CarState,
    Has<InputMarker<RacingInput>>,
);

/// Show where this player's car is in the running order. Empty once the car has finished, if this
/// player has no car, or until the race's track is known.
fn update_position_text(
    track: Option<Single<&TrackId>>,
    cars: Query<CarStandings, With<Car>>,
    mut text: Single<&mut Text, With<PositionText>>,
) {
    let track = track.map(|id| id.track());
    let own = track.and_then(|track| {
        cars.iter()
            .find(|(_, _, own)| *own)
            .filter(|(progress, _, _)| progress.place.is_none())
            .map(|(progress, state, _)| (track, running_order(track, *progress, state.position)))
    });
    let shown = match own {
        Some((track, own)) => {
            let ahead = cars
                .iter()
                .filter(|(progress, state, _)| {
                    running_order(track, **progress, state.position) < own
                })
                .count();
            position_label(ahead + 1, cars.iter().len())
        }
        None => String::new(),
    };
    if text.0 != shown {
        text.0 = shown;
    }
}

fn spawn_status_text(mut commands: Commands) {
    commands.spawn((
        DespawnOnExit(PHASE),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        children![(
            StatusText,
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(STATUS_TEXT_SIZE),
                ..default()
            },
            TextColor(Color::WHITE),
        )],
    ));
}

/// Show the host's [`RaceStatus`]: how long the race has left once someone has finished.
fn update_status_text(
    status: Option<Single<&RaceStatus>>,
    mut text: Single<&mut Text, With<StatusText>>,
) {
    let shown = status
        .map(|status| status_label(**status))
        .unwrap_or_default();
    if text.0 != shown {
        text.0 = shown;
    }
}

fn toggle_track_gizmos(keys: Res<ButtonInput<KeyCode>>, mut show: ResMut<TrackGizmos>) {
    if keys.just_pressed(TRACK_GIZMOS_KEY) {
        show.0 = !show.0;
        debug!("Track gizmos {}", if show.0 { "on" } else { "off" });
    }
}

fn draw_rect_3d(gizmos: &mut Gizmos, centre: Vec2, heading: f32, size: Vec2, y: f32, color: Color) {
    let half = size * 0.5;
    let rot = Rot2::radians(heading);
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
        Vec2::new(-half.x, -half.y),
    ]
    .map(|local| to_world(centre + rot * local, y));
    gizmos.linestrip(corners, color);
}

fn draw_track_gizmos(track: Option<Single<&TrackId>>, mut gizmos: Gizmos) {
    let Some(track) = track.map(|id| id.track()) else {
        return;
    };
    let layout = track.layout();
    for offset in [-layout.road_half_width, layout.road_half_width] {
        let points = track
            .outline(offset, 4.0)
            .into_iter()
            .map(|p| to_world(p, GIZMO_Y));
        gizmos.linestrip(points, ROAD_EDGE_GIZMO_COLOR);
    }
    let across = Vec2::from_angle(layout.start_heading).perp() * layout.road_half_width;
    gizmos.line(
        to_world(layout.start_line - across, GIZMO_Y),
        to_world(layout.start_line + across, GIZMO_Y),
        START_LINE_GIZMO_COLOR,
    );
    for checkpoint in track.checkpoints() {
        draw_rect_3d(
            &mut gizmos,
            checkpoint.center(),
            checkpoint.heading(),
            checkpoint.size(),
            GIZMO_Y,
            CHECKPOINT_GIZMO_COLOR,
        );
    }
    for pad in track.boost_pads() {
        draw_rect_3d(
            &mut gizmos,
            pad.center(),
            pad.heading(),
            pad.size(),
            GIZMO_Y,
            BOOST_PAD_GIZMO_COLOR,
        );
    }
}

/// Draw each car between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)).
pub(super) fn sync_car_transform(
    time: Res<Time<Fixed>>,
    mut cars: Query<Smoothed<CarState>, With<Car>>,
) {
    for (state, previous, mut transform) in &mut cars {
        let shown = smoothed(state, previous, time.overstep_fraction());
        transform.translation = to_world(shown.position, 0.0);
        transform.rotation = car_rotation(shown.heading);
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use bevy::math::{Vec2, Vec3};

    use super::{car_rotation, from_world, to_world};

    #[test]
    fn world_coordinate_round_trip() {
        for pos in [
            Vec2::ZERO,
            Vec2::new(120.0, -80.0),
            Vec2::new(-320.0, 210.0),
        ] {
            assert!(from_world(to_world(pos, 0.5)).distance(pos) < 1e-4);
        }
    }

    #[test]
    fn heading_rotation_matches_2d_forward_vector() {
        for heading in [0.0, 0.4, FRAC_PI_2, PI, -FRAC_PI_2, -1.1] {
            let expected = to_world(Vec2::from_angle(heading), 0.0).normalize();
            let actual = car_rotation(heading) * Vec3::X;
            assert!(
                expected.distance(actual) < 1e-5,
                "heading {heading}: expected {expected}, got {actual}"
            );
        }
    }
}
