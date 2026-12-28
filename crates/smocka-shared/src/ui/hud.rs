//! Shared HUD styling tokens, safe-zone insets, and helper builders used across minigame HUDs so
//! corner panels, pills, and text contrast stay visually consistent and never collide with the
//! global FPS badge or bottom-left `"Esc: menu"` pill.

use bevy::picking::Pickable;
use bevy::prelude::*;

/// Standard screen-edge margin for corner HUD panels, in pixels.
pub const HUD_EDGE_MARGIN: f32 = 16.0;
/// Top inset clear of the top-right FPS overlay badge, in pixels.
pub const HUD_TOP_SAFE: f32 = 44.0;
/// Bottom inset clear of the bottom-left `"Esc: menu"` pill, in pixels.
pub const HUD_BOTTOM_SAFE: f32 = 46.0;

/// Translucent dark slate backdrop behind in-game HUD panels and pills.
pub const HUD_PANEL_BG: Color = Color::srgba(0.06, 0.08, 0.13, 0.76);
/// Standard corner radius for in-game HUD panels, in pixels.
pub const HUD_PANEL_RADIUS: f32 = 8.0;

/// Subtle drop shadow improving text legibility over bright 3D scenes.
pub const HUD_SHADOW: TextShadow = TextShadow {
    offset: Vec2::new(1.5, 1.5),
    color: Color::srgba(0.0, 0.0, 0.0, 0.55),
};

/// Non-interactive HUD text with a subtle drop shadow.
pub fn hud_text(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(color),
        HUD_SHADOW,
        Pickable::IGNORE,
    )
}

/// Standard padded column node for a translucent HUD panel.
pub fn hud_panel_node(padding_x: f32, padding_y: f32) -> Node {
    Node {
        padding: UiRect::axes(px(padding_x), px(padding_y)),
        border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
        flex_direction: FlexDirection::Column,
        ..default()
    }
}
