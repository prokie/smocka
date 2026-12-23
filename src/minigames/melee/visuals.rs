//! Local-only 3D visuals and HUD for Medieval Melee: first-person camera, cursor grab, lighting,
//! procedural weapons/shields/knights, flickering braziers, fire ring, spark/splinter bursts, and
//! combat HUD.

mod arena_mesh;
mod effects;
mod hud;
mod knights;
mod viewmodel;
mod weapons;

use avian3d::physics_transform::PhysicsTransformSystems;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::PHASE;
use super::body::{Fighter, FighterState, Health, look_rotation};
use super::config::{ARENA_HALF_X, ARENA_HALF_Z, EYE_HEIGHT, PLAYER_HEIGHT};
use super::melee_input::{LookAngles, MeleeInput};
use super::sounds::MeleeSoundsPlugin;
use super::spectate::Watched;
use crate::camera::{GameplayCamera, gameplay_camera_3d};
use crate::display::DisplaySettings;
use crate::menu::MenuOverlay;
use crate::minigames::impact::{ShakeCameras, ShakyCamera};
use crate::minigames::lighting::{Glow, arena_shadows, fill_light, sunlight};
use crate::players::local_peer_id;
use arena_mesh::ArenaVisualsPlugin;
use effects::EffectsPlugin;
use hud::HudPlugin;
use knights::KnightsPlugin;
use viewmodel::ViewModelPlugin;

const SKY_COLOR: Color = Color::srgb(0.42, 0.36, 0.34);
const HAZE_COLOR: Color = Color::srgb(0.55, 0.45, 0.38);
const SUN_COLOR: Color = Color::srgb(1.0, 0.88, 0.72);
const SUN_ILLUMINANCE: f32 = 12_000.0;
const FILL_COLOR: Color = Color::srgb(0.52, 0.62, 0.82);
const FILL_ILLUMINANCE: f32 = 2_400.0;
const AMBIENT_BRIGHTNESS: f32 = 420.0;

const GLOW: Glow = Glow {
    above: 2.2,
    strength: 0.45,
};
const SHAKE_ANGLE: f32 = 3.0_f32.to_radians();
const EYE_OFFSET_Y: f32 = EYE_HEIGHT - PLAYER_HEIGHT * 0.5;
const WAITING_VIEW: Vec3 = Vec3::new(-ARENA_HALF_X + 2.0, 8.5, -ARENA_HALF_Z + 2.0);

/// Local-only visuals, sound and HUD for Medieval Melee.
pub struct MeleeVisualsPlugin;

impl Plugin for MeleeVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MeleeSoundsPlugin,
            ArenaVisualsPlugin,
            KnightsPlugin,
            ViewModelPlugin,
            EffectsPlugin,
            HudPlugin,
        ));
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(OnExit(PHASE), release_cursor);
        app.add_systems(
            Update,
            (apply_camera_fov, update_cursor_grab).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            sync_camera
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_camera(display: Option<Res<DisplaySettings>>, mut commands: Commands) {
    let fov = display
        .map_or(DisplaySettings::default().fov_degrees, |d| d.fov_degrees)
        .clamp(60, 110);
    let cam = commands
        .spawn((
            gameplay_camera_3d(PHASE),
            ShakyCamera::turning(SHAKE_ANGLE),
            GLOW,
            Projection::Perspective(PerspectiveProjection {
                fov: (fov as f32).to_radians(),
                near: 0.05,
                ..default()
            }),
            Camera {
                clear_color: ClearColorConfig::Custom(SKY_COLOR),
                ..default()
            },
            DistanceFog {
                color: HAZE_COLOR,
                falloff: FogFalloff::Linear {
                    start: 22.0,
                    end: 78.0,
                },
                ..default()
            },
            AmbientLight {
                color: Color::srgb(0.95, 0.88, 0.80),
                brightness: AMBIENT_BRIGHTNESS,
                ..default()
            },
            Transform::from_translation(WAITING_VIEW).looking_at(Vec3::ZERO, Vec3::Y),
        ))
        .id();
    viewmodel::spawn_view_rig(&mut commands, cam);
    commands.spawn((
        sunlight(
            SUN_COLOR,
            SUN_ILLUMINANCE,
            Vec3::new(16.0, 26.0, 12.0),
            arena_shadows(),
        ),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, Vec3::new(-14.0, 12.0, -10.0)),
        DespawnOnExit(PHASE),
    ));
}

fn apply_camera_fov(
    display: Option<Res<DisplaySettings>>,
    mut proj: Query<&mut Projection, With<GameplayCamera>>,
) {
    let Some(display) = display else {
        return;
    };
    let wanted = (display.fov_degrees.clamp(60, 110) as f32).to_radians();
    for mut p in &mut proj {
        if let Projection::Perspective(ref mut persp) = *p
            && (persp.fov - wanted).abs() > 1e-4
        {
            persp.fov = wanted;
        }
    }
}

fn update_cursor_grab(
    overlays: Query<(), MenuOverlay>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let want_grab = overlays.is_empty();
    for mut opts in &mut cursor {
        let target_mode = if want_grab {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
        if opts.grab_mode != target_mode {
            opts.grab_mode = target_mode;
            opts.visible = !want_grab;
        }
    }
}

fn release_cursor(mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    for mut opts in &mut cursor {
        opts.grab_mode = CursorGrabMode::None;
        opts.visible = true;
    }
}

type CameraFighterRow<'w> = (
    &'w Fighter,
    &'w FighterState,
    &'w Health,
    &'w Transform,
    Has<InputMarker<MeleeInput>>,
);

fn sync_camera(
    look: Res<LookAngles>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<CameraFighterRow>,
    mut camera: Single<&mut Transform, (With<GameplayCamera>, Without<Fighter>)>,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, _, h, _, _)| f.owner == you && h.is_alive())
    });

    if let Some((_, state, _, tf, _)) = fighters
        .iter()
        .find(|(f, _, h, _, own)| h.is_alive() && watched.sees_through(f, *own, own_alive))
    {
        camera.translation = tf.translation + Vec3::Y * EYE_OFFSET_Y;
        camera.rotation = if own_alive && look.initialized {
            look.rotation()
        } else {
            look_rotation(state.yaw, state.pitch)
        };
    }
}
