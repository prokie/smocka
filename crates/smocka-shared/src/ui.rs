//! UI shared by the menus, the minigames and the party board: HUD styling, animated callouts, how
//! big it all is, and the marker for overlay menus.

pub mod callouts;
pub mod hud;
pub mod scale;
pub mod waypoints;

use bevy::prelude::*;

/// Marks an in-session overlay menu (Esc menu, Controls, Display, Sound, Settings, Party Games).
/// Each of those screens requires it.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct OverlayMenu;

/// Query filter matching any in-session overlay menu, so minigames that grab the cursor know when
/// to release it.
pub type MenuOverlay = With<OverlayMenu>;
