//! What a bump between two cars looks like: sparks fly where they touch, and a hard one shakes the
//! camera if your car is in it.
//!
//! Bumps are only worked out by the host and drivers (see [`bumps`](super::bumps)), so spectators
//! don't see their sparks.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use rand::RngExt;

use super::bumps::CarsBumped;
use super::car::Car;
use super::config::MAX_SPEED;
use super::visuals::to_world;
use super::{PHASE, RacingInput};
use crate::minigames::bursts::{Bursts, PuffBurst, spawn_flash_light};
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::Impact;

/// Bumps closing slower than this, in world units per second, are cars nudging each other: no
/// sparks.
const SPARKS_FROM: f32 = 30.0;
/// Bumps closing at least this fast are hard enough to shake the camera.
const SHAKE_FROM: f32 = 70.0;
/// The hardest bump: two cars meeting head-on at top speed.
const HARDEST: f32 = 2.0 * MAX_SPEED;
/// How much the softest and hardest of the bumps that shake the camera do.
const SHAKE: (f32, f32) = (0.35, 0.8);

/// How many sparks the softest and hardest bumps throw.
const SPARK_COUNT: (f32, f32) = (6.0, 22.0);
const SPARK_SIZE: Vec3 = Vec3::new(0.3, 0.05, 0.05);
/// Bright enough to glow, and for tone mapping to leave them hot instead of mustard.
const SPARK_COLOR: Color = Color::linear_rgb(11.0, 4.0, 0.22);
const SPARK_SECONDS: f32 = 0.45;
/// How fast they fly outwards and up in the hardest bump, in metres per second.
const SPARK_SPEED: f32 = 9.0;
/// Height the cars touch at, in metres.
const SPARK_HEIGHT: f32 = 0.2;
const GRAVITY: f32 = 20.0;

/// A spark flying off, pointing the way it goes.
#[derive(Component)]
struct Spark {
    age: f32,
    velocity: Vec3,
}

#[derive(Resource)]
struct SparkAssets {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

/// Draws bumps, and shakes the camera for your own.
pub(super) struct BumpVisualsPlugin;

impl Plugin for BumpVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_spark_assets);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SparkAssets>();
        });
        app.add_observer(throw_sparks);
        app.add_observer(smoke_on_hard_bump);
        app.add_observer(shake_in_own_bump);
        app.add_systems(Update, animate_sparks.run_if(in_state(PHASE)));
    }
}

fn load_spark_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    commands.insert_resource(SparkAssets {
        mesh: meshes.add(Cuboid::from_size(SPARK_SIZE)),
        material: effects.glowing(&mut materials, SPARK_COLOR),
    });
}

/// How hard a bump closing at `impact` is, from 0 at `from` to 1 at the [`HARDEST`], or `None` if
/// it's softer than `from`.
fn hardness(impact: f32, from: f32) -> Option<f32> {
    (impact >= from).then(|| ((impact - from) / (HARDEST - from)).min(1.0))
}

/// How much a bump closing at `impact` world units per second shakes the camera of a driver in it,
/// if it's hard enough to.
fn bump_shake(impact: f32) -> Option<f32> {
    hardness(impact, SHAKE_FROM).map(|hardness| SHAKE.0.lerp(SHAKE.1, hardness.sqrt()))
}

fn throw_sparks(bumped: On<CarsBumped>, assets: Option<Res<SparkAssets>>, mut commands: Commands) {
    let (Some(assets), Some(hardness)) = (assets, hardness(bumped.impact, SPARKS_FROM)) else {
        return;
    };
    let at = to_world(bumped.position, SPARK_HEIGHT);
    if hardness > 0.25 {
        spawn_flash_light(
            &mut commands,
            PHASE,
            at + Vec3::Y * 0.25,
            Color::srgb(1.0, 0.58, 0.16),
            65_000.0 * hardness,
            5.5,
            0.18,
        );
    }
    let count = SPARK_COUNT.0.lerp(SPARK_COUNT.1, hardness) as usize;
    let top_speed = SPARK_SPEED * (0.45 + 0.55 * hardness);
    let mut rng = rand::rng();
    for _ in 0..count {
        let out = Vec2::from_angle(rng.random_range(0.0..TAU));
        let velocity = Vec3::new(out.x, rng.random_range(0.3..0.9), out.y)
            * (top_speed * rng.random_range(0.35..1.0));
        commands.spawn((
            Spark { age: 0.0, velocity },
            Mesh3d(assets.mesh.clone()),
            MeshMaterial3d(assets.material.clone()),
            NotShadowCaster,
            Transform::from_translation(at).with_rotation(pointing(velocity)),
            DespawnOnExit(PHASE),
        ));
    }
}

fn smoke_on_hard_bump(bumped: On<CarsBumped>, mut bursts: Bursts) {
    let Some(hardness) = hardness(bumped.impact, SPARKS_FROM) else {
        return;
    };
    if hardness <= 0.3 {
        return;
    }
    let at = to_world(bumped.position, SPARK_HEIGHT + 0.05);
    bursts.puffs(
        at,
        Color::srgba(0.82, 0.82, 0.86, 0.55),
        PuffBurst {
            count: 3 + (hardness * 4.0) as usize,
            speed: 1.6 + hardness * 1.4,
            spread_y: 1.2,
            drag: 2.8,
            lift: 0.9,
            scale: (0.18, 0.65),
            lasts: 0.48,
        },
    );
}

/// Turns a spark, which is long along `x`, the way it flies.
fn pointing(velocity: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::X, velocity.normalize_or(Vec3::X))
}

fn shake_in_own_bump(
    bumped: On<CarsBumped>,
    own: Query<&Car, With<InputMarker<RacingInput>>>,
    mut impact: ResMut<Impact>,
) {
    let in_it = own.iter().any(|car| bumped.drivers.contains(&car.owner));
    if let (true, Some(shake)) = (in_it, bump_shake(bumped.impact)) {
        impact.shake(shake);
    }
}

fn animate_sparks(
    time: Res<Time>,
    mut sparks: Query<(Entity, &mut Spark, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut spark, mut transform) in &mut sparks {
        spark.age += dt;
        if spark.age >= SPARK_SECONDS {
            commands.entity(entity).despawn();
            continue;
        }
        spark.velocity.y -= GRAVITY * dt;
        transform.translation += spark.velocity * dt;
        if transform.translation.y < 0.03 {
            // Skips off the road.
            transform.translation.y = 0.03;
            spark.velocity.y = spark.velocity.y.abs() * 0.4;
        }
        transform.rotation = pointing(spark.velocity);
        transform.scale = Vec3::splat(1.0 - (spark.age / SPARK_SECONDS).powi(2));
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{SHAKE_FROM, bump_shake, shake_in_own_bump};
    use crate::minigames::impact::Impact;
    use crate::minigames::racing::RacingInput;
    use crate::minigames::racing::bumps::CarsBumped;
    use crate::minigames::racing::car::Car;
    use crate::minigames::racing::config::MAX_SPEED;

    #[test]
    fn only_hard_bumps_shake_and_harder_ones_more() {
        assert_eq!(bump_shake(SHAKE_FROM - 1.0), None);
        let softest = bump_shake(SHAKE_FROM).unwrap();
        let hard = bump_shake(MAX_SPEED).unwrap();
        let hardest = bump_shake(2.0 * MAX_SPEED).unwrap();
        assert!(0.0 < softest && softest < hard && hard < hardest && hardest < 1.0);
        assert_eq!(bump_shake(10.0 * MAX_SPEED), Some(hardest));
    }

    #[test]
    fn only_bumps_your_car_is_in_shake_your_camera() {
        let [you, bo, cy] = [1, 2, 3].map(PeerId::Netcode);
        let mut world = World::new();
        world.init_resource::<Impact>();
        world.add_observer(shake_in_own_bump);
        world.spawn((
            Car {
                owner: you,
                name: "Ada".into(),
                color: 0,
            },
            InputMarker::<RacingInput>::default(),
        ));
        let mut bump = |drivers| {
            world.trigger(CarsBumped {
                impact: MAX_SPEED,
                position: Vec2::ZERO,
                drivers,
            });
            *world.resource::<Impact>()
        };
        assert_eq!(bump([bo, cy]), Impact::default());
        assert_ne!(bump([bo, you]), Impact::default());
    }
}
