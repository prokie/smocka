//! Obstacle Course: a simultaneous 3D floating sky-parkour race for 2–8 players across a
//! procedurally assembled multi-stage gauntlet of sweeper bars, wall pistons, moving stepping
//! stones, swinging pendulum hammers, conveyor/boost lanes with bumper pillars, spinning
//! turntables, and trampoline bounce pads. First across the finish line wins.

pub mod bot;
pub mod config;
pub mod course;
pub mod course_input;
pub mod movement;
pub mod run;
pub mod runner;
pub mod sounds;
pub mod spectate;
mod visuals;

pub use course_input::CourseInput;
pub use visuals::ObstacleCourseVisualsPlugin;

use bevy::prelude::*;

use config::{BUMPS_LABELS, CourseLength, HAZARD_LABELS, HazardSpeed, LENGTH_LABELS, MAX_PLAYERS};
use smocka_shared::controls::{ControlInfo, Verb};
use smocka_shared::minigames::settings::{Setting, SettingId};
use smocka_shared::minigames::{Minigame, MinigameInfo};
use smocka_shared::session::SessionPhase;

/// The phase Obstacle Course is played in.
pub const PHASE: SessionPhase = SessionPhase::Playing(Minigame::ObstacleCourse);

/// What the session and the menus need to know about Obstacle Course.
pub const INFO: MinigameInfo = MinigameInfo {
    name: "Obstacle Course",
    summary: "Sprint, jump, and dive across floating sky obstacles — first across wins.",
    goal: "REACH THE FINISH!",
    controls_hint: "WASD / Arrows run · Space jump · E dive",
    min_players: 2,
    max_players: MAX_PLAYERS,
    thumbnail: "minigames/obstacle_course/thumbnail.png",
    assets: &["minigames/obstacle_course", "minigames/dodge"],
    settings: &[
        Setting {
            name: "Course",
            min: 0,
            max: LENGTH_LABELS.len() as u32 - 1,
            default: CourseLength::Medium as u32,
            labels: &LENGTH_LABELS,
        },
        Setting {
            name: "Obstacles",
            min: 0,
            max: HAZARD_LABELS.len() as u32 - 1,
            default: HazardSpeed::Normal as u32,
            labels: &HAZARD_LABELS,
        },
        Setting {
            name: "Player bumps",
            min: 0,
            max: BUMPS_LABELS.len() as u32 - 1,
            default: 1,
            labels: &BUMPS_LABELS,
        },
    ],
    controls: &[
        ControlInfo {
            verb: Verb::Up,
            name: "Run forward",
        },
        ControlInfo {
            verb: Verb::Down,
            name: "Run back",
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
        ControlInfo {
            verb: Verb::Interact,
            name: "Dive",
        },
    ],
};

/// Registers this minigame's [`INFO`]: see [`Minigame::register`].
pub fn register() {
    Minigame::ObstacleCourse.register(INFO, |_| INFO.thumbnail);
}

/// How long the gauntlet is (`0` = Short, `1` = Medium, `2` = Long).
pub const LENGTH_SETTING: SettingId = SettingId::new(Minigame::ObstacleCourse, 0);

/// How fast obstacles move (`0` = Calm, `1` = Normal, `2` = Wild).
pub const HAZARDS_SETTING: SettingId = SettingId::new(Minigame::ObstacleCourse, 1);

/// Whether runners shove each other on contact (`0` = Off, `1` = On).
pub const BUMPS_SETTING: SettingId = SettingId::new(Minigame::ObstacleCourse, 2);

/// The order Obstacle Course's game logic runs in each `FixedUpdate` tick.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum ObstacleSystems {
    /// Step runner movement, platform carry, bounce pads, hazards, checkpoints, and fall respawns.
    Move,
    /// Push overlapping runners apart and apply dive shoves when `Player bumps` is enabled.
    Bump,
    /// Host only: detect finish-line crossings and start the grace countdown.
    Judge,
    /// Host only: end the run once everyone finishes or the grace timer expires.
    Finish,
}

/// Registers Obstacle Course's replicated components, input, physics and run logic.
pub struct ObstacleCoursePlugin;

impl Plugin for ObstacleCoursePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedUpdate,
            (
                ObstacleSystems::Move,
                ObstacleSystems::Bump,
                ObstacleSystems::Judge,
                ObstacleSystems::Finish,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );

        // Order matters: replicated types must be registered in the same order everywhere.
        app.add_plugins((
            course::CoursePlugin,
            runner::RunnerPlugin,
            course_input::CourseInputPlugin,
            run::RunPlugin,
            movement::MovementPlugin,
            spectate::SpectatePlugin,
        ));
    }
}
