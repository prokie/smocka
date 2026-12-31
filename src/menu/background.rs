//! The live 3D scene behind every menu, lobby, and waiting screen: a party island at sunset, with a
//! bit of most minigames on it.
//!
//! - [`island`] is the ground, and says how high it is anywhere.
//! - [`scenery`] is what stands on it, and the sea and sky around it.
//! - [`cast`] is everyone on it.
//! - [`motion`] moves them all.
//!
//! It's drawn by a [`MenuBackdropCamera`] of its own, on [`MENU_SCENE_LAYER`], and hidden whenever a
//! [`GameplayCamera`] exists so that minigames run unhindered.

mod cast;
mod island;
mod motion;
mod scenery;

use bevy::anti_alias::fxaa::Fxaa;
use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::ecs::system::EntityCommands;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::world_serialization::{WorldAssetRoot, WorldInstanceReady};

use crate::camera::{
    FitUiCamera, GameplayCamera, MENU_SCENE_LAYER, MenuBackdropCamera, VignetteBase,
    default_vignette,
};
use crate::minigames::gltf_models::load_glb_scene;
use crate::minigames::lighting::{Glow, color_grading, fill_light, sunlight};
use crate::minigames::sky::{HorizonLayer, SkyClouds, SkyDome};
use crate::minigames::surface_grain::SurfaceGrainMaterial;
use crate::minigames::surroundings::Surroundings;
use crate::minigames::water::StylizedWaterMaterial;
use crate::minigames::wind_sway::WindSwayMaterial;

/// Behind all menu screens (`GlobalZIndex(-1)`), overlays and notices (0 and up).
const BACKGROUND_Z_INDEX: i32 = -10;
/// Darkens the scene behind the column of text and buttons in the middle, and leaves the sides as
/// they are.
const SCRIM_COLOR: Color = Color::srgb(0.05, 0.04, 0.12);
/// How dark it is, and where, in percent from the left.
const SCRIM: [(f32, f32); 5] = [
    (0.0, 12.0),
    (0.62, 35.0),
    (0.74, 50.0),
    (0.62, 65.0),
    (0.0, 88.0),
];

/// Where the light comes from. The sun itself is lower, to be in the picture.
const SUN_FROM: Vec3 = Vec3::new(-17.0, 13.5, -10.0);
const SUN_LOW: Vec3 = Vec3::new(-17.0, 1.0, -10.0);
const SUN_COLOR: Color = Color::srgb(1.0, 0.78, 0.56);
const SUN_ILLUMINANCE: f32 = 13_000.0;
const FILL_FROM: Vec3 = Vec3::new(14.0, 9.0, 12.0);
const FILL_COLOR: Color = Color::srgb(0.92, 0.84, 0.96);
const FILL_ILLUMINANCE: f32 = 4_200.0;

const ZENITH: Color = Color::srgb(0.13, 0.13, 0.42);
const MID_SKY: Color = Color::srgb(0.52, 0.28, 0.66);
const HORIZON: Color = Color::srgb(1.0, 0.58, 0.40);

const SKY: SkyDome = SkyDome {
    zenith: ZENITH,
    mid_sky: MID_SKY,
    horizon: HORIZON,
    ground: Color::srgb(0.16, 0.22, 0.42),
    sun_color: Color::srgb(1.0, 0.84, 0.56),
    toward_sun: SUN_LOW,
    brightness: 1.6,
    horizon_seed: 0x4D45_4E55_0001,
    horizon_layers: &[HorizonLayer {
        distance: 400.0,
        max_height: 20.0,
        feet_y: -8.0,
        lit_color: Color::srgb(0.80, 0.46, 0.52),
        shade_color: Color::srgb(0.38, 0.28, 0.54),
        haziness: 0.30,
        sharp_peaks: true,
    }],
    clouds: Some(SkyClouds {
        count: 22,
        distance: (300.0, 380.0),
        elevation: (0.07, 0.24),
        top_color: Color::srgb(1.0, 0.78, 0.68),
        shade_color: Color::srgb(0.62, 0.40, 0.62),
        drift_rad_per_sec: 0.004,
        seed: 0x4D45_4E55_0002,
    }),
};

const SURROUNDINGS: Surroundings = Surroundings {
    sky: ZENITH,
    horizon: HORIZON,
    walls: Color::srgb(0.38, 0.28, 0.44),
    ground: Color::srgb(0.12, 0.26, 0.40),
    wall_height: 0.05,
    sun_glow: Color::linear_rgb(1.6, 1.0, 0.6),
    toward_sun: SUN_LOW,
};

/// How far from the camera the haze over the sea starts, and where nothing else is left.
const HAZE: FogFalloff = FogFalloff::Linear {
    start: 60.0,
    end: 380.0,
};

const CAMERA_DISTANCE: f32 = 20.5;
const CAMERA_HEIGHT: f32 = 6.9;
const CAMERA_ORBIT_SPEED: f32 = 0.048;
/// Which way from the middle the camera starts out.
const CAMERA_START: f32 = 0.45;
const CAMERA_LOOK_AT: Vec3 = Vec3::new(0.0, 1.9, 0.0);
/// The nearest and farthest the shadows reach from the camera, which is all of the island.
const SHADOWS: (f32, f32) = (5.0, 36.0);

/// Root UI contrast scrim behind all menu screens; hidden while a minigame is playing.
#[derive(Component)]
struct MenuBackground;

/// Root entity for the 3D menu diorama; hidden while a minigame is playing.
#[derive(Component)]
struct MenuSceneRoot;

/// Spawns and animates the living 3D diorama behind menus, hiding it during minigames.
pub(super) struct MenuBackgroundPlugin;

impl Plugin for MenuBackgroundPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, (spawn_scrim, spawn_scene));
        app.add_observer(propagate_menu_render_layer_on_ready);
        app.add_systems(
            Update,
            (animate_menu_camera, motion::animate, motion::animate_limbs)
                .run_if(no_gameplay_camera),
        );
        app.add_systems(PostUpdate, sync_background_visibility.before(FitUiCamera));
    }
}

fn no_gameplay_camera(gameplay: Query<(), With<GameplayCamera>>) -> bool {
    gameplay.is_empty()
}

fn menu_layer() -> RenderLayers {
    RenderLayers::layer(MENU_SCENE_LAYER)
}

/// Puts things in the scene: on its layer, and under its root.
struct Stage<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    assets: &'a AssetServer,
    meshes: &'a mut Assets<Mesh>,
    materials: &'a mut Assets<StandardMaterial>,
    root: Entity,
    /// For meshes with colours of their own.
    solid: Handle<StandardMaterial>,
    /// The same, for what shines by itself.
    shining: Handle<StandardMaterial>,
}

impl Stage<'_, '_, '_> {
    fn spawn(&mut self, bundle: impl Bundle) -> Entity {
        self.spawn_on(self.root, bundle)
    }

    fn spawn_on(&mut self, parent: Entity, bundle: impl Bundle) -> Entity {
        self.place(parent, bundle).id()
    }

    /// Spawn the `.glb` at `path`, if it's there.
    fn model(&mut self, path: &str, bundle: impl Bundle) -> Option<Entity> {
        self.model_on(self.root, path, bundle)
    }

    fn model_on(&mut self, parent: Entity, path: &str, bundle: impl Bundle) -> Option<Entity> {
        let scene = load_glb_scene(self.assets, path)?;
        let mut entity = self.place(parent, bundle);
        entity.insert(WorldAssetRoot(scene));
        Some(entity.id())
    }

    fn place(&mut self, parent: Entity, bundle: impl Bundle) -> EntityCommands<'_> {
        self.commands
            .spawn((bundle, Visibility::default(), menu_layer(), ChildOf(parent)))
    }
}

/// A dark veil so that white menu text stays crisp over bright parts of the scene.
fn spawn_scrim(mut commands: Commands) {
    let stops = SCRIM
        .map(|(alpha, at)| ColorStop::percent(SCRIM_COLOR.with_alpha(alpha), at))
        .to_vec();
    commands.spawn((
        MenuBackground,
        GlobalZIndex(BACKGROUND_Z_INDEX),
        Pickable::IGNORE,
        BackgroundGradient::from(LinearGradient::to_right(stops)),
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..default()
        },
    ));
}

fn spawn_scene(
    assets: Option<Res<AssetServer>>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
    grain: Option<ResMut<Assets<SurfaceGrainMaterial>>>,
    water: Option<ResMut<Assets<StylizedWaterMaterial>>>,
    wind: Option<ResMut<Assets<WindSwayMaterial>>>,
    mut commands: Commands,
) {
    let (Some(assets), Some(mut meshes), Some(mut materials)) = (assets, meshes, materials) else {
        return;
    };
    commands.spawn(menu_camera());

    let root = commands
        .spawn((
            MenuSceneRoot,
            Transform::default(),
            Visibility::default(),
            menu_layer(),
        ))
        .id();
    let solid = materials.add(StandardMaterial {
        perceptual_roughness: 0.7,
        reflectance: 0.2,
        ..default()
    });
    let shining = materials.add(StandardMaterial {
        unlit: true,
        ..default()
    });
    let mut stage = Stage {
        commands: &mut commands,
        assets: &assets,
        meshes: &mut meshes,
        materials: &mut materials,
        root,
        solid,
        shining,
    };
    // One shadow map is enough, as the camera is always as far away.
    let (nearest, farthest) = SHADOWS;
    let shadows = CascadeShadowConfigBuilder {
        num_cascades: 1,
        minimum_distance: nearest,
        maximum_distance: farthest,
        ..default()
    };
    stage.spawn(sunlight(
        SUN_COLOR,
        SUN_ILLUMINANCE,
        SUN_FROM,
        shadows.build(),
    ));
    stage.spawn(fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM));
    scenery::spawn(
        &mut stage,
        grain.map(ResMut::into_inner),
        water.map(ResMut::into_inner),
        wind.map(ResMut::into_inner),
    );
    cast::spawn(&mut stage);
}

/// The camera that circles the island.
fn menu_camera() -> impl Bundle {
    (
        (
            MenuBackdropCamera,
            Camera3d::default(),
            // Deferred rendering, which High Quality uses, doesn't work with `Msaa`.
            Msaa::Off,
            Fxaa::default(),
            Camera {
                order: 0,
                clear_color: ClearColorConfig::Custom(MID_SKY),
                ..default()
            },
            Projection::Perspective(PerspectiveProjection {
                fov: 40.0_f32.to_radians(),
                ..default()
            }),
            menu_camera_transform(0.0, Vec2::ZERO),
            menu_layer(),
        ),
        Tonemapping::AgX,
        color_grading(0.02, 1.32, 1.14),
        default_vignette(),
        VignetteBase::DEFAULT,
        Glow {
            above: 3.0,
            strength: 0.22,
        },
        SKY,
        SURROUNDINGS,
        AmbientLight {
            color: Color::srgb(0.80, 0.72, 0.84),
            brightness: 420.0,
            ..default()
        },
        DistanceFog {
            color: SKY.horizon_light(),
            falloff: HAZE,
            ..default()
        },
    )
}

/// Assign [`MENU_SCENE_LAYER`] to `root` and every descendant beneath it.
fn assign_menu_render_layer(root: Entity, children: &Query<&Children>, commands: &mut Commands) {
    let target = menu_layer();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        commands.entity(entity).insert(target.clone());
        if let Ok(kids) = children.get(entity) {
            stack.extend(kids.iter());
        }
    }
}

/// Tag every descendant spawned by a `.glb` under [`MenuSceneRoot`] with [`MENU_SCENE_LAYER`]
/// once when the scene finishes loading (zero per-frame traversal cost).
fn propagate_menu_render_layer_on_ready(
    trigger: On<WorldInstanceReady>,
    parents: Query<&ChildOf>,
    menu_roots: Query<(), With<MenuSceneRoot>>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    let in_menu = menu_roots.contains(trigger.entity)
        || parents
            .iter_ancestors(trigger.entity)
            .any(|ancestor| menu_roots.contains(ancestor));
    if in_menu {
        assign_menu_render_layer(trigger.entity, &children, &mut commands);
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
    let azimuth = elapsed * CAMERA_ORBIT_SPEED + CAMERA_START + cursor_norm.x * 0.08;
    let height = CAMERA_HEIGHT + (elapsed * 0.22).sin() * 0.55 - cursor_norm.y * 0.45;
    let eye = Vec3::new(
        azimuth.sin() * CAMERA_DISTANCE,
        height,
        azimuth.cos() * CAMERA_DISTANCE,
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

#[cfg(test)]
mod tests {
    use bevy::camera::visibility::RenderLayers;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::island::ground_height;
    use super::scenery::props;
    use super::{
        MenuBackground, MenuBackgroundPlugin, MenuSceneRoot, assign_menu_render_layer,
        menu_camera_transform, menu_layer, sync_background_visibility,
    };
    use crate::camera::{CameraPlugin, GameplayCamera, MenuBackdropCamera, UiCamera};

    /// Bevy quits the game if they differ for even a frame, as they did when Shootout or Mimic
    /// started.
    #[test]
    fn ui_camera_matches_a_2d_minigame_from_its_first_frame() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, CameraPlugin, MenuBackgroundPlugin));
        // As Bevy's renderer does.
        app.register_required_components::<Camera, Msaa>();
        app.world_mut()
            .spawn((MenuBackdropCamera, Camera::default(), Msaa::Off));
        app.update();
        let ui_msaa = |app: &mut App| {
            let mut ui = app.world_mut().query_filtered::<&Msaa, With<UiCamera>>();
            *ui.single(app.world()).unwrap()
        };
        assert_eq!(ui_msaa(&mut app), Msaa::Off, "over the menu's backdrop");

        app.world_mut()
            .spawn((GameplayCamera, Camera2d, Msaa::default()));
        app.update();
        assert_eq!(ui_msaa(&mut app), Msaa::default(), "over the minigame");
    }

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
    fn the_camera_circles_the_island_without_touching_it() {
        let props = props();
        for step in 0..300 {
            let elapsed = step as f32 * 0.5;
            for cursor in [Vec2::ZERO, Vec2::ONE, Vec2::NEG_ONE] {
                let eye = menu_camera_transform(elapsed, cursor).translation;
                assert!(eye.y > ground_height(eye.xz()) + 4.0, "{eye}");
                for prop in &props {
                    let away = eye.xz().distance(prop.at) - prop.reach;
                    assert!(away > 2.0, "{prop:?} is {away} m from the camera");
                }
            }
        }
    }

    #[test]
    fn assign_menu_render_layer_tags_descendants() {
        let mut world = World::new();
        let root = world.spawn((MenuSceneRoot, menu_layer())).id();
        let child = world.spawn(ChildOf(root)).id();
        let grandchild = world.spawn(ChildOf(child)).id();

        world
            .run_system_once(move |children: Query<&Children>, mut commands: Commands| {
                assign_menu_render_layer(root, &children, &mut commands);
            })
            .unwrap();
        assert_eq!(world.get::<RenderLayers>(child), Some(&menu_layer()));
        assert_eq!(world.get::<RenderLayers>(grandchild), Some(&menu_layer()));
    }
}
