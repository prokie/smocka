//! Bigger UI in bigger windows. Menus and HUDs are laid out in pixels, for a 1280 × 720 window. In a
//! much bigger one they'd be tiny, so [`UiScalePlugin`] grows them all with Bevy's [`UiScale`].
//!
//! With that, a UI pixel is no longer a window pixel: use [`world_to_ui`] and [`ui_viewport_size`]
//! to put UI over something in the world.
//!
//! Sizes in window pixels aren't whole numbers either. Bevy rounds a node and its padding by
//! themselves, which can leave a [`Text`] with padding of its own a pixel too little room for its
//! last word. Give those [`TextLayout::no_wrap`], or put the padding on a parent.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

/// The window size that menus and HUDs are laid out to fit, in logical pixels.
const DESIGN_SIZE: Vec2 = Vec2::new(1280.0, 720.0);
/// How much of the extra room in a bigger window makes the UI bigger, from 0 (none of it) to 1 (the
/// UI always fills as much of the window as in a [`DESIGN_SIZE`] one). The rest is left free.
const GROWTH: f32 = 0.5;
/// Scales are rounded down to one of this many steps per 1.0, as every new one has all text
/// redrawn, and kept in memory, at a new size. Resizing a window goes through many sizes.
const STEPS: f32 = 20.0;

/// Keeps [`UiScale`] in line with the size of the primary window.
pub struct UiScalePlugin;

impl Plugin for UiScalePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiScale>();
        // Before anything places UI by it.
        app.add_systems(PreUpdate, scale_ui_to_window);
    }
}

fn scale_ui_to_window(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mut scale: ResMut<UiScale>,
) {
    let Some(window) = window else {
        return;
    };
    let fitting = scale_for(window.size());
    if (scale.0 - fitting).abs() > f32::EPSILON {
        debug!("UI scale {} -> {fitting}", scale.0);
        scale.0 = fitting;
    }
}

/// How big the UI is in a `window` of this many logical pixels. That already counts the scaling set
/// in the system's display settings. Never less than 1, nor so much that a screen which fits a
/// [`DESIGN_SIZE`] window no longer fits.
fn scale_for(window: Vec2) -> f32 {
    let filling = (window / DESIGN_SIZE).min_element().max(1.0);
    let scale = 1.0 + (filling - 1.0) * GROWTH;
    (scale * STEPS).floor() / STEPS
}

/// Where `camera`, which is at `camera_at`, draws the point `at` in the world, in UI pixels from the
/// top left: what to set [`Node::left`] and [`Node::top`] to. `None` if it's behind the camera.
pub fn world_to_ui(
    camera: &Camera,
    camera_at: &GlobalTransform,
    scale: &UiScale,
    at: Vec3,
) -> Option<Vec2> {
    let viewport = camera.world_to_viewport(camera_at, at).ok()?;
    Some(viewport / scale.0)
}

/// How much room there is for UI over what `camera` draws, in UI pixels.
pub fn ui_viewport_size(camera: &Camera, scale: &UiScale) -> Option<Vec2> {
    Some(camera.logical_viewport_size()? / scale.0)
}

/// Where to project a floating world-anchored UI label in [`place_world_label`].
#[derive(Debug, Clone, Copy)]
pub struct WorldLabelPlacement {
    /// World-space anchor point (typically just above the character's head).
    pub world_pos: Vec3,
    /// Pixel offset applied to the projected UI coordinates (e.g. `Vec2::new(-width / 2.0, -height)`).
    pub offset: Vec2,
    /// Optional maximum camera distance beyond which the label hides.
    pub max_distance: Option<f32>,
}

/// Project `placement` into UI coordinates, update `node`/`visibility` (and optional depth-sorted
/// `z_index` so nearer labels draw on top), and return whether the label is visible.
pub fn place_world_label(
    camera: &Camera,
    camera_at: &GlobalTransform,
    scale: &UiScale,
    placement: WorldLabelPlacement,
    node: &mut Node,
    visibility: &mut Mut<'_, Visibility>,
    z_index: Option<&mut Mut<'_, ZIndex>>,
) -> bool {
    let distance = camera_at.translation().distance(placement.world_pos);
    let shown = placement
        .max_distance
        .is_none_or(|limit| distance < limit)
        .then(|| world_to_ui(camera, camera_at, scale, placement.world_pos))
        .flatten();
    let Some(at) = shown else {
        visibility.set_if_neq(Visibility::Hidden);
        return false;
    };
    node.left = px(at.x + placement.offset.x);
    node.top = px(at.y + placement.offset.y);
    visibility.set_if_neq(Visibility::Inherited);
    if let Some(z_index) = z_index {
        z_index.set_if_neq(ZIndex(-(distance * 10.0) as i32));
    }
    true
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use bevy::window::PrimaryWindow;

    use super::{DESIGN_SIZE, UiScalePlugin, scale_for};

    #[test]
    fn ui_grows_with_the_window_and_always_fits() {
        assert_eq!(scale_for(DESIGN_SIZE), 1.0);
        assert_eq!(scale_for(Vec2::new(1920.0, 1080.0)), 1.25);
        assert_eq!(scale_for(Vec2::new(2560.0, 1440.0)), 1.5);
        assert_eq!(scale_for(Vec2::new(3840.0, 2160.0)), 2.0);
        // The tighter direction decides, and a small or minimized window doesn't shrink it.
        assert_eq!(scale_for(Vec2::new(1280.0, 1340.0)), 1.0);
        assert_eq!(scale_for(Vec2::new(3440.0, 720.0)), 1.0);
        assert_eq!(scale_for(Vec2::new(800.0, 600.0)), 1.0);
        assert_eq!(scale_for(Vec2::ZERO), 1.0);

        for step in 0..200 {
            let window = DESIGN_SIZE * (1.0 + step as f32 * 0.013);
            let room = window / scale_for(window);
            assert!(room.cmpge(DESIGN_SIZE - 0.01).all(), "{window}: {room}");
        }
    }

    #[test]
    fn resizing_the_window_scales_the_ui() {
        let mut app = App::new();
        app.add_plugins(UiScalePlugin);
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        for (width, height, scale) in [(1280.0, 720.0, 1.0), (2560.0, 1440.0, 1.5)] {
            app.world_mut()
                .get_mut::<Window>(window)
                .unwrap()
                .resolution
                .set(width, height);
            app.update();
            assert_eq!(app.world().resource::<UiScale>().0, scale);
        }
    }
}
