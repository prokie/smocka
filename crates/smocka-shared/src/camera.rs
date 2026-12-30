//! Cameras. One [`UiCamera`] lives for the whole app and draws every screen's UI on top, at the
//! window's own resolution. It draws no world: each minigame spawns its own gameplay camera (see
//! [`gameplay_camera_2d`]) when it starts, which goes away when the minigame ends. A minigame can
//! pick its own zoom, or a 3D camera and lights, without affecting the menus or other minigames.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{Hdr, RenderTarget, ScalingMode};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::post_process::effect_stack::{ChromaticAberration, Vignette};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::display::DisplaySettings;

/// The UI camera draws after every gameplay camera (which keep the default order, 0).
const UI_CAMERA_ORDER: isize = 1;

/// Dedicated [`RenderLayers`] index isolating the 3D menu diorama and its lights from minigames.
pub const MENU_SCENE_LAYER: usize = 1;

/// Spawns the [`UiCamera`], and keeps it fit to draw over the minigame being played, if any.
pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_ui_camera);
        app.add_systems(
            Update,
            sync_player_fov.run_if(
                resource_exists::<DisplaySettings>.and_then(resource_changed::<DisplaySettings>),
            ),
        );
        app.add_systems(
            PostUpdate,
            (
                clear_only_without_gameplay,
                match_gameplay_hdr,
                match_gameplay_msaa,
            )
                .in_set(FitUiCamera),
        );
    }
}

/// When the [`UiCamera`] is fit to the cameras it draws over, in `PostUpdate`. Whatever turns one of
/// those on or off must run before this. Otherwise they don't match for a frame, and where both are
/// 2D cameras with a different [`Msaa`], Bevy quits the game over that.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FitUiCamera;

/// The camera all UI is drawn with: menus, lobby, results, and minigame HUDs.
#[derive(Component)]
pub struct UiCamera;

/// A minigame's camera for its world (sprites, gizmos, `Text2d`). Drawn under the [`UiCamera`].
#[derive(Component)]
pub struct GameplayCamera;

/// Marker on a perspective [`GameplayCamera`] whose vertical FOV tracks
/// [`DisplaySettings::fov_degrees`] live while the minigame is active.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct PlayerFov;

/// Sync [`Projection::Perspective`] FOV on every [`PlayerFov`] camera with [`DisplaySettings`].
pub fn sync_player_fov(
    display: Res<DisplaySettings>,
    mut cameras: Query<&mut Projection, (With<GameplayCamera>, With<PlayerFov>)>,
) {
    let wanted = display.fov_radians();
    for mut projection in &mut cameras {
        if let Projection::Perspective(ref mut perspective) = *projection
            && (perspective.fov - wanted).abs() > 1e-5
        {
            perspective.fov = wanted;
        }
    }
}

/// Lock and hide (or unlock and show) the primary window's cursor when `should_grab` changes.
pub fn apply_cursor_grab(cursor: &mut CursorOptions, should_grab: bool) {
    let target_mode = if should_grab {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    let target_visible = !should_grab;
    if cursor.grab_mode != target_mode {
        cursor.grab_mode = target_mode;
    }
    if cursor.visible != target_visible {
        cursor.visible = target_visible;
    }
}

/// Release and show the primary window's cursor, intended for `OnExit(PHASE)` in pointer-locked
/// minigames.
pub fn release_cursor(mut cursor: Option<Single<&mut CursorOptions, With<PrimaryWindow>>>) {
    if let Some(ref mut cursor) = cursor {
        apply_cursor_grab(cursor, false);
    }
}

/// The 3D camera drawing the live menu diorama behind menus and lobbies when no [`GameplayCamera`]
/// is active.
#[derive(Component)]
pub struct MenuBackdropCamera;

/// A 3D camera that draws what a [`GameplayCamera`] would, but nowhere, so that the shaders for it
/// are made before the minigame starts (see [`shader_preload`](crate::minigames::shader_preload)).
#[derive(Component)]
pub struct PreloadCamera;

/// How big a picture a [`PreloadCamera`] draws, in pixels.
const PRELOAD_SIZE: UVec2 = UVec2::splat(64);

fn spawn_ui_camera(mut commands: Commands) {
    commands.spawn((
        UiCamera,
        Camera2d,
        Camera {
            order: UI_CAMERA_ORDER,
            ..default()
        },
        IsDefaultUiCamera,
        // UI ignores render layers, so this camera still draws all of it, but no world.
        RenderLayers::none(),
    ));
}

/// A 2D gameplay camera for the minigame played in `phase`, despawned when it ends. It always
/// shows at least `min_width` × `min_height` world units; other aspect ratios get extra space at
/// the edges instead of stretched art.
pub fn gameplay_camera_2d<S: States>(phase: S, min_width: f32, min_height: f32) -> impl Bundle {
    (
        GameplayCamera,
        DespawnOnExit(phase),
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::AutoMin {
                min_width,
                min_height,
            },
            ..OrthographicProjection::default_2d()
        }),
    )
}

/// Subtle default corner darkening applied to 3D gameplay cameras via [`Vignette`].
pub const BASE_VIGNETTE_INTENSITY: f32 = 0.30;

/// Resting [`Vignette`] state on a 3D gameplay camera. Impact pulses layer on top of this without
/// overwriting a minigame's own tint or danger intensity.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct VignetteBase {
    pub intensity: f32,
    pub color: Color,
}

impl VignetteBase {
    pub const DEFAULT: Self = Self {
        intensity: BASE_VIGNETTE_INTENSITY,
        color: Color::BLACK,
    };
}

impl Default for VignetteBase {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Default [`Vignette`] for 3D gameplay cameras: gentle corner framing with a clear center.
pub fn default_vignette() -> Vignette {
    Vignette {
        intensity: BASE_VIGNETTE_INTENSITY,
        radius: 0.95,
        smoothness: 2.0,
        ..default()
    }
}

/// A 3D gameplay camera for the minigame played in `phase`, despawned when it ends. Uses Bevy's
/// default perspective projection and MSAA, which must match the [`UiCamera`]'s, as it draws menus
/// and HUD over it. A minigame can add [`Hdr`] (or something that needs it, such as `Bloom`): the
/// [`UiCamera`] follows.
pub fn gameplay_camera_3d<S: States>(phase: S) -> impl Bundle {
    (
        GameplayCamera,
        DespawnOnExit(phase),
        SpatialListener::new(1.0),
        effects_3d(),
    )
}

/// A [`PreloadCamera`]. It needs whatever the minigame adds to its [`gameplay_camera_3d`] that
/// changes how things are drawn.
pub fn preload_camera_3d() -> impl Bundle {
    (
        PreloadCamera,
        // Bevy only draws for a camera without a target if it doesn't clear.
        Camera {
            clear_color: ClearColorConfig::None,
            ..default()
        },
        RenderTarget::None { size: PRELOAD_SIZE },
        effects_3d(),
    )
}

/// What every 3D camera draws with.
fn effects_3d() -> impl Bundle {
    (
        Camera3d::default(),
        Tonemapping::AgX,
        ChromaticAberration {
            intensity: 0.0,
            max_samples: 6,
            ..default()
        },
        default_vignette(),
        VignetteBase::DEFAULT,
    )
}

type WorldCameraFilter = (
    Or<(With<GameplayCamera>, With<MenuBackdropCamera>)>,
    Without<UiCamera>,
);

/// With a minigame or the 3D menu diorama on screen the UI is drawn over it, so the [`UiCamera`]
/// mustn't clear the window. Without an active world camera, it's the only camera, and has to.
fn clear_only_without_gameplay(
    mut ui: Single<&mut Camera, With<UiCamera>>,
    world_cameras: Query<&Camera, WorldCameraFilter>,
) {
    let alone = !world_cameras.iter().any(|camera| camera.is_active);
    if alone != matches!(ui.clear_color, ClearColorConfig::Default) {
        ui.clear_color = if alone {
            ClearColorConfig::Default
        } else {
            ClearColorConfig::None
        };
    }
}

/// Cameras only draw into the same picture if both or neither use [`Hdr`]. Otherwise the
/// [`UiCamera`], which doesn't clear its own over a world camera, would show whatever was left in
/// it.
fn match_gameplay_hdr(
    ui: Single<(Entity, Has<Hdr>), With<UiCamera>>,
    world_cameras: Query<(&Camera, Has<Hdr>), WorldCameraFilter>,
    mut commands: Commands,
) {
    let (ui, has_hdr) = *ui;
    let wants_hdr = world_cameras
        .iter()
        .any(|(camera, hdr)| camera.is_active && hdr);
    if wants_hdr && !has_hdr {
        commands.entity(ui).insert(Hdr);
    } else if has_hdr && !wants_hdr {
        commands.entity(ui).remove::<Hdr>();
    }
}

/// Cameras drawing into the same target must share the same [`Msaa`] sample count. When High
/// Quality mode disables MSAA on a 3D gameplay camera (required by SSAO and SSR), [`UiCamera`]
/// follows and restores default MSAA once no active world camera disables it.
fn match_gameplay_msaa(
    mut ui: Single<&mut Msaa, With<UiCamera>>,
    world_cameras: Query<(&Camera, &Msaa), WorldCameraFilter>,
) {
    let target = if world_cameras
        .iter()
        .any(|(camera, msaa)| camera.is_active && *msaa == Msaa::Off)
    {
        Msaa::Off
    } else {
        Msaa::default()
    };
    if **ui != target {
        **ui = target;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GameplayCamera, MenuBackdropCamera, UiCamera, clear_only_without_gameplay,
        match_gameplay_hdr, match_gameplay_msaa,
    };
    use bevy::camera::Hdr;
    use bevy::prelude::*;

    fn ui_clears(world: &mut World) -> bool {
        world
            .run_system_cached(clear_only_without_gameplay)
            .unwrap();
        let mut ui = world.query_filtered::<&Camera, With<UiCamera>>();
        matches!(
            ui.single(world).unwrap().clear_color,
            ClearColorConfig::Default
        )
    }

    #[test]
    fn the_ui_camera_clears_only_when_no_minigame_is_drawing() {
        let mut world = World::new();
        world.spawn((UiCamera, Camera::default()));
        assert!(ui_clears(&mut world), "menus only");

        let gameplay = world.spawn((GameplayCamera, Camera::default())).id();
        assert!(!ui_clears(&mut world), "drawn over a minigame");

        world.get_mut::<Camera>(gameplay).unwrap().is_active = false;
        assert!(ui_clears(&mut world), "the minigame isn't drawn yet");

        world.get_mut::<Camera>(gameplay).unwrap().is_active = true;
        assert!(!ui_clears(&mut world), "drawn over it again");

        world.despawn(gameplay);
        assert!(ui_clears(&mut world), "back in the menus");
    }

    #[test]
    fn the_ui_camera_uses_hdr_only_over_a_minigame_that_does() {
        let mut world = World::new();
        let ui = world.spawn((UiCamera, Camera::default())).id();
        let gameplay = world.spawn((GameplayCamera, Camera::default())).id();
        let ui_has_hdr = |world: &mut World| {
            world.run_system_cached(match_gameplay_hdr).unwrap();
            world.get::<Hdr>(ui).is_some()
        };
        assert!(!ui_has_hdr(&mut world), "over a plain minigame");

        world.entity_mut(gameplay).insert(Hdr);
        assert!(ui_has_hdr(&mut world), "over one with HDR");

        world.despawn(gameplay);
        assert!(!ui_has_hdr(&mut world), "back in the menus");
    }

    #[test]
    fn the_ui_camera_matches_msaa_off_over_a_high_quality_minigame() {
        let mut world = World::new();
        let ui = world
            .spawn((UiCamera, Camera::default(), Msaa::default()))
            .id();
        let gameplay = world
            .spawn((GameplayCamera, Camera::default(), Msaa::default()))
            .id();

        world.run_system_cached(match_gameplay_msaa).unwrap();
        assert_eq!(*world.get::<Msaa>(ui).unwrap(), Msaa::default());

        world.entity_mut(gameplay).insert(Msaa::Off);
        world.run_system_cached(match_gameplay_msaa).unwrap();
        assert_eq!(*world.get::<Msaa>(ui).unwrap(), Msaa::Off);

        world.despawn(gameplay);
        world.run_system_cached(match_gameplay_msaa).unwrap();
        assert_eq!(*world.get::<Msaa>(ui).unwrap(), Msaa::default());
    }

    #[test]
    fn the_ui_camera_coordinates_with_active_menu_backdrop_camera() {
        let mut world = World::new();
        let ui = world.spawn((UiCamera, Camera::default())).id();
        let backdrop = world
            .spawn((MenuBackdropCamera, Camera::default(), Hdr))
            .id();

        assert!(!ui_clears(&mut world), "over active 3D menu backdrop");
        world.run_system_cached(match_gameplay_hdr).unwrap();
        assert!(world.get::<Hdr>(ui).is_some());

        world.get_mut::<Camera>(backdrop).unwrap().is_active = false;
        assert!(ui_clears(&mut world), "inactive menu backdrop");
        world.run_system_cached(match_gameplay_hdr).unwrap();
        assert!(world.get::<Hdr>(ui).is_none());
    }

    #[test]
    fn gameplay_camera_3d_draws_under_the_ui_camera_with_matching_msaa_and_hdr() {
        use super::{UI_CAMERA_ORDER, gameplay_camera_3d, spawn_ui_camera};
        use crate::minigames::Minigame;
        use crate::session::SessionPhase;

        let mut world = World::new();
        world.run_system_cached(spawn_ui_camera).unwrap();
        let cam_3d = world
            .spawn(gameplay_camera_3d(SessionPhase::Playing(
                Minigame::Shootout,
            )))
            .id();

        assert!(world.get::<GameplayCamera>(cam_3d).is_some());
        assert!(world.get::<Camera3d>(cam_3d).is_some());
        assert!(world.get::<DespawnOnExit<SessionPhase>>(cam_3d).is_some());
        assert!(!ui_clears(&mut world), "UI draws over the 3D camera");

        let ui_entity = world
            .query_filtered::<Entity, With<UiCamera>>()
            .single(&world)
            .unwrap();
        assert_eq!(world.get::<Camera>(cam_3d).unwrap().order, 0);
        assert_eq!(
            world.get::<Camera>(ui_entity).unwrap().order,
            UI_CAMERA_ORDER
        );
        assert_eq!(world.get::<Msaa>(cam_3d), world.get::<Msaa>(ui_entity));
        assert_eq!(
            world.get::<Hdr>(cam_3d).is_some(),
            world.get::<Hdr>(ui_entity).is_some()
        );
        let vignette = world
            .get::<super::Vignette>(cam_3d)
            .expect("3D camera has Vignette");
        assert!((vignette.intensity - super::BASE_VIGNETTE_INTENSITY).abs() < 1e-5);
        assert_eq!(
            world.get::<super::VignetteBase>(cam_3d),
            Some(&super::VignetteBase::DEFAULT)
        );
        assert!(world.get::<SpatialListener>(cam_3d).is_some());
    }
}
