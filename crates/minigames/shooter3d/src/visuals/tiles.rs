//! The textures 3D Shooter's arenas are covered in, drawn by `tools/make_art.py` in white and grey
//! for each arena to tint.
//!
//! They repeat over surfaces seen from up close to right across the arena, so they need mipmaps,
//! or they'd shimmer in the distance as the camera moves. PNGs have none and Bevy doesn't make
//! them, so they're made here (see [`add_mipmaps`]).

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;

use smocka_shared::minigames::mipmaps::add_mipmaps;

/// How many samples to take along a surface seen at a slant, to keep it sharp.
const ANISOTROPY: u16 = 8;

/// A texture that repeats without a seam, though [`Wall`](Self::Wall) only sideways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tile {
    Floor,
    Wall,
    Crate,
    Plate,
    /// Points towards the top of the picture.
    Chevrons,
    Stripes,
}

impl Tile {
    const ALL: [Tile; 6] = [
        Tile::Floor,
        Tile::Wall,
        Tile::Crate,
        Tile::Plate,
        Tile::Chevrons,
        Tile::Stripes,
    ];

    const fn path(self) -> &'static str {
        match self {
            Tile::Floor => "minigames/shooter3d/floor.png",
            Tile::Wall => "minigames/shooter3d/wall.png",
            Tile::Crate => "minigames/shooter3d/crate.png",
            Tile::Plate => "minigames/shooter3d/plate.png",
            Tile::Chevrons => "minigames/shooter3d/chevrons.png",
            Tile::Stripes => "minigames/shooter3d/stripes.png",
        }
    }

    /// How wide and tall one repeat is meant to be (metres).
    pub(super) const fn size(self) -> Vec2 {
        match self {
            Tile::Floor | Tile::Wall => Vec2::splat(4.0),
            Tile::Crate | Tile::Plate | Tile::Chevrons => Vec2::splat(1.0),
            Tile::Stripes => Vec2::new(0.4, 0.2),
        }
    }
}

/// Every [`Tile`]'s texture, in [`Tile::ALL`]'s order.
#[derive(Resource)]
pub(super) enum Tiles {
    /// As they are in the files.
    Loading([Handle<Image>; Tile::ALL.len()]),
    /// With mipmaps. `None` for one that couldn't be loaded.
    Ready([Option<Handle<Image>>; Tile::ALL.len()]),
}

impl Tiles {
    /// The texture of `tile`, if it could be loaded.
    pub(super) fn image(&self, tile: Tile) -> Option<Handle<Image>> {
        match self {
            Tiles::Loading(_) => None,
            Tiles::Ready(images) => images[tile as usize].clone(),
        }
    }
}

/// Loads the [`Tiles`] as the app starts, so an arena never has to wait for them.
pub(super) struct TilesPlugin;

impl Plugin for TilesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_tiles);
        app.add_systems(Update, finish_tiles.run_if(not(tiles_ready)));
    }
}

/// Whether every tile has loaded, or failed to. Works as a run condition.
pub(super) fn tiles_ready(tiles: Option<Res<Tiles>>) -> bool {
    tiles.is_some_and(|tiles| matches!(*tiles, Tiles::Ready(_)))
}

fn load_tiles(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(Tiles::Loading(Tile::ALL.map(|tile| {
        assets
            .load_builder()
            .with_settings(|settings: &mut ImageLoaderSettings| {
                settings.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                    address_mode_u: ImageAddressMode::Repeat,
                    address_mode_v: ImageAddressMode::Repeat,
                    anisotropy_clamp: ANISOTROPY,
                    ..ImageSamplerDescriptor::linear()
                });
            })
            .load(tile.path())
    })));
}

/// Give the tiles their mipmaps once all of them are here.
fn finish_tiles(
    mut tiles: ResMut<Tiles>,
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
) {
    let Tiles::Loading(loading) = &*tiles else {
        return;
    };
    let failed = |handle: &Handle<Image>| assets.load_state(handle).is_failed();
    if !loading
        .iter()
        .all(|handle| images.contains(handle) || failed(handle))
    {
        return;
    }
    let ready = Tile::ALL.map(|tile| {
        // A copy, because a material that already uses an image doesn't notice it changing size.
        let Some(mut image) = images.get(&loading[tile as usize]).cloned() else {
            warn!("Drawing 3D Shooter's arenas without {}", tile.path());
            return None;
        };
        add_mipmaps(&mut image);
        image.asset_usage = RenderAssetUsages::RENDER_WORLD;
        Some(images.add(image))
    });
    *tiles = Tiles::Ready(ready);
}

#[cfg(test)]
mod tests {
    use super::Tile;

    #[test]
    fn every_tile_is_in_its_own_place() {
        for (index, tile) in Tile::ALL.into_iter().enumerate() {
            assert_eq!(tile as usize, index);
            assert!(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../assets")
                    .join(tile.path())
                    .is_file(),
                "{tile:?} is missing"
            );
        }
    }
}
