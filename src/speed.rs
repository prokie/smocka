//! Measures uncapped frame times for a few seconds in each minigame with bots, then closes the
//! game: `cargo run -- --speed=<folder> [--only=racing,sumo] [--seconds=5]`. Only in development
//! builds. `speed.py` runs it, saves results per commit, and compares runs.
//!
//! Runs the real windowed game with `VSync` off, the software FPS cap off, fixed 1280×720
//! resolution, silent audio, and four active players (host + three bots). For each minigame, waits
//! for shaders to finish compiling and a brief settle period so startup spikes don't pollute
//! steady-state frame times, then records every frame's real wall-clock duration.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bevy::audio::Volume;
use bevy::input::InputSystems;
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::window::{PresentMode, PrimaryWindow};

use crate::app_state::AppState;
use crate::balance::{json_str, selected_games};
use crate::bots::{BotNamesInOrder, ChangeBots, MinigameBrainsPlugin};
use crate::config::network::HOST_ADDR;
use crate::display::{DisplaySettings, FpsCap};
use crate::minigames::Minigame;
use crate::minigames::countdown::has_started;
use crate::network::{HostSession, LanDiscoveryConfig, RelayConfig};
use crate::players::Player;
use crate::profile::LocalProfile;
use crate::session::{ReturnToLobby, SessionPhase, StartMinigame, VoteSkip};
use crate::shots::{
    WaitingShaders, count_shaders, file_name, ignore_input, keep_window_out_of_the_way,
};
use crate::updater::UpdateSettings;

/// Default seconds of live gameplay recorded per minigame.
pub const DEFAULT_SECONDS: f64 = 5.0;

/// Window size for consistent GPU workload across machines and runs.
const SIZE: UVec2 = UVec2::new(1280, 720);
const NAME: &str = "Ada";
const BOTS: usize = 3;
/// Warm up shared resources and shader cache before starting benchmarks.
const WARM_UP: Duration = Duration::from_secs(3);
/// Let a minigame run briefly after shaders settle before recording frames.
const SETTLE: Duration = Duration::from_secs(1);
/// Shader-free frames required before starting the measurement window.
const CALM_FRAMES: u32 = 10;
/// Maximum real time to wait for any non-measurement step before giving up.
const PATIENCE: Duration = Duration::from_secs(30);

/// See the [module docs](self). Must be added after everything else, as it overrides settings.
pub struct SpeedPlugin {
    /// Where to write `results.json`. Must exist.
    pub folder: PathBuf,
    /// Only benchmark minigames matching any of these substrings. Empty for all.
    pub only: Vec<String>,
    /// How many seconds of live frames to record per minigame.
    pub seconds: f64,
}

impl Plugin for SpeedPlugin {
    fn build(&self, app: &mut App) {
        let games = selected_games(&self.only);
        assert!(!games.is_empty(), "no minigames matched {:?}", self.only);

        let measure = Duration::from_secs_f64(self.seconds.max(1.0));
        let total = games.len();
        let steps = build_script(&games, measure);

        app.insert_resource(Script {
            steps: steps.into(),
            waited: Duration::ZERO,
            folder: self.folder.clone(),
            seconds: self.seconds,
            total,
            done: 0,
            results: Vec::with_capacity(total),
        });
        app.init_resource::<FrameRecorder>();

        // Disable VSync, software FPS cap, networking discovery, and audio for clean, reproducible
        // uncapped frame-time measurements.
        app.insert_resource(DisplaySettings {
            fullscreen: false,
            vsync: false,
            fps_cap: FpsCap::Uncapped,
            show_fps: false,
            ..DisplaySettings::default()
        });
        app.insert_resource(LocalProfile { name: NAME.into() });
        app.insert_resource(BotNamesInOrder);
        app.insert_resource(RelayConfig::disabled());
        app.insert_resource(LanDiscoveryConfig::disabled());
        app.insert_resource(UpdateSettings {
            check_for_updates: false,
        });
        app.insert_resource(GlobalVolume::new(Volume::SILENT));

        app.add_plugins(MinigameBrainsPlugin);

        let mut windows = app
            .world_mut()
            .query_filtered::<&mut Window, With<PrimaryWindow>>();
        for mut window in windows.iter_mut(app.world_mut()) {
            window.resizable = false;
            window.present_mode = PresentMode::AutoNoVsync;
            window.resolution.set_scale_factor_override(Some(1.0));
            window.resolution.set_physical_resolution(SIZE.x, SIZE.y);
        }

        app.add_systems(First, ignore_input.before(PickingSystems::Input));
        app.add_systems(PreUpdate, run_script.after(InputSystems));
        app.add_systems(PostUpdate, keep_window_out_of_the_way);
        app.add_systems(Last, record_frame_time);

        let waiting = WaitingShaders::default();
        app.insert_resource(waiting.clone());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(waiting);
            render_app.add_systems(Render, count_shaders.in_set(RenderSystems::Cleanup));
        }
    }
}

/// Active frame-time recorder running in [`Last`].
#[derive(Resource, Default)]
struct FrameRecorder {
    active: bool,
    last_frame: Option<Instant>,
    samples_ms: Vec<f64>,
}

impl FrameRecorder {
    fn start(&mut self) {
        self.active = true;
        self.last_frame = Some(Instant::now());
        self.samples_ms.clear();
    }

    fn pause(&mut self) {
        self.active = false;
        self.last_frame = None;
    }

    fn resume(&mut self) {
        self.active = true;
        self.last_frame = Some(Instant::now());
    }

    fn finish(&mut self) -> Vec<f64> {
        self.active = false;
        self.last_frame = None;
        std::mem::take(&mut self.samples_ms)
    }

    fn recorded_secs(&self) -> f64 {
        self.samples_ms.iter().sum::<f64>() / 1000.0
    }
}

fn record_frame_time(mut recorder: ResMut<FrameRecorder>) {
    if !recorder.active {
        return;
    }
    let now = Instant::now();
    if let Some(prev) = recorder.last_frame {
        recorder
            .samples_ms
            .push(now.saturating_duration_since(prev).as_secs_f64() * 1000.0);
    }
    recorder.last_frame = Some(now);
}

/// Summarized frame-time metrics for one minigame.
#[derive(Debug, Clone)]
pub struct MinigameSpeed {
    pub slug: String,
    pub name: String,
    pub frames: usize,
    pub recorded_secs: f64,
    pub median_ms: f64,
    pub slowest_1pct_ms: f64,
}

impl MinigameSpeed {
    /// Compute median and slowest 1% (mean of the slowest 1% of frames) from `samples_ms`.
    pub fn from_samples(game: Minigame, mut samples_ms: Vec<f64>) -> Self {
        let frames = samples_ms.len();
        let recorded_secs = samples_ms.iter().sum::<f64>() / 1000.0;
        let (median_ms, slowest_1pct_ms) = summarize_samples(&mut samples_ms);
        Self {
            slug: file_name(game),
            name: game.info().name.to_string(),
            frames,
            recorded_secs,
            median_ms,
            slowest_1pct_ms,
        }
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"game\":{},\"name\":{},\"frames\":{},\"recorded_secs\":{:.3},\
            \"median_ms\":{:.4},\"slowest_1pct_ms\":{:.4}}}",
            json_str(&self.slug),
            json_str(&self.name),
            self.frames,
            self.recorded_secs,
            self.median_ms,
            self.slowest_1pct_ms,
        )
    }
}

/// Returns `(median_ms, slowest_1pct_ms)` for `samples_ms` (sorting in place).
/// `slowest_1pct_ms` is the arithmetic mean of the slowest `ceil(1%)` frames.
pub fn summarize_samples(samples_ms: &mut [f64]) -> (f64, f64) {
    if samples_ms.is_empty() {
        return (0.0, 0.0);
    }
    samples_ms.sort_by(f64::total_cmp);
    let n = samples_ms.len();
    let median = if n.is_multiple_of(2) {
        0.5 * (samples_ms[n / 2 - 1] + samples_ms[n / 2])
    } else {
        samples_ms[n / 2]
    };
    let tail_count = (n as f64 * 0.01).ceil().max(1.0) as usize;
    let tail = &samples_ms[n - tail_count..];
    let slowest_1pct = tail.iter().sum::<f64>() / tail.len() as f64;
    (median, slowest_1pct)
}

type Action = Box<dyn FnMut(&mut World) + Send + Sync>;
type Check = Box<dyn FnMut(&mut World) -> bool + Send + Sync>;

enum Step {
    Do(Action),
    Until(String, Check),
    Run(Duration),
    Measure(MeasureState),
}

struct MeasureState {
    game: Minigame,
    target: Duration,
    stage: MeasureStage,
    calm: u32,
    settle_left: Duration,
    restarting: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MeasureStage {
    WaitShaders,
    Settle,
    Recording,
}

impl Step {
    fn run(action: impl FnMut(&mut World) + Send + Sync + 'static) -> Self {
        Self::Do(Box::new(action))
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
}

fn build_script(games: &[Minigame], measure: Duration) -> Vec<Step> {
    let mut steps = vec![
        Step::Run(WARM_UP),
        Step::run(|world| {
            if let Err(error) = (HostSession { addr: HOST_ADDR }).apply(world) {
                error!("Can't host for speed benchmark: {error}");
            }
        }),
        Step::Until(
            "hosting (is another game on this computer hosting already?)".into(),
            Box::new(|world| *world.resource::<State<AppState>>().get() == AppState::InSession),
        ),
        Step::until_phase(SessionPhase::Lobby),
    ];

    for bot in 1..=BOTS {
        steps.push(Step::run(|world| ChangeBots(1).apply(world)));
        steps.push(Step::Until(
            format!("bot {bot} to join"),
            Box::new(move |world| world.query::<&Player>().iter(world).len() == bot + 1),
        ));
    }

    for &game in games {
        steps.push(Step::run(move |world| StartMinigame(game).apply(world)));
        if game.info().max_players <= BOTS {
            steps.push(Step::until_phase(SessionPhase::NextMatch));
            steps.push(Step::run(|world| VoteSkip.apply(world)));
        }
        steps.push(Step::until_phase(SessionPhase::Playing(game)));
        if game != Minigame::Mimic {
            steps.push(Step::Until(
                format!("{game:?}'s countdown to end"),
                Box::new(|world| world.run_system_cached(has_started).unwrap_or(false)),
            ));
        }
        steps.push(Step::Measure(MeasureState {
            game,
            target: measure,
            stage: MeasureStage::WaitShaders,
            calm: 0,
            settle_left: SETTLE,
            restarting: false,
        }));
        steps.push(Step::run(|world| ReturnToLobby.apply(world)));
        steps.push(Step::until_phase(SessionPhase::Lobby));
    }

    steps
}

#[derive(Resource)]
struct Script {
    steps: VecDeque<Step>,
    waited: Duration,
    folder: PathBuf,
    seconds: f64,
    total: usize,
    done: usize,
    results: Vec<MinigameSpeed>,
}

fn run_script(world: &mut World) {
    world.resource_scope(|world, mut script: Mut<Script>| {
        let script = &mut *script;
        script.waited += world.resource::<Time<Real>>().delta();
        while let Some(step) = script.steps.front_mut() {
            let (done, waiting_for, reset_patience) = match step {
                Step::Do(action) => {
                    action(world);
                    (true, String::new(), false)
                }
                Step::Until(what, check) => (check(world), what.clone(), false),
                Step::Run(left) => {
                    *left = left.saturating_sub(world.resource::<Time<Real>>().delta());
                    (left.is_zero(), "warm-up".into(), false)
                }
                Step::Measure(state) => {
                    let (finished, label, alive) = step_measure(world, state);
                    if finished {
                        let samples = world.resource_mut::<FrameRecorder>().finish();
                        let summary = MinigameSpeed::from_samples(state.game, samples);
                        script.done += 1;
                        println!(
                            "Measured {} of {}: {} — median {:.2} ms, slowest 1% {:.2} ms ({} frames)",
                            script.done,
                            script.total,
                            summary.name,
                            summary.median_ms,
                            summary.slowest_1pct_ms,
                            summary.frames
                        );
                        script.results.push(summary);
                    }
                    (finished, label, alive)
                }
            };
            world.flush();
            if done {
                script.steps.pop_front();
                script.waited = Duration::ZERO;
            } else {
                if reset_patience {
                    script.waited = Duration::ZERO;
                } else if script.waited > PATIENCE {
                    error!("Gave up benchmarking: waited too long for {waiting_for}");
                    script.steps.clear();
                    world.write_message(AppExit::error());
                }
                return;
            }
        }

        if let Err(err) = write_results(&script.folder, script.seconds, &script.results) {
            error!("Failed to save speed results: {err}");
            world.write_message(AppExit::error());
        } else {
            world.write_message(AppExit::Success);
        }
    });
}

/// Advance one minigame's benchmark state. Returns `(done, waiting_label, reset_patience)`.
fn step_measure(world: &mut World, state: &mut MeasureState) -> (bool, String, bool) {
    let phase = world
        .get_resource::<State<SessionPhase>>()
        .map(|s| *s.get());

    // If a short minigame (e.g. Shootout or Sumo) ended before we gathered the target seconds of
    // frames, pause recording, return to lobby and start another round to top up.
    if phase != Some(SessionPhase::Playing(state.game)) {
        world.resource_mut::<FrameRecorder>().pause();
        match phase {
            Some(SessionPhase::Lobby) => {
                StartMinigame(state.game).apply(world);
                state.restarting = true;
            }
            Some(SessionPhase::NextMatch) => {
                VoteSkip.apply(world);
                state.restarting = true;
            }
            Some(SessionPhase::Results) => {
                ReturnToLobby.apply(world);
                state.restarting = true;
            }
            _ => {}
        }
        return (false, format!("{:?} to restart", state.game), false);
    }

    if state.restarting {
        let started =
            state.game == Minigame::Mimic || world.run_system_cached(has_started).unwrap_or(false);
        if !started {
            return (false, format!("{:?} restart countdown", state.game), false);
        }
        state.restarting = false;
        if state.stage == MeasureStage::Recording {
            world.resource_mut::<FrameRecorder>().resume();
        }
    }

    match state.stage {
        MeasureStage::WaitShaders => {
            if world.resource::<WaitingShaders>().0.load(Ordering::Relaxed) == 0 {
                state.calm += 1;
            } else {
                state.calm = 0;
            }
            if state.calm >= CALM_FRAMES {
                state.stage = MeasureStage::Settle;
            }
            (false, format!("shaders for {:?}", state.game), false)
        }
        MeasureStage::Settle => {
            state.settle_left = state
                .settle_left
                .saturating_sub(world.resource::<Time<Real>>().delta());
            if state.settle_left.is_zero() {
                world.resource_mut::<FrameRecorder>().start();
                state.stage = MeasureStage::Recording;
            }
            (false, format!("{:?} to settle", state.game), false)
        }
        MeasureStage::Recording => {
            let recorded = world.resource::<FrameRecorder>().recorded_secs();
            let finished = recorded >= state.target.as_secs_f64();
            (finished, format!("{:?} frame samples", state.game), true)
        }
    }
}

fn write_results(
    folder: &std::path::Path,
    seconds: f64,
    results: &[MinigameSpeed],
) -> std::io::Result<()> {
    let entries = results
        .iter()
        .map(MinigameSpeed::to_json)
        .collect::<Vec<_>>()
        .join(",\n    ");
    let json = format!(
        "{{\n  \"resolution\": [1280, 720],\n  \"seconds_per_game\": {seconds:.2},\n  \"minigames\": [\n    {entries}\n  ]\n}}\n"
    );
    std::fs::write(folder.join("results.json"), json)
}

#[cfg(test)]
mod tests {
    use super::summarize_samples;

    #[test]
    fn summarize_samples_computes_median_and_slowest_one_percent() {
        let mut samples: Vec<f64> = (1..=100).map(f64::from).collect();
        let (median, slow) = summarize_samples(&mut samples);
        assert!((median - 50.5).abs() < 1e-6);
        // Slowest 1% of 100 samples is the 1 slowest frame (100.0).
        assert!((slow - 100.0).abs() < 1e-6);

        let mut samples2: Vec<f64> = (1..=200).map(f64::from).collect();
        let (median2, slow2) = summarize_samples(&mut samples2);
        assert!((median2 - 100.5).abs() < 1e-6);
        // Slowest 1% of 200 samples is the mean of 199.0 and 200.0 = 199.5.
        assert!((slow2 - 199.5).abs() < 1e-6);
    }

    #[test]
    fn summarize_samples_handles_empty() {
        let mut empty: Vec<f64> = Vec::new();
        assert_eq!(summarize_samples(&mut empty), (0.0, 0.0));
    }
}
