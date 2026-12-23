//! Arena geometry meshes, battlements, flickering wall braziers, rotating weapon racks, and the
//! sudden-death glowing fire ring.

use bevy::prelude::*;

use super::weapons::{shield_glb_path, shield_model, weapon_glb_path, weapon_model};
use crate::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh};
use crate::minigames::lighting::brighter;
use crate::minigames::melee::PHASE;
use crate::minigames::melee::arena::{ArenaId, BlockKind, PickupOffer, Ramp, RampDirection};
use crate::minigames::melee::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};
use crate::minigames::melee::pickups::WeaponRack;
use crate::minigames::melee::zone::FireRing;

const STONE: Color = Color::srgb(0.46, 0.44, 0.42);
const DARK_STONE: Color = Color::srgb(0.32, 0.30, 0.29);
const SAND: Color = Color::srgb(0.74, 0.62, 0.42);
const WOOD: Color = Color::srgb(0.36, 0.23, 0.13);

#[derive(Component)]
struct ArenaVisual;

#[derive(Component)]
struct BrazierFlame {
    phase: f32,
    base_scale: f32,
}

#[derive(Component)]
struct RackDisplay {
    spot_index: u8,
    shown: Option<PickupOffer>,
    item_entity: Option<Entity>,
}

#[derive(Component)]
struct FireRingVisual;

pub(super) struct ArenaVisualsPlugin;

impl Plugin for ArenaVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                spawn_arena_visuals,
                flicker_braziers,
                sync_weapon_racks,
                sync_fire_ring,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_arena_visuals(
    arena: Option<Single<&ArenaId, Added<ArenaId>>>,
    existing: Query<Entity, With<ArenaVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(arena) = arena else {
        return;
    };
    for e in &existing {
        commands.entity(e).despawn();
    }
    let layout = arena.layout();
    let floor_mat = materials.add(StandardMaterial {
        base_color: if layout.sand_floor { SAND } else { STONE },
        perceptual_roughness: 0.92,
        ..default()
    });
    let wall_mat = materials.add(StandardMaterial {
        base_color: DARK_STONE,
        perceptual_roughness: 0.88,
        ..default()
    });
    let platform_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.55, 0.52, 0.48),
        perceptual_roughness: 0.82,
        ..default()
    });
    let wood_mat = materials.add(StandardMaterial {
        base_color: WOOD,
        perceptual_roughness: 0.80,
        ..default()
    });
    let flame_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgb(1.0, 0.55, 0.14), 3.4),
        unlit: true,
        ..default()
    });

    for block in layout.blocks() {
        let size = block.size();
        let mat = match block.kind {
            BlockKind::Floor => floor_mat.clone(),
            BlockKind::Wall | BlockKind::Cover => wall_mat.clone(),
            BlockKind::Platform => platform_mat.clone(),
        };
        commands.spawn((
            ArenaVisual,
            DespawnOnExit(PHASE),
            Mesh3d(meshes.add(Cuboid::from_size(size))),
            MeshMaterial3d(mat),
            Transform::from_translation(block.center()),
        ));
    }

    // Battlement merlons along the top of outer walls.
    let merlon_mesh = meshes.add(Cuboid::new(1.4, 0.85, 1.0));
    for i in (-14..=14).step_by(4) {
        for z in [-ARENA_HALF_Z - 0.5, ARENA_HALF_Z + 0.5] {
            commands.spawn((
                ArenaVisual,
                DespawnOnExit(PHASE),
                Mesh3d(merlon_mesh.clone()),
                MeshMaterial3d(wall_mat.clone()),
                Transform::from_xyz(i as f32, WALL_HEIGHT + 0.425, z),
            ));
        }
        for x in [-ARENA_HALF_X - 0.5, ARENA_HALF_X + 0.5] {
            commands.spawn((
                ArenaVisual,
                DespawnOnExit(PHASE),
                Mesh3d(merlon_mesh.clone()),
                MeshMaterial3d(wall_mat.clone()),
                Transform::from_xyz(x, WALL_HEIGHT + 0.425, i as f32)
                    .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)),
            ));
        }
    }

    // Ramps.
    for &ramp in layout.ramps {
        commands.spawn((
            ArenaVisual,
            DespawnOnExit(PHASE),
            Mesh3d(meshes.add(ramp_mesh(ramp))),
            MeshMaterial3d(platform_mat.clone()),
            Transform::IDENTITY,
        ));
    }

    // Corner braziers with blooming flames.
    let bowl_mesh = meshes.add(Cylinder::new(0.45, 0.35).mesh().resolution(10));
    let flame_mesh = meshes.add(Cone::new(0.28, 0.72).mesh().resolution(8));
    for (idx, (cx, cz)) in [(-13.5, -13.5), (13.5, -13.5), (-13.5, 13.5), (13.5, 13.5)]
        .into_iter()
        .enumerate()
    {
        commands.spawn((
            ArenaVisual,
            DespawnOnExit(PHASE),
            Mesh3d(meshes.add(Cylinder::new(0.14, 1.4).mesh().resolution(8))),
            MeshMaterial3d(wall_mat.clone()),
            Transform::from_xyz(cx, 0.7, cz),
        ));
        commands.spawn((
            ArenaVisual,
            DespawnOnExit(PHASE),
            Mesh3d(bowl_mesh.clone()),
            MeshMaterial3d(wall_mat.clone()),
            Transform::from_xyz(cx, 1.45, cz),
        ));
        commands.spawn((
            ArenaVisual,
            BrazierFlame {
                phase: idx as f32 * 1.7,
                base_scale: 1.0,
            },
            DespawnOnExit(PHASE),
            Mesh3d(flame_mesh.clone()),
            MeshMaterial3d(flame_mat.clone()),
            Transform::from_xyz(cx, 1.95, cz),
        ));
        commands.spawn((
            ArenaVisual,
            DespawnOnExit(PHASE),
            PointLight {
                color: Color::srgb(1.0, 0.65, 0.28),
                intensity: 35_000.0,
                range: 14.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_xyz(cx, 2.2, cz),
        ));
    }

    // Wooden stands for weapon racks.
    let stand_mesh = meshes.add(Cuboid::new(0.75, 0.45, 0.75));
    for (index, &(spot, _)) in layout.pickup_spots.iter().enumerate() {
        commands.spawn((
            ArenaVisual,
            RackDisplay {
                spot_index: index as u8,
                shown: None,
                item_entity: None,
            },
            DespawnOnExit(PHASE),
            Mesh3d(stand_mesh.clone()),
            MeshMaterial3d(wood_mat.clone()),
            Transform::from_translation(spot + Vec3::Y * 0.225),
        ));
    }

    // Sudden-death fire ring wall (hidden until active).
    commands.spawn((
        ArenaVisual,
        FireRingVisual,
        DespawnOnExit(PHASE),
        Mesh3d(meshes.add(Cylinder::new(1.0, 5.5).mesh().resolution(48).without_caps())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: brighter(Color::srgba(1.0, 0.36, 0.08, 0.38), 2.8),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        })),
        Transform::from_xyz(0.0, 2.75, 0.0),
        Visibility::Hidden,
    ));
}

fn ramp_mesh(ramp: Ramp) -> Mesh {
    let Vec3 {
        x: x0,
        y: y0,
        z: z0,
    } = ramp.min;
    let Vec3 {
        x: x1,
        y: y1,
        z: z1,
    } = ramp.max;
    let (a, b, c, d, e, f) = match ramp.rise {
        RampDirection::PosX => (
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y0, z1),
            Vec3::new(x0, y0, z1),
            Vec3::new(x1, y1, z0),
            Vec3::new(x1, y1, z1),
        ),
        RampDirection::NegX => (
            Vec3::new(x1, y0, z1),
            Vec3::new(x0, y0, z1),
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x0, y1, z1),
            Vec3::new(x0, y1, z0),
        ),
        RampDirection::PosZ => (
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y0, z1),
            Vec3::new(x0, y0, z1),
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y1, z1),
            Vec3::new(x0, y1, z1),
        ),
        RampDirection::NegZ => (
            Vec3::new(x0, y0, z1),
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y0, z1),
            Vec3::new(x0, y1, z0),
            Vec3::new(x1, y1, z0),
        ),
    };
    let tris = [
        // Sloped top.
        (a, f, e),
        (a, d, f),
        // High vertical face.
        (b, e, f),
        (b, f, c),
        // Side triangles.
        (a, e, b),
        (d, c, f),
    ];
    let mut positions = Vec::with_capacity(tris.len() * 3);
    let mut normals = Vec::with_capacity(tris.len() * 3);
    for (p0, p1, p2) in tris {
        let n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
        positions.extend([p0, p1, p2]);
        normals.extend([n, n, n]);
    }
    Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
}

fn flicker_braziers(time: Res<Time>, mut flames: Query<(&BrazierFlame, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (flame, mut tf) in &mut flames {
        let wobble = 1.0
            + 0.14 * (t * 11.0 + flame.phase).sin()
            + 0.08 * (t * 19.0 + flame.phase * 2.1).cos();
        tf.scale = Vec3::new(1.0, flame.base_scale * wobble, 1.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_weapon_racks(
    assets: Res<AssetServer>,
    time: Res<Time>,
    racks: Query<&WeaponRack>,
    mut displays: Query<(Entity, &mut RackDisplay)>,
    mut transforms: Query<&mut Transform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let t = time.elapsed_secs();
    for (display_entity, mut display) in &mut displays {
        let Some(rack) = racks.iter().find(|r| r.spot_index == display.spot_index) else {
            continue;
        };
        if display.shown != rack.item {
            if let Some(old) = display.item_entity.take() {
                commands.entity(old).despawn();
            }
            display.shown = rack.item;
            if let Some(offer) = rack.item {
                let (glb_path, tint_color) = match offer {
                    PickupOffer::Weapon(w) => (weapon_glb_path(w), Color::WHITE),
                    PickupOffer::Shield(s) => (shield_glb_path(s), Color::srgb(0.75, 0.25, 0.20)),
                };
                let mat = materials.add(StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 0.35,
                    metallic: 0.45,
                    ..default()
                });
                let item_e = commands
                    .spawn((
                        Transform::from_xyz(0.0, 0.72, 0.0),
                        Visibility::default(),
                        DespawnOnExit(PHASE),
                    ))
                    .id();
                attach_glb_or_mesh(
                    &mut commands,
                    &assets,
                    item_e,
                    glb_path,
                    TeamColorTint {
                        color: tint_color,
                        no_shadow: false,
                    },
                    || match offer {
                        PickupOffer::Weapon(w) => meshes.add(weapon_model(w).build()),
                        PickupOffer::Shield(s) => meshes.add(shield_model(s, tint_color).build()),
                    },
                    mat,
                );
                commands.entity(display_entity).add_child(item_e);
                display.item_entity = Some(item_e);
            }
        }
        if let Some(item_e) = display.item_entity
            && let Ok(mut tf) = transforms.get_mut(item_e)
        {
            tf.translation.y = 0.72 + (t * 2.2 + f32::from(display.spot_index)).sin() * 0.08;
            tf.rotation = Quat::from_rotation_y(t * 1.1 + f32::from(display.spot_index));
        }
    }
}

fn sync_fire_ring(
    ring: Option<Single<&FireRing>>,
    mut visual: Single<(&mut Transform, &mut Visibility), With<FireRingVisual>>,
) {
    let Some(ring) = ring else {
        *visual.1 = Visibility::Hidden;
        return;
    };
    if ring.active {
        *visual.1 = Visibility::Visible;
        visual.0.scale = Vec3::new(ring.radius, 1.0, ring.radius);
    } else {
        *visual.1 = Visibility::Hidden;
    }
}
