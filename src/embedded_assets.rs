//! Compile-time embedded `assets/` for single-file release builds (`--no-default-features`).
//!
//! Registers an in-memory [`MemoryAssetReader`] as Bevy's default [`AssetSourceId::Default`]
//! before [`DefaultPlugins`] initializes, so every `assets.load(...)` call reads directly from the
//! executable without needing a sibling `assets/` directory on disk.

use std::path::Path;

use bevy::asset::io::memory::{Dir, MemoryAssetReader};
use bevy::asset::io::{AssetSourceBuilder, AssetSourceId};
use bevy::prelude::*;

include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));

/// Look up an embedded asset's raw bytes by its forward-slash path relative to `assets/`
/// (e.g. `"minigames/mimic/wolf.wav"`).
pub fn get(path: &str) -> Option<&'static [u8]> {
    EMBEDDED_ASSETS
        .binary_search_by_key(&path, |&(key, _)| key)
        .ok()
        .map(|index| EMBEDDED_ASSETS[index].1)
}

/// Register the embedded `assets/` tree as Bevy's default asset source.
///
/// Must be called **before** [`DefaultPlugins`] (or [`AssetPlugin`]) is added to `app`, so
/// `AssetPlugin` uses this in-memory source instead of opening `assets/` on disk.
pub fn register_default_source(app: &mut App) {
    let dir = Dir::default();
    for &(path, bytes) in EMBEDDED_ASSETS {
        dir.insert_asset(Path::new(path), bytes);
    }
    app.register_asset_source(
        AssetSourceId::Default,
        AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
    );
}

#[cfg(test)]
mod tests {
    use bevy::asset::io::AssetSourceId;
    use bevy::prelude::*;
    use bevy::tasks::block_on;

    use super::{EMBEDDED_ASSETS, get, register_default_source};
    use crate::minigames::mimic::config::CLIPS;
    use crate::minigames::mimic::round::load_clip;

    #[test]
    fn embedded_assets_table_is_sorted_and_covers_game_assets() {
        assert!(
            !EMBEDDED_ASSETS.is_empty(),
            "release build must embed assets/"
        );
        assert!(
            EMBEDDED_ASSETS.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "EMBEDDED_ASSETS must be strictly sorted for binary_search"
        );
        assert!(get("menu/background.png").is_some());
        assert!(get("minigames/two_player_pong/ball.png").is_some());
        for clip in CLIPS {
            assert!(
                load_clip(clip).is_ok(),
                "Mimic clip {} should decode from embedded assets",
                clip.file
            );
        }
    }

    #[test]
    fn default_asset_source_serves_embedded_bytes_without_disk() {
        let mut app = App::new();
        register_default_source(&mut app);
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()));

        let server = app.world().resource::<AssetServer>();
        let source = server.get_source(AssetSourceId::Default).unwrap();
        let bytes = block_on(async {
            let mut reader = source
                .reader()
                .read(std::path::Path::new("menu/background.png"))
                .await
                .unwrap();
            let mut buf = Vec::new();
            reader.read_to_end(&mut buf).await.unwrap();
            buf
        });
        assert_eq!(bytes.as_slice(), get("menu/background.png").unwrap());
    }
}
