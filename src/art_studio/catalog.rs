//! Discovers image assets under `assets/`, groups them into categories, filters them for the
//! palette, and tracks live reloads from Bevy's `file_watcher`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::prelude::*;

use crate::config::display::ART_SCALE;

/// How often the studio checks `assets/` for brand-new or deleted image files.
const RESCAN_INTERVAL: Duration = Duration::from_secs(2);

/// How long the top bar highlights the most recently hot-reloaded file, in seconds.
pub const RELOAD_HIGHLIGHT_SECS: f32 = 3.5;

/// Placeholder world size before an image has finished decoding.
pub const FALLBACK_WORLD_SIZE: Vec2 = Vec2::splat(32.0);

/// One discovered image file under `assets/`.
#[derive(Debug, Clone)]
pub struct ArtEntry {
    /// Forward-slash path relative to `assets/`, e.g. `"minigames/racing/car.png"`.
    pub path: String,
    /// File name without directories, e.g. `"car.png"`.
    pub file_name: String,
    /// Category chip label, e.g. `"racing"` or `"avatars"`.
    pub category: String,
    /// Live handle watched by Bevy's asset server.
    pub handle: Handle<Image>,
    /// Native pixel dimensions once loaded, updated automatically on hot-reload.
    pub pixel_size: Option<UVec2>,
}

impl ArtEntry {
    /// Native size in Smocka world units (`pixels / ART_SCALE`), or [`None`] until loaded.
    pub fn world_size(&self) -> Option<Vec2> {
        self.pixel_size
            .map(|px| Vec2::new(px.x as f32 / ART_SCALE, px.y as f32 / ART_SCALE))
    }
}

/// Summary of what changed during a disk rescan.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CatalogDiff {
    pub added: usize,
    pub removed: usize,
}

impl CatalogDiff {
    pub fn changed(self) -> bool {
        self.added > 0 || self.removed > 0
    }
}

/// All discovered art assets, active category/search filters, and fast lookup by `AssetId`.
#[derive(Resource, Debug)]
pub struct ArtCatalog {
    pub assets_dir: PathBuf,
    pub entries: Vec<ArtEntry>,
    pub categories: Vec<String>,
    pub active_category: Option<String>,
    pub search_query: String,
    /// Incremented whenever the palette list or category chips need to rebuild.
    pub structure_version: u64,
    /// Incremented whenever the filtered set of visible cards changes.
    pub filter_version: u64,
    /// Incremented when any entry's pixel dimensions load or change on hot-reload.
    pub metadata_version: u64,
    by_asset_id: HashMap<AssetId<Image>, usize>,
}

impl ArtCatalog {
    /// Creates an empty catalog rooted at `assets_dir`.
    pub fn new(assets_dir: PathBuf) -> Self {
        Self {
            assets_dir,
            entries: Vec::new(),
            categories: Vec::new(),
            active_category: None,
            search_query: String::new(),
            structure_version: 0,
            filter_version: 0,
            metadata_version: 0,
            by_asset_id: HashMap::new(),
        }
    }

    /// Scans `assets_dir` on disk, loading handles for newly added files and removing deleted ones
    /// while preserving existing handles so hot-reloading continues uninterrupted.
    pub fn sync_with_disk(&mut self, asset_server: &AssetServer) -> CatalogDiff {
        let paths = discover_image_paths(&self.assets_dir);
        self.sync_paths(&paths, |path| asset_server.load(path.to_string()))
    }

    /// Reconciles the catalog against a sorted list of asset-relative paths.
    pub fn sync_paths(
        &mut self,
        paths: &[String],
        mut load_handle: impl FnMut(&str) -> Handle<Image>,
    ) -> CatalogDiff {
        let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let mut existing: HashMap<String, ArtEntry> = self
            .entries
            .drain(..)
            .map(|entry| (entry.path.clone(), entry))
            .collect();

        let removed = existing
            .keys()
            .filter(|path| !wanted.contains(path.as_str()))
            .count();
        let mut added = 0;

        let mut next_entries = Vec::with_capacity(paths.len());
        let mut categories = BTreeSet::new();
        for path in paths {
            let entry = if let Some(existing_entry) = existing.remove(path) {
                existing_entry
            } else {
                added += 1;
                let file_name = file_name_for_path(path);
                let category = category_for_path(path);
                let handle = load_handle(path);
                ArtEntry {
                    path: path.clone(),
                    file_name,
                    category,
                    handle,
                    pixel_size: None,
                }
            };
            categories.insert(entry.category.clone());
            next_entries.push(entry);
        }

        self.entries = next_entries;
        self.categories = categories.into_iter().collect();
        self.rebuild_index();

        if let Some(active) = &self.active_category
            && !self.categories.iter().any(|cat| cat == active)
        {
            self.active_category = None;
        }

        let diff = CatalogDiff { added, removed };
        if diff.changed() {
            self.structure_version += 1;
            self.filter_version += 1;
        }
        diff
    }

    fn rebuild_index(&mut self) {
        self.by_asset_id.clear();
        for (index, entry) in self.entries.iter().enumerate() {
            self.by_asset_id.insert(entry.handle.id(), index);
        }
    }

    /// Returns the catalog index for an `Image` asset id, if tracked.
    pub fn index_for_asset_id(&self, id: AssetId<Image>) -> Option<usize> {
        self.by_asset_id.get(&id).copied()
    }

    /// Looks up a catalog entry by its asset-relative path.
    pub fn index_for_path(&self, path: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.path == path)
    }

    /// Sets the active category filter (`None` shows all categories).
    pub fn set_category(&mut self, category: Option<String>) {
        if self.active_category != category {
            self.active_category = category;
            self.filter_version += 1;
        }
    }

    /// Sets the case-insensitive search substring.
    pub fn set_search(&mut self, query: String) {
        if self.search_query != query {
            self.search_query = query;
            self.filter_version += 1;
        }
    }

    /// Returns catalog indices matching the current category and search query.
    pub fn filtered_indices(&self) -> Vec<usize> {
        let needle = self.search_query.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                let category_ok = self
                    .active_category
                    .as_deref()
                    .is_none_or(|active| entry.category == active);
                if !category_ok {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                entry.path.to_lowercase().contains(&needle)
                    || entry.file_name.to_lowercase().contains(&needle)
                    || entry.category.to_lowercase().contains(&needle)
            })
            .map(|(index, _)| index)
            .collect()
    }
}

/// Live file-watcher reload status displayed in the top toolbar.
#[derive(Resource, Default, Debug)]
pub struct ReloadStatus {
    /// Most recently hot-reloaded asset path, if any.
    pub last_reloaded: Option<String>,
    /// Total image hot-reloads observed since opening the window.
    pub total_reloads: u64,
    /// Remaining seconds for the active green reload pulse.
    pub highlight_secs: f32,
}

impl ReloadStatus {
    /// Records a hot-reload of `path` and resets the highlight pulse.
    pub fn record(&mut self, path: &str) {
        self.last_reloaded = Some(path.to_string());
        self.total_reloads += 1;
        self.highlight_secs = RELOAD_HIGHLIGHT_SECS;
    }

    /// Advances the highlight pulse countdown.
    pub fn tick(&mut self, dt: f32) {
        if self.highlight_secs > 0.0 {
            self.highlight_secs = (self.highlight_secs - dt).max(0.0);
        }
    }

    /// Formats the status badge text shown in the toolbar.
    pub fn label(&self) -> String {
        match (&self.last_reloaded, self.highlight_secs > 0.0) {
            (Some(path), true) => format!("Reloaded {}", file_name_for_path(path)),
            (Some(_), false) => {
                let noun = if self.total_reloads == 1 {
                    "reload"
                } else {
                    "reloads"
                };
                format!("Live watch ({} {noun})", self.total_reloads)
            }
            (None, _) => "Live watch active".into(),
        }
    }
}

/// Periodic timer for scanning `assets/` to pick up newly created image files.
#[derive(Resource, Debug)]
pub struct RescanTimer(pub Timer);

impl Default for RescanTimer {
    fn default() -> Self {
        Self(Timer::new(RESCAN_INTERVAL, TimerMode::Repeating))
    }
}

/// Resolves the `assets/` directory matching Bevy's asset root conventions.
pub fn resolve_assets_dir() -> PathBuf {
    if let Ok(root) = std::env::var("BEVY_ASSET_ROOT") {
        let candidate = PathBuf::from(root).join("assets");
        if candidate.is_dir() {
            return candidate;
        }
    }
    if let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") {
        let candidate = PathBuf::from(manifest).join("assets");
        if candidate.is_dir() {
            return candidate;
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join("assets");
        if candidate.is_dir() {
            return candidate;
        }
    }
    PathBuf::from("assets")
}

/// Returns whether `path` has a supported raster image extension.
pub fn is_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    )
}

/// Recursively collects all supported image paths relative to `assets_dir`, sorted cleanly.
pub fn discover_image_paths(assets_dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    collect_images_recursive(assets_dir, assets_dir, &mut found);
    found.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    found
}

fn collect_images_recursive(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_images_recursive(root, &path, out);
        } else if path.is_file()
            && is_image_path(&path)
            && let Ok(rel) = path.strip_prefix(root)
        {
            let normalized = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            out.push(normalized);
        }
    }
}

/// Extracts the category chip name for an asset-relative path.
///
/// Paths under `minigames/<name>/...` use `<name>`; other subfolders use their top folder.
pub fn category_for_path(relative_path: &str) -> String {
    let mut parts = relative_path.split('/');
    let Some(first) = parts.next() else {
        return "root".into();
    };
    let Some(second) = parts.next() else {
        return "root".into();
    };
    if first == "minigames" {
        if parts.next().is_some() {
            second.to_string()
        } else {
            "minigames".into()
        }
    } else {
        first.to_string()
    }
}

/// Returns just the file name portion of a forward-slash relative path.
pub fn file_name_for_path(relative_path: &str) -> String {
    relative_path
        .rsplit('/')
        .next()
        .unwrap_or(relative_path)
        .to_string()
}

/// Populates [`ArtCatalog`] on startup from the resolved `assets/` folder.
pub fn init_catalog(asset_server: Res<AssetServer>, mut commands: Commands) {
    let assets_dir = resolve_assets_dir();
    let mut catalog = ArtCatalog::new(assets_dir.clone());
    let diff = catalog.sync_with_disk(&asset_server);
    info!(
        "Art Studio discovered {} images in {} ({} categories)",
        diff.added,
        assets_dir.display(),
        catalog.categories.len()
    );
    commands.insert_resource(catalog);
}

/// Periodically checks `assets/` for newly added or removed image files.
pub fn poll_disk_for_new_art(
    time: Res<Time>,
    mut timer: ResMut<RescanTimer>,
    asset_server: Res<AssetServer>,
    mut catalog: ResMut<ArtCatalog>,
) {
    if !timer.0.tick(time.delta()).just_finished() {
        return;
    }
    let diff = catalog.sync_with_disk(&asset_server);
    if diff.changed() {
        info!(
            "Art Studio rescanned assets/: +{} added, -{} removed ({} total)",
            diff.added,
            diff.removed,
            catalog.entries.len()
        );
    }
}

/// Watches `AssetEvent<Image>` to populate image sizes and announce live hot-reloads.
pub fn track_image_asset_events(
    mut events: MessageReader<AssetEvent<Image>>,
    images: Res<Assets<Image>>,
    mut catalog: ResMut<ArtCatalog>,
    mut reload_status: ResMut<ReloadStatus>,
) {
    for event in events.read() {
        match *event {
            AssetEvent::Added { id } | AssetEvent::LoadedWithDependencies { id } => {
                sync_entry_size(id, &images, &mut catalog);
            }
            AssetEvent::Modified { id } => {
                if let Some(index) = catalog.index_for_asset_id(id) {
                    let path = catalog.entries[index].path.clone();
                    sync_entry_size(id, &images, &mut catalog);
                    reload_status.record(&path);
                    info!("Hot-reloaded art asset: {path}");
                }
            }
            AssetEvent::Removed { .. } | AssetEvent::Unused { .. } => {}
        }
    }
}

fn sync_entry_size(id: AssetId<Image>, images: &Assets<Image>, catalog: &mut ArtCatalog) {
    let Some(index) = catalog.index_for_asset_id(id) else {
        return;
    };
    let Some(image) = images.get(id) else {
        return;
    };
    let size = image.size();
    if size.x > 0 && size.y > 0 && catalog.entries[index].pixel_size != Some(size) {
        catalog.entries[index].pixel_size = Some(size);
        catalog.metadata_version += 1;
    }
}

/// Fills in any already-loaded image sizes that finished before the first event pass.
pub fn backfill_loaded_sizes(images: Res<Assets<Image>>, mut catalog: ResMut<ArtCatalog>) {
    let mut updated = false;
    for entry in &mut catalog.entries {
        if entry.pixel_size.is_none()
            && let Some(image) = images.get(&entry.handle)
        {
            let size = image.size();
            if size.x > 0 && size.y > 0 {
                entry.pixel_size = Some(size);
                updated = true;
            }
        }
    }
    if updated {
        catalog.metadata_version += 1;
    }
}

/// Ticks the hot-reload highlight pulse in the top toolbar.
pub fn tick_reload_status(time: Res<Time>, mut status: ResMut<ReloadStatus>) {
    status.tick(time.delta_secs());
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use bevy::prelude::*;

    use super::{
        ArtCatalog, ReloadStatus, category_for_path, discover_image_paths, file_name_for_path,
        is_image_path,
    };

    #[test]
    fn extracts_clean_categories_for_repo_layout() {
        assert_eq!(category_for_path("minigames/racing/car.png"), "racing");
        assert_eq!(
            category_for_path("minigames/two_player_pong/ball.png"),
            "two_player_pong"
        );
        assert_eq!(category_for_path("avatars/cat.png"), "avatars");
        assert_eq!(category_for_path("menu/gear.png"), "menu");
        assert_eq!(category_for_path("loose.png"), "root");
        assert_eq!(category_for_path("minigames/shared.png"), "minigames");
    }

    #[test]
    fn recognizes_supported_image_extensions_case_insensitively() {
        assert!(is_image_path(Path::new("car.png")));
        assert!(is_image_path(Path::new("CAR.PNG")));
        assert!(is_image_path(Path::new("preview.webp")));
        assert!(is_image_path(Path::new("photo.JPG")));
        assert!(!is_image_path(Path::new("sound.wav")));
        assert!(!is_image_path(Path::new("FiraMono-Regular.ttf")));
    }

    #[test]
    fn discovers_real_project_art_assets() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let found = discover_image_paths(&assets);
        assert!(found.contains(&"avatars/cat.png".to_string()));
        assert!(found.contains(&"minigames/racing/car.png".to_string()));
        assert!(found.contains(&"menu/background.png".to_string()));
        assert!(
            found.iter().all(|p| !p.ends_with(".wav")),
            "audio files should not be included"
        );
    }

    #[test]
    fn sync_and_filter_preserve_handles_and_match_category_and_search() {
        let mut catalog = ArtCatalog::new(PathBuf::from("assets"));
        let paths = vec![
            "avatars/cat.png".into(),
            "menu/gear.png".into(),
            "minigames/racing/car.png".into(),
            "minigames/sumo/rammer.png".into(),
        ];
        let diff = catalog.sync_paths(&paths, |_| Handle::default());
        assert_eq!(diff.added, 4);
        assert_eq!(diff.removed, 0);
        assert_eq!(
            catalog.categories,
            vec!["avatars", "menu", "racing", "sumo"]
        );

        // Re-syncing identical paths is a no-op.
        let again = catalog.sync_paths(&paths, |_| Handle::default());
        assert!(!again.changed());

        catalog.set_category(Some("racing".into()));
        assert_eq!(catalog.filtered_indices(), vec![2]);

        catalog.set_category(None);
        catalog.set_search("cat".into());
        assert_eq!(catalog.filtered_indices(), vec![0]);

        catalog.set_search("MINIGAMES/SUMO".into());
        assert_eq!(catalog.filtered_indices(), vec![3]);
    }

    #[test]
    fn reload_status_formats_pulse_and_count() {
        let mut status = ReloadStatus::default();
        assert_eq!(status.label(), "Live watch active");

        status.record("minigames/racing/car.png");
        assert_eq!(file_name_for_path("minigames/racing/car.png"), "car.png");
        assert_eq!(status.label(), "Reloaded car.png");
        assert_eq!(status.total_reloads, 1);

        status.tick(10.0);
        assert_eq!(status.label(), "Live watch (1 reload)");

        status.record("avatars/cat.png");
        status.tick(10.0);
        assert_eq!(status.label(), "Live watch (2 reloads)");
    }
}
