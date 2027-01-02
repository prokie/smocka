//! Shootout: a top-down free-for-all or team battle in an arena with cover. Players walk, aim,
//! shoot dodgeable paint balls and roll out of their way until one gunner — or one team — is left
//! standing. Whoever is out fires a paint mortar at those who aren't.

pub mod arena;
pub mod bot;
pub mod config;
pub mod gunner;
pub mod mortar;
pub mod movement;
pub mod pickups;
pub mod roll;
pub mod round;
mod shootout_input;
pub mod shots;
pub mod sounds;
pub mod team;
mod visuals;
pub mod zone;

pub use shootout_input::ShootoutInput;
pub use visuals::ShootoutVisualsPlugin;

use bevy::prelude::*;

use arena::ArenaId;
use config::{
    HITS_TO_KNOCK_OUT, MAX_HITS_TO_KNOCK_OUT, MIN_HITS_TO_KNOCK_OUT, PAINT_BALL_BOUNCES, SPAWNS,
};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::countdown::has_started;
use smocka_shared::minigames::settings::{Setting, SettingId, SettingValues};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;
use team::ShootoutMode;

/// The phase a shootout is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::Shootout);

/// What the session and the menus need to know about the shootout. Everyone plays, up to a
/// player per spawn point.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Shootout",
    summary: "Be the last one standing — those who are out fire paint mortars.",
    goal: "DODGE & SHOOT!",
    controls_hint: "WASD move · Mouse aim · Left Click shoot · Space roll",
    min_players: 2,
    max_players: SPAWNS.len(),
    // The default arena's: see `thumbnail`.
    thumbnail: arena::CLASSIC.thumbnail,
    assets: &["minigames/shootout"],
    settings: &[
        Setting {
            name: "Hits to knock out",
            min: MIN_HITS_TO_KNOCK_OUT,
            max: MAX_HITS_TO_KNOCK_OUT,
            default: HITS_TO_KNOCK_OUT,
            labels: &[],
        },
        Setting {
            name: "Mode",
            min: 0,
            max: ShootoutMode::ALL.len() as u32 - 1,
            default: ShootoutMode::FreeForAll as u32,
            labels: &ShootoutMode::NAMES,
        },
        Setting {
            name: "Arena",
            min: 0,
            max: ArenaId::ALL.len() as u32 - 1,
            default: ArenaId::Classic as u32,
            labels: &ArenaId::NAMES,
        },
        Setting {
            name: "Paintball bounce",
            min: 0,
            max: 1,
            default: 1,
            labels: &["Off", "On"],
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Move up",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Move down",
        },
        ControlInfo {
            verb: Verb::Left,
            name: "Move left",
        },
        ControlInfo {
            verb: Verb::Right,
            name: "Move right",
        },
        ControlInfo {
            verb: Verb::Fire,
            name: "Fire",
        },
        ControlInfo {
            verb: Verb::Dash,
            name: "Dodge roll",
        },
    ],
};

/// Registers this minigame's [`INFO`] and [`thumbnail`]: see [`Minigame::register`].
pub fn register() {
    Minigame::Shootout.register(INFO, thumbnail);
}

/// How many hits knock a gunner out, picked by the host (see
/// [`settings`](smocka_shared::minigames::settings)).
pub const HITS_TO_KNOCK_OUT_SETTING: SettingId = SettingId::new(Minigame::Shootout, 0);

/// Whether Shootout is free-for-all or team mode, picked by the host (see
/// [`ShootoutMode::from_setting`]).
pub const MODE_SETTING: SettingId = SettingId::new(Minigame::Shootout, 1);

/// Which arena layout the shootout is played on, picked by the host: an index in [`ArenaId::ALL`]
/// (see [`ArenaId::from_setting`]).
pub const ARENA_SETTING: SettingId = SettingId::new(Minigame::Shootout, 2);

/// Whether paint balls bounce off walls and cover (1) or splat on the first one they hit (0),
/// picked by the host (see [`paint_ball_bounces`]).
pub const BOUNCE_SETTING: SettingId = SettingId::new(Minigame::Shootout, 3);

/// How many times a newly fired paint ball ricochets before splatting with `settings` picked:
/// [`PAINT_BALL_BOUNCES`], or none if the host turned bouncing off. Every peer flies its own copy
/// of each ball, so they must all ask this of the host's settings.
pub fn paint_ball_bounces(settings: &SettingValues) -> u8 {
    if settings.get(BOUNCE_SETTING) == 0 {
        0
    } else {
        PAINT_BALL_BOUNCES
    }
}

/// Shootout's picture on its lobby tile and setup screen with `settings` picked: the picked
/// arena's preview.
pub fn thumbnail(settings: &SettingValues) -> &'static str {
    ArenaId::from_setting(settings.get(ARENA_SETTING))
        .layout()
        .thumbnail
}

/// The order the shootout's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShootoutSystems {
    /// Walk, roll and aim the gunners from this tick's input.
    Walk,
    /// Spawn centre pickups and award them to gunners walking over them.
    Pickups,
    /// Spawn paint balls for gunners firing this tick.
    Fire,
    /// Move paint balls along their lines and resolve wall and gunner hits.
    MoveBalls,
    /// Fire paint mortars, and hit the gunners near where their bombs land.
    Mortars,
    /// Shrink the sudden-death safe zone and damage gunners outside it.
    Zone,
    /// End the shootout when at most one gunner remains.
    Finish,
}

/// Registers the shootout's replicated components, input and game logic.
pub struct ShootoutPlugin;

impl Plugin for ShootoutPlugin {
    fn build(&self, app: &mut App) {
        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            team::ShootoutTeamPlugin,
            gunner::GunnerPlugin,
            roll::RollPlugin,
            shootout_input::ShootoutInputPlugin,
            movement::MovementPlugin,
            pickups::PickupsPlugin,
            shots::ShotsPlugin,
            mortar::MortarPlugin,
            zone::ZonePlugin,
            round::RoundPlugin,
        ));
        app.configure_sets(
            FixedUpdate,
            (
                ShootoutSystems::Walk,
                ShootoutSystems::Pickups,
                ShootoutSystems::Fire,
                ShootoutSystems::MoveBalls,
                ShootoutSystems::Mortars,
                ShootoutSystems::Zone,
                ShootoutSystems::Finish,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        // Nobody walks or shoots, and the pickup and sudden-death clocks wait, until the
        // countdown is over. The rest keeps running, so a shootout can still be abandoned then.
        app.configure_sets(
            FixedUpdate,
            (
                ShootoutSystems::Walk,
                ShootoutSystems::Pickups,
                ShootoutSystems::Fire,
                ShootoutSystems::Zone,
            )
                .distributive_run_if(has_started),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::config::PAINT_BALL_BOUNCES;
    use super::{BOUNCE_SETTING, paint_ball_bounces};
    use smocka_shared::minigames::settings::SettingValues;

    #[test]
    fn paint_balls_bounce_unless_the_host_turns_it_off() {
        crate::register();
        let setting = BOUNCE_SETTING.setting();
        assert_eq!(setting.name, "Paintball bounce");
        assert_eq!(setting.label(0), "Off");
        assert_eq!(setting.label(1), "On");

        let mut settings = SettingValues::default();
        assert_eq!(paint_ball_bounces(&settings), PAINT_BALL_BOUNCES);
        settings.set(BOUNCE_SETTING, 0);
        assert_eq!(paint_ball_bounces(&settings), 0);
        settings.set(BOUNCE_SETTING, 1);
        assert_eq!(paint_ball_bounces(&settings), PAINT_BALL_BOUNCES);
    }
}
