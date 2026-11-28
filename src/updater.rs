//! Checking GitHub Releases for newer versions of Smocka, downloading this platform's release zip,
//! swapping both the executable and the `assets` folder, and restarting into the new build.
//!
//! All network and disk work runs on Bevy's [`IoTaskPool`] so the main menu never stalls. Headless
//! tests never add [`MenuPlugin`](crate::menu::MenuPlugin), so they never contact GitHub.

use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, block_on, futures_lite::future::poll_once};
use serde::Deserialize;

use crate::config::network::VERSION;

/// GitHub repository that hosts official releases.
const GITHUB_REPO: &str = "prokie/smocka";
/// GitHub REST endpoint returning the newest non-draft, non-prerelease release.
const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/prokie/smocka/releases/latest";
/// Timeout for the background "is there a newer release?" check.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// Timeout for downloading a release zip once the player clicks Update.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// Maximum release zip size accepted before aborting the download (200 MiB).
const MAX_ZIP_BYTES: u64 = 200 * 1024 * 1024;
/// Maximum JSON response size accepted from GitHub's releases API (2 MiB).
const MAX_METADATA_BYTES: u64 = 2 * 1024 * 1024;
/// Temporary directory next to the executable where a downloaded archive is unpacked before swap.
const STAGING_DIR_NAME: &str = ".smocka-update-staging";
/// Backup directory name used while swapping `assets/` so a failed rename can roll back.
const ASSETS_BACKUP_NAME: &str = ".smocka-assets-old";

/// A release target matching `.github/workflows/release.yml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// Suffix used in release zip filenames: `smocka-<tag>-<slug>.zip`.
    pub slug: &'static str,
    /// Executable filename inside the zip.
    pub binary: &'static str,
}

/// The platform this binary was built for, or `None` on targets without prebuilt release zips.
pub const fn current_platform() -> Option<Platform> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some(Platform {
            slug: "linux-x86_64",
            binary: "smocka",
        })
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some(Platform {
            slug: "windows-x86_64",
            binary: "smocka.exe",
        })
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some(Platform {
            slug: "macos-arm64",
            binary: "smocka",
        })
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
    )))]
    {
        None
    }
}

/// Expected GitHub Release zip filename for `tag` (e.g. `"v0.2.0"`) on `platform`.
pub fn asset_name(tag: &str, platform: Platform) -> String {
    format!("smocka-{tag}-{}.zip", platform.slug)
}

/// A `MAJOR.MINOR.PATCH` release version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Parse `"0.2.0"` or `"v0.2.0"`. Pre-releases and malformed strings return `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        let bare = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let mut parts = bare.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Metadata for a newer release that has a zip matching [`current_platform`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Git tag on GitHub, e.g. `"v0.2.0"`.
    pub tag: String,
    /// Parsed version matching [`Self::tag`].
    pub version: Version,
    /// HTTPS URL for this platform's release zip.
    pub download_url: String,
}

/// Whether the game should contact GitHub on launch to check for updates. Saved in
/// `settings.toml` (see [`profile`](crate::profile)).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateSettings {
    pub check_for_updates: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            check_for_updates: true,
        }
    }
}

/// Progress of checking for and installing an in-game update.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// No check has been started (or update checks are turned off).
    #[default]
    Idle,
    /// Querying GitHub's `releases/latest` endpoint in the background.
    Checking,
    /// Checked and already on the newest release (or the background check couldn't reach GitHub).
    UpToDate,
    /// A newer release for this platform is ready to download and install.
    Available(ReleaseInfo),
    /// Downloading, unpacking, and swapping files in the background.
    Installing(ReleaseInfo),
    /// Files were replaced; spawning the updated binary and exiting.
    Restarting(ReleaseInfo),
    /// Installing failed; keeps `release` so the player can retry from the main menu.
    Failed { release: ReleaseInfo, error: String },
}

impl UpdateState {
    /// The newer release that is ready to install, currently installing, or failed to install.
    pub fn available_release(&self) -> Option<&ReleaseInfo> {
        match self {
            Self::Available(release)
            | Self::Installing(release)
            | Self::Restarting(release)
            | Self::Failed { release, .. } => Some(release),
            Self::Idle | Self::Checking | Self::UpToDate => None,
        }
    }
}

/// Background task fetching the latest release from GitHub.
#[derive(Resource)]
pub(crate) struct UpdateCheckTask(Task<Result<Option<ReleaseInfo>, String>>);

/// Background task downloading, unpacking, and swapping the release files.
#[derive(Resource)]
pub(crate) struct UpdateInstallTask {
    release: ReleaseInfo,
    task: Task<Result<PathBuf, String>>,
}

/// Start a one-time background update check when entering the main menu, if enabled.
pub(crate) fn check_on_main_menu(
    settings: Res<UpdateSettings>,
    state: Res<UpdateState>,
    mut commands: Commands,
) {
    if settings.check_for_updates && *state == UpdateState::Idle {
        commands.queue(CheckForUpdate);
    }
}

/// Command: query GitHub's `releases/latest` endpoint on [`IoTaskPool`], unless already checking
/// or installing.
#[derive(Debug, Clone, Copy)]
pub struct CheckForUpdate;

impl Command for CheckForUpdate {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.contains_resource::<UpdateCheckTask>()
            || world.contains_resource::<UpdateInstallTask>()
        {
            return;
        }
        let Some(platform) = current_platform() else {
            debug!("Skipping update check: no prebuilt release zip for this platform");
            if let Some(mut state) = world.get_resource_mut::<UpdateState>() {
                *state = UpdateState::UpToDate;
            }
            return;
        };
        debug!(
            "Checking {GITHUB_REPO} for updates (current {VERSION}, platform {})",
            platform.slug
        );
        if let Some(mut state) = world.get_resource_mut::<UpdateState>() {
            *state = UpdateState::Checking;
        }
        let task = IoTaskPool::get().spawn(async move { fetch_latest_release(VERSION, platform) });
        world.insert_resource(UpdateCheckTask(task));
    }
}

/// Command: download and install the currently available release on [`IoTaskPool`].
#[derive(Debug, Clone, Copy)]
pub struct StartUpdate;

impl Command for StartUpdate {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.contains_resource::<UpdateInstallTask>() {
            return;
        }
        let release = world
            .get_resource::<UpdateState>()
            .and_then(|state| match state {
                UpdateState::Available(release) | UpdateState::Failed { release, .. } => {
                    Some(release.clone())
                }
                _ => None,
            });
        let Some(release) = release else {
            warn!("Can't start an update: no release is ready to install");
            return;
        };
        let Some(platform) = current_platform() else {
            warn!("Can't start an update: no prebuilt release zip for this platform");
            return;
        };
        info!(
            "Starting update from {VERSION} to {} ({})",
            release.tag, release.download_url
        );
        if let Some(mut state) = world.get_resource_mut::<UpdateState>() {
            *state = UpdateState::Installing(release.clone());
        }
        let target = release.clone();
        let task = IoTaskPool::get().spawn(async move { install_release(&target, platform) });
        world.insert_resource(UpdateInstallTask { release, task });
    }
}

/// Command: flip [`UpdateSettings::check_for_updates`]. Turning it off drops any pending check or
/// update prompt; turning it on starts a check right away.
#[derive(Debug, Clone, Copy)]
pub struct ToggleUpdateChecks;

impl Command for ToggleUpdateChecks {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<UpdateSettings>() else {
            return;
        };
        let enabled = !settings.check_for_updates;
        settings.check_for_updates = enabled;
        info!(
            "Automatic update checks turned {}",
            if enabled { "on" } else { "off" }
        );
        if enabled {
            let idle_or_done = world
                .get_resource::<UpdateState>()
                .is_some_and(|state| matches!(state, UpdateState::Idle | UpdateState::UpToDate));
            if idle_or_done {
                CheckForUpdate.apply(world);
            }
        } else {
            world.remove_resource::<UpdateCheckTask>();
            if let Some(mut state) = world.get_resource_mut::<UpdateState>()
                && !matches!(
                    *state,
                    UpdateState::Installing(_) | UpdateState::Restarting(_)
                )
            {
                *state = UpdateState::Idle;
            }
        }
    }
}

/// Poll the background release check and update [`UpdateState`] once it finishes.
pub(crate) fn poll_update_check(
    task: Option<ResMut<UpdateCheckTask>>,
    mut state: ResMut<UpdateState>,
    mut commands: Commands,
) {
    let Some(mut task) = task else {
        return;
    };
    let Some(result) = block_on(poll_once(&mut task.0)) else {
        return;
    };
    commands.remove_resource::<UpdateCheckTask>();
    match result {
        Ok(Some(release)) => {
            info!("Update available: {} (running {VERSION})", release.tag);
            *state = UpdateState::Available(release);
        }
        Ok(None) => {
            debug!("Already on the latest release ({VERSION})");
            *state = UpdateState::UpToDate;
        }
        Err(error) => {
            // Startup checks shouldn't alarm offline players: log quietly and stay out of the way.
            debug!("Update check failed: {error}");
            *state = UpdateState::UpToDate;
        }
    }
}

/// Poll the background update install, then launch the updated binary and exit.
pub(crate) fn poll_update_install(
    install: Option<ResMut<UpdateInstallTask>>,
    mut state: ResMut<UpdateState>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let Some(mut install) = install else {
        return;
    };
    let Some(result) = block_on(poll_once(&mut install.task)) else {
        return;
    };
    let release = install.release.clone();
    commands.remove_resource::<UpdateInstallTask>();
    match result {
        Ok(exe_path) => {
            info!(
                "Installed {}; launching {} and exiting",
                release.tag,
                exe_path.display()
            );
            let mut relaunch = ProcessCommand::new(&exe_path);
            if let Some(dir) = exe_path.parent() {
                relaunch.current_dir(dir);
            }
            match relaunch.spawn() {
                Ok(_) => {
                    *state = UpdateState::Restarting(release);
                    exit.write(AppExit::Success);
                }
                Err(error) => {
                    error!(
                        "Updated to {}, but failed to relaunch {}: {error}",
                        release.tag,
                        exe_path.display()
                    );
                    *state = UpdateState::Failed {
                        release,
                        error:
                            "Updated, but couldn't restart automatically. Please relaunch the game."
                                .into(),
                    };
                }
            }
        }
        Err(error) => {
            warn!("Update to {} failed: {error}", release.tag);
            *state = UpdateState::Failed { release, error };
        }
    }
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// Parse GitHub's `releases/latest` JSON body and return [`ReleaseInfo`] if it is a stable release
/// strictly newer than `current_version` with a zip for `platform`.
pub fn parse_latest_release(
    json: &str,
    current_version: &str,
    platform: Platform,
) -> Result<Option<ReleaseInfo>, String> {
    let current = Version::parse(current_version)
        .ok_or_else(|| format!("invalid current version {current_version:?}"))?;
    let release: GithubRelease =
        serde_json::from_str(json).map_err(|error| format!("bad GitHub release JSON: {error}"))?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let Some(version) = Version::parse(&release.tag_name) else {
        return Ok(None);
    };
    if version <= current {
        return Ok(None);
    }
    let wanted = asset_name(&release.tag_name, platform);
    let Some(asset) = release
        .assets
        .into_iter()
        .find(|asset| asset.name == wanted)
    else {
        debug!("Release {} has no asset named {wanted}", release.tag_name);
        return Ok(None);
    };
    if !asset.browser_download_url.starts_with("https://") {
        return Err(format!(
            "refusing non-HTTPS download URL for {wanted}: {}",
            asset.browser_download_url
        ));
    }
    Ok(Some(ReleaseInfo {
        tag: release.tag_name,
        version,
        download_url: asset.browser_download_url,
    }))
}

fn http_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn user_agent() -> String {
    format!("smocka/{VERSION}")
}

fn fetch_latest_release(
    current_version: &str,
    platform: Platform,
) -> Result<Option<ReleaseInfo>, String> {
    let agent = http_agent(CHECK_TIMEOUT);
    let body = agent
        .get(LATEST_RELEASE_URL)
        .header("User-Agent", &user_agent())
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| format!("couldn't reach GitHub: {error}"))?
        .body_mut()
        .with_config()
        .limit(MAX_METADATA_BYTES)
        .read_to_string()
        .map_err(|error| format!("couldn't read GitHub response: {error}"))?;
    parse_latest_release(&body, current_version, platform)
}

fn download_zip(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err("refusing non-HTTPS download URL".into());
    }
    let agent = http_agent(DOWNLOAD_TIMEOUT);
    agent
        .get(url)
        .header("User-Agent", &user_agent())
        .call()
        .map_err(|error| format!("download failed: {error}"))?
        .body_mut()
        .with_config()
        .limit(MAX_ZIP_BYTES)
        .read_to_vec()
        .map_err(|error| format!("couldn't read update archive: {error}"))
}

/// Download `release`'s zip, replace the running executable and the sibling `assets/` directory,
/// and return the path to the updated executable to relaunch.
fn install_release(release: &ReleaseInfo, platform: Platform) -> Result<PathBuf, String> {
    // Capture the executable path *before* replacing it: on Linux `current_exe()` can append
    // " (deleted)" once the running binary has been unlinked.
    let current_exe = std::env::current_exe()
        .map_err(|error| format!("couldn't locate the running executable: {error}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "executable has no parent directory".to_string())?;
    let zip_bytes = download_zip(&release.download_url)?;
    install_release_from_zip(&zip_bytes, install_dir, platform, |staged_binary| {
        self_replace::self_replace(staged_binary)
            .map_err(|error| format!("couldn't replace executable: {error}"))
    })?;
    Ok(current_exe)
}

/// Unpack `zip_bytes` into a staging folder inside `install_dir`, run `replace_binary` on the
/// unpacked executable, swap the `assets/` directory, and clean up the staging folder.
///
/// Replacing the binary happens *before* swapping `assets/` so a permission/locking failure on the
/// executable leaves the existing installation untouched.
pub fn install_release_from_zip(
    zip_bytes: &[u8],
    install_dir: &Path,
    platform: Platform,
    replace_binary: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let staging_dir = install_dir.join(STAGING_DIR_NAME);
    let result = (|| {
        extract_zip_to(zip_bytes, &staging_dir)?;
        let (staged_binary, staged_assets) = locate_payload(&staging_dir, platform.binary)?;
        ensure_executable(&staged_binary)?;
        replace_binary(&staged_binary)?;
        swap_assets(&staged_assets, &install_dir.join("assets"))?;
        Ok(())
    })();
    if let Err(error) = fs::remove_dir_all(&staging_dir)
        && error.kind() != io::ErrorKind::NotFound
    {
        warn!(
            "Couldn't remove update staging folder {}: {error}",
            staging_dir.display()
        );
    }
    result
}

/// Safely unpack `zip_bytes` into a fresh `staging_dir`, rejecting path traversal and symlinks.
fn extract_zip_to(zip_bytes: &[u8], staging_dir: &Path) -> Result<(), String> {
    if staging_dir.exists() {
        fs::remove_dir_all(staging_dir)
            .map_err(|error| format!("couldn't clean staging folder: {error}"))?;
    }
    fs::create_dir_all(staging_dir)
        .map_err(|error| format!("couldn't create staging folder: {error}"))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|error| format!("invalid update zip: {error}"))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("couldn't read zip entry: {error}"))?;
        let entry_name = entry
            .name()
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_else(|_| format!("entry #{index}"));
        if entry.is_symlink() {
            return Err(format!("refusing symlink in update zip: {entry_name}"));
        }
        let Some(relative) = entry.enclosed_name() else {
            return Err(format!("unsafe path in update zip: {entry_name}"));
        };
        let out_path = staging_dir.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|error| format!("couldn't create {}: {error}", out_path.display()))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("couldn't create {}: {error}", parent.display()))?;
            }
            let mut file = fs::File::create(&out_path)
                .map_err(|error| format!("couldn't create {}: {error}", out_path.display()))?;
            io::copy(&mut entry, &mut file)
                .map_err(|error| format!("couldn't unpack {}: {error}", out_path.display()))?;
        }
    }
    Ok(())
}

/// Find `(binary, assets_dir)` inside `staging_dir`, whether packed under one top-level folder
/// (`smocka-vX-<platform>/`, as `release.yml` creates) or directly in `staging_dir`.
fn locate_payload(staging_dir: &Path, binary_name: &str) -> Result<(PathBuf, PathBuf), String> {
    let direct = (staging_dir.join(binary_name), staging_dir.join("assets"));
    if direct.0.is_file() && direct.1.is_dir() {
        return Ok(direct);
    }
    let mut top_dirs = fs::read_dir(staging_dir)
        .map_err(|error| format!("couldn't inspect staging folder: {error}"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    if let Some(root) = top_dirs.next()
        && top_dirs.next().is_none()
    {
        let nested = (root.join(binary_name), root.join("assets"));
        if nested.0.is_file() && nested.1.is_dir() {
            return Ok(nested);
        }
    }
    Err(format!(
        "update zip is missing {binary_name} or the assets folder"
    ))
}

#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|error| format!("couldn't read permissions of {}: {error}", path.display()))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)
        .map_err(|error| format!("couldn't mark {} executable: {error}", path.display()))
}

#[cfg(not(unix))]
fn ensure_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Replace `target_assets` with `staged_assets`, rolling back if the rename fails partway through.
fn swap_assets(staged_assets: &Path, target_assets: &Path) -> Result<(), String> {
    let parent = target_assets
        .parent()
        .ok_or_else(|| "assets path has no parent directory".to_string())?;
    let backup = parent.join(ASSETS_BACKUP_NAME);
    if backup.exists() {
        fs::remove_dir_all(&backup)
            .map_err(|error| format!("couldn't clear old assets backup: {error}"))?;
    }
    let had_existing = target_assets.exists();
    if had_existing {
        fs::rename(target_assets, &backup)
            .map_err(|error| format!("couldn't move existing assets aside: {error}"))?;
    }
    if let Err(error) = fs::rename(staged_assets, target_assets) {
        if had_existing && let Err(restore_error) = fs::rename(&backup, target_assets) {
            error!("Couldn't restore previous assets after failed update: {restore_error}");
        }
        return Err(format!("couldn't put updated assets in place: {error}"));
    }
    if had_existing && let Err(error) = fs::remove_dir_all(&backup) {
        warn!(
            "Couldn't remove previous assets backup {}: {error}",
            backup.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Cursor, Write};
    use std::path::PathBuf;
    use std::time::Duration;

    use bevy::prelude::*;
    use zip::write::SimpleFileOptions;

    use super::{
        Platform, ReleaseInfo, STAGING_DIR_NAME, ToggleUpdateChecks, UpdateSettings, UpdateState,
        Version, asset_name, http_agent, install_release_from_zip, parse_latest_release,
    };

    const LINUX: Platform = Platform {
        slug: "linux-x86_64",
        binary: "smocka",
    };

    const WINDOWS: Platform = Platform {
        slug: "windows-x86_64",
        binary: "smocka.exe",
    };

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("smocka-updater-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = SimpleFileOptions::default();
            for (name, bytes) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(bytes).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn versions_parse_and_compare_numerically() {
        assert_eq!(
            Version::parse("v0.2.0"),
            Some(Version {
                major: 0,
                minor: 2,
                patch: 0
            })
        );
        assert_eq!(Version::parse("0.2.0"), Version::parse("v0.2.0"));
        assert!(Version::parse("v0.10.0") > Version::parse("v0.2.0"));
        assert!(Version::parse("v1.0.0") > Version::parse("v0.99.99"));
        assert_eq!(Version::parse("v0.2.0-rc1"), None);
        assert_eq!(Version::parse("v0.2"), None);
        assert_eq!(Version::parse("not-a-version"), None);
    }

    #[test]
    fn parses_newer_release_and_picks_this_platforms_zip() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "smocka-v0.2.0-linux-x86_64.zip",
                    "browser_download_url": "https://github.com/prokie/smocka/releases/download/v0.2.0/smocka-v0.2.0-linux-x86_64.zip"
                },
                {
                    "name": "smocka-v0.2.0-windows-x86_64.zip",
                    "browser_download_url": "https://github.com/prokie/smocka/releases/download/v0.2.0/smocka-v0.2.0-windows-x86_64.zip"
                }
            ]
        }"#;
        let linux = parse_latest_release(json, "0.1.7", LINUX).unwrap().unwrap();
        assert_eq!(linux.tag, "v0.2.0");
        assert_eq!(linux.version.to_string(), "0.2.0");
        assert!(linux.download_url.ends_with(&asset_name("v0.2.0", LINUX)));

        let windows = parse_latest_release(json, "0.1.7", WINDOWS)
            .unwrap()
            .unwrap();
        assert!(
            windows
                .download_url
                .ends_with(&asset_name("v0.2.0", WINDOWS))
        );

        // Same or newer local version: no update.
        assert_eq!(parse_latest_release(json, "0.2.0", LINUX).unwrap(), None);
        assert_eq!(parse_latest_release(json, "0.3.0", LINUX).unwrap(), None);
    }

    #[test]
    fn ignores_drafts_prereleases_and_missing_platform_assets() {
        let prerelease = r#"{
            "tag_name": "v0.3.0",
            "draft": false,
            "prerelease": true,
            "assets": [{
                "name": "smocka-v0.3.0-linux-x86_64.zip",
                "browser_download_url": "https://example.com/smocka.zip"
            }]
        }"#;
        assert_eq!(
            parse_latest_release(prerelease, "0.1.7", LINUX).unwrap(),
            None
        );

        let missing_platform = r#"{
            "tag_name": "v0.3.0",
            "assets": [{
                "name": "smocka-v0.3.0-windows-x86_64.zip",
                "browser_download_url": "https://example.com/smocka.zip"
            }]
        }"#;
        assert_eq!(
            parse_latest_release(missing_platform, "0.1.7", LINUX).unwrap(),
            None
        );

        let insecure_url = r#"{
            "tag_name": "v0.3.0",
            "assets": [{
                "name": "smocka-v0.3.0-linux-x86_64.zip",
                "browser_download_url": "http://example.com/smocka.zip"
            }]
        }"#;
        assert!(parse_latest_release(insecure_url, "0.1.7", LINUX).is_err());
    }

    #[test]
    fn installs_new_binary_and_replaces_assets_from_release_zip() {
        let dir = temp_dir("install");
        fs::create_dir_all(dir.join("assets/old_folder")).unwrap();
        fs::write(dir.join("assets/old_folder/stale.txt"), b"old").unwrap();
        fs::write(dir.join("smocka"), b"old-binary").unwrap();

        let zip_bytes = build_zip(&[
            ("smocka-v0.2.0-linux-x86_64/smocka", b"new-binary"),
            (
                "smocka-v0.2.0-linux-x86_64/assets/menu/gear.png",
                b"new-gear",
            ),
        ]);
        let installed_bin = dir.join("smocka");
        install_release_from_zip(&zip_bytes, &dir, LINUX, |staged| {
            fs::copy(staged, &installed_bin)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap();

        assert_eq!(fs::read(&installed_bin).unwrap(), b"new-binary");
        assert_eq!(
            fs::read(dir.join("assets/menu/gear.png")).unwrap(),
            b"new-gear"
        );
        assert!(!dir.join("assets/old_folder").exists());
        assert!(!dir.join(STAGING_DIR_NAME).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_binary_replace_leaves_existing_assets_untouched() {
        let dir = temp_dir("rollback");
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/keep.txt"), b"original").unwrap();

        let zip_bytes = build_zip(&[
            ("smocka-v0.2.0-linux-x86_64/smocka", b"new-binary"),
            ("smocka-v0.2.0-linux-x86_64/assets/keep.txt", b"replaced"),
        ]);
        let result =
            install_release_from_zip(&zip_bytes, &dir, LINUX, |_| Err("permission denied".into()));
        assert!(result.is_err());
        assert_eq!(fs::read(dir.join("assets/keep.txt")).unwrap(), b"original");
        assert!(!dir.join(STAGING_DIR_NAME).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_zip_with_path_traversal() {
        let dir = temp_dir("zipslip");
        let zip_bytes = build_zip(&[("../evil.txt", b"bad")]);
        let result = install_release_from_zip(&zip_bytes, &dir, LINUX, |_| Ok(()));
        assert!(result.is_err());
        assert!(!dir.parent().unwrap().join("evil.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn http_agent_initialises_tls_cleanly() {
        let _agent = http_agent(Duration::from_secs(5));
    }

    #[test]
    fn turning_off_update_checks_clears_available_update_without_cancelling_install() {
        let release = ReleaseInfo {
            tag: "v0.2.0".into(),
            version: Version::parse("0.2.0").unwrap(),
            download_url: "https://example.com/smocka.zip".into(),
        };
        let mut world = World::new();
        world.insert_resource(UpdateSettings {
            check_for_updates: true,
        });
        world.insert_resource(UpdateState::Available(release.clone()));
        world.commands().queue(ToggleUpdateChecks);
        world.flush();
        assert!(!world.resource::<UpdateSettings>().check_for_updates);
        assert_eq!(*world.resource::<UpdateState>(), UpdateState::Idle);

        // If an install is already underway, toggling the setting off doesn't clobber its state.
        world.resource_mut::<UpdateSettings>().check_for_updates = true;
        *world.resource_mut::<UpdateState>() = UpdateState::Installing(release.clone());
        world.commands().queue(ToggleUpdateChecks);
        world.flush();
        assert!(!world.resource::<UpdateSettings>().check_for_updates);
        assert_eq!(
            *world.resource::<UpdateState>(),
            UpdateState::Installing(release)
        );
    }
}
