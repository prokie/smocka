//! Local-only 3D visuals for Sumo: an angled diorama of a floating temple dohyō with a pulsing
//! shrink halo, chunky armored 3D rammer rigs, twin Ram Dash exhaust flames and plow glow, corner
//! fire braziers over a deep pit, and in `visuals/` the spark/dust/tumbling effects and HUD.
//!
//! Simulation stays 2D (`Vec2`); this module maps `(x, y)` to `(x, 0, -y)` scaled by
//! [`WORLD_SCALE`] so nothing in the netcode or physics changes.

mod effects;
mod hud;

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::DisableReplicateHierarchy;

use super::PHASE;
use super::car::{SumoCar, SumoCarState};
use super::config::{CAR_WIDTH, DASH_SPEED, INITIAL_RADIUS, SPAWN_RADIUS};
use super::round::SumoPlatform;
use super::sounds::SumoSoundsPlugin;
use crate::camera::{GameplayCamera, gameplay_camera_3d};
use crate::config::network::TICK_RATE;
use crate::display::DisplaySettings;
use crate::minigames::smoothing::{PreviousTick, Smoothed, remember_previous_tick, smoothed};
use crate::players::{local_peer_id, player_color};
use effects::EffectsPlugin;
use hud::HudPlugin;

/// Metres per 2D world unit (20 2D units = 1.0 m).
pub(super) const WORLD_SCALE: f32 = 0.05;
/// Starting platform radius in 3D metres.
pub(super) const ARENA_RADIUS: f32 = INITIAL_RADIUS * WORLD_SCALE;
const SPAWN_RADIUS_3D: f32 = SPAWN_RADIUS * WORLD_SCALE;
/// Rammer width in 3D metres.
pub(super) const CAR_WIDTH_3D: f32 = CAR_WIDTH * WORLD_SCALE;
/// Height of a rammer's roof above the deck, used for camera framing and tags.
pub(super) const CAR_TOP_HEIGHT: f32 = 0.44;

const BACKDROP_COLOR: Color = Color::srgb(0.06, 0.06, 0.11);
const PIT_FLOOR_COLOR: Color = Color::srgb(0.04, 0.05, 0.08);
const PIT_RING_COLOR: Color = Color::srgb(0.11, 0.13, 0.20);
const PILLAR_COLOR: Color = Color::srgb(0.16, 0.17, 0.24);
const PILLAR_CAP_COLOR: Color = Color::srgb(0.24, 0.22, 0.28);
const BRAZIER_EMBER_COLOR: Color = Color::srgb(1.0, 0.56, 0.20);

const CLAY_MAIN_COLOR: Color = Color::srgb(0.39, 0.31, 0.25);
const CLAY_OUTER_COLOR: Color = Color::srgb(0.31, 0.23, 0.19);
const CLAY_INNER_COLOR: Color = Color::srgb(0.45, 0.36, 0.29);
const CHALK_COLOR: Color = Color::srgb(0.93, 0.89, 0.80);
const TAWARA_COLOR: Color = Color::srgb(0.86, 0.69, 0.38);
const CRIMSON_COLOR: Color = Color::srgb(0.75, 0.23, 0.20);
const PEDESTAL_COLOR: Color = Color::srgb(0.16, 0.15, 0.20);
const DANGER_RING_COLOR: Color = Color::srgba(1.0, 0.30, 0.14, 0.85);
const DANGER_HALO_COLOR: Color = Color::srgba(1.0, 0.26, 0.10, 0.34);

const CAB_SHADE_FACTOR: f32 = 0.82;
const WINDSHIELD_COLOR: Color = Color::srgb(0.10, 0.13, 0.20);
const TIRE_COLOR: Color = Color::srgb(0.13, 0.13, 0.16);
const STEEL_COLOR: Color = Color::srgb(0.76, 0.80, 0.86);
const EXHAUST_COLOR: Color = Color::srgb(0.28, 0.30, 0.36);
const DASH_FLAME_COLOR: Color = Color::srgb(1.0, 0.72, 0.20);
const PLOW_GLOW_COLOR: Color = Color::srgba(1.0, 0.58, 0.14, 0.80);
const SHADOW_COLOR: Color = Color::srgba(0.02, 0.02, 0.04, 0.55);

const AMBIENT_BRIGHTNESS: f32 = 420.0;
const SUN_ILLUMINANCE: f32 = 9_500.0;

/// Fixed angled diorama camera: high enough to read the whole circular ring cleanly, low enough to
/// show the chunky 3D rammers, pedestal depth, and cars tumbling off the edge.
pub(super) const CAMERA_EYE: Vec3 = Vec3::new(0.0, 18.5, 14.0);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, -0.3, 0.8);
/// Vertical half-height tangent at 16:9 so the entire arena (plus cars at the rim) stays visible.
const VIEW_HALF_HEIGHT: f32 = 0.42;
const VIEW_ASPECT: f32 = 16.0 / 9.0;

/// A car moved further than this in one tick was teleported back to its spawn for the next round.
const CAR_RESET_STEP: f32 = 2.0 * DASH_SPEED / TICK_RATE as f32;

const DANGER_RING_PULSE_SPEED: f32 = 7.0;
const DASH_FLICKER: f32 = 0.26;
const DASH_FLICKER_HZ: f32 = 14.0;
const DASH_PITCH_RAD: f32 = 0.10;
const MAX_ROLL_RAD: f32 = 0.16;
const ROLL_PER_SLIDE_SPEED: f32 = 0.0009;
const TILT_RATE: f32 = 14.0;

const DECK_LINE_HEIGHT: f32 = 0.012;
const SHADOW_HEIGHT: f32 = 0.02;
const PIT_Y: f32 = -11.0;

/// Maps a 2D simulation position to 3D diorama coordinates at height `y`.
pub(super) fn to_world(pos: Vec2, y: f32) -> Vec3 {
    Vec3::new(pos.x * WORLD_SCALE, y, -pos.y * WORLD_SCALE)
}

/// Converts a 2D anticlockwise heading (`0` = `+x`) to a 3D Y-axis rotation.
pub(super) fn car_rotation(heading: f32) -> Quat {
    Quat::from_rotation_y(heading)
}

/// Lies a flat 2D primitive mesh (such as `Circle` or `Annulus`) flat on the XZ floor.
fn flat_on_floor() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// Shared meshes and materials for spawning 3D Sumo rammers (both live cars and falling cars).
#[derive(Resource)]
pub(super) struct SumoCarAssets {
    chassis: Handle<Mesh>,
    cab: Handle<Mesh>,
    windshield: Handle<Mesh>,
    wheel: Handle<Mesh>,
    plow_bar: Handle<Mesh>,
    plow_wing: Handle<Mesh>,
    exhaust: Handle<Mesh>,
    flame: Handle<Mesh>,
    plow_glow: Handle<Mesh>,
    shadow: Handle<Mesh>,
    local_ring: Handle<Mesh>,
    windshield_mat: Handle<StandardMaterial>,
    tire_mat: Handle<StandardMaterial>,
    steel_mat: Handle<StandardMaterial>,
    exhaust_mat: Handle<StandardMaterial>,
    flame_mat: Handle<StandardMaterial>,
    plow_glow_mat: Handle<StandardMaterial>,
    shadow_mat: Handle<StandardMaterial>,
    local_ring_mat: Handle<StandardMaterial>,
}

/// Components attached to a live replicated car once its 3D rig is built.
#[derive(Component)]
pub(super) struct CarVisual {
    body_pivot: Entity,
    left_flame: Entity,
    right_flame: Entity,
    plow_glow: Entity,
    pitch: f32,
    roll: f32,
}

#[derive(Component)]
struct PlatformRoot;

#[derive(Component)]
struct DangerRing {
    ring_mat: Handle<StandardMaterial>,
    halo_mat: Handle<StandardMaterial>,
}

#[derive(Component)]
struct BrazierEmber {
    phase: f32,
    base_scale: f32,
}

/// Local-only 3D visuals, effects, HUD and sounds for Sumo.
pub struct SumoVisualsPlugin;

impl Plugin for SumoVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((SumoSoundsPlugin, EffectsPlugin, HudPlugin));
        app.add_systems(
            OnEnter(PHASE),
            (load_car_assets, spawn_camera_and_sun, spawn_arena),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SumoCarAssets>();
        });
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<SumoCarState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                sync_shadows.run_if(
                    resource_exists::<DisplaySettings>
                        .and_then(resource_changed::<DisplaySettings>),
                ),
                fit_view,
                attach_car_visuals,
                sync_platform_visuals,
                update_dash_effects,
                animate_braziers,
            )
                .run_if(in_state(PHASE)),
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
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let assets = SumoCarAssets {
        chassis: meshes.add(Cuboid::new(0.68, 0.20, 0.42)),
        cab: meshes.add(Cuboid::new(0.32, 0.14, 0.30)),
        windshield: meshes.add(Cuboid::new(0.06, 0.085, 0.25)),
        wheel: meshes.add(Cylinder::new(0.115, 0.10).mesh().resolution(16)),
        plow_bar: meshes.add(Cuboid::new(0.09, 0.15, 0.56)),
        plow_wing: meshes.add(Cuboid::new(0.14, 0.13, 0.06)),
        exhaust: meshes.add(Cylinder::new(0.036, 0.14).mesh().resolution(10)),
        flame: meshes.add(Cone::new(0.055, 0.32).mesh().resolution(10)),
        plow_glow: meshes.add(Cuboid::new(0.12, 0.18, 0.60)),
        shadow: meshes.add(Circle::new(0.46)),
        local_ring: meshes.add(Annulus::new(0.50, 0.59).mesh().resolution(48)),
        windshield_mat: materials.add(StandardMaterial {
            base_color: WINDSHIELD_COLOR,
            perceptual_roughness: 0.25,
            metallic: 0.35,
            ..default()
        }),
        tire_mat: materials.add(StandardMaterial {
            base_color: TIRE_COLOR,
            perceptual_roughness: 0.92,
            ..default()
        }),
        steel_mat: materials.add(StandardMaterial {
            base_color: STEEL_COLOR,
            metallic: 0.72,
            perceptual_roughness: 0.30,
            ..default()
        }),
        exhaust_mat: materials.add(StandardMaterial {
            base_color: EXHAUST_COLOR,
            metallic: 0.6,
            perceptual_roughness: 0.45,
            ..default()
        }),
        flame_mat: materials.add(StandardMaterial {
            base_color: DASH_FLAME_COLOR,
            unlit: true,
            ..default()
        }),
        plow_glow_mat: materials.add(StandardMaterial {
            base_color: PLOW_GLOW_COLOR,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        }),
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
    };
    commands.insert_resource(assets);
}

fn spawn_camera_and_sun(mut commands: Commands, display: Option<Res<DisplaySettings>>) {
    let display = display.map(|display| *display).unwrap_or_default();
    debug!("Spawning the 3D Sumo camera and lighting");
    commands.spawn((
        gameplay_camera_3d(PHASE),
        Projection::Perspective(PerspectiveProjection {
            fov: view_angle(VIEW_ASPECT),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(BACKDROP_COLOR),
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.92, 0.90, 0.96),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        camera_at_rest(),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: SUN_ILLUMINANCE,
            shadow_maps_enabled: display.shadows,
            color: Color::srgb(1.0, 0.96, 0.89),
            ..default()
        },
        Transform::from_xyz(6.0, 22.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y),
        DespawnOnExit(PHASE),
    ));
}

/// The camera transform when it isn't shaking.
pub(super) fn camera_at_rest() -> Transform {
    Transform::from_translation(CAMERA_EYE).looking_at(CAMERA_TARGET, Vec3::Y)
}

/// Vertical field of view that keeps the whole arena visible on a screen of `aspect` (`w / h`).
fn view_angle(aspect: f32) -> f32 {
    2.0 * (VIEW_HALF_HEIGHT * (VIEW_ASPECT / aspect).max(1.0)).atan()
}

fn fit_view(mut cameras: Query<&mut Projection, With<GameplayCamera>>) {
    for mut projection in &mut cameras {
        let Projection::Perspective(perspective) = projection.as_ref() else {
            continue;
        };
        let angle = view_angle(perspective.aspect_ratio);
        if (perspective.fov - angle).abs() > 1e-4
            && let Projection::Perspective(perspective) = projection.as_mut()
        {
            perspective.fov = angle;
        }
    }
}

fn sync_shadows(display: Res<DisplaySettings>, mut lights: Query<&mut DirectionalLight>) {
    for mut light in &mut lights {
        light.shadow_maps_enabled = display.shadows;
    }
}

fn spawn_arena(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let matte = |materials: &mut Assets<StandardMaterial>, color: Color, roughness: f32| {
        materials.add(StandardMaterial {
            base_color: color,
            perceptual_roughness: roughness,
            ..default()
        })
    };

    // Deep sunken pit far beneath the floating dohyō.
    commands.spawn((
        Mesh3d(meshes.add(Circle::new(34.0))),
        MeshMaterial3d(matte(&mut materials, PIT_FLOOR_COLOR, 0.98)),
        Transform::from_xyz(0.0, PIT_Y, 0.0).with_rotation(flat_on_floor()),
        DespawnOnExit(PHASE),
    ));
    let pit_ring_mat = materials.add(StandardMaterial {
        base_color: PIT_RING_COLOR,
        unlit: true,
        ..default()
    });
    for radius in [7.0, 12.0, 17.5] {
        commands.spawn((
            Mesh3d(
                meshes.add(
                    Annulus::new(radius - 0.08, radius + 0.08)
                        .mesh()
                        .resolution(84),
                ),
            ),
            MeshMaterial3d(pit_ring_mat.clone()),
            NotShadowCaster,
            Transform::from_xyz(0.0, PIT_Y + 0.02, 0.0).with_rotation(flat_on_floor()),
            DespawnOnExit(PHASE),
        ));
    }

    // Four corner stone temple pillars with warm glowing fire braziers.
    let pillar_mesh = meshes.add(Cylinder::new(0.85, 11.5).mesh().resolution(8));
    let pillar_cap_mesh = meshes.add(Cylinder::new(1.05, 0.36).mesh().resolution(8));
    let ember_mesh = meshes.add(Sphere::new(0.42).mesh().uv(16, 10));
    let pillar_mat = matte(&mut materials, PILLAR_COLOR, 0.92);
    let pillar_cap_mat = matte(&mut materials, PILLAR_CAP_COLOR, 0.85);
    let ember_mat = materials.add(StandardMaterial {
        base_color: BRAZIER_EMBER_COLOR,
        unlit: true,
        ..default()
    });

    for (index, (x, z)) in [(-10.4, -7.8), (10.4, -7.8), (-10.4, 7.8), (10.4, 7.8)]
        .into_iter()
        .enumerate()
    {
        commands.spawn((
            Mesh3d(pillar_mesh.clone()),
            MeshMaterial3d(pillar_mat.clone()),
            Transform::from_xyz(x, -5.2, z),
            DespawnOnExit(PHASE),
        ));
        commands.spawn((
            Mesh3d(pillar_cap_mesh.clone()),
            MeshMaterial3d(pillar_cap_mat.clone()),
            Transform::from_xyz(x, 0.65, z),
            DespawnOnExit(PHASE),
        ));
        commands.spawn((
            BrazierEmber {
                phase: index as f32 * 1.7,
                base_scale: 1.0,
            },
            Mesh3d(ember_mesh.clone()),
            MeshMaterial3d(ember_mat.clone()),
            NotShadowCaster,
            Transform::from_xyz(x, 1.08, z),
            DespawnOnExit(PHASE),
        ));
        commands.spawn((
            PointLight {
                color: Color::srgb(1.0, 0.62, 0.28),
                intensity: 120_000.0,
                range: 14.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_xyz(x, 1.9, z),
            DespawnOnExit(PHASE),
        ));
    }

    // Floating circular dohyō scaled in X and Z as the ring shrinks (Y stays 1.0 so cars stay
    // flush at y = 0.0).
    let clay_main = matte(&mut materials, CLAY_MAIN_COLOR, 0.88);
    let clay_outer = matte(&mut materials, CLAY_OUTER_COLOR, 0.92);
    let clay_inner = matte(&mut materials, CLAY_INNER_COLOR, 0.84);
    let chalk = matte(&mut materials, CHALK_COLOR, 0.95);
    let tawara = matte(&mut materials, TAWARA_COLOR, 0.72);
    let crimson = matte(&mut materials, CRIMSON_COLOR, 0.68);
    let pedestal = matte(&mut materials, PEDESTAL_COLOR, 0.86);

    let ring_mat = materials.add(StandardMaterial {
        base_color: DANGER_RING_COLOR,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let halo_mat = materials.add(StandardMaterial {
        base_color: DANGER_HALO_COLOR,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });

    commands
        .spawn((
            PlatformRoot,
            Transform::default(),
            Visibility::default(),
            DespawnOnExit(PHASE),
        ))
        .with_children(|platform| {
            // Main clay deck (top surface flush with y = 0.0).
            platform.spawn((
                Mesh3d(meshes.add(Cylinder::new(ARENA_RADIUS, 0.28).mesh().resolution(96))),
                MeshMaterial3d(clay_main),
                Transform::from_xyz(0.0, -0.14, 0.0),
            ));
            // Slightly darker outer clay border band.
            platform.spawn((
                Mesh3d(
                    meshes.add(
                        Annulus::new(ARENA_RADIUS - 0.72, ARENA_RADIUS)
                            .mesh()
                            .resolution(96),
                    ),
                ),
                MeshMaterial3d(clay_outer),
                NotShadowCaster,
                Transform::from_xyz(0.0, DECK_LINE_HEIGHT * 0.5, 0.0)
                    .with_rotation(flat_on_floor()),
            ));
            // Slightly lighter inner fighting circle.
            platform.spawn((
                Mesh3d(meshes.add(Circle::new(SPAWN_RADIUS_3D - 0.14).mesh().resolution(84))),
                MeshMaterial3d(clay_inner),
                NotShadowCaster,
                Transform::from_xyz(0.0, DECK_LINE_HEIGHT * 0.4, 0.0)
                    .with_rotation(flat_on_floor()),
            ));
            // Chalk spawn ring.
            platform.spawn((
                Mesh3d(
                    meshes.add(
                        Annulus::new(SPAWN_RADIUS_3D - 0.08, SPAWN_RADIUS_3D + 0.08)
                            .mesh()
                            .resolution(84),
                    ),
                ),
                MeshMaterial3d(chalk.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, DECK_LINE_HEIGHT, 0.0).with_rotation(flat_on_floor()),
            ));
            // Centre chalk ring and two classic sumo shikiri-sen starting bars.
            platform.spawn((
                Mesh3d(meshes.add(Annulus::new(1.55, 1.65).mesh().resolution(64))),
                MeshMaterial3d(chalk.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, DECK_LINE_HEIGHT, 0.0).with_rotation(flat_on_floor()),
            ));
            let bar_mesh = meshes.add(Cuboid::new(0.14, 0.02, 1.65));
            for x in [-0.72, 0.72] {
                platform.spawn((
                    Mesh3d(bar_mesh.clone()),
                    MeshMaterial3d(chalk.clone()),
                    NotShadowCaster,
                    Transform::from_xyz(x, DECK_LINE_HEIGHT * 0.8, 0.0),
                ));
            }
            // Heavy stone/timber pedestal beneath the deck.
            platform.spawn((
                Mesh3d(
                    meshes.add(
                        Cylinder::new(ARENA_RADIUS + 0.18, 1.35)
                            .mesh()
                            .resolution(96),
                    ),
                ),
                MeshMaterial3d(pedestal),
                Transform::from_xyz(0.0, -0.96, 0.0),
            ));
            // Crimson collar band wrapping the upper edge of the pedestal.
            platform.spawn((
                Mesh3d(
                    meshes.add(
                        Torus {
                            major_radius: ARENA_RADIUS + 0.22,
                            minor_radius: 0.12,
                        }
                        .mesh()
                        .minor_resolution(12)
                        .major_resolution(96),
                    ),
                ),
                MeshMaterial3d(crimson.clone()),
                Transform::from_xyz(0.0, -0.34, 0.0),
            ));
            // Straw-gold woven tawara rope rim.
            platform.spawn((
                Mesh3d(
                    meshes.add(
                        Torus {
                            major_radius: ARENA_RADIUS + 0.02,
                            minor_radius: 0.17,
                        }
                        .mesh()
                        .minor_resolution(14)
                        .major_resolution(96),
                    ),
                ),
                MeshMaterial3d(tawara),
                Transform::from_xyz(0.0, 0.02, 0.0),
            ));
            // Four crimson cardinal markers around the rope rim.
            let marker_mesh = meshes.add(Cuboid::new(0.46, 0.12, 0.46));
            for angle in [0.0_f32, FRAC_PI_2, std::f32::consts::PI, 3.0 * FRAC_PI_2] {
                let pos = Vec2::from_angle(angle) * (ARENA_RADIUS + 0.02);
                platform.spawn((
                    Mesh3d(marker_mesh.clone()),
                    MeshMaterial3d(crimson.clone()),
                    Transform::from_xyz(pos.x, 0.16, pos.y)
                        .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4)),
                ));
            }
            // Pulsing shrink danger ring and outer halo (hidden until shrinking starts).
            platform
                .spawn((
                    DangerRing {
                        ring_mat: ring_mat.clone(),
                        halo_mat: halo_mat.clone(),
                    },
                    Visibility::Hidden,
                    Transform::default(),
                ))
                .with_children(|danger| {
                    danger.spawn((
                        Mesh3d(
                            meshes.add(
                                Torus {
                                    major_radius: ARENA_RADIUS + 0.44,
                                    minor_radius: 0.14,
                                }
                                .mesh()
                                .minor_resolution(12)
                                .major_resolution(96),
                            ),
                        ),
                        MeshMaterial3d(ring_mat),
                        NotShadowCaster,
                        Transform::from_xyz(0.0, 0.06, 0.0),
                    ));
                    danger.spawn((
                        Mesh3d(
                            meshes.add(
                                Annulus::new(ARENA_RADIUS + 0.15, ARENA_RADIUS + 0.85)
                                    .mesh()
                                    .resolution(96),
                            ),
                        ),
                        MeshMaterial3d(halo_mat),
                        NotShadowCaster,
                        Transform::from_xyz(0.0, -0.02, 0.0).with_rotation(flat_on_floor()),
                    ));
                });
        });
}

/// Entities returned when spawning a 3D rammer body under a `body_pivot`.
pub(super) struct RammerRig {
    pub(super) pivot: Entity,
    pub(super) left_flame: Entity,
    pub(super) right_flame: Entity,
    pub(super) plow_glow: Entity,
}

/// Spawns a stylized 3D armored Sumo rammer rig (tinted hull, cab, windshield, 4 chunky wheels,
/// steel bull-bar plow, twin exhaust stubs, hidden dash flames and plow glow) under `pivot`.
pub(super) fn spawn_rammer_meshes(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    assets: &SumoCarAssets,
    color: Color,
    cast_shadows: bool,
) -> RammerRig {
    let hull_mat = materials.add(StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.46,
        metallic: 0.18,
        ..default()
    });
    let cab_color = Color::srgb(
        color.to_srgba().red * CAB_SHADE_FACTOR,
        color.to_srgba().green * CAB_SHADE_FACTOR,
        color.to_srgba().blue * CAB_SHADE_FACTOR,
    );
    let cab_mat = materials.add(StandardMaterial {
        base_color: cab_color,
        perceptual_roughness: 0.42,
        metallic: 0.15,
        ..default()
    });

    let pivot = commands
        .spawn((
            Transform::default(),
            Visibility::default(),
            DisableReplicateHierarchy,
        ))
        .id();

    let mut add_part = |mesh: Handle<Mesh>, mat: Handle<StandardMaterial>, transform: Transform| {
        let mut entity = commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            transform,
            ChildOf(pivot),
            DisableReplicateHierarchy,
        ));
        if !cast_shadows {
            entity.insert(NotShadowCaster);
        }
    };

    // Main armored hull and cab.
    add_part(
        assets.chassis.clone(),
        hull_mat,
        Transform::from_xyz(-0.02, 0.21, 0.0),
    );
    add_part(
        assets.cab.clone(),
        cab_mat,
        Transform::from_xyz(-0.07, 0.37, 0.0),
    );
    add_part(
        assets.windshield.clone(),
        assets.windshield_mat.clone(),
        Transform::from_xyz(0.085, 0.375, 0.0),
    );

    // Four chunky tires aligned with axles along the Z axis.
    let wheel_rot = Quat::from_rotation_x(FRAC_PI_2);
    for (wx, wz) in [(-0.22, -0.23), (0.20, -0.23), (-0.22, 0.23), (0.20, 0.23)] {
        add_part(
            assets.wheel.clone(),
            assets.tire_mat.clone(),
            Transform::from_xyz(wx, 0.125, wz).with_rotation(wheel_rot),
        );
    }

    // Steel bull-bar ramming plow on the nose (+X) with swept side guards.
    add_part(
        assets.plow_bar.clone(),
        assets.steel_mat.clone(),
        Transform::from_xyz(0.38, 0.17, 0.0),
    );
    for side in [-1.0_f32, 1.0] {
        add_part(
            assets.plow_wing.clone(),
            assets.steel_mat.clone(),
            Transform::from_xyz(0.33, 0.17, side * 0.27)
                .with_rotation(Quat::from_rotation_y(-side * 0.35)),
        );
    }

    // Twin rear exhaust stubs (-X).
    let exhaust_rot = Quat::from_rotation_z(FRAC_PI_2);
    for side in [-1.0_f32, 1.0] {
        add_part(
            assets.exhaust.clone(),
            assets.exhaust_mat.clone(),
            Transform::from_xyz(-0.39, 0.21, side * 0.11).with_rotation(exhaust_rot),
        );
    }

    // Twin Ram Dash exhaust flame cones (hidden until dashing).
    let spawn_flame = |commands: &mut Commands, side: f32| {
        commands
            .spawn((
                Mesh3d(assets.flame.clone()),
                MeshMaterial3d(assets.flame_mat.clone()),
                NotShadowCaster,
                Visibility::Hidden,
                Transform::from_xyz(-0.56, 0.21, side * 0.11)
                    .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                ChildOf(pivot),
                DisableReplicateHierarchy,
            ))
            .id()
    };
    let left_flame = spawn_flame(commands, -1.0);
    let right_flame = spawn_flame(commands, 1.0);

    // Front plow dash glow bar (hidden until dashing).
    let plow_glow = commands
        .spawn((
            Mesh3d(assets.plow_glow.clone()),
            MeshMaterial3d(assets.plow_glow_mat.clone()),
            NotShadowCaster,
            Visibility::Hidden,
            Transform::from_xyz(0.39, 0.17, 0.0),
            ChildOf(pivot),
            DisableReplicateHierarchy,
        ))
        .id();

    RammerRig {
        pivot,
        left_flame,
        right_flame,
        plow_glow,
    }
}

fn attach_car_visuals(
    cars: Query<(Entity, &SumoCar, &SumoCarState), Without<CarVisual>>,
    assets: Option<Res<SumoCarAssets>>,
    local_client: Query<
        &lightyear::prelude::LocalId,
        (
            With<lightyear::prelude::Client>,
            With<lightyear::prelude::Connected>,
        ),
    >,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let local_id = local_peer_id(&local_client);
    for (entity, car, state) in &cars {
        let color = player_color(car.color);
        let rig = spawn_rammer_meshes(&mut commands, &mut materials, &assets, color, true);
        let shadow = commands
            .spawn((
                Mesh3d(assets.shadow.clone()),
                MeshMaterial3d(assets.shadow_mat.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, SHADOW_HEIGHT, 0.0)
                    .with_rotation(flat_on_floor())
                    .with_scale(Vec3::new(1.12, 0.86, 1.0)),
                DisableReplicateHierarchy,
            ))
            .id();
        commands
            .entity(entity)
            .insert((
                CarVisual {
                    body_pivot: rig.pivot,
                    left_flame: rig.left_flame,
                    right_flame: rig.right_flame,
                    plow_glow: rig.plow_glow,
                    pitch: 0.0,
                    roll: 0.0,
                },
                Transform::from_translation(to_world(state.position, 0.0))
                    .with_rotation(car_rotation(state.heading)),
                Visibility::default(),
            ))
            .add_children(&[rig.pivot, shadow]);

        if local_id == Some(car.owner) {
            commands.spawn((
                Mesh3d(assets.local_ring.clone()),
                MeshMaterial3d(assets.local_ring_mat.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, SHADOW_HEIGHT + 0.005, 0.0).with_rotation(flat_on_floor()),
                ChildOf(entity),
                DisableReplicateHierarchy,
            ));
        }
    }
}

fn shown_car_state(
    state: SumoCarState,
    previous: Option<&PreviousTick<SumoCarState>>,
    overstep: f32,
) -> SumoCarState {
    let previous = previous
        .filter(|PreviousTick(prev)| prev.position.distance(state.position) <= CAR_RESET_STEP);
    smoothed(&state, previous, overstep)
}

fn sync_car_transform(
    fixed: Res<Time<Fixed>>,
    mut cars: Query<Smoothed<SumoCarState>, With<SumoCar>>,
) {
    for (state, previous, mut transform) in &mut cars {
        let shown = shown_car_state(*state, previous, fixed.overstep_fraction());
        transform.translation = to_world(shown.position, 0.0);
        transform.rotation = car_rotation(shown.heading);
    }
}

fn update_dash_effects(
    time: Res<Time>,
    mut cars: Query<(&SumoCarState, &mut CarVisual), With<SumoCar>>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<SumoCar>>,
) {
    let dt = time.delta_secs();
    let tilt_alpha = 1.0 - (-TILT_RATE * dt.max(0.0)).exp();
    let flicker =
        1.0 + DASH_FLICKER * (time.elapsed_secs() * DASH_FLICKER_HZ * std::f32::consts::TAU).sin();

    for (state, mut visual) in &mut cars {
        let dashing = state.is_dashing();
        let vis = if dashing {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        for flame_entity in [visual.left_flame, visual.right_flame] {
            if let Ok((mut transform, mut visibility)) = parts.get_mut(flame_entity) {
                visibility.set_if_neq(vis);
                transform.scale = Vec3::new(1.0, flicker, 1.0);
            }
        }
        if let Ok((_, mut visibility)) = parts.get_mut(visual.plow_glow) {
            visibility.set_if_neq(vis);
        }

        // Subtle cosmetic pitch (nose up while dashing) and body roll from sideways slide.
        let forward = Vec2::from_angle(state.heading);
        let right = Vec2::new(forward.y, -forward.x);
        let slide_right = state.slide.dot(right);
        let target_pitch = if dashing { DASH_PITCH_RAD } else { 0.0 };
        let target_roll = (slide_right * ROLL_PER_SLIDE_SPEED).clamp(-MAX_ROLL_RAD, MAX_ROLL_RAD);
        visual.pitch += (target_pitch - visual.pitch) * tilt_alpha;
        visual.roll += (target_roll - visual.roll) * tilt_alpha;
        if let Ok((mut pivot, _)) = parts.get_mut(visual.body_pivot) {
            pivot.rotation =
                Quat::from_rotation_z(visual.pitch) * Quat::from_rotation_x(visual.roll);
        }
    }
}

fn sync_platform_visuals(
    time: Res<Time>,
    platform: Option<Single<&SumoPlatform>>,
    mut root: Option<Single<&mut Transform, With<PlatformRoot>>>,
    mut danger: Option<Single<(&DangerRing, &mut Visibility)>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(platform) = platform else {
        return;
    };
    if let Some(root) = root.as_deref_mut() {
        let scale = (platform.radius / INITIAL_RADIUS).max(0.05);
        root.scale = Vec3::new(scale, 1.0, scale);
    }
    if let Some((ring, mut visibility)) = danger.take().map(Single::into_inner) {
        if platform.shrinking {
            visibility.set_if_neq(Visibility::Inherited);
            let pulse = 0.5 + 0.5 * (time.elapsed_secs() * DANGER_RING_PULSE_SPEED).sin();
            if let Some(mut mat) = materials.get_mut(&ring.ring_mat) {
                mat.base_color.set_alpha(0.55 + 0.42 * pulse);
            }
            if let Some(mut mat) = materials.get_mut(&ring.halo_mat) {
                mat.base_color.set_alpha(0.18 + 0.28 * pulse);
            }
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

fn animate_braziers(time: Res<Time>, mut embers: Query<(&BrazierEmber, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (ember, mut transform) in &mut embers {
        let pulse = 0.92
            + 0.12 * (t * 6.5 + ember.phase).sin()
            + 0.06 * (t * 13.0 + ember.phase * 1.9).cos();
        transform.scale = Vec3::splat(ember.base_scale * pulse);
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};

    use bevy::math::{Vec2, Vec3};

    use super::{
        ARENA_RADIUS, CAR_TOP_HEIGHT, VIEW_ASPECT, camera_at_rest, car_rotation, to_world,
        view_angle,
    };

    #[test]
    fn the_whole_arena_is_in_view_on_any_screen() {
        let camera = camera_at_rest().to_matrix().inverse();
        let rim = (0..64).flat_map(|step| {
            let at = Vec2::from_angle(step as f32 * TAU / 64.0) * ARENA_RADIUS;
            [0.0, CAR_TOP_HEIGHT + 0.55].map(|height| Vec3::new(at.x, height, at.y))
        });
        let seen: Vec<Vec3> = rim.map(|point| camera.transform_point3(point)).collect();
        for aspect in [1.0, 4.0 / 3.0, VIEW_ASPECT, 21.0 / 9.0] {
            let half_height = (view_angle(aspect) * 0.5).tan();
            for at in &seen {
                let (x, y) = (at.x / -at.z, at.y / -at.z);
                assert!(
                    y.abs() < half_height,
                    "{at} at {aspect} (half {half_height})"
                );
                assert!(
                    x.abs() < half_height * aspect,
                    "{at} at {aspect} (half_w {})",
                    half_height * aspect
                );
            }
        }
    }

    #[test]
    fn heading_rotation_matches_2d_forward_vector() {
        for heading in [0.0, 0.4, FRAC_PI_2, PI, -FRAC_PI_2, -1.2] {
            let expected = to_world(Vec2::from_angle(heading), 0.0).normalize();
            let actual = car_rotation(heading) * Vec3::X;
            assert!(
                expected.distance(actual) < 1e-5,
                "heading {heading}: expected {expected}, got {actual}"
            );
        }
    }
}
