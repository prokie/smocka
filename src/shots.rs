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
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bevy::app::RunFixedMainLoopSystems;
use bevy::audio::Volume;
use bevy::input::InputSystems;
use bevy::input::gamepad::RawGamepadEvent;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseWheel};
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::time::TimeSystems;
use bevy::ui_widgets::Activate;
use bevy::window::{CursorGrabMode, CursorOptions, PresentMode, PrimaryWindow, WindowEvent};
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use crate::app_state::AppState;
use crate::bots::{BotNamesInOrder, ChangeBots};
use crate::menu::MenuButton;
use crate::minigames::Minigame;
use crate::minigames::countdown::has_started;
use crate::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use crate::minigames::shooter3d::ShooterInput;
use crate::minigames::shooter3d::body::{Health, RespawnAt, Shooter};
use crate::minigames::shooter3d::config::RESPAWN_DELAY;
use crate::minigames::shooter3d::round::Scoreboard;
use crate::minigames::water::StylizedWaterMaterial;
use crate::minigames::wind_sway::WindSwayMaterial;
use crate::network::{LanDiscoveryConfig, RelayConfig};
use crate::party::board::BoardState;
use crate::party::{PartyRules, StartParty};
use crate::players::Player;
use crate::profile::LocalProfile;
use crate::session::{CurrentPhase, ReturnToLobby, SessionPhase, StartMinigame, VoteSkip};
use crate::updater::UpdateSettings;

/// The size of the window, and so of the pictures, in pixels.
const SIZE: UVec2 = UVec2::new(1280, 720);
/// What this player is called.
const NAME: &str = "Ada";
/// How many bots join.
const BOTS: usize = 3;
/// The time since startup that menus are drawn at: it's what moves the scene behind them.
const CLOCK: Duration = Duration::from_secs(20);
/// How long the game runs before the first picture, to load what every screen uses.
const WARM_UP: Duration = Duration::from_secs(4);
/// How long a screen is open before its picture, for its animations to end and its models to load.
const SETTLE: Duration = Duration::from_millis(1500);
/// How long a minigame is played before its picture.
const PLAY: Duration = Duration::from_millis(2500);
/// How long after a knockout its picture is: once the player lies still, and before they're back.
const KNOCKED_OUT: Duration = Duration::from_millis(1100);
/// How many frames in a row must be drawn without waiting for shaders before a picture is taken.
/// The count comes from the renderer, which is a frame or two behind.
const CALM_FRAMES: u32 = 10;
/// How long any one step may take, in real time. Something is wrong if it takes longer.
const PATIENCE: Duration = Duration::from_secs(30);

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
        let names: Vec<&str> = steps.iter().filter_map(Step::picture).collect();
        assert!(!names.is_empty(), "no picture's name has {:?}", self.only);
        let list = self.folder.join("pictures.txt");
        let lines: String = steps.iter().filter_map(Step::listed).collect();
        std::fs::write(&list, lines)
            .unwrap_or_else(|error| panic!("can't write {}: {error}", list.display()));

        app.insert_resource(Script {
            total: names.len(),
            taken: 0,
            waited: Duration::ZERO,
            steps: steps.into(),
            folder: self.folder.clone(),
        });

        // Nothing that depends on who runs this, or on what else is on their network.
        app.insert_resource(LocalProfile { name: NAME.into() });
        app.insert_resource(BotNamesInOrder);
        app.insert_resource(RelayConfig::disabled());
        app.insert_resource(LanDiscoveryConfig::disabled());
        app.insert_resource(UpdateSettings {
            check_for_updates: false,
        });
        app.insert_resource(GlobalVolume::new(Volume::SILENT));
        let mut windows = app
            .world_mut()
            .query_filtered::<&mut Window, With<PrimaryWindow>>();
        for mut window in windows.iter_mut(app.world_mut()) {
            window.resizable = false;
            window.resolution.set_scale_factor_override(Some(1.0));
            window.resolution.set_physical_resolution(SIZE.x, SIZE.y);
        }

        app.init_resource::<ClockHeld>();
        app.add_systems(
            First,
            (
                hold_clock.after(TimeSystems),
                ignore_input.before(PickingSystems::Input),
            ),
        );
        app.add_systems(
            RunFixedMainLoop,
            hold_clock.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
        app.add_systems(PreUpdate, run_script.after(InputSystems));
        app.add_systems(
            PostUpdate,
            (keep_window_out_of_the_way, hold_water_and_wind),
        );

        let waiting = WaitingShaders::default();
        app.insert_resource(waiting.clone());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(waiting);
            render_app.add_systems(Render, count_shaders.in_set(RenderSystems::Cleanup));
        }
    }
}

type Action = Box<dyn FnMut(&mut World) + Send + Sync>;
type Check = Box<dyn FnMut(&mut World) -> bool + Send + Sync>;

/// One thing to do on the way to the pictures.
enum Step {
    Do(Action),
    /// Wait until this is so. The text says what, for when it never is.
    Until(String, Check),
    /// Press this button in a menu, once it's there.
    Press(MenuButton),
    /// Let the game go on for this long.
    Run(Duration),
    Take(Picture),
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

impl Step {
    fn run(action: impl FnMut(&mut World) + Send + Sync + 'static) -> Self {
        Self::Do(Box::new(action))
    }

    /// A picture of a screen that looks the same every time.
    fn still(name: impl Into<String>) -> Self {
        Self::Take(Picture {
            name: name.into(),
            still: true,
            calm: 0,
            shot: None,
        })
    }

    /// A picture that's different every time: of the game being played, or of a screen with
    /// something random on it.
    fn random(name: impl Into<String>) -> Self {
        Self::Take(Picture {
            name: name.into(),
            still: false,
            calm: 0,
            shot: None,
        })
    }

    fn until_phase(phase: SessionPhase) -> Self {
        Self::Until(
            format!("{phase:?}"),
            Box::new(move |world| {
                world
                    .get_resource::<State<SessionPhase>>()
                    .is_some_and(|state| *state.get() == phase)
            }),
        )
    }

    /// The line for this step's picture in `pictures.txt`, if it takes one.
    fn listed(&self) -> Option<String> {
        match self {
            Self::Take(Picture { name, still, .. }) if *still => Some(format!("{name}\n")),
            Self::Take(Picture { name, .. }) => Some(format!("{name} random\n")),
            _ => None,
        }
    }

    /// The name of the picture this step takes, if it takes one.
    fn picture(&self) -> Option<&str> {
        match self {
            Self::Take(picture) => Some(&picture.name),
            _ => None,
        }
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
            .filter(|group| group.iter().filter_map(Step::picture).any(wanted))
            .flatten()
            .filter(|step| step.picture().is_none_or(wanted))
            .collect()
    };

    let mut steps = vec![Step::Run(WARM_UP)];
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
        Step::Press(open),
        Step::Run(SETTLE),
        Step::still(name),
        Step::Press(close),
    ]
}

/// Groups of steps that each start and end in the main menu.
fn main_menu() -> Vec<Vec<Step>> {
    vec![
        vec![Step::still("menu-main")],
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
        Step::Press(MenuButton::Host),
        Step::Until(
            "hosting (is another game on this computer hosting already?)".into(),
            Box::new(|world| *world.resource::<State<AppState>>().get() == AppState::InSession),
        ),
    ];
    for bot in 1..=BOTS {
        steps.push(Step::run(|world| ChangeBots(1).apply(world)));
        steps.push(Step::Until(
            format!("bot {bot} to join"),
            Box::new(move |world| world.query::<&Player>().iter(world).len() == bot + 1),
        ));
    }
    steps
}

/// Groups of steps that each start and end in the lobby.
fn session() -> Vec<Vec<Step>> {
    let mut groups = vec![
        vec![Step::Run(SETTLE), Step::still("lobby")],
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
            Step::Run(SETTLE),
            Step::run(|world| {
                let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
                keys.release(KeyCode::Escape);
            }),
            Step::still("session-menu"),
            Step::Press(MenuButton::CloseSessionMenu),
        ],
    ];
    groups.extend(Minigame::ALL.map(minigame));
    groups.push(after_a_minigame());
    groups.push(party());
    groups
}

fn back_to_the_lobby() -> [Step; 2] {
    [
        Step::run(|world| ReturnToLobby.apply(world)),
        Step::until_phase(SessionPhase::Lobby),
    ]
}

/// `game`'s setup screen, and `game` being played.
fn minigame(game: Minigame) -> Vec<Step> {
    let name = file_name(game);
    let mut steps = vec![
        Step::Press(MenuButton::OpenSetup(game)),
        Step::until_phase(SessionPhase::Setup(game)),
        Step::Run(SETTLE),
        if game == Minigame::Melee {
            // Bots pick their weapons.
            Step::random(format!("setup-{name}"))
        } else {
            Step::still(format!("setup-{name}"))
        },
        Step::Press(MenuButton::Start(game)),
    ];
    if game.info().max_players <= BOTS {
        // Too many players for one match, so it's a tournament.
        steps.extend([
            Step::until_phase(SessionPhase::NextMatch),
            Step::Run(SETTLE),
            // Who meets whom, and the bots' bets.
            Step::random(format!("next-match-{name}")),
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
    steps.extend([Step::Run(PLAY), Step::random(format!("play-{name}"))]);
    if game == Minigame::Shooter3d {
        steps.extend([
            Step::run(|world| world.run_system_cached(knock_yourself_out).unwrap_or(())),
            Step::Run(KNOCKED_OUT),
            Step::random(format!("knocked-out-{name}")),
        ]);
    }
    steps.extend(back_to_the_lobby());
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
        Step::Run(SETTLE),
        Step::still("results"),
    ];
    steps.extend(back_to_the_lobby());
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
        Step::Run(PLAY),
        Step::random("party-board"),
        Step::run(|world| {
            set_board_standings(world);
            go_to(world, SessionPhase::NextRound);
        }),
        Step::until_phase(SessionPhase::NextRound),
        Step::Run(SETTLE),
        Step::still("party-next-round"),
        Step::run(|world| go_to(world, SessionPhase::PartyOver)),
        Step::until_phase(SessionPhase::PartyOver),
        Step::Run(SETTLE),
        Step::still("party-over"),
    ];
    steps.extend(back_to_the_lobby());
    steps
}

/// `game` in a picture's name: `CurveFever` is `curve-fever`.
pub(crate) fn file_name(game: Minigame) -> String {
    let mut name = String::new();
    for letter in format!("{game:?}").chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.extend(letter.to_lowercase());
    }
    name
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
        script.waited += world.resource::<Time<Real>>().delta();
        while let Some(step) = script.steps.front_mut() {
            let (done, waiting_for) = match step {
                Step::Do(action) => {
                    action(world);
                    (true, String::new())
                }
                Step::Until(what, check) => (check(world), what.clone()),
                Step::Press(button) => (press(world, *button), format!("a {button:?} button")),
                Step::Run(left) => {
                    *left = left.saturating_sub(world.resource::<Time<Virtual>>().delta());
                    (left.is_zero(), "the clock".into())
                }
                Step::Take(picture) => {
                    let path = script.folder.join(format!("{}.png", picture.name));
                    let done = take(world, picture, path);
                    if done {
                        script.taken += 1;
                        // For whoever runs this. The log goes to stderr.
                        println!(
                            "Picture {} of {}: {}",
                            script.taken, script.total, picture.name
                        );
                    }
                    let waiting_for = if picture.shot.is_none() {
                        format!("the shaders for {} (does one have an error?)", picture.name)
                    } else {
                        format!("{} to be saved", picture.name)
                    };
                    (done, waiting_for)
                }
            };
            world.flush();
            if done {
                script.steps.pop_front();
                script.waited = Duration::ZERO;
            } else {
                if script.waited > PATIENCE {
                    error!("Gave up taking pictures: waited too long for {waiting_for}");
                    script.steps.clear();
                    world.write_message(AppExit::error());
                }
                return;
            }
        }
        if script.taken == script.total {
            world.write_message(AppExit::Success);
        }
    });
}

/// Press `button`. Returns whether it was there.
fn press(world: &mut World, button: MenuButton) -> bool {
    let entity = world
        .query::<(Entity, &MenuButton)>()
        .iter(world)
        .find_map(|(entity, found)| (*found == button).then_some(entity));
    if let Some(entity) = entity {
        world.trigger(Activate { entity });
    }
    entity.is_some()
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
    if world.resource::<WaitingShaders>().0.load(Ordering::Relaxed) == 0 {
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

/// Whether the clock stands still at [`CLOCK`].
#[derive(Resource, Default)]
pub(crate) struct ClockHeld(pub(crate) bool);

pub(crate) fn set_clock_held(world: &mut World, held: bool) {
    world.resource_mut::<ClockHeld>().0 = held;
    let mut time = world.resource_mut::<Time<Virtual>>();
    if held {
        time.pause();
    } else {
        time.unpause();
    }
}

/// While the clock is held, [`Time<Virtual>`] is paused, so nothing moves on. This also has
/// everything see the same time since startup. It's put back by itself: Bevy copies it from
/// `Time<Virtual>` twice each frame, which is why this runs twice too.
pub(crate) fn hold_clock(held: Res<ClockHeld>, mut time: ResMut<Time>) {
    if held.0 {
        *time = Time::default();
        time.advance_to(CLOCK);
        // No time since the last frame.
        time.advance_by(Duration::ZERO);
    }
}

/// Water and wind keep their own time, so they're held at [`CLOCK`] too.
pub(crate) fn hold_water_and_wind(
    held: Res<ClockHeld>,
    mut water: ResMut<Assets<StylizedWaterMaterial>>,
    mut wind: ResMut<Assets<WindSwayMaterial>>,
) {
    if held.0 {
        for (_, material) in water.iter_mut() {
            material.extension.params.x = CLOCK.as_secs_f32();
        }
        for (_, material) in wind.iter_mut() {
            material.extension.params.x = CLOCK.as_secs_f32();
        }
    }
}

/// Ignore the keyboard, the mouse and gamepads, so that using the computer meanwhile (or where the
/// pointer happens to be) doesn't change the pictures.
pub(crate) fn ignore_input(
    mut window: ResMut<Messages<WindowEvent>>,
    mut keys: ResMut<Messages<KeyboardInput>>,
    mut buttons: ResMut<Messages<MouseButtonInput>>,
    mut motion: ResMut<Messages<MouseMotion>>,
    mut wheel: ResMut<Messages<MouseWheel>>,
    mut gamepads: ResMut<Messages<RawGamepadEvent>>,
) {
    window.clear();
    keys.clear();
    buttons.clear();
    motion.clear();
    wheel.clear();
    gamepads.clear();
}

/// Leave the pointer alone, which some minigames keep in the window, and keep drawing while the
/// window is covered, which with `VSync` some systems don't.
pub(crate) fn keep_window_out_of_the_way(
    window: Single<(&mut Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let (mut window, mut cursor) = window.into_inner();
    if window.physical_cursor_position().is_some() {
        window.set_physical_cursor_position(None);
    }
    if window.present_mode != PresentMode::AutoNoVsync {
        window.present_mode = PresentMode::AutoNoVsync;
    }
    if cursor.grab_mode != CursorGrabMode::None || !cursor.visible {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

/// How many shaders are still being made. Bevy leaves out what needs them until they're ready.
#[derive(Resource, Default, Clone)]
pub(crate) struct WaitingShaders(pub(crate) Arc<AtomicUsize>);

pub(crate) fn count_shaders(cache: Res<PipelineCache>, waiting: Res<WaitingShaders>) {
    waiting
        .0
        .store(cache.waiting_pipelines().count(), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::{Step, file_name, script};
    use crate::minigames::{Minigame, register_all};

    fn names(only: &[&str]) -> Vec<String> {
        register_all();
        let only: Vec<String> = only.iter().map(ToString::to_string).collect();
        let steps = script(&only);
        steps
            .iter()
            .filter_map(Step::picture)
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
