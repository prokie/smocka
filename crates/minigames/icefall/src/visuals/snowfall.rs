//! Snow falling around the camera, wherever it goes: a box of flakes repeated in every direction,
//! which falls and starts over without anyone seeing the seam.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::FollowHero;
use crate::PHASE;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::impact::ShakeCameras;

/// How large one box of flakes is, in metres, and how many are in it.
const BOX: f32 = 18.0;
const FLAKES: usize = 340;
/// How fast it falls and drifts.
const FALL: Vec3 = Vec3::new(0.85, -1.55, 0.35);
/// Nearer than this to the middle of the view, flakes would be blobs.
const SIZE: std::ops::Range<f32> = 0.012..0.030;

/// One copy of the box, so many boxes away from the one the camera is in.
#[derive(Component)]
struct Flurry(Vec3);

pub(super) struct SnowfallPlugin;

impl Plugin for SnowfallPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), start_snowing);
        app.add_systems(
            PostUpdate,
            fall.after(FollowHero)
                .after(ShakeCameras)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Six-cornered flakes strewn through a box from the origin to [`BOX`]. Each is as see-through all
/// over: with a softer rim, the ones seen from the side came out as black dots.
fn flurry_mesh() -> Mesh {
    let mut rng = StdRng::seed_from_u64(0x5_0F7);
    let (mut positions, mut normals, mut colors, mut indices) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for _ in 0..FLAKES {
        let at = Vec3::from_array([0; 3].map(|_| rng.random_range(0.0..BOX)));
        let turn = Quat::from_euler(
            EulerRot::YXZ,
            rng.random_range(-3.1..3.1),
            rng.random_range(-0.9..0.9),
            rng.random_range(0.0..1.0),
        );
        let size = rng.random_range(SIZE);
        let first = positions.len() as u32;
        positions.push(at);
        for corner in 0..6 {
            let out = Vec2::from_angle(corner as f32 * std::f32::consts::TAU / 6.0) * size;
            positions.push(at + turn * out.extend(0.0));
            indices.extend([first, first + 1 + corner, first + 1 + (corner + 1) % 6]);
        }
        normals.extend([Vec3::Y; 7]);
        colors.extend([[1.0, 1.0, 1.0, 0.72]; 7]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

fn start_snowing(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mesh = meshes.add(flurry_mesh());
    let material = materials.add(StandardMaterial {
        base_color: Color::srgba(0.90, 0.95, 1.0, 0.85),
        unlit: true,
        cull_mode: None,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    for x in [-1.0, 0.0] {
        for y in [-1.0, 0.0] {
            for z in [-1.0, 0.0] {
                commands.spawn((
                    Flurry(Vec3::new(x, y, z)),
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::default(),
                    NotShadowCaster,
                    NoFrustumCulling,
                    DespawnOnExit(PHASE),
                ));
            }
        }
    }
}

/// Where the box with index zero is, for eight of them to surround `camera` at any time.
fn corner(camera: Vec3, now: f32) -> Vec3 {
    let drift = FALL * now;
    let nearest = ((camera - drift) / BOX).round() * BOX;
    nearest + drift
}

fn fall(
    time: Res<Time>,
    camera: Single<&Transform, (With<GameplayCamera>, Without<Flurry>)>,
    mut boxes: Query<(&Flurry, &mut Transform)>,
) {
    let corner = corner(camera.translation, time.elapsed_secs_wrapped());
    for (Flurry(index), mut place) in &mut boxes {
        place.translation = corner + *index * BOX;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_snows_at_least_half_a_box_far_in_every_direction() {
        for now in [0.0, 3.3, 71.9] {
            for camera in [Vec3::ZERO, Vec3::new(17.0, 6.0, -29.0)] {
                let corner = corner(camera, now);
                let (low, high) = (corner - Vec3::splat(BOX), corner + Vec3::splat(BOX));
                let nearest = (camera - low).min(high - camera).min_element();
                assert!(nearest >= BOX / 2.0 - 1e-3, "{nearest}");
            }
        }
    }
}
