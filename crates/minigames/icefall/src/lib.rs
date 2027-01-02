//! Icefall Keep: everyone defends a fortress in front of a frozen waterfall against waves of
//! frostborn, from nightfall until dawn. The keep holds or falls for everyone at once; who did the
//! most for it wins.

pub mod body;
pub mod bot;
pub mod combat;
pub mod config;
pub mod embers;
pub mod foes;
pub mod fortress;
pub mod happenings;
pub mod hazards;
pub mod heroes;
pub mod keep_input;
pub mod missiles;
pub mod movement;
pub mod round;
pub mod sounds;
pub mod spectate;
pub mod visuals;

pub use visuals::IcefallVisualsPlugin;

use bevy::prelude::*;

use config::{HORDE_LABELS, NIGHT_LABELS};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::countdown::has_started;
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase Icefall Keep is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::IcefallKeep);

const fn control(verb: Verb, name: &'static str) -> ControlInfo {
    ControlInfo { verb, name }
}

/// What the session and the menus need to know about Icefall Keep.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Icefall Keep",
    summary: "Hold the fortress together until dawn. The hero who does most for it wins.",
    goal: "HOLD UNTIL DAWN!",
    controls_hint: "WASD move · Space jump · Left Click attack · Right Click special · E help",
    min_players: 2,
    max_players: fortress::SPAWNS.len(),
    thumbnail: "minigames/icefall/thumbnail.png",
    assets: &["minigames/icefall"],
    settings: &[
        Setting {
            name: "Night",
            min: 0,
            max: NIGHT_LABELS.len() as u32 - 1,
            default: 1,
            labels: &NIGHT_LABELS,
        },
        Setting {
            name: "Horde",
            min: 0,
            max: HORDE_LABELS.len() as u32 - 1,
            default: 1,
            labels: &HORDE_LABELS,
        },
    ],
    controls: &[
        control(Verb::Up, "Move forward"),
        control(Verb::Down, "Move back"),
        control(Verb::Left, "Strafe left"),
        control(Verb::Right, "Strafe right"),
        control(Verb::Jump, "Jump"),
        control(Verb::Fire, "Attack"),
        control(Verb::Block, "Special"),
        control(Verb::Interact, "Mend, revive, ring"),
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::IcefallKeep.register(INFO, |_| INFO.thumbnail);
}

/// How long the night is, an index in [`config::NIGHT_LENGTHS`].
pub const NIGHT_SETTING: SettingId = SettingId::new(Minigame::IcefallKeep, 0);
/// How big the horde is, an index in [`config::HORDE_STRENGTHS`].
pub const HORDE_SETTING: SettingId = SettingId::new(Minigame::IcefallKeep, 1);

/// The order everything happens in each tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum KeepSystems {
    Move,
    Heroes,
    Foes,
    Missiles,
    /// Waves, the bell, and the end of the night.
    Night,
}

/// Registers Icefall Keep's replicated components, input and game logic.
pub struct IcefallPlugin;

impl Plugin for IcefallPlugin {
    fn build(&self, app: &mut App) {
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            heroes::HeroPickPlugin,
            fortress::FortressPlugin,
            body::BodyPlugin,
            keep_input::KeepInputPlugin,
            movement::MovementPlugin,
            happenings::HappeningsPlugin,
            foes::FoesPlugin,
            missiles::MissilesPlugin,
            embers::EmbersPlugin,
            combat::CombatPlugin,
            round::RoundPlugin,
            hazards::HazardsPlugin,
            spectate::SpectatePlugin,
        ));
        let play = (
            KeepSystems::Move,
            KeepSystems::Heroes,
            KeepSystems::Foes,
            KeepSystems::Missiles,
        );
        app.configure_sets(
            FixedUpdate,
            (play.clone(), KeepSystems::Night)
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.configure_sets(FixedUpdate, play.chain().distributive_run_if(has_started));
    }
}
