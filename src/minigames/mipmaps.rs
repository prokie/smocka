//! Mipmaps: the smaller copies of a texture the GPU uses where it's further away. Without them,
//! a texture that repeats shimmers in the distance. Bevy doesn't make them for images that have
//! none.

use bevy::image::TextureFormatPixelInfo;
use bevy::prelude::*;

/// Add every smaller size of `image`, each half the last one, down to a single pixel. Only for
/// images with one byte per channel. It averages colours as they're stored, which is close enough
/// for plain ones.
pub(super) fn add_mipmaps(image: &mut Image) {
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

    use super::add_mipmaps;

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
