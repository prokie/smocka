//! Skid marks: dark strips behind a car's rear wheels when it corners or brakes hard, or slides
//! after a bump, fading away after a few seconds. Local to each peer and worked out from the car
//! states it sees, so nothing extra is sent over the network.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::PHASE;
use super::car::{Car, CarState};
use super::track::{Surface, TrackId};
use super::visuals::{WORLD_SCALE, car_rotation, to_world};

/// Cornering this hard (speed × turn rate, world units/s²) leaves marks. At full steering that's
/// from about two thirds of top speed.
const CORNERING: f32 = 450.0;
/// Slowing down this fast (world units/s²) leaves marks: hard braking, not coasting.
const BRAKING: f32 = 350.0;
/// Slower cars never leave marks from cornering or braking.
const MIN_SPEED: f32 = 60.0;
/// Sliding this fast after a bump (see [`CarState::slide`], world units/s) leaves marks, whatever
/// the car's own speed.
const SLIDING: f32 = 40.0;
/// A car that moved further than this between two frames was snapped into place (by a rollback,
/// say): don't draw a mark across the jump.
const MAX_STEP: f32 = 12.0;

/// The rear wheels, relative to the car's centre with the car pointing right.
const REAR_WHEELS: [Vec2; 2] = [Vec2::new(-4.1, 4.2), Vec2::new(-4.1, -4.2)];
const WIDTH: f32 = 1.6;
const COLOR: Color = Color::srgba(0.07, 0.07, 0.09, 0.45);
const FADE_SECONDS: f32 = 3.0;
/// Just above the road plane, under the cars.
const Y: f32 = 0.012;

/// Shared unit quad mesh for all skid marks.
#[derive(Resource)]
struct SkidMarkMesh(Handle<Mesh>);

/// Where a car was last frame, to tell how it is moving.
#[derive(Component, Debug, Default)]
struct SkidTrail {
    last: Option<CarState>,
}

/// One strip of a skid mark, fading out.
#[derive(Component, Debug)]
struct SkidMark {
    fade: Timer,
    material: Handle<StandardMaterial>,
}

/// Leaves and fades 3D skid marks during races. Added by
/// [`RacingVisualsPlugin`](super::RacingVisualsPlugin).
pub struct SkidMarksPlugin;

impl Plugin for SkidMarksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_mesh);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SkidMarkMesh>();
        });
        app.add_observer(track_car);
        app.add_systems(
            Update,
            (leave_skid_marks, fade_skid_marks).run_if(in_state(PHASE)),
        );
    }
}

fn load_mesh(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(SkidMarkMesh(
        meshes.add(Plane3d::default().mesh().size(1.0, 1.0)),
    ));
}

fn track_car(trigger: On<Add<Car>>, mut commands: Commands) {
    commands.entity(trigger.entity).insert(SkidTrail::default());
}

/// Whether a car that went from `before` to `after` in `dt` seconds is skidding: sliding after a
/// bump, or cornering or braking hard enough and not too slow.
pub fn is_skidding(before: CarState, after: CarState, dt: f32) -> bool {
    if after.slide.length() > SLIDING {
        return true;
    }
    if dt <= 0.0 || after.speed.abs() < MIN_SPEED {
        return false;
    }
    let turned = Vec2::from_angle(before.heading).angle_to(Vec2::from_angle(after.heading));
    let cornering = (turned / dt).abs() * after.speed.abs();
    let braking = (before.speed.abs() - after.speed.abs()) / dt;
    cornering > CORNERING || braking > BRAKING
}

/// Lay a strip behind each rear wheel of every car that is skidding on the race's road, from
/// where the wheel was last frame to where it is now. Nothing until the race's [`TrackId`] has
/// arrived.
fn leave_skid_marks(
    time: Res<Time>,
    track: Option<Single<&TrackId>>,
    mesh: Option<Res<SkidMarkMesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cars: Query<(&CarState, &mut SkidTrail)>,
    mut commands: Commands,
) {
    let (Some(track), Some(mesh)) = (track.map(|id| id.track()), mesh) else {
        return;
    };
    for (state, mut trail) in &mut cars {
        let Some(before) = trail.last.replace(*state) else {
            continue;
        };
        let step = state.position.distance(before.position);
        if step > MAX_STEP
            || track.surface_at(state.position) != Surface::Road
            || !is_skidding(before, *state, time.delta_secs())
        {
            continue;
        }
        for wheel in REAR_WHEELS {
            let from = before.position + Vec2::from_angle(before.heading).rotate(wheel);
            let to = state.position + Vec2::from_angle(state.heading).rotate(wheel);
            spawn_mark(&mut commands, &mesh.0, &mut materials, from, to);
        }
    }
}

fn spawn_mark(
    commands: &mut Commands,
    mesh: &Handle<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    from: Vec2,
    to: Vec2,
) {
    let along = to - from;
    // A little longer than the gap, so strips meet without seams.
    let length = along.length() + WIDTH / 2.0;
    let material = materials.add(StandardMaterial {
        base_color: COLOR,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    commands.spawn((
        SkidMark {
            fade: Timer::from_seconds(FADE_SECONDS, TimerMode::Once),
            material: material.clone(),
        },
        DespawnOnExit(PHASE),
        Mesh3d(mesh.clone()),
        MeshMaterial3d(material),
        NotShadowCaster,
        Transform::from_translation(to_world((from + to) / 2.0, Y))
            .with_rotation(car_rotation(along.to_angle()))
            .with_scale(Vec3::new(length * WORLD_SCALE, 1.0, WIDTH * WORLD_SCALE)),
    ));
}

fn fade_skid_marks(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut marks: Query<(Entity, &mut SkidMark)>,
    mut commands: Commands,
) {
    for (entity, mut mark) in &mut marks {
        mark.fade.tick(time.delta());
        if mark.fade.is_finished() {
            commands.entity(entity).despawn();
        } else if let Some(mut material) = materials.get_mut(&mark.material) {
            material
                .base_color
                .set_alpha(COLOR.alpha() * mark.fade.fraction_remaining());
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::is_skidding;
    use crate::minigames::racing::car::CarState;
    use crate::minigames::racing::config::{MAX_SPEED, TURN_RATE};

    const DT: f32 = 1.0 / 60.0;

    fn car(speed: f32, heading: f32) -> CarState {
        CarState {
            speed,
            ..CarState::parked(Vec2::ZERO, heading)
        }
    }

    #[test]
    fn driving_straight_leaves_no_marks() {
        assert!(!is_skidding(car(MAX_SPEED, 0.0), car(MAX_SPEED, 0.0), DT));
    }

    #[test]
    fn full_steering_at_top_speed_leaves_marks() {
        let turned = TURN_RATE * DT;
        assert!(is_skidding(car(MAX_SPEED, 0.0), car(MAX_SPEED, turned), DT));
        // The same turn the other way, and across the ±π seam.
        assert!(is_skidding(
            car(MAX_SPEED, 0.0),
            car(MAX_SPEED, -turned),
            DT
        ));
        assert!(is_skidding(
            car(MAX_SPEED, 3.13),
            car(MAX_SPEED, 3.13 + turned - std::f32::consts::TAU),
            DT
        ));
    }

    #[test]
    fn gentle_turns_and_slow_cars_leave_no_marks() {
        let half_steering = TURN_RATE * DT / 2.0;
        assert!(!is_skidding(
            car(MAX_SPEED, 0.0),
            car(MAX_SPEED, half_steering),
            DT
        ));
        assert!(!is_skidding(car(40.0, 0.0), car(40.0, 1.0), DT));
    }

    #[test]
    fn sliding_after_a_bump_leaves_marks_even_standing_still() {
        let shoved = CarState {
            slide: Vec2::new(0.0, 100.0),
            ..car(0.0, 0.0)
        };
        assert!(is_skidding(car(0.0, 0.0), shoved, DT));
        let nudged = CarState {
            slide: Vec2::new(0.0, 10.0),
            ..car(0.0, 0.0)
        };
        assert!(!is_skidding(car(0.0, 0.0), nudged, DT));
    }

    #[test]
    fn hard_braking_leaves_marks_but_coasting_doesnt() {
        assert!(is_skidding(
            car(150.0, 0.0),
            car(150.0 - 500.0 * DT, 0.0),
            DT
        ));
        assert!(!is_skidding(
            car(150.0, 0.0),
            car(150.0 - 150.0 * DT, 0.0),
            DT
        ));
    }
}
