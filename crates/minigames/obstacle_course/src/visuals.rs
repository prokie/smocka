//! Local-only 3D visuals, sunny sky backdrop, forward chase camera, sounds, effects, and HUD for
//! Obstacle Course.

mod course_mesh;
mod effects;
mod hud;
mod props;
mod runners;

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::PHASE;
use super::course_input::CourseInput;
use super::run::RunStatus;
use super::runner::{Runner, RunnerState};
use super::sounds::ObstacleSoundsPlugin;
use super::spectate::Watched;
use course_mesh::CourseMeshPlugin;
use effects::EffectsVisualsPlugin;
use hud::HudVisualsPlugin;
use runners::RunnersVisualsPlugin;
use smocka_shared::camera::{GameplayCamera, gameplay_camera_3d};
use smocka_shared::display::DisplaySettings;
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera};
use smocka_shared::minigames::lighting::{
    Glow, brighter, color_grading, fill_light, shadows, sunlight,
};
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::sky::{SkyClouds, SkyDome};
use smocka_shared::minigames::surroundings::Surroundings;
use smocka_shared::players::local_peer_id;

/// A deeper blue than it looks, as drawing it on the screen pales it.
const SKY_COLOR: Color = Color::srgb(0.10, 0.52, 0.96);
/// How bright the sky is, as a multiple of its colour: drawing it on the screen dulls it too.
const SKY_BRIGHTNESS: f32 = 1.6;
const HAZE_COLOR: Color = Color::srgb(0.76, 0.90, 0.99);
const SUN_COLOR: Color = Color::srgb(1.0, 0.96, 0.88);
const SUN_ILLUMINANCE: f32 = 6_000.0;
const FILL_COLOR: Color = Color::srgb(0.55, 0.74, 1.0);
const FILL_ILLUMINANCE: f32 = 1_250.0;
/// Together with the sun and the fill light, just enough for things to be about as bright as their
/// colours. Much more, and tonemapping fades every colour towards white.
const AMBIENT_BRIGHTNESS: f32 = 205.0;
/// Makes up for the colour that tonemapping takes away.
const SATURATION: f32 = 1.45;
const TOWARD_SUN: Vec3 = Vec3::new(22.0, 38.0, 18.0);

/// Full-sphere floating sky dome with sunlit haze at the horizon, cloud-lit blue below (no
/// planetary ground under the suspended course), and high-altitude drifting cumulus clouds.
const SKY_DOME: SkyDome = SkyDome {
    zenith: Color::srgb(0.06, 0.32, 0.84),
    mid_sky: Color::srgb(0.14, 0.52, 0.94),
    horizon: HAZE_COLOR,
    ground: Color::srgb(0.36, 0.66, 0.95),
    sun_color: SUN_COLOR,
    toward_sun: TOWARD_SUN,
    brightness: 1.45,
    horizon_seed: 0x4F42_5354_0001,
    horizon_layers: &[],
    clouds: Some(SkyClouds {
        count: 26,
        distance: (290.0, 380.0),
        elevation: (0.14, 0.45),
        top_color: Color::srgb(1.0, 1.0, 0.99),
        shade_color: Color::srgb(0.68, 0.82, 0.98),
        drift_rad_per_sec: 0.0042,
        seed: 0x4F42_5354_0002,
    }),
};

/// What lights the course from all around. It floats in the open, so there's sky on every side, and
/// sunlit clouds below.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.32, 0.62, 0.96),
    horizon: HAZE_COLOR,
    walls: HAZE_COLOR,
    ground: Color::srgb(0.70, 0.82, 0.92),
    wall_height: 0.0,
    sun_glow: Color::linear_rgb(1.6, 1.5, 1.3),
    toward_sun: TOWARD_SUN,
};

const GLOW: Glow = Glow {
    above: 3.0,
    strength: 0.30,
};
const SHAKE_ANGLE: f32 = 2.0_f32.to_radians();
const CAMERA_OFFSET: Vec3 = Vec3::new(0.0, 4.7, 7.8);
const CAMERA_LOOK_AHEAD: Vec3 = Vec3::new(0.0, 1.1, -3.8);
const CAMERA_SMOOTHING: f32 = 8.5;

/// Local-only visuals, sound and HUD for Obstacle Course.
pub struct ObstacleCourseVisualsPlugin;

impl Plugin for ObstacleCourseVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ObstacleSoundsPlugin,
            CourseMeshPlugin,
            RunnersVisualsPlugin,
            EffectsVisualsPlugin,
            HudVisualsPlugin,
        ));
        app.add_systems(OnEnter(PHASE), spawn_camera_and_clouds);
        app.add_systems(Update, apply_camera_fov.run_if(in_state(PHASE)));
        app.add_systems(
            PostUpdate,
            sync_camera.before(ShakeCameras).run_if(in_state(PHASE)),
        );
    }
}

fn spawn_camera_and_clouds(
    display: Option<Res<DisplaySettings>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let fov = display
        .map_or(DisplaySettings::default().fov_degrees, |d| d.fov_degrees)
        .clamp(60, 110);
    commands.spawn((
        gameplay_camera_3d(PHASE),
        ShakyCamera::turning(SHAKE_ANGLE),
        GLOW,
        // Not `OpenSky`: that draws the ground below the horizon, and there's only sky below here.
        SKY_DOME,
        color_grading(0.01, SATURATION, 1.05),
        Projection::Perspective(PerspectiveProjection {
            fov: (fov as f32).to_radians(),
            near: 0.05,
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(brighter(SKY_COLOR, SKY_BRIGHTNESS)),
            ..default()
        },
        DistanceFog {
            color: SKY_DOME.horizon_light(),
            falloff: FogFalloff::Linear {
                start: 68.0,
                end: 220.0,
            },
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.94, 0.97, 1.0),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        Transform::from_translation(CAMERA_OFFSET).looking_at(CAMERA_LOOK_AHEAD, Vec3::Y),
    ));

    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, TOWARD_SUN, shadows(26.0, 85.0)),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, Vec3::new(-18.0, 14.0, -14.0)),
        DespawnOnExit(PHASE),
    ));

    // Fluffy multi-puff cumulus sky clouds drifting far below and beside the suspended gauntlet.
    let mut clouds = Model::default();
    let cloud_top = Color::srgb(0.99, 0.99, 1.0);
    let cloud_belly = Color::srgb(0.84, 0.91, 0.99);
    for i in 0..32 {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let x = side * (16.5 + (i % 4) as f32 * 9.5);
        let y = -11.5 - (i % 3) as f32 * 4.2 + if i % 5 == 0 { 16.0 } else { 0.0 };
        let z = 14.0 - i as f32 * 9.5;
        let base_r = 4.0 + (i % 3) as f32 * 1.3;
        clouds.add(
            Sphere::new(base_r).mesh().ico(2).unwrap(),
            cloud_belly,
            Transform::from_xyz(x, y - 0.35, z).with_scale(Vec3::new(1.65, 0.45, 1.25)),
        );
        clouds.add(
            Sphere::new(base_r * 0.85).mesh().ico(2).unwrap(),
            cloud_top,
            Transform::from_xyz(x - base_r * 0.25, y + 0.55, z + 0.2)
                .with_scale(Vec3::new(1.25, 0.62, 1.05)),
        );
        clouds.add(
            Sphere::new(base_r * 0.70).mesh().ico(2).unwrap(),
            cloud_top,
            Transform::from_xyz(x + base_r * 0.85, y + 0.35, z - 0.7)
                .with_scale(Vec3::new(1.25, 0.55, 1.0)),
        );
        clouds.add(
            Sphere::new(base_r * 0.55).mesh().ico(2).unwrap(),
            cloud_top,
            Transform::from_xyz(x - base_r * 0.95, y + 0.20, z - 0.4)
                .with_scale(Vec3::new(1.10, 0.48, 0.95)),
        );
    }
    let cloud_mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.95,
        reflectance: 0.05,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(clouds.build())),
        MeshMaterial3d(cloud_mat),
        Transform::default(),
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

type CameraRunnerRow<'w> = (
    &'w Runner,
    &'w RunnerState,
    &'w RunStatus,
    Has<InputMarker<CourseInput>>,
);

fn sync_camera(
    time: Res<Time>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    runners: Query<CameraRunnerRow>,
    mut camera: Single<&mut Transform, With<GameplayCamera>>,
) {
    let you = local_peer_id(&local_client);
    let own_running = you.is_some_and(|you| {
        runners
            .iter()
            .any(|(r, _, s, _)| r.owner == you && *s == RunStatus::Running)
    });

    let target_state = runners
        .iter()
        .find(|(r, _, s, own)| **s == RunStatus::Running && watched.follows(r, *own, own_running))
        .or_else(|| runners.iter().find(|(.., own)| *own))
        .or_else(|| runners.iter().next());

    let Some((_, state, ..)) = target_state else {
        return;
    };

    let focus = Vec3::new(state.position.x * 0.65, state.position.y, state.position.z);
    let desired_pos = focus + CAMERA_OFFSET;
    let look_at = focus + CAMERA_LOOK_AHEAD;
    let desired = Transform::from_translation(desired_pos).looking_at(look_at, Vec3::Y);

    let alpha = 1.0 - (-CAMERA_SMOOTHING * time.delta_secs()).exp();
    if camera.translation.distance_squared(desired.translation) > 144.0 {
        **camera = desired;
    } else {
        camera.translation = camera.translation.lerp(desired.translation, alpha);
        camera.rotation = camera.rotation.slerp(desired.rotation, alpha);
    }
}
