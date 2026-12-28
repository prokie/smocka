//! The avalanche: a wall of tumbling snow right across the mountain, with its front exactly where
//! the simulation has it, and clouds of powder over it.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::{FollowSkiers, Run};
use crate::minigames::impact::unfrozen;
use crate::minigames::skiing::PHASE;

/// How far to each side of the run it reaches, in metres.
const HALF_WIDTH: f32 = 34.0;
/// How many balls of snow it's made of, and how far back from its front they go.
const BALLS: usize = 300;
const DEEP: f32 = 30.0;
/// How many clouds there are over it.
const CLOUDS: usize = 46;
/// How far behind the front everything stays, so it never seems to touch someone it hasn't.
const BEHIND_FRONT: f32 = 1.2;
/// How near the camera any of it can be.
const KEEP_FROM_CAMERA: f32 = 1.5;
/// It can't be seen from further than this.
const VISIBLE_FROM: f32 = 420.0;

const SNOW: Color = Color::srgb(0.93, 0.95, 1.0);
const CLOUD: Color = Color::srgba(0.95, 0.97, 1.0, 0.34);

/// One ball of snow, or a cloud, in the avalanche.
#[derive(Component)]
struct Tumbling {
    /// From the middle of the run.
    offset: f32,
    /// Behind the front.
    back: f32,
    size: f32,
    /// How high it is over the snow, and how much it bounces.
    up: f32,
    bounce: f32,
    /// Where in its bounce it starts, and how quick it is.
    shift: f32,
    pace: f32,
}

/// Draws the avalanche.
pub(super) struct AvalanchePlugin;

impl Plugin for AvalanchePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), build_avalanche);
        app.add_systems(
            PostUpdate,
            move_avalanche.in_set(FollowSkiers).run_if(unfrozen),
        );
    }
}

/// The balls and clouds of snow it's made of.
pub(super) fn ball() -> Mesh {
    Sphere::new(1.0).mesh().uv(18, 12)
}

pub(super) fn ball_material() -> StandardMaterial {
    StandardMaterial {
        base_color: SNOW,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        emissive: SNOW.to_linear() * 0.12,
        ..default()
    }
}

pub(super) fn cloud_material() -> StandardMaterial {
    StandardMaterial {
        base_color: CLOUD,
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        emissive: SNOW.to_linear() * 0.2,
        ..default()
    }
}

fn build_avalanche(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let ball = meshes.add(ball());
    let snow = materials.add(ball_material());
    let cloud = materials.add(cloud_material());
    let mut rng = rand::rng();
    for index in 0..BALLS + CLOUDS {
        let is_cloud = index >= BALLS;
        // Low at the front, piling up behind it.
        let back: f32 = rng.random_range(0.0_f32..1.0).powf(1.4) * DEEP;
        let pile = (back / 9.0).min(1.0);
        let (size, up) = if is_cloud {
            let size = rng.random_range(3.0..6.0);
            (size, rng.random_range(2.0..5.0) + pile * 5.0)
        } else {
            let size = rng.random_range(0.5..1.3) + pile * rng.random_range(0.4..1.9);
            (size, size * 0.4 + pile * rng.random_range(0.0..4.5))
        };
        let tumbling = Tumbling {
            offset: rng.random_range(-HALF_WIDTH..HALF_WIDTH),
            back: back + size + if is_cloud { 1.5 } else { 0.0 },
            size,
            up,
            bounce: if is_cloud { 0.5 } else { 0.35 + 0.5 * pile },
            shift: rng.random_range(0.0..TAU),
            pace: rng.random_range(3.0..6.5) * if is_cloud { 0.3 } else { 1.0 },
        };
        let material = if is_cloud { &cloud } else { &snow };
        let mut spawned = commands.spawn((
            tumbling,
            Mesh3d(ball.clone()),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
        if is_cloud {
            spawned.insert(NotShadowCaster);
        }
    }
}

fn move_avalanche(
    time: Res<Time>,
    run: Run,
    camera: Single<&Transform, (With<Camera3d>, Without<Tumbling>)>,
    mut balls: Query<(&Tumbling, &mut Transform, &mut Visibility)>,
) {
    let front = run.avalanche_front().zip(run.course());
    let near = front.filter(|(front, _)| (-camera.translation.z - front).abs() < VISIBLE_FROM);
    let now = time.elapsed_secs();
    for (ball, mut transform, mut visibility) in &mut balls {
        let Some((front, course)) = near else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let down = front - BEHIND_FRONT - ball.back;
        let x = course.middle(down) + ball.offset;
        let turn = now * ball.pace + ball.shift;
        let up = ball.up + ball.bounce * turn.sin();
        *transform = Transform {
            translation: Vec3::new(x, course.snow(x, down) + up, -down),
            // Rolls down the slope.
            rotation: Quat::from_rotation_x(-turn) * Quat::from_rotation_y(ball.shift),
            scale: Vec3::splat(ball.size * (1.0 + 0.08 * (turn * 1.7).sin())),
        };
        // The camera mustn't end up inside one, where it'd see nothing.
        let away = transform.translation.distance(camera.translation) - ball.size;
        visibility.set_if_neq(if away > KEEP_FROM_CAMERA {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}
