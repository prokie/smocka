//! Local-only 3D visuals, animations, sounds, and HUD for the party board game.
//!
//! Kept separate from [`BoardPlugin`](super::BoardPlugin) so headless integration tests never need
//! a renderer. All spawned entities carry [`DespawnOnExit`] for [`SessionPhase::Board`] so entering a
//! minigame or returning to the lobby cleans up cleanly with zero leaks.

mod animate;
mod events;
mod hud;
mod input;
mod models;
mod scene;

use bevy::prelude::*;
use bevy::world_serialization::WorldAsset;
use lightyear::prelude::PeerId;

use super::layout::{TileKind, tile};
use crate::minigames::lighting::Glow;
use crate::minigames::surroundings::Surroundings;
use crate::session::SessionPhase;
use crate::ui::MenuOverlay;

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

/// Symmetric zone layout (`(width_percent, die_label, color)`) matching
/// [`skill_die_value`](super::skill_die_value).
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

/// Local oscillating skill-meter state for [`BoardPhase::Planning`](super::BoardPhase::Planning).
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

/// Local-only 3D island visuals, sounds, and HUD for [`SessionPhase::Board`].
pub struct BoardVisualsPlugin;

impl Plugin for BoardVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingItemTarget>();
        app.init_resource::<RollMeter>();
        app.init_resource::<hud::ShownBoardHud>();
        app.init_resource::<events::SeenBoardEvents>();
        app.add_systems(Startup, scene::load_board_sounds);
        app.add_systems(OnEnter(SessionPhase::Board), scene::spawn_board_scene);
        app.add_systems(OnExit(SessionPhase::Board), |mut commands: Commands| {
            commands.remove_resource::<BoardMaterials>();
            commands.insert_resource(PendingItemTarget::default());
            commands.insert_resource(RollMeter::default());
            commands.insert_resource(hud::ShownBoardHud::default());
            commands.insert_resource(events::SeenBoardEvents::default());
        });
        app.add_observer(input::on_board_button);
        app.add_systems(
            Update,
            (
                (
                    scene::sync_board_tokens,
                    scene::sync_board_mines,
                    scene::sync_board_hazards,
                    scene::sync_battery_waypoint,
                ),
                (
                    animate::advance_roll_meter,
                    animate::animate_board_tokens,
                    (
                        animate::animate_active_halo,
                        animate::animate_board_dice,
                        animate::update_board_camera,
                    ),
                    animate::animate_brazier_flames,
                    animate::animate_board_mines,
                    animate::animate_board_hazards,
                    animate::animate_battery_station,
                    animate::animate_branch_arrows,
                    animate::animate_branch_highlights,
                )
                    .chain(),
                input::handle_board_input.run_if(not(any_match_filter::<MenuOverlay>)),
                (
                    hud::update_board_banner_hud,
                    hud::update_roll_prompt_hud,
                    hud::update_branch_prompt_hud,
                    hud::update_board_lists_hud,
                ),
                events::react_to_board_events,
            )
                .run_if(in_state(SessionPhase::Board)),
        );
    }
}
