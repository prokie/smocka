//! Skid marks: dark strips behind a car's rear wheels when it corners or brakes hard, or slides
//! after a bump, fading away after a few seconds. Local to each peer and worked out from the cars
//! as it draws them, so nothing extra is sent over the network.
//!
//! Marks look the same at any frame rate. Skids are measured from the [`smoothed`] car, which moves
//! on by exactly the frame's time, unlike [`CarState`], which only changes on fixed ticks. And a
//! strip is laid each time a wheel has gone [`STEP`], not each frame.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::PHASE;
use super::car::{Car, CarState};
use super::track::{Surface, TrackId};
use super::visuals::{sync_car_transform, to_world};
use crate::minigames::smoothing::{PreviousTick, smoothed};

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
/// How far a wheel goes before its next strip is laid, in world units. The car's tail hides the
/// gap until then.
const STEP: f32 = 3.0;
/// The most strips at once, the oldest going first: enough for six cars skidding all the time at
/// top speed.
const MAX_STRIPS: usize = 2400;
/// Just above the road plane, under the cars.
const Y: f32 = 0.012;
/// Further back than anything on the track is from the camera, so that the marks are drawn before
/// everything else see-through: car shadows, boost pads and the checkpoint marker lie on top.
const DEPTH_BIAS: f32 = -100.0;

/// Every car's skid marks, drawn as one mesh however many there are. They stay when their car
/// leaves.
#[derive(Component, Debug, Default)]
struct SkidMarks {
    /// The oldest first.
    strips: VecDeque<Strip>,
}

/// A short piece of a skid mark.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Strip {
    from: Edge,
    to: Edge,
    /// When it was laid, on the game's clock.
    laid: Duration,
}

/// Where two strips of a mark meet. They share it, so they join without a seam or an overlap.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge {
    middle: Vec2,
    /// From the middle to the left side of the mark, or zero before the mark's first strip gives
    /// it a direction.
    across: Vec2,
}

/// What a car was doing last frame, and how far its marks have got.
#[derive(Component, Debug, Default)]
struct SkidTrail {
    last: Option<CarState>,
    /// The end of each rear wheel's mark while the car skids.
    ends: [Option<Edge>; 2],
}

/// Leaves and fades 3D skid marks during races. Added by
/// [`RacingVisualsPlugin`](super::RacingVisualsPlugin).
pub struct SkidMarksPlugin;

impl Plugin for SkidMarksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_marks);
        app.add_observer(track_car);
        app.add_systems(
            PostUpdate,
            (leave_skid_marks, draw_skid_marks)
                .chain()
                .after(sync_car_transform)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Without a mesh until the first skid: Bevy warns about empty ones.
fn spawn_marks(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        SkidMarks::default(),
        DespawnOnExit(PHASE),
        MeshMaterial3d(materials.add(StandardMaterial {
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            depth_bias: DEPTH_BIAS,
            ..default()
        })),
        NotShadowCaster,
        // It keeps changing shape.
        NoFrustumCulling,
        Transform::default(),
        Visibility::Hidden,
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

/// Lay strips behind the rear wheels of every car that is skidding on the race's road. Nothing
/// until the race's [`TrackId`] has arrived.
fn leave_skid_marks(
    time: Res<Time>,
    fixed_time: Res<Time<Fixed>>,
    track: Option<Single<&TrackId>>,
    marks: Option<Single<&mut SkidMarks>>,
    mut cars: Query<(&CarState, Option<&PreviousTick<CarState>>, &mut SkidTrail)>,
) {
    let (Some(track), Some(mut marks)) = (track.map(|id| id.track()), marks) else {
        return;
    };
    for (state, previous, mut trail) in &mut cars {
        let shown = smoothed(state, previous, fixed_time.overstep_fraction());
        let Some(before) = trail.last.replace(shown) else {
            continue;
        };
        if shown.position.distance(before.position) > MAX_STEP
            || track.surface_at(shown.position) != Surface::Road
            || !is_skidding(before, shown, time.delta_secs())
        {
            trail.ends = [None; 2];
            continue;
        }
        for (wheel, end) in REAR_WHEELS.into_iter().zip(&mut trail.ends) {
            let from = end.unwrap_or(Edge {
                middle: wheel_position(before, wheel),
                across: Vec2::ZERO,
            });
            let strip = next_strip(from, wheel_position(shown, wheel), time.elapsed());
            *end = Some(strip.map_or(from, |strip| strip.to));
            marks.strips.extend(strip);
        }
    }
}

/// Where a car's `wheel` (relative to its centre, with the car pointing right) is on the track.
fn wheel_position(car: CarState, wheel: Vec2) -> Vec2 {
    car.position + Vec2::from_angle(car.heading).rotate(wheel)
}

/// The strip that takes a mark from its end so far to `wheel`, once that's [`STEP`] away.
fn next_strip(end: Edge, wheel: Vec2, laid: Duration) -> Option<Strip> {
    let along = wheel - end.middle;
    if along.length() < STEP {
        return None;
    }
    let across = along.normalize().perp() * WIDTH / 2.0;
    // A new mark starts square. So does one that doubles back, which would twist the strip.
    let from = if end.across.dot(across) > 0.0 {
        end
    } else {
        Edge { across, ..end }
    };
    Some(Strip {
        from,
        to: Edge {
            middle: wheel,
            across,
        },
        laid,
    })
}

/// The race's skid marks. They only get a mesh with the first one.
type DrawnMarks = (
    Entity,
    &'static mut SkidMarks,
    Option<&'static Mesh3d>,
    &'static mut Visibility,
);

/// Take away the marks that have faded, and draw the rest a little fainter than last frame.
fn draw_skid_marks(
    time: Res<Time>,
    marks: Option<Single<DrawnMarks>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
) {
    let Some((entity, mut marks, mesh, mut visibility)) = marks.map(Single::into_inner) else {
        return;
    };
    // Don't touch the mesh while nobody skids.
    if marks.strips.is_empty() {
        return;
    }
    let now = time.elapsed();
    let faded = marks
        .strips
        .partition_point(|strip| strip.strength(now) <= 0.0);
    let too_many = marks.strips.len().saturating_sub(MAX_STRIPS);
    marks.strips.drain(..faded.max(too_many));
    if marks.strips.is_empty() {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    }
    visibility.set_if_neq(Visibility::Inherited);
    let drawn = marks_mesh(&marks.strips, now);
    if let Some(mut mesh) = mesh.and_then(|mesh| meshes.get_mut(&mesh.0)) {
        *mesh = drawn;
    } else {
        commands.entity(entity).insert(Mesh3d(meshes.add(drawn)));
    }
}

impl Strip {
    /// How much of its colour is left at `now`: 1 when just laid, down to 0 once it has faded.
    fn strength(self, now: Duration) -> f32 {
        let age = now.saturating_sub(self.laid).as_secs_f32();
        (1.0 - age / FADE_SECONDS).max(0.0)
    }
}

fn marks_mesh(strips: &VecDeque<Strip>, now: Duration) -> Mesh {
    let mut positions = Vec::with_capacity(strips.len() * 4);
    let mut colors = Vec::with_capacity(strips.len() * 4);
    let mut indices = Vec::with_capacity(strips.len() * 6);
    for (index, strip) in strips.iter().enumerate() {
        let alpha = COLOR.alpha() * strip.strength(now);
        let color = COLOR.with_alpha(alpha).to_linear().to_f32_array();
        for Edge { middle, across } in [strip.from, strip.to] {
            positions.push(to_world(middle + across, Y));
            positions.push(to_world(middle - across, Y));
            colors.extend([color; 2]);
        }
        let first = index as u32 * 4;
        let [from_left, from_right, to_left, to_right] = [first, first + 1, first + 2, first + 3];
        // Anticlockwise from above, to face up.
        indices.extend([from_left, from_right, to_right]);
        indices.extend([from_left, to_right, to_left]);
    }
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Duration;

    use bevy::mesh::VertexAttributeValues;
    use bevy::prelude::*;
    use bevy::time::TimeUpdateStrategy;

    use super::{
        COLOR, Edge, FADE_SECONDS, MAX_STRIPS, STEP, SkidMarks, SkidTrail, Strip, WIDTH,
        draw_skid_marks, is_skidding, leave_skid_marks, marks_mesh, next_strip,
    };
    use crate::config::network::TICK_RATE;
    use crate::minigames::racing::car::CarState;
    use crate::minigames::racing::config::{MAX_SPEED, TURN_RATE};
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::smoothing::remember_previous_tick;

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

    /// How hard the car in [`swerve`] steers, in radians per second.
    #[derive(Resource)]
    struct Steering(f32);

    /// The strips left by a car at top speed swerving left and right for a second, driven on fixed
    /// ticks and drawn at `fps`.
    fn swerve(turn_rate: f32, fps: f64) -> Vec<Strip> {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Time::<Fixed>::from_hz(TICK_RATE))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                1.0 / fps,
            )))
            .insert_resource(Steering(turn_rate))
            .add_systems(FixedFirst, remember_previous_tick::<CarState>)
            .add_systems(
                FixedUpdate,
                |time: Res<Time>, steering: Res<Steering>, mut car: Single<&mut CarState>| {
                    let left = ((time.elapsed_secs() * 4.0) as u32).is_multiple_of(2);
                    let turn = if left { steering.0 } else { -steering.0 };
                    car.heading += turn * time.delta_secs();
                    let velocity = car.velocity();
                    car.position += velocity * time.delta_secs();
                },
            )
            .add_systems(PostUpdate, leave_skid_marks);
        let track = TrackId::FigureEight;
        app.world_mut().spawn(track);
        app.world_mut().spawn(SkidMarks::default());
        let start = CarState {
            speed: MAX_SPEED,
            // Half a swerve to the right, so that it weaves along the road rather than off it.
            ..CarState::parked(track.layout().start_line, -turn_rate / 8.0)
        };
        app.world_mut().spawn((start, SkidTrail::default()));
        for _ in 0..fps as u32 {
            app.update();
        }
        let mut marks = app.world_mut().query::<&SkidMarks>();
        let marks = marks.single(app.world()).unwrap();
        marks.strips.iter().copied().collect()
    }

    const FRAME_RATES: [f64; 5] = [30.0, 60.0, 100.0, 144.0, 240.0];

    #[test]
    fn gentle_swerving_leaves_no_marks_at_any_frame_rate() {
        for fps in FRAME_RATES {
            assert_eq!(swerve(TURN_RATE / 2.0, fps), [], "at {fps} fps");
        }
    }

    #[test]
    fn hard_swerving_leaves_the_same_marks_at_any_frame_rate() {
        for fps in FRAME_RATES {
            let strips = swerve(TURN_RATE, fps);
            let length: f32 = strips
                .iter()
                .map(|strip| strip.from.middle.distance(strip.to.middle))
                .sum();
            // Two wheels, each skidding nearly all the way.
            let driven = 2.0 * MAX_SPEED;
            assert!(
                length > 0.85 * driven && length <= 1.05 * driven,
                "{length} units of marks at {fps} fps"
            );
            let most = (driven * 1.05 / STEP) as usize;
            assert!(
                strips.len() <= most,
                "{} strips at {fps} fps, more than {most}",
                strips.len()
            );
        }
    }

    /// The end of a mark that has only just started.
    const START: Edge = Edge {
        middle: Vec2::ZERO,
        across: Vec2::ZERO,
    };

    fn strip_to(end: Edge, wheel: Vec2) -> Strip {
        next_strip(end, wheel, Duration::ZERO).unwrap()
    }

    #[test]
    fn a_strip_is_laid_once_the_wheel_has_gone_a_step() {
        assert_eq!(
            next_strip(START, Vec2::X * STEP * 0.9, Duration::ZERO),
            None
        );
        let strip = strip_to(START, Vec2::X * STEP);
        assert_eq!(strip.from.across, Vec2::Y * WIDTH / 2.0);
        assert_eq!(strip.to.middle, Vec2::X * STEP);
    }

    #[test]
    fn strips_share_an_edge_unless_the_mark_doubles_back() {
        let first = strip_to(START, Vec2::X * STEP);
        let bend = strip_to(first.to, first.to.middle + Vec2::ONE * STEP);
        assert_eq!(bend.from, first.to);
        let back = strip_to(first.to, Vec2::ZERO);
        assert_eq!(back.from.middle, first.to.middle);
        assert_eq!(back.from.across, back.to.across);
    }

    #[test]
    fn marks_face_up_and_fade() {
        let strips = VecDeque::from([strip_to(START, Vec2::new(STEP, STEP))]);
        let alpha_and_normals = |now| {
            let mut mesh = marks_mesh(&strips, now);
            let Some(VertexAttributeValues::Float32x4(colors)) =
                mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!("no colours");
            };
            let alpha = colors[0][3];
            // Worked out from the triangles, to check which way they face.
            mesh.compute_smooth_normals();
            let Some(VertexAttributeValues::Float32x3(normals)) =
                mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
            else {
                panic!("no normals");
            };
            (alpha, normals.clone())
        };
        let (fresh, normals) = alpha_and_normals(Duration::ZERO);
        assert!((fresh - COLOR.alpha()).abs() < 1e-5);
        assert!(normals.iter().all(|normal| normal[1] > 0.99));
        let (half, _) = alpha_and_normals(Duration::from_secs_f32(FADE_SECONDS / 2.0));
        assert!((half - COLOR.alpha() / 2.0).abs() < 1e-5);
    }

    #[test]
    fn faded_marks_go_and_there_are_never_too_many() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
                FADE_SECONDS * 0.6,
            )))
            .add_systems(PostUpdate, draw_skid_marks);
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .set_max_delta(Duration::from_secs(10));
        // The first update's clock stands still.
        app.update();
        let strips = VecDeque::from(vec![strip_to(START, Vec2::X * STEP); MAX_STRIPS + 10]);
        let marks = app
            .world_mut()
            .spawn((SkidMarks { strips }, Visibility::Hidden))
            .id();
        let shown = |app: &App| {
            let marks = app.world().entity(marks);
            (
                marks.get::<SkidMarks>().unwrap().strips.len(),
                *marks.get::<Visibility>().unwrap(),
            )
        };

        app.update();
        assert_eq!(shown(&app), (MAX_STRIPS, Visibility::Inherited));
        assert!(app.world().get::<Mesh3d>(marks).is_some());
        app.update();
        assert_eq!(shown(&app), (0, Visibility::Hidden));
    }
}
