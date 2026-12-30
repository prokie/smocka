//! Local-only 3D visuals for Sumo: an angled diorama of a floating temple *dohyō* with a pulsing
//! shrink halo, chunky 3D sumo wrestlers (*rikishi*) wearing player-colored *mawashi* belts and
//! *chonmage* topknots, waddle footwork, double-palm *tsuppari* charge stances, corner fire
//! braziers over a deep pit, and in `visuals/` the cushion throwers beside the ring, the
//! spark/dust/tumbling effects and HUD.
//!
//! Simulation stays 2D (`Vec2`); this module maps `(x, y)` to `(x, 0, -y)` scaled by
//! [`WORLD_SCALE`] so nothing in the netcode or physics changes.

mod cushion_visuals;
mod effects;
mod hud;

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::world_serialization::{WorldAsset, WorldAssetRoot};
use lightyear::prelude::{Client, Connected, DisableReplicateHierarchy, LocalId};

use super::PHASE;
use super::config::{
    CHARGE_COOLDOWN, CHARGE_DURATION, CHARGE_SPEED, INITIAL_RADIUS, SPAWN_RADIUS, WRESTLER_RADIUS,
};
use super::round::SumoPlatform;
use super::sounds::SumoSoundsPlugin;
use super::wrestler::{SumoWrestler, SumoWrestlerState};
use cushion_visuals::CushionVisualsPlugin;
pub(crate) use cushion_visuals::{CushionLanded, CushionThrown};
use effects::EffectsPlugin;
use hud::HudPlugin;
use smocka_shared::camera::{GameplayCamera, gameplay_camera_3d};
use smocka_shared::config::network::TICK_RATE;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::gltf_models::{MaterialFinish, TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::{ShakyCamera, unfrozen};
use smocka_shared::minigames::lighting::{
    Glow, arena_shadows, brighter, color_grading, fill_light, sunlight,
};
use smocka_shared::minigames::smoothing::{
    PreviousTick, Smoothed, remember_previous_tick, smoothed,
};
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use smocka_shared::minigames::surroundings::Surroundings;
use smocka_shared::minigames::world_bar::{
    WorldBar, WorldBarMaterial, WorldBarMesh, spawn_world_bar,
};
use smocka_shared::players::{local_peer_id, player_color};

/// Metres per 2D world unit (20 2D units = 1.0 m).
pub(super) const WORLD_SCALE: f32 = 0.05;

const WRESTLER_BODY_GLB: &str = "minigames/sumo/wrestler_body.glb";
const WRESTLER_LEG_GLB: &str = "minigames/sumo/wrestler_leg.glb";
const WRESTLER_ARM_GLB: &str = "minigames/sumo/wrestler_arm.glb";
/// Starting platform radius in 3D metres.
pub(super) const ARENA_RADIUS: f32 = INITIAL_RADIUS * WORLD_SCALE;
const SPAWN_RADIUS_3D: f32 = SPAWN_RADIUS * WORLD_SCALE;
/// Wrestler collision radius in 3D metres.
pub(super) const WRESTLER_RADIUS_3D: f32 = WRESTLER_RADIUS * WORLD_SCALE;
/// Height of a wrestler's topknot above the deck, used for camera framing and tags.
pub(super) const WRESTLER_TOP_HEIGHT: f32 = 1.32;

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

const SKIN_COLOR: Color = Color::srgb(0.95, 0.77, 0.64);
const HAIR_COLOR: Color = Color::srgb(0.10, 0.10, 0.13);
const EYE_COLOR: Color = Color::srgb(0.09, 0.09, 0.12);
const CHARGE_AURA_COLOR: Color = Color::srgba(1.0, 0.68, 0.18, 0.78);
const SHADOW_COLOR: Color = Color::srgba(0.02, 0.02, 0.04, 0.55);

/// Together with the sun and the fill light, dim enough that the wrestlers' belts keep their players'
/// colours. Much more, and tonemapping fades every colour towards white.
const AMBIENT_BRIGHTNESS: f32 = 155.0;
const SUN_COLOR: Color = Color::srgb(1.0, 0.96, 0.89);
const SUN_ILLUMINANCE: f32 = 4_400.0;
const SUN_FROM: Vec3 = Vec3::new(6.0, 22.0, 8.0);
/// Moonlight on the side of the wrestlers away from the sun.
const FILL_COLOR: Color = Color::srgb(0.50, 0.64, 1.0);
const FILL_ILLUMINANCE: f32 = 1_000.0;
const FILL_FROM: Vec3 = Vec3::new(-12.0, 9.0, 4.0);

/// What lights the wrestlers from all around: a night sky, the glow of the braziers, and the clay.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.42, 0.46, 0.66),
    horizon: Color::srgb(0.32, 0.28, 0.38),
    walls: Color::srgb(0.56, 0.35, 0.22),
    ground: CLAY_MAIN_COLOR,
    wall_height: 0.12,
    sun_glow: Color::linear_rgb(1.0, 0.92, 0.80),
    toward_sun: SUN_FROM,
};

/// What's brighter than this glows: well over chalk in the sun, so the braziers' glow stays close to
/// them.
const GLOW: Glow = Glow {
    above: 4.0,
    strength: 0.35,
};
/// Makes up for the colour that tonemapping takes away.
const SATURATION: f32 = 1.30;
/// How much brighter than their colours the things that glow are.
const EMBER_GLOW: f32 = 7.0;
const CHARGE_AURA_GLOW: f32 = 6.0;

/// The pit fades into the dark between these distances from the camera, in metres. Everything on
/// the dohyō is nearer.
const PIT_FADE: (f32, f32) = (30.0, 47.0);

/// Fixed angled diorama camera: high enough to read the whole circular ring cleanly, low enough to
/// show the chunky 3D wrestlers, *mawashi* belts, topknots, and dramatic ring-outs.
pub(super) const CAMERA_EYE: Vec3 = Vec3::new(0.0, 18.5, 14.0);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, -0.2, 0.8);
/// How far a hard hit can shake it, in metres.
const CAMERA_SHAKE_REACH: f32 = 0.34;
/// Vertical half-height tangent at 16:9 so the entire arena (plus wrestlers at the rim) fits.
const VIEW_HALF_HEIGHT: f32 = 0.43;
const VIEW_ASPECT: f32 = 16.0 / 9.0;

/// A wrestler moved further than this in one tick was reset to spawn for the next round.
const WRESTLER_RESET_STEP: f32 = 2.0 * CHARGE_SPEED / TICK_RATE as f32;

const DANGER_RING_PULSE_SPEED: f32 = 7.0;
const CHARGE_PITCH_RAD: f32 = 0.24;
const MAX_TILT_RAD: f32 = 0.18;
const TILT_PER_KNOCKBACK: f32 = 0.0010;
const POSE_RATE: f32 = 14.0;
const WADDLE_FREQ: f32 = 0.095;
const WADDLE_STRIDE: f32 = 0.36;
const WADDLE_ROLL: f32 = 0.07;

const DECK_LINE_HEIGHT: f32 = 0.012;
const SHADOW_HEIGHT: f32 = 0.02;
const PIT_Y: f32 = -11.0;

/// Maps a 2D simulation position to 3D diorama coordinates at height `y`.
pub(super) fn to_world(pos: Vec2, y: f32) -> Vec3 {
    Vec3::new(pos.x * WORLD_SCALE, y, -pos.y * WORLD_SCALE)
}

/// Converts a 2D anticlockwise facing (`0` = `+x`) to a 3D Y-axis rotation.
pub(super) fn facing_rotation(facing: f32) -> Quat {
    Quat::from_rotation_y(facing)
}

/// Lies a flat 2D primitive mesh (such as `Circle` or `Annulus`) flat on the XZ floor.
fn flat_on_floor() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// Procedural fallback meshes and materials for the wrestler body when `wrestler_body.glb` is
/// absent.
struct ProceduralWrestlerBody {
    torso: Handle<Mesh>,
    head: Handle<Mesh>,
    hair_cap: Handle<Mesh>,
    topknot_stem: Handle<Mesh>,
    topknot_bun: Handle<Mesh>,
    headband: Handle<Mesh>,
    eye: Handle<Mesh>,
    brow: Handle<Mesh>,
    mawashi: Handle<Mesh>,
    musubi: Handle<Mesh>,
    sagari: Handle<Mesh>,
    skin_mat: Handle<StandardMaterial>,
    hair_mat: Handle<StandardMaterial>,
    eye_mat: Handle<StandardMaterial>,
}

enum WrestlerBodyModel {
    Glb(Handle<WorldAsset>),
    Procedural(Box<ProceduralWrestlerBody>),
}

enum WrestlerLegModel {
    Glb(Handle<WorldAsset>),
    Procedural {
        mesh: Handle<Mesh>,
        skin_mat: Handle<StandardMaterial>,
    },
}

enum WrestlerArmModel {
    Glb(Handle<WorldAsset>),
    Procedural {
        arm_mesh: Handle<Mesh>,
        hand_mesh: Handle<Mesh>,
        skin_mat: Handle<StandardMaterial>,
    },
}

/// Shared meshes and materials for spawning 3D sumo wrestlers (live wrestlers and ring-outs).
#[derive(Resource)]
pub(super) struct SumoWrestlerAssets {
    body: WrestlerBodyModel,
    leg: WrestlerLegModel,
    arm: WrestlerArmModel,
    charge_aura: Handle<Mesh>,
    shadow: Handle<Mesh>,
    local_ring: Handle<Mesh>,
    charge_aura_mat: Handle<StandardMaterial>,
    shadow_mat: Handle<StandardMaterial>,
    local_ring_mat: Handle<StandardMaterial>,
}

/// Animated child handles for a live 3D sumo wrestler rig.
#[derive(Component)]
pub(super) struct WrestlerVisual {
    body_pivot: Entity,
    left_leg: Entity,
    right_leg: Entity,
    left_arm: Entity,
    right_arm: Entity,
    charge_aura: Entity,
    walk_phase: f32,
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
        app.add_plugins((
            SumoSoundsPlugin,
            CushionVisualsPlugin,
            EffectsPlugin,
            HudPlugin,
        ));
        app.add_systems(
            OnEnter(PHASE),
            (load_wrestler_assets, spawn_camera_and_sun, spawn_arena),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SumoWrestlerAssets>();
        });
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<SumoWrestlerState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                fit_view,
                attach_wrestler_visuals,
                (sync_platform_visuals, animate_wrestlers, animate_braziers).run_if(unfrozen),
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (sync_wrestler_transform, sync_sumo_bars)
                .chain()
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn load_wrestler_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let body_glb = load_glb_scene(&asset_server, WRESTLER_BODY_GLB);
    let leg_glb = load_glb_scene(&asset_server, WRESTLER_LEG_GLB);
    let arm_glb = load_glb_scene(&asset_server, WRESTLER_ARM_GLB);
    let skin_mat = (body_glb.is_none() || leg_glb.is_none() || arm_glb.is_none()).then(|| {
        materials.add(StandardMaterial {
            base_color: SKIN_COLOR,
            perceptual_roughness: 0.68,
            ..default()
        })
    });

    let body = match body_glb {
        Some(scene) => WrestlerBodyModel::Glb(scene),
        None => WrestlerBodyModel::Procedural(Box::new(ProceduralWrestlerBody {
            torso: meshes.add(Sphere::new(0.46).mesh().uv(20, 14)),
            head: meshes.add(Sphere::new(0.24).mesh().uv(16, 12)),
            hair_cap: meshes.add(Sphere::new(0.246).mesh().uv(16, 10)),
            topknot_stem: meshes.add(Cylinder::new(0.068, 0.14).mesh().resolution(10)),
            topknot_bun: meshes.add(Sphere::new(0.095).mesh().uv(12, 8)),
            headband: meshes.add(
                Torus {
                    major_radius: 0.23,
                    minor_radius: 0.032,
                }
                .mesh()
                .minor_resolution(8)
                .major_resolution(20),
            ),
            eye: meshes.add(Sphere::new(0.032).mesh().uv(8, 6)),
            brow: meshes.add(Cuboid::new(0.025, 0.024, 0.09)),
            mawashi: meshes.add(
                Torus {
                    major_radius: 0.42,
                    minor_radius: 0.11,
                }
                .mesh()
                .minor_resolution(10)
                .major_resolution(24),
            ),
            musubi: meshes.add(Cuboid::new(0.18, 0.20, 0.34)),
            sagari: meshes.add(Cuboid::new(0.06, 0.24, 0.072)),
            skin_mat: skin_mat.clone().expect("allocated for body fallback"),
            hair_mat: materials.add(StandardMaterial {
                base_color: HAIR_COLOR,
                perceptual_roughness: 0.55,
                ..default()
            }),
            eye_mat: materials.add(StandardMaterial {
                base_color: EYE_COLOR,
                perceptual_roughness: 0.25,
                ..default()
            }),
        })),
    };
    let leg = match leg_glb {
        Some(scene) => WrestlerLegModel::Glb(scene),
        None => WrestlerLegModel::Procedural {
            mesh: meshes.add(Capsule3d::new(0.12, 0.22)),
            skin_mat: skin_mat.clone().expect("allocated for leg fallback"),
        },
    };
    let arm = match arm_glb {
        Some(scene) => WrestlerArmModel::Glb(scene),
        None => WrestlerArmModel::Procedural {
            arm_mesh: meshes.add(Capsule3d::new(0.105, 0.26)),
            hand_mesh: meshes.add(Sphere::new(0.115).mesh().uv(12, 8)),
            skin_mat: skin_mat.expect("allocated for arm fallback"),
        },
    };
    commands.insert_resource(SumoWrestlerAssets {
        body,
        leg,
        arm,
        charge_aura: meshes.add(
            Torus {
                major_radius: 0.62,
                minor_radius: 0.065,
            }
            .mesh()
            .minor_resolution(10)
            .major_resolution(28),
        ),
        shadow: meshes.add(Circle::new(0.56)),
        local_ring: meshes.add(Annulus::new(0.60, 0.70).mesh().resolution(48)),
        charge_aura_mat: materials.add(StandardMaterial {
            base_color: brighter(CHARGE_AURA_COLOR, CHARGE_AURA_GLOW),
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
    });
}

fn spawn_camera_and_sun(mut commands: Commands) {
    debug!("Spawning the 3D Sumo camera and lighting");
    commands.spawn((
        gameplay_camera_3d(PHASE),
        ShakyCamera::reaching(CAMERA_SHAKE_REACH),
        color_grading(0.035, SATURATION, 1.05),
        Projection::Perspective(PerspectiveProjection {
            fov: view_angle(VIEW_ASPECT),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(BACKDROP_COLOR),
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.94, 0.91, 0.96),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        DistanceFog {
            color: BACKDROP_COLOR,
            falloff: FogFalloff::Linear {
                start: PIT_FADE.0,
                end: PIT_FADE.1,
            },
            ..default()
        },
        GLOW,
        camera_at_rest(),
    ));
    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, SUN_FROM, arena_shadows()),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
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

fn spawn_arena(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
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
        // It's further away than the shadows reach (see `arena_shadows`): they'd be cut off.
        NotShadowReceiver,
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
        base_color: brighter(BRAZIER_EMBER_COLOR, EMBER_GLOW),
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

    // Floating circular dohyō scaled in X and Z as the ring shrinks (Y stays 1.0).
    let clay =
        |grain_materials: &mut Assets<SurfaceGrainMaterial>, color: Color, roughness: f32| {
            grain_materials.add(SurfaceGrainMaterial {
                base: StandardMaterial {
                    base_color: color,
                    perceptual_roughness: roughness,
                    ..default()
                },
                extension: SurfaceGrain::clay(),
            })
        };
    let clay_main = clay(&mut grain_materials, CLAY_MAIN_COLOR, 0.88);
    let clay_outer = clay(&mut grain_materials, CLAY_OUTER_COLOR, 0.92);
    let clay_inner = clay(&mut grain_materials, CLAY_INNER_COLOR, 0.84);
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
            platform.spawn((
                Mesh3d(meshes.add(Cylinder::new(ARENA_RADIUS, 0.28).mesh().resolution(96))),
                MeshMaterial3d(clay_main),
                Transform::from_xyz(0.0, -0.14, 0.0),
            ));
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
            platform.spawn((
                Mesh3d(meshes.add(Circle::new(SPAWN_RADIUS_3D - 0.14).mesh().resolution(84))),
                MeshMaterial3d(clay_inner),
                NotShadowCaster,
                Transform::from_xyz(0.0, DECK_LINE_HEIGHT * 0.4, 0.0)
                    .with_rotation(flat_on_floor()),
            ));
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
            let marker_mesh = meshes.add(Cuboid::new(0.46, 0.12, 0.46));
            for angle in [0.0_f32, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                let pos = Vec2::from_angle(angle) * (ARENA_RADIUS + 0.02);
                platform.spawn((
                    Mesh3d(marker_mesh.clone()),
                    MeshMaterial3d(crimson.clone()),
                    Transform::from_xyz(pos.x, 0.16, pos.y)
                        .with_rotation(Quat::from_rotation_y(FRAC_PI_4)),
                ));
            }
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

/// Entities returned when spawning a 3D sumo wrestler rig.
pub(super) struct WrestlerRig {
    pub(super) pivot: Entity,
    pub(super) left_leg: Entity,
    pub(super) right_leg: Entity,
    pub(super) left_arm: Entity,
    pub(super) right_arm: Entity,
    pub(super) charge_aura: Entity,
}

/// Spawns a chunky stylized 3D sumo wrestler (*rikishi*) wearing a player-colored *mawashi* belt,
/// *sagari* apron strips, *hachimaki* headband, and *chonmage* topknot facing `+X`.
pub(super) fn spawn_wrestler_meshes(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    assets: &SumoWrestlerAssets,
    color: Color,
    cast_shadows: bool,
) -> WrestlerRig {
    let tint = TeamColorTint {
        color,
        no_shadow: !cast_shadows,
        depth_bias: 0.0,
        finish: MaterialFinish::Satin,
    };

    let pivot = commands
        .spawn((
            Transform::default(),
            Visibility::default(),
            DisableReplicateHierarchy,
        ))
        .id();

    match &assets.body {
        WrestlerBodyModel::Glb(body_scene) => {
            commands.spawn((
                WorldAssetRoot(body_scene.clone()),
                tint,
                Transform::IDENTITY,
                ChildOf(pivot),
                DisableReplicateHierarchy,
            ));
        }
        WrestlerBodyModel::Procedural(body) => {
            let mawashi_mat = materials.add(StandardMaterial {
                base_color: color,
                perceptual_roughness: 0.44,
                clearcoat: 0.30,
                clearcoat_perceptual_roughness: 0.26,
                ..default()
            });
            let mut add_part =
                |mesh: Handle<Mesh>, mat: Handle<StandardMaterial>, transform: Transform| {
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

            // Big plump torso / belly.
            add_part(
                body.torso.clone(),
                body.skin_mat.clone(),
                Transform::from_xyz(0.0, 0.56, 0.0).with_scale(Vec3::new(0.96, 0.90, 1.06)),
            );

            // Player-colored mawashi belt, chunky back knot (musubi), and front sagari apron strips.
            add_part(
                body.mawashi.clone(),
                mawashi_mat.clone(),
                Transform::from_xyz(0.0, 0.44, 0.0).with_scale(Vec3::new(0.96, 1.0, 1.04)),
            );
            add_part(
                body.musubi.clone(),
                mawashi_mat.clone(),
                Transform::from_xyz(-0.44, 0.46, 0.0),
            );
            for z in [-0.12_f32, 0.0, 0.12] {
                add_part(
                    body.sagari.clone(),
                    mawashi_mat.clone(),
                    Transform::from_xyz(0.41, 0.34, z),
                );
            }

            // Round head, black hair cap, player-colored headband, chonmage topknot, eyes & angry brows.
            add_part(
                body.head.clone(),
                body.skin_mat.clone(),
                Transform::from_xyz(0.05, 0.98, 0.0),
            );
            add_part(
                body.hair_cap.clone(),
                body.hair_mat.clone(),
                Transform::from_xyz(-0.02, 1.03, 0.0).with_scale(Vec3::new(0.96, 0.92, 0.98)),
            );
            add_part(
                body.headband.clone(),
                mawashi_mat,
                Transform::from_xyz(0.04, 1.06, 0.0),
            );
            add_part(
                body.topknot_stem.clone(),
                body.hair_mat.clone(),
                Transform::from_xyz(0.01, 1.22, 0.0).with_rotation(Quat::from_rotation_z(-0.22)),
            );
            add_part(
                body.topknot_bun.clone(),
                body.hair_mat.clone(),
                Transform::from_xyz(0.04, 1.28, 0.0).with_scale(Vec3::new(1.25, 0.72, 0.90)),
            );
            for side in [-1.0_f32, 1.0] {
                add_part(
                    body.eye.clone(),
                    body.eye_mat.clone(),
                    Transform::from_xyz(0.255, 0.995, side * 0.085),
                );
                add_part(
                    body.brow.clone(),
                    body.hair_mat.clone(),
                    Transform::from_xyz(0.26, 1.045, side * 0.088)
                        .with_rotation(Quat::from_rotation_x(-side * 0.35)),
                );
            }
        }
    }

    // Two stout legs.
    let spawn_leg = |commands: &mut Commands, side: f32| match &assets.leg {
        WrestlerLegModel::Glb(scene) => commands
            .spawn((
                WorldAssetRoot(scene.clone()),
                tint,
                Transform::from_xyz(-0.02, 0.21, side * 0.22),
                ChildOf(pivot),
                DisableReplicateHierarchy,
            ))
            .id(),
        WrestlerLegModel::Procedural { mesh, skin_mat } => {
            let mut entity = commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(skin_mat.clone()),
                Transform::from_xyz(-0.02, 0.21, side * 0.22),
                ChildOf(pivot),
                DisableReplicateHierarchy,
            ));
            if !cast_shadows {
                entity.insert(NotShadowCaster);
            }
            entity.id()
        }
    };
    let left_leg = spawn_leg(commands, -1.0);
    let right_leg = spawn_leg(commands, 1.0);

    // Two chunky arms with round palms that thrust forward during a Sumo Charge.
    let spawn_arm = |commands: &mut Commands, side: f32| {
        let arm_pivot = commands
            .spawn((
                Transform::from_xyz(0.08, 0.68, side * 0.43),
                Visibility::default(),
                ChildOf(pivot),
                DisableReplicateHierarchy,
            ))
            .id();
        match &assets.arm {
            WrestlerArmModel::Glb(scene) => {
                commands.spawn((
                    WorldAssetRoot(scene.clone()),
                    tint,
                    Transform::IDENTITY,
                    ChildOf(arm_pivot),
                    DisableReplicateHierarchy,
                ));
            }
            WrestlerArmModel::Procedural {
                arm_mesh,
                hand_mesh,
                skin_mat,
            } => {
                let mut upper = commands.spawn((
                    Mesh3d(arm_mesh.clone()),
                    MeshMaterial3d(skin_mat.clone()),
                    Transform::from_xyz(0.18, -0.02, side * 0.05)
                        .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                    ChildOf(arm_pivot),
                    DisableReplicateHierarchy,
                ));
                if !cast_shadows {
                    upper.insert(NotShadowCaster);
                }
                let mut hand = commands.spawn((
                    Mesh3d(hand_mesh.clone()),
                    MeshMaterial3d(skin_mat.clone()),
                    Transform::from_xyz(0.36, -0.02, side * 0.05),
                    ChildOf(arm_pivot),
                    DisableReplicateHierarchy,
                ));
                if !cast_shadows {
                    hand.insert(NotShadowCaster);
                }
            }
        }
        arm_pivot
    };
    let left_arm = spawn_arm(commands, -1.0);
    let right_arm = spawn_arm(commands, 1.0);

    // Glowing golden aura ring shown during an active Sumo Charge.
    let charge_aura = commands
        .spawn((
            Mesh3d(assets.charge_aura.clone()),
            MeshMaterial3d(assets.charge_aura_mat.clone()),
            NotShadowCaster,
            Visibility::Hidden,
            Transform::from_xyz(0.10, 0.48, 0.0),
            ChildOf(pivot),
            DisableReplicateHierarchy,
        ))
        .id();

    WrestlerRig {
        pivot,
        left_leg,
        right_leg,
        left_arm,
        right_arm,
        charge_aura,
    }
}

#[derive(Component)]
struct SumoChargeBar(Entity);

fn attach_wrestler_visuals(
    wrestlers: Query<(Entity, &SumoWrestler, &SumoWrestlerState), Without<WrestlerVisual>>,
    assets: Option<Res<SumoWrestlerAssets>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    bar_mesh: Option<Res<WorldBarMesh>>,
    mut bar_materials: Option<ResMut<Assets<WorldBarMaterial>>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let local_id = local_peer_id(&local_client);
    for (entity, wrestler, state) in &wrestlers {
        let color = player_color(wrestler.color);
        let rig = spawn_wrestler_meshes(&mut commands, &mut materials, &assets, color, true);
        let shadow = commands
            .spawn((
                Mesh3d(assets.shadow.clone()),
                MeshMaterial3d(assets.shadow_mat.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, SHADOW_HEIGHT, 0.0).with_rotation(flat_on_floor()),
                DisableReplicateHierarchy,
            ))
            .id();
        commands
            .entity(entity)
            .insert((
                WrestlerVisual {
                    body_pivot: rig.pivot,
                    left_leg: rig.left_leg,
                    right_leg: rig.right_leg,
                    left_arm: rig.left_arm,
                    right_arm: rig.right_arm,
                    charge_aura: rig.charge_aura,
                    walk_phase: 0.0,
                    pitch: 0.0,
                    roll: 0.0,
                },
                Transform::from_translation(to_world(state.position, 0.0))
                    .with_rotation(facing_rotation(state.facing)),
                Visibility::default(),
                EmoteAnchor::head_3d(wrestler.owner, 1.65),
            ))
            .add_children(&[rig.pivot, shadow]);

        if local_id == Some(wrestler.owner) {
            commands.spawn((
                Mesh3d(assets.local_ring.clone()),
                MeshMaterial3d(assets.local_ring_mat.clone()),
                NotShadowCaster,
                Transform::from_xyz(0.0, SHADOW_HEIGHT + 0.006, 0.0).with_rotation(flat_on_floor()),
                ChildOf(entity),
                DisableReplicateHierarchy,
            ));
        }

        if let (Some(bar_mesh), Some(bar_materials)) =
            (bar_mesh.as_deref(), bar_materials.as_deref_mut())
        {
            let charge_bar = spawn_world_bar(
                &mut commands,
                bar_mesh,
                bar_materials,
                WorldBar::new(Vec2::new(0.74, 0.09), Color::srgb(1.0, 0.72, 0.18)),
                to_world(state.position, WRESTLER_TOP_HEIGHT + 0.24),
                PHASE,
            );
            commands.entity(charge_bar).insert(SumoChargeBar(entity));
        }
    }
}

fn sync_sumo_bars(
    wrestlers: Query<(&SumoWrestlerState, &Transform), With<SumoWrestler>>,
    mut bars: Query<
        (
            &SumoChargeBar,
            &mut WorldBar,
            &mut Transform,
            &mut Visibility,
        ),
        Without<SumoWrestler>,
    >,
) {
    for (SumoChargeBar(target), mut bar, mut tf, mut vis) in &mut bars {
        let Ok((state, w_tf)) = wrestlers.get(*target) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        if state.charge_remaining > 0.0 {
            let frac = (state.charge_remaining / CHARGE_DURATION).clamp(0.0, 1.0);
            bar.set_fill(frac);
            bar.fill_color = Color::srgb(1.0, 0.72, 0.18);
            tf.translation = w_tf.translation + Vec3::Y * (WRESTLER_TOP_HEIGHT + 0.24);
            vis.set_if_neq(Visibility::Inherited);
        } else if state.charge_cooldown > 0.0 {
            let frac = (1.0 - state.charge_cooldown / CHARGE_COOLDOWN).clamp(0.0, 1.0);
            bar.reset_fill(frac);
            bar.fill_color = Color::srgb(0.32, 0.80, 1.0);
            tf.translation = w_tf.translation + Vec3::Y * (WRESTLER_TOP_HEIGHT + 0.24);
            vis.set_if_neq(Visibility::Inherited);
        } else {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

fn shown_wrestler_state(
    state: SumoWrestlerState,
    previous: Option<&PreviousTick<SumoWrestlerState>>,
    overstep: f32,
) -> SumoWrestlerState {
    let previous = previous
        .filter(|PreviousTick(prev)| prev.position.distance(state.position) <= WRESTLER_RESET_STEP);
    smoothed(&state, previous, overstep)
}

fn sync_wrestler_transform(
    fixed: Res<Time<Fixed>>,
    mut wrestlers: Query<Smoothed<SumoWrestlerState>, With<SumoWrestler>>,
) {
    for (state, previous, mut transform) in &mut wrestlers {
        let shown = shown_wrestler_state(*state, previous, fixed.overstep_fraction());
        transform.translation = to_world(shown.position, 0.0);
        transform.rotation = facing_rotation(shown.heading());
    }
}

trait FacingExt {
    fn heading(self) -> f32;
}

impl FacingExt for SumoWrestlerState {
    fn heading(self) -> f32 {
        self.facing
    }
}

fn animate_wrestlers(
    time: Res<Time>,
    mut wrestlers: Query<(&SumoWrestlerState, &mut WrestlerVisual), With<SumoWrestler>>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<SumoWrestler>>,
) {
    let dt = time.delta_secs();
    let alpha = 1.0 - (-POSE_RATE * dt.max(0.0)).exp();
    let pulse = 1.0 + 0.14 * (time.elapsed_secs() * 14.0).sin();

    for (state, mut visual) in &mut wrestlers {
        let charging = state.is_charging();
        let speed = state.velocity.length();
        visual.walk_phase = (visual.walk_phase + speed * WADDLE_FREQ * dt).rem_euclid(TAU);
        let stride = if speed > 10.0 {
            visual.walk_phase.sin() * WADDLE_STRIDE * (speed / 145.0).clamp(0.3, 1.3)
        } else {
            0.0
        };
        let waddle_roll = if speed > 10.0 {
            visual.walk_phase.sin() * WADDLE_ROLL
        } else {
            0.0
        };

        // Lean forward into a charge; tilt slightly from knockback.
        let forward = Vec2::from_angle(state.facing);
        let right = Vec2::new(forward.y, -forward.x);
        let knock_right = state.knockback.dot(right);
        let target_pitch = if charging { -CHARGE_PITCH_RAD } else { 0.0 };
        let target_roll =
            waddle_roll + (knock_right * TILT_PER_KNOCKBACK).clamp(-MAX_TILT_RAD, MAX_TILT_RAD);
        visual.pitch += (target_pitch - visual.pitch) * alpha;
        visual.roll += (target_roll - visual.roll) * alpha;

        if let Ok((mut pivot, _)) = parts.get_mut(visual.body_pivot) {
            pivot.rotation =
                Quat::from_rotation_z(visual.pitch) * Quat::from_rotation_x(visual.roll);
            pivot.translation.y = if speed > 10.0 {
                (visual.walk_phase * 2.0).sin().abs() * 0.055
            } else {
                0.0
            };
        }

        // Alternating waddle steps.
        if let Ok((mut left_leg, _)) = parts.get_mut(visual.left_leg) {
            left_leg.translation.x = -0.02 + stride * 0.35;
        }
        if let Ok((mut right_leg, _)) = parts.get_mut(visual.right_leg) {
            right_leg.translation.x = -0.02 - stride * 0.35;
        }

        // Arms swing slightly in guard stance, or thrust straight ahead during a Sumo Charge.
        let arm_reach = if charging { 0.16 } else { 0.0 };
        let arm_swing = if charging { 0.0 } else { stride * 0.28 };
        if let Ok((mut left_arm, _)) = parts.get_mut(visual.left_arm) {
            left_arm.translation.x = 0.08 + arm_reach - arm_swing;
        }
        if let Ok((mut right_arm, _)) = parts.get_mut(visual.right_arm) {
            right_arm.translation.x = 0.08 + arm_reach + arm_swing;
        }

        // Glowing aura while charging.
        if let Ok((mut aura, mut vis)) = parts.get_mut(visual.charge_aura) {
            vis.set_if_neq(if charging {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
            aura.scale = Vec3::splat(pulse);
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
        ARENA_RADIUS, PIT_FADE, VIEW_ASPECT, WRESTLER_TOP_HEIGHT, camera_at_rest, facing_rotation,
        to_world, view_angle,
    };
    use smocka_shared::minigames::lighting::ARENA_SHADOW_DISTANCE;

    #[test]
    fn the_whole_arena_is_in_view_on_any_screen() {
        let camera = camera_at_rest().to_matrix().inverse();
        let rim = (0..64).flat_map(|step| {
            let at = Vec2::from_angle(step as f32 * TAU / 64.0) * ARENA_RADIUS;
            [0.0, WRESTLER_TOP_HEIGHT + 0.35].map(|height| Vec3::new(at.x, height, at.y))
        });
        let seen: Vec<Vec3> = rim.map(|point| camera.transform_point3(point)).collect();
        for at in &seen {
            assert!(-at.z < ARENA_SHADOW_DISTANCE, "{at} is too far for shadows");
            assert!(at.length() < PIT_FADE.0, "{at} fades like the pit");
        }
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
    fn facing_rotation_matches_2d_forward_vector() {
        for facing in [0.0, 0.4, FRAC_PI_2, PI, -FRAC_PI_2, -1.2] {
            let expected = to_world(Vec2::from_angle(facing), 0.0).normalize();
            let actual = facing_rotation(facing) * Vec3::X;
            assert!(
                expected.distance(actual) < 1e-5,
                "facing {facing}: expected {expected}, got {actual}"
            );
        }
    }
}
