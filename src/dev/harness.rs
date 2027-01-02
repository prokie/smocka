//! Shared helpers for the windowed and headless development harnesses (`shots`, `thumbnails`,
//! `speed`, and `balance`).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bevy::app::RunFixedMainLoopSystems;
use bevy::audio::Volume;
use bevy::input::gamepad::RawGamepadEvent;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseWheel};
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::time::TimeSystems;
use bevy::ui_widgets::Activate;
use bevy::window::{CursorGrabMode, CursorOptions, PresentMode, PrimaryWindow, WindowEvent};

use crate::app_state::AppState;
use crate::bots::{BotNamesInOrder, ChangeBots, MinigameBrainsPlugin};
use crate::config::network::HOST_ADDR;
use crate::display::DisplaySettings;
use crate::menu::MenuButton;
use crate::minigames::Minigame;
use crate::minigames::countdown::has_started;
use crate::minigames::water::StylizedWaterMaterial;
use crate::minigames::wind_sway::WindSwayMaterial;
use crate::network::{HostSession, LanDiscoveryConfig, RelayConfig};
use crate::players::Player;
use crate::profile::LocalProfile;
use crate::session::{ReturnToLobby, SessionPhase, VoteSkip};
use crate::updater::UpdateSettings;

/// Default host player name used by deterministic capture and benchmark runs.
pub(crate) const HOST_NAME: &str = "Ada";
/// Default number of bots joining the host (4 players total).
pub(crate) const BOTS: usize = 3;
/// The time since startup menus are frozen at while taking deterministic pictures.
pub(crate) const CLOCK: Duration = Duration::from_secs(20);
/// Consecutive frames with zero pending shader pipelines before capturing or measuring.
pub(crate) const CALM_FRAMES: u32 = 10;
/// Maximum real time allowed for any single scripted step before aborting.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) type Action = Box<dyn FnMut(&mut World) + Send + Sync>;
pub(crate) type Check = Box<dyn FnMut(&mut World) -> bool + Send + Sync>;

/// Generic step in a scripted windowed dev run (`shots`, `thumbnails`, `speed`).
pub(crate) enum ScriptStep<C> {
    Do(Action),
    /// Wait until predicate returns `true`. The string describes what is waited for on timeout.
    Until(String, Check),
    /// Wait for a duration in [`Time<Virtual>`].
    RunVirtual(Duration),
    /// Wait for a duration in [`Time<Real>`].
    RunReal(Duration),
    /// Harness-specific step (screenshot, thumbnail capture, or frame-time benchmark).
    Custom(C),
}

impl<C> ScriptStep<C> {
    pub(crate) fn run(action: impl FnMut(&mut World) + Send + Sync + 'static) -> Self {
        Self::Do(Box::new(action))
    }

    pub(crate) fn until_phase(phase: SessionPhase) -> Self {
        Self::Until(
            format!("{phase:?}"),
            Box::new(move |world| {
                world
                    .get_resource::<State<SessionPhase>>()
                    .is_some_and(|state| *state.get() == phase)
            }),
        )
    }

    pub(crate) fn press(button: MenuButton) -> Self {
        Self::Until(
            format!("a {button:?} button"),
            Box::new(move |world| press_menu_button(world, button)),
        )
    }

    pub(crate) fn return_to_lobby() -> [Self; 2] {
        [
            Self::run(|world| ReturnToLobby.apply(world)),
            Self::until_phase(SessionPhase::Lobby),
        ]
    }
}

/// Steps to host a session directly (without clicking menu buttons) and join `bots` bots in order.
pub(crate) fn host_and_join_bots<C>(
    warm_up: Duration,
    bots: usize,
    label: &'static str,
) -> Vec<ScriptStep<C>> {
    let mut steps = vec![
        ScriptStep::RunReal(warm_up),
        ScriptStep::run(move |world| {
            if let Err(error) = (HostSession { addr: HOST_ADDR }).apply(world) {
                error!("Can't host for {label}: {error}");
            }
        }),
        ScriptStep::Until(
            "hosting (is another game on this computer hosting already?)".into(),
            Box::new(|world| *world.resource::<State<AppState>>().get() == AppState::InSession),
        ),
        ScriptStep::until_phase(SessionPhase::Lobby),
    ];
    push_join_bots(&mut steps, bots);
    steps
}

/// Append steps that add `bots` bots one at a time so their order and names are deterministic.
pub(crate) fn push_join_bots<C>(steps: &mut Vec<ScriptStep<C>>, bots: usize) {
    for bot in 1..=bots {
        steps.push(ScriptStep::run(|world| ChangeBots(1).apply(world)));
        steps.push(ScriptStep::Until(
            format!("bot {bot} to join"),
            Box::new(move |world| world.query::<&Player>().iter(world).len() == bot + 1),
        ));
    }
}

/// Append steps to wait for a started minigame to pass any tournament screen and countdown.
pub(crate) fn push_wait_playing<C>(steps: &mut Vec<ScriptStep<C>>, game: Minigame, bots: usize) {
    if game.info().max_players <= bots {
        steps.push(ScriptStep::until_phase(SessionPhase::NextMatch));
        steps.push(ScriptStep::run(|world| VoteSkip.apply(world)));
    }
    steps.push(ScriptStep::until_phase(SessionPhase::Playing(game)));
    if game != Minigame::Mimic {
        steps.push(ScriptStep::Until(
            format!("{game:?}'s countdown to end"),
            Box::new(|world| world.run_system_cached(has_started).unwrap_or(false)),
        ));
    }
}

/// Result of advancing a custom step in [`advance_steps`].
pub(crate) struct CustomStepOutcome {
    pub(crate) done: bool,
    pub(crate) waiting_for: String,
    pub(crate) reset_patience: bool,
}

/// Advance `steps` until blocked, timed out, or finished. Returns `true` when all steps have
/// completed; returns `false` if still waiting or after aborting on timeout (having written
/// [`AppExit::error`]).
pub(crate) fn advance_steps<C>(
    world: &mut World,
    steps: &mut VecDeque<ScriptStep<C>>,
    waited: &mut Duration,
    label: &str,
    mut handle_custom: impl FnMut(&mut World, &mut C) -> CustomStepOutcome,
) -> bool {
    *waited += world.resource::<Time<Real>>().delta();
    while let Some(step) = steps.front_mut() {
        let outcome = match step {
            ScriptStep::Do(action) => {
                action(world);
                CustomStepOutcome {
                    done: true,
                    waiting_for: String::new(),
                    reset_patience: false,
                }
            }
            ScriptStep::Until(what, check) => CustomStepOutcome {
                done: check(world),
                waiting_for: what.clone(),
                reset_patience: false,
            },
            ScriptStep::RunVirtual(left) => {
                let passed = world.resource::<Time<Virtual>>().delta();
                *left = left.saturating_sub(passed);
                CustomStepOutcome {
                    done: left.is_zero(),
                    waiting_for: "the clock".into(),
                    // However long the wait is, it's only stuck once the clock stands still.
                    reset_patience: !passed.is_zero(),
                }
            }
            ScriptStep::RunReal(left) => {
                *left = left.saturating_sub(world.resource::<Time<Real>>().delta());
                CustomStepOutcome {
                    done: left.is_zero(),
                    waiting_for: "warm-up".into(),
                    reset_patience: false,
                }
            }
            ScriptStep::Custom(custom) => handle_custom(world, custom),
        };
        world.flush();
        if outcome.done {
            steps.pop_front();
            *waited = Duration::ZERO;
        } else {
            if outcome.reset_patience {
                *waited = Duration::ZERO;
            } else if *waited > PATIENCE {
                error!(
                    "Gave up {label}: waited too long for {}",
                    outcome.waiting_for
                );
                steps.clear();
                world.write_message(AppExit::error());
            }
            return false;
        }
    }
    true
}

/// Configure a windowed app for deterministic automated capture or benchmarking.
pub(crate) fn configure_capture_app(
    app: &mut App,
    size: UVec2,
    hold_clock_enabled: bool,
    with_brains: bool,
) {
    app.insert_resource(LocalProfile {
        name: HOST_NAME.into(),
    });
    app.insert_resource(BotNamesInOrder);
    app.insert_resource(RelayConfig::disabled());
    app.insert_resource(LanDiscoveryConfig::disabled());
    app.insert_resource(UpdateSettings {
        check_for_updates: false,
    });
    app.insert_resource(GlobalVolume::new(Volume::SILENT));
    // The graphics card doesn't decide on the quality, so that every computer draws the same.
    let mut display = app.world_mut().resource_mut::<DisplaySettings>();
    display.high_quality_chosen = Some(display.high_quality);

    if with_brains {
        app.add_plugins(MinigameBrainsPlugin);
    }

    let mut windows = app
        .world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>();
    for mut window in windows.iter_mut(app.world_mut()) {
        window.resizable = false;
        window.resolution.set_scale_factor_override(Some(1.0));
        window.resolution.set_physical_resolution(size.x, size.y);
    }

    app.add_systems(First, ignore_input.before(PickingSystems::Input));
    app.add_systems(PostUpdate, keep_window_out_of_the_way);

    if hold_clock_enabled {
        app.init_resource::<ClockHeld>();
        app.add_systems(First, hold_clock.after(TimeSystems));
        app.add_systems(
            RunFixedMainLoop,
            hold_clock.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
        app.add_systems(PostUpdate, hold_water_and_wind);
    }

    let waiting = WaitingShaders::default();
    app.insert_resource(waiting.clone());
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.insert_resource(waiting);
        render_app.add_systems(Render, count_shaders.in_set(RenderSystems::Cleanup));
    }
}

/// Press `button` in the UI if present, returning whether it was found.
pub(crate) fn press_menu_button(world: &mut World, button: MenuButton) -> bool {
    let entity = world
        .query::<(Entity, &MenuButton)>()
        .iter(world)
        .find_map(|(entity, found)| (*found == button).then_some(entity));
    if let Some(entity) = entity {
        world.trigger(Activate { entity });
    }
    entity.is_some()
}

/// `game` in a file or slug name: `CurveFever` becomes `curve-fever`.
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

/// Filter [`Minigame::ALL`] by substring match against either slug (`curve-fever`) or display name.
pub(crate) fn selected_games(only: &[String]) -> Vec<Minigame> {
    Minigame::ALL
        .into_iter()
        .filter(|&game| {
            if only.is_empty() {
                return true;
            }
            let slug = file_name(game);
            let display = game.info().name.to_lowercase();
            only.iter().any(|needle| {
                let needle = needle.trim().to_lowercase();
                !needle.is_empty() && (slug.contains(&needle) || display.contains(&needle))
            })
        })
        .collect()
}

/// Format `value` as an escaped JSON string literal.
pub(crate) fn json_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Format `values` as a JSON array of escaped string literals.
pub(crate) fn json_str_list(values: &[String]) -> String {
    let inner = values
        .iter()
        .map(|v| json_str(v))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{inner}]")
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

/// While the clock is held, [`Time<Virtual>`] is paused so nothing moves on, and everything sees
/// the same elapsed time since startup.
pub(crate) fn hold_clock(held: Res<ClockHeld>, mut time: ResMut<Time>) {
    if held.0 {
        *time = Time::default();
        time.advance_to(CLOCK);
        time.advance_by(Duration::ZERO);
    }
}

/// Water and wind shaders keep their own time, so freeze them at [`CLOCK`] too.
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

/// Ignore keyboard, mouse, and gamepad events so host activity doesn't perturb automated runs.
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

/// Keep the cursor unlocked and `VSync` disabled so automated captures keep rendering when occluded.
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

/// Number of shader pipelines still compiling in the render world.
#[derive(Resource, Default, Clone)]
pub(crate) struct WaitingShaders(pub(crate) Arc<AtomicUsize>);

impl WaitingShaders {
    pub(crate) fn is_idle(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 0
    }
}

pub(crate) fn count_shaders(cache: Res<PipelineCache>, waiting: Res<WaitingShaders>) {
    waiting
        .0
        .store(cache.waiting_pipelines().count(), Ordering::Relaxed);
}
