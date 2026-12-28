//! The camera: close behind your skier, looking down the slope, and wider the faster they go. Once
//! they're over the finish line it turns round to watch the others come down. If the avalanche got
//! them, or you only watch, it follows whoever is in front.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::scenery::{haze, light_from_all_around};
use super::{Drawn, FollowSkiers, approach};
use crate::camera::gameplay_camera_3d;
use crate::display::{DEFAULT_FOV_DEGREES, DisplaySettings};
use crate::minigames::impact::{ShakyCamera, unfrozen};
use crate::minigames::lighting::{Glow, OpenSky, SpeedBlur, color_grading};
use crate::minigames::skiing::config::{BOOST_SPEED, CRUISE_SPEED, GRADE};
use crate::minigames::skiing::run::{RunStatus, running_order};
use crate::minigames::skiing::skier::SkierState;
use crate::minigames::skiing::slope::Course;
use crate::minigames::skiing::{PHASE, SkiInput};

/// How far behind the skier it is, standing still and at top speed.
const BEHIND: (f32, f32) = (5.6, 7.4);
/// How far above the line of the slope.
const ABOVE: f32 = 2.15;
/// How far ahead of the skier it looks, and how far above the slope there.
const LOOK_AHEAD: f32 = 12.0;
const LOOK_ABOVE: f32 = 1.1;
/// The least it keeps above the snow under it, and above a ramp.
const CLEARANCE: f32 = 1.2;
const RAMP_CLEARANCE: f32 = 0.5;
/// How quickly it follows a skier across the slope, and turns with them.
const ACROSS_RATE: f32 = 9.0;
const TURN_RATE: f32 = 3.5;
/// What share of a skier's turn it makes.
const TURN_SHARE: f32 = 0.5;
/// How quickly it follows a skier into the air, and how much.
const RISE_RATE: f32 = 7.0;
const RISE_SHARE: f32 = 0.7;
/// How much wider it sees at top speed (degrees).
const WIDER: f32 = 16.0;
const WIDEN_RATE: f32 = 3.0;
/// How much closer it zooms in at the finish, as a share of [`WIDER`].
const FINISH_ZOOM: f32 = 0.9;
/// How far it leans into a turn.
const LEAN: f32 = 0.05;
/// How far a hard hit can shake it, in metres.
const SHAKE_REACH: f32 = 0.45;

/// What's brighter than this glows: a little more than snow facing the sun.
const GLOW: Glow = Glow {
    above: 6.5,
    strength: 0.5,
};

/// How long it stays on a skier who just finished, or was just buried, in seconds.
const LINGER: f32 = 0.7;
/// How long it takes to turn round at the finish, in seconds.
const TURN_ROUND: f32 = 1.5;
/// Where it is then: to the right of the middle of the run, up, and down the slope from the line.
const FINISH_PLACE: Vec3 = Vec3::new(3.5, 3.0, 56.0);

/// The camera, and what it's following.
#[derive(Component, Debug, Default)]
struct SkiCamera {
    watching: Option<Entity>,
    /// The skier's place, followed smoothly.
    x: f32,
    lift: f32,
    heading: f32,
    /// How much wider it sees, from 0 to 1.
    wide: f32,
    /// How long the skier has been finished or buried.
    done_for: f32,
}

/// Skiing's camera.
pub(super) struct SkiCameraPlugin;

impl Plugin for SkiCameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(
            PostUpdate,
            follow_skier.in_set(FollowSkiers).run_if(unfrozen),
        );
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        SkiCamera::default(),
        gameplay_camera_3d(PHASE),
        ShakyCamera::reaching(SHAKE_REACH),
        look(),
        Transform::from_xyz(0.0, 5.0, 8.0).looking_at(Vec3::new(0.0, -3.0, -10.0), Vec3::Y),
    ));
}

/// How skiing looks through its camera, from the first frame. Each of these can take other shaders,
/// and making some for the few frames until the mountain is built would hold up the ones it needs.
pub(super) fn look() -> impl Bundle {
    (
        GLOW,
        OpenSky,
        SpeedBlur {
            shutter_angle: 0.35,
            samples: 2,
        },
        color_grading(-0.045, 1.06, 1.05),
        light_from_all_around(),
        haze(),
        Projection::Perspective(PerspectiveProjection {
            fov: f32::from(DEFAULT_FOV_DEGREES).to_radians(),
            ..default()
        }),
    )
}

/// Which skier to watch: this player's own, until they've been buried for a moment, and otherwise
/// whoever's in front of those still skiing. With nobody left skiing, whoever's first.
fn pick_skier(
    own: Option<(Entity, RunStatus)>,
    own_done_for: f32,
    skiers: impl Iterator<Item = (Entity, RunStatus, f32)>,
) -> Option<Entity> {
    if let Some((own, status)) = own
        && (status != RunStatus::Buried || own_done_for < LINGER)
    {
        return Some(own);
    }
    skiers
        .min_by(|a, b| {
            let resting = |status| status != RunStatus::Skiing;
            resting(a.1)
                .cmp(&resting(b.1))
                .then(running_order((a.1, a.2), (b.1, b.2)))
        })
        .map(|(entity, ..)| entity)
}

/// Where the camera is behind a skier: at `x` and `lift` above the surface `down` the slope,
/// turned towards `heading`, and drawn back by `wide` from 0 to 1.
fn chase(course: &Course, x: f32, down: f32, lift: f32, heading: f32, wide: f32) -> Transform {
    let (across, along) = (heading * TURN_SHARE).sin_cos();
    let height = course.snow(x, down) + lift;
    let behind = BEHIND.0.lerp(BEHIND.1, wide);
    let (eye_x, eye_down) = (x - across * behind, down - along * behind);
    let eye = Vec3::new(
        eye_x,
        (height + GRADE * behind + ABOVE)
            .max(course.snow(eye_x, eye_down) + CLEARANCE)
            .max(course.surface(eye_x, eye_down) + RAMP_CLEARANCE),
        -eye_down,
    );
    let look = Vec3::new(
        x + across * LOOK_AHEAD,
        height - GRADE * LOOK_AHEAD + LOOK_ABOVE,
        -(down + along * LOOK_AHEAD),
    );
    let mut view = Transform::from_translation(eye).looking_at(look, Vec3::Y);
    view.rotate_local_z(-heading * LEAN);
    view
}

/// Where the camera is past the finish, looking back up at a skier at `position` and the line.
fn finish_view(course: &Course, position: Vec3) -> Transform {
    let line = course.length();
    let down = line + FINISH_PLACE.z;
    let x = course.middle(down) + FINISH_PLACE.x;
    let eye = Vec3::new(x, course.snow(x, down) + FINISH_PLACE.y, -down);
    let arch = course.on_surface(course.middle(line), line) + Vec3::Y * 3.0;
    Transform::from_translation(eye).looking_at((position + Vec3::Y).lerp(arch, 0.45), Vec3::Y)
}

type WatchedSkier = (
    Entity,
    &'static Drawn,
    &'static RunStatus,
    Has<InputMarker<SkiInput>>,
);

fn follow_skier(
    time: Res<Time>,
    display: Option<Res<DisplaySettings>>,
    course: Option<Single<&Course>>,
    skiers: Query<WatchedSkier>,
    camera: Single<(&mut Transform, &mut Projection, &mut SkiCamera)>,
) {
    let Some(course) = course else {
        return;
    };
    let (mut transform, mut projection, mut camera) = camera.into_inner();
    let dt = time.delta_secs();
    let own = skiers
        .iter()
        .find(|(.., own)| *own)
        .map(|(entity, _, status, _)| (entity, *status));
    let on_own = own.is_some_and(|(own, _)| camera.watching == Some(own));
    let own_done_for = if on_own || camera.watching.is_none() {
        camera.done_for
    } else {
        f32::INFINITY
    };
    let all = skiers
        .iter()
        .map(|(entity, drawn, status, _)| (entity, *status, drawn.0.down()));
    let Some((entity, drawn, status, _)) =
        pick_skier(own, own_done_for, all).and_then(|skier| skiers.get(skier).ok())
    else {
        return;
    };
    let state: SkierState = drawn.0;
    let lift = (state.position.y - course.snow(state.position.x, state.down())).max(0.0);
    if camera.watching != Some(entity) {
        let done = *status != RunStatus::Skiing;
        *camera = SkiCamera {
            watching: Some(entity),
            x: state.position.x,
            lift: 0.0,
            heading: state.heading,
            wide: camera.wide,
            done_for: if done { LINGER + TURN_ROUND } else { 0.0 },
        };
    }
    if *status != RunStatus::Skiing {
        camera.done_for += dt;
    }
    camera.x = camera.x.lerp(state.position.x, approach(ACROSS_RATE, dt));
    camera.lift = camera.lift.lerp(lift * RISE_SHARE, approach(RISE_RATE, dt));
    camera.heading = camera.heading.lerp(state.heading, approach(TURN_RATE, dt));
    let fast =
        ((state.speed - CRUISE_SPEED * 0.6) / (BOOST_SPEED - CRUISE_SPEED * 0.6)).clamp(0.0, 1.0);
    camera.wide = camera.wide.lerp(fast, approach(WIDEN_RATE, dt));

    let behind = chase(
        &course,
        camera.x,
        state.down(),
        camera.lift,
        camera.heading,
        camera.wide,
    );
    let mut wide = camera.wide;
    *transform = if matches!(status, RunStatus::Finished { .. }) {
        let turned = ((camera.done_for - LINGER) / TURN_ROUND).clamp(0.0, 1.0);
        let turned = turned * turned * (3.0 - 2.0 * turned);
        wide = wide.lerp(-FINISH_ZOOM, turned);
        let round = finish_view(&course, state.position);
        Transform {
            translation: behind.translation.lerp(round.translation, turned)
                + Vec3::Y * 4.0 * (turned * std::f32::consts::PI).sin(),
            rotation: behind.rotation.slerp(round.rotation, turned),
            ..behind
        }
    } else {
        behind
    };
    if let Projection::Perspective(perspective) = &mut *projection {
        let narrow = display.map_or(DEFAULT_FOV_DEGREES, |display| display.fov_degrees);
        perspective.fov = (f32::from(narrow) + WIDER * wide).to_radians();
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{LINGER, chase, finish_view, pick_skier};
    use crate::minigames::skiing::config::{Obstacles, PISTE_HALF_WIDTH, RunLength};
    use crate::minigames::skiing::run::RunStatus;
    use crate::minigames::skiing::slope::{Course, Slope};

    fn course() -> Course {
        Course::new(Slope {
            seed: 1,
            length: RunLength::Medium,
            obstacles: Obstacles::Some,
            avalanche: true,
        })
    }

    fn entities<const N: usize>() -> [Entity; N] {
        let mut world = World::new();
        std::array::from_fn(|_| world.spawn_empty().id())
    }

    #[test]
    fn it_stays_on_your_skier_until_a_moment_after_they_are_buried() {
        let [own, ahead, buried] = entities();
        let all = |status| {
            [
                (own, status, 300.0),
                (ahead, RunStatus::Skiing, 200.0),
                (buried, RunStatus::Buried, 400.0),
            ]
            .into_iter()
        };
        let pick = |status, done_for| pick_skier(Some((own, status)), done_for, all(status));
        assert_eq!(pick(RunStatus::Skiing, 0.0), Some(own));
        let finished = RunStatus::Finished {
            place: 1,
            millis: 0,
        };
        assert_eq!(pick(finished, 100.0), Some(own));
        assert_eq!(pick(RunStatus::Buried, LINGER / 2.0), Some(own));
        assert_eq!(pick(RunStatus::Buried, LINGER + 0.1), Some(ahead));
    }

    #[test]
    fn spectators_watch_whoever_is_in_front_then_the_winner() {
        let [first, second] = entities();
        let finished = RunStatus::Finished {
            place: 1,
            millis: 0,
        };
        let pick = |a, b| {
            pick_skier(
                None,
                0.0,
                [(first, a, 910.0), (second, b, 500.0)].into_iter(),
            )
        };
        assert_eq!(pick(RunStatus::Skiing, RunStatus::Skiing), Some(first));
        assert_eq!(pick(finished, RunStatus::Skiing), Some(second));
        assert_eq!(pick(finished, RunStatus::Buried), Some(first));
        assert_eq!(pick_skier(None, 0.0, std::iter::empty()), None);
    }

    #[test]
    fn it_is_above_the_snow_and_sees_the_skier_anywhere_on_the_run() {
        let course = course();
        for step in 0..180 {
            let down = step as f32 * 5.0;
            for side in [-1.4, -0.9, 0.0, 0.9, 1.4] {
                let x = course.middle(down) + side * PISTE_HALF_WIDTH;
                let view = chase(&course, x, down, 0.0, side * 0.8, 0.5);
                let eye = view.translation;
                assert!(eye.y > course.surface(eye.x, -eye.z) + 0.3, "{eye}");
                let toward = (course.on_surface(x, down) + Vec3::Y - eye).normalize();
                assert!(view.forward().dot(toward) > 0.85, "at {down}, {side}");
            }
        }
    }

    #[test]
    fn past_the_finish_it_looks_back_at_the_line() {
        let course = course();
        let line = course.on_surface(course.middle(900.0), 900.0);
        let view = finish_view(&course, course.on_surface(course.middle(925.0), 925.0));
        assert!(view.translation.z < line.z && view.forward().z > 0.8);
    }
}
