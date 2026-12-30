//! Local-only 3D visuals, animations, sounds, and HUD for the party board game.
//!
//! Kept separate from [`BoardPlugin`](super::BoardPlugin) so headless integration tests never need
//! a renderer. All spawned entities carry [`DespawnOnExit`] for [`SessionPhase::Board`] so entering a
//! minigame or returning to the lobby cleans up cleanly with zero leaks.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use bevy::world_serialization::{WorldAsset, WorldAssetRoot};
use lightyear::prelude::*;

use super::layout::{TileKind, all_tiles, tile};
use super::{
    BATTERY_COST, BoardEvent, BoardItem, BoardMine, BoardPhase, BoardPlayer, BoardState,
    PickBranch, RollDice, UseItem, board_standings, skill_die_value,
};
use crate::camera::{GameplayCamera, gameplay_camera_3d};
use crate::minigames::bursts::{Bursts, PuffBurst, SparkSpray, Throw};
use crate::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use crate::minigames::impact::{Impact, ShakyCamera};
use crate::minigames::lighting::{
    Glow, arena_shadows, brighter, color_grading, fill_light, sunlight,
};
use crate::minigames::model::Model;
use crate::minigames::outline::MeshOutline;
use crate::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use crate::minigames::surroundings::Surroundings;
use crate::minigames::water::{StylizedWater, StylizedWaterMaterial};
use crate::minigames::wind_sway::{WindSway, WindSwayTarget};
use crate::party::Party;
use crate::players::{local_peer_id, player_color};
use crate::session::SessionPhase;
use crate::sound::{play_sound, play_varied_sound};
use crate::ui::MenuOverlay;
use crate::ui::callouts::{TextEffect, WorldPopupSpec, spawn_world_popup};
use crate::ui::waypoints::{OffscreenWaypoint, spawn_waypoint};

const SKY_COLOR: Color = Color::srgb(0.06, 0.13, 0.26);
const GRASS_COLOR: Color = Color::srgb(0.24, 0.56, 0.30);
const GRASS_HILL_COLOR: Color = Color::srgb(0.28, 0.62, 0.34);
const SAND_COLOR: Color = Color::srgb(0.76, 0.68, 0.48);
const CLIFF_COLOR: Color = Color::srgb(0.32, 0.27, 0.24);
const ROCK_COLOR: Color = Color::srgb(0.46, 0.48, 0.52);
const TRUNK_COLOR: Color = Color::srgb(0.38, 0.25, 0.16);
const PINE_COLOR: Color = Color::srgb(0.14, 0.42, 0.24);
const BRIDGE_COLOR: Color = Color::srgb(0.54, 0.39, 0.24);
const DEPTH_RING_COLOR: Color = Color::srgb(0.14, 0.34, 0.58);
const CRYSTAL_COLOR: Color = Color::srgb(0.38, 0.85, 1.0);

const START_TILE_COLOR: Color = Color::srgb(0.26, 0.82, 0.84);
const NEUTRAL_TILE_COLOR: Color = Color::srgb(0.56, 0.62, 0.72);
const BONUS_TILE_COLOR: Color = Color::srgb(0.22, 0.84, 0.42);
const LOSE_TILE_COLOR: Color = Color::srgb(0.90, 0.28, 0.30);
const ITEM_TILE_COLOR: Color = Color::srgb(0.22, 0.74, 0.96);
const DAMAGE_TILE_COLOR: Color = Color::srgb(0.96, 0.44, 0.14);
const MYSTERY_TILE_COLOR: Color = Color::srgb(0.78, 0.34, 0.94);

const GOLD_COLOR: Color = Color::srgb(1.0, 0.82, 0.22);
const BATTERY_STEEL_COLOR: Color = Color::srgb(0.18, 0.22, 0.28);
const BATTERY_CORE_COLOR: Color = Color::srgb(0.18, 0.94, 0.88);
const MINE_SHELL_COLOR: Color = Color::srgb(0.18, 0.18, 0.22);
const MINE_CORE_COLOR: Color = Color::srgb(1.0, 0.22, 0.18);
const DIE_WHITE: Color = Color::srgb(0.96, 0.96, 0.98);
const DIE_PIP: Color = Color::srgb(0.12, 0.12, 0.16);
const DIE_PIP_RED: Color = Color::srgb(0.84, 0.16, 0.18);
const DIE_SPIN_DURATION: f32 = 0.72;
const DIE_SETTLE_POP_DURATION: f32 = 0.18;
const TOKEN_EYE_COLOR: Color = Color::srgb(0.08, 0.08, 0.12);

const HUD_BG: Color = Color::srgba(0.06, 0.08, 0.15, 0.82);
const HUD_ACTIVE_BG: Color = Color::srgba(0.16, 0.22, 0.36, 0.92);
const BUTTON_BG: Color = Color::srgb(0.18, 0.42, 0.74);
const BUTTON_BORDER: Color = Color::srgb(0.56, 0.80, 1.0);
const ITEM_BUTTON_BG: Color = Color::srgb(0.16, 0.24, 0.36);
const ITEM_BUTTON_BORDER: Color = Color::srgb(0.42, 0.76, 0.96);
const TARGET_BUTTON_BG: Color = Color::srgb(0.42, 0.18, 0.20);
const TARGET_BUTTON_BORDER: Color = Color::srgb(0.96, 0.48, 0.44);
const HINT_TEXT_COLOR: Color = Color::srgb(0.74, 0.80, 0.88);
const LOW_HP_TEXT_COLOR: Color = Color::srgb(1.0, 0.52, 0.44);
const STORM_HAZARD_COLOR: Color = Color::srgb(1.0, 0.24, 0.56);
const BRAZIER_FLAME_COLOR: Color = Color::srgb(1.0, 0.56, 0.14);

/// Skill timing meter constants (oscillating 0..=1 bar mapped to die faces 1..=6).
const METER_SPEED: f32 = 1.55;
const METER_BAR_WIDTH: f32 = 308.0;
const METER_BAR_HEIGHT: f32 = 24.0;
const METER_NEEDLE_WIDTH: f32 = 5.0;

/// Symmetric zone layout (`(width_percent, die_label, color)`) matching [`skill_die_value`].
const METER_ZONES: [(f32, &str, Color); 11] = [
    (7.0, "1", Color::srgb(0.68, 0.20, 0.22)),
    (8.0, "2", Color::srgb(0.84, 0.36, 0.18)),
    (10.0, "3", Color::srgb(0.86, 0.58, 0.16)),
    (10.0, "4", Color::srgb(0.32, 0.64, 0.32)),
    (9.0, "5", Color::srgb(0.16, 0.72, 0.78)),
    (12.0, "6", Color::srgb(0.98, 0.82, 0.22)),
    (9.0, "5", Color::srgb(0.16, 0.72, 0.78)),
    (10.0, "4", Color::srgb(0.32, 0.64, 0.32)),
    (10.0, "3", Color::srgb(0.86, 0.58, 0.16)),
    (8.0, "2", Color::srgb(0.84, 0.36, 0.18)),
    (7.0, "1", Color::srgb(0.68, 0.20, 0.22)),
];

/// Shipped Blender `.glb` assets reused for the island board characters and scenery.
const RUNNER_GLB: &str = "minigames/dodge/runner.glb";
const TREE_GLB: &str = "minigames/racing/tree.glb";
const ROCK_GLB: &str = "minigames/skiing/rock.glb";
const BOMB_GLB: &str = "minigames/dodge/bomb.glb";
const BRAZIER_GLB: &str = "minigames/melee/brazier.glb";
const PILLAR_GLB: &str = "minigames/melee/pillar.glb";

const TREE_SPOTS: [Vec3; 11] = [
    Vec3::new(-1.8, 0.45, 0.9),
    Vec3::new(1.9, 0.45, -0.8),
    Vec3::new(-1.1, 0.45, -1.6),
    Vec3::new(-7.6, 0.0, -2.1),
    Vec3::new(7.6, 0.0, 2.1),
    Vec3::new(-5.6, 0.0, 4.6),
    Vec3::new(5.6, 0.0, -4.6),
    Vec3::new(-13.2, 0.0, 5.2),
    Vec3::new(13.2, 0.0, -5.2),
    Vec3::new(-13.0, 0.0, -5.4),
    Vec3::new(13.0, 0.0, 5.4),
];

const ROCK_SPOTS: [(Vec3, f32); 5] = [
    (Vec3::new(1.4, 0.45, 1.5), 0.55),
    (Vec3::new(-6.4, 0.0, 4.0), 0.45),
    (Vec3::new(6.4, 0.0, -4.0), 0.45),
    (Vec3::new(-8.6, 0.0, -1.2), 0.50),
    (Vec3::new(8.6, 0.0, 1.2), 0.50),
];

const SUN_COLOR: Color = Color::srgb(1.0, 0.97, 0.90);
const SUN_ILLUMINANCE: f32 = 6_200.0;
const SUN_FROM: Vec3 = Vec3::new(9.0, 26.0, 11.0);
const FILL_COLOR: Color = Color::srgb(0.48, 0.66, 1.0);
const FILL_ILLUMINANCE: f32 = 1_560.0;
const FILL_FROM: Vec3 = Vec3::new(-14.0, 10.0, -8.0);
const AMBIENT_COLOR: Color = Color::srgb(0.74, 0.84, 1.0);
/// Together with the sun and the fill light, just enough for things to be about as bright as their
/// colours. Much more, and tonemapping fades every colour towards white.
const AMBIENT_BRIGHTNESS: f32 = 210.0;
/// Makes up for the colour that tonemapping takes away.
const SATURATION: f32 = 1.40;
/// What lights the island from all around. It's in the open sea, so there's sky on every side.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.50, 0.66, 0.94),
    horizon: Color::srgb(0.36, 0.52, 0.78),
    walls: Color::srgb(0.36, 0.52, 0.78),
    ground: Color::srgb(0.28, 0.52, 0.36),
    wall_height: 0.0,
    sun_glow: Color::linear_rgb(1.0, 0.94, 0.82),
    toward_sun: SUN_FROM,
};
const GLOW: Glow = Glow {
    above: 2.8,
    strength: 0.32,
};

/// Offset from the camera's focus point to the eye when framing a player or the Battery Station.
const CAMERA_OFFSET: Vec3 = Vec3::new(0.0, 14.5, 13.5);
/// Wider island overview offset used when everyone hops and resolves simultaneously.
const CAMERA_OVERVIEW_OFFSET: Vec3 = Vec3::new(0.0, 17.2, 16.0);
/// Fraction of the tracked XZ position the camera follows, keeping the island well framed.
const CAMERA_TRACK_RATIO: f32 = 0.55;
/// Smoothing speed for camera panning (per second).
const CAMERA_LERP_SPEED: f32 = 4.2;

/// Duration of one parabolic token hop between adjacent tiles, in seconds.
const HOP_DURATION: f32 = 0.25;
/// Peak height of a token hop, in metres.
const HOP_HEIGHT: f32 = 1.35;

/// Sound asset paths (reusing existing bundled wav files).
const ROLL_SOUND: &str = "minigames/shootout/roll.wav";
const STEP_SOUND: &str = "minigames/dodge/jump.wav";
const BONUS_SOUND: &str = "minigames/shootout/pickup.wav";
const LOSE_SOUND: &str = "minigames/dodge/hurt.wav";
const BATTERY_SOUND: &str = "minigames/minigame_won.wav";
const TURN_SOUND: &str = "minigames/countdown.wav";
const ITEM_USED_SOUND: &str = "minigames/curvefever/powerup.wav";
const ITEM_GAINED_SOUND: &str = "minigames/melee/pickup.wav";
const DAMAGE_SOUND: &str = "minigames/dodge/blast.wav";
const KNOCKOUT_SOUND: &str = "minigames/dodge/knockout.wav";

#[derive(Resource)]
struct BoardSounds {
    roll: Handle<AudioSource>,
    step: Handle<AudioSource>,
    bonus: Handle<AudioSource>,
    lose: Handle<AudioSource>,
    battery: Handle<AudioSource>,
    turn: Handle<AudioSource>,
    item_used: Handle<AudioSource>,
    item_gained: Handle<AudioSource>,
    damage: Handle<AudioSource>,
    knockout: Handle<AudioSource>,
}

/// Shared meshes, materials & GLB scenes for dynamic board entities so spawning them never leaks
/// assets across rounds.
#[derive(Resource)]
struct BoardMaterials {
    solid: Handle<StandardMaterial>,
    die_mesh: Handle<Mesh>,
    mine_mesh: Handle<Mesh>,
    mine_material: Handle<StandardMaterial>,
    hazard_mesh: Handle<Mesh>,
    hazard_material: Handle<StandardMaterial>,
    runner_scene: Option<Handle<WorldAsset>>,
    bomb_scene: Option<Handle<WorldAsset>>,
}

/// Local UI state while picking a rival target for a targeted board item.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
struct PendingItemTarget {
    slot: Option<u8>,
}

/// Local oscillating skill-meter state for [`BoardPhase::Planning`].
#[derive(Resource, Default, Debug, Clone, Copy)]
struct RollMeter {
    phase: f32,
    frozen: Option<f32>,
    last_phase_seq: u32,
}

impl RollMeter {
    fn current(&self) -> f32 {
        self.frozen.unwrap_or_else(|| {
            let wrapped = self.phase.rem_euclid(2.0);
            1.0 - (wrapped - 1.0).abs()
        })
    }
}

#[derive(Component)]
struct BoardCamera {
    focus: Vec3,
    offset: Vec3,
}

#[derive(Component)]
struct BoardBatteryStation;

#[derive(Component)]
struct BoardBatteryWaypoint;

#[derive(Component)]
struct BoardDie {
    player: PeerId,
    index: usize,
    roll_elapsed: f32,
    last_seq: u32,
}

#[derive(Component)]
struct BoardBranchArrow(u8);

#[derive(Component)]
struct BoardMineVisual {
    tile: u8,
    uses_bomb_glb: bool,
}

#[derive(Component)]
struct BoardHazardVisual {
    tile: u8,
}

#[derive(Component)]
struct BoardActiveHalo;

#[derive(Component)]
struct BoardBranchHighlight(u8);

#[derive(Component)]
struct BoardBrazierFlame {
    phase: f32,
}

#[derive(Component)]
struct BoardToken {
    player: PeerId,
    from_tile: u8,
    to_tile: u8,
    hop_elapsed: f32,
    uses_runner_glb: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum BoardButton {
    Roll,
    Branch(u8),
    UseItem(u8),
    PickTarget(PeerId),
    CancelTarget,
}

#[derive(Component)]
struct BoardRoundText;

#[derive(Component)]
struct BoardTurnText;

#[derive(Component)]
struct BoardAnnouncementText;

#[derive(Component)]
struct BoardScoreboardList;

#[derive(Component)]
struct BoardRollPrompt;

#[derive(Component)]
struct BoardRollButtonText;

#[derive(Component)]
struct BoardMeterPreviewText;

#[derive(Component)]
struct BoardMeterNeedle;

#[derive(Component)]
struct BoardItemBar;

#[derive(Component)]
struct BoardTargetBar;

#[derive(Component)]
struct BoardBranchPrompt;

#[derive(Component)]
struct BoardBranchButtonText(u8);

/// Local-only 3D island visuals, sounds, and HUD for [`SessionPhase::Board`].
pub struct BoardVisualsPlugin;

impl Plugin for BoardVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingItemTarget>();
        app.init_resource::<RollMeter>();
        app.init_resource::<ShownBoardHud>();
        app.add_systems(Startup, load_board_sounds);
        app.add_systems(OnEnter(SessionPhase::Board), spawn_board_scene);
        app.add_systems(OnExit(SessionPhase::Board), |mut commands: Commands| {
            commands.remove_resource::<BoardMaterials>();
            commands.insert_resource(PendingItemTarget::default());
            commands.insert_resource(RollMeter::default());
            commands.insert_resource(ShownBoardHud::default());
        });
        app.add_observer(on_board_button);
        app.add_systems(
            Update,
            (
                sync_board_tokens,
                sync_board_mines,
                sync_board_hazards,
                sync_battery_waypoint,
                animate_board_scene,
                handle_board_input.run_if(not(any_match_filter::<MenuOverlay>)),
                update_board_hud,
                react_to_board_events,
            )
                .run_if(in_state(SessionPhase::Board)),
        );
    }
}

fn load_board_sounds(assets: Res<AssetServer>, mut commands: Commands) {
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

fn tile_color(kind: TileKind) -> Color {
    match kind {
        TileKind::Start => START_TILE_COLOR,
        TileKind::Neutral => NEUTRAL_TILE_COLOR,
        TileKind::BonusBolts => BONUS_TILE_COLOR,
        TileKind::LoseBolts => LOSE_TILE_COLOR,
        TileKind::Item => ITEM_TILE_COLOR,
        TileKind::Damage => DAMAGE_TILE_COLOR,
        TileKind::Mystery => MYSTERY_TILE_COLOR,
    }
}

fn tile_world(id: u8, height: f32) -> Vec3 {
    let pos = tile(id).position;
    Vec3::new(pos.x, height, pos.y)
}

/// Build the static floating island, bridges, tiles, and central shrine into one lit `solid` mesh
/// and one glowing `neon` mesh. Trees and rocks are baked in only when their `.glb` scenes are
/// absent.
fn build_island_models(with_procedural_trees: bool, with_procedural_rocks: bool) -> (Model, Model) {
    let mut solid = Model::default();
    let mut neon = Model::default();

    // Main elliptical grass plateau + sandy rim + rocky underside cliff.
    let plateau = Cylinder::new(1.0, 0.36).mesh().resolution(36);
    solid.add(
        plateau,
        GRASS_COLOR,
        Transform::from_xyz(0.0, -0.18, 0.0).with_scale(Vec3::new(14.8, 1.0, 12.2)),
    );
    let sand_rim = Cylinder::new(1.0, 0.32).mesh().resolution(36);
    solid.add(
        sand_rim,
        SAND_COLOR,
        Transform::from_xyz(0.0, -0.34, 0.0).with_scale(Vec3::new(15.4, 1.0, 12.8)),
    );
    let cliff_upper = Cylinder::new(1.0, 1.8).mesh().resolution(24);
    solid.add_flat(
        cliff_upper,
        CLIFF_COLOR,
        Transform::from_xyz(0.0, -1.35, 0.0).with_scale(Vec3::new(13.8, 1.0, 11.4)),
    );
    let cliff_lower = Cone::new(1.0, 4.4).mesh().resolution(18);
    solid.add_flat(
        cliff_lower,
        CLIFF_COLOR,
        Transform::from_xyz(0.0, -4.4, 0.0)
            .with_rotation(Quat::from_rotation_x(PI))
            .with_scale(Vec3::new(12.2, 1.0, 10.0)),
    );

    // Central grassy hill and glowing crystal obelisk landmark.
    solid.add(
        Cylinder::new(3.1, 0.55).mesh().resolution(18),
        GRASS_HILL_COLOR,
        Transform::from_xyz(0.0, 0.25, 0.0),
    );
    solid.add_flat(
        Cylinder::new(0.85, 0.45).mesh().resolution(6),
        ROCK_COLOR,
        Transform::from_xyz(0.0, 0.72, 0.0),
    );
    neon.add_flat(
        Cone::new(0.45, 2.2).mesh().resolution(6),
        brighter(CRYSTAL_COLOR, 2.4),
        Transform::from_xyz(0.0, 2.0, 0.0),
    );

    // Floating ocean depth rings under the island.
    for (radius_x, radius_z, y) in [(17.5, 14.5, -3.5), (20.5, 17.0, -7.5), (24.0, 20.0, -12.0)] {
        let ring = Torus {
            major_radius: 1.0,
            minor_radius: 0.008,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(48);
        neon.add(
            ring,
            DEPTH_RING_COLOR,
            Transform::from_xyz(0.0, y, 0.0).with_scale(Vec3::new(radius_x, 1.0, radius_z)),
        );
    }

    // Fallback procedural pine trees when `tree.glb` is absent.
    if with_procedural_trees {
        for (i, pos) in TREE_SPOTS.into_iter().enumerate() {
            let scale = 0.85 + (i % 3) as f32 * 0.18;
            solid.add(
                Cylinder::new(0.14 * scale, 0.7 * scale)
                    .mesh()
                    .resolution(8),
                TRUNK_COLOR,
                Transform::from_translation(pos + Vec3::Y * (0.35 * scale)),
            );
            solid.add_flat(
                Cone::new(0.75 * scale, 1.45 * scale).mesh().resolution(7),
                PINE_COLOR,
                Transform::from_translation(pos + Vec3::Y * (1.25 * scale)),
            );
            solid.add_flat(
                Cone::new(0.55 * scale, 1.15 * scale).mesh().resolution(7),
                GRASS_HILL_COLOR,
                Transform::from_translation(pos + Vec3::Y * (1.95 * scale)),
            );
        }
    }

    // Fallback procedural rocks when `rock.glb` is absent.
    if with_procedural_rocks {
        for (pos, scale) in ROCK_SPOTS {
            solid.add_flat(
                Sphere::new(scale).mesh().ico(1).unwrap(),
                ROCK_COLOR,
                Transform::from_translation(pos + Vec3::Y * (scale * 0.45))
                    .with_scale(Vec3::new(1.2, 0.7, 1.0)),
            );
        }
    }

    // Bridges and directional chevrons along every directed edge.
    for entry in all_tiles() {
        let from = Vec3::new(entry.position.x, 0.04, entry.position.y);
        for &next_id in entry.next {
            let to = Vec3::new(tile(next_id).position.x, 0.04, tile(next_id).position.y);
            let delta = to - from;
            let len = delta.length();
            if len < 0.1 {
                continue;
            }
            let dir = delta / len;
            let yaw = dir.x.atan2(dir.z);
            let mid = (from + to) * 0.5;
            solid.add(
                Cuboid::new(0.55, 0.08, (len - 1.5).max(0.4)),
                BRIDGE_COLOR,
                Transform::from_translation(mid).with_rotation(Quat::from_rotation_y(yaw)),
            );
            neon.add_flat(
                Cone::new(0.24, 0.42).mesh().resolution(3),
                brighter(GOLD_COLOR, 1.8),
                Transform::from_translation(mid + Vec3::Y * 0.09)
                    .with_rotation(Quat::from_rotation_y(yaw) * Quat::from_rotation_x(FRAC_PI_2)),
            );
        }
    }

    // Raised color-coded tile pads and glowing outer rings.
    for entry in all_tiles() {
        let at = Vec3::new(entry.position.x, 0.08, entry.position.y);
        let color = tile_color(entry.kind);
        solid.add(
            Cylinder::new(0.95, 0.16).mesh().resolution(20),
            color,
            Transform::from_translation(at),
        );
        let ring = Torus {
            major_radius: 0.98,
            minor_radius: 0.06,
        }
        .mesh()
        .minor_resolution(6)
        .major_resolution(24);
        neon.add(
            ring,
            brighter(color, 2.2),
            Transform::from_translation(at + Vec3::Y * 0.07),
        );
    }

    solid.shade(-4.0, 2.0);
    (solid, neon)
}

/// Glowing 3D Power Battery Station (dark steel pad + glowing cyan/gold Power Battery cell).
fn build_battery_model() -> Model {
    let mut model = Model::default();
    // Steel charging pad + gold trim ring.
    model.add(
        Cylinder::new(0.62, 0.18).mesh().resolution(16),
        BATTERY_STEEL_COLOR,
        Transform::from_xyz(0.0, 0.14, 0.0),
    );
    model.add(
        Cylinder::new(0.46, 0.12).mesh().resolution(16),
        brighter(GOLD_COLOR, 2.4),
        Transform::from_xyz(0.0, 0.30, 0.0),
    );
    // Glowing cyan energy core.
    model.add(
        Cylinder::new(0.36, 0.78).mesh().resolution(16),
        brighter(BATTERY_CORE_COLOR, 3.6),
        Transform::from_xyz(0.0, 0.76, 0.0),
    );
    // Metallic top cap + positive terminal nub.
    model.add(
        Cylinder::new(0.40, 0.14).mesh().resolution(16),
        BATTERY_STEEL_COLOR,
        Transform::from_xyz(0.0, 1.22, 0.0),
    );
    model.add(
        Cylinder::new(0.18, 0.16).mesh().resolution(12),
        brighter(GOLD_COLOR, 3.6),
        Transform::from_xyz(0.0, 1.37, 0.0),
    );
    model
}

/// Outward unit normal on the die cube for face `1..=6` (opposite faces sum to 7).
#[cfg(test)]
fn die_face_normal(face: u8) -> Vec3 {
    match face {
        1 => Vec3::Z,
        2 => Vec3::Y,
        3 => Vec3::X,
        4 => Vec3::NEG_X,
        5 => Vec3::NEG_Y,
        _ => Vec3::NEG_Z,
    }
}

/// Rotation that points `face` (`1..=6`) directly toward the board camera (`CAMERA_OFFSET`).
fn die_rotation_for_face(face: u8) -> Quat {
    let face_to_front = match face {
        1 => Quat::IDENTITY,
        2 => Quat::from_rotation_x(FRAC_PI_2),
        3 => Quat::from_rotation_y(-FRAC_PI_2),
        4 => Quat::from_rotation_y(FRAC_PI_2),
        5 => Quat::from_rotation_x(-FRAC_PI_2),
        _ => Quat::from_rotation_y(PI),
    };
    let tilt = Quat::from_rotation_x(-CAMERA_OFFSET.y.atan2(CAMERA_OFFSET.z));
    tilt * face_to_front
}

fn build_die_model() -> Model {
    let mut model = Model::default();
    model.add(Cuboid::from_length(0.75), DIE_WHITE, Transform::IDENTITY);

    let pip = Cylinder::new(0.068, 0.024).mesh().resolution(12);
    let o = 0.18_f32;
    let face_offset = 0.376_f32;
    type DieFace<'a> = (Vec3, Vec3, Vec3, Quat, Color, &'a [(f32, f32)]);
    let faces: [DieFace<'_>; 6] = [
        // 1 (+Z): single red center pip.
        (
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            Quat::from_rotation_x(FRAC_PI_2),
            DIE_PIP_RED,
            &[(0.0, 0.0)],
        ),
        // 6 (-Z): two columns of three pips.
        (
            Vec3::NEG_Z,
            Vec3::NEG_X,
            Vec3::Y,
            Quat::from_rotation_x(-FRAC_PI_2),
            DIE_PIP,
            &[(-o, -o), (-o, 0.0), (-o, o), (o, -o), (o, 0.0), (o, o)],
        ),
        // 2 (+Y): diagonal pair.
        (
            Vec3::Y,
            Vec3::X,
            Vec3::NEG_Z,
            Quat::IDENTITY,
            DIE_PIP,
            &[(-o, -o), (o, o)],
        ),
        // 5 (-Y): four corners + center.
        (
            Vec3::NEG_Y,
            Vec3::X,
            Vec3::Z,
            Quat::from_rotation_x(PI),
            DIE_PIP,
            &[(-o, -o), (-o, o), (0.0, 0.0), (o, -o), (o, o)],
        ),
        // 3 (+X): diagonal trio.
        (
            Vec3::X,
            Vec3::NEG_Z,
            Vec3::Y,
            Quat::from_rotation_z(-FRAC_PI_2),
            DIE_PIP,
            &[(-o, -o), (0.0, 0.0), (o, o)],
        ),
        // 4 (-X): four corners.
        (
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::Y,
            Quat::from_rotation_z(FRAC_PI_2),
            DIE_PIP,
            &[(-o, -o), (-o, o), (o, -o), (o, o)],
        ),
    ];

    for (normal, u, v, rot, color, pips) in faces {
        for &(du, dv) in pips {
            let pos = normal * face_offset + u * du + v * dv;
            model.add(
                pip,
                color,
                Transform::from_translation(pos).with_rotation(rot),
            );
        }
    }
    model
}

fn build_branch_arrow_model() -> Model {
    let mut model = Model::default();
    let glow_gold = brighter(GOLD_COLOR, 3.2);
    model.add(
        Cuboid::new(0.24, 0.16, 0.70),
        glow_gold,
        Transform::from_xyz(0.0, 0.0, -0.15),
    );
    model.add_flat(
        Cone::new(0.38, 0.55).mesh().resolution(4),
        glow_gold,
        Transform::from_xyz(0.0, 0.0, 0.42).with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    model
}

fn build_mine_model() -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.46, 0.18).mesh().resolution(12),
        MINE_SHELL_COLOR,
        Transform::from_xyz(0.0, 0.09, 0.0),
    );
    model.add(
        Sphere::new(0.18).mesh().ico(1).unwrap(),
        brighter(MINE_CORE_COLOR, 3.6),
        Transform::from_xyz(0.0, 0.22, 0.0),
    );
    for i in 0..6 {
        let angle = i as f32 / 6.0 * TAU;
        model.add_flat(
            Cone::new(0.07, 0.20).mesh().resolution(4),
            MINE_SHELL_COLOR,
            Transform::from_xyz(angle.cos() * 0.42, 0.14, angle.sin() * 0.42)
                .with_rotation(Quat::from_rotation_y(-angle) * Quat::from_rotation_z(-0.7)),
        );
    }
    model
}

fn build_token_model(color: Color) -> Model {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.38, 0.12).mesh().resolution(16),
        Color::srgb(0.14, 0.15, 0.20),
        Transform::from_xyz(0.0, 0.06, 0.0),
    );
    model.add(
        Cylinder::new(0.28, 0.62).mesh().resolution(16),
        color,
        Transform::from_xyz(0.0, 0.42, 0.0),
    );
    model.add(
        Sphere::new(0.32).mesh().ico(2).unwrap(),
        color,
        Transform::from_xyz(0.0, 0.92, 0.0),
    );
    for side in [-0.11, 0.11] {
        model.add(
            Sphere::new(0.055).mesh().ico(1).unwrap(),
            TOKEN_EYE_COLOR,
            Transform::from_xyz(side, 0.95, 0.28),
        );
    }
    model
}

fn spawn_board_scene(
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

fn hud_button(action: BoardButton, text: &str, text_marker: Option<u8>) -> impl Bundle {
    (
        action,
        Button,
        Node {
            padding: UiRect::axes(px(22), px(12)),
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(10)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(BUTTON_BG),
        BorderColor::all(BUTTON_BORDER),
        children![(
            BoardBranchButtonText(text_marker.unwrap_or(u8::MAX)),
            Text::new(text),
            TextFont::from_font_size(20.0),
            TextColor(Color::WHITE),
            Pickable::IGNORE,
        )],
    )
}

fn meter_zone_cell(width_pct: f32, face_label: &str, color: Color) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            width: percent(width_pct),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(color),
        children![(
            Pickable::IGNORE,
            Text::new(face_label),
            TextFont::from_font_size(13.0),
            TextColor(Color::srgb(0.06, 0.08, 0.12)),
        )],
    )
}

fn spawn_board_hud(commands: &mut Commands) {
    let meter_zones_parent = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                width: px(METER_BAR_WIDTH),
                height: px(METER_BAR_HEIGHT),
                flex_direction: FlexDirection::Row,
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::all(px(6)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(HUD_BG),
            BorderColor::all(Color::WHITE),
        ))
        .with_children(|parent| {
            for (width_pct, face_label, color) in METER_ZONES {
                parent.spawn(meter_zone_cell(width_pct, face_label, color));
            }
            parent.spawn((
                BoardMeterNeedle,
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    top: px(-2),
                    left: px((METER_BAR_WIDTH - METER_NEEDLE_WIDTH) * 0.5),
                    width: px(METER_NEEDLE_WIDTH),
                    height: px(METER_BAR_HEIGHT + 4.0),
                    border_radius: BorderRadius::all(px(2)),
                    ..default()
                },
                BackgroundColor(Color::WHITE),
            ));
        })
        .id();

    let roll_prompt = commands
        .spawn((
            BoardRollPrompt,
            Visibility::Hidden,
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(22),
                width: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            },
            children![
                (
                    BoardMeterPreviewText,
                    Text::new("Skill Roll: 6"),
                    TextFont::from_font_size(16.0),
                    TextColor(GOLD_COLOR),
                    Pickable::IGNORE,
                ),
                (
                    BoardButton::Roll,
                    Button,
                    Node {
                        padding: UiRect::axes(px(22), px(10)),
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(10)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(BUTTON_BG),
                    BorderColor::all(BUTTON_BORDER),
                    children![(
                        BoardRollButtonText,
                        Text::new("Lock Roll  [Space]"),
                        TextFont::from_font_size(20.0),
                        TextColor(Color::WHITE),
                        Pickable::IGNORE,
                    )],
                ),
                (
                    BoardItemBar,
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::Center,
                        column_gap: px(10),
                        ..default()
                    },
                ),
                (
                    BoardTargetBar,
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        column_gap: px(10),
                        ..default()
                    },
                ),
            ],
        ))
        .id();
    // Place the timing meter bar directly between the preview text and the Lock Roll button.
    commands
        .entity(roll_prompt)
        .insert_children(1, &[meter_zones_parent]);

    let root = commands
        .spawn((
            DespawnOnExit(SessionPhase::Board),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            children![
                // Top-center banner: round, simultaneous phase, and event announcement.
                (
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        top: px(16),
                        left: percent(50),
                        margin: UiRect::left(px(-220)),
                        width: px(440),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(4),
                        padding: UiRect::axes(px(18), px(10)),
                        border_radius: BorderRadius::all(px(10)),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                    children![
                        (
                            BoardRoundText,
                            Text::new("Board Round"),
                            TextFont::from_font_size(15.0),
                            TextColor(HINT_TEXT_COLOR),
                            Pickable::IGNORE,
                        ),
                        (
                            BoardTurnText,
                            Text::new(""),
                            TextFont::from_font_size(24.0),
                            TextColor(Color::WHITE),
                            Pickable::IGNORE,
                        ),
                        (
                            BoardAnnouncementText,
                            Text::new(""),
                            TextFont::from_font_size(16.0),
                            TextColor(GOLD_COLOR),
                            Pickable::IGNORE,
                        ),
                    ],
                ),
                // Top-right player scoreboard (Power Batteries & Bolts).
                (
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        top: px(16),
                        right: px(16),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(6),
                        padding: UiRect::axes(px(14), px(10)),
                        border_radius: BorderRadius::all(px(10)),
                        min_width: px(250),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                    children![
                        (
                            Text::new(format!("Battery = {BATTERY_COST} Bolts")),
                            TextFont::from_font_size(14.0),
                            TextColor(GOLD_COLOR),
                            Pickable::IGNORE,
                        ),
                        (
                            BoardScoreboardList,
                            Node {
                                flex_direction: FlexDirection::Column,
                                row_gap: px(5),
                                ..default()
                            },
                            Pickable::IGNORE,
                        ),
                    ],
                ),
                // Bottom-center Branch prompt (when local player is at a junction).
                (
                    BoardBranchPrompt,
                    Visibility::Hidden,
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        bottom: px(28),
                        width: percent(100),
                        justify_content: JustifyContent::Center,
                        column_gap: px(16),
                        ..default()
                    },
                    children![
                        hud_button(BoardButton::Branch(0), "[A] Left", Some(0)),
                        hud_button(BoardButton::Branch(1), "[D] Right", Some(1)),
                    ],
                ),
                // Compact bottom-left tile color legend (above the "Esc: menu" hint).
                (
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(12),
                        bottom: px(34),
                        flex_direction: FlexDirection::Row,
                        column_gap: px(12),
                        padding: UiRect::axes(px(12), px(6)),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                    children![
                        legend_dot(BONUS_TILE_COLOR, "+4B"),
                        legend_dot(ITEM_TILE_COLOR, "Item"),
                        legend_dot(DAMAGE_TILE_COLOR, "-10HP"),
                        legend_dot(MYSTERY_TILE_COLOR, "Mystery"),
                        legend_dot(STORM_HAZARD_COLOR, "Storm"),
                    ],
                ),
            ],
        ))
        .id();
    commands.entity(root).add_child(roll_prompt);
}

fn legend_dot(color: Color, label: &str) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(5),
            ..default()
        },
        children![
            (
                Pickable::IGNORE,
                Node {
                    width: px(10),
                    height: px(10),
                    border_radius: BorderRadius::all(px(5)),
                    ..default()
                },
                BackgroundColor(color),
            ),
            (
                Pickable::IGNORE,
                Text::new(label),
                TextFont::from_font_size(13.0),
                TextColor(HINT_TEXT_COLOR),
            ),
        ],
    )
}

fn activate_item_slot(
    board: &BoardState,
    actor_id: PeerId,
    slot: u8,
    pending: &mut PendingItemTarget,
    commands: &mut Commands,
) {
    let Some(actor) = board.player(actor_id) else {
        return;
    };
    let Some(&item) = actor.items.get(usize::from(slot)) else {
        return;
    };
    if !item.needs_target() {
        pending.slot = None;
        commands.queue(UseItem { slot, target: None });
        return;
    }
    let rivals: Vec<PeerId> = board
        .players
        .iter()
        .filter(|p| p.id != actor_id)
        .map(|p| p.id)
        .collect();
    if rivals.len() == 1 {
        pending.slot = None;
        commands.queue(UseItem {
            slot,
            target: Some(rivals[0]),
        });
    } else if !rivals.is_empty() {
        pending.slot = Some(slot);
    }
}

fn on_board_button(
    trigger: On<Activate>,
    buttons: Query<&BoardButton>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    (mut pending, mut meter): (ResMut<PendingItemTarget>, ResMut<RollMeter>),
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(trigger.entity) else {
        return;
    };
    match *button {
        BoardButton::Roll => {
            pending.slot = None;
            let value = meter.current();
            meter.frozen = Some(value);
            commands.queue(RollDice::new(value));
        }
        BoardButton::Branch(choice) => commands.queue(PickBranch(choice)),
        BoardButton::UseItem(slot) => {
            if let (Some(board), Some(you)) = (board, local_peer_id(&clients)) {
                activate_item_slot(&board, you, slot, &mut pending, &mut commands);
            }
        }
        BoardButton::PickTarget(target) => {
            if let Some(slot) = pending.slot.take() {
                commands.queue(UseItem {
                    slot,
                    target: Some(target),
                });
            }
        }
        BoardButton::CancelTarget => {
            pending.slot = None;
        }
    }
}

/// Armed EMP mines are visible only to the player who planted them.
pub(crate) fn mine_visible_to(mine: &BoardMine, viewer: Option<PeerId>) -> bool {
    viewer == Some(mine.owner)
}

/// Cheeky floating world popup text for a board knockout.
pub(crate) fn board_ko_popup_label(killer: Option<PeerId>, bolts_lost: u32) -> String {
    if bolts_lost == 0 {
        return "KO!".into();
    }
    let unit = if bolts_lost == 1 { "BOLT" } else { "BOLTS" };
    if killer.is_some() {
        format!("DONATED {bolts_lost} {unit}!")
    } else {
        format!("DROPPED {bolts_lost} {unit}!")
    }
}

/// Spawn one 3D mine entity per [`BoardMine`](super::BoardMine) owned by the local player using
/// pre-allocated shared assets (`bomb.glb` when available, falling back to the procedural mine
/// mesh). Rivals' mines remain hidden until stepped on.
fn sync_board_mines(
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
fn sync_battery_waypoint(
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
fn sync_board_hazards(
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
fn sync_board_tokens(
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
fn token_slot_offset(players: &[BoardPlayer], player: &BoardPlayer) -> Vec3 {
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

type StationFilter = (
    With<BoardBatteryStation>,
    Without<BoardToken>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type DieFilter = (
    With<BoardDie>,
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type ArrowFilter = (
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type BranchHighlightFilter = (
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type CameraFilter = (
    With<GameplayCamera>,
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type HaloFilter = (
    With<BoardActiveHalo>,
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type FlameFilter = (
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardMineVisual>,
    Without<BoardHazardVisual>,
);
type MineVisualFilter = (
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardHazardVisual>,
);
type HazardVisualFilter = (
    Without<BoardToken>,
    Without<BoardBatteryStation>,
    Without<BoardDie>,
    Without<BoardBranchArrow>,
    Without<BoardBranchHighlight>,
    Without<GameplayCamera>,
    Without<BoardActiveHalo>,
    Without<BoardBrazierFlame>,
    Without<BoardMineVisual>,
);

#[derive(SystemParam)]
struct BoardSceneEntities<'w, 's> {
    tokens: Query<
        'w,
        's,
        (
            &'static mut BoardToken,
            &'static mut Transform,
            &'static mut MeshOutline,
        ),
    >,
    station: Query<'w, 's, &'static mut Transform, StationFilter>,
    die: Query<
        'w,
        's,
        (
            &'static mut BoardDie,
            &'static mut Transform,
            &'static mut Visibility,
        ),
        DieFilter,
    >,
    arrows: Query<
        'w,
        's,
        (
            &'static BoardBranchArrow,
            &'static mut Transform,
            &'static mut Visibility,
        ),
        ArrowFilter,
    >,
    branch_highlights: Query<
        'w,
        's,
        (
            &'static BoardBranchHighlight,
            &'static mut Transform,
            &'static mut Visibility,
        ),
        BranchHighlightFilter,
    >,
    camera: Query<'w, 's, (&'static mut BoardCamera, &'static mut Transform), CameraFilter>,
    halo: Query<'w, 's, (&'static mut Transform, &'static mut Visibility), HaloFilter>,
    flames: Query<'w, 's, (&'static BoardBrazierFlame, &'static mut Transform), FlameFilter>,
    mines: Query<'w, 's, (&'static BoardMineVisual, &'static mut Transform), MineVisualFilter>,
    hazards:
        Query<'w, 's, (&'static BoardHazardVisual, &'static mut Transform), HazardVisualFilter>,
}

fn animate_board_scene(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    pending: Res<PendingItemTarget>,
    mut meter: ResMut<RollMeter>,
    mut scene: BoardSceneEntities,
) {
    let Some(board) = board else {
        return;
    };
    let dt = time.delta_secs();
    let elapsed = time.elapsed_secs();
    let you = local_peer_id(&clients);
    let local_player = you.and_then(|id| board.player(id));

    // Advance or reset the local oscillating skill timing meter during Planning.
    if board.phase == BoardPhase::Planning {
        if meter.last_phase_seq != board.phase_seq {
            meter.last_phase_seq = board.phase_seq;
            meter.frozen = None;
            meter.phase = 0.0;
        }
        if local_player.is_some_and(|p| p.locked_dice.is_none()) && meter.frozen.is_none() {
            meter.phase += dt * METER_SPEED;
        } else if local_player.is_some_and(|p| p.locked_dice.is_some()) && meter.frozen.is_none() {
            meter.frozen = Some(meter.current());
        }
    }

    let mut token_positions: Vec<(PeerId, Vec3)> = Vec::with_capacity(board.players.len());
    let mut local_pos = Vec3::ZERO;
    let mut local_ground = None;

    for (mut token, mut transform, mut outline) in &mut scene.tokens {
        let Some(player) = board.player(token.player) else {
            continue;
        };
        let is_local = Some(player.id) == you;
        let want_local = is_local
            && ((board.phase == BoardPhase::Planning && player.locked_dice.is_none())
                || (board.phase == BoardPhase::ChoosingBranches && player.needs_branch()));
        let want_target = pending.slot.is_some() && !is_local && player.hp > 0;
        let (want_enabled, want_color) = if want_target {
            (true, brighter(Color::srgb(1.0, 0.34, 0.26), 1.5))
        } else if want_local {
            (true, brighter(GOLD_COLOR, 1.45))
        } else {
            (false, outline.color)
        };
        if outline.enabled != want_enabled || (want_enabled && outline.color != want_color) {
            outline.enabled = want_enabled;
            outline.color = want_color;
        }
        if token.to_tile != player.tile {
            token.from_tile = token.to_tile;
            token.to_tile = player.tile;
            token.hop_elapsed = 0.0;
        }
        token.hop_elapsed = (token.hop_elapsed + dt).min(HOP_DURATION);
        let progress = (token.hop_elapsed / HOP_DURATION).clamp(0.0, 1.0);
        let slot = token_slot_offset(&board.players, player);
        let start = tile_world(token.from_tile, 0.16) + slot;
        let end = tile_world(token.to_tile, 0.16) + slot;
        let mut pos = start.lerp(end, progress);
        if progress < 1.0 {
            let arc = (progress * PI).sin();
            pos.y += arc * HOP_HEIGHT;
            let stretch = 1.0 + arc * 0.14;
            let squeeze = 1.0 / stretch.sqrt();
            transform.scale = Vec3::new(squeeze, stretch, squeeze);
        } else {
            transform.scale = Vec3::ONE;
            if Some(player.id) == you {
                pos.y += (elapsed * 4.5).sin().abs() * 0.18;
            }
        }
        transform.translation = pos;

        // Face direction of movement when hopping (`runner.glb` faces `+X`, fallback faces `+Z`).
        let travel = end - start;
        if travel.length_squared() > 0.01 {
            let yaw = if token.uses_runner_glb {
                (-travel.z).atan2(travel.x)
            } else {
                travel.x.atan2(travel.z)
            };
            transform.rotation = Quat::from_rotation_y(yaw);
        }
        token_positions.push((player.id, pos));
        if Some(player.id) == you {
            local_pos = pos;
            local_ground = Some(Vec3::new(pos.x, 0.22, pos.z));
        }
    }

    // Pulse the golden halo beneath the local player.
    for (mut transform, mut visibility) in &mut scene.halo {
        if let Some(ground) = local_ground {
            let pulse = 1.0 + (elapsed * 5.0).sin() * 0.08;
            transform.translation = ground;
            transform.scale = Vec3::splat(pulse);
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }

    // Flicker Start Plaza brazier flames.
    for (flame, mut transform) in &mut scene.flames {
        let flicker = 0.88 + (elapsed * 13.0 + flame.phase).sin() * 0.18;
        transform.scale = Vec3::new(1.0, flicker, 1.0);
    }

    // Gently pulse armed EMP mines.
    for (mine, mut transform) in &mut scene.mines {
        let base = if mine.uses_bomb_glb { 0.85 } else { 1.0 };
        let pulse = base * (1.0 + (elapsed * 5.5 + f32::from(mine.tile)).sin() * 0.06);
        transform.scale = Vec3::splat(pulse);
    }

    // Pulse and rotate Shrine Storm hazard rings.
    for (hazard, mut transform) in &mut scene.hazards {
        let phase = elapsed * 4.5 + f32::from(hazard.tile);
        transform.translation = tile_world(hazard.tile, 0.28 + phase.sin().abs() * 0.16);
        transform.rotation = Quat::from_rotation_y(elapsed * 2.2);
        transform.scale = Vec3::splat(1.0 + phase.cos() * 0.06);
    }

    // Bob and slowly rotate the Power Battery Station.
    let station_pos = tile_world(board.battery_tile, 0.16);
    for mut transform in &mut scene.station {
        transform.translation = station_pos + Vec3::Y * (0.08 + (elapsed * 2.6).sin() * 0.14);
        transform.rotation = Quat::from_rotation_y(elapsed * 1.1);
    }

    // Spin and smoothly settle every player's 3D die/dice simultaneously during Rolling.
    let is_rolling = board.phase == BoardPhase::Rolling;
    for (mut die, mut transform, mut visibility) in &mut scene.die {
        let dice = if is_rolling {
            board
                .player(die.player)
                .and_then(|p| p.locked_dice.as_deref())
        } else {
            None
        };
        let Some(dice) = dice else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let Some(&face) = dice.get(die.index) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        if die.last_seq != board.event_seq {
            die.last_seq = board.event_seq;
            die.roll_elapsed = 0.0;
        }
        die.roll_elapsed += dt;

        let t = (die.roll_elapsed / DIE_SPIN_DURATION).clamp(0.0, 1.0);
        let rem = (1.0 - t).powi(3);
        let sign = if die.index == 0 { 1.0 } else { -1.0 };
        let target = die_rotation_for_face(face);
        let spin = Quat::from_euler(
            EulerRot::YXZ,
            rem * TAU * 2.0 * sign,
            rem * TAU * 1.5,
            rem * TAU * 1.0 * sign,
        );
        transform.rotation = target * spin;

        let owner_pos = token_positions
            .iter()
            .find(|(id, _)| *id == die.player)
            .map_or(Vec3::ZERO, |(_, p)| *p);
        let x_offset = if dice.len() >= 2 {
            if die.index == 0 { -0.62 } else { 0.62 }
        } else {
            0.0
        };
        let bounce = (t * PI).sin() * 0.45;
        transform.translation = owner_pos + Vec3::new(x_offset, 2.35 + bounce, 0.0);

        let settle_t =
            ((die.roll_elapsed - DIE_SPIN_DURATION) / DIE_SETTLE_POP_DURATION).clamp(0.0, 1.0);
        let pop = if die.roll_elapsed >= DIE_SPIN_DURATION && settle_t < 1.0 {
            1.0 + (settle_t * PI).sin() * 0.16
        } else {
            1.0
        };
        transform.scale = Vec3::splat(pop);
    }

    // Show glowing 3D arrows when the local player needs to pick a branch at a junction.
    let local_branch = if board.phase == BoardPhase::ChoosingBranches {
        local_player
            .filter(|p| p.needs_branch())
            .map(|p| (p.tile, tile(p.tile).next))
    } else {
        None
    };
    for (BoardBranchArrow(choice), mut transform, mut visibility) in &mut scene.arrows {
        let target = local_branch.and_then(|(from, options)| {
            let to = *options.get(usize::from(*choice))?;
            Some((from, to))
        });
        if let Some((from, to)) = target {
            let start = tile_world(from, 1.15);
            let end = tile_world(to, 1.15);
            let dir = (end - start).normalize_or_zero();
            let pulse = 1.65 + (elapsed * 5.0).sin() * 0.25;
            transform.translation = start + dir * pulse;
            transform.rotation = Quat::from_rotation_y(dir.x.atan2(dir.z));
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
    for (BoardBranchHighlight(choice), mut transform, mut visibility) in
        &mut scene.branch_highlights
    {
        if let Some(to) = local_branch.and_then(|(_, options)| options.get(usize::from(*choice))) {
            transform.translation = tile_world(*to, 0.22);
            transform.scale = Vec3::splat(1.0 + (elapsed * 5.0).sin() * 0.05);
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }

    // Frame the local player during interactive phases, and pull out to an island overview when
    // everyone hops and resolves simultaneously.
    let (desired_focus, desired_offset) = match board.phase {
        BoardPhase::CelebratingBattery => (
            Vec3::new(
                station_pos.x * CAMERA_TRACK_RATIO,
                0.0,
                station_pos.z * CAMERA_TRACK_RATIO,
            ),
            CAMERA_OFFSET,
        ),
        BoardPhase::Stepping | BoardPhase::Resolving | BoardPhase::RoundComplete => {
            (Vec3::ZERO, CAMERA_OVERVIEW_OFFSET)
        }
        BoardPhase::Planning | BoardPhase::Rolling | BoardPhase::ChoosingBranches => (
            Vec3::new(
                local_pos.x * CAMERA_TRACK_RATIO,
                0.0,
                local_pos.z * CAMERA_TRACK_RATIO,
            ),
            CAMERA_OFFSET,
        ),
    };
    let factor = (CAMERA_LERP_SPEED * dt).min(1.0);
    for (mut cam, mut transform) in &mut scene.camera {
        cam.focus = cam.focus.lerp(desired_focus, factor);
        cam.offset = cam.offset.lerp(desired_offset, factor);
        *transform =
            Transform::from_translation(cam.focus + cam.offset).looking_at(cam.focus, Vec3::Y);
    }
}

fn handle_board_input(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    gamepads: Query<&Gamepad>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    (mut pending, mut meter): (ResMut<PendingItemTarget>, ResMut<RollMeter>),
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let Some(you) = local_peer_id(&clients) else {
        return;
    };
    let Some(local_player) = board.player(you) else {
        return;
    };

    match board.phase {
        BoardPhase::Planning => {
            if local_player.locked_dice.is_some() {
                if pending.slot.is_some() {
                    pending.slot = None;
                }
                return;
            }
            if let Some(slot) = pending.slot {
                let cancel = keys.as_deref().is_some_and(|keys| {
                    keys.just_pressed(KeyCode::Backspace) || keys.just_pressed(KeyCode::KeyC)
                }) || gamepads
                    .iter()
                    .any(|pad| pad.just_pressed(GamepadButton::East));
                if cancel {
                    pending.slot = None;
                    return;
                }
                let rivals: Vec<PeerId> = board
                    .players
                    .iter()
                    .filter(|p| p.id != you)
                    .map(|p| p.id)
                    .collect();
                let picked = keys.as_deref().and_then(|keys| {
                    [
                        KeyCode::Digit1,
                        KeyCode::Digit2,
                        KeyCode::Digit3,
                        KeyCode::Digit4,
                    ]
                    .iter()
                    .position(|&code| keys.just_pressed(code))
                });
                if let Some(idx) = picked
                    && let Some(&target) = rivals.get(idx)
                {
                    pending.slot = None;
                    commands.queue(UseItem {
                        slot,
                        target: Some(target),
                    });
                }
                return;
            }

            if !local_player.used_item {
                let item_key = keys.as_deref().and_then(|keys| {
                    [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3]
                        .iter()
                        .position(|&code| keys.just_pressed(code))
                });
                if let Some(slot) = item_key {
                    activate_item_slot(&board, you, slot as u8, &mut pending, &mut commands);
                    return;
                }
            }

            let key_roll = keys.as_deref().is_some_and(|keys| {
                keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::Enter)
            });
            let pad_roll = gamepads
                .iter()
                .any(|pad| pad.just_pressed(GamepadButton::South));
            if key_roll || pad_roll {
                let value = meter.current();
                meter.frozen = Some(value);
                commands.queue(RollDice::new(value));
            }
        }
        BoardPhase::ChoosingBranches => {
            if pending.slot.is_some() {
                pending.slot = None;
            }
            if !local_player.needs_branch() {
                return;
            }
            let key_left = keys.as_deref().is_some_and(|keys| {
                keys.just_pressed(KeyCode::KeyA)
                    || keys.just_pressed(KeyCode::ArrowLeft)
                    || keys.just_pressed(KeyCode::Digit1)
            });
            let key_right = keys.as_deref().is_some_and(|keys| {
                keys.just_pressed(KeyCode::KeyD)
                    || keys.just_pressed(KeyCode::ArrowRight)
                    || keys.just_pressed(KeyCode::Digit2)
            });
            let pad_left = gamepads
                .iter()
                .any(|pad| pad.just_pressed(GamepadButton::DPadLeft));
            let pad_right = gamepads
                .iter()
                .any(|pad| pad.just_pressed(GamepadButton::DPadRight));
            if key_left || pad_left {
                commands.queue(PickBranch(0));
            } else if key_right || pad_right {
                commands.queue(PickBranch(1));
            }
        }
        _ => {
            if pending.slot.is_some() {
                pending.slot = None;
            }
        }
    }
}

type RoundTextFilter = (
    With<BoardRoundText>,
    Without<BoardTurnText>,
    Without<BoardAnnouncementText>,
    Without<BoardBranchButtonText>,
    Without<BoardRollButtonText>,
    Without<BoardMeterPreviewText>,
);
type TurnTextFilter = (
    With<BoardTurnText>,
    Without<BoardRoundText>,
    Without<BoardAnnouncementText>,
    Without<BoardBranchButtonText>,
    Without<BoardRollButtonText>,
    Without<BoardMeterPreviewText>,
);
type AnnouncementTextFilter = (
    With<BoardAnnouncementText>,
    Without<BoardRoundText>,
    Without<BoardTurnText>,
    Without<BoardBranchButtonText>,
    Without<BoardRollButtonText>,
    Without<BoardMeterPreviewText>,
);
type RollButtonTextFilter = (
    With<BoardRollButtonText>,
    Without<BoardRoundText>,
    Without<BoardTurnText>,
    Without<BoardAnnouncementText>,
    Without<BoardBranchButtonText>,
    Without<BoardMeterPreviewText>,
);
type MeterPreviewTextFilter = (
    With<BoardMeterPreviewText>,
    Without<BoardRoundText>,
    Without<BoardTurnText>,
    Without<BoardAnnouncementText>,
    Without<BoardBranchButtonText>,
    Without<BoardRollButtonText>,
);
type BranchLabelFilter = (
    Without<BoardRoundText>,
    Without<BoardTurnText>,
    Without<BoardAnnouncementText>,
    Without<BoardRollButtonText>,
    Without<BoardMeterPreviewText>,
);

#[derive(SystemParam)]
struct BoardHudTexts<'w, 's> {
    round: Single<'w, 's, &'static mut Text, RoundTextFilter>,
    turn: Single<'w, 's, (&'static mut Text, &'static mut TextColor), TurnTextFilter>,
    announcement: Single<'w, 's, &'static mut Text, AnnouncementTextFilter>,
    roll_button_text: Single<'w, 's, &'static mut Text, RollButtonTextFilter>,
    meter_preview: Single<'w, 's, &'static mut Text, MeterPreviewTextFilter>,
    meter_needle: Single<'w, 's, &'static mut Node, With<BoardMeterNeedle>>,
    roll_prompt: Single<
        'w,
        's,
        &'static mut Visibility,
        (With<BoardRollPrompt>, Without<BoardBranchPrompt>),
    >,
    branch_prompt: Single<
        'w,
        's,
        &'static mut Visibility,
        (With<BoardBranchPrompt>, Without<BoardRollPrompt>),
    >,
    branch_labels:
        Query<'w, 's, (&'static BoardBranchButtonText, &'static mut Text), BranchLabelFilter>,
    scoreboard: Single<'w, 's, Entity, With<BoardScoreboardList>>,
    item_bar: Single<'w, 's, Entity, With<BoardItemBar>>,
    target_bar: Single<'w, 's, Entity, With<BoardTargetBar>>,
}

#[derive(Resource, Default)]
struct ShownBoardHud {
    scoreboard: Vec<(PeerId, String, bool, bool)>,
    items: Vec<BoardItem>,
    targets: Option<(BoardItem, Vec<(PeerId, String)>)>,
}

fn update_board_hud(
    (party, board): (Option<Single<&Party>>, Option<Single<&BoardState>>),
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    (pending, meter): (Res<PendingItemTarget>, Res<RollMeter>),
    mut hud: BoardHudTexts,
    mut shown: ResMut<ShownBoardHud>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let you = local_peer_id(&clients);
    let local_player = you.and_then(|id| board.player(id));

    let round_str = match party {
        Some(party) if party.round() >= party.rounds => "Final round — Board".into(),
        Some(party) => format!("Round {} of {} — Board", party.round(), party.rounds),
        None => "Board".into(),
    };
    if hud.round.0 != round_str {
        hud.round.0 = round_str;
    }

    let (turn_str, turn_color) = match board.phase {
        BoardPhase::Planning => {
            if local_player.is_some_and(|p| p.locked_dice.is_some()) {
                ("Locked in! Waiting for others...".into(), HINT_TEXT_COLOR)
            } else {
                let color = local_player.map_or(Color::WHITE, |p| player_color(p.color));
                ("Plan & Time Your Roll!".into(), color)
            }
        }
        BoardPhase::Rolling => ("Rolling!".into(), GOLD_COLOR),
        BoardPhase::Stepping => ("Everyone Moves!".into(), Color::WHITE),
        BoardPhase::ChoosingBranches => {
            if local_player.is_some_and(BoardPlayer::needs_branch) {
                let color = local_player.map_or(GOLD_COLOR, |p| player_color(p.color));
                ("Choose Your Path!".into(), color)
            } else {
                ("Waiting for branch picks...".into(), HINT_TEXT_COLOR)
            }
        }
        BoardPhase::CelebratingBattery => ("Power Battery Claimed!".into(), BATTERY_CORE_COLOR),
        BoardPhase::Resolving => ("Tile Effects!".into(), GOLD_COLOR),
        BoardPhase::RoundComplete => ("Minigame Next!".into(), Color::WHITE),
    };
    if hud.turn.0.0 != turn_str {
        hud.turn.0.0 = turn_str;
    }
    hud.turn.1.set_if_neq(TextColor(turn_color));

    if hud.announcement.0 != board.announcement {
        hud.announcement.0.clone_from(&board.announcement);
    }

    let show_roll = board.phase == BoardPhase::Planning
        && local_player.is_some_and(|p| p.locked_dice.is_none());
    hud.roll_prompt.set_if_neq(if show_roll {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });

    if show_roll {
        let m = meter.current();
        let face = skill_die_value(m);
        let overclocked = local_player.is_some_and(|p| p.overclocked);
        let preview = if overclocked {
            format!("Skill Roll: {face} x2 ({})", face * 2)
        } else {
            format!("Skill Roll: {face}")
        };
        if hud.meter_preview.0 != preview {
            hud.meter_preview.0 = preview;
        }
        let needle_x = m * (METER_BAR_WIDTH - METER_NEEDLE_WIDTH);
        hud.meter_needle.left = px(needle_x);

        let roll_label = if overclocked {
            "Lock 2x Roll  [Space]"
        } else {
            "Lock Roll  [Space]"
        };
        if hud.roll_button_text.0 != roll_label {
            hud.roll_button_text.0 = roll_label.into();
        }
    }

    // Update bottom item bar and optional rival target picker.
    let active_items: Vec<BoardItem> = if show_roll
        && pending.slot.is_none()
        && let Some(player) = local_player
        && !player.used_item
    {
        player.items.clone()
    } else {
        Vec::new()
    };
    if shown.items != active_items {
        shown.items.clone_from(&active_items);
        commands.entity(*hud.item_bar).despawn_children();
        for (slot, item) in active_items.iter().enumerate() {
            let label_text = format!("[{}] {} ({})", slot + 1, item.name(), item.short_hint());
            commands.entity(*hud.item_bar).with_child((
                BoardButton::UseItem(slot as u8),
                Button,
                Node {
                    padding: UiRect::axes(px(14), px(8)),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::all(px(8)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(ITEM_BUTTON_BG),
                BorderColor::all(ITEM_BUTTON_BORDER),
                children![(
                    Text::new(label_text),
                    TextFont::from_font_size(15.0),
                    TextColor(Color::WHITE),
                    Pickable::IGNORE,
                )],
            ));
        }
    }

    let wanted_targets = if show_roll
        && let Some(slot) = pending.slot
        && let Some(player) = local_player
        && let Some(&item) = player.items.get(usize::from(slot))
    {
        let rivals: Vec<(PeerId, String)> = board
            .players
            .iter()
            .filter(|p| p.id != player.id)
            .enumerate()
            .map(|(i, p)| {
                (
                    p.id,
                    format!("[{}] {} ({} HP, {}B)", i + 1, p.name, p.hp, p.bolts),
                )
            })
            .collect();
        Some((item, rivals))
    } else {
        None
    };
    if shown.targets != wanted_targets {
        shown.targets.clone_from(&wanted_targets);
        commands.entity(*hud.target_bar).despawn_children();
        if let Some((item, rivals)) = &wanted_targets {
            commands.entity(*hud.target_bar).with_child((
                Text::new(format!("Target for {}:", item.name())),
                TextFont::from_font_size(15.0),
                TextColor(GOLD_COLOR),
                Pickable::IGNORE,
            ));
            for (id, label_text) in rivals {
                commands.entity(*hud.target_bar).with_child((
                    BoardButton::PickTarget(*id),
                    Button,
                    Node {
                        padding: UiRect::axes(px(12), px(7)),
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(TARGET_BUTTON_BG),
                    BorderColor::all(TARGET_BUTTON_BORDER),
                    children![(
                        Text::new(label_text.clone()),
                        TextFont::from_font_size(15.0),
                        TextColor(Color::WHITE),
                        Pickable::IGNORE,
                    )],
                ));
            }
            commands.entity(*hud.target_bar).with_child((
                BoardButton::CancelTarget,
                Button,
                Node {
                    padding: UiRect::axes(px(12), px(7)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(8)),
                    ..default()
                },
                BackgroundColor(HUD_BG),
                BorderColor::all(HINT_TEXT_COLOR),
                children![(
                    Text::new("Cancel"),
                    TextFont::from_font_size(14.0),
                    TextColor(HINT_TEXT_COLOR),
                    Pickable::IGNORE,
                )],
            ));
        }
    }

    let show_branch = board.phase == BoardPhase::ChoosingBranches
        && local_player.is_some_and(BoardPlayer::needs_branch);
    hud.branch_prompt.set_if_neq(if show_branch {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if show_branch && let Some(player) = local_player {
        let labels = tile(player.tile).branch_labels;
        for (BoardBranchButtonText(choice), mut text) in &mut hud.branch_labels {
            let key_hint = if *choice == 0 { "A / ←" } else { "D / →" };
            if let Some(name) = labels.get(usize::from(*choice)) {
                let wanted = format!("[{key_hint}] {name}");
                if text.0 != wanted {
                    text.0 = wanted;
                }
            }
        }
    }

    let rows: Vec<(PeerId, String, bool, bool)> = board_standings(&board)
        .into_iter()
        .map(|standing| {
            let p = standing.player;
            let suffix = if Some(p.id) == you { " (you)" } else { "" };
            let ready = if board.phase == BoardPhase::Planning && p.locked_dice.is_some() {
                " [OK]"
            } else {
                ""
            };
            let line = format!(
                "{}{suffix}  Bat:{}  Bolts:{}  HP:{}{ready}",
                p.name, p.batteries, p.bolts, p.hp
            );
            (p.id, line, Some(p.id) == you, p.hp <= 10)
        })
        .collect();
    if shown.scoreboard != rows {
        shown.scoreboard.clone_from(&rows);
        commands.entity(*hud.scoreboard).despawn_children();
        for (id, line, is_you, low_hp) in &rows {
            let color = board
                .player(*id)
                .map_or(Color::WHITE, |p| player_color(p.color));
            let bg = if *is_you { HUD_ACTIVE_BG } else { Color::NONE };
            let text_color = if *low_hp {
                LOW_HP_TEXT_COLOR
            } else {
                Color::WHITE
            };
            commands.entity(*hud.scoreboard).with_child((
                Node {
                    padding: UiRect::axes(px(8), px(4)),
                    column_gap: px(8),
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(bg),
                Pickable::IGNORE,
                children![
                    (
                        Node {
                            width: px(12),
                            height: px(12),
                            border_radius: BorderRadius::all(px(3)),
                            ..default()
                        },
                        BackgroundColor(color),
                        Pickable::IGNORE,
                    ),
                    (
                        Text::new(line.clone()),
                        TextFont::from_font_size(15.0),
                        TextColor(text_color),
                        Pickable::IGNORE,
                    ),
                ],
            ));
        }
    }
}

fn react_to_board_events(
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    sounds: Option<Res<BoardSounds>>,
    mut impact: Option<ResMut<Impact>>,
    mut bursts: Bursts,
    mut seen_seq: Local<u32>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let pending = board.events_since(*seen_seq);
    if pending.is_empty() {
        return;
    }
    *seen_seq = board.event_seq;
    let you = local_peer_id(&clients);
    let sounds = sounds.as_deref();
    for &(_, event) in pending {
        match event {
            BoardEvent::None => {}
            BoardEvent::RoundStarted => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.turn, 0.35);
                }
            }
            BoardEvent::DiceRolled => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.roll, 0.5);
                }
            }
            BoardEvent::Stepped => {
                if let Some(sounds) = sounds {
                    play_varied_sound(&mut commands, &sounds.step, 0.4);
                }
            }
            BoardEvent::BatteryClaimed { tile: at_tile, .. } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.battery, 0.65);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.shake(0.35);
                }
                let at = tile_world(at_tile, 0.8);
                let glow = brighter(BATTERY_CORE_COLOR, 4.5);
                bursts.shards(
                    at,
                    glow,
                    Throw {
                        count: 24,
                        speed: 6.5,
                        towards: Vec2::ZERO,
                        lasts: 0.75,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.2), glow, (0.4, 3.2), 0.6);
                bursts.light(at, glow, (0.4, 2.2), 0.45);
                bursts.puffs(
                    at,
                    Color::srgba(0.65, 0.96, 1.0, 0.65),
                    PuffBurst {
                        count: 10,
                        speed: 2.8,
                        spread_y: 2.0,
                        drag: 2.6,
                        lift: 1.2,
                        scale: (0.35, 1.25),
                        lasts: 0.65,
                    },
                );
                bursts.sparks(
                    at,
                    brighter(GOLD_COLOR, 6.0),
                    SparkSpray {
                        count: 16,
                        speed: 7.5,
                        gravity: 12.0,
                        lasts: 0.45,
                    },
                );
                bursts.confetti(at + Vec3::Y * 0.4, 34, 6.2, Some(BATTERY_CORE_COLOR));
                spawn_world_popup(
                    &mut commands,
                    SessionPhase::Board,
                    WorldPopupSpec::new(
                        "BATTERY!",
                        tile_world(at_tile, 1.65),
                        Color::srgb(0.45, 0.96, 1.0),
                    )
                    .with_font_size(26.0)
                    .with_duration(1.65)
                    .with_rise_speed(1.7)
                    .with_effect(TextEffect::pop_wave()),
                );
            }
            BoardEvent::BoltsChanged {
                tile: at_tile,
                delta,
                ..
            } => {
                let at = tile_world(at_tile, 0.7);
                if delta > 0 {
                    if let Some(sounds) = sounds {
                        play_sound(&mut commands, &sounds.bonus, 0.5);
                    }
                    let green = brighter(BONUS_TILE_COLOR, 4.0);
                    bursts.sparks(
                        at,
                        brighter(GOLD_COLOR, 5.5),
                        SparkSpray {
                            count: 10,
                            speed: 5.5,
                            gravity: 13.0,
                            lasts: 0.35,
                        },
                    );
                    bursts.shards(
                        at,
                        green,
                        Throw {
                            count: 14,
                            speed: 4.8,
                            towards: Vec2::ZERO,
                            lasts: 0.5,
                        },
                    );
                    bursts.ring(tile_world(at_tile, 0.2), green, (0.3, 2.0), 0.4);
                    let unit = if delta == 1 { "Bolt!" } else { "Bolts!" };
                    spawn_world_popup(
                        &mut commands,
                        SessionPhase::Board,
                        WorldPopupSpec::new(
                            format!("+{delta} {unit}"),
                            tile_world(at_tile, 1.35),
                            Color::srgb(1.0, 0.88, 0.28),
                        )
                        .with_font_size(22.0)
                        .with_effect(TextEffect::pop_wave()),
                    );
                } else if delta < 0 {
                    if let Some(sounds) = sounds {
                        play_sound(&mut commands, &sounds.lose, 0.5);
                    }
                    let red = brighter(LOSE_TILE_COLOR, 4.0);
                    bursts.shards(
                        at,
                        red,
                        Throw {
                            count: 10,
                            speed: 4.0,
                            towards: Vec2::ZERO,
                            lasts: 0.4,
                        },
                    );
                    let unit = if delta == -1 { "Bolt" } else { "Bolts" };
                    spawn_world_popup(
                        &mut commands,
                        SessionPhase::Board,
                        WorldPopupSpec::new(
                            format!("{delta} {unit}"),
                            tile_world(at_tile, 1.35),
                            Color::srgb(1.0, 0.42, 0.40),
                        )
                        .with_font_size(20.0)
                        .with_effect(TextEffect::impact_shake()),
                    );
                }
            }
            BoardEvent::ItemUsed {
                user,
                item,
                tile: at_tile,
            } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.item_used, 0.55);
                }
                if item == BoardItem::EmpMine && Some(user) != you {
                    continue;
                }
                let at = tile_world(at_tile, 0.75);
                let cyan = brighter(ITEM_TILE_COLOR, 4.2);
                bursts.shards(
                    at,
                    cyan,
                    Throw {
                        count: 16,
                        speed: 5.2,
                        towards: Vec2::ZERO,
                        lasts: 0.5,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.2), cyan, (0.3, 2.4), 0.45);
                if item == BoardItem::EmpMine {
                    spawn_world_popup(
                        &mut commands,
                        SessionPhase::Board,
                        WorldPopupSpec::new(
                            "TRAP ARMED!",
                            tile_world(at_tile, 1.35),
                            Color::srgb(0.45, 0.96, 1.0),
                        )
                        .with_font_size(20.0)
                        .with_effect(TextEffect::pop_wave()),
                    );
                }
            }
            BoardEvent::ItemGained { tile: at_tile, .. } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.item_gained, 0.5);
                }
                let at = tile_world(at_tile, 0.75);
                let cyan = brighter(ITEM_TILE_COLOR, 3.8);
                bursts.ring(tile_world(at_tile, 0.2), cyan, (0.3, 2.0), 0.4);
                bursts.light(at, cyan, (0.3, 1.6), 0.35);
            }
            BoardEvent::Damaged {
                tile: at_tile,
                amount,
                ..
            } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.damage, 0.6);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.shake(0.45);
                }
                let at = tile_world(at_tile, 0.7);
                let fire = brighter(DAMAGE_TILE_COLOR, 4.5);
                bursts.shards(
                    at,
                    fire,
                    Throw {
                        count: 18,
                        speed: 5.6,
                        towards: Vec2::ZERO,
                        lasts: 0.55,
                    },
                );
                bursts.light(at, fire, (0.35, 2.0), 0.35);
                spawn_world_popup(
                    &mut commands,
                    SessionPhase::Board,
                    WorldPopupSpec::new(
                        format!("-{amount} HP"),
                        tile_world(at_tile, 1.35),
                        Color::srgb(1.0, 0.46, 0.22),
                    )
                    .with_font_size(20.0)
                    .with_effect(TextEffect::impact_shake()),
                );
            }
            BoardEvent::TileClash { tile: at_tile } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.damage, 0.55);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.shake(0.4);
                }
                let at = tile_world(at_tile, 0.75);
                let spark = brighter(GOLD_COLOR, 4.5);
                bursts.shards(
                    at,
                    spark,
                    Throw {
                        count: 20,
                        speed: 6.0,
                        towards: Vec2::ZERO,
                        lasts: 0.5,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.22), spark, (0.3, 2.5), 0.45);
            }
            BoardEvent::KnockedOut {
                tile: at_tile,
                killer,
                bolts_lost,
                ..
            } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.knockout, 0.7);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.knockout(0.65);
                }
                let at = tile_world(at_tile, 0.85);
                let blast = brighter(LOSE_TILE_COLOR, 5.0);
                bursts.shards(
                    at,
                    blast,
                    Throw {
                        count: 28,
                        speed: 7.0,
                        towards: Vec2::ZERO,
                        lasts: 0.75,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.2), blast, (0.4, 3.4), 0.6);
                bursts.light(at, blast, (0.5, 2.6), 0.5);
                spawn_world_popup(
                    &mut commands,
                    SessionPhase::Board,
                    WorldPopupSpec::new(
                        board_ko_popup_label(killer, bolts_lost),
                        tile_world(at_tile, 1.55),
                        Color::srgb(1.0, 0.28, 0.28),
                    )
                    .with_font_size(24.0)
                    .with_duration(1.5)
                    .with_effect(TextEffect::impact_shake()),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{
        BoardMine, CAMERA_OFFSET, board_ko_popup_label, die_face_normal, die_rotation_for_face,
        mine_visible_to,
    };

    #[test]
    fn every_die_face_settles_pointing_toward_the_camera_and_opposites_sum_to_seven() {
        let to_camera = CAMERA_OFFSET.normalize();
        for face in 1..=6u8 {
            let opposite = 7 - face;
            assert!(
                (die_face_normal(face) + die_face_normal(opposite)).length() < 1e-6,
                "faces {face} and {opposite} should be opposite"
            );
            let facing = die_rotation_for_face(face) * die_face_normal(face);
            assert!(
                facing.dot(to_camera) > 0.999,
                "face {face} settled facing {facing}, expected {to_camera}"
            );
        }
    }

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

    #[test]
    fn board_ko_popup_label_highlights_donated_or_dropped_bolts() {
        let ada = PeerId::Netcode(1);
        assert_eq!(board_ko_popup_label(Some(ada), 6), "DONATED 6 BOLTS!");
        assert_eq!(board_ko_popup_label(Some(ada), 1), "DONATED 1 BOLT!");
        assert_eq!(board_ko_popup_label(None, 4), "DROPPED 4 BOLTS!");
        assert_eq!(board_ko_popup_label(Some(ada), 0), "KO!");
    }
}
