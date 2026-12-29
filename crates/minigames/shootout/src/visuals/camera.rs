//! Shootout's panning camera: follows this player's gunner smoothly with subtle aim look-ahead so
//! downrange cover and incoming shots come into view cleanly, clamped inside the arena's outer
//! walls so the void outside never shows. Spectators follow a surviving gunner the same way. Those
//! who are out and have a mortar see as much of the arena as fits, to find someone to fire at.

use std::cmp::Reverse;

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::SyncGunnerTransform;
use crate::config::{ARENA_HEIGHT, ARENA_WIDTH};
use crate::gunner::{Gunner, GunnerState, Health};
use crate::mortar::MortarAim;
use crate::team::Team;
use crate::{PHASE, ShootoutInput};
use smocka_shared::camera::gameplay_camera_2d;
use smocka_shared::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera, unfrozen};

/// How far downrange along the gunner's aim direction the camera shifts, in world units.
const AIM_LOOK_AHEAD: f32 = 36.0;
/// Exponential follow rate (per second): crisp enough for aiming while gliding smoothly.
const FOLLOW_RATE: f32 = 8.0;
/// How fast the camera zooms out to show the arena, as an exponential rate (per second).
const ZOOM_RATE: f32 = 4.0;

/// Shootout's gameplay camera and its first-frame snapping state.
#[derive(Component, Default)]
pub struct ShootoutCamera {
    initialized: bool,
    snapped_to_own: bool,
    own_team: Option<Team>,
}

/// Spawns and pans the shootout gameplay camera.
pub(super) struct ShootoutCameraPlugin;

impl Plugin for ShootoutCameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(
            PostUpdate,
            follow_gunner
                .after(SyncGunnerTransform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn spawn_camera(mut commands: Commands) {
    debug!("Spawning the shootout camera");
    commands.spawn((
        ShootoutCamera::default(),
        gameplay_camera_2d(PHASE, VIEW_WIDTH, VIEW_HEIGHT),
        ShakyCamera::in_2d(),
    ));
}

/// Where the camera wants to aim for a gunner at `position` aiming along `aim`.
pub fn camera_target(position: Vec2, aim: f32) -> Vec2 {
    position + Vec2::from_angle(aim) * AIM_LOOK_AHEAD
}

/// `target` clamped so a viewport of `view_size` stays inside an arena of `arena_size` (centred
/// on `(0, 0)`). If the viewport is larger than the arena on an axis, it centres on `0.0`.
pub fn clamp_camera(target: Vec2, arena_size: Vec2, view_size: Vec2) -> Vec2 {
    let limit = ((arena_size - view_size) / 2.0).max(Vec2::ZERO);
    target.clamp(-limit, limit)
}

/// Move `current` smoothly toward `target` over `dt` seconds with frame-rate-independent damping.
pub fn step_camera(current: Vec2, target: Vec2, dt: f32) -> Vec2 {
    current.lerp(target, damped(FOLLOW_RATE, dt))
}

/// How much of the way to go in `dt` seconds, approaching at `rate` per second.
fn damped(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt.max(0.0)).exp()
}

/// How far to zoom out a camera that shows `view_size` when it isn't, for it to show as much of an
/// arena of `arena_size` as it can without anything outside.
pub fn overview_scale(arena_size: Vec2, view_size: Vec2) -> f32 {
    (arena_size / view_size).min_element().max(1.0)
}

type FocusGunner = (
    &'static Gunner,
    &'static GunnerState,
    &'static Health,
    &'static Transform,
    Has<InputMarker<ShootoutInput>>,
);

/// Pan the shootout camera to follow this player's gunner (or a surviving teammate / gunner for
/// spectators), smoothly with aim look-ahead and clamped inside the arena. With a mortar, zoom out
/// and follow its mark as far as the arena doesn't fit.
fn follow_gunner(
    time: Res<Time>,
    gunners: Query<FocusGunner>,
    own_mortar: Query<&MortarAim, With<InputMarker<ShootoutInput>>>,
    camera: Single<(&mut Transform, &mut Projection, &mut ShootoutCamera), Without<Gunner>>,
) {
    let (mut cam_transform, mut projection, mut follow) = camera.into_inner();
    let own_mortar = own_mortar.iter().next();
    let focus = gunners
        .iter()
        .find(|(_, _, _, _, own)| *own)
        .map(|(gunner, state, _, transform, _)| {
            follow.own_team = gunner.team;
            let position = transform.translation.truncate();
            (camera_target(position, state.aim), true)
        })
        .or_else(|| own_mortar.map(|aim| (aim.mark, false)))
        .or_else(|| {
            let own_team = follow.own_team;
            gunners
                .iter()
                .min_by_key(|(gunner, _, health, _, _)| {
                    (
                        Reverse(own_team.is_some() && gunner.team == own_team),
                        Reverse(health.remaining),
                        gunner.owner,
                    )
                })
                .map(|(_, state, _, transform, _)| {
                    let position = transform.translation.truncate();
                    (camera_target(position, state.aim), false)
                })
        });
    let Some((target, is_own)) = focus else {
        return;
    };

    let arena_size = Vec2::new(ARENA_WIDTH, ARENA_HEIGHT);
    let mut view_size = Vec2::new(VIEW_WIDTH, VIEW_HEIGHT);
    if let Projection::Orthographic(ortho) = &mut *projection {
        let area = ortho.area.size();
        if area.x > 0.0 && area.y > 0.0 {
            view_size = area;
        }
        if own_mortar.is_some() {
            let overview = overview_scale(arena_size, view_size / ortho.scale);
            ortho.scale = ortho
                .scale
                .lerp(overview, damped(ZOOM_RATE, time.delta_secs()));
        }
    }
    let desired = clamp_camera(target, arena_size, view_size);

    let next = if !follow.initialized || (is_own && !follow.snapped_to_own) {
        follow.initialized = true;
        follow.snapped_to_own = is_own;
        desired
    } else {
        let current = cam_transform.translation.truncate();
        clamp_camera(
            step_camera(current, desired, time.delta_secs()),
            arena_size,
            view_size,
        )
    };
    cam_transform.translation.x = next.x;
    cam_transform.translation.y = next.y;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{
        AIM_LOOK_AHEAD, ShootoutCamera, camera_target, clamp_camera, follow_gunner, overview_scale,
        step_camera,
    };
    use crate::ShootoutInput;
    use crate::config::{ARENA_HEIGHT, ARENA_WIDTH};
    use crate::gunner::{Gunner, GunnerState, Health};
    use crate::mortar::MortarAim;
    use crate::team::Team;
    use lightyear::prelude::Tick;
    use smocka_shared::config::display::{VIEW_HEIGHT, VIEW_WIDTH};

    #[test]
    fn aim_look_ahead_shifts_downrange_and_clamp_stays_inside_arena() {
        let target = camera_target(Vec2::new(10.0, 20.0), 0.0);
        assert!((target - Vec2::new(10.0 + AIM_LOOK_AHEAD, 20.0)).length() < 1e-4);

        let arena = Vec2::new(ARENA_WIDTH, ARENA_HEIGHT);
        let view = Vec2::new(VIEW_WIDTH, VIEW_HEIGHT);
        let max = (arena - view) / 2.0;
        assert_eq!(
            clamp_camera(Vec2::new(500.0, -500.0), arena, view),
            Vec2::new(max.x, -max.y)
        );
        assert_eq!(
            clamp_camera(
                Vec2::new(50.0, 200.0),
                arena,
                Vec2::new(VIEW_WIDTH, ARENA_HEIGHT + 100.0)
            ),
            Vec2::new(50.0, 0.0)
        );
    }

    #[test]
    fn step_camera_glides_toward_target_without_overshooting() {
        let after_frame = step_camera(Vec2::ZERO, Vec2::new(100.0, 0.0), 1.0 / 60.0);
        assert!(after_frame.x > 0.0 && after_frame.x < 100.0);
        let after_second = step_camera(Vec2::ZERO, Vec2::new(100.0, 0.0), 1.0);
        assert!(after_second.x > 99.0 && after_second.x <= 100.0);
    }

    fn camera_world(dt: f32) -> (World, Entity) {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs_f32(dt));
        world.insert_resource(time);
        let camera = world
            .spawn((
                ShootoutCamera::default(),
                Transform::default(),
                Projection::Orthographic(OrthographicProjection {
                    area: Rect::from_center_size(Vec2::ZERO, Vec2::new(VIEW_WIDTH, VIEW_HEIGHT)),
                    ..OrthographicProjection::default_2d()
                }),
            ))
            .id();
        (world, camera)
    }

    #[test]
    fn camera_snaps_to_own_gunner_then_pans_and_falls_back_to_survivor_on_knockout() {
        let (mut world, camera) = camera_world(1.0 / 60.0);
        let own = world
            .spawn((
                Gunner {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                    team: None,
                },
                GunnerState {
                    position: Vec2::new(-50.0, 20.0),
                    aim: 0.0,
                },
                Health::full(3),
                InputMarker::<ShootoutInput>::default(),
                Transform::from_xyz(-50.0, 20.0, 1.0),
            ))
            .id();
        world.spawn((
            Gunner {
                owner: PeerId::Netcode(2),
                name: "Bo".into(),
                color: 1,
                team: None,
            },
            GunnerState {
                position: Vec2::new(100.0, -30.0),
                aim: std::f32::consts::PI,
            },
            Health::full(3),
            Transform::from_xyz(100.0, -30.0, 1.0),
        ));

        // First frame snaps straight to own gunner + look-ahead.
        world.run_system_once(follow_gunner).unwrap();
        let first = world
            .get::<Transform>(camera)
            .unwrap()
            .translation
            .truncate();
        assert!((first - Vec2::new(-50.0 + AIM_LOOK_AHEAD, 20.0)).length() < 1e-3);

        // Moving own gunner pans smoothly rather than jumping.
        world.get_mut::<Transform>(own).unwrap().translation = Vec3::new(30.0, 20.0, 1.0);
        world.run_system_once(follow_gunner).unwrap();
        let second = world
            .get::<Transform>(camera)
            .unwrap()
            .translation
            .truncate();
        assert!(second.x > first.x && second.x < 30.0 + AIM_LOOK_AHEAD);

        // After own gunner is knocked out, camera pans smoothly toward the surviving gunner.
        world.despawn(own);
        world.run_system_once(follow_gunner).unwrap();
        let spectating = world
            .get::<Transform>(camera)
            .unwrap()
            .translation
            .truncate();
        assert!(spectating.y < second.y, "{spectating} vs {second}");
    }

    #[test]
    fn a_mortar_sees_as_much_of_the_arena_as_fits_without_showing_the_void() {
        let arena = Vec2::new(ARENA_WIDTH, ARENA_HEIGHT);
        assert_eq!(overview_scale(arena, arena / 1.5), 1.5);
        // On a taller or a wider screen, as much as fits one way.
        for view in [Vec2::new(640.0, 400.0), Vec2::new(840.0, 360.0)] {
            let shown = view * overview_scale(arena, view);
            assert!(shown.cmple(arena + 1e-3).all(), "{shown}");
            assert!(shown.x > arena.x - 1e-3 || shown.y > arena.y - 1e-3);
        }

        let (mut world, camera) = camera_world(0.1);
        world.spawn((
            MortarAim {
                mark: Vec2::new(200.0, 100.0),
                loaded_at: Tick(0),
            },
            InputMarker::<ShootoutInput>::default(),
        ));
        let mut scale = 1.0;
        for _ in 0..40 {
            world.run_system_once(follow_gunner).unwrap();
            // As Bevy does before the next frame.
            let mut projection = world.get_mut::<Projection>(camera).unwrap();
            let Projection::Orthographic(ortho) = &mut *projection else {
                unreachable!()
            };
            assert!(ortho.scale >= scale, "it only zooms out");
            scale = ortho.scale;
            let size = Vec2::new(VIEW_WIDTH, VIEW_HEIGHT) * scale;
            ortho.area = Rect::from_center_size(Vec2::ZERO, size);
        }
        assert!((scale - 1.5).abs() < 1e-3, "{scale}");
        let at = world.get::<Transform>(camera).unwrap().translation;
        assert!(at.truncate().length() < 0.5, "in the middle: {at}");
    }

    #[test]
    fn camera_prefers_surviving_teammate_after_knockout_in_team_mode() {
        let (mut world, camera) = camera_world(0.5);
        let own = world
            .spawn((
                Gunner {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: Team::Blue.color_index(),
                    team: Some(Team::Blue),
                },
                GunnerState {
                    position: Vec2::new(0.0, 0.0),
                    aim: 0.0,
                },
                Health::full(3),
                InputMarker::<ShootoutInput>::default(),
                Transform::from_xyz(0.0, 0.0, 1.0),
            ))
            .id();
        // Teammate is on the left with 1 HP; opponent is on the right with full 3 HP.
        world.spawn((
            Gunner {
                owner: PeerId::Netcode(2),
                name: "Cy".into(),
                color: Team::Blue.color_index(),
                team: Some(Team::Blue),
            },
            GunnerState {
                position: Vec2::new(-160.0, 0.0),
                aim: 0.0,
            },
            Health {
                remaining: 1,
                max: 3,
            },
            Transform::from_xyz(-160.0, 0.0, 1.0),
        ));
        world.spawn((
            Gunner {
                owner: PeerId::Netcode(3),
                name: "Bo".into(),
                color: Team::Red.color_index(),
                team: Some(Team::Red),
            },
            GunnerState {
                position: Vec2::new(160.0, 0.0),
                aim: std::f32::consts::PI,
            },
            Health::full(3),
            Transform::from_xyz(160.0, 0.0, 1.0),
        ));

        // Frame 1: remembers own team (Blue).
        world.run_system_once(follow_gunner).unwrap();
        let before = world.get::<Transform>(camera).unwrap().translation.x;

        // Own gunner knocked out: camera pans left toward teammate Cy rather than right toward Bo.
        world.despawn(own);
        world.run_system_once(follow_gunner).unwrap();
        let after = world.get::<Transform>(camera).unwrap().translation.x;
        assert!(
            after < before,
            "expected camera to pan left toward teammate: {after} vs {before}"
        );
    }
}
