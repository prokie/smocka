//! Local-only 3D visuals for 3D Shooter: camera, lighting, sky and arena meshes.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::PHASE;
use super::arena::{ArenaLayout, BlockKind, COURTYARD, Ramp};
use super::config::EYE_HEIGHT;
use crate::camera::gameplay_camera_3d;

const SKY_COLOR: Color = Color::srgb(0.50, 0.76, 0.95);
const FLOOR_COLOR: Color = Color::srgb(0.76, 0.79, 0.82);
const WALL_COLOR: Color = Color::srgb(0.47, 0.52, 0.59);
const COVER_COLOR: Color = Color::srgb(0.84, 0.56, 0.24);
const PLATFORM_COLOR: Color = Color::srgb(0.36, 0.62, 0.54);
const RAMP_COLOR: Color = Color::srgb(0.44, 0.70, 0.61);

const AMBIENT_BRIGHTNESS: f32 = 350.0;
const SUN_ILLUMINANCE: f32 = 12_000.0;

/// Spawns the 3D camera, directional sun with shadows, ambient light, and arena meshes while in
/// [`PHASE`]. Kept separate from [`Shooter3dPlugin`](super::Shooter3dPlugin) so headless tests
/// never touch rendering or windows.
pub struct Shooter3dVisualsPlugin;

impl Plugin for Shooter3dVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_arena_visuals);
    }
}

fn spawn_arena_visuals(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let eye = COURTYARD.spawns[0] + Vec3::Y * EYE_HEIGHT;
    let look_at = Vec3::new(0.0, 1.2, 0.0);
    commands.spawn((
        gameplay_camera_3d(PHASE),
        Camera {
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        AmbientLight {
            color: Color::WHITE,
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        Transform::from_translation(eye).looking_at(look_at, Vec3::Y),
    ));

    // Sun angled across the arena so cover blocks, platforms and ramps cast clear shadows.
    commands.spawn((
        DirectionalLight {
            illuminance: SUN_ILLUMINANCE,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(14.0, 22.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        DespawnOnExit(PHASE),
    ));

    spawn_layout_meshes(&mut commands, &mut meshes, &mut materials, &COURTYARD);
}

fn spawn_layout_meshes(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    layout: &ArenaLayout,
) {
    let floor_mat = materials.add(StandardMaterial {
        base_color: FLOOR_COLOR,
        perceptual_roughness: 0.9,
        ..default()
    });
    let wall_mat = materials.add(StandardMaterial {
        base_color: WALL_COLOR,
        perceptual_roughness: 0.85,
        ..default()
    });
    let cover_mat = materials.add(StandardMaterial {
        base_color: COVER_COLOR,
        perceptual_roughness: 0.75,
        ..default()
    });
    let platform_mat = materials.add(StandardMaterial {
        base_color: PLATFORM_COLOR,
        perceptual_roughness: 0.8,
        ..default()
    });
    let ramp_mat = materials.add(StandardMaterial {
        base_color: RAMP_COLOR,
        perceptual_roughness: 0.8,
        ..default()
    });

    for &block in layout.blocks {
        let size = block.size();
        let material = match block.kind {
            BlockKind::Floor => floor_mat.clone(),
            BlockKind::Wall => wall_mat.clone(),
            BlockKind::Cover => cover_mat.clone(),
            BlockKind::Platform => platform_mat.clone(),
        };
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(size.x, size.y, size.z))),
            MeshMaterial3d(material),
            Transform::from_translation(block.center()),
            DespawnOnExit(PHASE),
        ));
    }

    for &ramp in layout.ramps {
        commands.spawn((
            Mesh3d(meshes.add(ramp_mesh(ramp))),
            MeshMaterial3d(ramp_mat.clone()),
            Transform::from_translation(ramp.center()),
            DespawnOnExit(PHASE),
        ));
    }
}

/// Builds a flat-shaded triangular prism [`Mesh`] from [`Ramp::local_vertices`] so the rendered
/// ramp matches its Avian3d convex hull vertex-for-vertex.
fn ramp_mesh(ramp: Ramp) -> Mesh {
    let v = ramp.local_vertices();
    let faces: [[usize; 3]; 8] = [
        // Sloped top (2 triangles)
        [0, 4, 5],
        [0, 5, 1],
        // Vertical back (2 triangles)
        [2, 3, 5],
        [2, 5, 4],
        // Flat bottom (2 triangles)
        [0, 1, 3],
        [0, 3, 2],
        // Side triangles
        [0, 2, 4],
        [1, 5, 3],
    ];

    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(faces.len() * 3);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(faces.len() * 3);
    let mut indices: Vec<u32> = Vec::with_capacity(faces.len() * 3);

    for [a, b, c] in faces {
        let pa = v[a];
        let pb = v[b];
        let pc = v[c];
        let normal = (pb - pa).cross(pc - pa).normalize();
        let base = positions.len() as u32;
        positions.push(pa.to_array());
        positions.push(pb.to_array());
        positions.push(pc.to_array());
        normals.push(normal.to_array());
        normals.push(normal.to_array());
        normals.push(normal.to_array());
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use bevy::prelude::*;

    use super::ramp_mesh;
    use crate::minigames::shooter3d::arena::{Ramp, RampDirection};

    #[test]
    fn ramp_mesh_has_outward_facing_normals_for_every_direction() {
        for rise in [
            RampDirection::PosX,
            RampDirection::NegX,
            RampDirection::PosZ,
            RampDirection::NegZ,
        ] {
            let ramp = Ramp::new(Vec3::new(-2.0, 0.0, -1.5), Vec3::new(2.0, 2.0, 1.5), rise);
            let centroid = ramp.local_vertices().into_iter().sum::<Vec3>() / 6.0;
            let mesh = ramp_mesh(ramp);
            let Some(VertexAttributeValues::Float32x3(positions)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("missing positions");
            };
            let Some(VertexAttributeValues::Float32x3(normals)) =
                mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
            else {
                panic!("missing normals");
            };
            for tri in 0..(positions.len() / 3) {
                let a = Vec3::from_array(positions[tri * 3]);
                let b = Vec3::from_array(positions[tri * 3 + 1]);
                let c = Vec3::from_array(positions[tri * 3 + 2]);
                let face_center = (a + b + c) / 3.0;
                let normal = Vec3::from_array(normals[tri * 3]);
                assert!(
                    normal.dot(face_center - centroid) > 0.0,
                    "{rise:?} triangle {tri} normal {normal} points inward"
                );
            }
        }
    }
}
