//! Racing's 3D chase camera: rides behind your car (or the race leader for spectators), smoothly
//! turning with its heading, pulling back and widening FOV with speed, and leaning gently into
//! corners so left/right steering always matches the screen.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::RacingInput;
use super::car::{Car, CarState};
use super::config::{BOOST_MAX_SPEED, MAX_SPEED};
use super::progress::{RaceProgress, running_order};
use super::track::TrackId;
use super::visuals::{from_world, sync_car_transform, to_world};
use crate::camera::gameplay_camera_3d;
use crate::display::{DEFAULT_FOV_DEGREES, DisplaySettings};
use crate::minigames::impact::{ShakeCameras, ShakyCamera};
use crate::minigames::lighting::{
    Glow, OpenSky, SpeedBlur, color_grading, fill_light, shadows, sunlight,
};
use crate::minigames::surroundings::Surroundings;

/// How far behind the car the camera rides, standing still and at boosted top speed (metres).
const BEHIND: (f32, f32) = (3.1, 3.8);
/// Height of the camera above the track plane (metres). Kept clear of the start gantry beam.
const ABOVE: f32 = 1.85;
/// How far ahead of the car the camera looks, and how high above the track plane (metres).
const LOOK_AHEAD: f32 = 3.2;
const LOOK_ABOVE: f32 = 0.35;

/// Exponential follow rate for the camera's ground focus point (per second).
const POSITION_FOLLOW_RATE: f32 = 22.0;
/// Exponential follow rate for the camera's heading behind the car (per second).
const HEADING_FOLLOW_RATE: f32 = 9.0;
/// How quickly speed-based pullback and FOV widening react (per second).
const WIDEN_RATE: f32 = 3.5;
/// Extra vertical FOV added at boosted top speed (degrees), on top of
/// [`DisplaySettings::fov_degrees`].
const WIDER_FOV_DEGREES: f32 = 14.0;
/// Bank angle per radian of yaw lag into a corner, capped at [`MAX_LEAN_RAD`].
const LEAN_PER_YAW_LAG: f32 = 0.12;
const MAX_LEAN_RAD: f32 = 0.045;
const LEAN_RATE: f32 = 8.0;
/// How far a hard bump can shake the camera, in metres.
const SHAKE_REACH: f32 = 0.22;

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
/// metres. Far enough that upcoming bends stay crisp while the distant meadow blends smoothly into
/// the horizon.
const HAZE_COLOR: Color = Color::srgb(0.66, 0.82, 0.95);
const HAZE: (f32, f32) = (30.0, 120.0);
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
const SHADOW_DISTANCE: f32 = 75.0;
const SHARP_SHADOW_DISTANCE: f32 = 18.0;

/// Racing's 3D chase camera and its smoothed tracking state.
#[derive(Component, Default)]
pub struct RacingCamera {
    initialized: bool,
    snapped_to_own: bool,
    /// Current smoothed 2D focus point on the track plane.
    focus: Vec2,
    /// Current smoothed chase heading in 2D simulation radians (`0` = `+x`, anticlockwise).
    heading: f32,
    /// How much wider and further back the camera sits for speed, from `0.0` to `1.0`.
    wide: f32,
    /// Current smoothed roll angle (radians) leaning into corners.
    lean: f32,
}

/// Spawns and updates the 3D racing chase camera and outdoor sunlight. Added by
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
    debug!("Spawning the 3D racing chase camera and sunlight");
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
            fov: f32::from(DEFAULT_FOV_DEGREES).to_radians(),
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
        chase_transform(Vec2::ZERO, 0.0, 0.0, 0.0),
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

fn approach(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt.max(0.0)).exp()
}

fn wrap_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Move `current` smoothly toward `target` over `dt` seconds with frame-rate-independent damping.
pub fn step_camera(current: Vec2, target: Vec2, dt: f32) -> Vec2 {
    current.lerp(target, approach(POSITION_FOLLOW_RATE, dt))
}

/// Turn `current` smoothly toward `target` the short way round over `dt` seconds.
pub fn step_heading(current: f32, target: f32, dt: f32) -> f32 {
    wrap_angle(current + wrap_angle(target - current) * approach(HEADING_FOLLOW_RATE, dt))
}

/// How much speed widening (`0.0..=1.0`) a car moving at `speed` earns.
pub fn speed_widen(speed: f32) -> f32 {
    let start = MAX_SPEED * 0.2;
    ((speed - start) / (BOOST_MAX_SPEED - start)).clamp(0.0, 1.0)
}

/// Recover the 2D anticlockwise heading from a car's 3D Y-axis rotation.
fn heading_from_rotation(rotation: Quat) -> f32 {
    let forward = rotation * Vec3::X;
    (-forward.z).atan2(forward.x)
}

/// Build the 3D chase camera transform behind `focus` (in 2D simulation units), facing `heading`,
/// pulled back by `wide` (`0.0..=1.0`) and banked by `lean` radians.
pub fn chase_transform(focus: Vec2, heading: f32, wide: f32, lean: f32) -> Transform {
    let ground = to_world(focus, 0.0);
    let forward = Vec3::new(heading.cos(), 0.0, -heading.sin());
    let behind = BEHIND.0.lerp(BEHIND.1, wide);
    let eye = ground - forward * behind + Vec3::Y * ABOVE;
    let target = ground + forward * LOOK_AHEAD + Vec3::Y * LOOK_ABOVE;
    let mut view = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    view.rotate_local_z(lean);
    view
}

/// Each car's state, progress, smoothed transform, and whether it is this player's own.
type FocusCar = (
    &'static CarState,
    &'static RaceProgress,
    &'static Transform,
    Has<InputMarker<RacingInput>>,
);

/// Follow this player's car (or the race leader for spectators) from a smooth 3D chase view.
fn follow_car(
    time: Res<Time>,
    display: Option<Res<DisplaySettings>>,
    track: Option<Single<&TrackId>>,
    cars: Query<FocusCar, With<Car>>,
    camera: Single<(&mut Transform, &mut RacingCamera, Option<&mut Projection>), Without<Car>>,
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
    let dt = time.delta_secs();
    let car_pos = from_world(car_transform.translation);
    let car_heading = heading_from_rotation(car_transform.rotation);
    let target_wide = speed_widen(state.speed);

    if !follow.initialized || (is_own && !follow.snapped_to_own) {
        follow.initialized = true;
        follow.snapped_to_own = is_own;
        follow.focus = car_pos;
        follow.heading = car_heading;
        follow.wide = target_wide;
        follow.lean = 0.0;
    } else {
        follow.focus = step_camera(follow.focus, car_pos, dt);
        follow.heading = step_heading(follow.heading, car_heading, dt);
        follow.wide = follow.wide.lerp(target_wide, approach(WIDEN_RATE, dt));
        let yaw_lag = wrap_angle(car_heading - follow.heading);
        let target_lean = (yaw_lag * LEAN_PER_YAW_LAG).clamp(-MAX_LEAN_RAD, MAX_LEAN_RAD);
        follow.lean = follow.lean.lerp(target_lean, approach(LEAN_RATE, dt));
    }

    *cam_transform = chase_transform(follow.focus, follow.heading, follow.wide, follow.lean);

    if let Some(mut projection) = projection
        && let Projection::Perspective(perspective) = &mut *projection
    {
        let base_fov = display.map_or(DEFAULT_FOV_DEGREES, |display| display.fov_degrees);
        perspective.fov = (f32::from(base_fov) + WIDER_FOV_DEGREES * follow.wide).to_radians();
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{
        ABOVE, BEHIND, RacingCamera, WIDER_FOV_DEGREES, chase_transform, follow_car,
        heading_from_rotation, speed_widen, step_camera, step_heading,
    };
    use crate::display::DEFAULT_FOV_DEGREES;
    use crate::minigames::racing::RacingInput;
    use crate::minigames::racing::car::{Car, CarState};
    use crate::minigames::racing::config::{BOOST_MAX_SPEED, MAX_SPEED};
    use crate::minigames::racing::progress::RaceProgress;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::racing::visuals::{car_rotation, to_world};

    #[test]
    fn heading_round_trips_through_car_rotation() {
        for heading in [0.0, 0.4, FRAC_PI_2, PI - 0.1, -PI + 0.1, -FRAC_PI_2, -1.1] {
            let recovered = heading_from_rotation(car_rotation(heading));
            assert!(
                (recovered - heading).abs() < 1e-4,
                "heading {heading}, got {recovered}"
            );
        }
    }

    #[test]
    fn chase_transform_sits_behind_the_car_and_looks_forward_over_it() {
        for heading in [0.0, FRAC_PI_2, PI, -FRAC_PI_2, 0.7] {
            let pos = Vec2::new(40.0, -30.0);
            let ground = to_world(pos, 0.0);
            let forward = Vec3::new(heading.cos(), 0.0, -heading.sin());
            let view = chase_transform(pos, heading, 0.0, 0.0);

            assert!((view.translation.y - ABOVE).abs() < 1e-4);
            let offset = view.translation - ground;
            assert!(
                (offset.dot(-forward) - BEHIND.0).abs() < 1e-4,
                "heading {heading}: offset {offset}"
            );
            assert!(
                view.forward().dot(forward) > 0.9,
                "heading {heading}: forward {}",
                *view.forward()
            );
        }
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

    #[test]
    fn step_heading_turns_the_short_way_across_pi() {
        let start = PI - 0.1;
        let target = -PI + 0.1;
        let next = step_heading(start, target, 1.0 / 60.0);
        assert!(next.abs() > PI - 0.15, "turned the long way: {next}");
    }

    #[test]
    fn speed_widen_scales_from_zero_at_rest_to_one_at_boost() {
        assert_eq!(speed_widen(0.0), 0.0);
        assert_eq!(speed_widen(-50.0), 0.0);
        let cruise = speed_widen(MAX_SPEED);
        assert!(cruise > 0.5 && cruise < 0.9, "{cruise}");
        assert_eq!(speed_widen(BOOST_MAX_SPEED), 1.0);
    }

    fn camera_world(dt: f32) -> (World, Entity) {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs_f32(dt));
        world.insert_resource(time);
        world.spawn(TrackId::FigureEight);
        let camera = world
            .spawn((
                RacingCamera::default(),
                Transform::default(),
                Projection::Perspective(PerspectiveProjection {
                    fov: f32::from(DEFAULT_FOV_DEGREES).to_radians(),
                    ..default()
                }),
            ))
            .id();
        (world, camera)
    }

    #[test]
    fn camera_snaps_behind_own_car_on_first_frame_then_follows_smoothly() {
        let (mut world, camera) = camera_world(1.0 / 60.0);
        let start = Vec2::new(-120.0, -80.0);
        let heading = 0.0;
        let car = world
            .spawn((
                Car {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                },
                CarState::parked(start, heading),
                RaceProgress::on_grid(),
                InputMarker::<RacingInput>::default(),
                Transform::from_translation(to_world(start, 0.0))
                    .with_rotation(car_rotation(heading)),
            ))
            .id();

        world.run_system_once(follow_car).unwrap();
        let expected_start = chase_transform(start, heading, 0.0, 0.0);
        assert!(
            world
                .get::<Transform>(camera)
                .unwrap()
                .translation
                .distance(expected_start.translation)
                < 1e-4
        );

        // Move and turn the car: next frame glides smoothly rather than teleporting.
        let moved = start + Vec2::new(80.0, 0.0);
        let turned = 0.6;
        *world.get_mut::<Transform>(car).unwrap() =
            Transform::from_translation(to_world(moved, 0.0)).with_rotation(car_rotation(turned));
        world.get_mut::<CarState>(car).unwrap().speed = BOOST_MAX_SPEED;
        world.run_system_once(follow_car).unwrap();

        let follow = world.get::<RacingCamera>(camera).unwrap();
        assert!(follow.focus.x > start.x && follow.focus.x < moved.x);
        assert!(follow.heading > 0.0 && follow.heading < turned);
        assert!(follow.wide > 0.0);
        let Projection::Perspective(perspective) = world.get::<Projection>(camera).unwrap() else {
            panic!("expected perspective projection");
        };
        assert!(
            perspective.fov > f32::from(DEFAULT_FOV_DEGREES).to_radians()
                && perspective.fov
                    <= (f32::from(DEFAULT_FOV_DEGREES) + WIDER_FOV_DEGREES).to_radians()
        );
    }

    #[test]
    fn spectator_camera_chases_the_race_leader() {
        let (mut world, camera) = camera_world(1.0 / 60.0);
        let behind_pos = Vec2::new(-200.0, -80.0);
        let leader_pos = Vec2::new(150.0, 40.0);
        let leader_heading = FRAC_PI_2;
        world.spawn((
            Car {
                owner: PeerId::Netcode(1),
                name: "Ada".into(),
                color: 0,
            },
            CarState::parked(behind_pos, 0.0),
            RaceProgress::on_grid(),
            Transform::from_translation(to_world(behind_pos, 0.0))
                .with_rotation(car_rotation(0.0)),
        ));
        world.spawn((
            Car {
                owner: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
            },
            CarState::parked(leader_pos, leader_heading),
            RaceProgress {
                laps: 1,
                ..RaceProgress::on_grid()
            },
            Transform::from_translation(to_world(leader_pos, 0.0))
                .with_rotation(car_rotation(leader_heading)),
        ));

        world.run_system_once(follow_car).unwrap();
        let expected = chase_transform(leader_pos, leader_heading, 0.0, 0.0);
        assert!(
            world
                .get::<Transform>(camera)
                .unwrap()
                .translation
                .distance(expected.translation)
                < 1e-4
        );
    }
}
