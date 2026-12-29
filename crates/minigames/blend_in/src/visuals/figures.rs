//! The people on the square: all the same model, in the same clothes, walking the same way. How
//! they're drawn only depends on what the host sent everyone about them.
//!
//! Whoever is knocked over goes flying as a loose-limbed body (see
//! [`tumble`](smocka_shared::minigames::tumble)), hat and all.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::DisableReplicateHierarchy;
use lightyear::prelude::input::native::InputMarker;

use super::{above, facing};
use crate::PHASE;
use crate::blend_input::BlendInput;
use crate::config::{FIGURE_HEIGHT, FIGURE_RADIUS, WALK_SPEED};
use crate::figure::{Doing, Figure, FigureState, Revealed, Unmasked};
use crate::square::{is_hidden, keep_walkable};
use smocka_shared::minigames::gltf_models::load_glb_mesh;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::outline::OcclusionSilhouette;
use smocka_shared::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use smocka_shared::minigames::tumble::{Obstacles, Tumble, Tumbles};

/// Where the parts of the model hang, as in `tools/make_blend_in_models.py`.
const HIP: Vec3 = Vec3::new(0.105, 0.82, 0.0);
const SHOULDER: Vec3 = Vec3::new(0.285, 1.34, 0.0);
const HAT: Vec3 = Vec3::new(0.0, 1.665, 0.0);

/// How far someone walks in one step, in metres, and how far their legs and arms swing, in radians.
const STEP_LENGTH: f32 = 0.66;
const LEG_SWING: f32 = 0.56;
const ARM_SWING: f32 = 0.46;
/// How much higher they are in the middle of a step, in metres.
const BOB: f32 = 0.035;
/// How far their arms hang from their sides, in radians.
const ARMS_OUT: f32 = 0.09;
/// How quickly someone goes from one pose to the next, per second.
const POSE_RATE: f32 = 14.0;

/// How fast someone who's knocked over flies off: away, and up.
const THROW: Vec2 = Vec2::new(4.6, 4.8);
const HAT_THROW: Vec2 = Vec2::new(2.6, 7.4);
const GRAVITY: f32 = 17.0;

/// This player's own figure, seen through a tree.
const OWN_SILHOUETTE: Color = Color::srgba(1.0, 1.0, 1.0, 0.55);

/// The meshes everyone is made of, and their one material: the colours are in the meshes. There
/// while Blend In is played.
#[derive(Resource)]
struct FigureModels {
    body: Handle<Mesh>,
    arm: Handle<Mesh>,
    leg: Handle<Mesh>,
    hat: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

/// On a figure once it's drawn: its parts, and how it's moving.
#[derive(Component)]
pub(super) struct FigureVisual {
    body: Entity,
    hat: Entity,
    /// Left and right.
    arms: [Entity; 2],
    legs: [Entity; 2],
    /// Where it was drawn last.
    at: Vec2,
    /// How far through a pair of steps it is, in radians.
    phase: f32,
    /// How fast it's walking, from 0 (standing) to 1.
    stride: f32,
    pose: Pose,
}

/// How someone holds themselves.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Pose {
    /// How far they lean forwards and to their left, in radians.
    lean: f32,
    sway: f32,
    /// How far each arm (left and right) is raised forwards and sideways, in radians.
    arms_forward: [f32; 2],
    arms_out: f32,
    /// How far off the ground they are, and how far their hat is off their head, in metres.
    lift: f32,
    hat: f32,
}

impl Pose {
    /// How someone who's `doing` that holds themselves `now` seconds into the round.
    fn of(doing: Doing, revealed: bool, now: f32) -> Self {
        let standing = Self {
            arms_out: ARMS_OUT,
            ..default()
        };
        if revealed {
            // They greet everyone with their hat.
            let wave = (now * 5.0).sin();
            return Self {
                arms_forward: [0.0, -2.75 + 0.12 * wave],
                hat: 0.30 + 0.04 * wave,
                ..standing
            };
        }
        match doing {
            Doing::Strolling => standing,
            Doing::Pouncing { .. } => Self {
                lean: 0.95,
                arms_forward: [-2.3, -2.3],
                arms_out: 0.25,
                lift: 0.28,
                hat: 0.10,
                ..default()
            },
            Doing::Recovering { .. } => Self {
                lean: 0.42,
                arms_forward: [-0.35, -0.35],
                ..standing
            },
            Doing::Dazed { .. } => Self {
                lean: 0.10 * (now * 5.1).cos(),
                sway: 0.17 * (now * 6.3).sin(),
                arms_out: 0.42,
                hat: 0.03,
                ..standing
            },
        }
    }

    fn towards(self, other: Self, share: f32) -> Self {
        let mix = |a: f32, b: f32| a.lerp(b, share);
        Self {
            lean: mix(self.lean, other.lean),
            sway: mix(self.sway, other.sway),
            arms_forward: [
                mix(self.arms_forward[0], other.arms_forward[0]),
                mix(self.arms_forward[1], other.arms_forward[1]),
            ],
            arms_out: mix(self.arms_out, other.arms_out),
            lift: mix(self.lift, other.lift),
            hat: mix(self.hat, other.hat),
        }
    }
}

/// Draws everyone.
pub(super) struct FiguresPlugin;

impl Plugin for FiguresPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_models);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<FigureModels>();
        });
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<FigureState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                attach_figures,
                show_own_behind_trees,
                draw_figures.run_if(unfrozen),
                tumble_over_the_square.run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_observer(throw_whoever_was_knocked_over);
    }
}

fn load_models(
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mut load = |glb: &str, fallback: fn() -> Model| {
        load_glb_mesh(&assets, glb).unwrap_or_else(|| meshes.add(fallback().build()))
    };
    commands.insert_resource(FigureModels {
        body: load("minigames/blend_in/figure_body.glb", plain_body),
        arm: load("minigames/blend_in/figure_arm.glb", || {
            plain_limb(0.065, 0.58, Color::srgb(0.36, 0.40, 0.49))
        }),
        leg: load("minigames/blend_in/figure_leg.glb", || {
            plain_limb(0.085, HIP.y, Color::srgb(0.17, 0.18, 0.24))
        }),
        hat: load("minigames/blend_in/figure_hat.glb", plain_hat),
        material: materials.add(StandardMaterial {
            perceptual_roughness: 0.82,
            reflectance: 0.3,
            ..default()
        }),
    });
}

fn plain_body() -> Model {
    let mut body = Model::default();
    body.add(
        Capsule3d::new(0.24, 0.42),
        Color::srgb(0.36, 0.40, 0.49),
        Transform::from_xyz(0.0, 1.0, 0.0),
    );
    body.add(
        Sphere::new(0.16),
        Color::srgb(0.95, 0.75, 0.60),
        Transform::from_xyz(0.0, 1.6, 0.0),
    );
    body.add(
        Cuboid::new(0.2, 0.04, 0.05),
        Color::srgb(0.23, 0.15, 0.10),
        Transform::from_xyz(0.0, 1.55, 0.15),
    );
    body
}

fn plain_limb(radius: f32, length: f32, color: Color) -> Model {
    let mut limb = Model::default();
    limb.add(
        Cylinder::new(radius, length),
        color,
        Transform::from_xyz(0.0, -length * 0.5, 0.0),
    );
    limb
}

fn plain_hat() -> Model {
    let mut hat = Model::default();
    let color = Color::srgb(0.13, 0.13, 0.17);
    hat.add(
        Cylinder::new(0.24, 0.03),
        color,
        Transform::from_xyz(0.0, 0.015, 0.0),
    );
    hat.add(
        Sphere::new(0.165),
        color,
        Transform::from_xyz(0.0, 0.05, 0.0),
    );
    hat
}

/// Which side the `index`th of a pair of limbs is on, for someone facing `+z`: left and then right.
fn side(index: usize) -> f32 {
    if index == 0 { 1.0 } else { -1.0 }
}

/// `at` on that side.
fn on_side(index: usize, at: Vec3) -> Vec3 {
    at.with_x(at.x * side(index))
}

type NotDrawnYet = (With<Figure>, Without<FigureVisual>);

/// Give everyone who's new their body. All parts hang from it, so it can lean.
fn attach_figures(
    models: Option<Res<FigureModels>>,
    figures: Query<(Entity, &FigureState), NotDrawnYet>,
    mut commands: Commands,
) {
    let Some(models) = models else {
        return;
    };
    for (entity, state) in &figures {
        let mut part = |mesh: &Handle<Mesh>, at: Vec3| {
            commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(models.material.clone()),
                    Transform::from_translation(at),
                    DisableReplicateHierarchy,
                ))
                .id()
        };
        let body = part(&models.body, Vec3::ZERO);
        let hat = part(&models.hat, HAT);
        let arms = [0, 1].map(|index| part(&models.arm, on_side(index, SHOULDER)));
        let legs = [0, 1].map(|index| part(&models.leg, on_side(index, HIP)));
        commands
            .entity(body)
            .add_children(&[hat, arms[0], arms[1], legs[0], legs[1]]);
        commands
            .entity(entity)
            .insert((
                FigureVisual {
                    body,
                    hat,
                    arms,
                    legs,
                    at: state.position,
                    phase: 0.0,
                    stride: 0.0,
                    pose: Pose::of(Doing::Strolling, false, 0.0),
                },
                Transform::from_translation(above(state.position, 0.0)),
                Visibility::default(),
            ))
            .add_child(body);
    }
}

/// This player's own figure, once it has a body, and what it looks like behind something.
type Own<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static FigureState,
        Option<&'static mut OcclusionSilhouette>,
    ),
    (With<FigureVisual>, With<InputMarker<BlendInput>>),
>;

/// Let this player see their own figure through the trees. Only while it's behind one: otherwise
/// whatever its own arms and hat are in front of would show as well.
fn show_own_behind_trees(mut own: Own, mut commands: Commands) {
    for (entity, state, silhouette) in &mut own {
        let hidden = is_hidden(state.position);
        match silhouette {
            Some(mut silhouette) => {
                if silhouette.enabled != hidden {
                    silhouette.enabled = hidden;
                }
            }
            None => {
                commands
                    .entity(entity)
                    .insert(OcclusionSilhouette::new(OWN_SILHOUETTE).with_enabled(hidden));
            }
        }
    }
}

/// Everyone who wasn't knocked over.
type Standing<'w, 's> = Query<
    'w,
    's,
    (
        Smoothed<FigureState>,
        &'static mut FigureVisual,
        Has<Revealed>,
    ),
    Without<Unmasked>,
>;

fn draw_figures(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    mut figures: Standing,
    mut parts: Query<&mut Transform, Without<FigureVisual>>,
) {
    let (now, dt) = (time.elapsed_secs(), time.delta_secs());
    let share = 1.0 - (-POSE_RATE * dt).exp();
    for ((current, previous, mut transform), mut visual, revealed) in &mut figures {
        let state = smoothed(current, previous, fixed.overstep_fraction());
        transform.translation = above(state.position, 0.0);
        transform.rotation = facing(Vec2::from_angle(state.facing));

        let walked = state.position.distance(visual.at);
        visual.at = state.position;
        let speed = if dt > 0.0 { walked / dt } else { 0.0 };
        let stride = if state.is_strolling() {
            (speed / WALK_SPEED).min(1.0)
        } else {
            0.0
        };
        visual.stride = visual.stride.lerp(stride, share);
        // Someone who's shoved aside a little doesn't walk.
        if stride > 0.2 {
            visual.phase = (visual.phase + walked / STEP_LENGTH * PI) % TAU;
        }
        visual.pose = visual
            .pose
            .towards(Pose::of(state.doing, revealed, now), share);

        let (pose, swing) = (visual.pose, visual.phase.sin() * visual.stride);
        let bob = visual.phase.cos().abs() * visual.stride * BOB;
        let mut set = |part: Entity, at: Vec3, rotation: Quat| {
            if let Ok(mut part) = parts.get_mut(part) {
                *part = Transform::from_translation(at).with_rotation(rotation);
            }
        };
        set(
            visual.body,
            Vec3::Y * (pose.lift + bob),
            Quat::from_euler(EulerRot::XYZ, pose.lean, 0.0, pose.sway),
        );
        set(visual.hat, HAT + Vec3::Y * pose.hat, Quat::IDENTITY);
        for index in 0..2 {
            let ahead = side(index) * swing;
            // Legs stay under them however far they lean.
            let leg = Quat::from_rotation_x(ahead * LEG_SWING - pose.lean * 0.6);
            set(visual.legs[index], on_side(index, HIP), leg);
            let arm = Quat::from_rotation_z(side(index) * pose.arms_out)
                * Quat::from_rotation_x(pose.arms_forward[index] - ahead * ARM_SWING);
            set(visual.arms[index], on_side(index, SHOULDER), arm);
        }
    }
}

/// Put a loose-limbed body in the place of whoever was knocked over. Their figure itself stays
/// where it is for a moment, unseen.
fn throw_whoever_was_knocked_over(
    trigger: On<Add<Unmasked>>,
    figures: Query<(&FigureState, &Unmasked, Option<&FigureVisual>)>,
    models: Option<Res<FigureModels>>,
    mut visibility: Query<&mut Visibility>,
    mut commands: Commands,
) {
    let (Ok((state, unmasked, visual)), Some(models)) = (figures.get(trigger.entity), models)
    else {
        return;
    };
    if let Some(mut body) = visual.and_then(|visual| visibility.get_mut(visual.body).ok()) {
        *body = Visibility::Hidden;
    }
    let middle = Vec3::Y * FIGURE_HEIGHT * 0.5;
    let place = Transform::from_translation(above(state.position, 0.0) + middle)
        .with_rotation(facing(Vec2::from_angle(state.facing)));
    let body = commands.spawn_empty().id();
    let mut part = |mesh: &Handle<Mesh>, at: Vec3| {
        let at = Transform::from_translation(at - middle);
        let part = commands
            .spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(models.material.clone()),
                at,
                ChildOf(body),
            ))
            .id();
        (part, at)
    };
    part(&models.body, Vec3::ZERO);
    let mut tumble = Tumble::thrown(above(unmasked.way * THROW.x, THROW.y))
        .with_gravity(GRAVITY)
        .sized(0.26, FIGURE_HEIGHT * 0.5);
    for index in 0..2 {
        for (mesh, at) in [(&models.arm, SHOULDER), (&models.leg, HIP)] {
            let at = on_side(index, at);
            let limb = part(mesh, at);
            tumble = tumble.with_limb(at - middle, vec![limb]);
        }
    }
    commands
        .entity(body)
        .insert((tumble, place, DespawnOnExit(PHASE)));
    commands.spawn((
        Tumble::thrown(above(unmasked.way * HAT_THROW.x, HAT_THROW.y))
            .with_gravity(GRAVITY)
            .sized(0.10, 0.10),
        Transform::from_translation(above(state.position, HAT.y)),
        DespawnOnExit(PHASE),
        children![(
            Mesh3d(models.hat.clone()),
            MeshMaterial3d(models.material.clone()),
            Transform::from_xyz(0.0, -0.08, 0.0),
        )],
    ));
}

/// What bodies hit: the ground, and whatever people walk round.
struct Square;

impl Obstacles for Square {
    fn floor(&self, _: Vec3) -> Option<f32> {
        Some(0.0)
    }

    fn wall(&self, _: Vec3, to: Vec3, _: f32) -> Option<(Vec3, Vec3)> {
        let kept = keep_walkable(to.xz());
        let out = (kept - to.xz()).try_normalize()?;
        (kept.distance(to.xz()) > FIGURE_RADIUS * 0.05)
            .then(|| (above(kept, to.y), above(out, 0.0)))
    }
}

fn tumble_over_the_square(mut tumbles: Tumbles) {
    tumbles.step(&Square);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{FIGURE_RADIUS, Pose, Square, side};
    use crate::figure::Doing;
    use crate::square::{HALF_SIZE, Stop, is_walkable};
    use smocka_shared::minigames::tumble::Obstacles;

    #[test]
    fn bodies_stay_on_the_square_and_out_of_the_fountain() {
        let over_the_edge = Vec3::new(0.5, 1.0, -HALF_SIZE.y - 1.0);
        let (stopped, normal) = Square.wall(Vec3::ZERO, over_the_edge, 0.3).unwrap();
        assert!(is_walkable(stopped.xz()), "{stopped}");
        assert!((stopped.y - 1.0).abs() < 1e-6 && normal.y.abs() < 1e-6);
        let fountain = Stop::Fountain.landmark() + Vec2::X * 1.2;
        let into = Vec3::new(fountain.x, 0.5, fountain.y);
        let (stopped, normal) = Square.wall(Vec3::ZERO, into, 0.3).unwrap();
        assert!(stopped.x > into.x + FIGURE_RADIUS);
        assert!(normal.distance(Vec3::X) < 1e-4, "{normal}");
        assert_eq!(
            Square.wall(Vec3::ZERO, Vec3::new(-2.0, 1.0, 3.2), 0.3),
            None
        );
    }

    #[test]
    fn poses_change_little_by_little() {
        let standing = Pose::of(Doing::Strolling, false, 0.0);
        let until = Tick(5);
        let pouncing = Pose::of(Doing::Pouncing { until, at: None }, false, 0.0);
        assert_eq!(standing.towards(pouncing, 0.0), standing);
        let halfway = standing.towards(pouncing, 0.5);
        assert!(halfway.lean > 0.0 && halfway.lean < pouncing.lean);
        // The left is at +x for someone facing +z.
        assert!(side(0) > 0.0 && side(1) < 0.0);
    }
}
