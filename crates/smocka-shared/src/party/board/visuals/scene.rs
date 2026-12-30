//! Spawning the 3D party board scene and syncing dynamic board entities (tokens, dice, mines,
//! storm hazards, and the Battery Station waypoint).

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::*;

use super::super::{BoardMine, BoardPlayer, BoardState};
use super::hud::spawn_board_hud;
use super::models::{
    build_battery_model, build_branch_arrow_model, build_die_model, build_island_models,
    build_mine_model, build_token_model,
};
use super::{
    AMBIENT_BRIGHTNESS, AMBIENT_COLOR, BATTERY_CORE_COLOR, BATTERY_SOUND, BOMB_GLB, BONUS_SOUND,
    BRAZIER_FLAME_COLOR, BRAZIER_GLB, BoardActiveHalo, BoardBatteryStation, BoardBatteryWaypoint,
    BoardBranchArrow, BoardBranchHighlight, BoardBrazierFlame, BoardCamera, BoardDie,
    BoardHazardVisual, BoardMaterials, BoardMineVisual, BoardSounds, BoardToken, CAMERA_OFFSET,
    DAMAGE_SOUND, FILL_COLOR, FILL_FROM, FILL_ILLUMINANCE, GLOW, GOLD_COLOR, HOP_DURATION,
    ITEM_GAINED_SOUND, ITEM_USED_SOUND, KNOCKOUT_SOUND, LOSE_SOUND, PILLAR_GLB, ROCK_GLB,
    ROCK_SPOTS, ROLL_SOUND, RUNNER_GLB, SATURATION, SKY_COLOR, STEP_SOUND, STORM_HAZARD_COLOR,
    SUN_COLOR, SUN_FROM, SUN_ILLUMINANCE, SURROUNDINGS, TREE_GLB, TREE_SPOTS, TURN_SOUND,
    tile_world,
};
use crate::camera::gameplay_camera_3d;
use crate::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use crate::minigames::impact::ShakyCamera;
use crate::minigames::lighting::{arena_shadows, brighter, color_grading, fill_light, sunlight};
use crate::minigames::outline::MeshOutline;
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::water::{StylizedWater, StylizedWaterMaterial};
use crate::minigames::wind_sway::{WindSway, WindSwayTarget};
use crate::players::{local_peer_id, player_color};
use crate::session::SessionPhase;
use crate::ui::waypoints::{OffscreenWaypoint, spawn_waypoint};

pub(super) fn load_board_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(BoardSounds {
        roll: assets.load(ROLL_SOUND),
        step: assets.load(STEP_SOUND),
        bonus: assets.load(BONUS_SOUND),
        lose: assets.load(LOSE_SOUND),
        battery: assets.load(BATTERY_SOUND),
        turn: assets.load(TURN_SOUND),
        item_used: assets.load(ITEM_USED_SOUND),
        item_gained: assets.load(ITEM_GAINED_SOUND),
        damage: assets.load(DAMAGE_SOUND),
        knockout: assets.load(KNOCKOUT_SOUND),
    });
}

pub(super) fn spawn_board_scene(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut water_materials: ResMut<Assets<StylizedWaterMaterial>>,
) {
    debug!("Spawning 3D party board scene and HUD");
    let start_focus = Vec3::new(0.0, 0.0, 2.0);
    commands.spawn((
        gameplay_camera_3d(SessionPhase::Board),
        ShakyCamera::reaching(0.28),
        color_grading(0.03, SATURATION, 1.05),
        BoardCamera {
            focus: start_focus,
            offset: CAMERA_OFFSET,
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 42.0_f32.to_radians(),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        AmbientLight {
            color: AMBIENT_COLOR,
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        DistanceFog {
            color: SKY_COLOR,
            falloff: FogFalloff::Linear {
                start: 34.0,
                end: 64.0,
            },
            ..default()
        },
        GLOW,
        Transform::from_translation(start_focus + CAMERA_OFFSET).looking_at(start_focus, Vec3::Y),
    ));

    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, SUN_FROM, arena_shadows()),
        DespawnOnExit(SessionPhase::Board),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
        DespawnOnExit(SessionPhase::Board),
    ));

    let solid_material = materials.add(StandardMaterial {
        perceptual_roughness: 0.62,
        reflectance: 0.16,
        ..default()
    });
    let neon_material = materials.add(StandardMaterial {
        unlit: true,
        ..default()
    });
    let tree_glb = load_glb_scene(&assets, TREE_GLB);
    let rock_glb = load_glb_scene(&assets, ROCK_GLB);
    let brazier_glb = load_glb_scene(&assets, BRAZIER_GLB);
    let pillar_glb = load_glb_scene(&assets, PILLAR_GLB);
    let runner_scene = load_glb_scene(&assets, RUNNER_GLB);
    let bomb_scene = load_glb_scene(&assets, BOMB_GLB);

    let die_mesh = meshes.add(build_die_model().build());
    let mine_mesh = meshes.add(build_mine_model().build());
    let hazard_mesh = meshes.add(
        Torus {
            major_radius: 1.08,
            minor_radius: 0.09,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(28),
    );
    let hazard_material = materials.add(StandardMaterial {
        base_color: brighter(STORM_HAZARD_COLOR, 4.2),
        unlit: true,
        ..default()
    });
    commands.insert_resource(BoardMaterials {
        solid: solid_material,
        die_mesh,
        mine_mesh,
        mine_material: neon_material.clone(),
        hazard_mesh,
        hazard_material,
        runner_scene,
        bomb_scene,
    });

    let ocean_material = water_materials.add(StylizedWaterMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(0.08, 0.28, 0.48),
            perceptual_roughness: 0.14,
            reflectance: 0.85,
            ..default()
        },
        extension: StylizedWater::ocean(),
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(120.0, 120.0))),
        MeshMaterial3d(ocean_material),
        NotShadowCaster,
        Transform::from_xyz(0.0, -2.0, 0.0),
        DespawnOnExit(SessionPhase::Board),
    ));

    let island_material = grain_materials.add(SurfaceGrainMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.62,
            reflectance: 0.16,
            ..default()
        },
        extension: SurfaceGrain::grass(),
    });
    let (solid_island, neon_island) = build_island_models(tree_glb.is_none(), rock_glb.is_none());
    commands.spawn((
        Mesh3d(meshes.add(solid_island.build())),
        MeshMaterial3d(island_material),
        Transform::default(),
        DespawnOnExit(SessionPhase::Board),
    ));
    commands.spawn((
        Mesh3d(meshes.add(neon_island.build())),
        MeshMaterial3d(neon_material.clone()),
        NotShadowCaster,
        Transform::default(),
        DespawnOnExit(SessionPhase::Board),
    ));

    // GLB pine trees around the meadow and island rim.
    if let Some(scene) = tree_glb {
        for (i, pos) in TREE_SPOTS.into_iter().enumerate() {
            let scale = 0.95 + (i % 4) as f32 * 0.16;
            let yaw = i as f32 * 1.37;
            commands.spawn((
                WorldAssetRoot(scene.clone()),
                WindSwayTarget(WindSway::tree()),
                Transform::from_translation(pos)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::splat(scale)),
                Visibility::default(),
                DespawnOnExit(SessionPhase::Board),
            ));
        }
    }

    // GLB boulders around the hill and edges.
    if let Some(scene) = rock_glb {
        for (i, (pos, scale)) in ROCK_SPOTS.into_iter().enumerate() {
            commands.spawn((
                WorldAssetRoot(scene.clone()),
                Transform::from_translation(pos)
                    .with_rotation(Quat::from_rotation_y(i as f32 * 2.1))
                    .with_scale(Vec3::splat(scale)),
                Visibility::default(),
                DespawnOnExit(SessionPhase::Board),
            ));
        }
    }

    // Four weathered GLB stone pillars framing the central crystal obelisk.
    if let Some(scene) = pillar_glb {
        for (px, pz) in [(-1.65, -1.65), (1.65, -1.65), (-1.65, 1.65), (1.65, 1.65)] {
            commands.spawn((
                WorldAssetRoot(scene.clone()),
                Transform::from_xyz(px, 0.45, pz).with_scale(Vec3::new(0.24, 0.42, 0.24)),
                Visibility::default(),
                DespawnOnExit(SessionPhase::Board),
            ));
        }
    }

    // Two flickering GLB braziers flanking the Start Plaza.
    let flame_mesh = meshes.add(Cone::new(0.22, 0.56).mesh().resolution(8));
    let flame_mat = materials.add(StandardMaterial {
        base_color: brighter(BRAZIER_FLAME_COLOR, 3.6),
        unlit: true,
        ..default()
    });
    for (idx, (bx, bz)) in [(-2.4, 8.2), (2.4, 8.2)].into_iter().enumerate() {
        if let Some(scene) = &brazier_glb {
            commands.spawn((
                WorldAssetRoot(scene.clone()),
                Transform::from_xyz(bx, 0.0, bz).with_scale(Vec3::splat(0.85)),
                Visibility::default(),
                DespawnOnExit(SessionPhase::Board),
            ));
        }
        commands.spawn((
            BoardBrazierFlame {
                phase: idx as f32 * 1.9,
            },
            Mesh3d(flame_mesh.clone()),
            MeshMaterial3d(flame_mat.clone()),
            NotShadowCaster,
            Transform::from_xyz(bx, 1.55, bz),
            DespawnOnExit(SessionPhase::Board),
        ));
        commands.spawn((
            PointLight {
                color: Color::srgb(1.0, 0.68, 0.30),
                intensity: 18_000.0,
                range: 10.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_xyz(bx, 1.9, bz),
            DespawnOnExit(SessionPhase::Board),
        ));
    }

    // Glowing golden halo under the local player's feet.
    let halo_mesh = meshes.add(
        Torus {
            major_radius: 0.58,
            minor_radius: 0.055,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(24),
    );
    let halo_mat = materials.add(StandardMaterial {
        base_color: brighter(GOLD_COLOR, 3.8),
        unlit: true,
        ..default()
    });
    commands.spawn((
        BoardActiveHalo,
        Mesh3d(halo_mesh),
        MeshMaterial3d(halo_mat),
        NotShadowCaster,
        Transform::from_translation(tile_world(0, 0.22)),
        Visibility::Hidden,
        DespawnOnExit(SessionPhase::Board),
    ));

    // Glowing 3D Power Battery Station.
    commands.spawn((
        BoardBatteryStation,
        Mesh3d(meshes.add(build_battery_model().build())),
        MeshMaterial3d(neon_material.clone()),
        Transform::from_translation(tile_world(5, 0.2)),
        DespawnOnExit(SessionPhase::Board),
    ));
    let battery_wp = spawn_waypoint(
        &mut commands,
        SessionPhase::Board,
        OffscreenWaypoint::new("BATTERY", BATTERY_CORE_COLOR),
    );
    commands.entity(battery_wp).insert(BoardBatteryWaypoint);

    // Two 3D branch arrows & tile selection rings (hidden unless choosing a branch).
    let arrow_mesh = meshes.add(build_branch_arrow_model().build());
    let branch_ring_mesh = meshes.add(
        Torus {
            major_radius: 1.06,
            minor_radius: 0.075,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(28),
    );
    let branch_ring_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgb(0.42, 0.94, 1.0), 3.4),
        unlit: true,
        ..default()
    });
    for choice in 0..2u8 {
        commands.spawn((
            BoardBranchArrow(choice),
            Mesh3d(arrow_mesh.clone()),
            MeshMaterial3d(neon_material.clone()),
            MeshOutline::selection(brighter(GOLD_COLOR, 1.35), 0.024).shallow(),
            NotShadowCaster,
            Transform::default(),
            Visibility::Hidden,
            DespawnOnExit(SessionPhase::Board),
        ));
        commands.spawn((
            BoardBranchHighlight(choice),
            Mesh3d(branch_ring_mesh.clone()),
            MeshMaterial3d(branch_ring_mat.clone()),
            MeshOutline::selection(brighter(GOLD_COLOR, 1.5), 0.026).shallow(),
            NotShadowCaster,
            Transform::default(),
            Visibility::Hidden,
            DespawnOnExit(SessionPhase::Board),
        ));
    }

    spawn_board_hud(&mut commands);
}

/// Armed EMP mines are visible only to the player who planted them.
pub(crate) fn mine_visible_to(mine: &BoardMine, viewer: Option<PeerId>) -> bool {
    viewer == Some(mine.owner)
}

/// Spawn one 3D mine entity per [`BoardMine`] owned by the local player using pre-allocated shared
/// assets (`bomb.glb` when available, falling back to the procedural mine mesh). Rivals' mines
/// remain hidden until stepped on.
pub(super) fn sync_board_mines(
    board: Option<Single<&BoardState>>,
    materials: Option<Res<BoardMaterials>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mines: Query<(Entity, &BoardMineVisual)>,
    mut commands: Commands,
) {
    let (Some(board), Some(materials)) = (board, materials) else {
        return;
    };
    let you = local_peer_id(&clients);
    for (entity, visual) in &mines {
        if !board
            .mines
            .iter()
            .any(|mine| mine.tile == visual.tile && mine_visible_to(mine, you))
        {
            commands.entity(entity).despawn();
        }
    }
    for mine in &board.mines {
        if !mine_visible_to(mine, you) {
            continue;
        }
        if mines.iter().any(|(_, visual)| visual.tile == mine.tile) {
            continue;
        }
        if let Some(scene) = &materials.bomb_scene {
            commands.spawn((
                BoardMineVisual {
                    tile: mine.tile,
                    uses_bomb_glb: true,
                },
                WorldAssetRoot(scene.clone()),
                TeamColorTint::NONE,
                Transform::from_translation(tile_world(mine.tile, 0.50))
                    .with_scale(Vec3::splat(0.85)),
                Visibility::default(),
                DespawnOnExit(SessionPhase::Board),
            ));
        } else {
            commands.spawn((
                BoardMineVisual {
                    tile: mine.tile,
                    uses_bomb_glb: false,
                },
                Mesh3d(materials.mine_mesh.clone()),
                MeshMaterial3d(materials.mine_material.clone()),
                NotShadowCaster,
                Transform::from_translation(tile_world(mine.tile, 0.16)),
                DespawnOnExit(SessionPhase::Board),
            ));
        }
    }
}

/// Keep the off-screen Battery Station waypoint anchored above the station's current tile.
pub(super) fn sync_battery_waypoint(
    board: Option<Single<&BoardState>>,
    mut waypoints: Query<&mut OffscreenWaypoint, With<BoardBatteryWaypoint>>,
) {
    let Some(board) = board else {
        return;
    };
    let pos = tile_world(board.battery_tile, 1.35);
    for mut waypoint in &mut waypoints {
        waypoint.world_pos = pos;
        waypoint.enabled = true;
    }
}

/// Spawn glowing pulsing storm rings on every tile in [`BoardState::hazard_tiles`].
pub(super) fn sync_board_hazards(
    board: Option<Single<&BoardState>>,
    materials: Option<Res<BoardMaterials>>,
    hazards: Query<(Entity, &BoardHazardVisual)>,
    mut commands: Commands,
) {
    let (Some(board), Some(materials)) = (board, materials) else {
        return;
    };
    for (entity, visual) in &hazards {
        if !board.hazard_tiles.contains(&visual.tile) {
            commands.entity(entity).despawn();
        }
    }
    for &tile_id in &board.hazard_tiles {
        if hazards.iter().any(|(_, visual)| visual.tile == tile_id) {
            continue;
        }
        commands.spawn((
            BoardHazardVisual { tile: tile_id },
            Mesh3d(materials.hazard_mesh.clone()),
            MeshMaterial3d(materials.hazard_material.clone()),
            NotShadowCaster,
            Transform::from_translation(tile_world(tile_id, 0.30)),
            DespawnOnExit(SessionPhase::Board),
        ));
    }
}

/// Spawn one 3D character entity (and two pre-allocated [`BoardDie`] meshes) per [`BoardPlayer`]
/// and despawn entities of departed players.
pub(super) fn sync_board_tokens(
    board: Option<Single<&BoardState>>,
    materials: Option<Res<BoardMaterials>>,
    tokens: Query<(Entity, &BoardToken)>,
    dice: Query<(Entity, &BoardDie)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
) {
    let (Some(board), Some(materials)) = (board, materials) else {
        return;
    };
    for (entity, token) in &tokens {
        if board.player(token.player).is_none() {
            commands.entity(entity).despawn();
        }
    }
    for (entity, die) in &dice {
        if board.player(die.player).is_none() {
            commands.entity(entity).despawn();
        }
    }
    for player in &board.players {
        if !tokens.iter().any(|(_, token)| token.player == player.id) {
            let color = player_color(player.color);
            if let Some(scene) = &materials.runner_scene {
                commands
                    .spawn((
                        BoardToken {
                            player: player.id,
                            from_tile: player.tile,
                            to_tile: player.tile,
                            hop_elapsed: HOP_DURATION,
                            uses_runner_glb: true,
                        },
                        MeshOutline::selection(brighter(GOLD_COLOR, 1.45), 0.032)
                            .with_enabled(false),
                        Transform::from_translation(tile_world(player.tile, 0.16)),
                        Visibility::default(),
                        DespawnOnExit(SessionPhase::Board),
                    ))
                    .with_child((
                        WorldAssetRoot(scene.clone()),
                        TeamColorTint::new(color),
                        Transform::from_xyz(0.0, 0.64, 0.0).with_scale(Vec3::splat(0.85)),
                        Visibility::default(),
                    ));
            } else {
                let mesh = meshes.add(build_token_model(color).build());
                commands.spawn((
                    BoardToken {
                        player: player.id,
                        from_tile: player.tile,
                        to_tile: player.tile,
                        hop_elapsed: HOP_DURATION,
                        uses_runner_glb: false,
                    },
                    MeshOutline::selection(brighter(GOLD_COLOR, 1.45), 0.032).with_enabled(false),
                    Mesh3d(mesh),
                    MeshMaterial3d(materials.solid.clone()),
                    Transform::from_translation(tile_world(player.tile, 0.16)),
                    DespawnOnExit(SessionPhase::Board),
                ));
            }
        }
        // Ensure each player has 2 floating 3D dice ready for simultaneous Rolling.
        for index in 0..2usize {
            if !dice
                .iter()
                .any(|(_, d)| d.player == player.id && d.index == index)
            {
                commands.spawn((
                    BoardDie {
                        player: player.id,
                        index,
                        roll_elapsed: 0.0,
                        last_seq: 0,
                    },
                    Mesh3d(materials.die_mesh.clone()),
                    MeshMaterial3d(materials.solid.clone()),
                    Transform::default(),
                    Visibility::Hidden,
                    DespawnOnExit(SessionPhase::Board),
                ));
            }
        }
    }
}

/// Offset players sharing the same tile in a tidy little ring so every token stays visible.
pub(super) fn token_slot_offset(players: &[BoardPlayer], player: &BoardPlayer) -> Vec3 {
    let same_tile: Vec<PeerId> = players
        .iter()
        .filter(|other| other.tile == player.tile)
        .map(|other| other.id)
        .collect();
    if same_tile.len() <= 1 {
        return Vec3::ZERO;
    }
    let index = same_tile
        .iter()
        .position(|&id| id == player.id)
        .unwrap_or(0);
    let angle = index as f32 / same_tile.len() as f32 * TAU;
    Vec3::new(angle.cos() * 0.42, 0.0, angle.sin() * 0.42)
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::super::super::BoardMine;
    use super::mine_visible_to;

    #[test]
    fn emp_mines_are_only_visible_to_their_owner() {
        let ada = PeerId::Netcode(1);
        let bo = PeerId::Netcode(2);
        let mine = BoardMine {
            tile: 4,
            owner: ada,
        };
        assert!(mine_visible_to(&mine, Some(ada)));
        assert!(!mine_visible_to(&mine, Some(bo)));
        assert!(!mine_visible_to(&mine, None));
    }
}
