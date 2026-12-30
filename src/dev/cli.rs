//! Command-line parsing for development-only automation modes (`--balance`, `--shots`,
//! `--speed`, `--thumbnails`).

use std::path::PathBuf;

use bevy::prelude::App;

use super::balance;
use super::shots::ShotsPlugin;
use super::speed::{self, SpeedPlugin};
use super::thumbnails::ThumbnailsPlugin;
use crate::profile;

/// Result of inspecting development CLI flags.
pub enum DevCommand {
    /// Run headless bot balance games and exit without opening a window.
    RunBalance {
        output: PathBuf,
        only: Vec<String>,
        rounds: usize,
    },
    /// Optional windowed automation plugins to attach after normal game plugins.
    Plugins(DevPlugins),
}

/// Windowed development plugins selected on the command line.
#[derive(Default)]
pub struct DevPlugins {
    pub shots: Option<ShotsPlugin>,
    pub speed: Option<SpeedPlugin>,
    pub thumbnails: Option<ThumbnailsPlugin>,
}

impl DevPlugins {
    /// Attach any selected development plugins to `app`. Must run after normal plugins so
    /// automation settings override defaults.
    pub fn install(self, app: &mut App) {
        if let Some(shots) = self.shots {
            app.add_plugins(shots);
        }
        if let Some(speed) = self.speed {
            app.add_plugins(speed);
        }
        if let Some(thumbnails) = self.thumbnails {
            app.add_plugins(thumbnails);
        }
    }
}

fn parse_only(flags: &[String]) -> Vec<String> {
    flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--only="))
        .map(|names| names.split(',').map(Into::into).collect())
        .unwrap_or_default()
}

/// Parse `--balance`, `--shots`, `--speed`, and `--thumbnails` flags. Exits with code 2 on
/// malformed numeric arguments.
pub fn parse_flags(flags: &[String]) -> DevCommand {
    if let Some(output) = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--balance="))
    {
        let only = parse_only(flags);
        let rounds = match flags.iter().find_map(|flag| flag.strip_prefix("--rounds=")) {
            Some(value) => match value.parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    eprintln!("Not a positive number of --rounds: {value}");
                    std::process::exit(2);
                }
            },
            None => balance::DEFAULT_ROUNDS,
        };
        return DevCommand::RunBalance {
            output: PathBuf::from(output),
            only,
            rounds,
        };
    }

    let only = parse_only(flags);

    let shots = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--shots="))
        .map(|folder| {
            let folder = PathBuf::from(folder);
            profile::keep_settings_in(folder.join("settings"));
            ShotsPlugin {
                folder,
                only: only.clone(),
            }
        });

    let speed = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--speed="))
        .map(|folder| {
            let folder = PathBuf::from(folder);
            profile::keep_settings_in(folder.join("settings"));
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
                None => speed::DEFAULT_SECONDS,
            };
            SpeedPlugin {
                folder,
                only: only.clone(),
                seconds,
            }
        });

    let thumbnails = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--thumbnails="))
        .map(|folder| {
            let folder = PathBuf::from(folder);
            profile::keep_settings_in(folder.join("settings"));
            ThumbnailsPlugin { folder, only }
        });

    DevCommand::Plugins(DevPlugins {
        shots,
        speed,
        thumbnails,
    })
}
