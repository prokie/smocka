//! Live 3D twilight diorama behind every menu, lobby, and waiting screen.
//!
//! Reuses `smocka`'s own minigame `.glb` models, [`SurfaceGrainMaterial`], [`StylizedWaterMaterial`],
//! [`WindSwayTarget`], and [`Surroundings`] to stage a floating party island with orbiting race
//! cars, a jogging runner, swaying pines and medieval banners, flickering braziers, a heroic
//! knight, a stomping sumo wrestler, and drifting 3D fireflies. Isolated on [`MENU_SCENE_LAYER`]
//! and automatically deactivated whenever a [`GameplayCamera`] exists so minigames run unhindered.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::NotShadowCaster;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::world_serialization::WorldAssetRoot;

use crate::camera::{
    GameplayCamera, MENU_SCENE_LAYER, MenuBackdropCamera, VignetteBase, default_vignette,
};
use crate::minigames::gltf_models::{MaterialFinish, TeamColorTint, load_glb_scene};
use crate::minigames::lighting::{Glow, arena_shadows, brighter, fill_light, sunlight};
use crate::minigames::model::Model;
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::surroundings::Surroundings;
use crate::minigames::water::{StylizedWater, StylizedWaterMaterial};
use crate::minigames::wind_sway::{WindSway, WindSwayTarget};
use crate::players::PLAYER_COLORS;

/// Behind all menu screens, overlays and notices (which keep the default `GlobalZIndex(0)`).
const BACKGROUND_Z_INDEX: i32 = -10;
/// Soft translucent twilight veil over the 3D diorama so white menu text stays crisp everywhere.
const SCRIM_COLOR: Color = Color::srgba(0.03, 0.05, 0.11, 0.34);

const SKY_COLOR: Color = Color::srgb(0.07, 0.13, 0.25);
const GRASS_COLOR: Color = Color::srgb(0.24, 0.54, 0.30);
const HILL_COLOR: Color = Color::srgb(0.28, 0.60, 0.34);
const SAND_COLOR: Color = Color::srgb(0.76, 0.67, 0.48);
const CLIFF_COLOR: Color = Color::srgb(0.30, 0.26, 0.25);
const TRACK_COLOR: Color = Color::srgb(0.22, 0.24, 0.30);
const CLAY_COLOR: Color = Color::srgb(0.46, 0.36, 0.28);
const CHALK_COLOR: Color = Color::srgb(0.92, 0.89, 0.82);
const DAIS_COLOR: Color = Color::srgb(0.46, 0.47, 0.52);
const CRYSTAL_COLOR: Color = Color::srgb(0.32, 0.88, 1.0);
const FLAME_COLOR: Color = Color::srgb(1.0, 0.56, 0.14);

const SUN_COLOR: Color = Color::srgb(1.0, 0.84, 0.64);
const SUN_ILLUMINANCE: f32 = 12_500.0;
const SUN_FROM: Vec3 = Vec3::new(14.0, 18.0, 12.0);
const FILL_COLOR: Color = Color::srgb(0.42, 0.62, 0.96);
const FILL_ILLUMINANCE: f32 = 2_600.0;
const FILL_FROM: Vec3 = Vec3::new(-16.0, 10.0, -10.0);

const MENU_SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.10, 0.22, 0.46),
    horizon: Color::srgb(0.48, 0.36, 0.44),
    walls: Color::srgb(0.18, 0.26, 0.38),
    ground: Color::srgb(0.08, 0.22, 0.36),
    wall_height: 0.14,
    sun_glow: Color::linear_rgb(1.5, 1.0, 0.65),
    toward_sun: SUN_FROM,
};

const CAR_GLB: &str = "minigames/racing/car.glb";
const TREE_GLB: &str = "minigames/racing/tree.glb";
const PINE_GLB: &str = "minigames/skiing/pine.glb";
const ROCK_GLB: &str = "minigames/skiing/rock.glb";
const CABIN_GLB: &str = "minigames/skiing/cabin.glb";
const GATE_FLAG_GLB: &str = "minigames/skiing/gate_flag.glb";
const KNIGHT_GLB: &str = "minigames/melee/knight.glb";
const LONGSWORD_GLB: &str = "minigames/melee/longsword.glb";
const SHIELD_GLB: &str = "minigames/melee/heater_shield.glb";
const BANNER_GLB: &str = "minigames/melee/banner.glb";
const BRAZIER_GLB: &str = "minigames/melee/brazier.glb";
const WRESTLER_GLB: &str = "minigames/sumo/wrestler_body.glb";
const RUNNER_GLB: &str = "minigames/dodge/runner.glb";
const CANNON_STAND_GLB: &str = "minigames/dodge/cannon_stand.glb";
const CANNON_BARREL_GLB: &str = "minigames/dodge/cannon_barrel.glb";

const FIREFLY_COUNT: usize = 22;
const CAMERA_ORBIT_RADIUS: f32 = 17.5;
const CAMERA_BASE_HEIGHT: f32 = 8.4;
const CAMERA_ORBIT_SPEED: f32 = 0.048;
const CAMERA_LOOK_AT: Vec3 = Vec3::new(0.0, 0.7, 0.0);
const TRACK_RADIUS: f32 = 7.4;

/// Root UI contrast scrim behind all menu screens; hidden while a minigame is playing.
#[derive(Component)]
struct MenuBackground;

/// Root entity for the 3D menu diorama; hidden while a minigame is playing.
#[derive(Component)]
struct MenuSceneRoot;

/// A racing car smoothly circling the island's outer ring road.
#[derive(Component, Clone, Copy)]
struct OrbitingCar {
    radius: f32,
    speed: f32,
    phase: f32,
    height: f32,
}

/// A dodge/obstacle-course runner jogging and hopping around an inner path.
#[derive(Component, Clone, Copy)]
struct OrbitingRunner {
    radius: f32,
    speed: f32,
    phase: f32,
    base_y: f32,
}

/// A minigame character or prop doing a gentle idle animation (breathing, stomping, or sweeping).
#[derive(Component, Clone, Copy)]
struct IdleCameo {
    base_pos: Vec3,
    base_yaw: f32,
    bob_amp: f32,
    bob_speed: f32,
    sway_amp: f32,
    sway_speed: f32,
    phase: f32,
}

/// Rotating glowing crystal landmark at the center of the island.
#[derive(Component)]
struct SpinningCrystal {
    base_y: f32,
}

/// Flickering brazier flame cone.
#[derive(Component)]
struct MenuFlame {
    phase: f32,
}

/// One warm 3D firefly mote drifting gently around the twilight island.
#[derive(Component, Clone, Copy)]
struct MenuFirefly {
    angle: f32,
    radius: f32,
    y: f32,
    rise_speed: f32,
    orbit_speed: f32,
    pulse_speed: f32,
    phase: f32,
    base_scale: f32,
}

/// Spawns and animates the living 3D diorama behind menus, hiding it during minigames.
pub(super) struct MenuBackgroundPlugin;

impl Plugin for MenuBackgroundPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_menu_background);
        app.add_systems(
            Update,
            (
                propagate_menu_render_layer,
                animate_menu_camera,
                animate_menu_diorama,
            )
                .run_if(no_gameplay_camera),
        );
        app.add_systems(PostUpdate, sync_background_visibility);
    }
}

fn no_gameplay_camera(gameplay: Query<(), With<GameplayCamera>>) -> bool {
    gameplay.is_empty()
}

fn menu_layer() -> RenderLayers {
    RenderLayers::layer(MENU_SCENE_LAYER)
}

#[allow(clippy::too_many_arguments)]
fn spawn_menu_background(
    assets: Option<Res<AssetServer>>,
    mut meshes: Option<ResMut<Assets<Mesh>>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut grain_materials: Option<ResMut<Assets<SurfaceGrainMaterial>>>,
    mut water_materials: Option<ResMut<Assets<StylizedWaterMaterial>>>,
    mut commands: Commands,
) {
    // Soft dark UI veil so white menu text stays crisp over bright highlights.
    commands.spawn((
        MenuBackground,
        GlobalZIndex(BACKGROUND_Z_INDEX),
        Pickable::IGNORE,
        BackgroundColor(SCRIM_COLOR),
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..default()
        },
    ));

    let (Some(assets), Some(meshes), Some(materials)) = (
        assets.as_deref(),
        meshes.as_deref_mut(),
        materials.as_deref_mut(),
    ) else {
        return;
    };

    let layer = menu_layer();

    // Orbiting 3D backdrop camera isolated to MENU_SCENE_LAYER.
    commands.spawn((
        MenuBackdropCamera,
        Camera3d::default(),
        Camera {
            order: 0,
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        layer.clone(),
        Tonemapping::AgX,
        default_vignette(),
        VignetteBase::DEFAULT,
        Glow {
            above: 2.6,
            strength: 0.38,
        },
        MENU_SURROUNDINGS,
        AmbientLight {
            color: Color::srgb(0.54, 0.62, 0.84),
            brightness: 380.0,
            ..default()
        },
        DistanceFog {
            color: SKY_COLOR,
            falloff: FogFalloff::Linear {
                start: 28.0,
                end: 68.0,
            },
            ..default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 40.0_f32.to_radians(),
            ..default()
        }),
        menu_camera_transform(0.0, Vec2::ZERO),
    ));

    let island_model = build_diorama_island();
    let island_mesh = meshes.add(island_model.build());
    let ocean_mesh = meshes.add(Plane3d::default().mesh().size(120.0, 120.0));
    let crystal_mesh = meshes.add(Cone::new(0.46, 2.0).mesh().resolution(6));
    let flame_mesh = meshes.add(Cone::new(0.22, 0.56).mesh().resolution(8));
    let firefly_mesh = meshes.add(Sphere::new(0.06).mesh().ico(1).unwrap());

    let crystal_mat = materials.add(StandardMaterial {
        base_color: brighter(CRYSTAL_COLOR, 3.2),
        unlit: true,
        ..default()
    });
    let flame_mat = materials.add(StandardMaterial {
        base_color: brighter(FLAME_COLOR, 6.0),
        unlit: true,
        ..default()
    });
    let firefly_mats = [
        materials.add(StandardMaterial {
            base_color: brighter(Color::srgb(1.0, 0.85, 0.44), 4.5),
            unlit: true,
            ..default()
        }),
        materials.add(StandardMaterial {
            base_color: brighter(Color::srgb(0.60, 0.96, 0.78), 4.2),
            unlit: true,
            ..default()
        }),
        materials.add(StandardMaterial {
            base_color: brighter(Color::srgb(0.56, 0.88, 1.0), 4.4),
            unlit: true,
            ..default()
        }),
    ];

    let tree_glb = load_glb_scene(assets, TREE_GLB);
    let pine_glb = load_glb_scene(assets, PINE_GLB);
    let rock_glb = load_glb_scene(assets, ROCK_GLB);
    let cabin_glb = load_glb_scene(assets, CABIN_GLB);
    let gate_flag_glb = load_glb_scene(assets, GATE_FLAG_GLB);
    let car_glb = load_glb_scene(assets, CAR_GLB);
    let knight_glb = load_glb_scene(assets, KNIGHT_GLB);
    let sword_glb = load_glb_scene(assets, LONGSWORD_GLB);
    let shield_glb = load_glb_scene(assets, SHIELD_GLB);
    let banner_glb = load_glb_scene(assets, BANNER_GLB);
    let brazier_glb = load_glb_scene(assets, BRAZIER_GLB);
    let wrestler_glb = load_glb_scene(assets, WRESTLER_GLB);
    let runner_glb = load_glb_scene(assets, RUNNER_GLB);
    let cannon_stand_glb = load_glb_scene(assets, CANNON_STAND_GLB);
    let cannon_barrel_glb = load_glb_scene(assets, CANNON_BARREL_GLB);

    let root = commands
        .spawn((
            MenuSceneRoot,
            Transform::default(),
            Visibility::default(),
            layer.clone(),
        ))
        .id();

    commands.entity(root).with_children(|scene| {
        // Warm golden dusk key light + cool twilight fill light (isolated to menu layer).
        scene.spawn((
            sunlight(SUN_COLOR, SUN_ILLUMINANCE, SUN_FROM, arena_shadows()),
            layer.clone(),
        ));
        scene.spawn((
            fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
            layer.clone(),
        ));

        // Animated stylized ocean plane beneath the floating island.
        if let Some(water_materials) = water_materials.as_deref_mut() {
            let ocean_mat = water_materials.add(StylizedWaterMaterial {
                base: StandardMaterial {
                    base_color: Color::srgb(0.08, 0.27, 0.46),
                    perceptual_roughness: 0.14,
                    reflectance: 0.85,
                    ..default()
                },
                extension: StylizedWater::ocean(),
            });
            scene.spawn((
                Mesh3d(ocean_mesh),
                MeshMaterial3d(ocean_mat),
                NotShadowCaster,
                Transform::from_xyz(0.0, -1.9, 0.0),
                layer.clone(),
            ));
        } else {
            let fallback_ocean = materials.add(StandardMaterial {
                base_color: Color::srgb(0.08, 0.27, 0.46),
                perceptual_roughness: 0.18,
                reflectance: 0.8,
                ..default()
            });
            scene.spawn((
                Mesh3d(ocean_mesh),
                MeshMaterial3d(fallback_ocean),
                NotShadowCaster,
                Transform::from_xyz(0.0, -1.9, 0.0),
                layer.clone(),
            ));
        }

        // Sculpted floating island with procedural grass grain.
        if let Some(grain_materials) = grain_materials.as_deref_mut() {
            let island_mat = grain_materials.add(SurfaceGrainMaterial {
                base: StandardMaterial {
                    perceptual_roughness: 0.65,
                    reflectance: 0.18,
                    ..default()
                },
                extension: SurfaceGrain::grass(),
            });
            scene.spawn((
                Mesh3d(island_mesh),
                MeshMaterial3d(island_mat),
                Transform::default(),
                layer.clone(),
            ));
        } else {
            let fallback_island = materials.add(StandardMaterial {
                perceptual_roughness: 0.65,
                reflectance: 0.18,
                ..default()
            });
            scene.spawn((
                Mesh3d(island_mesh),
                MeshMaterial3d(fallback_island),
                Transform::default(),
                layer.clone(),
            ));
        }

        // Central rotating glowing crystal obelisk.
        scene.spawn((
            SpinningCrystal { base_y: 2.35 },
            Mesh3d(crystal_mesh),
            MeshMaterial3d(crystal_mat),
            NotShadowCaster,
            Transform::from_xyz(0.0, 2.35, 0.0),
            layer.clone(),
        ));

        // Swaying meadow trees & alpine pines around the island.
        if let Some(tree) = &tree_glb {
            let spots = [
                (Vec3::new(-4.8, 0.0, -3.4), 1.05, 0.4),
                (Vec3::new(-5.4, 0.0, 2.2), 0.92, 1.8),
                (Vec3::new(4.9, 0.0, 3.6), 1.12, 2.9),
                (Vec3::new(3.2, 0.0, -5.0), 0.96, 4.1),
                (Vec3::new(-1.8, 0.0, 5.2), 1.0, 5.2),
            ];
            for (pos, scale, yaw) in spots {
                scene.spawn((
                    WorldAssetRoot(tree.clone()),
                    WindSwayTarget(WindSway::tree()),
                    Transform::from_translation(pos)
                        .with_rotation(Quat::from_rotation_y(yaw))
                        .with_scale(Vec3::splat(scale)),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }
        if let Some(pine) = &pine_glb {
            let spots = [
                (Vec3::new(-3.2, 0.25, -4.6), 0.48, 0.9),
                (Vec3::new(5.4, 0.0, -2.5), 0.42, 2.4),
            ];
            for (pos, scale, yaw) in spots {
                scene.spawn((
                    WorldAssetRoot(pine.clone()),
                    WindSwayTarget(WindSway::tree()),
                    Transform::from_translation(pos)
                        .with_rotation(Quat::from_rotation_y(yaw))
                        .with_scale(Vec3::splat(scale)),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }

        // Boulders and cozy ski cabin on the northern knoll.
        if let Some(rock) = &rock_glb {
            for (pos, scale, yaw) in [
                (Vec3::new(-5.8, -0.05, -0.6), 0.62, 0.5),
                (Vec3::new(5.6, -0.05, 0.8), 0.55, 2.1),
                (Vec3::new(1.5, 0.22, -3.5), 0.45, 3.8),
            ] {
                scene.spawn((
                    WorldAssetRoot(rock.clone()),
                    Transform::from_translation(pos)
                        .with_rotation(Quat::from_rotation_y(yaw))
                        .with_scale(Vec3::splat(scale)),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }
        if let Some(cabin) = &cabin_glb {
            scene.spawn((
                WorldAssetRoot(cabin.clone()),
                Transform::from_xyz(-2.2, 0.35, -3.6)
                    .with_rotation(Quat::from_rotation_y(0.55))
                    .with_scale(Vec3::splat(0.52)),
                Visibility::default(),
                layer.clone(),
            ));
        }

        // Skiing gate flags lining the mini course stretch.
        if let Some(flag) = &gate_flag_glb {
            for (pos, color_idx, yaw) in [
                (Vec3::new(-0.8, 0.0, -5.6), 0usize, 0.15),
                (Vec3::new(1.0, 0.0, -5.5), 1usize, -0.15),
            ] {
                scene.spawn((
                    WorldAssetRoot(flag.clone()),
                    TeamColorTint::new(PLAYER_COLORS[color_idx]),
                    WindSwayTarget(WindSway::tree()),
                    Transform::from_translation(pos)
                        .with_rotation(Quat::from_rotation_y(yaw))
                        .with_scale(Vec3::splat(0.75)),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }

        // Medieval banners & flickering braziers flanking the central stone dais.
        if let Some(banner) = &banner_glb {
            for (pos, yaw, color_idx) in [
                (Vec3::new(-2.1, 2.4, -1.6), 0.65, 0usize),
                (Vec3::new(2.1, 2.4, -1.6), -0.65, 1usize),
            ] {
                scene.spawn((
                    WorldAssetRoot(banner.clone()),
                    TeamColorTint::new(PLAYER_COLORS[color_idx]),
                    WindSwayTarget(WindSway::banner()),
                    Transform::from_translation(pos)
                        .with_rotation(Quat::from_rotation_y(yaw))
                        .with_scale(Vec3::splat(0.65)),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }
        if let Some(brazier) = &brazier_glb {
            for (index, pos) in [Vec3::new(-2.4, 0.28, 1.8), Vec3::new(2.4, 0.28, 1.8)]
                .into_iter()
                .enumerate()
            {
                scene.spawn((
                    WorldAssetRoot(brazier.clone()),
                    Transform::from_translation(pos).with_scale(Vec3::splat(0.72)),
                    Visibility::default(),
                    layer.clone(),
                ));
                scene.spawn((
                    MenuFlame {
                        phase: index as f32 * 2.1,
                    },
                    Mesh3d(flame_mesh.clone()),
                    MeshMaterial3d(flame_mat.clone()),
                    NotShadowCaster,
                    Transform::from_translation(pos + Vec3::Y * 0.92),
                    layer.clone(),
                ));
                scene.spawn((
                    PointLight {
                        color: Color::srgb(1.0, 0.62, 0.24),
                        intensity: 65_000.0,
                        range: 11.0,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_translation(pos + Vec3::Y * 1.4),
                    layer.clone(),
                ));
            }
        }

        // Racing cameo: 3 colourful cars orbiting the outer ring road around the island.
        if let Some(car) = &car_glb {
            for i in 0..3usize {
                let phase = i as f32 * (TAU / 3.0);
                let orbit = OrbitingCar {
                    radius: TRACK_RADIUS + (i as f32 - 1.0) * 0.42,
                    speed: 0.52 + (i as f32) * 0.04,
                    phase,
                    height: 0.04,
                };
                scene.spawn((
                    orbit,
                    WorldAssetRoot(car.clone()),
                    TeamColorTint::new(PLAYER_COLORS[i % PLAYER_COLORS.len()])
                        .with_finish(MaterialFinish::GlossyPaint),
                    orbit_car_transform(orbit, 0.0),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }

        // Medieval Melee cameo: heroic knight with sword & shield beside the central dais.
        if let Some(knight) = &knight_glb {
            let base_pos = Vec3::new(-1.55, 0.95, 0.9);
            let knight_color = PLAYER_COLORS[0];
            scene
                .spawn((
                    IdleCameo {
                        base_pos,
                        base_yaw: 0.45,
                        bob_amp: 0.05,
                        bob_speed: 2.2,
                        sway_amp: 0.16,
                        sway_speed: 0.75,
                        phase: 0.0,
                    },
                    Transform::from_translation(base_pos)
                        .with_rotation(Quat::from_rotation_y(0.45))
                        .with_scale(Vec3::splat(0.95)),
                    Visibility::default(),
                    layer.clone(),
                ))
                .with_children(|hero| {
                    hero.spawn((
                        WorldAssetRoot(knight.clone()),
                        TeamColorTint::new(knight_color).with_finish(MaterialFinish::PolishedMetal),
                        Transform::IDENTITY,
                        Visibility::default(),
                        layer.clone(),
                    ));
                    if let Some(sword) = &sword_glb {
                        hero.spawn((
                            WorldAssetRoot(sword.clone()),
                            TeamColorTint::new(knight_color)
                                .with_finish(MaterialFinish::PolishedMetal),
                            Transform::from_xyz(0.42, 0.15, -0.25)
                                .with_rotation(Quat::from_rotation_x(-0.65)),
                            Visibility::default(),
                            layer.clone(),
                        ));
                    }
                    if let Some(shield) = &shield_glb {
                        hero.spawn((
                            WorldAssetRoot(shield.clone()),
                            TeamColorTint::new(knight_color)
                                .with_finish(MaterialFinish::PolishedMetal),
                            Transform::from_xyz(-0.42, 0.12, -0.22),
                            Visibility::default(),
                            layer.clone(),
                        ));
                    }
                });
        }

        // Sumo cameo: playful rikishi stomping on the mini clay dohyō pad.
        if let Some(wrestler) = &wrestler_glb {
            let base_pos = Vec3::new(3.5, 0.62, 0.7);
            scene.spawn((
                IdleCameo {
                    base_pos,
                    base_yaw: -1.1,
                    bob_amp: 0.10,
                    bob_speed: 4.4,
                    sway_amp: 0.14,
                    sway_speed: 2.2,
                    phase: 1.4,
                },
                WorldAssetRoot(wrestler.clone()),
                TeamColorTint::new(PLAYER_COLORS[2]).with_finish(MaterialFinish::Satin),
                Transform::from_translation(base_pos)
                    .with_rotation(Quat::from_rotation_y(-1.1))
                    .with_scale(Vec3::splat(0.95)),
                Visibility::default(),
                layer.clone(),
            ));
        }

        // Dodge / Obstacle Course cameo: runner jogging & hopping around the inner meadow + cannon.
        if let Some(runner) = &runner_glb {
            let orbit = OrbitingRunner {
                radius: 4.1,
                speed: -0.68,
                phase: 1.1,
                base_y: 0.05,
            };
            scene.spawn((
                orbit,
                WorldAssetRoot(runner.clone()),
                TeamColorTint::new(PLAYER_COLORS[3]),
                orbit_runner_transform(orbit, 0.0),
                Visibility::default(),
                layer.clone(),
            ));
        }
        if let Some(stand) = &cannon_stand_glb {
            let cannon_pos = Vec3::new(2.2, 0.05, -2.5);
            scene.spawn((
                WorldAssetRoot(stand.clone()),
                Transform::from_translation(cannon_pos)
                    .with_rotation(Quat::from_rotation_y(-0.8))
                    .with_scale(Vec3::splat(0.75)),
                Visibility::default(),
                layer.clone(),
            ));
            if let Some(barrel) = &cannon_barrel_glb {
                scene.spawn((
                    IdleCameo {
                        base_pos: cannon_pos + Vec3::Y * 0.45,
                        base_yaw: -0.8,
                        bob_amp: 0.0,
                        bob_speed: 1.0,
                        sway_amp: 0.48,
                        sway_speed: 0.65,
                        phase: 2.6,
                    },
                    WorldAssetRoot(barrel.clone()),
                    Transform::from_translation(cannon_pos + Vec3::Y * 0.45)
                        .with_rotation(Quat::from_rotation_y(-0.8))
                        .with_scale(Vec3::splat(0.75)),
                    Visibility::default(),
                    layer.clone(),
                ));
            }
        }

        // Warm glowing 3D twilight fireflies drifting around the island.
        for index in 0..FIREFLY_COUNT {
            let f = index as f32;
            let firefly = MenuFirefly {
                angle: (f * 2.399) % TAU,
                radius: 3.2 + (f * 1.73 % 6.8),
                y: 0.5 + (f * 0.87 % 4.6),
                rise_speed: 0.26 + (index % 4) as f32 * 0.09,
                orbit_speed: 0.09 + (index % 5) as f32 * 0.03,
                pulse_speed: 1.4 + (index % 5) as f32 * 0.35,
                phase: f * 1.37,
                base_scale: 0.65 + (index % 3) as f32 * 0.32,
            };
            let pos = firefly_position(firefly, 0.0);
            scene.spawn((
                firefly,
                Mesh3d(firefly_mesh.clone()),
                MeshMaterial3d(firefly_mats[index % firefly_mats.len()].clone()),
                NotShadowCaster,
                Transform::from_translation(pos).with_scale(Vec3::splat(firefly.base_scale)),
                layer.clone(),
            ));
        }
    });
}

/// Build the multi-tier floating island mesh (meadow deck, sandy rim, cliff skirt, racing ring,
/// central stone dais, and mini sumo *dohyō* pad).
fn build_diorama_island() -> Model {
    let mut m = Model::default();

    // Main grassy meadow island.
    m.add(
        Cylinder::new(8.8, 0.7).mesh().resolution(36),
        GRASS_COLOR,
        Transform::from_xyz(0.0, -0.35, 0.0),
    );
    // Sandy shore rim.
    m.add(
        Cylinder::new(9.6, 0.45).mesh().resolution(36),
        SAND_COLOR,
        Transform::from_xyz(0.0, -0.62, 0.0),
    );
    // Tapered rocky cliff base reaching down into the ocean.
    m.add_flat(
        Cone::new(9.2, 4.2).mesh().resolution(18),
        CLIFF_COLOR,
        Transform::from_xyz(0.0, -2.7, 0.0).with_rotation(Quat::from_rotation_x(PI)),
    );
    // Outer racing track ring around the meadow.
    m.add(
        Annulus::new(TRACK_RADIUS - 0.95, TRACK_RADIUS + 0.95)
            .mesh()
            .resolution(48),
        TRACK_COLOR,
        Transform::from_xyz(0.0, 0.015, 0.0).with_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
    );
    // Northern grassy knoll under the cabin.
    m.add(
        Cylinder::new(2.7, 0.45).mesh().resolution(18),
        HILL_COLOR,
        Transform::from_xyz(-2.2, 0.16, -3.5),
    );
    // Central grassy hill + stone dais for the glowing crystal & knight.
    m.add(
        Cylinder::new(2.8, 0.5).mesh().resolution(20),
        HILL_COLOR,
        Transform::from_xyz(0.0, 0.22, 0.0),
    );
    m.add_flat(
        Cylinder::new(1.05, 0.55).mesh().resolution(8),
        DAIS_COLOR,
        Transform::from_xyz(0.0, 0.72, 0.0),
    );
    // Mini Sumo clay dohyō pad on the eastern meadow.
    m.add(
        Cylinder::new(1.65, 0.14).mesh().resolution(24),
        CLAY_COLOR,
        Transform::from_xyz(3.5, 0.07, 0.7),
    );
    m.add(
        Annulus::new(1.38, 1.50).mesh().resolution(32),
        CHALK_COLOR,
        Transform::from_xyz(3.5, 0.15, 0.7).with_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
    );
    m
}

/// Ensure every descendant spawned under [`MenuSceneRoot`] (including asynchronously spawned
/// `.glb` child meshes) carries [`MENU_SCENE_LAYER`] so nothing leaks into minigame cameras.
fn propagate_menu_render_layer(
    roots: Query<Entity, With<MenuSceneRoot>>,
    children: Query<&Children>,
    layers: Query<&RenderLayers>,
    mut commands: Commands,
) {
    let target = menu_layer();
    for root in &roots {
        let mut stack = vec![root];
        while let Some(entity) = stack.pop() {
            if layers.get(entity).ok() != Some(&target) {
                commands.entity(entity).insert(target.clone());
            }
            if let Ok(kids) = children.get(entity) {
                stack.extend(kids.iter());
            }
        }
    }
}

/// Hide the menu scrim, 3D diorama, and backdrop camera whenever a minigame's [`GameplayCamera`]
/// is on screen.
fn sync_background_visibility(
    gameplay: Query<(), With<GameplayCamera>>,
    mut ui_roots: Query<&mut Visibility, (With<MenuBackground>, Without<MenuSceneRoot>)>,
    mut scene_roots: Query<&mut Visibility, (With<MenuSceneRoot>, Without<MenuBackground>)>,
    mut backdrop_cams: Query<&mut Camera, With<MenuBackdropCamera>>,
) {
    let active = gameplay.is_empty();
    let expected = if active {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut ui_roots {
        if *visibility != expected {
            *visibility = expected;
        }
    }
    for mut visibility in &mut scene_roots {
        if *visibility != expected {
            *visibility = expected;
        }
    }
    for mut camera in &mut backdrop_cams {
        if camera.is_active != active {
            camera.is_active = active;
        }
    }
}

/// Orbiting 3D camera pose with gentle vertical breathing and subtle cursor parallax.
fn menu_camera_transform(elapsed: f32, cursor_norm: Vec2) -> Transform {
    let azimuth = elapsed * CAMERA_ORBIT_SPEED + 0.45 + cursor_norm.x * 0.08;
    let height = CAMERA_BASE_HEIGHT + (elapsed * 0.22).sin() * 0.55 - cursor_norm.y * 0.45;
    let eye = Vec3::new(
        azimuth.sin() * CAMERA_ORBIT_RADIUS,
        height,
        azimuth.cos() * CAMERA_ORBIT_RADIUS,
    );
    Transform::from_translation(eye).looking_at(CAMERA_LOOK_AT, Vec3::Y)
}

fn animate_menu_camera(
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut smoothed_cursor: Local<Vec2>,
    mut cameras: Query<&mut Transform, With<MenuBackdropCamera>>,
) {
    let target_cursor = windows
        .iter()
        .next()
        .and_then(|window| {
            let pos = window.cursor_position()?;
            let size = window.size();
            if size.x <= 1.0 || size.y <= 1.0 {
                return None;
            }
            Some(Vec2::new(
                (pos.x / size.x * 2.0 - 1.0).clamp(-1.0, 1.0),
                (pos.y / size.y * 2.0 - 1.0).clamp(-1.0, 1.0),
            ))
        })
        .unwrap_or(Vec2::ZERO);
    let alpha = 1.0 - (-3.5 * time.delta_secs()).exp();
    *smoothed_cursor = smoothed_cursor.lerp(target_cursor, alpha);

    let target = menu_camera_transform(time.elapsed_secs(), *smoothed_cursor);
    for mut transform in &mut cameras {
        *transform = target;
    }
}

/// Transform for a race car circling the island ring road with tangent facing and gentle banking.
fn orbit_car_transform(car: OrbitingCar, elapsed: f32) -> Transform {
    let angle = car.phase + elapsed * car.speed;
    let x = angle.cos() * car.radius;
    let z = angle.sin() * car.radius;
    let bob = (elapsed * 9.0 + car.phase * 3.0).sin() * 0.015;
    // Tangent direction for increasing `angle` is `(-sin(angle), 0, cos(angle))`.
    let tangent = Vec3::new(-angle.sin(), 0.0, angle.cos());
    let yaw = tangent.x.atan2(tangent.z) - FRAC_PI_2;
    let bank = 0.07 + 0.02 * (elapsed * 2.4 + car.phase).sin();
    Transform::from_xyz(x, car.height + bob, z)
        .with_rotation(Quat::from_rotation_y(yaw) * Quat::from_rotation_x(bank))
        .with_scale(Vec3::splat(0.88))
}

/// Transform for a jogging/hopping Dodge runner circling the inner meadow.
fn orbit_runner_transform(runner: OrbitingRunner, elapsed: f32) -> Transform {
    let angle = runner.phase + elapsed * runner.speed;
    let x = angle.cos() * runner.radius;
    let z = angle.sin() * runner.radius;
    let hop = (elapsed * 6.5 + runner.phase).sin().abs() * 0.24;
    let dir_sign = runner.speed.signum();
    let tangent = Vec3::new(-angle.sin() * dir_sign, 0.0, angle.cos() * dir_sign);
    let yaw = tangent.x.atan2(tangent.z);
    Transform::from_xyz(x, runner.base_y + hop, z)
        .with_rotation(Quat::from_rotation_y(yaw))
        .with_scale(Vec3::splat(0.82))
}

fn firefly_position(mote: MenuFirefly, elapsed: f32) -> Vec3 {
    let angle = mote.angle + elapsed * mote.orbit_speed;
    let radial = mote.radius + (elapsed * 0.55 + mote.phase).sin() * 0.55;
    Vec3::new(angle.cos() * radial, mote.y, angle.sin() * radial)
}

fn step_firefly(mote: &mut MenuFirefly, elapsed: f32, dt: f32) -> (Vec3, f32) {
    mote.y = 0.4 + (mote.y - 0.4 + mote.rise_speed * dt).rem_euclid(5.0);
    let pos = firefly_position(*mote, elapsed);
    let pulse = 0.5 + 0.5 * (elapsed * mote.pulse_speed + mote.phase).sin();
    let scale = mote.base_scale * (0.45 + 0.85 * pulse * pulse);
    (pos, scale)
}

#[allow(clippy::type_complexity)]
fn animate_menu_diorama(
    time: Res<Time>,
    mut cars: Query<(&OrbitingCar, &mut Transform), Without<OrbitingRunner>>,
    mut runners: Query<
        (&OrbitingRunner, &mut Transform),
        (Without<OrbitingCar>, Without<IdleCameo>),
    >,
    mut cameos: Query<
        (&IdleCameo, &mut Transform),
        (
            Without<OrbitingCar>,
            Without<OrbitingRunner>,
            Without<SpinningCrystal>,
        ),
    >,
    mut crystals: Query<
        (&SpinningCrystal, &mut Transform),
        (
            Without<OrbitingCar>,
            Without<OrbitingRunner>,
            Without<IdleCameo>,
            Without<MenuFlame>,
        ),
    >,
    mut flames: Query<
        (&MenuFlame, &mut Transform),
        (
            Without<OrbitingCar>,
            Without<OrbitingRunner>,
            Without<IdleCameo>,
            Without<SpinningCrystal>,
            Without<MenuFirefly>,
        ),
    >,
    mut fireflies: Query<
        (&mut MenuFirefly, &mut Transform),
        (
            Without<OrbitingCar>,
            Without<OrbitingRunner>,
            Without<IdleCameo>,
            Without<SpinningCrystal>,
            Without<MenuFlame>,
        ),
    >,
) {
    let elapsed = time.elapsed_secs();
    let dt = time.delta_secs();

    for (car, mut transform) in &mut cars {
        *transform = orbit_car_transform(*car, elapsed);
    }
    for (runner, mut transform) in &mut runners {
        *transform = orbit_runner_transform(*runner, elapsed);
    }
    for (cameo, mut transform) in &mut cameos {
        let bob = (elapsed * cameo.bob_speed + cameo.phase).sin().abs() * cameo.bob_amp;
        let yaw =
            cameo.base_yaw + (elapsed * cameo.sway_speed + cameo.phase).sin() * cameo.sway_amp;
        transform.translation = cameo.base_pos + Vec3::Y * bob;
        transform.rotation = Quat::from_rotation_y(yaw);
    }
    for (crystal, mut transform) in &mut crystals {
        transform.translation.y = crystal.base_y + (elapsed * 1.4).sin() * 0.16;
        transform.rotation = Quat::from_rotation_y(elapsed * 0.65);
    }
    for (flame, mut transform) in &mut flames {
        let flicker = 1.0 + 0.18 * (elapsed * 11.0 + flame.phase).sin();
        transform.scale = Vec3::new(1.0, flicker, 1.0);
    }
    for (mut mote, mut transform) in &mut fireflies {
        let (pos, scale) = step_firefly(&mut mote, elapsed, dt);
        transform.translation = pos;
        transform.scale = Vec3::splat(scale);
    }
}

#[cfg(test)]
mod tests {
    use bevy::camera::visibility::RenderLayers;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        MenuBackground, MenuFirefly, MenuSceneRoot, OrbitingCar, menu_camera_transform, menu_layer,
        orbit_car_transform, propagate_menu_render_layer, step_firefly, sync_background_visibility,
    };
    use crate::camera::{GameplayCamera, MenuBackdropCamera};

    #[test]
    fn background_hides_only_while_a_gameplay_camera_exists() {
        let mut world = World::new();
        let ui_root = world.spawn((MenuBackground, Visibility::Inherited)).id();
        let scene_root = world.spawn((MenuSceneRoot, Visibility::Inherited)).id();
        let backdrop_cam = world.spawn((MenuBackdropCamera, Camera::default())).id();

        world.run_system_once(sync_background_visibility).unwrap();
        assert_eq!(
            *world.get::<Visibility>(ui_root).unwrap(),
            Visibility::Inherited
        );
        assert_eq!(
            *world.get::<Visibility>(scene_root).unwrap(),
            Visibility::Inherited
        );
        assert!(world.get::<Camera>(backdrop_cam).unwrap().is_active);

        let camera = world.spawn(GameplayCamera).id();
        world.run_system_once(sync_background_visibility).unwrap();
        assert_eq!(
            *world.get::<Visibility>(ui_root).unwrap(),
            Visibility::Hidden
        );
        assert_eq!(
            *world.get::<Visibility>(scene_root).unwrap(),
            Visibility::Hidden
        );
        assert!(!world.get::<Camera>(backdrop_cam).unwrap().is_active);

        world.despawn(camera);
        world.run_system_once(sync_background_visibility).unwrap();
        assert_eq!(
            *world.get::<Visibility>(ui_root).unwrap(),
            Visibility::Inherited
        );
        assert_eq!(
            *world.get::<Visibility>(scene_root).unwrap(),
            Visibility::Inherited
        );
        assert!(world.get::<Camera>(backdrop_cam).unwrap().is_active);
    }

    #[test]
    fn menu_camera_orbit_and_cameo_motion_stay_bounded_and_finite() {
        for step in 0..60 {
            let t = step as f32 * 0.5;
            let cam = menu_camera_transform(t, Vec2::new(0.5, -0.5));
            assert!(cam.translation.is_finite());
            assert!(cam.translation.y > 6.0 && cam.translation.y < 11.0);
        }

        let car = OrbitingCar {
            radius: 7.4,
            speed: 0.55,
            phase: 0.0,
            height: 0.04,
        };
        for step in 0..40 {
            let tf = orbit_car_transform(car, step as f32 * 0.25);
            let radial = Vec2::new(tf.translation.x, tf.translation.z).length();
            assert!((radial - car.radius).abs() < 1e-3, "{radial}");
            assert!(tf.rotation.is_finite());
        }

        let mut mote = MenuFirefly {
            angle: 0.0,
            radius: 5.0,
            y: 4.8,
            rise_speed: 1.0,
            orbit_speed: 0.2,
            pulse_speed: 1.5,
            phase: 0.0,
            base_scale: 1.0,
        };
        let (pos, scale) = step_firefly(&mut mote, 1.0, 1.0);
        assert!(pos.is_finite() && (0.4..5.4).contains(&pos.y), "{pos}");
        assert!(scale > 0.0 && scale <= 1.5, "{scale}");
    }

    #[test]
    fn propagate_menu_render_layer_assigns_layer_to_descendants() {
        let mut world = World::new();
        let root = world.spawn((MenuSceneRoot, menu_layer())).id();
        let child = world.spawn(ChildOf(root)).id();
        let grandchild = world.spawn(ChildOf(child)).id();

        world.run_system_once(propagate_menu_render_layer).unwrap();
        assert_eq!(world.get::<RenderLayers>(child), Some(&menu_layer()));
        assert_eq!(world.get::<RenderLayers>(grandchild), Some(&menu_layer()));
    }
}
