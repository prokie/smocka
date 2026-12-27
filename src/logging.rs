//! Session file logging alongside `settings.toml` (`~/.config/smocka/smocka.log` on Linux,
//! `%APPDATA%\smocka\smocka.log` on Windows).
//!
//! Each launch rotates the previous session's log to `smocka.prev.log` and writes the new session
//! to `smocka.log` (or `smocka-<pid>.log` if another instance holds `smocka.log` open), while
//! keeping normal stderr output for terminal runs.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bevy::log::tracing_subscriber::{self, Layer as _};
use bevy::log::{BoxedFmtLayer, LogPlugin};
use bevy::prelude::*;

use crate::profile::settings_dir;

/// Current session log filename inside [`settings_dir`].
pub const LOG_FILE: &str = "smocka.log";

/// Previous session log filename inside [`settings_dir`], rotated on startup.
pub const PREV_LOG_FILE: &str = "smocka.prev.log";

/// Path of the log file opened for this session, if file logging initialized successfully.
#[derive(Resource, Debug, Clone)]
pub struct ActiveLogFile(pub PathBuf);

/// Default path for the current session's log file (`<settings_dir>/smocka.log`).
pub fn log_file_path() -> Option<PathBuf> {
    settings_dir().map(|dir| dir.join(LOG_FILE))
}

/// Open a fresh log file inside `dir`, rotating an existing [`LOG_FILE`] to [`PREV_LOG_FILE`]
/// first. Falls back to `smocka-<pid>.log` if [`LOG_FILE`] cannot be created (e.g. locked by
/// another running instance on Windows).
pub fn open_log_file_in(dir: &Path) -> std::io::Result<(File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    let current = dir.join(LOG_FILE);
    if current.exists() {
        std::fs::rename(&current, dir.join(PREV_LOG_FILE)).ok();
    }
    match File::create(&current) {
        Ok(file) => Ok((file, current)),
        Err(_) => {
            let fallback = dir.join(format!("smocka-{}.log", std::process::id()));
            let file = File::create(&fallback)?;
            Ok((file, fallback))
        }
    }
}

fn file_fmt_layer(app: &mut App) -> Option<BoxedFmtLayer> {
    let dir = settings_dir()?;
    let (file, path) = open_log_file_in(&dir).ok()?;
    app.insert_resource(ActiveLogFile(path));

    let stderr_layer = tracing_subscriber::fmt::Layer::default().with_writer(std::io::stderr);
    let file_layer = tracing_subscriber::fmt::Layer::default()
        .with_ansi(false)
        .with_writer(Mutex::new(file));
    Some(Box::new(stderr_layer.and_then(file_layer)))
}

/// Bevy [`LogPlugin`] configured to tee filtered logs to both `stderr` and [`LOG_FILE`].
pub fn log_plugin() -> LogPlugin {
    LogPlugin {
        fmt_layer: file_fmt_layer,
        ..LogPlugin::default()
    }
}

/// Chain a panic hook that records panics through `tracing` so release crashes (including Windows
/// GUI builds with no console) are captured in [`LOG_FILE`] before aborting.
pub fn install_panic_log_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        bevy::log::error!("Panic: {info}");
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;

    use super::{LOG_FILE, PREV_LOG_FILE, open_log_file_in};

    fn empty_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smocka-{test}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn open_log_file_creates_dir_and_rotates_previous_session() {
        let dir = empty_dir("log-rotate");

        {
            let (mut file, path) = open_log_file_in(&dir).unwrap();
            assert_eq!(path, dir.join(LOG_FILE));
            writeln!(file, "first run").unwrap();
        }

        {
            let (mut file, path) = open_log_file_in(&dir).unwrap();
            assert_eq!(path, dir.join(LOG_FILE));
            writeln!(file, "second run").unwrap();
        }

        assert_eq!(
            std::fs::read_to_string(dir.join(PREV_LOG_FILE)).unwrap(),
            "first run\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(LOG_FILE)).unwrap(),
            "second run\n"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
