//! Medieval Melee: a third-person 3D sword, axe, spear, mace and shield arena. Players pick a
//! starting loadout on the setup screen, swap into heavier weapons or fresh shields at arena
//! racks, and fight until one fighter — or one team — is left standing.

pub mod arena;
pub mod body;
pub mod bot;
pub mod combat;
pub mod config;
pub mod loadout;
pub mod melee_input;
pub mod movement;
pub mod pickups;
pub mod round;
pub mod sounds;
pub mod spectate;
mod visuals;
pub mod wizard;
pub mod zone;

pub use melee_input::{LookAngles, MeleeInput};
pub use visuals::MeleeVisualsPlugin;
pub use visuals::weapons as preview_weapons;

use bevy::prelude::*;

use arena::ArenaId;
use config::HEALTH_LABELS;
use loadout::MeleeMode;
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::countdown::has_started;
use smocka_shared::minigames::settings::{Setting, SettingId, SettingValues};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase Medieval Melee is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Melee);

/// What the session and the menus need to know about Medieval Melee. Everyone plays, up to one
/// fighter per spawn point.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Medieval Melee",
    summary: "Third-person sword, axe, and shield combat — last fighter standing wins.",
    goal: "KNOCK THEM OUT!",
    controls_hint: "WASD move · Space jump · Left Click strike · Right Click block · E pick up",
    min_players: 2,
    max_players: arena::CASTLE_YARD.spawns.len(),
    // The default arena's: see `thumbnail`.
    thumbnail: arena::CASTLE_YARD.thumbnail,
    assets: &["minigames/melee"],
    settings: &[
        Setting {
            name: "Mode",
            min: 0,
            max: MeleeMode::ALL.len() as u32 - 1,
            default: MeleeMode::FreeForAll as u32,
            labels: &MeleeMode::NAMES,
        },
        Setting {
            name: "Health",
            min: 0,
            max: HEALTH_LABELS.len() as u32 - 1,
            default: 1,
            labels: &HEALTH_LABELS,
        },
        Setting {
            name: "Arena",
            min: 0,
            max: ArenaId::ALL.len() as u32 - 1,
            default: ArenaId::CastleYard as u32,
            labels: &ArenaId::NAMES,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Move forward",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Move back",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Strafe left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Strafe right",
        },
        ControlInfo {
            verb: Verb::Jump,
            name: "Jump",
        },
        ControlInfo {
            verb: Verb::Fire,
            name: "Strike",
        },
        ControlInfo {
            verb: Verb::Block,
            name: "Block / parry",
        },
        ControlInfo {
            verb: Verb::Interact,
            name: "Pick up weapon",
        },
    ],
};

/// Registers this minigame's [`INFO`] and [`thumbnail`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Melee.register(INFO, thumbnail);
}

/// Whether Medieval Melee is free-for-all or team mode (see [`MeleeMode::from_setting`]).
pub const MODE_SETTING: SettingId = SettingId::new(Minigame::Melee, 0);

/// Starting health preset index (see [`config::health_from_setting`]).
pub const HEALTH_SETTING: SettingId = SettingId::new(Minigame::Melee, 1);

/// Which arena layout is played, an index in [`ArenaId::ALL`] (see [`ArenaId::from_setting`]).
pub const ARENA_SETTING: SettingId = SettingId::new(Minigame::Melee, 2);

/// Medieval Melee's picture on its lobby tile and setup screen with `settings` picked.
pub fn thumbnail(settings: &SettingValues) -> &'static str {
    ArenaId::from_setting(settings.get(ARENA_SETTING))
        .layout()
        .thumbnail
}

/// The order Medieval Melee's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum MeleeSystems {
    /// Walk, jump, apply knockback and separate fighters.
    Move,
    /// Handle weapon and shield rack pickups and respawns.
    Pickups,
    /// Progress swing/block states and resolve host-authoritative melee hits.
    Combat,
    /// Shrink the sudden-death fire ring and damage fighters outside it.
    Zone,
    /// End the round when one fighter or one team remains.
    Finish,
}

/// Registers Medieval Melee's replicated components, input, physics and game logic.
pub struct MeleePlugin;

impl Plugin for MeleePlugin {
    fn build(&self, app: &mut App) {
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            loadout::MeleeLoadoutPlugin,
            arena::ArenaPlugin,
            body::BodyPlugin,
            melee_input::MeleeInputPlugin,
            movement::MovementPlugin,
            pickups::PickupsPlugin,
            combat::CombatPlugin,
            zone::ZonePlugin,
            round::RoundPlugin,
            spectate::SpectatePlugin,
            wizard::WizardPlugin,
        ));
        app.configure_sets(
            FixedUpdate,
            (
                MeleeSystems::Move,
                MeleeSystems::Pickups,
                MeleeSystems::Combat,
                MeleeSystems::Zone,
                MeleeSystems::Finish,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.configure_sets(
            FixedUpdate,
            (
                MeleeSystems::Move,
                MeleeSystems::Pickups,
                MeleeSystems::Combat,
                MeleeSystems::Zone,
            )
                .distributive_run_if(has_started),
        );
    }
}
