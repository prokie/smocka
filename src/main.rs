// Release builds on Windows run without a console window next to the game. Debug builds keep it,
// for the logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::audio::Volume;
use bevy::ecs::error::warn;
use bevy::prelude::*;
use bevy::window::{Monitor, PrimaryMonitor, PrimaryWindow, WindowPosition};
use smocka::bots::{BotsAtStart, BrainPlugin, MAX_SEATS};
use smocka::config::network::{DEFAULT_RELAY_ADDR, HOST_ADDR, SERVER_ADDR};
use smocka::display::DisplaySettings;
use smocka::menu::MenuPlugin;
use smocka::network::{
    HostSession, JoinRoomSession, JoinSession, JoinTarget, LagPreset, LanDiscoveryConfig,
    RelayConfig, SimulatedLag, parse_join_target,
};
use smocka::profile::{LastAddress, LocalProfile, clean_name};
use smocka::{SmockaPlugin, camera, display, logging, minigames, music, sound, window_icon};

/// What to do at startup, from the command line.
enum Launch {
    /// `cargo run`: show the main menu.
    Menu,
    /// `cargo run -- host`: host straight away.
    Host,
    /// `cargo run -- join [code|address]`: join straight away (default: a host on this machine).
    Join(JoinTarget),
}

/// Where to put the window, to test two players side by side: the left or right half
/// (`--left` / `--right`) of the primary monitor, or of another one with `--secondary`. Removed
/// once the window is placed.
///
/// Only works where apps may place their own windows: X11, Windows and macOS, but not Wayland
/// (`tools/dev.sh` runs the game on X11 for this).
#[derive(Resource, Debug, Clone, Copy)]
struct ScreenHalf {
    side: Side,
    /// Use the first monitor (from the left) that isn't the primary one, if there is one.
    secondary: bool,
}

#[derive(Debug, Clone, Copy)]
enum Side {
    Left,
    Right,
}

/// Physical pixels to leave free below the window, for its title bar and a desktop panel.
const SCREEN_HALF_MARGIN: u32 = 100;

fn main() -> AppExit {
    // Before any plugin: `MenuPlugin` loads the saved controls while it's built, which reads what
    // every minigame registers.
    minigames::register_all();

    let (flags, positional): (Vec<String>, Vec<String>) = std::env::args()
        .skip(1)
        .partition(|arg| arg.starts_with("--"));
    let has = |name: &str| flags.iter().any(|flag| flag == name);
    let side = if has("--left") {
        Some(Side::Left)
    } else if has("--right") {
        Some(Side::Right)
    } else {
        None
    };
    let half = side.map(|side| ScreenHalf {
        side,
        secondary: has("--secondary"),
    });
    // `--mute` plays without sound, so two copies on one machine (`tools/dev.sh`) aren't heard twice.
    let mute = has("--mute");
    // `--headless` runs a networked peer without a window or GPU rendering (for multi-player dev).
    let headless = has("--headless");
    // Without a window there's nobody to play, so a headless peer plays by itself, unless `--idle`
    // tells it to just stand there.
    let idle = has("--idle");
    // `--bots=3` has three bots join the session you host. More can be added in the lobby.
    let bots = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--bots="))
        .map(|count| match count.parse::<usize>() {
            Ok(count) if count < MAX_SEATS => BotsAtStart(count),
            _ => {
                eprintln!(
                    "Not a number of --bots: {count} (use 0 to {})",
                    MAX_SEATS - 1
                );
                std::process::exit(2);
            }
        });
    // `--lag` (or `--lag=good`, `--lag=average`, `--lag=poor`) makes the connection worse than it
    // is, to try the game as if over the internet. See `smocka::network::SimulatedLag`.
    let lag = flags.iter().find_map(|flag| match flag.as_str() {
        "--lag" => Some(LagPreset::default()),
        _ => flag.strip_prefix("--lag=").map(|name| {
            LagPreset::parse(name).unwrap_or_else(|| {
                eprintln!("Not a --lag preset: {name} (use good, average or poor)");
                std::process::exit(2);
            })
        }),
    });
    // `--name=Ada` plays as "Ada" this time, without changing the saved name.
    let name = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--name="))
        .map(clean_name);
    // `--relay=host:port` overrides the default relay; `--relay=off` disables room codes (LAN only).
    let relay_spec = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--relay="))
        .unwrap_or(DEFAULT_RELAY_ADDR)
        .to_string();
    // `--balance=<file>` plays minigames headlessly with bots as fast as the CPU can run, writing
    // per-round outcomes as JSON Lines. See `smocka::balance`; `balance.py` runs it.
    #[cfg(feature = "dev")]
    if let Some(output) = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--balance="))
    {
        let only: Vec<String> = flags
            .iter()
            .find_map(|flag| flag.strip_prefix("--only="))
            .map(|names| names.split(',').map(Into::into).collect())
            .unwrap_or_default();
        let rounds = match flags.iter().find_map(|flag| flag.strip_prefix("--rounds=")) {
            Some(value) => match value.parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    eprintln!("Not a positive number of --rounds: {value}");
                    std::process::exit(2);
                }
            },
            None => smocka::balance::DEFAULT_ROUNDS,
        };
        return smocka::balance::run(std::path::PathBuf::from(output), only, rounds);
    }

    // `--shots=<folder>` takes pictures of the menus and minigames, and `--only=racing,lobby` just
    // those with any of these in their names. See `smocka::shots`; `shots.py` runs it.
    #[cfg(feature = "dev")]
    let shots = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--shots="))
        .map(|folder| {
            let folder = std::path::PathBuf::from(folder);
            smocka::profile::keep_settings_in(folder.join("settings"));
            let only = flags.iter().find_map(|flag| flag.strip_prefix("--only="));
            smocka::shots::ShotsPlugin {
                folder,
                only: only
                    .map(|names| names.split(',').map(Into::into).collect())
                    .unwrap_or_default(),
            }
        });
    // `--speed=<folder>` measures frame times in each minigame with bots (VSync and FPS cap off).
    // See `smocka::speed`; `speed.py` runs it and compares commits.
    #[cfg(feature = "dev")]
    let speed = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--speed="))
        .map(|folder| {
            let folder = std::path::PathBuf::from(folder);
            smocka::profile::keep_settings_in(folder.join("settings"));
            let only = flags.iter().find_map(|flag| flag.strip_prefix("--only="));
            let seconds = match flags
                .iter()
                .find_map(|flag| flag.strip_prefix("--seconds="))
            {
                Some(value) => match value.parse::<f64>() {
                    Ok(secs) if secs.is_finite() && secs >= 1.0 => secs,
                    _ => {
                        eprintln!("Not a valid --seconds value: {value} (use >= 1.0)");
                        std::process::exit(2);
                    }
                },
                None => smocka::speed::DEFAULT_SECONDS,
            };
            smocka::speed::SpeedPlugin {
                folder,
                only: only
                    .map(|names| names.split(',').map(Into::into).collect())
                    .unwrap_or_default(),
                seconds,
            }
        });
    // `--thumbnails=<folder>` captures the lobby thumbnails of every 3D minigame (and its tracks
    // or arenas) without the HUD. See `smocka::thumbnails`; `thumbnails.py` runs it.
    #[cfg(feature = "dev")]
    let thumbnails = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--thumbnails="))
        .map(|folder| {
            let folder = std::path::PathBuf::from(folder);
            smocka::profile::keep_settings_in(folder.join("settings"));
            let only = flags.iter().find_map(|flag| flag.strip_prefix("--only="));
            smocka::thumbnails::ThumbnailsPlugin {
                folder,
                only: only
                    .map(|names| names.split(',').map(Into::into).collect())
                    .unwrap_or_default(),
            }
        });
    let mut args = positional.into_iter();
    let launch = match args.next().as_deref() {
        Some("host") => Launch::Host,
        Some("join") => match args.next() {
            Some(typed) => match parse_join_target(&typed) {
                Some(target) => Launch::Join(target),
                None => {
                    eprintln!("Not an address or 4-letter room code: {typed}");
                    std::process::exit(2);
                }
            },
            None => Launch::Join(JoinTarget::Direct(SERVER_ADDR)),
        },
        _ => Launch::Menu,
    };

    if headless && matches!(launch, Launch::Menu) {
        eprintln!("--headless requires `host` or `join`");
        std::process::exit(2);
    }
    if bots.is_some() && matches!(launch, Launch::Join(_)) {
        eprintln!("--bots is for hosting: only the host can add bots");
        std::process::exit(2);
    }

    let mut app = App::new();
    if headless {
        app.add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(
                1.0 / 60.0,
            ))),
            logging::log_plugin(),
            bevy::input::InputPlugin,
            bevy::state::app::StatesPlugin,
            SmockaPlugin,
        ));
        if idle {
            info!("Running headless, without playing (--idle)");
        } else {
            info!("Running headless, playing by itself");
            app.add_plugins(BrainPlugin);
        }
    } else {
        // Single-file release builds (`--no-default-features`) read all art and sound straight from
        // the executable instead of a sibling `assets/` folder. Must run before `DefaultPlugins`.
        #[cfg(not(feature = "dev"))]
        smocka::embedded_assets::register_default_source(&mut app);
        app.add_plugins((
            DefaultPlugins
                .set(logging::log_plugin())
                // Smooth filtering for the 1080p art (see `config::display::ART_SCALE`).
                .set(ImagePlugin::default_linear())
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        // Bevy's default is the executable's name, which has the version in releases.
                        title: "Smocka".into(),
                        ..default()
                    }),
                    ..default()
                }),
            camera::CameraPlugin,
            minigames::MinigameVisualsPlugin,
            smocka::party::BoardVisualsPlugin,
            // Loads saved settings, so before `SoundPlugin` and `DisplayPlugin`, which only add
            // defaults.
            MenuPlugin,
            sound::SoundPlugin,
            music::MusicPlugin,
            display::DisplayPlugin,
            window_icon::WindowIconPlugin,
            SmockaPlugin,
        ));
    }

    logging::install_panic_log_hook();
    if let Some(log) = app.world().get_resource::<logging::ActiveLogFile>() {
        info!("Logging to {}", log.0.display());
    }

    let relay_config = RelayConfig::from_endpoint(&relay_spec);
    info!("Relay endpoint: {}", relay_config.describe());
    app.insert_resource(relay_config);
    app.insert_resource(LanDiscoveryConfig::enabled());

    if let Some(lag) = lag {
        info!("Lag is on (--lag={lag}): sessions will be slower than this network is");
        app.insert_resource(SimulatedLag::from(lag));
    }
    if mute && !headless {
        info!("Sound is off (--mute)");
        app.insert_resource(GlobalVolume::new(Volume::SILENT));
    }
    if let Some(name) = name {
        app.insert_resource(LocalProfile { name });
    }
    if let Some(bots) = bots {
        app.insert_resource(bots);
    }
    // If the join fails, the main menu offers the same address again, without saving it.
    if let Launch::Join(JoinTarget::Direct(addr)) = launch {
        app.insert_resource(LastAddress(addr.to_string()));
    }
    if let Some(half) = half
        && !headless
    {
        app.insert_resource(half);
        // Side-by-side dev windows stay windowed without overwriting the saved fullscreen setting.
        let mut display = *app.world().resource::<DisplaySettings>();
        display.fullscreen = false;
        app.insert_resource(display);
        app.add_systems(Update, place_window.run_if(resource_exists::<ScreenHalf>));
    }

    #[cfg(feature = "dev")]
    if let Some(shots) = shots {
        app.add_plugins(shots);
    }
    #[cfg(feature = "dev")]
    if let Some(speed) = speed {
        app.add_plugins(speed);
    }
    #[cfg(feature = "dev")]
    if let Some(thumbnails) = thumbnails {
        app.add_plugins(thumbnails);
    }

    app.add_systems(Startup, move |mut commands: Commands| match launch {
        Launch::Menu => {}
        // A failure stays in the main menu, which shows why.
        Launch::Host => commands.queue_handled(HostSession { addr: HOST_ADDR }, warn),
        Launch::Join(JoinTarget::Direct(addr)) => {
            commands.queue_handled(JoinSession { addr }, warn);
        }
        Launch::Join(JoinTarget::RoomCode(code)) => {
            commands.queue_handled(JoinRoomSession { code }, warn);
        }
    });

    app.run()
}

/// Size and move the window to its [`ScreenHalf`]. Monitors are only known a frame or so after
/// startup, so this waits for them. With `--secondary` but only one monitor, it uses that one.
fn place_window(
    half: Res<ScreenHalf>,
    monitors: Query<(&Monitor, Has<PrimaryMonitor>)>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut commands: Commands,
) {
    let mut monitors: Vec<_> = monitors.iter().collect();
    monitors.sort_by_key(|(monitor, _)| (monitor.physical_position.x, monitor.physical_position.y));
    let primary = monitors.iter().find(|(_, primary)| *primary);
    let other = monitors.iter().find(|(_, primary)| !*primary);
    let chosen = if half.secondary {
        other.or(primary)
    } else {
        primary
    };
    let Some((monitor, _)) = chosen else {
        return;
    };
    if half.secondary && other.is_none() {
        info!("Only one monitor: placing the window on it instead of a secondary one");
    }
    let width = monitor.physical_width / 2;
    let height = monitor.physical_height.saturating_sub(SCREEN_HALF_MARGIN);
    let x = match half.side {
        Side::Left => 0,
        Side::Right => width as i32,
    };
    let position = monitor.physical_position + IVec2::new(x, 0);
    window.resolution.set_physical_resolution(width, height);
    window.position = WindowPosition::At(position);
    debug!(
        "Placed the window on the {:?} half of {}: {width}x{height} at {position}",
        half.side,
        monitor.name.as_deref().unwrap_or("a monitor")
    );
    commands.remove_resource::<ScreenHalf>();
}
