//! Dodge: everyone runs and jumps around a round platform while the arena tries to hit them.
//! Laser arms sweep round from the hub in the middle (jump over them), cannons on the rim fire
//! along marked lanes, and bombs drop on marked circles. Each hit costs a heart, it all gets
//! faster, and the last player standing wins. Now and then a heart to pick up turns up where it's
//! hard to get. Whoever is out takes over a cannon, and fires it at the others.
//!
//! The whole arena is seen from one fixed camera, so it's played with nothing but walking and
//! jumping. Those at the cannons use the same controls to aim and fire.
//!
//! Where a hazard is follows from its replicated data and the tick alone (see [`hazards`]). So
//! the host, and a joiner predicting their own dodger ahead of the host, see the same hazard in
//! the same place on the same tick, and agree on what hits whom.

pub mod bot;
pub mod cannoneer;
pub mod config;
pub mod dodge_input;
pub mod dodger;
pub mod hazards;
pub mod heart_pickups;
pub mod hits;
pub mod launcher;
pub mod movement;
pub mod round;
mod sounds;
mod visuals;

pub use dodge_input::DodgeInput;
pub use visuals::DodgeVisualsPlugin;

use bevy::prelude::*;

use config::{DEFAULT_HEARTS, HAZARD_LABELS, MAX_HEARTS, MAX_PLAYERS, MIN_HEARTS};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase Dodge is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Dodge);

/// What the session and the menus need to know about Dodge. Every player in the session plays at
/// once, up to [`MAX_PLAYERS`].
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Dodge",
    summary: "Leap lasers and dodge cannonballs & bombs — knocked-out players man cannons.",
    goal: "DODGE EVERYTHING!",
    controls_hint: "WASD move · Space jump",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/dodge/thumbnail.png",
    assets: &["minigames/dodge"],
    settings: &[
        Setting {
            name: "Hearts",
            min: MIN_HEARTS,
            max: MAX_HEARTS,
            default: DEFAULT_HEARTS,
            labels: &[],
        },
        Setting {
            name: "Hazards",
            min: 0,
            max: (HAZARD_LABELS.len() - 1) as u32,
            default: 0,
            labels: HAZARD_LABELS,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Run up",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Run down",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Run left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Run right",
        },
        ControlInfo {
            verb: Verb::Jump,
            name: "Jump",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Dodge.register(INFO, |_| INFO.thumbnail);
}

/// How many hits knock a player out, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const HEARTS_SETTING: SettingId = SettingId::new(Minigame::Dodge, 0);
/// Which hazards there are, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings) and [`HazardChoice`](config::HazardChoice)).
pub const HAZARDS_SETTING: SettingId = SettingId::new(Minigame::Dodge, 1);

/// The order Dodge's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum DodgeSystems {
    /// Aim new cannonballs and bombs, by themselves or by those at the cannons, and take away spent
    /// ones.
    Launch,
    /// Run, jump, and push touching players apart.
    Move,
    /// Put hearts in the arena, and give them to whoever gets there.
    Pickups,
    /// Take a heart from everyone a hazard touches, and knock out those with none left.
    Hit,
    /// End the round, or put those who went out at the cannons.
    Finish,
}

/// Registers Dodge's replicated components, input, movement, hazards and round logic.
pub struct DodgePlugin;

impl Plugin for DodgePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                DodgeSystems::Launch,
                DodgeSystems::Move,
                DodgeSystems::Pickups,
                DodgeSystems::Hit,
                DodgeSystems::Finish,
            )
                .chain(),
        );
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            dodge_input::DodgeInputPlugin,
            dodger::DodgerPlugin,
            hazards::HazardsPlugin,
            launcher::LauncherPlugin,
            cannoneer::CannoneerPlugin,
            movement::MovementPlugin,
            heart_pickups::HeartPickupsPlugin,
            hits::HitsPlugin,
            round::RoundPlugin,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::config::HazardChoice;
    use super::{HAZARDS_SETTING, HEARTS_SETTING};

    #[test]
    fn settings_are_in_dodges_info() {
        crate::register();
        let hearts = HEARTS_SETTING.setting();
        assert_eq!(hearts.name, "Hearts");
        assert_eq!(hearts.default, 3);

        let hazards = HAZARDS_SETTING.setting();
        assert_eq!(hazards.name, "Hazards");
        assert_eq!(hazards.label(hazards.default), "Everything");
        assert_eq!(hazards.label(HazardChoice::Bombs as u32), "Bombs");
    }
}
