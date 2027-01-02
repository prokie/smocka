//! Takes a picture of every menu and minigame, then closes the game:
//! `cargo run -- --shots=<folder>`. Only in development builds. `shots.py` runs it, and
//! compares the pictures of two versions of the game.
//!
//! It plays the real game, as a host with three bots. `script` lists what to press or start
//! before each picture; a new screen gets its picture there.
//!
//! Most menus come out the same every time, so that a difference between two versions is a change to
//! the game: everything is set to its defaults, bots have the same names, keyboard and mouse are
//! ignored, and the clock stands still at `CLOCK` while the picture is taken. Minigames don't:
//! they're random, and played live. Neither do the few menus that show something random.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::harness::{
    BOTS, CALM_FRAMES, CustomStepOutcome, ScriptStep, advance_steps, configure_capture_app,
    file_name, push_join_bots, set_clock_held,
};
use crate::app_state::AppState;
use crate::menu::MenuButton;
use crate::minigames::Minigame;
use crate::minigames::countdown::has_started;
use crate::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use crate::minigames::shader_preload::WaitingShaders;
use crate::minigames::shooter3d::ShooterInput;
use crate::minigames::shooter3d::body::{Health, RespawnAt, Shooter};
use crate::minigames::shooter3d::config::RESPAWN_DELAY;
use crate::minigames::shooter3d::round::Scoreboard;
use crate::party::board::BoardState;
use crate::party::{PartyRules, StartParty};
use crate::players::Player;
use crate::session::{CurrentPhase, SessionPhase, StartMinigame, VoteSkip};

/// The size of the window, and so of the pictures, in pixels.
const SIZE: UVec2 = UVec2::new(1280, 720);
/// How long the game runs before the first picture, to load what every screen uses.
const WARM_UP: Duration = Duration::from_secs(4);
/// How long a screen is open before its picture, for its animations to end and its models to load.
const SETTLE: Duration = Duration::from_millis(1500);
/// How long a minigame is played before its picture.
const PLAY: Duration = Duration::from_millis(2500);
/// How long after a knockout its picture is: once the player lies still, and before they're back.
const KNOCKED_OUT: Duration = Duration::from_millis(1100);
/// How long Icefall Keep is played before each of its other pictures, of how the siege goes.
const SIEGE: Duration = Duration::from_secs(20);

type Step = ScriptStep<Picture>;

/// See the [module docs](self). Must be added after everything else, as it overrides settings.
pub struct ShotsPlugin {
    /// Where to save the pictures, as `<name>.png`, and `pictures.txt`, which lists their names in
    /// order, with " random" after those that differ every time. Must exist.
    pub folder: PathBuf,
    /// Take only the pictures with any of these in their names. Empty for all of them.
    pub only: Vec<String>,
}

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        let steps = script(&self.only);
        let names: Vec<&str> = steps.iter().filter_map(picture_name).collect();
        assert!(!names.is_empty(), "no picture's name has {:?}", self.only);
        let list = self.folder.join("pictures.txt");
        let lines: String = steps.iter().filter_map(picture_line).collect();
        std::fs::write(&list, lines)
            .unwrap_or_else(|error| panic!("can't write {}: {error}", list.display()));

        app.insert_resource(Script {
            total: names.len(),
            taken: 0,
            waited: Duration::ZERO,
            steps: steps.into(),
            folder: self.folder.clone(),
        });

        configure_capture_app(app, SIZE, true, false);
        app.add_systems(PreUpdate, run_script.after(InputSystems));
    }
}

struct Picture {
    name: String,
    /// Whether to stop the clock for it.
    still: bool,
    /// How many frames in a row have been drawn without waiting for shaders.
    calm: u32,
    /// The [`Screenshot`], once it's being taken. Bevy despawns it when it's saved.
    shot: Option<Entity>,
}

/// A picture of a screen that looks the same every time.
fn still(name: impl Into<String>) -> Step {
    Step::Custom(Picture {
        name: name.into(),
        still: true,
        calm: 0,
        shot: None,
    })
}

/// A picture that's different every time: of the game being played, or of a screen with something
/// random on it.
fn random(name: impl Into<String>) -> Step {
    Step::Custom(Picture {
        name: name.into(),
        still: false,
        calm: 0,
        shot: None,
    })
}

fn picture_line(step: &Step) -> Option<String> {
    match step {
        Step::Custom(Picture { name, still, .. }) if *still => Some(format!("{name}\n")),
        Step::Custom(Picture { name, .. }) => Some(format!("{name} random\n")),
        _ => None,
    }
}

fn picture_name(step: &Step) -> Option<&str> {
    match step {
        Step::Custom(picture) => Some(&picture.name),
        _ => None,
    }
}

/// Everything to do for the pictures with any of `only` in their names, or for all of them if it's
/// empty.
fn script(only: &[String]) -> Vec<Step> {
    let wanted = |name: &str| only.is_empty() || only.iter().any(|part| name.contains(part));
    // Leaves out unwanted pictures, and groups without a wanted one.
    let pick = |groups: Vec<Vec<Step>>| -> Vec<Step> {
        groups
            .into_iter()
            .filter(|group| group.iter().filter_map(picture_name).any(wanted))
            .flatten()
            .filter(|step| picture_name(step).is_none_or(wanted))
            .collect()
    };

    let mut steps = vec![Step::RunVirtual(WARM_UP)];
    steps.extend(pick(main_menu()));
    let in_session = pick(session());
    if !in_session.is_empty() {
        steps.extend(host_with_bots());
        steps.extend(in_session);
    }
    steps
}

/// The pictures of a screen that `open` opens and `close` closes.
fn overlay(name: &str, open: MenuButton, close: MenuButton) -> Vec<Step> {
    vec![
        Step::press(open),
        Step::RunVirtual(SETTLE),
        still(name),
        Step::press(close),
    ]
}

/// Groups of steps that each start and end in the main menu.
fn main_menu() -> Vec<Vec<Step>> {
    vec![
        vec![still("menu-main")],
        overlay(
            "menu-controls",
            MenuButton::Controls,
            MenuButton::CloseControls,
        ),
        overlay(
            "menu-display",
            MenuButton::Display,
            MenuButton::CloseDisplay,
        ),
        overlay("menu-sound", MenuButton::Sound, MenuButton::CloseSound),
    ]
}

/// From the main menu to a lobby with [`BOTS`] bots, who join one at a time so that they're always
/// in the same order.
fn host_with_bots() -> Vec<Step> {
    let mut steps = vec![
        Step::press(MenuButton::Host),
        Step::Until(
            "hosting (is another game on this computer hosting already?)".into(),
            Box::new(|world| *world.resource::<State<AppState>>().get() == AppState::InSession),
        ),
    ];
    push_join_bots(&mut steps, BOTS);
    steps
}

/// Groups of steps that each start and end in the lobby.
fn session() -> Vec<Vec<Step>> {
    let mut groups = vec![
        vec![Step::RunVirtual(SETTLE), still("lobby")],
        overlay(
            "lobby-party-games",
            MenuButton::PartyGames,
            MenuButton::ClosePartyGames,
        ),
        overlay(
            "lobby-minigame-settings",
            MenuButton::MinigameSettings(Minigame::Racing),
            MenuButton::CloseMinigameSettings,
        ),
        vec![
            Step::run(|world| {
                let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
                keys.press(KeyCode::Escape);
            }),
            Step::RunVirtual(SETTLE),
            Step::run(|world| {
                let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
                keys.release(KeyCode::Escape);
            }),
            still("session-menu"),
            Step::press(MenuButton::CloseSessionMenu),
        ],
    ];
    groups.extend(Minigame::ALL.map(minigame));
    groups.push(after_a_minigame());
    groups.push(party());
    groups
}

/// `game`'s setup screen, and `game` being played.
fn minigame(game: Minigame) -> Vec<Step> {
    let name = file_name(game);
    let mut steps = vec![
        Step::press(MenuButton::OpenSetup(game)),
        Step::until_phase(SessionPhase::Setup(game)),
        Step::RunVirtual(SETTLE),
        if matches!(game, Minigame::Melee | Minigame::IcefallKeep) {
            // Bots pick their weapons and heroes.
            random(format!("setup-{name}"))
        } else {
            still(format!("setup-{name}"))
        },
        Step::press(MenuButton::Start(game)),
    ];
    if game.info().max_players <= BOTS {
        // Too many players for one match, so it's a tournament.
        steps.extend([
            Step::until_phase(SessionPhase::NextMatch),
            Step::RunVirtual(SETTLE),
            // Who meets whom, and the bots' bets.
            random(format!("next-match-{name}")),
            Step::run(|world| VoteSkip.apply(world)),
        ]);
    }
    steps.push(Step::until_phase(SessionPhase::Playing(game)));
    // Mimic has no countdown. Its picture is of everyone listening, before the microphone is used.
    if game != Minigame::Mimic {
        steps.push(Step::Until(
            format!("{game:?}'s countdown to end"),
            Box::new(|world| world.run_system_cached(has_started).unwrap_or(false)),
        ));
    }
    steps.extend([Step::RunVirtual(PLAY), random(format!("play-{name}"))]);
    if game == Minigame::IcefallKeep {
        for part in 1..=3 {
            steps.extend([
                Step::RunVirtual(SIEGE),
                random(format!("siege-{part}-{name}")),
            ]);
        }
    }
    if game == Minigame::Shooter3d {
        steps.extend([
            Step::run(|world| world.run_system_cached(knock_yourself_out).unwrap_or(())),
            Step::RunVirtual(KNOCKED_OUT),
            random(format!("knocked-out-{name}")),
        ]);
    }
    steps.extend(Step::return_to_lobby());
    steps
}

/// 3D Shooter: have a bot knock this peer's own player out, wherever they both are.
fn knock_yourself_out(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut boards: Query<&mut Scoreboard>,
    mut own: Query<(&Shooter, &mut Health, &mut RespawnAt), With<InputMarker<ShooterInput>>>,
    others: Query<&Shooter, Without<InputMarker<ShooterInput>>>,
) {
    let (Ok(mut board), Ok((you, mut health, mut respawn_at)), Some(bot)) =
        (boards.single_mut(), own.single_mut(), others.iter().next())
    else {
        return;
    };
    let wait = RESPAWN_DELAY.as_secs_f32() / fixed.timestep().as_secs_f32();
    health.remaining = 0;
    respawn_at.0 = Some(timeline.tick() + wait as i32);
    board.record_knockout(bot.owner, you.owner);
}

/// What's shown after a minigame.
fn after_a_minigame() -> Vec<Step> {
    let mut steps = vec![
        Step::run(|world| StartMinigame(Minigame::Racing).apply(world)),
        Step::until_phase(SessionPhase::Playing(Minigame::Racing)),
        Step::run(end_minigame),
        Step::until_phase(SessionPhase::Results),
        Step::RunVirtual(SETTLE),
        still("results"),
    ];
    steps.extend(Step::return_to_lobby());
    steps
}

/// The board and the screens of a party.
fn party() -> Vec<Step> {
    let mut steps = vec![
        Step::run(|world| {
            // So that it's always the same one that comes up.
            world.resource_mut::<PartyRules>().games = vec![Minigame::Racing];
            StartParty.apply(world);
        }),
        Step::until_phase(SessionPhase::Board),
        Step::RunVirtual(PLAY),
        random("party-board"),
        Step::run(|world| {
            set_board_standings(world);
            go_to(world, SessionPhase::NextRound);
        }),
        Step::until_phase(SessionPhase::NextRound),
        Step::RunVirtual(SETTLE),
        still("party-next-round"),
        Step::run(|world| go_to(world, SessionPhase::PartyOver)),
        Step::until_phase(SessionPhase::PartyOver),
        Step::RunVirtual(SETTLE),
        still("party-over"),
    ];
    steps.extend(Step::return_to_lobby());
    steps
}

/// Has the host go straight to `phase`, without waiting for what normally comes before it.
fn go_to(world: &mut World, phase: SessionPhase) {
    for mut current in world.query::<&mut CurrentPhase>().iter_mut(world) {
        current.0 = phase;
    }
}

/// Give everyone on the party's board a score of their own, in the order they joined.
fn set_board_standings(world: &mut World) {
    for mut board in world.query::<&mut BoardState>().iter_mut(world) {
        board.players.sort_by_key(|player| player.number);
        for (player, bolts) in board.players.iter_mut().zip([20, 15, 10, 5]) {
            player.batteries = bolts / 10;
            player.bolts = bolts;
        }
    }
}

/// End the minigame being played, with everyone placed in the order they joined.
fn end_minigame(world: &mut World) {
    let mut players: Vec<Player> = world.query::<&Player>().iter(world).cloned().collect();
    players.sort_by_key(|player| player.number);
    let placements = players
        .iter()
        .zip(1..)
        .map(|(player, place)| Placement::new(player, place))
        .collect();
    world.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary: "3 laps".into(),
    }));
}

/// The steps left to do.
#[derive(Resource)]
struct Script {
    steps: VecDeque<Step>,
    /// How long the first of them has taken so far, in real time.
    waited: Duration,
    folder: PathBuf,
    total: usize,
    taken: usize,
}

/// Do as many steps as can be done this frame, and close the game after the last.
fn run_script(world: &mut World) {
    world.resource_scope(|world, mut script: Mut<Script>| {
        let script = &mut *script;
        let folder = &script.folder;
        let total = script.total;
        let taken = &mut script.taken;
        let finished = advance_steps(
            world,
            &mut script.steps,
            &mut script.waited,
            "taking pictures",
            |world, picture| {
                let path = folder.join(format!("{}.png", picture.name));
                let done = take(world, picture, path);
                if done {
                    *taken += 1;
                    // For whoever runs this. The log goes to stderr.
                    println!("Picture {} of {total}: {}", *taken, picture.name);
                }
                let waiting_for = if picture.shot.is_none() {
                    format!("the shaders for {} (does one have an error?)", picture.name)
                } else {
                    format!("{} to be saved", picture.name)
                };
                CustomStepOutcome {
                    done,
                    waiting_for,
                    reset_patience: false,
                }
            },
        );
        if finished && script.taken == script.total {
            world.write_message(AppExit::Success);
        }
    });
}

/// Go on taking `picture`. Returns whether it's saved.
fn take(world: &mut World, picture: &mut Picture, path: PathBuf) -> bool {
    if let Some(shot) = picture.shot {
        let saved = world.get_entity(shot).is_err();
        if saved {
            set_clock_held(world, false);
        }
        return saved;
    }
    set_clock_held(world, picture.still);
    if world.resource::<WaitingShaders>().is_idle() {
        picture.calm += 1;
    } else {
        picture.calm = 0;
    }
    if picture.calm >= CALM_FRAMES {
        let mut shot = world.spawn(Screenshot::primary_window());
        shot.observe(save_to_disk(path));
        picture.shot = Some(shot.id());
    }
    false
}

#[cfg(test)]
mod tests {
    use super::super::harness::file_name;
    use super::{Step, picture_name, script};
    use crate::minigames::{Minigame, register_all};

    fn names(only: &[&str]) -> Vec<String> {
        register_all();
        let only: Vec<String> = only.iter().map(ToString::to_string).collect();
        let steps = script(&only);
        steps
            .iter()
            .filter_map(picture_name)
            .map(Into::into)
            .collect()
    }

    #[test]
    fn every_minigame_is_in_the_pictures() {
        let names = names(&[]);
        for game in Minigame::ALL {
            for screen in ["setup", "play"] {
                let name = format!("{screen}-{}", file_name(game));
                assert!(names.contains(&name), "{name}");
            }
        }
    }

    #[test]
    fn every_picture_has_its_own_name() {
        let mut names = names(&[]);
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn only_the_wanted_pictures_are_taken() {
        assert_eq!(names(&["racing"]), ["setup-racing", "play-racing"]);
        assert_eq!(
            names(&["menu-sound", "play-sumo"]),
            ["menu-sound", "play-sumo"]
        );
        assert!(names(&["no such picture"]).is_empty());
    }

    #[test]
    fn main_menu_pictures_need_no_session() {
        register_all();
        let steps = script(&["menu-main".into()]);
        assert!(!steps.iter().any(|step| matches!(step, Step::Until(..))));
    }
}
