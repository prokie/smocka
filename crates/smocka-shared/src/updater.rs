//! Checking GitHub Releases for newer versions of Smocka, downloading this platform's single-file
//! executable, replacing the running binary in place, and restarting into the new build.
//!
//! All network and disk work runs in the background so the main menu never stalls: the check on
//! Bevy's [`IoTaskPool`], and the install on a thread of its own, because it can take many minutes
//! and that pool may have only one thread, which loading assets needs too. Headless tests never add
//! `MenuPlugin`, so they never contact GitHub.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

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
/// Longest a release download may take in total once the player clicks Update. Generous, because a
/// release is well over 100 MiB and slow connections need many minutes; [`STALL_TIMEOUT`] is what
/// catches a dead connection.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// How long a release download may take to connect, or go without receiving anything, before it's
/// given up on.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum release binary size accepted before aborting the download (1 GiB). Installed games keep
/// the limit they shipped with, so leave plenty of room for releases to grow: one over the limit
/// can't be installed by any older version.
const MAX_BINARY_BYTES: u64 = 1024 * 1024 * 1024;
/// Maximum JSON response size accepted from GitHub's releases API (2 MiB).
const MAX_METADATA_BYTES: u64 = 2 * 1024 * 1024;
/// Start of the temporary filenames next to the executable where a downloaded binary is staged
/// before swap (see [`staging_file_path`]).
const STAGING_FILE_NAME: &str = ".smocka-update-tmp";

/// A release target matching `.github/workflows/release.yml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// Suffix used in release filenames: `smocka-<tag>-<slug><extension>`.
    pub slug: &'static str,
    /// File extension of the release executable (`".exe"` on Windows, `""` on Unix).
    pub extension: &'static str,
}

/// The platform this binary was built for, or `None` on targets without prebuilt releases.
pub const fn current_platform() -> Option<Platform> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some(Platform {
            slug: "linux-x86_64",
            extension: "",
        })
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some(Platform {
            slug: "windows-x86_64",
            extension: ".exe",
        })
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some(Platform {
            slug: "macos-arm64",
            extension: "",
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

/// Expected GitHub Release executable filename for `tag` (e.g. `"v0.2.3"`) on `platform`.
pub fn asset_name(tag: &str, platform: Platform) -> String {
    format!("smocka-{tag}-{}{}", platform.slug, platform.extension)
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

/// Metadata for a newer release that has a standalone executable matching [`current_platform`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Git tag on GitHub, e.g. `"v0.2.3"`.
    pub tag: String,
    /// Parsed version matching [`Self::tag`].
    pub version: Version,
    /// HTTPS URL for this platform's release executable.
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
pub struct UpdateCheckTask(Task<Result<Option<ReleaseInfo>, String>>);

/// Background thread downloading, unpacking, and swapping the release files.
#[derive(Resource)]
pub struct UpdateInstallThread {
    release: ReleaseInfo,
    /// `None` once its result has been taken.
    thread: Option<JoinHandle<Result<PathBuf, String>>>,
    /// How far the thread's download has got.
    progress: Arc<DownloadProgress>,
}

impl UpdateInstallThread {
    /// How much of the release has been downloaded so far.
    pub fn downloaded(&self) -> Downloaded {
        self.progress.get()
    }
}

/// How much of a release download has arrived.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Downloaded {
    /// Bytes received so far.
    pub bytes: u64,
    /// The download's size, once the server has said (it may never).
    pub total: Option<u64>,
}

impl Downloaded {
    /// How much of the download has arrived, from 0 to 1, or `None` while its size is unknown.
    pub fn fraction(self) -> Option<f32> {
        let total = self.total.filter(|&total| total > 0)?;
        Some((self.bytes as f64 / total as f64).min(1.0) as f32)
    }

    /// How many percent of the download have arrived, rounded down, or `None` while its size is
    /// unknown.
    pub fn percent(self) -> Option<u64> {
        let total = self.total.filter(|&total| total > 0)?;
        Some(self.bytes.min(total) * 100 / total)
    }
}

/// How far a release download has got: the install thread updates it and the main menu shows it.
#[derive(Debug, Default)]
struct DownloadProgress {
    bytes: AtomicU64,
    /// The download's size, or 0 while it's unknown.
    total: AtomicU64,
}

impl DownloadProgress {
    fn get(&self) -> Downloaded {
        // Acquiring the count first means that once any bytes show, so does the size, which was
        // stored before them.
        let bytes = self.bytes.load(Ordering::Acquire);
        Downloaded {
            bytes,
            total: Some(self.total.load(Ordering::Relaxed)).filter(|&total| total > 0),
        }
    }

    /// Start counting a new download of `total` bytes, if known.
    fn start(&self, total: Option<u64>) {
        self.bytes.store(0, Ordering::Relaxed);
        self.total.store(total.unwrap_or(0), Ordering::Relaxed);
    }
}

/// Reads through `inner`, counting what it reads into `progress`.
struct CountingReader<'a, R> {
    inner: R,
    progress: &'a DownloadProgress,
}

impl<R: Read> Read for CountingReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.progress
            .bytes
            .fetch_add(read as u64, Ordering::Release);
        Ok(read)
    }
}

/// Startup system: delete update downloads that an earlier run left next to the executable, by
/// quitting or crashing before they finished. Every run stages under a name of its own, so nothing
/// else ever replaces them.
pub fn remove_abandoned_downloads() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    IoTaskPool::get()
        .spawn(async move {
            if let Some(install_dir) = current_exe.parent() {
                remove_stale_staging_files(install_dir, SystemTime::now());
            }
        })
        .detach();
}

/// Delete the staging files in `install_dir` last written over [`DOWNLOAD_TIMEOUT`] before `now`.
/// Newer ones may belong to another copy of the game that is still downloading.
fn remove_stale_staging_files(install_dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(install_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_staging_file = entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_FILE_NAME);
        let is_stale = || {
            entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| {
                    now.duration_since(modified)
                        .is_ok_and(|age| age > DOWNLOAD_TIMEOUT)
                })
        };
        if !is_staging_file || !is_stale() {
            continue;
        }
        let path = entry.path();
        match fs::remove_file(&path) {
            Ok(()) => info!("Removed abandoned update download {}", path.display()),
            Err(error) => warn!(
                "Couldn't remove abandoned update download {}: {error}",
                path.display()
            ),
        }
    }
}

/// Start a one-time background update check when entering the main menu, if enabled.
pub fn check_on_main_menu(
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
            || world.contains_resource::<UpdateInstallThread>()
        {
            return;
        }
        let Some(platform) = current_platform() else {
            debug!("Skipping update check: no prebuilt release for this platform");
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

/// Command: download and install the currently available release on its own thread.
#[derive(Debug, Clone, Copy)]
pub struct StartUpdate;

impl Command for StartUpdate {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.contains_resource::<UpdateInstallThread>() {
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
        if current_platform().is_none() {
            warn!("Can't start an update: no prebuilt release for this platform");
            return;
        }
        info!(
            "Starting update from {VERSION} to {} ({})",
            release.tag, release.download_url
        );
        let target = release.clone();
        let progress = Arc::new(DownloadProgress::default());
        let thread_progress = Arc::clone(&progress);
        let thread = thread::Builder::new()
            .name("update".into())
            .spawn(move || install_release(&target, &thread_progress));
        let state = match thread {
            Ok(thread) => {
                world.insert_resource(UpdateInstallThread {
                    release: release.clone(),
                    thread: Some(thread),
                    progress,
                });
                UpdateState::Installing(release)
            }
            Err(error) => UpdateState::Failed {
                release,
                error: format!("couldn't start the download: {error}"),
            },
        };
        world.insert_resource(state);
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
pub fn poll_update_check(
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

/// Once the background update install finishes, launch the updated binary and exit. Only run this in
/// the main menu, so an update that finishes during a game doesn't end it for everyone.
pub fn poll_update_install(
    install: Option<ResMut<UpdateInstallThread>>,
    mut state: ResMut<UpdateState>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let Some(mut install) = install else {
        return;
    };
    let Some(thread) = install.thread.take_if(|thread| thread.is_finished()) else {
        return;
    };
    let result = thread
        .join()
        .unwrap_or_else(|_| Err("the update stopped unexpectedly".into()));
    let release = install.release.clone();
    commands.remove_resource::<UpdateInstallThread>();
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
/// strictly newer than `current_version` with a standalone binary for `platform`.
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

/// An agent for downloads that may take up to [`DOWNLOAD_TIMEOUT`] as long as data keeps coming:
/// it gives up once nothing has for `stall`.
fn download_agent(stall: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        // Reads don't include looking up the address and connecting.
        .timeout_resolve(Some(stall))
        .timeout_connect(Some(stall))
        .timeout_per_read(Some(stall))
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

fn download_binary_to_writer(
    url: &str,
    progress: &DownloadProgress,
    writer: &mut impl Write,
) -> Result<u64, String> {
    if !url.starts_with("https://") {
        return Err("refusing non-HTTPS download URL".into());
    }
    fetch_binary_to_writer(&download_agent(STALL_TIMEOUT), url, progress, writer)
}

/// Stream `url` directly into `writer`, counting what arrives into `progress` and verifying that
/// the response is non-empty and matches `Content-Length` when the server sent one.
fn fetch_binary_to_writer(
    agent: &ureq::Agent,
    url: &str,
    progress: &DownloadProgress,
    writer: &mut impl Write,
) -> Result<u64, String> {
    let mut response = agent
        .get(url)
        .header("User-Agent", &user_agent())
        .call()
        .map_err(|error| format!("download failed: {error}"))?;
    let expected = response.body().content_length();
    progress.start(expected);
    let mut reader = CountingReader {
        inner: response
            .body_mut()
            .with_config()
            .limit(MAX_BINARY_BYTES)
            .reader(),
        progress,
    };
    let written = io::copy(&mut reader, writer)
        .map_err(|error| format!("couldn't read update binary: {error}"))?;
    writer
        .flush()
        .map_err(|error| format!("couldn't finish writing update binary: {error}"))?;
    if written == 0 {
        return Err("downloaded update binary is empty".into());
    }
    if let Some(expected) = expected
        && written != expected
    {
        return Err(format!(
            "download ended early ({written} of {expected} bytes)"
        ));
    }
    Ok(written)
}

#[cfg(test)]
fn fetch_binary(
    agent: &ureq::Agent,
    url: &str,
    progress: &DownloadProgress,
) -> Result<Vec<u8>, String> {
    let mut binary = Vec::new();
    fetch_binary_to_writer(agent, url, progress, &mut binary)?;
    Ok(binary)
}

/// Download `release`'s standalone executable directly to a staging file next to the running
/// binary, counting what arrives into `progress`, replace the running binary in place, and return
/// the path to the updated executable to relaunch.
fn install_release(release: &ReleaseInfo, progress: &DownloadProgress) -> Result<PathBuf, String> {
    // Capture the executable path *before* replacing it: on Linux `current_exe()` can append
    // " (deleted)" once the running binary has been unlinked.
    let current_exe = std::env::current_exe()
        .map_err(|error| format!("couldn't locate the running executable: {error}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "executable has no parent directory".to_string())?;
    with_staged_binary(
        install_dir,
        |staged_binary| {
            let file = File::create(staged_binary).map_err(|error| {
                format!(
                    "couldn't create staged update {}: {error}",
                    staged_binary.display()
                )
            })?;
            let mut writer = BufWriter::new(file);
            download_binary_to_writer(&release.download_url, progress, &mut writer)?;
            Ok(())
        },
        |staged_binary| {
            self_replace::self_replace(staged_binary)
                .map_err(|error| format!("couldn't replace executable: {error}"))
        },
    )?;
    Ok(current_exe)
}

/// Stage `binary_bytes` next to the running executable in `install_dir`, mark it executable, run
/// `replace_binary`, and clean up the staging file on both success and failure.
pub fn install_release_binary(
    binary_bytes: &[u8],
    install_dir: &Path,
    replace_binary: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if binary_bytes.is_empty() {
        return Err("downloaded update binary is empty".into());
    }
    with_staged_binary(
        install_dir,
        |staged_binary| {
            fs::write(staged_binary, binary_bytes).map_err(|error| {
                format!(
                    "couldn't write staged update {}: {error}",
                    staged_binary.display()
                )
            })
        },
        replace_binary,
    )
}

/// A staging file of this install's own, so two copies of the game updating at once never write to
/// the same one. [`remove_abandoned_downloads`] deletes any that are left behind.
fn staging_file_path(install_dir: &Path) -> PathBuf {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    install_dir.join(format!("{STAGING_FILE_NAME}.{}.{seq}", std::process::id()))
}

fn with_staged_binary(
    install_dir: &Path,
    write_staged: impl FnOnce(&Path) -> Result<(), String>,
    replace_binary: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let staged_binary = staging_file_path(install_dir);
    let result = (|| {
        write_staged(&staged_binary)?;
        ensure_executable(&staged_binary)?;
        replace_binary(&staged_binary)?;
        Ok(())
    })();
    if let Err(error) = fs::remove_file(&staged_binary)
        && error.kind() != io::ErrorKind::NotFound
    {
        warn!(
            "Couldn't remove update staging file {}: {error}",
            staged_binary.display()
        );
    }
    result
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        DOWNLOAD_TIMEOUT, DownloadProgress, Downloaded, Platform, ReleaseInfo, STAGING_FILE_NAME,
        ToggleUpdateChecks, UpdateInstallThread, UpdateSettings, UpdateState, Version, asset_name,
        download_agent, fetch_binary, http_agent, install_release_binary, parse_latest_release,
        poll_update_install, remove_stale_staging_files, staging_file_path,
    };

    const LINUX: Platform = Platform {
        slug: "linux-x86_64",
        extension: "",
    };

    const WINDOWS: Platform = Platform {
        slug: "windows-x86_64",
        extension: ".exe",
    };

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("smocka-updater-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        dir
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
    fn parses_newer_release_and_picks_this_platforms_binary() {
        let json = r#"{
            "tag_name": "v0.3.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "smocka-v0.3.0-linux-x86_64",
                    "browser_download_url": "https://github.com/prokie/smocka/releases/download/v0.3.0/smocka-v0.3.0-linux-x86_64"
                },
                {
                    "name": "smocka-v0.3.0-windows-x86_64.exe",
                    "browser_download_url": "https://github.com/prokie/smocka/releases/download/v0.3.0/smocka-v0.3.0-windows-x86_64.exe"
                }
            ]
        }"#;
        let linux = parse_latest_release(json, "0.2.2", LINUX).unwrap().unwrap();
        assert_eq!(linux.tag, "v0.3.0");
        assert_eq!(linux.version.to_string(), "0.3.0");
        assert!(linux.download_url.ends_with(&asset_name("v0.3.0", LINUX)));

        let windows = parse_latest_release(json, "0.2.2", WINDOWS)
            .unwrap()
            .unwrap();
        assert!(
            windows
                .download_url
                .ends_with(&asset_name("v0.3.0", WINDOWS))
        );

        // Same or newer local version: no update.
        assert_eq!(parse_latest_release(json, "0.3.0", LINUX).unwrap(), None);
        assert_eq!(parse_latest_release(json, "0.4.0", LINUX).unwrap(), None);
    }

    #[test]
    fn ignores_drafts_prereleases_and_missing_platform_assets() {
        let prerelease = r#"{
            "tag_name": "v0.3.0",
            "draft": false,
            "prerelease": true,
            "assets": [{
                "name": "smocka-v0.3.0-linux-x86_64",
                "browser_download_url": "https://example.com/smocka"
            }]
        }"#;
        assert_eq!(
            parse_latest_release(prerelease, "0.2.2", LINUX).unwrap(),
            None
        );

        let missing_platform = r#"{
            "tag_name": "v0.3.0",
            "assets": [{
                "name": "smocka-v0.3.0-windows-x86_64.exe",
                "browser_download_url": "https://example.com/smocka.exe"
            }]
        }"#;
        assert_eq!(
            parse_latest_release(missing_platform, "0.2.2", LINUX).unwrap(),
            None
        );

        let insecure_url = r#"{
            "tag_name": "v0.3.0",
            "assets": [{
                "name": "smocka-v0.3.0-linux-x86_64",
                "browser_download_url": "http://example.com/smocka"
            }]
        }"#;
        assert!(parse_latest_release(insecure_url, "0.2.2", LINUX).is_err());
    }

    fn has_staging_files(dir: &std::path::Path) -> bool {
        fs::read_dir(dir).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(STAGING_FILE_NAME)
        })
    }

    #[test]
    fn installs_new_single_file_binary_and_cleans_up_staging() {
        let dir = temp_dir("install");
        let installed_bin = dir.join("smocka");
        fs::write(&installed_bin, b"old-binary").unwrap();

        install_release_binary(b"new-binary", &dir, |staged| {
            fs::copy(staged, &installed_bin)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap();

        assert_eq!(fs::read(&installed_bin).unwrap(), b"new-binary");
        assert!(!has_staging_files(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_binary_replace_leaves_existing_binary_and_cleans_up_staging() {
        let dir = temp_dir("rollback");
        let installed_bin = dir.join("smocka");
        fs::write(&installed_bin, b"old-binary").unwrap();

        let result =
            install_release_binary(b"new-binary", &dir, |_| Err("permission denied".into()));
        assert!(result.is_err());
        assert_eq!(fs::read(&installed_bin).unwrap(), b"old-binary");
        assert!(!has_staging_files(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_empty_downloaded_binary() {
        let dir = temp_dir("empty");
        let result = install_release_binary(b"", &dir, |_| Ok(()));
        assert!(result.is_err());
        assert!(!has_staging_files(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_abandoned_downloads_are_removed() {
        let dir = temp_dir("abandoned");
        let now = SystemTime::now();
        let file = |path: PathBuf, age: Duration| {
            let file = fs::File::create(&path).unwrap();
            file.set_modified(now - age).unwrap();
            path
        };
        let old = DOWNLOAD_TIMEOUT + Duration::from_secs(60);
        let abandoned = file(staging_file_path(&dir), old);
        // Versions up to 0.3.7 staged every update under this name.
        let from_older_version = file(dir.join(STAGING_FILE_NAME), old);
        let downloading = file(staging_file_path(&dir), Duration::from_secs(60));
        let game = file(dir.join("smocka"), old);

        remove_stale_staging_files(&dir, now);

        assert!(!abandoned.exists());
        assert!(!from_older_version.exists());
        assert!(downloading.exists(), "another copy may still be writing it");
        assert!(game.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn concurrent_staged_updates_use_distinct_staging_files() {
        let dir = temp_dir("concurrent");
        let mut seen = Vec::new();
        for payload in [b"first-copy".as_slice(), b"second-copy".as_slice()] {
            install_release_binary(payload, &dir, |staged| {
                assert_eq!(fs::read(staged).unwrap(), payload);
                seen.push(staged.to_path_buf());
                Ok(())
            })
            .unwrap();
        }
        assert_ne!(seen[0], seen[1]);
        assert!(!has_staging_files(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn http_agent_initialises_tls_cleanly() {
        let _agent = http_agent(Duration::from_secs(5));
    }

    /// A local server that promises `promised` bytes to the first request, then sends `sent` of
    /// them one at a time, `gap` apart, and holds the connection open for `hold`.
    fn slow_server(promised: usize, sent: usize, gap: Duration, hold: Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/smocka", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _request = stream.read(&mut [0; 4096]).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {promised}\r\n\r\n"
            )
            .unwrap();
            for _ in 0..sent {
                thread::sleep(gap);
                stream.write_all(b"x").unwrap();
            }
            thread::sleep(hold);
        });
        url
    }

    #[test]
    fn a_slow_download_that_keeps_going_outlasts_the_stall_timeout() {
        let stall = Duration::from_secs(1);
        let url = slow_server(15, 15, Duration::from_millis(100), Duration::ZERO);
        let started = Instant::now();
        let binary =
            fetch_binary(&download_agent(stall), &url, &DownloadProgress::default()).unwrap();
        assert_eq!(binary, b"x".repeat(15));
        assert!(started.elapsed() > stall);
    }

    #[test]
    fn a_stalled_download_is_given_up_on() {
        let url = slow_server(15, 3, Duration::ZERO, Duration::from_secs(20));
        let started = Instant::now();
        let agent = download_agent(Duration::from_millis(300));
        assert!(fetch_binary(&agent, &url, &DownloadProgress::default()).is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_truncated_download_is_rejected() {
        let url = slow_server(15, 5, Duration::ZERO, Duration::ZERO);
        let agent = download_agent(Duration::from_secs(5));
        assert!(fetch_binary(&agent, &url, &DownloadProgress::default()).is_err());
    }

    #[test]
    fn a_download_counts_what_has_arrived_out_of_its_size() {
        let url = slow_server(15, 15, Duration::from_millis(20), Duration::ZERO);
        let progress = DownloadProgress::default();
        let agent = download_agent(Duration::from_secs(5));
        thread::scope(|scope| {
            let download = scope.spawn(|| fetch_binary(&agent, &url, &progress));
            // Partway through, the size is known and only some of it has arrived.
            let deadline = Instant::now() + Duration::from_secs(10);
            while progress.get().bytes == 0 {
                assert!(Instant::now() < deadline, "nothing ever arrived");
                thread::sleep(Duration::from_millis(1));
            }
            let partway = progress.get();
            assert_eq!(partway.total, Some(15));
            assert!(partway.bytes < 15, "{partway:?}");
            download.join().unwrap().unwrap();
        });
        assert_eq!(
            progress.get(),
            Downloaded {
                bytes: 15,
                total: Some(15)
            }
        );
        assert_eq!(progress.get().fraction(), Some(1.0));
    }

    #[test]
    fn download_fraction_is_unknown_without_a_size() {
        let unknown = Downloaded {
            bytes: 10,
            total: None,
        };
        assert_eq!(unknown.fraction(), None);
        assert_eq!(unknown.percent(), None);
        let halfway = Downloaded {
            bytes: 10,
            total: Some(20),
        };
        assert_eq!(halfway.fraction(), Some(0.5));
        assert_eq!(halfway.percent(), Some(50));
        // Rounded down, so it reads 100% only once all of it is in.
        let almost = Downloaded {
            bytes: 999,
            total: Some(1000),
        };
        assert_eq!(almost.percent(), Some(99));
        // A server sending more than it promised never overfills the bar.
        let over = Downloaded {
            bytes: 30,
            total: Some(20),
        };
        assert_eq!(over.fraction(), Some(1.0));
        assert_eq!(over.percent(), Some(100));
    }

    #[test]
    fn an_install_is_waited_for_without_blocking_and_can_be_retried_if_it_fails() {
        let release = ReleaseInfo {
            tag: "v0.3.0".into(),
            version: Version::parse("0.3.0").unwrap(),
            download_url: "https://example.com/smocka".into(),
        };
        let (finish, finished) = mpsc::channel();
        let mut world = World::new();
        world.init_resource::<Messages<AppExit>>();
        world.insert_resource(UpdateState::Installing(release.clone()));
        world.insert_resource(UpdateInstallThread {
            release: release.clone(),
            thread: Some(thread::spawn(move || finished.recv().unwrap())),
            progress: Default::default(),
        });

        world.run_system_once(poll_update_install).unwrap();
        assert_eq!(
            *world.resource::<UpdateState>(),
            UpdateState::Installing(release.clone())
        );

        finish.send(Err("download failed".into())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while world.contains_resource::<UpdateInstallThread>() {
            assert!(Instant::now() < deadline, "the install never finished");
            thread::sleep(Duration::from_millis(1));
            world.run_system_once(poll_update_install).unwrap();
        }
        assert_eq!(
            *world.resource::<UpdateState>(),
            UpdateState::Failed {
                release,
                error: "download failed".into()
            }
        );
        assert!(world.resource::<Messages<AppExit>>().is_empty());
    }

    #[test]
    fn turning_off_update_checks_clears_available_update_without_cancelling_install() {
        let release = ReleaseInfo {
            tag: "v0.3.0".into(),
            version: Version::parse("0.3.0").unwrap(),
            download_url: "https://example.com/smocka".into(),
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
