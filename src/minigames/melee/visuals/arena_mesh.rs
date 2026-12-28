//! Arena geometry meshes, battlements, pillars, banners, flickering wall braziers, rotating weapon
//! racks, and the sudden-death glowing fire ring.

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::{Client, Connected, LocalId};

use super::weapons::{shield_glb_path, shield_model, weapon_glb_path, weapon_model};
use crate::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh, load_glb_scene};
use crate::minigames::lighting::brighter;
use crate::minigames::melee::PHASE;
use crate::minigames::melee::arena::{ArenaId, BlockKind, PickupOffer, Ramp, RampDirection};
use crate::minigames::melee::body::{Fighter, FighterState, Health};
use crate::minigames::melee::config::{ARENA_HALF_X, ARENA_HALF_Z, WALL_HEIGHT};
use crate::minigames::melee::pickups::{WeaponRack, find_nearby_rack};
use crate::minigames::melee::spectate::Watched;
use crate::minigames::melee::zone::FireRing;
use crate::minigames::outline::MeshOutline;
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::teams::Team;
use crate::minigames::wind_sway::{WindSway, WindSwayTarget};
use crate::players::local_peer_id;

const BRAZIER_GLB: &str = "minigames/melee/brazier.glb";
const WEAPON_RACK_GLB: &str = "minigames/melee/weapon_rack.glb";
const BANNER_GLB: &str = "minigames/melee/banner.glb";
const PILLAR_GLB: &str = "minigames/melee/pillar.glb";

/// The size of the block `pillar.glb` fills. It's stretched to each block of cover.
const PILLAR_SIZE: Vec3 = Vec3::new(2.0, 4.2, 2.0);
/// How high up the walls the banners hang from, and where: along the walls at each team's end, and
/// along the side walls from the middle.
const BANNER_HEIGHT: f32 = 4.3;
const BANNERS_AT_END: [f32; 3] = [-6.0, 0.0, 6.0];
const BANNERS_AT_SIDE: f32 = 9.5;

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

#[allow(clippy::too_many_arguments)]
fn spawn_arena_visuals(
    arena: Option<Single<&ArenaId, Added<ArenaId>>>,
    assets: Res<AssetServer>,
    existing: Query<Entity, With<ArenaVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut commands: Commands,
) {
    let Some(arena) = arena else {
        return;
    };
    for e in &existing {
        commands.entity(e).despawn();
    }
    let layout = arena.layout();
    let floor_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color: if layout.sand_floor { SAND } else { STONE },
            perceptual_roughness: 0.92,
            ..default()
        },
        extension: if layout.sand_floor {
            SurfaceGrain::sand()
        } else {
            SurfaceGrain::stone()
        },
    });
    let wall_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color: DARK_STONE,
            perceptual_roughness: 0.88,
            ..default()
        },
        extension: SurfaceGrain::wall(),
    });
    let platform_mat = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(0.55, 0.52, 0.48),
            perceptual_roughness: 0.82,
            ..default()
        },
        extension: SurfaceGrain::stone(),
    });
    let flame_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgb(1.0, 0.55, 0.14), 3.4),
        unlit: true,
        ..default()
    });

    let pillar_glb = load_glb_scene(&assets, PILLAR_GLB);
    for block in layout.blocks() {
        let size = block.size();
        if block.kind == BlockKind::Cover
            && let Some(scene) = &pillar_glb
        {
            commands.spawn((
                ArenaVisual,
                DespawnOnExit(PHASE),
                WorldAssetRoot(scene.clone()),
                Transform::from_translation(block.center().with_y(block.min.y))
                    .with_scale(size / PILLAR_SIZE),
            ));
            continue;
        }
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
                    .with_rotation(Quat::from_rotation_y(FRAC_PI_2)),
            ));
        }
    }

    if let Some(scene) = load_glb_scene(&assets, BANNER_GLB) {
        for (team, at) in banner_places() {
            commands.spawn((
                ArenaVisual,
                DespawnOnExit(PHASE),
                WorldAssetRoot(scene.clone()),
                TeamColorTint::new(team.color()),
                WindSwayTarget(WindSway::banner()),
                at,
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
    let brazier_glb = load_glb_scene(&assets, BRAZIER_GLB);
    let bowl_mesh = brazier_glb
        .is_none()
        .then(|| meshes.add(Cylinder::new(0.45, 0.35).mesh().resolution(10)));
    let flame_mesh = meshes.add(Cone::new(0.28, 0.72).mesh().resolution(8));
    for (idx, (cx, cz)) in [(-13.5, -13.5), (13.5, -13.5), (-13.5, 13.5), (13.5, 13.5)]
        .into_iter()
        .enumerate()
    {
        if let Some(scene) = &brazier_glb {
            commands.spawn((
                ArenaVisual,
                DespawnOnExit(PHASE),
                WorldAssetRoot(scene.clone()),
                Transform::from_xyz(cx, 0.0, cz),
            ));
        } else if let Some(bowl_mesh) = &bowl_mesh {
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
        }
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
    let rack_glb = load_glb_scene(&assets, WEAPON_RACK_GLB);
    let stand_fallback = rack_glb.is_none().then(|| {
        (
            meshes.add(Cuboid::new(0.75, 0.45, 0.75)),
            materials.add(StandardMaterial {
                base_color: WOOD,
                perceptual_roughness: 0.80,
                ..default()
            }),
        )
    });
    for (index, &(spot, _)) in layout.pickup_spots.iter().enumerate() {
        let mut stand = commands.spawn((
            ArenaVisual,
            RackDisplay {
                spot_index: index as u8,
                shown: None,
                item_entity: None,
            },
            DespawnOnExit(PHASE),
            Visibility::default(),
            Transform::from_translation(spot + Vec3::Y * 0.225),
        ));
        if let Some(scene) = &rack_glb {
            stand.insert(WorldAssetRoot(scene.clone()));
        } else if let Some((stand_mesh, wood_mat)) = &stand_fallback {
            stand.insert((Mesh3d(stand_mesh.clone()), MeshMaterial3d(wood_mat.clone())));
        }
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

/// Where banners hang on the outer walls, and whose: each team's on the half of the arena it starts
/// from, Blue's towards `-Z`. In a free-for-all they're only decoration.
fn banner_places() -> impl Iterator<Item = (Team, Transform)> {
    [(Team::Blue, -1.0), (Team::Red, 1.0)]
        .into_iter()
        .flat_map(|(team, end)| {
            // The model faces +Z.
            let facing_in = Quat::from_rotation_y(if end < 0.0 { 0.0 } else { PI });
            let along_end = BANNERS_AT_END.map(|x| {
                Transform::from_xyz(x, BANNER_HEIGHT, end * ARENA_HALF_Z).with_rotation(facing_in)
            });
            let along_sides = [-1.0, 1.0].map(|side| {
                Transform::from_xyz(side * ARENA_HALF_X, BANNER_HEIGHT, end * BANNERS_AT_SIDE)
                    .with_rotation(Quat::from_rotation_y(-side * FRAC_PI_2))
            });
            along_end
                .into_iter()
                .chain(along_sides)
                .map(move |at| (team, at))
        })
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
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<(&Fighter, &FighterState, &Health, &Transform), Without<RackDisplay>>,
    racks: Query<(Entity, &WeaponRack)>,
    mut displays: Query<(Entity, &mut RackDisplay)>,
    mut transforms: Query<&mut Transform, (Without<Fighter>, Without<RackDisplay>)>,
    mut outlines: Query<&mut MeshOutline>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let t = time.elapsed_secs();
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, _, h, _)| f.owner == you && h.is_alive())
    });
    let nearby_spot = fighters
        .iter()
        .find(|(f, _, h, _)| {
            h.is_alive() && watched.sees_through(f, Some(f.owner) == you, own_alive)
        })
        .and_then(|(_, state, _, tf)| {
            let (rack_e, _, _) = find_nearby_rack(tf.translation, state.yaw, racks.iter())?;
            racks.get(rack_e).ok().map(|(_, r)| r.spot_index)
        });

    for (display_entity, mut display) in &mut displays {
        let Some((_, rack)) = racks
            .iter()
            .find(|(_, r)| r.spot_index == display.spot_index)
        else {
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
                        MeshOutline::selection(brighter(Color::srgb(1.0, 0.86, 0.24), 1.8), 0.028)
                            .with_enabled(false),
                        DespawnOnExit(PHASE),
                    ))
                    .id();
                attach_glb_or_mesh(
                    &mut commands,
                    &assets,
                    item_e,
                    glb_path,
                    TeamColorTint::new(tint_color),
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
        if let Some(item_e) = display.item_entity {
            if let Ok(mut tf) = transforms.get_mut(item_e) {
                tf.translation.y = 0.72 + (t * 2.2 + f32::from(display.spot_index)).sin() * 0.08;
                tf.rotation = Quat::from_rotation_y(t * 1.1 + f32::from(display.spot_index));
            }
            if let Ok(mut outline) = outlines.get_mut(item_e) {
                let in_range = nearby_spot == Some(display.spot_index);
                if outline.enabled != in_range {
                    outline.enabled = in_range;
                }
            }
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

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{PILLAR_SIZE, banner_places};
    use crate::minigames::melee::arena::{ArenaId, BlockKind};
    use crate::minigames::melee::config::{ARENA_HALF_X, ARENA_HALF_Z};
    use crate::minigames::teams::Team;

    #[test]
    fn banners_hang_on_the_walls_and_face_into_the_arena() {
        for (team, at) in banner_places() {
            let on_wall = (at.translation.x.abs() - ARENA_HALF_X).abs() < 1e-3
                || (at.translation.z.abs() - ARENA_HALF_Z).abs() < 1e-3;
            assert!(on_wall, "{at:?}");
            let front = at.rotation * Vec3::Z;
            assert!(front.dot(at.translation.with_y(0.0)) < 0.0, "{at:?}");
            assert_eq!(team == Team::Blue, at.translation.z < 0.0);
        }
    }

    #[test]
    fn all_cover_is_shaped_like_a_pillar() {
        for arena in ArenaId::ALL {
            for block in arena.layout().blocks() {
                if block.kind == BlockKind::Cover {
                    // Close enough to the model's shape not to look squashed.
                    let stretched = block.size() / PILLAR_SIZE;
                    assert_eq!(stretched.x, stretched.z);
                    assert!(stretched.min_element() / stretched.max_element() > 0.7);
                }
            }
        }
    }
}
