//! Racing's 3D angled follow camera: glides over the track looking down at your car (or the race
//! leader for spectators) with velocity look-ahead so upcoming corners come into view in time,
//! clamped to the track's bounds so the meadow never runs empty.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::RacingInput;
use super::car::{Car, CarState};
use super::progress::{RaceProgress, running_order};
use super::track::TrackId;
use super::visuals::{from_world, sync_car_transform, to_world};
use crate::camera::gameplay_camera_3d;
use crate::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use crate::minigames::impact::{ShakeCameras, ShakyCamera};
use crate::minigames::lighting::{
    Glow, OpenSky, SpeedBlur, color_grading, fill_light, shadows, sunlight,
};
use crate::minigames::surroundings::Surroundings;

/// How far ahead (in seconds of current velocity) the camera looks.
const LOOK_AHEAD_TIME: f32 = 0.35;
/// Furthest the camera looks ahead of the car, in 2D world units, so boosted cars stay in view.
const MAX_LOOK_AHEAD: f32 = 90.0;
/// Exponential follow rate (per second): higher tracks tighter, lower glides softer.
const FOLLOW_RATE: f32 = 7.0;
/// How far a hard bump can shake the camera, in metres.
const SHAKE_REACH: f32 = 0.35;

/// Camera offset from the ground focus point in 3D metres (pitch ≈ 53.7°).
pub(super) const CAMERA_OFFSET: Vec3 = Vec3::new(0.0, 17.0, 12.5);
/// Vertical field of view of the angled diorama camera, in degrees.
const CAMERA_FOV_DEGREES: f32 = 44.0;
const SKY_COLOR: Color = Color::srgb(0.42, 0.68, 0.92);
/// Together with the sun and the fill light, just enough for the grass to be about as bright as in
/// the track's picture. Much more, and tonemapping fades every colour towards white.
const AMBIENT_BRIGHTNESS: f32 = 185.0;
const SUN_COLOR: Color = Color::srgb(1.0, 0.98, 0.92);
const SUN_ILLUMINANCE: f32 = 5_000.0;
const SUN_FROM: Vec3 = Vec3::new(18.0, 34.0, 14.0);
/// Skylight on the side of things away from the sun.
const FILL_COLOR: Color = Color::srgb(0.60, 0.76, 1.0);
const FILL_ILLUMINANCE: f32 = 930.0;
const FILL_FROM: Vec3 = Vec3::new(-20.0, 14.0, 6.0);

/// What's brighter than this glows: a little more than the white of the kerbs in the sun.
const GLOW: Glow = Glow {
    above: 2.2,
    strength: 0.3,
};
/// Makes up for the colour that tonemapping takes away, so the grass is as green as in the track's
/// picture.
const SATURATION: f32 = 1.45;

/// The haze things fade into, from the first of these distances from the camera to the second, in
/// metres. The cars are nearer than the first. The camera looks down, so it never sees further
/// than about a third of the way.
const HAZE_COLOR: Color = Color::srgb(0.66, 0.82, 0.95);
const HAZE: (f32, f32) = (25.0, 95.0);
/// What the cars' paint reflects: a clear sky over the trees and the meadow.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.30, 0.56, 0.92),
    horizon: HAZE_COLOR,
    walls: Color::srgb(0.26, 0.46, 0.30),
    ground: Color::srgb(0.40, 0.56, 0.39),
    wall_height: 0.1,
    sun_glow: Color::linear_rgb(1.6, 1.5, 1.3),
    toward_sun: SUN_FROM,
};
const SHADOW_DISTANCE: f32 = 85.0;
const SHARP_SHADOW_DISTANCE: f32 = 32.0;

/// Racing's 3D gameplay camera and its smooth ground-tracking state.
#[derive(Component, Default)]
pub struct RacingCamera {
    initialized: bool,
    snapped_to_own: bool,
    /// Current smoothed 2D focus point on the track plane.
    focus: Vec2,
}

/// Spawns and updates the 3D racing camera and outdoor sunlight. Added by
/// [`RacingVisualsPlugin`](super::RacingVisualsPlugin).
pub struct RacingCameraPlugin;

impl Plugin for RacingCameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(
            PostUpdate,
            follow_car
                .after(sync_car_transform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_camera(mut commands: Commands) {
    debug!("Spawning the 3D racing camera and sunlight");
    commands.spawn((
        RacingCamera::default(),
        gameplay_camera_3d(PHASE),
        ShakyCamera::reaching(SHAKE_REACH),
        OpenSky,
        SpeedBlur {
            shutter_angle: 0.30,
            samples: 2,
        },
        color_grading(0.02, SATURATION, 1.06),
        Projection::Perspective(PerspectiveProjection {
            fov: CAMERA_FOV_DEGREES.to_radians(),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.95, 0.97, 1.0),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        DistanceFog {
            color: HAZE_COLOR,
            falloff: FogFalloff::Linear {
                start: HAZE.0,
                end: HAZE.1,
            },
            ..default()
        },
        GLOW,
        Transform::from_translation(CAMERA_OFFSET).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        sunlight(
            SUN_COLOR,
            SUN_ILLUMINANCE,
            SUN_FROM,
            shadows(SHARP_SHADOW_DISTANCE, SHADOW_DISTANCE),
        ),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
        DespawnOnExit(PHASE),
    ));
}

/// Where the camera wants to aim for a car at `position` moving at `velocity`: slightly ahead of
/// the car so upcoming bends are visible sooner.
pub fn camera_target(position: Vec2, velocity: Vec2) -> Vec2 {
    position + (velocity * LOOK_AHEAD_TIME).clamp_length_max(MAX_LOOK_AHEAD)
}

/// Move `current` smoothly toward `target` over `dt` seconds with frame-rate-independent damping.
pub fn step_camera(current: Vec2, target: Vec2, dt: f32) -> Vec2 {
    let alpha = 1.0 - (-FOLLOW_RATE * dt.max(0.0)).exp();
    current.lerp(target, alpha)
}

/// Each car's state, progress, smoothed transform, and whether it is this player's own.
type FocusCar = (
    &'static CarState,
    &'static RaceProgress,
    &'static Transform,
    Has<InputMarker<RacingInput>>,
);

/// How far from the camera's ground focus point the perspective frustum reaches on the `y = 0`
/// plane, in 2D simulation world units: `(half_width, south_reach, north_reach)`.
pub fn ground_view_reach(fov: f32, aspect: f32) -> (f32, f32, f32) {
    use super::visuals::WORLD_SCALE;

    let forward = (-CAMERA_OFFSET).normalize();
    let right = Vec3::X;
    let up = right.cross(forward);
    let tan_v = (fov * 0.5).tan();
    let half_width = (CAMERA_OFFSET.length() * tan_v * aspect) / WORLD_SCALE;

    let near_dir = forward - tan_v * up;
    let t_near = -CAMERA_OFFSET.y / near_dir.y;
    let south_reach = (CAMERA_OFFSET.z + t_near * near_dir.z).max(0.0) / WORLD_SCALE;

    let far_dir = forward + tan_v * up;
    let t_far = -CAMERA_OFFSET.y / far_dir.y;
    let north_reach = -(CAMERA_OFFSET.z + t_far * far_dir.z).min(0.0) / WORLD_SCALE;

    (half_width, south_reach, north_reach)
}

/// Clamp `target` so the tilted camera's ground footprint `(half_width, south, north)` stays
/// inside a track of `track_size` centred on `(0, 0)`.
pub fn clamp_camera_to_ground(
    target: Vec2,
    track_size: Vec2,
    half_width: f32,
    south: f32,
    north: f32,
) -> Vec2 {
    let max_x = (track_size.x * 0.5 - half_width).max(0.0);
    let x = target.x.clamp(-max_x, max_x);
    let min_y = -track_size.y * 0.5 + south;
    let max_y = track_size.y * 0.5 - north;
    let y = if min_y >= max_y {
        0.0
    } else {
        target.y.clamp(min_y, max_y)
    };
    Vec2::new(x, y)
}

/// Pan the 3D racing camera to follow this player's car (or the race leader for spectators),
/// smoothly with velocity look-ahead and clamped to the ground area the camera actually sees.
fn follow_car(
    time: Res<Time>,
    track: Option<Single<&TrackId>>,
    cars: Query<FocusCar, With<Car>>,
    camera: Single<(&mut Transform, &mut RacingCamera, Option<&Projection>), Without<Car>>,
) {
    let Some(track) = track.map(|id| id.track()) else {
        return;
    };
    let focus = cars
        .iter()
        .find(|(_, _, _, own)| *own)
        .map(|(state, _, transform, _)| (state, transform, true))
        .or_else(|| {
            cars.iter()
                .min_by_key(|(state, progress, _, _)| {
                    running_order(track, **progress, state.position)
                })
                .map(|(state, _, transform, _)| (state, transform, false))
        });
    let Some((state, car_transform, is_own)) = focus else {
        return;
    };

    let (mut cam_transform, mut follow, projection) = camera.into_inner();
    let (fov, aspect) = match projection {
        Some(Projection::Perspective(perspective)) => (perspective.fov, perspective.aspect_ratio),
        _ => (CAMERA_FOV_DEGREES.to_radians(), VIEW_WIDTH / VIEW_HEIGHT),
    };
    let (half_width, south, north) = ground_view_reach(fov, aspect);
    let desired = clamp_camera_to_ground(
        camera_target(from_world(car_transform.translation), state.velocity()),
        track.size(),
        half_width,
        south,
        north,
    );

    let next = if !follow.initialized || (is_own && !follow.snapped_to_own) {
        follow.initialized = true;
        follow.snapped_to_own = is_own;
        desired
    } else {
        clamp_camera_to_ground(
            step_camera(follow.focus, desired, time.delta_secs()),
            track.size(),
            half_width,
            south,
            north,
        )
    };
    follow.focus = next;
    let ground = to_world(next, 0.0);
    *cam_transform =
        Transform::from_translation(ground + CAMERA_OFFSET).looking_at(ground, Vec3::Y);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{
        CAMERA_FOV_DEGREES, CAMERA_OFFSET, LOOK_AHEAD_TIME, MAX_LOOK_AHEAD, RacingCamera,
        camera_target, clamp_camera_to_ground, follow_car, ground_view_reach, step_camera,
    };
    use crate::minigames::racing::RacingInput;
    use crate::minigames::racing::car::{Car, CarState};
    use crate::minigames::racing::progress::RaceProgress;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::racing::visuals::to_world;

    #[test]
    fn look_ahead_leads_the_car_and_caps_at_max() {
        assert_eq!(
            camera_target(Vec2::new(10.0, 20.0), Vec2::ZERO),
            Vec2::new(10.0, 20.0)
        );
        let moving = camera_target(Vec2::ZERO, Vec2::new(200.0, 0.0));
        assert!((moving.x - 200.0 * LOOK_AHEAD_TIME).abs() < 1e-3);
        let fast = camera_target(Vec2::ZERO, Vec2::new(1000.0, 0.0));
        assert!((fast.x - MAX_LOOK_AHEAD).abs() < 1e-3);
    }

    #[test]
    fn step_camera_moves_towards_target_without_overshooting() {
        let start = Vec2::ZERO;
        let target = Vec2::new(100.0, 0.0);
        let after_tick = step_camera(start, target, 1.0 / 60.0);
        assert!(after_tick.x > 0.0 && after_tick.x < target.x);
        let after_second = step_camera(start, target, 1.0);
        assert!(after_second.x > 99.0 && after_second.x <= target.x);
    }

    fn camera_world(dt: f32) -> (World, Entity) {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs_f32(dt));
        world.insert_resource(time);
        world.spawn(TrackId::FigureEight);
        let camera = world
            .spawn((RacingCamera::default(), Transform::default()))
            .id();
        (world, camera)
    }

    #[test]
    fn camera_snaps_to_own_car_on_first_frame_then_follows_smoothly() {
        let (mut world, camera) = camera_world(1.0 / 60.0);
        let start = Vec2::new(-120.0, -80.0);
        let car = world
            .spawn((
                Car {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                },
                CarState::parked(start, 0.0),
                RaceProgress::on_grid(),
                InputMarker::<RacingInput>::default(),
                Transform::from_translation(to_world(start, 0.0)),
            ))
            .id();

        world.run_system_once(follow_car).unwrap();
        let expected_start = to_world(start, 0.0) + CAMERA_OFFSET;
        assert!(
            world
                .get::<Transform>(camera)
                .unwrap()
                .translation
                .distance(expected_start)
                < 1e-4
        );

        // Move the car forward: next frame pans smoothly rather than teleporting.
        let moved = start + Vec2::new(80.0, 0.0);
        world.get_mut::<Transform>(car).unwrap().translation = to_world(moved, 0.0);
        world.get_mut::<CarState>(car).unwrap().speed = 200.0;
        world.run_system_once(follow_car).unwrap();
        let cam_x = world.get::<Transform>(camera).unwrap().translation.x;
        let start_x = to_world(start, 0.0).x;
        let moved_x = to_world(moved, 0.0).x;
        assert!(cam_x > start_x && cam_x < moved_x, "{cam_x}");
    }

    #[test]
    fn spectator_camera_follows_the_race_leader() {
        let (mut world, camera) = camera_world(1.0 / 60.0);
        let behind_pos = Vec2::new(-200.0, -80.0);
        let leader_pos = Vec2::new(150.0, 40.0);
        world.spawn((
            Car {
                owner: PeerId::Netcode(1),
                name: "Ada".into(),
                color: 0,
            },
            CarState::parked(behind_pos, 0.0),
            RaceProgress::on_grid(),
            Transform::from_translation(to_world(behind_pos, 0.0)),
        ));
        world.spawn((
            Car {
                owner: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
            },
            CarState::parked(leader_pos, 0.0),
            RaceProgress {
                laps: 1,
                ..RaceProgress::on_grid()
            },
            Transform::from_translation(to_world(leader_pos, 0.0)),
        ));

        world.run_system_once(follow_car).unwrap();
        let expected = to_world(leader_pos, 0.0) + CAMERA_OFFSET;
        assert!(
            world
                .get::<Transform>(camera)
                .unwrap()
                .translation
                .distance(expected)
                < 1e-4
        );
    }

    #[test]
    fn outer_track_edges_stay_inside_the_tilted_frustum_at_16_9_and_4_3() {
        let track_size = TrackId::Oval.track().size();
        let fov = CAMERA_FOV_DEGREES.to_radians();
        for aspect in [16.0 / 9.0, 4.0 / 3.0] {
            let (half_width, south, north) = ground_view_reach(fov, aspect);
            let tan_v = (fov * 0.5).tan();
            for edge in [
                Vec2::new(track_size.x * 0.5, 0.0),
                Vec2::new(-track_size.x * 0.5, 0.0),
                Vec2::new(0.0, track_size.y * 0.5),
                Vec2::new(0.0, -track_size.y * 0.5),
            ] {
                let focus = clamp_camera_to_ground(edge, track_size, half_width, south, north);
                let ground = to_world(focus, 0.0);
                let cam =
                    Transform::from_translation(ground + CAMERA_OFFSET).looking_at(ground, Vec3::Y);
                let local = cam
                    .to_matrix()
                    .inverse()
                    .transform_point3(to_world(edge, 0.0));
                assert!(local.z < 0.0, "behind camera: aspect={aspect} edge={edge}");
                let ndc_x = (local.x / -local.z) / (tan_v * aspect);
                let ndc_y = (local.y / -local.z) / tan_v;
                assert!(
                    ndc_x.abs() <= 1.001 && ndc_y.abs() <= 1.001,
                    "aspect={aspect} edge={edge} out of view: ndc=({ndc_x:.3}, {ndc_y:.3})"
                );
            }
        }
    }
}
