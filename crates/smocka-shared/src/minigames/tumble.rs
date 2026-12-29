//! Bodies that go flying when someone is knocked out: they turn over in the air, bounce, flail,
//! come to lie flat, and shrink away. It's all for show and local to each peer: nothing is sent,
//! and the simulation never sees them, so they can't make a rollback any harder.
//!
//! Spawn a [`Tumble`] with whatever is to be drawn as its children, and have the minigame call
//! [`Tumbles::step`] every frame, with what bodies hit there. [`tumble_in_open_air`] does it where
//! there's nothing to hit.

use std::f32::consts::TAU;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use rand::{Rng, RngExt};

use super::bursts::in_state_any_minigame;
use super::impact::unfrozen;
use super::runner_figure::{RunnerLimbs, rotate_around};

/// The longest step taken at once, in seconds, so that a slow frame doesn't throw a body through a
/// wall.
const MAX_STEP: f32 = 0.05;
/// How fast a body turns over unless told otherwise, in radians per second.
const SPIN_SPEED: f32 = 8.5;
/// How far either way each part of the spin is off, so no two bodies fly the same.
const SPIN_SPREAD: f32 = 1.8;
/// How much speed is left after a bounce, and how fast a body must come down to bounce at all.
const BOUNCE: f32 = 0.36;
const BOUNCE_FROM: f32 = 2.5;
/// A body on its way down is on the floor from this far above it, in metres. As it lies down it
/// gets lower faster than it falls, and would hover otherwise.
const SETTLE: f32 = 0.05;
/// How quickly sliding and turning stop on the floor, and how quickly a body falls flat there, per
/// second.
const FRICTION: f32 = 4.0;
const SPIN_FRICTION: f32 = 7.0;
const FALL_FLAT: f32 = 9.0;
/// How quickly the limbs calm down on the floor, per second.
const CALM_DOWN: f32 = 4.0;
/// Bodies shrink away over this last share of their time.
const SHRINK_FROM: f32 = 0.72;

/// How far limbs swing as they flail, and how far off their pose they end up, in radians.
const FLAIL: f32 = 0.75;
const SPLAY: f32 = 0.55;
/// How quickly limbs go loose, per second.
const GO_LOOSE: f32 = 6.0;

/// What a tumbling body can hit. Nothing, unless said otherwise.
pub trait Obstacles {
    /// The height of the floor right under `at`, if there is any.
    fn floor(&self, _at: Vec3) -> Option<f32> {
        None
    }

    /// Where the middle of a body stops on its way from `from` to `to`, and which way (level, of
    /// length 1) what stopped it faces, if a wall is in the way. The body reaches this far from
    /// its middle the way it goes. Heights don't matter: only the floor stops it from falling.
    fn wall(&self, _from: Vec3, _to: Vec3, _reach: f32) -> Option<(Vec3, Vec3)> {
        None
    }
}

/// Nothing to hit.
pub struct OpenAir;

impl Obstacles for OpenAir {}

/// An arm or leg that flails about where it's attached.
#[derive(Debug, Clone)]
struct Limb {
    /// What it consists of, and how each part was posed when the body went loose.
    parts: Vec<(Entity, Transform)>,
    /// Where it's attached, in the space its parts are in.
    pivot: Vec3,
    axis: Vec3,
    /// How fast it swings, in radians per second.
    rate: f32,
    splay: f32,
}

/// A body that was thrown. Its [`Transform`] is at its middle, which it turns around, and its
/// scale is overwritten as the body shrinks: scale the children instead.
#[derive(Component, Debug, Clone)]
#[require(Transform, Visibility)]
pub struct Tumble {
    velocity: Vec3,
    /// Around each axis of the world, in radians per second.
    spin: Vec3,
    gravity: f32,
    age: f32,
    lasts: f32,
    /// How far it reaches from its middle: sideways, and up and down.
    radius: f32,
    half_height: f32,
    /// How wildly the limbs still flail, from 1 to 0.
    flail: f32,
    limbs: Vec<Limb>,
}

impl Tumble {
    /// A body thrown at `velocity`, turning head over heels the way it flies.
    pub fn thrown(velocity: Vec3) -> Self {
        let mut rng = rand::rng();
        let mut off = || rng.random_range(-SPIN_SPREAD..SPIN_SPREAD);
        Self {
            velocity,
            spin: head_over_heels(velocity) * SPIN_SPEED + Vec3::new(off(), off(), off()),
            gravity: 20.0,
            age: 0.0,
            lasts: 1.7,
            radius: 0.28,
            half_height: 0.75,
            flail: 1.0,
            limbs: Vec::new(),
        }
    }

    /// Turn like this instead: around each axis of the world, in radians per second.
    pub fn spinning(self, spin: Vec3) -> Self {
        Self { spin, ..self }
    }

    /// Fall this fast, in metres per second squared.
    pub fn with_gravity(self, gravity: f32) -> Self {
        Self { gravity, ..self }
    }

    /// Be gone after this many seconds.
    pub fn lasting(self, lasts: f32) -> Self {
        Self { lasts, ..self }
    }

    /// Reach this far from the middle: sideways, and up and down.
    pub fn sized(self, radius: f32, half_height: f32) -> Self {
        Self {
            radius,
            half_height,
            ..self
        }
    }

    /// Let `parts`, each posed as it is now, flail together around `pivot`.
    pub fn with_limb(mut self, pivot: Vec3, parts: Vec<(Entity, Transform)>) -> Self {
        self.limbs
            .push(Limb::random(pivot, parts, &mut rand::rng()));
        self
    }

    /// How large the body still is, from 1 to 0.
    fn size(&self) -> f32 {
        let progress = self.age / self.lasts;
        (1.0 - (progress - SHRINK_FROM).max(0.0) / (1.0 - SHRINK_FROM)).clamp(0.0, 1.0)
    }

    /// How far from its middle a body turned like this reaches towards `way`, of length 1.
    fn reach(&self, rotation: Quat, way: Vec3) -> f32 {
        let along = (rotation * Vec3::Y).dot(way).abs();
        self.radius + (self.half_height - self.radius).max(0.0) * along
    }

    /// Fly on for `dt` seconds. Returns whether there's still something to see.
    fn step(&mut self, body: &mut Transform, dt: f32, around: &impl Obstacles) -> bool {
        let dt = dt.min(MAX_STEP);
        self.age += dt;
        if self.age >= self.lasts {
            return false;
        }
        let size = self.size();
        body.scale = Vec3::splat(size.max(0.01));
        body.rotation = (Quat::from_scaled_axis(self.spin * dt) * body.rotation).normalize();

        self.velocity.y -= self.gravity * dt;
        let from = body.translation;
        let mut to = from + self.velocity * dt;
        let way = self.velocity.with_y(0.0).normalize_or_zero();
        let reach = self.reach(body.rotation, way) * size;
        if let Some((stopped, normal)) = around.wall(from, to, reach) {
            to = stopped.with_y(to.y);
            let into = self.velocity.dot(normal).min(0.0);
            self.velocity -= normal * into * (1.0 + BOUNCE);
        }
        // From where it was, so that it can't have fallen through already.
        let floor = around.floor(to.with_y(from.y.max(to.y)));
        let lowest = floor.map(|floor| floor + self.reach(body.rotation, Vec3::Y) * size);
        let settle = if self.velocity.y <= 0.0 { SETTLE } else { 0.0 };
        if let Some(lowest) = lowest.filter(|lowest| to.y <= lowest + settle) {
            to.y = lowest;
            self.touch_floor(body, dt);
        }
        body.translation = to;
        true
    }

    /// Bounce or slide, and start to lie down.
    fn touch_floor(&mut self, body: &mut Transform, dt: f32) {
        if self.velocity.y < -BOUNCE_FROM {
            self.velocity.y *= -BOUNCE;
        } else {
            self.velocity.y = self.velocity.y.max(0.0);
        }
        let slowed = (-FRICTION * dt).exp();
        self.velocity.x *= slowed;
        self.velocity.z *= slowed;
        self.spin *= (-SPIN_FRICTION * dt).exp();
        self.flail *= (-CALM_DOWN * dt).exp();

        let along = body.rotation * Vec3::Y;
        let flat = along
            .with_y(0.0)
            .try_normalize()
            .or_else(|| self.velocity.with_y(0.0).try_normalize())
            .unwrap_or(Vec3::X);
        let lie_down = Quat::from_rotation_arc(along, flat);
        let share = 1.0 - (-FALL_FLAT * dt).exp();
        body.rotation = (Quat::IDENTITY.slerp(lie_down, share) * body.rotation).normalize();
    }
}

impl Limb {
    fn random(pivot: Vec3, parts: Vec<(Entity, Transform)>, rng: &mut impl Rng) -> Self {
        let axis = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(-0.4..0.4),
            rng.random_range(-1.0..1.0),
        );
        Self {
            parts,
            pivot,
            axis: axis.normalize_or(Vec3::X),
            rate: rng.random_range(11.0..17.0),
            splay: rng.random_range(-SPLAY..SPLAY),
        }
    }

    /// How far it's swung from its pose `age` seconds after it went loose, in radians.
    fn swing(&self, age: f32, flail: f32) -> f32 {
        self.splay * (1.0 - (-GO_LOOSE * age).exp()) + FLAIL * flail * (self.rate * age % TAU).sin()
    }
}

/// The axis (of length 1) that something flying at `velocity` turns around to go head over heels.
/// Zero if it only goes up or down.
pub fn head_over_heels(velocity: Vec3) -> Vec3 {
    Vec3::Y.cross(velocity.with_y(0.0).normalize_or_zero())
}

/// Every body that's tumbling.
#[derive(SystemParam)]
pub struct Tumbles<'w, 's> {
    time: Res<'w, Time>,
    bodies: Query<'w, 's, (Entity, &'static mut Tumble, &'static mut Transform)>,
    commands: Commands<'w, 's>,
}

impl Tumbles<'_, '_> {
    /// Let them all fly on for a frame among `around`, and despawn those that are done. To be run
    /// only while [`unfrozen`].
    pub fn step(&mut self, around: &impl Obstacles) {
        let dt = self.time.delta_secs();
        for (entity, mut tumble, mut transform) in &mut self.bodies {
            if !tumble.step(&mut transform, dt, around) {
                self.commands.entity(entity).despawn();
            }
        }
    }
}

/// For minigames where bodies only fall into the depths.
pub fn tumble_in_open_air(mut tumbles: Tumbles) {
    tumbles.step(&OpenAir);
}

/// Makes the limbs of every [`Tumble`] flail. The bodies themselves are up to each minigame.
pub struct TumblePlugin;

impl Plugin for TumblePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (loosen_runner_limbs, flail_limbs)
                .chain()
                .before(TransformSystems::Propagate)
                .run_if(in_state_any_minigame)
                .run_if(unfrozen),
        );
    }
}

/// A runner's model only has limbs once its scene is there, a moment after the body is thrown.
fn loosen_runner_limbs(
    figures: Query<(&RunnerLimbs, &ChildOf), Added<RunnerLimbs>>,
    mut tumbles: Query<&mut Tumble>,
) {
    let mut rng = rand::rng();
    for (limbs, child_of) in &figures {
        let Ok(mut tumble) = tumbles.get_mut(child_of.parent()) else {
            continue;
        };
        for (pivot, parts) in limbs.with_pivots() {
            let parts = parts.iter().map(|&part| (part, Transform::IDENTITY));
            tumble
                .limbs
                .push(Limb::random(pivot, parts.collect(), &mut rng));
        }
    }
}

fn flail_limbs(tumbles: Query<&Tumble>, mut parts: Query<&mut Transform, Without<Tumble>>) {
    for tumble in &tumbles {
        for limb in &tumble.limbs {
            let angle = limb.swing(tumble.age, tumble.flail);
            let swung = rotate_around(limb.pivot, Quat::from_axis_angle(limb.axis, angle));
            for &(part, pose) in &limb.parts {
                if let Ok(mut transform) = parts.get_mut(part) {
                    *transform = swung * pose;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        Obstacles, OpenAir, Tumble, flail_limbs, head_over_heels, loosen_runner_limbs,
        tumble_in_open_air,
    };
    use crate::minigames::runner_figure::RunnerLimbs;

    const DT: f32 = 1.0 / 60.0;

    /// A floor at height 0, with a wall facing `-x` at x = 2.
    struct Room;

    impl Obstacles for Room {
        fn floor(&self, _: Vec3) -> Option<f32> {
            Some(0.0)
        }

        fn wall(&self, _: Vec3, to: Vec3, reach: f32) -> Option<(Vec3, Vec3)> {
            (to.x + reach > 2.0).then(|| (to.with_x(2.0 - reach), Vec3::NEG_X))
        }
    }

    #[test]
    fn a_body_stays_in_the_room_and_comes_to_lie_flat() {
        let throws = [
            Vec3::new(6.0, 4.5, 1.0),
            Vec3::new(-3.0, 9.0, 0.0),
            Vec3::ZERO,
        ];
        // Each spins its own way.
        for velocity in throws.into_iter().cycle().take(600) {
            let mut tumble = Tumble::thrown(velocity).lasting(4.0);
            let mut body = Transform::from_xyz(0.0, 0.75, 0.0);
            while tumble.age < 2.4 {
                assert!(tumble.step(&mut body, DT, &Room));
                let below = body.translation.y - tumble.reach(body.rotation, Vec3::Y);
                assert!(below > -0.1, "{below} into the floor");
                assert!(body.translation.x <= 2.0 - tumble.radius + 1e-4);
                assert!(body.is_finite());
            }
            let upright = (body.rotation * Vec3::Y).y.abs();
            assert!(upright < 0.05, "still upright: {upright}");
            assert!(tumble.velocity.length() < 0.5, "still sliding");
            assert!((body.translation.y - tumble.radius).abs() < 0.1);
        }
    }

    #[test]
    fn a_slow_frame_does_not_drop_a_body_through_the_floor() {
        let mut tumble = Tumble::thrown(Vec3::NEG_Y * 30.0);
        let mut body = Transform::from_xyz(0.0, 0.8, 0.0);
        tumble.step(&mut body, 1.0, &Room);
        assert!(body.translation.y > 0.0);
    }

    #[test]
    fn a_body_shrinks_away_and_is_gone_in_time() {
        let mut tumble = Tumble::thrown(Vec3::X).lasting(1.0);
        let mut body = Transform::default();
        let mut sizes = Vec::new();
        while tumble.step(&mut body, DT, &OpenAir) {
            sizes.push(body.scale.x);
        }
        assert!((55..=60).contains(&sizes.len()), "{}", sizes.len());
        assert_eq!(sizes[0], 1.0);
        assert!(sizes.is_sorted_by(|before, after| before >= after));
        assert!(*sizes.last().unwrap() < 0.1);
        assert!(body.translation.y < -5.0, "nothing to land on");
    }

    #[test]
    fn head_over_heels_is_the_way_it_flies() {
        for way in [Vec3::X, Vec3::NEG_Z, Vec3::new(3.0, 5.0, -4.0)] {
            let head = Quat::from_scaled_axis(head_over_heels(way) * 0.3) * Vec3::Y;
            assert!(head.dot(way.with_y(0.0)) > 0.0, "{way}");
        }
        assert_eq!(head_over_heels(Vec3::Y), Vec3::ZERO);
    }

    #[test]
    fn limbs_swing_around_where_they_are_attached() {
        let mut world = World::new();
        let shoulder = Vec3::new(0.0, 0.2, 0.4);
        let pose = Transform::from_xyz(0.1, 0.0, 0.4).with_rotation(Quat::from_rotation_x(0.3));
        let hand = world.spawn(pose).id();
        let mut tumble = Tumble::thrown(Vec3::X).with_limb(shoulder, vec![(hand, pose)]);
        let attached = pose.to_matrix().inverse().transform_point3(shoulder);
        let body = world.spawn(tumble.clone()).id();

        world.run_system_once(flail_limbs).unwrap();
        let start = *world.get::<Transform>(hand).unwrap();
        assert!(
            start.translation.distance(pose.translation) < 1e-5,
            "jumped"
        );

        let mut moved = 0.0_f32;
        for _ in 0..30 {
            tumble.step(&mut Transform::default(), DT, &OpenAir);
            world.entity_mut(body).insert(tumble.clone());
            world.run_system_once(flail_limbs).unwrap();
            let now = *world.get::<Transform>(hand).unwrap();
            assert!(now.transform_point(attached).distance(shoulder) < 1e-4);
            moved = moved.max(now.rotation.angle_between(pose.rotation));
        }
        assert!(moved > 0.3, "hung still: {moved}");
    }

    #[test]
    fn a_thrown_runners_limbs_go_loose_once_its_model_is_there() {
        let mut world = World::new();
        let leg = world.spawn(Transform::default()).id();
        let body = world.spawn(Tumble::thrown(Vec3::X)).id();
        world.spawn((
            RunnerLimbs {
                left_leg: vec![leg],
                ..default()
            },
            ChildOf(body),
        ));
        // One that isn't tumbling is left alone.
        let standing = world.spawn_empty().id();
        world.spawn((RunnerLimbs::default(), ChildOf(standing)));
        world.run_system_once(loosen_runner_limbs).unwrap();
        let limbs = &world.get::<Tumble>(body).unwrap().limbs;
        assert_eq!(limbs.len(), 4);
        assert!(limbs.iter().any(|limb| limb.parts.len() == 1));
    }

    #[test]
    fn a_body_takes_what_is_drawn_of_it_along_when_it_goes() {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(50));
        world.insert_resource(time);
        let body = world.spawn(Tumble::thrown(Vec3::X).lasting(0.12)).id();
        let figure = world.spawn(ChildOf(body)).id();
        for _ in 0..2 {
            world.run_system_once(tumble_in_open_air).unwrap();
        }
        assert!(world.get_entity(figure).is_ok());
        world.run_system_once(tumble_in_open_air).unwrap();
        assert!(world.get_entity(body).is_err() && world.get_entity(figure).is_err());
    }
}
