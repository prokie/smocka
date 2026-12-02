//! Local-only 3D visuals for 3D Shooter: first-person camera and gun, cursor grab, lighting, sky,
//! arena meshes, opponent capsules with visors, and floating name tags.

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::{Position, Rotation};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::PHASE;
use super::arena::{ArenaLayout, BlockKind, COURTYARD, Ramp};
use super::body::Shooter;
use super::config::{EYE_HEIGHT, PLAYER_CAPSULE_LENGTH, PLAYER_HEIGHT, PLAYER_RADIUS};
use super::shooter_input::{LookAngles, ShooterInput};
use crate::camera::{GameplayCamera, gameplay_camera_3d};
use crate::menu::MenuOverlay;
use crate::players::{local_peer_id, player_color};

const SKY_COLOR: Color = Color::srgb(0.50, 0.76, 0.95);
const FLOOR_COLOR: Color = Color::srgb(0.76, 0.79, 0.82);
const WALL_COLOR: Color = Color::srgb(0.47, 0.52, 0.59);
const COVER_COLOR: Color = Color::srgb(0.84, 0.56, 0.24);
const PLATFORM_COLOR: Color = Color::srgb(0.36, 0.62, 0.54);
const RAMP_COLOR: Color = Color::srgb(0.44, 0.70, 0.61);
const VISOR_COLOR: Color = Color::srgb(0.11, 0.14, 0.20);
const GUN_COLOR: Color = Color::srgb(0.18, 0.20, 0.24);

const AMBIENT_BRIGHTNESS: f32 = 350.0;
const SUN_ILLUMINANCE: f32 = 12_000.0;
/// Offset from the capsule centre to the player's eye level.
const EYE_OFFSET_Y: f32 = EYE_HEIGHT - PLAYER_HEIGHT * 0.5;
/// Height above a player's capsule centre where their floating name tag is anchored.
const NAME_TAG_HEIGHT: f32 = PLAYER_HEIGHT * 0.5 + 0.35;

/// Marker on opponent [`Shooter`] entities once their 3D capsule mesh and visor have been attached.
#[derive(Component)]
struct ShooterVisual;

/// Floating UI name tag tracking a remote [`Shooter`] entity.
#[derive(Component)]
struct NameTag {
    target: Entity,
}

/// Spawns the 3D camera, directional sun with shadows, ambient light, arena meshes, opponent
/// capsules, and manages cursor grab while in [`PHASE`]. Kept separate from
/// [`Shooter3dPlugin`](super::Shooter3dPlugin) so headless tests never touch rendering or windows.
pub struct Shooter3dVisualsPlugin;

impl Plugin for Shooter3dVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_arena_visuals);
        app.add_systems(OnExit(PHASE), release_cursor);
        app.add_systems(
            Update,
            (sync_cursor_grab, attach_opponent_visuals).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_local_player_camera
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            update_name_tags
                .after(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Grab the cursor while actively playing in a focused window with no overlay menu open; release
/// it immediately on Esc/menu, focus loss, or leaving the phase.
fn sync_cursor_grab(
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    let should_grab = window.focused && overlays.is_empty();
    let target_mode = if should_grab {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    let target_visible = !should_grab;
    if cursor.grab_mode != target_mode {
        cursor.grab_mode = target_mode;
    }
    if cursor.visible != target_visible {
        cursor.visible = target_visible;
    }
}

fn release_cursor(mut cursor: Option<Single<&mut CursorOptions, With<PrimaryWindow>>>) {
    if let Some(ref mut cursor) = cursor {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

fn spawn_arena_visuals(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let eye = COURTYARD.spawns[0] + Vec3::Y * EYE_HEIGHT;
    let look_at = Vec3::new(0.0, 1.2, 0.0);
    let gun_mesh = meshes.add(Cuboid::new(0.10, 0.12, 0.44));
    let gun_material = materials.add(StandardMaterial {
        base_color: GUN_COLOR,
        perceptual_roughness: 0.45,
        metallic: 0.2,
        ..default()
    });

    commands
        .spawn((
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
        ))
        .with_children(|camera| {
            // Simple first-person paint marker box held on the right side of the view.
            camera.spawn((
                Mesh3d(gun_mesh),
                MeshMaterial3d(gun_material),
                Transform::from_xyz(0.26, -0.22, -0.46),
            ));
        });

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

type LocalPlayerTransform<'w, 's> =
    Single<'w, 's, &'static Transform, (With<InputMarker<ShooterInput>>, Without<GameplayCamera>)>;

type ReadyOpponents<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Shooter),
    (With<Position>, With<Rotation>, Without<ShooterVisual>),
>;

/// Keep the first-person camera pinned to the local player's smoothed eye position, oriented by the
/// instant local [`LookAngles`] so rollback corrections never jerk the view.
fn follow_local_player_camera(
    look: Res<LookAngles>,
    local_player: Option<LocalPlayerTransform>,
    mut camera: Option<Single<&mut Transform, With<GameplayCamera>>>,
) {
    let (Some(player), Some(camera)) = (local_player, camera.as_deref_mut()) else {
        return;
    };
    camera.translation = player.translation + Vec3::Y * EYE_OFFSET_Y;
    if look.initialized {
        camera.rotation = look.rotation();
    }
}

/// Attach a coloured capsule, visor and floating name tag to every remote [`Shooter`] once both
/// `Position` and `Rotation` have arrived (avoiding a 1-frame flash at the origin on interpolated
/// peers). The local player's own body is not drawn.
fn attach_opponent_visuals(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    shooters: ReadyOpponents,
) {
    let local_owner = local_peer_id(&local_client);
    for (entity, shooter) in &shooters {
        if Some(shooter.owner) == local_owner {
            continue;
        }
        let body_color = player_color(shooter.color);
        let body_mesh = meshes.add(Capsule3d::new(PLAYER_RADIUS, PLAYER_CAPSULE_LENGTH));
        let body_mat = materials.add(StandardMaterial {
            base_color: body_color,
            perceptual_roughness: 0.6,
            ..default()
        });
        let visor_mesh = meshes.add(Cuboid::new(0.50, 0.16, 0.18));
        let visor_mat = materials.add(StandardMaterial {
            base_color: VISOR_COLOR,
            perceptual_roughness: 0.25,
            ..default()
        });

        commands
            .entity(entity)
            .insert((
                ShooterVisual,
                Mesh3d(body_mesh),
                MeshMaterial3d(body_mat),
                Visibility::default(),
            ))
            .with_children(|body| {
                // Visor on the `-Z` face (matching yaw = 0 forward).
                body.spawn((
                    Mesh3d(visor_mesh),
                    MeshMaterial3d(visor_mat),
                    Transform::from_xyz(0.0, EYE_OFFSET_Y, -(PLAYER_RADIUS * 0.82)),
                ));
            });

        commands.spawn((
            NameTag { target: entity },
            Text::new(shooter.name.clone()),
            TextFont::from_font_size(14.0),
            TextColor(Color::WHITE),
            BackgroundColor(Color::srgba(0.08, 0.10, 0.14, 0.65)),
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(px(6), px(2)),
                ..default()
            },
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
    }
}

/// Project each opponent's head position into screen coordinates for its floating [`NameTag`],
/// hiding it when behind the camera and despawning it once the opponent leaves.
fn update_name_tags(
    mut commands: Commands,
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    targets: Query<&GlobalTransform, With<Shooter>>,
    mut tags: Query<(Entity, &NameTag, &mut Node, &mut Visibility)>,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, camera_transform) = *camera;
    for (tag_entity, tag, mut node, mut visibility) in &mut tags {
        let Ok(target_transform) = targets.get(tag.target) else {
            commands.entity(tag_entity).despawn();
            continue;
        };
        let head = target_transform.translation() + Vec3::Y * NAME_TAG_HEIGHT;
        match camera.world_to_viewport(camera_transform, head) {
            Ok(screen_pos) => {
                node.left = px(screen_pos.x - 32.0);
                node.top = px(screen_pos.y - 12.0);
                *visibility = Visibility::Visible;
            }
            Err(_) => {
                *visibility = Visibility::Hidden;
            }
        }
    }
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
