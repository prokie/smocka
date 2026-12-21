//! The textures 3D Shooter's arenas are covered in, drawn by `tools/make_art.py` in white and grey
//! for each arena to tint.
//!
//! They repeat over surfaces seen from up close to right across the arena, so they need mipmaps,
//! or they'd shimmer in the distance as the camera moves. PNGs have none and Bevy doesn't make
//! them, so they're made here ([`add_mipmaps`]).

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    ImageAddressMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor,
    TextureFormatPixelInfo,
};
use bevy::prelude::*;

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

/// Add every smaller size of `image`, each half the last one, down to a single pixel. Only for
/// images with one byte per channel. It averages colours as they're stored, which is close enough
/// for tiles this plain.
fn add_mipmaps(image: &mut Image) {
    let format = image.texture_descriptor.format;
    let (mut width, mut height) = (image.width() as usize, image.height() as usize);
    let channels = usize::from(format.components());
    if format.pixel_size().ok() != Some(channels) {
        warn!("Can't make mipmaps for a {format:?} image");
        return;
    }
    let Some(data) = image.data.as_mut() else {
        return;
    };
    let mut start = 0;
    let mut levels = 1;
    while width > 1 || height > 1 {
        let (half_width, half_height) = ((width / 2).max(1), (height / 2).max(1));
        for y in 0..half_height {
            for x in 0..half_width {
                for channel in 0..channels {
                    let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .into_iter()
                        .map(|(right, down)| {
                            let x = (2 * x + right).min(width - 1);
                            let y = (2 * y + down).min(height - 1);
                            u32::from(data[start + (y * width + x) * channels + channel])
                        })
                        .sum();
                    data.push(((sum + 2) / 4) as u8);
                }
            }
        }
        start += width * height * channels;
        (width, height) = (half_width, half_height);
        levels += 1;
    }
    image.texture_descriptor.mip_level_count = levels;
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::prelude::*;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

    use super::{Tile, add_mipmaps};

    fn image(width: u32, height: u32, data: Vec<u8>) -> Image {
        Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }

    #[test]
    fn every_tile_is_in_its_own_place() {
        for (index, tile) in Tile::ALL.into_iter().enumerate() {
            assert_eq!(tile as usize, index);
            assert!(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets")
                    .join(tile.path())
                    .is_file(),
                "{tile:?} is missing"
            );
        }
    }

    #[test]
    fn mipmaps_average_down_to_one_pixel() {
        // Two black and two white columns: 4×2, then 2×1, then 1×1.
        let row = [[0; 4], [0; 4], [255; 4], [255; 4]].concat();
        let mut image = image(4, 2, [row.clone(), row].concat());
        add_mipmaps(&mut image);
        assert_eq!(image.texture_descriptor.mip_level_count, 3);
        let data = image.data.unwrap();
        assert_eq!(data.len(), (8 + 2 + 1) * 4);
        assert_eq!(data[32..40], [0, 0, 0, 0, 255, 255, 255, 255]);
        assert_eq!(data[40..], [128; 4]);
    }

    #[test]
    fn mipmaps_of_odd_sizes_are_the_size_the_gpu_expects() {
        let mut image = image(6, 3, vec![9; 6 * 3 * 4]);
        add_mipmaps(&mut image);
        // 6×3, 3×1, 1×1.
        assert_eq!(image.texture_descriptor.mip_level_count, 3);
        assert_eq!(image.data.unwrap(), vec![9; (18 + 3 + 1) * 4]);
    }
}
