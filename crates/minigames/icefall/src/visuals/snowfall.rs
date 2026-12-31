//! Snow falling around the camera, wherever it goes: a box of flakes repeated in every direction,
//! which falls and starts over without anyone seeing the seam.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::FollowHero;
use super::sky::Storm;
use crate::PHASE;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::impact::ShakeCameras;

/// How large one box of flakes is, in metres, and how many are in it.
const BOX: f32 = 18.0;
const FLAKES: usize = 340;
/// How fast it falls and drifts, and how fast in a blizzard: from the lake into everyone's face.
const FALL: Vec3 = Vec3::new(0.85, -1.55, 0.35);
const DRIVEN: Vec3 = Vec3::new(5.0, -4.2, 13.0);
/// How large a box is of what a blizzard adds, in metres, and how many flakes are in it. They're
/// drawn out into streaks by how fast they go.
const STORM_BOX: f32 = 11.0;
const STORM_FLAKES: usize = 420;
const STREAK: f32 = 9.0;
/// Nearer than this to the middle of the view, flakes would be blobs.
const SIZE: std::ops::Range<f32> = 0.012..0.030;

/// One copy of a box, so many boxes away from the one the camera is in.
#[derive(Component)]
struct Flurry {
    index: Vec3,
    size: f32,
    /// Whether it's only there in a blizzard.
    stormy: bool,
}

/// How far the snow has come so far.
#[derive(Resource, Default)]
struct Drift(Vec3);

pub(super) struct SnowfallPlugin;

impl Plugin for SnowfallPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Drift>();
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

/// `count` six-cornered flakes strewn through a box from the origin to `within`, drawn out along
/// `streak`. Each is as see-through all over: with a softer rim, the ones seen from the side came
/// out as black dots.
fn flurry_mesh(count: usize, within: f32, streak: Vec3) -> Mesh {
    let mut rng = StdRng::seed_from_u64(0x5_0F7);
    let along = streak.normalize_or_zero();
    let (mut positions, mut normals, mut colors, mut indices) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for _ in 0..count {
        let at = Vec3::from_array([0; 3].map(|_| rng.random_range(0.0..within)));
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
            let out = turn * out.extend(0.0);
            positions.push(at + out + along * along.dot(out) * streak.length());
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
    let calm = meshes.add(flurry_mesh(FLAKES, BOX, Vec3::ZERO));
    let driven = DRIVEN.normalize() * STREAK;
    let storm = meshes.add(flurry_mesh(STORM_FLAKES, STORM_BOX, driven));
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
                for (mesh, size, stormy) in [(&calm, BOX, false), (&storm, STORM_BOX, true)] {
                    commands.spawn((
                        Flurry {
                            index: Vec3::new(x, y, z),
                            size,
                            stormy,
                        },
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(material.clone()),
                        Transform::default(),
                        Visibility::Inherited,
                        NotShadowCaster,
                        NoFrustumCulling,
                        DespawnOnExit(PHASE),
                    ));
                }
            }
        }
    }
}

/// Where the box with index zero is, `size` metres large, for eight of them to surround `camera`
/// however far the snow has come.
fn corner(camera: Vec3, drift: Vec3, size: f32) -> Vec3 {
    // Whole boxes make no difference, and small numbers stay exact.
    let drift = drift % size;
    let nearest = ((camera - drift) / size).round() * size;
    nearest + drift
}

fn fall(
    time: Res<Time>,
    storm: Res<Storm>,
    camera: Single<&Transform, (With<GameplayCamera>, Without<Flurry>)>,
    mut drift: ResMut<Drift>,
    mut boxes: Query<(&Flurry, &mut Transform, &mut Visibility)>,
) {
    drift.0 += FALL.lerp(DRIVEN, storm.0) * time.delta_secs();
    // Far enough for both boxes to be back where they were.
    drift.0 %= BOX * STORM_BOX;
    for (flurry, mut place, mut visibility) in &mut boxes {
        let shown = !flurry.stormy || storm.0 > 0.25;
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let corner = corner(camera.translation, drift.0, flurry.size);
        place.translation = corner + flurry.index * flurry.size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_snows_at_least_half_a_box_far_in_every_direction() {
        for secs in [0.0, 3.3, 71.9] {
            for (fall, size) in [(FALL, BOX), (DRIVEN, STORM_BOX)] {
                for camera in [Vec3::ZERO, Vec3::new(17.0, 6.0, -29.0)] {
                    let corner = corner(camera, fall * secs, size);
                    let (low, high) = (corner - Vec3::splat(size), corner + Vec3::splat(size));
                    let nearest = (camera - low).min(high - camera).min_element();
                    assert!(nearest >= size / 2.0 - 1e-3, "{nearest}");
                }
            }
        }
    }

    #[test]
    fn nothing_jumps_when_the_drift_starts_over() {
        for size in [BOX, STORM_BOX] {
            let camera = Vec3::new(2.0, 6.0, -1.0);
            let before = corner(camera, Vec3::splat(BOX * STORM_BOX - 0.001), size);
            let after = corner(camera, Vec3::ZERO, size);
            let moved = (before - after) / size;
            assert!(
                (moved - moved.round()).abs().max_element() < 1e-3,
                "{moved}"
            );
        }
    }
}
