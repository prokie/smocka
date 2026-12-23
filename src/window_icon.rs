//! The game's icon on its window: in the title bar, the taskbar and the window switcher.
//!
//! Only Windows and X11 let a window bring its own icon. macOS takes it from an app bundle and
//! Wayland from an installed `.desktop` file, so there this does nothing. The icon of the Windows
//! executable itself is put in by `build.rs`. Both are drawn by `tools/make_art.py`.

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::window::RawHandleWrapper;
use bevy::winit::WINIT_WINDOWS;
use winit::window::Icon;

/// Puts the game's icon on every window it opens.
pub struct WindowIconPlugin;

impl Plugin for WindowIconPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, set_window_icon);
    }
}

/// Give each window the icon once `winit` has opened it, which is when Bevy adds its
/// [`RawHandleWrapper`].
fn set_window_icon(
    opened: Query<(Entity, &Window), Added<RawHandleWrapper>>,
    // `winit`'s windows can only be reached from the main thread.
    _main_thread: NonSendMarker,
) {
    if opened.is_empty() {
        return;
    }
    let icon = match load_icon() {
        Ok(icon) => icon,
        Err(error) => {
            error!("Couldn't load the window icon: {error}");
            return;
        }
    };
    WINIT_WINDOWS.with_borrow(|windows| {
        for (entity, window) in &opened {
            if let Some(opened) = windows.get_window(entity) {
                opened.set_window_icon(Some(icon.clone()));
                debug!("Set the icon of the window {:?}", window.title);
            }
        }
    });
}

/// The icon in the executable, which has a version drawn for each size. Windows would scale one
/// big picture down roughly.
#[cfg(windows)]
fn load_icon() -> Result<Icon> {
    use winit::platform::windows::IconExtWindows;

    /// The id `build.rs` gives it (`winresource`'s default).
    const ICON_ID: u16 = 1;
    Ok(Icon::from_resource(ICON_ID, None)?)
}

#[cfg(not(windows))]
fn load_icon() -> Result<Icon> {
    use bevy::asset::RenderAssetUsages;
    use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};

    const ICON: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/icon/smocka.png"));
    let image = Image::from_buffer(
        ICON,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::MAIN_WORLD,
    )?;
    let (width, height) = (image.width(), image.height());
    let pixels = image.data.ok_or("the icon has no pixels")?;
    Ok(Icon::from_rgba(pixels, width, height)?)
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::load_icon;

    #[test]
    fn the_icon_loads() {
        load_icon().unwrap();
    }
}
