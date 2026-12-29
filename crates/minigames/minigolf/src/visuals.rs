//! Local-only 3D visuals, lighting, orbit/overview camera, cursor grab, sounds, effects, and HUD
//! for Minigolf.

mod balls;
mod course_mesh;
mod effects;
mod hud;
mod props;

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::PHASE;
use super::ball::{BallState, GolfBall};
use super::config::{BALL_RADIUS, OVERVIEW_PITCH};
use super::course::{GROUND_Y, hole_layout, yaw_dir_xz};
use super::minigolf_input::{GolfCamera, MinigolfInput};
use super::round::GolfMatch;
use super::sounds::MinigolfSoundsPlugin;
use super::spectate::Watched;
use balls::BallsVisualsPlugin;
use course_mesh::CourseVisualsPlugin;
use effects::EffectsVisualsPlugin;
use hud::HudVisualsPlugin;
use smocka_shared::camera::{GameplayCamera, gameplay_camera_3d};
use smocka_shared::display::DisplaySettings;
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera};
use smocka_shared::minigames::lighting::{
    Glow, OpenSky, color_grading, fill_light, shadows, sunlight,
};
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::sky::{HorizonLayer, SkyClouds, SkyDome};
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use smocka_shared::minigames::surroundings::Surroundings;
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;

const SKY_COLOR: Color = Color::srgb(0.46, 0.74, 0.96);
const HAZE_COLOR: Color = Color::srgb(0.68, 0.85, 0.96);
const SUN_COLOR: Color = Color::srgb(1.0, 0.95, 0.84);
const SUN_ILLUMINANCE: f32 = 6_800.0;
const FILL_COLOR: Color = Color::srgb(0.55, 0.72, 0.98);
const FILL_ILLUMINANCE: f32 = 1_300.0;
/// Together with the sun and the fill light, just enough for things to be about as bright as their
/// colours. Much more, and tonemapping fades every colour towards white.
const AMBIENT_BRIGHTNESS: f32 = 220.0;
/// Makes up for the colour that tonemapping takes away.
const SATURATION: f32 = 1.25;
const TOWARD_SUN: Vec3 = Vec3::new(18.0, 32.0, 14.0);

/// Distant hazy blue mountain ridge rising beyond Minigolf's rolling green park hills.
const HORIZON_LAYERS: &[HorizonLayer] = &[HorizonLayer {
    distance: 420.0,
    max_height: 76.0,
    feet_y: -18.0,
    lit_color: Color::srgb(0.32, 0.52, 0.76),
    shade_color: Color::srgb(0.22, 0.38, 0.62),
    haziness: 0.42,
    sharp_peaks: true,
}];

/// Sunny park sky dome (for standard quality), distant mountain ridge, and drifting cumulus clouds.
const SKY_DOME: SkyDome = SkyDome {
    zenith: Color::srgb(0.08, 0.34, 0.82),
    mid_sky: Color::srgb(0.16, 0.52, 0.92),
    horizon: HAZE_COLOR,
    ground: Color::srgb(0.24, 0.50, 0.26),
    sun_color: SUN_COLOR,
    toward_sun: TOWARD_SUN,
    brightness: 1.42,
    horizon_seed: 0x474F_4C46_0001,
    horizon_layers: HORIZON_LAYERS,
    clouds: Some(SkyClouds {
        count: 28,
        distance: (285.0, 370.0),
        elevation: (0.16, 0.42),
        top_color: Color::srgb(1.0, 1.0, 0.99),
        shade_color: Color::srgb(0.64, 0.78, 0.96),
        drift_rad_per_sec: 0.004,
        seed: 0x474F_4C46_0002,
    }),
};

/// What the balls reflect: a sunny sky over the hills and the grass.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.30, 0.58, 0.94),
    horizon: HAZE_COLOR,
    walls: Color::srgb(0.24, 0.52, 0.26),
    ground: Color::srgb(0.32, 0.58, 0.32),
    wall_height: 0.12,
    sun_glow: Color::linear_rgb(1.6, 1.45, 1.2),
    toward_sun: TOWARD_SUN,
};

const GLOW: Glow = Glow {
    above: 3.0,
    strength: 0.30,
};
const SHAKE_ANGLE: f32 = 1.6_f32.to_radians();
const CAMERA_DISTANCE: f32 = 3.9;
const CAMERA_TARGET_LIFT: f32 = 0.25;
const CAMERA_SMOOTHING: f32 = 10.0;

/// Local-only visuals, sound and HUD for Minigolf.
pub struct MinigolfVisualsPlugin;

impl Plugin for MinigolfVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MinigolfSoundsPlugin,
            CourseVisualsPlugin,
            BallsVisualsPlugin,
            EffectsVisualsPlugin,
            HudVisualsPlugin,
        ));
        app.add_systems(OnEnter(PHASE), spawn_camera_and_park);
        app.add_systems(OnExit(PHASE), release_cursor);
        app.add_systems(
            Update,
            (apply_camera_fov, update_cursor_grab).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            sync_camera.before(ShakeCameras).run_if(in_state(PHASE)),
        );
    }
}

fn spawn_camera_and_park(
    display: Option<Res<DisplaySettings>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut commands: Commands,
) {
    let fov = display
        .map_or(DisplaySettings::default().fov_degrees, |d| d.fov_degrees)
        .clamp(60, 110);
    commands.spawn((
        gameplay_camera_3d(PHASE),
        ShakyCamera::turning(SHAKE_ANGLE),
        GLOW,
        OpenSky,
        SKY_DOME,
        color_grading(0.025, SATURATION, 1.04),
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
                start: 34.0,
                end: 110.0,
            },
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.92, 0.96, 1.0),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        Transform::from_xyz(0.0, 5.5, 9.5).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, TOWARD_SUN, shadows(22.0, 70.0)),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, Vec3::new(-16.0, 14.0, -12.0)),
        DespawnOnExit(PHASE),
    ));

    // Distant sunny adventure park meadow and rolling perimeter hills.
    let mut park = Model::default();
    park.add(
        Cylinder::new(95.0, 0.4).mesh().resolution(32),
        Color::srgb(0.24, 0.56, 0.25),
        Transform::from_xyz(0.0, GROUND_Y - 0.2, 0.0),
    );
    let hill_colors = [
        Color::srgb(0.20, 0.50, 0.23),
        Color::srgb(0.27, 0.58, 0.28),
        Color::srgb(0.18, 0.45, 0.22),
    ];
    for i in 0..16 {
        let angle = std::f32::consts::TAU * i as f32 / 16.0;
        let dist = 42.0 + (i % 3) as f32 * 9.0;
        let radius = 14.0 + (i % 4) as f32 * 4.0;
        let height = 4.5 + (i % 3) as f32 * 2.5;
        park.add(
            Sphere::new(1.0).mesh().ico(2).unwrap(),
            hill_colors[i % hill_colors.len()],
            Transform::from_xyz(angle.cos() * dist, GROUND_Y - 0.2, angle.sin() * dist)
                .with_scale(Vec3::new(radius, height, radius)),
        );
    }
    let park_mat = materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.92,
            reflectance: 0.1,
            ..default()
        },
        extension: SurfaceGrain::grass(),
    });
    commands.spawn((
        Mesh3d(meshes.add(park.build())),
        MeshMaterial3d(park_mat),
        Transform::default(),
        DespawnOnExit(PHASE),
    ));
}

/// Where to draw a ball that's at `position`. One that has left the course falls on through the
/// grass before it's put back, so it's drawn lying on it.
fn above_grass(position: Vec3) -> Vec3 {
    position.with_y(position.y.max(GROUND_Y + BALL_RADIUS))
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
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
    golf_match: Option<Single<&GolfMatch>>,
    own_ball: Query<&BallState, With<InputMarker<MinigolfInput>>>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    let between = golf_match.is_some_and(|m| m.between_holes);
    let own_active = own_ball.iter().any(|s| !s.is_hole_finished());
    let should_grab = window.focused && overlays.is_empty() && !between && own_active;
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

fn release_cursor(mut cursor: Option<Single<&mut CursorOptions, With<PrimaryWindow>>>) {
    if let Some(ref mut cursor) = cursor {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_camera(
    time: Res<Time>,
    golf_cam: Res<GolfCamera>,
    watched: Res<Watched>,
    golf_match: Option<Single<&GolfMatch>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    balls: Query<(&GolfBall, &BallState, Has<InputMarker<MinigolfInput>>)>,
    mut camera: Single<&mut Transform, With<GameplayCamera>>,
) {
    let Some(golf_match) = golf_match else {
        return;
    };
    let hole = hole_layout(golf_match.hole_index);
    let you = local_peer_id(&local_client);
    let own_playing = you.is_some_and(|you| {
        balls
            .iter()
            .any(|(b, s, _)| b.owner == you && !s.is_hole_finished())
    });

    let (desired_pos, look_target) = if golf_cam.overview || golf_match.between_holes {
        let dir = yaw_dir_xz(golf_cam.yaw);
        let pitch_cos = OVERVIEW_PITCH.cos();
        let pitch_sin = (-OVERVIEW_PITCH).sin();
        let offset =
            Vec3::new(-dir.x * pitch_cos, pitch_sin, -dir.y * pitch_cos) * hole.overview_distance;
        (hole.overview_focus + offset, hole.overview_focus)
    } else if let Some((_, state, _)) = balls
        .iter()
        .find(|(b, _, own)| watched.follows(b, *own, own_playing))
    {
        let yaw = if own_playing {
            golf_cam.yaw
        } else {
            state.aim_yaw
        };
        let pitch = golf_cam.pitch;
        let dir = yaw_dir_xz(yaw);
        let pitch_cos = pitch.cos();
        let pitch_sin = (-pitch).sin();
        let offset = Vec3::new(-dir.x * pitch_cos, pitch_sin, -dir.y * pitch_cos) * CAMERA_DISTANCE;
        let target = state.position + Vec3::Y * CAMERA_TARGET_LIFT;
        (target + offset, target)
    } else {
        let offset = Vec3::new(
            0.0,
            hole.overview_distance * 0.72,
            hole.overview_distance * 0.65,
        );
        (hole.overview_focus + offset, hole.overview_focus)
    };

    let desired = Transform::from_translation(desired_pos).looking_at(look_target, Vec3::Y);
    let alpha = 1.0 - (-CAMERA_SMOOTHING * time.delta_secs()).exp();
    if camera.translation.distance_squared(desired.translation) > 100.0 {
        **camera = desired;
    } else {
        camera.translation = camera.translation.lerp(desired.translation, alpha);
        camera.rotation = camera.rotation.slerp(desired.rotation, alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_that_fell_off_the_course_is_drawn_on_the_grass() {
        let fallen = Vec3::new(4.0, hole_layout(0).water_y, 1.0);
        let drawn = above_grass(fallen);
        assert_eq!(drawn, Vec3::new(4.0, GROUND_Y + BALL_RADIUS, 1.0));

        let on_the_tee = hole_layout(0).tee + Vec3::Y * BALL_RADIUS;
        assert_eq!(above_grass(on_the_tee), on_the_tee);
    }
}
