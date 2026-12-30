//! The scroll wheel, which moves a third-person camera closer to whoever it follows and further
//! away.

use std::ops::DerefMut;

use bevy::ecs::component::Mutable;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::prelude::*;

use crate::ui::MenuOverlay;

/// How many times the distance it is after one notch of the scroll wheel towards whoever it follows.
const NOTCH: f32 = 0.86;
/// How fast the camera glides to where it was zoomed, as an exponential rate (per second).
const RATE: f32 = 12.0;

/// How far behind whoever it follows a camera is, in metres. Local only. Each minigame keeps one in
/// a resource of its own for [`scroll_zoom`], so it stays as the player likes it from one round to
/// the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollZoom {
    wanted: f32,
    now: f32,
    nearest: f32,
    farthest: f32,
}

impl ScrollZoom {
    /// `usual` until the player scrolls, and then from `nearest` to `farthest`.
    pub const fn new(usual: f32, nearest: f32, farthest: f32) -> Self {
        Self {
            wanted: usual,
            now: usual,
            nearest,
            farthest,
        }
    }

    /// How far away the camera is now, which glides to where it was zoomed.
    pub fn distance(&self) -> f32 {
        self.now
    }

    /// Up is closer.
    fn scroll(&mut self, lines: f32) {
        self.wanted = (self.wanted * NOTCH.powf(lines)).clamp(self.nearest, self.farthest);
    }
}

/// Zoom the camera of the minigame that keeps its [`ScrollZoom`] in `Z`. With a menu open, the
/// wheel scrolls that instead.
pub fn scroll_zoom<Z>(
    time: Res<Time>,
    scroll: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    overlays: Query<(), MenuOverlay>,
    mut zoom: ResMut<Z>,
) where
    Z: Resource<Mutability = Mutable> + DerefMut<Target = ScrollZoom>,
{
    if overlays.is_empty() {
        zoom.scroll(scroll.to_lines(&pixels_per_line).delta.y);
    }
    let wanted = zoom.wanted;
    zoom.now.smooth_nudge(&wanted, RATE, time.delta_secs());
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::input::mouse::MouseScrollUnit;

    use super::*;
    use crate::ui::OverlayMenu;

    const USUAL: f32 = 4.0;
    const NEAREST: f32 = 1.8;
    const FARTHEST: f32 = 9.0;

    #[derive(Resource, Deref, DerefMut)]
    struct Zoom(ScrollZoom);

    #[test]
    fn the_wheel_zooms_within_limits_and_leaves_menus_alone() {
        let mut world = World::new();
        world.insert_resource(Zoom(ScrollZoom::new(USUAL, NEAREST, FARTHEST)));
        world.init_resource::<MouseScrollPixelsPerLine>();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs(1));
        world.insert_resource(time);
        let scroll = |world: &mut World, unit, y| {
            world.insert_resource(AccumulatedMouseScroll {
                unit,
                delta: Vec2::new(0.0, y),
            });
            world.run_system_once(scroll_zoom::<Zoom>).unwrap();
            world.resource::<Zoom>().distance()
        };
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;

        assert!(near(scroll(&mut world, MouseScrollUnit::Line, 0.0), USUAL));
        let closer = scroll(&mut world, MouseScrollUnit::Line, 1.0);
        assert!(near(closer, USUAL * NOTCH), "{closer}");
        // A touchpad scrolls by pixels.
        let back = scroll(&mut world, MouseScrollUnit::Pixel, -100.0);
        assert!(near(back, USUAL), "{back}");
        let nearest = scroll(&mut world, MouseScrollUnit::Line, 50.0);
        assert!(near(nearest, NEAREST), "{nearest}");
        let farthest = scroll(&mut world, MouseScrollUnit::Line, -50.0);
        assert!(near(farthest, FARTHEST), "{farthest}");

        world.spawn(OverlayMenu);
        let still = scroll(&mut world, MouseScrollUnit::Line, 5.0);
        assert!(near(still, FARTHEST), "{still}");
    }
}
