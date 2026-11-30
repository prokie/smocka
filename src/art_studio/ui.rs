//! Studio UI chrome: top toolbar, left searchable/draggable art palette, transparent center
//! canvas viewport, and right selected-sprite inspector with player colour tint swatches.

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::picking::prelude::*;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::{Pressed, UiGlobalTransform};
use bevy::ui_widgets::{
    Activate, Button, ControlOrientation, ScrollArea, Scrollbar, ScrollbarDragState,
    ScrollbarThumb, TextInput,
};
use bevy::window::PrimaryWindow;

use crate::config::display::ART_SCALE;
use crate::players::{PLAYER_COLORS, player_color};

use super::canvas::{
    BackgroundKind, CanvasCamera, CanvasOverlays, CanvasView, CanvasViewport, PaletteDragState,
    PlacedArt, SNAP_STEP, SearchField, SelectedArt, arrange_filtered_art, cursor_in_viewport,
    cursor_to_world, fit_camera_to_bounds, layer_to_z, placed_art_bounds, set_camera_view,
    snap_vec2, spawn_placed_art, viewport_logical_center, viewport_logical_size,
};
use super::catalog::{ArtCatalog, ReloadStatus};

const TOP_BAR_HEIGHT: f32 = 46.0;
const SIDEBAR_WIDTH: f32 = 268.0;
const THUMB_BOX_W: f32 = 58.0;
const THUMB_BOX_H: f32 = 44.0;
const THUMB_INNER_W: f32 = 52.0;
const THUMB_INNER_H: f32 = 38.0;
const SCROLLBAR_WIDTH: f32 = 6.0;
const SCROLLBAR_MIN_THUMB: f32 = 32.0;

/// Studio colour palette (dark neutral chrome so bright art stands out cleanly).
const PANEL_BG: Color = Color::srgb(0.095, 0.105, 0.14);
const TOP_BAR_BG: Color = Color::srgb(0.08, 0.09, 0.12);
const PANEL_BORDER: Color = Color::srgb(0.17, 0.19, 0.25);
const CARD_BG: Color = Color::srgb(0.13, 0.145, 0.195);
const CARD_HOVER_BG: Color = Color::srgb(0.19, 0.215, 0.29);
const THUMB_BG: Color = Color::srgb(0.20, 0.22, 0.28);
const BTN_BG: Color = Color::srgb(0.15, 0.17, 0.23);
const BTN_HOVER_BG: Color = Color::srgb(0.23, 0.26, 0.34);
const BTN_ACTIVE_BG: Color = Color::srgb(0.20, 0.42, 0.72);
const BTN_ACTIVE_HOVER_BG: Color = Color::srgb(0.26, 0.50, 0.82);
const BTN_DANGER_BG: Color = Color::srgb(0.42, 0.15, 0.18);
const BTN_DANGER_HOVER_BG: Color = Color::srgb(0.56, 0.20, 0.24);
const BTN_PRESSED_BG: Color = Color::srgb(0.32, 0.56, 0.88);
const TEXT_MUTED: Color = Color::srgb(0.64, 0.68, 0.76);
const TEXT_DIM: Color = Color::srgb(0.48, 0.52, 0.60);
const RELOAD_IDLE_BG: Color = Color::srgb(0.11, 0.20, 0.16);
const RELOAD_IDLE_TEXT: Color = Color::srgb(0.48, 0.84, 0.62);
const RELOAD_PULSE_BG: Color = Color::srgb(0.14, 0.44, 0.26);
const RELOAD_PULSE_TEXT: Color = Color::srgb(0.92, 1.0, 0.94);
const SCROLLBAR_COLOR: Color = Color::srgba(0.68, 0.72, 0.80, 0.35);
const SCROLLBAR_ACTIVE_COLOR: Color = Color::srgb(0.82, 0.86, 0.94);

/// Every clickable button action inside the Art Studio UI.
#[derive(Component, Debug, Clone, PartialEq)]
pub enum StudioButton {
    SetBackground(BackgroundKind),
    ToggleFrame,
    ToggleGrid,
    ArrangeFiltered,
    FitAll,
    ResetView,
    ClearCanvas,
    RescanDisk,
    SelectCategory(Option<String>),
    SetTint(Option<u8>),
    SetScale(f32),
    MultiplyScale(f32),
    RotateBy(f32),
    ResetRotation,
    ToggleFlipX,
    ToggleFlipY,
    LayerStep(i32),
    LayerFront,
    LayerBack,
    DuplicateSelected,
    DeleteSelected,
}

/// Marks a button whose active/toggled state highlights it in accent blue.
#[derive(Component, Default)]
pub struct ToggleHighlight(pub bool);

/// Marks a destructive button (e.g. Delete) for red styling.
#[derive(Component)]
pub struct DangerButton;

/// A draggable card in the left palette referencing `ArtCatalog::entries[self.0]`.
#[derive(Component, Debug, Clone, Copy)]
pub struct PaletteCard(pub usize);

/// Thumbnail `ImageNode` inside a palette card; resized to preserve aspect ratio once loaded.
#[derive(Component, Debug, Clone, Copy)]
pub struct PaletteThumb(pub usize);

/// Subtitle text (`"racing · 48×30 px"`) inside a palette card.
#[derive(Component, Debug, Clone, Copy)]
pub struct PaletteMeta(pub usize);

/// Container for dynamically built category filter chips.
#[derive(Component)]
pub struct CategoryChipsContainer;

/// Container for dynamically built palette cards inside the scroll area.
#[derive(Component)]
pub struct PaletteListContainer;

/// Palette scrollbar visibility marker.
#[derive(Component)]
pub struct PaletteScrollbar;

/// Summary line showing how many art files match the current filter.
#[derive(Component)]
pub struct PaletteCountText;

/// Top-bar live reload pill container and label.
#[derive(Component)]
pub struct ReloadBadge;
#[derive(Component)]
pub struct ReloadBadgeText;

/// Top-bar zoom percentage label.
#[derive(Component)]
pub struct ZoomReadoutText;

/// Floating empty-canvas hint, hidden once any sprite is placed.
#[derive(Component)]
pub struct EmptyCanvasHint;

/// Right inspector panels (toggled between empty help and active selection details).
#[derive(Component)]
pub struct InspectorEmptyPanel;
#[derive(Component)]
pub struct InspectorDetailPanel;

/// Live-updated text nodes inside [`InspectorDetailPanel`].
#[derive(Component)]
pub struct InspectorTitleText;
#[derive(Component)]
pub struct InspectorPathText;
#[derive(Component)]
pub struct InspectorSizeText;
#[derive(Component)]
pub struct InspectorWorldSizeText;
#[derive(Component)]
pub struct InspectorPosText;
#[derive(Component)]
pub struct InspectorScaleText;
#[derive(Component)]
pub struct InspectorRotText;
#[derive(Component)]
pub struct InspectorLayerText;

/// Tracks which `ArtCatalog` versions the palette UI has already built.
#[derive(Resource, Default, Debug)]
pub struct PaletteUiState {
    pub built_structure_version: u64,
    pub built_filter_version: u64,
    pub synced_metadata_version: u64,
    pub last_search_text: String,
    pub suppress_next_card_click: bool,
}

/// Computes `(width, height)` that fits `size` inside `bounds` while preserving aspect ratio.
pub fn fit_within(size: Vec2, bounds: Vec2) -> Vec2 {
    if size.x <= 0.0 || size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.x / size.x).min(bounds.y / size.y);
    Vec2::new((size.x * scale).max(2.0), (size.y * scale).max(2.0))
}

fn text_bundle(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

fn chip_button(action: StudioButton, label_text: &str, font_size: f32) -> impl Bundle {
    (
        action,
        Button,
        Hovered::default(),
        ToggleHighlight::default(),
        Node {
            padding: UiRect::axes(px(9), px(5)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(5)),
            ..default()
        },
        BackgroundColor(BTN_BG),
        children![(
            text_bundle(label_text, font_size, Color::WHITE),
            TextLayout::no_wrap()
        )],
    )
}

fn compact_button(action: StudioButton, label_text: &str) -> impl Bundle {
    (
        action,
        Button,
        Hovered::default(),
        ToggleHighlight::default(),
        Node {
            flex_grow: 1.0,
            padding: UiRect::axes(px(6), px(5)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(5)),
            ..default()
        },
        BackgroundColor(BTN_BG),
        children![(
            text_bundle(label_text, 12.0, Color::WHITE),
            TextLayout::no_wrap()
        )],
    )
}

fn divider() -> impl Bundle {
    (
        Node {
            width: px(1),
            height: px(20),
            margin: UiRect::horizontal(px(4)),
            ..default()
        },
        BackgroundColor(PANEL_BORDER),
    )
}

fn section_heading(title: &str) -> impl Bundle {
    (
        text_bundle(title, 11.0, TEXT_MUTED),
        Node {
            margin: UiRect::top(px(6)),
            ..default()
        },
    )
}

fn shortcut_row(key: &str, desc: &str) -> impl Bundle {
    (
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            column_gap: px(8),
            ..default()
        },
        children![
            (text_bundle(key, 11.5, Color::WHITE), TextLayout::no_wrap()),
            (text_bundle(desc, 11.5, TEXT_MUTED), TextLayout::no_wrap()),
        ],
    )
}

/// Spawns the full Art Studio UI layout (top bar, left palette, transparent canvas viewport, right
/// inspector).
pub fn spawn_studio_ui(mut commands: Commands) {
    commands
        .spawn((
            TabGroup::new(0),
            // Root is non-pickable so clicks inside the transparent center viewport reach the
            // 2D sprite picking backend. Opaque child panels re-enable picking by default.
            Pickable::IGNORE,
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .with_children(|root| {
            spawn_top_bar(root);

            root.spawn((
                Pickable::IGNORE,
                Node {
                    width: percent(100),
                    flex_grow: 1.0,
                    min_height: px(0),
                    flex_direction: FlexDirection::Row,
                    ..default()
                },
            ))
            .with_children(|main_row| {
                spawn_left_palette(main_row);
                spawn_canvas_viewport(main_row);
                spawn_right_inspector(main_row);
            });
        });
}

fn spawn_top_bar(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Pickable::default(),
            Node {
                width: percent(100),
                height: px(TOP_BAR_HEIGHT),
                flex_shrink: 0.0,
                padding: UiRect::horizontal(px(12)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(10),
                border: UiRect::bottom(px(1)),
                ..default()
            },
            BackgroundColor(TOP_BAR_BG),
            BorderColor::all(PANEL_BORDER),
        ))
        .with_children(|bar| {
            // Left: title + live file-watcher status badge.
            bar.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            })
            .with_children(|left| {
                left.spawn((
                    text_bundle("ART STUDIO", 15.0, Color::WHITE),
                    TextLayout::no_wrap(),
                ));
                left.spawn((
                    ReloadBadge,
                    Node {
                        padding: UiRect::axes(px(9), px(4)),
                        border_radius: BorderRadius::all(px(12)),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(RELOAD_IDLE_BG),
                    children![(
                        ReloadBadgeText,
                        text_bundle("Live watch active", 11.5, RELOAD_IDLE_TEXT),
                        TextLayout::no_wrap(),
                    )],
                ));
            });

            // Center: background presets, overlays, and canvas actions.
            bar.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(4),
                ..default()
            })
            .with_children(|center| {
                for bg in BackgroundKind::ALL {
                    center.spawn(chip_button(
                        StudioButton::SetBackground(bg),
                        bg.label(),
                        12.0,
                    ));
                }
                center.spawn(divider());
                center.spawn(chip_button(StudioButton::ToggleFrame, "640x360", 12.0));
                center.spawn(chip_button(StudioButton::ToggleGrid, "Grid", 12.0));
                center.spawn(divider());
                center.spawn(chip_button(StudioButton::ArrangeFiltered, "Arrange", 12.0));
                center.spawn(chip_button(StudioButton::FitAll, "Fit", 12.0));
                center.spawn(chip_button(StudioButton::ResetView, "Reset", 12.0));
                center.spawn(chip_button(StudioButton::ClearCanvas, "Clear", 12.0));
            });

            // Right: fixed-width zoom percentage readout.
            bar.spawn((
                ZoomReadoutText,
                text_bundle("100%", 12.5, TEXT_MUTED),
                Node {
                    min_width: px(52),
                    ..default()
                },
                TextLayout::new(Justify::Right, LineBreak::NoWrap),
            ));
        });
}

fn spawn_left_palette(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Pickable::default(),
            Node {
                width: px(SIDEBAR_WIDTH),
                height: percent(100),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(10)),
                row_gap: px(8),
                border: UiRect::right(px(1)),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(PANEL_BORDER),
        ))
        .with_children(|sidebar| {
            // Search field + Rescan button.
            sidebar
                .spawn(Node {
                    width: percent(100),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(6),
                    flex_shrink: 0.0,
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        SearchField,
                        TextInput,
                        TabIndex(0),
                        EditableText {
                            max_characters: Some(40),
                            ..EditableText::new("")
                        },
                        TextFont {
                            font_size: FontSize::Px(13.0),
                            ..default()
                        },
                        TextColor(Color::WHITE),
                        TextLayout::no_wrap(),
                        TextCursorStyle::default(),
                        Node {
                            flex_grow: 1.0,
                            min_width: px(0),
                            height: px(30),
                            padding: UiRect::axes(px(8), px(6)),
                            border: px(1).all(),
                            border_radius: BorderRadius::all(px(5)),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BorderColor::all(PANEL_BORDER),
                        BackgroundColor(TOP_BAR_BG),
                    ));
                    row.spawn(chip_button(StudioButton::RescanDisk, "Rescan", 11.5));
                });

            // Category filter chips (populated dynamically from `ArtCatalog`).
            sidebar.spawn((
                CategoryChipsContainer,
                Node {
                    width: percent(100),
                    flex_direction: FlexDirection::Row,
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(4),
                    row_gap: px(4),
                    flex_shrink: 0.0,
                    ..default()
                },
            ));

            // Matching item count.
            sidebar.spawn((
                PaletteCountText,
                text_bundle("Loading assets...", 11.0, TEXT_DIM),
                Node {
                    flex_shrink: 0.0,
                    ..default()
                },
            ));

            // Scrollable card list + thin scrollbar.
            sidebar
                .spawn(Node {
                    width: percent(100),
                    flex_grow: 1.0,
                    min_height: px(0),
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|frame| {
                    let area = frame
                        .spawn((
                            ScrollArea,
                            Node {
                                width: percent(100),
                                flex_grow: 1.0,
                                min_height: px(0),
                                flex_direction: FlexDirection::Column,
                                padding: UiRect::right(px(SCROLLBAR_WIDTH + 4.0)),
                                overflow: Overflow::scroll_y(),
                                ..default()
                            },
                        ))
                        .with_children(|area| {
                            area.spawn((
                                PaletteListContainer,
                                Node {
                                    width: percent(100),
                                    flex_direction: FlexDirection::Column,
                                    row_gap: px(5),
                                    flex_shrink: 0.0,
                                    ..default()
                                },
                            ));
                        })
                        .id();

                    frame.spawn((
                        PaletteScrollbar,
                        Scrollbar::new(area, ControlOrientation::Vertical, SCROLLBAR_MIN_THUMB),
                        Node {
                            position_type: PositionType::Absolute,
                            top: px(0),
                            bottom: px(0),
                            right: px(0),
                            width: px(SCROLLBAR_WIDTH),
                            ..default()
                        },
                        Visibility::Hidden,
                        children![(
                            Hovered::default(),
                            BackgroundColor(SCROLLBAR_COLOR),
                            ScrollbarThumb {
                                border_radius: BorderRadius::all(px(SCROLLBAR_WIDTH * 0.5)),
                                border: UiRect::ZERO,
                            },
                        )],
                    ));
                });
        });
}

fn spawn_canvas_viewport(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            CanvasViewport,
            Pickable::IGNORE,
            Node {
                flex_grow: 1.0,
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::FlexEnd,
                padding: UiRect::bottom(px(16)),
                ..default()
            },
        ))
        .with_children(|viewport| {
            viewport.spawn((
                EmptyCanvasHint,
                Pickable::IGNORE,
                Node {
                    padding: UiRect::axes(px(14), px(8)),
                    border_radius: BorderRadius::all(px(8)),
                    border: px(1).all(),
                    ..default()
                },
                BackgroundColor(TOP_BAR_BG.with_alpha(0.85)),
                BorderColor::all(PANEL_BORDER),
                children![(
                    Pickable::IGNORE,
                    text_bundle(
                        "Drag art from the left onto the canvas, click an item, or press Arrange",
                        12.5,
                        TEXT_MUTED,
                    ),
                )],
            ));
        });
}

fn spawn_right_inspector(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Pickable::default(),
            Node {
                width: px(SIDEBAR_WIDTH),
                height: percent(100),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12)),
                row_gap: px(8),
                border: UiRect::left(px(1)),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(PANEL_BORDER),
        ))
        .with_children(|sidebar| {
            // Empty state (shown when no sprite is selected).
            sidebar
                .spawn((
                    InspectorEmptyPanel,
                    Node {
                        width: percent(100),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(8),
                        ..default()
                    },
                ))
                .with_children(|empty| {
                    empty.spawn(text_bundle("INSPECTOR", 12.0, TEXT_MUTED));
                    empty.spawn(text_bundle(
                        "Drag any art from the palette onto the canvas, then select a sprite to inspect, tint, scale, rotate, or layer it.",
                        12.0,
                        Color::WHITE,
                    ));
                    empty.spawn(section_heading("CONTROLS"));
                    empty.spawn(shortcut_row("Drag card", "Place on canvas"));
                    empty.spawn(shortcut_row("Click card", "Spawn at center"));
                    empty.spawn(shortcut_row("Left-drag", "Move (Shift snap)"));
                    empty.spawn(shortcut_row("Right-drag", "Pan canvas"));
                    empty.spawn(shortcut_row("Wheel", "Zoom to cursor"));
                    empty.spawn(shortcut_row("Q / E", "Rotate +/-15 deg"));
                    empty.spawn(shortcut_row("[ / ]", "Layer down / up"));
                    empty.spawn(shortcut_row("H / V", "Flip X / Y"));
                    empty.spawn(shortcut_row("+ / -", "Scale up / down"));
                    empty.spawn(shortcut_row("D / Del", "Duplicate / remove"));
                    empty.spawn(shortcut_row("F / 0", "Fit all / reset"));
                    empty.spawn(shortcut_row("G / B", "Grid / background"));
                    empty.spawn(shortcut_row("R", "Rescan assets/"));

                    empty.spawn((
                        Node {
                            margin: UiRect::top(px(10)),
                            padding: UiRect::all(px(10)),
                            border_radius: BorderRadius::all(px(6)),
                            border: px(1).all(),
                            ..default()
                        },
                        BackgroundColor(RELOAD_IDLE_BG),
                        BorderColor::all(RELOAD_IDLE_TEXT.with_alpha(0.35)),
                        children![text_bundle(
                            "Live file watcher is active. Edit any PNG or run tools/make_art.py and every sprite updates automatically.",
                            11.5,
                            RELOAD_IDLE_TEXT,
                        )],
                    ));
                });

            // Selected sprite inspector (hidden until a sprite is selected).
            sidebar
                .spawn((
                    InspectorDetailPanel,
                    Node {
                        display: Display::None,
                        width: percent(100),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(7),
                        ..default()
                    },
                ))
                .with_children(|panel| {
                    panel.spawn(text_bundle("INSPECTOR", 12.0, TEXT_MUTED));
                    panel.spawn((
                        InspectorTitleText,
                        text_bundle("", 14.5, Color::WHITE),
                        TextLayout::no_wrap(),
                    ));
                    panel.spawn((InspectorPathText, text_bundle("", 11.0, TEXT_DIM)));

                    panel
                        .spawn((
                            Node {
                                width: percent(100),
                                flex_direction: FlexDirection::Column,
                                row_gap: px(3),
                                padding: UiRect::all(px(8)),
                                border_radius: BorderRadius::all(px(6)),
                                ..default()
                            },
                            BackgroundColor(CARD_BG),
                        ))
                        .with_children(|meta| {
                            meta.spawn((InspectorSizeText, text_bundle("", 11.5, Color::WHITE)));
                            meta.spawn((InspectorWorldSizeText, text_bundle("", 11.5, TEXT_MUTED)));
                            meta.spawn((InspectorPosText, text_bundle("", 11.5, TEXT_MUTED)));
                        });

                    // Player colour tint swatches (White + 8 Smocka player colours).
                    panel.spawn(section_heading("TINT (WHITE + PLAYER COLOURS)"));
                    panel
                        .spawn(Node {
                            width: percent(100),
                            flex_direction: FlexDirection::Row,
                            flex_wrap: FlexWrap::Wrap,
                            column_gap: px(5),
                            row_gap: px(5),
                            ..default()
                        })
                        .with_children(|swatches| {
                            spawn_tint_swatch(swatches, None, Color::WHITE);
                            for idx in 0..PLAYER_COLORS.len() as u8 {
                                spawn_tint_swatch(swatches, Some(idx), player_color(idx));
                            }
                        });

                    // Scale controls.
                    panel.spawn((
                        InspectorScaleText,
                        text_bundle("SCALE: 1.00x", 11.0, TEXT_MUTED),
                        Node {
                            margin: UiRect::top(px(6)),
                            ..default()
                        },
                    ));
                    panel
                        .spawn(Node {
                            width: percent(100),
                            column_gap: px(4),
                            ..default()
                        })
                        .with_children(|row| {
                            row.spawn(compact_button(StudioButton::SetScale(0.5), "0.5x"));
                            row.spawn(compact_button(StudioButton::SetScale(1.0), "1x"));
                            row.spawn(compact_button(StudioButton::SetScale(2.0), "2x"));
                            row.spawn(compact_button(StudioButton::SetScale(4.0), "4x"));
                        });
                    panel
                        .spawn(Node {
                            width: percent(100),
                            column_gap: px(4),
                            ..default()
                        })
                        .with_children(|row| {
                            row.spawn(compact_button(StudioButton::MultiplyScale(0.8), "-"));
                            row.spawn(compact_button(StudioButton::MultiplyScale(1.25), "+"));
                        });

                    // Rotation controls.
                    panel.spawn((
                        InspectorRotText,
                        text_bundle("ROTATE: 0 deg", 11.0, TEXT_MUTED),
                        Node {
                            margin: UiRect::top(px(6)),
                            ..default()
                        },
                    ));
                    panel
                        .spawn(Node {
                            width: percent(100),
                            column_gap: px(4),
                            ..default()
                        })
                        .with_children(|row| {
                            row.spawn(compact_button(StudioButton::RotateBy(45.0), "+45"));
                            row.spawn(compact_button(StudioButton::RotateBy(15.0), "+15"));
                            row.spawn(compact_button(StudioButton::ResetRotation, "0"));
                            row.spawn(compact_button(StudioButton::RotateBy(-15.0), "-15"));
                            row.spawn(compact_button(StudioButton::RotateBy(-45.0), "-45"));
                        });

                    // Flip toggles.
                    panel.spawn(section_heading("FLIP"));
                    panel
                        .spawn(Node {
                            width: percent(100),
                            column_gap: px(4),
                            ..default()
                        })
                        .with_children(|row| {
                            row.spawn(compact_button(StudioButton::ToggleFlipX, "Flip X"));
                            row.spawn(compact_button(StudioButton::ToggleFlipY, "Flip Y"));
                        });

                    // Layer controls.
                    panel.spawn((
                        InspectorLayerText,
                        text_bundle("LAYER: Z 1", 11.0, TEXT_MUTED),
                        Node {
                            margin: UiRect::top(px(6)),
                            ..default()
                        },
                    ));
                    panel
                        .spawn(Node {
                            width: percent(100),
                            column_gap: px(4),
                            ..default()
                        })
                        .with_children(|row| {
                            row.spawn(compact_button(StudioButton::LayerBack, "Back"));
                            row.spawn(compact_button(StudioButton::LayerStep(-1), "Down"));
                            row.spawn(compact_button(StudioButton::LayerStep(1), "Up"));
                            row.spawn(compact_button(StudioButton::LayerFront, "Front"));
                        });

                    // Actions.
                    panel.spawn(section_heading("ACTIONS"));
                    panel
                        .spawn(Node {
                            width: percent(100),
                            column_gap: px(6),
                            ..default()
                        })
                        .with_children(|row| {
                            row.spawn(compact_button(StudioButton::DuplicateSelected, "Duplicate"));
                            row.spawn((
                                StudioButton::DeleteSelected,
                                DangerButton,
                                Button,
                                Hovered::default(),
                                ToggleHighlight::default(),
                                Node {
                                    flex_grow: 1.0,
                                    padding: UiRect::axes(px(6), px(5)),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border_radius: BorderRadius::all(px(5)),
                                    ..default()
                                },
                                BackgroundColor(BTN_DANGER_BG),
                                children![(
                                    text_bundle("Delete", 12.0, Color::WHITE),
                                    TextLayout::no_wrap()
                                )],
                            ));
                        });
                });
        });
}

fn spawn_tint_swatch(parent: &mut ChildSpawnerCommands, tint: Option<u8>, color: Color) {
    parent.spawn((
        StudioButton::SetTint(tint),
        Button,
        Hovered::default(),
        ToggleHighlight::default(),
        Node {
            width: px(22),
            height: px(22),
            border: px(2).all(),
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(color),
        BorderColor::all(Color::NONE),
    ));
}

/// Feeds edits from the palette search [`TextInput`] into [`ArtCatalog`].
pub fn follow_search_input(
    field: Single<&EditableText, With<SearchField>>,
    mut ui_state: ResMut<PaletteUiState>,
    mut catalog: ResMut<ArtCatalog>,
) {
    let typed = field.value().to_string();
    if typed != ui_state.last_search_text {
        ui_state.last_search_text.clone_from(&typed);
        catalog.set_search(typed);
    }
}

/// Rebuilds the category chips and draggable palette cards when the catalog or filter changes.
pub fn sync_palette_ui(
    catalog: Res<ArtCatalog>,
    mut ui_state: ResMut<PaletteUiState>,
    chips_root: Single<Entity, With<CategoryChipsContainer>>,
    list_root: Single<Entity, With<PaletteListContainer>>,
    mut count_text: Single<&mut Text, With<PaletteCountText>>,
    mut commands: Commands,
) {
    if ui_state.built_structure_version != catalog.structure_version {
        ui_state.built_structure_version = catalog.structure_version;
        let mut container = commands.entity(*chips_root);
        container.despawn_children();
        container.with_children(|chips| {
            chips.spawn(chip_button(StudioButton::SelectCategory(None), "All", 11.0));
            for category in &catalog.categories {
                chips.spawn(chip_button(
                    StudioButton::SelectCategory(Some(category.clone())),
                    category,
                    11.0,
                ));
            }
        });
    }

    if ui_state.built_filter_version != catalog.filter_version {
        ui_state.built_filter_version = catalog.filter_version;
        // Force a metadata pass right after the new cards spawn.
        ui_state.synced_metadata_version = 0;

        let filtered = catalog.filtered_indices();
        let total = catalog.entries.len();
        let summary = if filtered.len() == total {
            format!("{total} assets (drag or click)")
        } else {
            format!("{} of {total} assets", filtered.len())
        };
        if count_text.0 != summary {
            count_text.0 = summary;
        }

        let mut list = commands.entity(*list_root);
        list.despawn_children();
        list.with_children(|cards| {
            if filtered.is_empty() {
                cards.spawn((
                    text_bundle("No matching art files.", 12.0, TEXT_DIM),
                    Node {
                        margin: UiRect::vertical(px(12)),
                        ..default()
                    },
                ));
                return;
            }
            for index in filtered {
                let entry = &catalog.entries[index];
                let thumb_size =
                    entry
                        .pixel_size
                        .map_or(Vec2::new(THUMB_INNER_W, THUMB_INNER_H), |px| {
                            fit_within(
                                Vec2::new(px.x as f32, px.y as f32),
                                Vec2::new(THUMB_INNER_W, THUMB_INNER_H),
                            )
                        });
                let meta = format_palette_meta(entry.category.as_str(), entry.pixel_size);

                cards.spawn((
                    PaletteCard(index),
                    Hovered::default(),
                    Node {
                        width: percent(100),
                        padding: UiRect::all(px(6)),
                        column_gap: px(8),
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(6)),
                        border: px(1).all(),
                        ..default()
                    },
                    BackgroundColor(CARD_BG),
                    BorderColor::all(Color::NONE),
                    children![
                        // Aspect-fitted thumbnail box on a mid-dark backing so white art is visible.
                        (
                            Pickable::IGNORE,
                            Node {
                                width: px(THUMB_BOX_W),
                                height: px(THUMB_BOX_H),
                                flex_shrink: 0.0,
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border_radius: BorderRadius::all(px(4)),
                                overflow: Overflow::clip(),
                                ..default()
                            },
                            BackgroundColor(THUMB_BG),
                            children![(
                                PaletteThumb(index),
                                Pickable::IGNORE,
                                ImageNode::new(entry.handle.clone()),
                                Node {
                                    width: px(thumb_size.x),
                                    height: px(thumb_size.y),
                                    ..default()
                                },
                            )],
                        ),
                        // Name + category/dimension subtitle.
                        (
                            Pickable::IGNORE,
                            Node {
                                flex_grow: 1.0,
                                min_width: px(0),
                                flex_direction: FlexDirection::Column,
                                row_gap: px(2),
                                overflow: Overflow::clip(),
                                ..default()
                            },
                            children![
                                (
                                    Pickable::IGNORE,
                                    text_bundle(entry.file_name.clone(), 12.5, Color::WHITE),
                                    TextLayout::no_wrap(),
                                ),
                                (
                                    PaletteMeta(index),
                                    Pickable::IGNORE,
                                    text_bundle(meta, 10.5, TEXT_MUTED),
                                    TextLayout::no_wrap(),
                                ),
                            ],
                        ),
                    ],
                ));
            }
        });
    }
}

fn format_palette_meta(category: &str, pixel_size: Option<UVec2>) -> String {
    match pixel_size {
        Some(size) => format!("{category} · {}x{}", size.x, size.y),
        None => format!("{category} · loading..."),
    }
}

/// Updates palette card thumbnails and pixel dimensions once images finish loading or hot-reload.
pub fn sync_palette_metadata(
    catalog: Res<ArtCatalog>,
    mut ui_state: ResMut<PaletteUiState>,
    mut thumbs: Query<(&PaletteThumb, &mut Node)>,
    mut metas: Query<(&PaletteMeta, &mut Text)>,
) {
    if ui_state.synced_metadata_version == catalog.metadata_version {
        return;
    }
    ui_state.synced_metadata_version = catalog.metadata_version;

    for (thumb, mut node) in &mut thumbs {
        if let Some(entry) = catalog.entries.get(thumb.0)
            && let Some(size) = entry.pixel_size
        {
            let fitted = fit_within(
                Vec2::new(size.x as f32, size.y as f32),
                Vec2::new(THUMB_INNER_W, THUMB_INNER_H),
            );
            node.width = px(fitted.x);
            node.height = px(fitted.y);
        }
    }
    for (meta, mut text) in &mut metas {
        if let Some(entry) = catalog.entries.get(meta.0) {
            let formatted = format_palette_meta(&entry.category, entry.pixel_size);
            if text.0 != formatted {
                text.0 = formatted;
            }
        }
    }
}

/// Observer: starts dragging an art asset from a palette card straight onto the canvas.
#[allow(clippy::too_many_arguments)]
pub fn on_palette_card_drag_start(
    trigger: On<PointerDragStart>,
    cards: Query<&PaletteCard>,
    catalog: Res<ArtCatalog>,
    camera: Single<(&Camera, &GlobalTransform), With<CanvasCamera>>,
    mut view: ResMut<CanvasView>,
    mut selected: ResMut<SelectedArt>,
    mut drag: ResMut<PaletteDragState>,
    mut commands: Commands,
) {
    if trigger.button != PointerButton::Primary {
        return;
    }
    let Ok(card) = cards.get(trigger.entity) else {
        return;
    };
    let Some(world_pos) = cursor_to_world(trigger.pointer.position, camera.0, camera.1) else {
        return;
    };
    if let Some(spawned) = spawn_placed_art(&mut commands, &catalog, &mut view, card.0, world_pos) {
        drag.entity = Some(spawned);
        selected.entity = Some(spawned);
    }
}

/// Observer: moves the sprite being dragged out of the palette under the cursor.
pub fn on_palette_card_drag(
    trigger: On<PointerDrag>,
    keys: Res<ButtonInput<KeyCode>>,
    drag: Res<PaletteDragState>,
    camera: Single<(&Camera, &GlobalTransform), With<CanvasCamera>>,
    mut transforms: Query<&mut Transform, With<PlacedArt>>,
) {
    if trigger.button != PointerButton::Primary {
        return;
    }
    let Some(entity) = drag.entity else {
        return;
    };
    let Ok(mut transform) = transforms.get_mut(entity) else {
        return;
    };
    let Some(mut world_pos) = cursor_to_world(trigger.pointer.position, camera.0, camera.1) else {
        return;
    };
    if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        world_pos = snap_vec2(world_pos, SNAP_STEP);
    }
    transform.translation.x = world_pos.x;
    transform.translation.y = world_pos.y;
}

/// Observer: finishes a drag from a palette card — drops the sprite if released over the canvas,
/// or cancels and despawns it if released back over the sidebar.
pub fn on_palette_card_drag_end(
    trigger: On<PointerDragEnd>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    mut drag: ResMut<PaletteDragState>,
    mut selected: ResMut<SelectedArt>,
    mut ui_state: ResMut<PaletteUiState>,
    mut commands: Commands,
) {
    let Some(entity) = drag.entity.take() else {
        return;
    };
    if cursor_in_viewport(trigger.pointer.position, &viewport) {
        ui_state.suppress_next_card_click = true;
        selected.entity = Some(entity);
        debug!("Dropped dragged palette art onto canvas");
    } else {
        commands.entity(entity).despawn();
        if selected.entity == Some(entity) {
            selected.entity = None;
        }
        // Only suppress the click if the user genuinely dragged away and back.
        ui_state.suppress_next_card_click = trigger.distance.length() >= 8.0;
    }
}

/// Observer: clicking a palette card spawns that art cleanly at the center of the visible canvas.
#[allow(clippy::too_many_arguments)]
pub fn on_palette_card_click(
    trigger: On<PointerClick>,
    cards: Query<&PaletteCard>,
    catalog: Res<ArtCatalog>,
    window: Single<&Window, With<PrimaryWindow>>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    camera: Single<(&Camera, &GlobalTransform), With<CanvasCamera>>,
    mut view: ResMut<CanvasView>,
    mut selected: ResMut<SelectedArt>,
    mut ui_state: ResMut<PaletteUiState>,
    mut commands: Commands,
) {
    if trigger.button != PointerButton::Primary {
        return;
    }
    let Ok(card) = cards.get(trigger.entity) else {
        return;
    };
    if std::mem::take(&mut ui_state.suppress_next_card_click) {
        return;
    }
    let center_px = viewport_logical_center(&viewport, &window);
    let base_world = cursor_to_world(center_px, camera.0, camera.1).unwrap_or(Vec2::ZERO);
    let step = (view.click_cascade % 6) as f32;
    view.click_cascade = view.click_cascade.wrapping_add(1);
    let offset = Vec2::new(step * 14.0 - 28.0, -step * 14.0 + 28.0) / view.zoom.max(0.5);
    if let Some(spawned) = spawn_placed_art(
        &mut commands,
        &catalog,
        &mut view,
        card.0,
        base_world + offset,
    ) {
        selected.entity = Some(spawned);
        debug!("Placed {} at canvas center", catalog.entries[card.0].path);
    }
}

/// Observer: handles every toolbar, category chip, and inspector button activation.
#[allow(clippy::too_many_arguments)]
pub fn on_studio_button(
    trigger: On<Activate>,
    buttons: Query<&StudioButton>,
    mut background: ResMut<BackgroundKind>,
    mut overlays: ResMut<CanvasOverlays>,
    mut catalog: ResMut<ArtCatalog>,
    asset_server: Res<AssetServer>,
    mut view: ResMut<CanvasView>,
    mut selected: ResMut<SelectedArt>,
    window: Single<&Window, With<PrimaryWindow>>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    mut camera: Single<(&mut Transform, &mut Projection), With<CanvasCamera>>,
    placed_entities: Query<Entity, With<PlacedArt>>,
    mut placed: Query<(&mut PlacedArt, &Sprite, &Transform), Without<CanvasCamera>>,
    mut commands: Commands,
) {
    let Ok(action) = buttons.get(trigger.entity) else {
        return;
    };
    match action {
        StudioButton::SetBackground(kind) => *background = *kind,
        StudioButton::ToggleFrame => overlays.show_frame = !overlays.show_frame,
        StudioButton::ToggleGrid => overlays.show_grid = !overlays.show_grid,
        StudioButton::ArrangeFiltered => {
            let vp_size = viewport_logical_size(&viewport, &window);
            arrange_filtered_art(
                &mut commands,
                &catalog,
                &mut view,
                &mut selected,
                &placed_entities,
                &mut camera,
                vp_size,
            );
        }
        StudioButton::FitAll => {
            let vp_size = viewport_logical_size(&viewport, &window);
            let bounds = placed_art_bounds(placed.iter());
            let (center, zoom) = fit_camera_to_bounds(bounds, vp_size, 0.08);
            let (cam_transform, cam_projection) = &mut *camera;
            set_camera_view(cam_transform, cam_projection, &mut view, center, zoom);
        }
        StudioButton::ResetView => {
            let (cam_transform, cam_projection) = &mut *camera;
            set_camera_view(cam_transform, cam_projection, &mut view, Vec2::ZERO, 1.0);
        }
        StudioButton::ClearCanvas => {
            for entity in &placed_entities {
                commands.entity(entity).despawn();
            }
            selected.entity = None;
            view.next_z_layer = 1;
            view.click_cascade = 0;
            info!("Cleared Art Studio canvas");
        }
        StudioButton::RescanDisk => {
            let diff = catalog.sync_with_disk(&asset_server);
            info!(
                "Rescanned assets/: +{} added, -{} removed ({} total)",
                diff.added,
                diff.removed,
                catalog.entries.len()
            );
        }
        StudioButton::SelectCategory(category) => {
            catalog.set_category(category.clone());
        }
        StudioButton::SetTint(tint) => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.tint = *tint;
            }
        }
        StudioButton::SetScale(scale) => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.scale_factor = scale.clamp(0.1, 16.0);
            }
        }
        StudioButton::MultiplyScale(factor) => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.scale_factor = (art.scale_factor * *factor).clamp(0.1, 16.0);
            }
        }
        StudioButton::RotateBy(deg) => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.rotation_deg = (art.rotation_deg + *deg).rem_euclid(360.0);
            }
        }
        StudioButton::ResetRotation => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.rotation_deg = 0.0;
            }
        }
        StudioButton::ToggleFlipX => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.flip_x = !art.flip_x;
            }
        }
        StudioButton::ToggleFlipY => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.flip_y = !art.flip_y;
            }
        }
        StudioButton::LayerStep(delta) => {
            if let Some(entity) = selected.entity
                && let Ok((mut art, _, _)) = placed.get_mut(entity)
            {
                art.z_layer += *delta;
                view.next_z_layer = view.next_z_layer.max(art.z_layer + 1);
            }
        }
        StudioButton::LayerFront => {
            if let Some(entity) = selected.entity {
                let top = placed
                    .iter()
                    .map(|(art, _, _)| art.z_layer)
                    .max()
                    .unwrap_or(0)
                    + 1;
                if let Ok((mut art, _, _)) = placed.get_mut(entity) {
                    art.z_layer = top;
                    view.next_z_layer = view.next_z_layer.max(top + 1);
                }
            }
        }
        StudioButton::LayerBack => {
            if let Some(entity) = selected.entity {
                let bottom = placed
                    .iter()
                    .map(|(art, _, _)| art.z_layer)
                    .min()
                    .unwrap_or(1)
                    - 1;
                if let Ok((mut art, _, _)) = placed.get_mut(entity) {
                    art.z_layer = bottom;
                }
            }
        }
        StudioButton::DuplicateSelected => {
            if let Some(entity) = selected.entity
                && let Ok((art, sprite, transform)) = placed.get(entity)
            {
                let mut copy = art.clone();
                copy.z_layer = view.allocate_z_layer();
                let pos = transform.translation.truncate() + Vec2::new(16.0, -16.0);
                let z = layer_to_z(copy.z_layer);
                let spawned = commands
                    .spawn((
                        copy,
                        Pickable::default(),
                        sprite.clone(),
                        Transform::from_xyz(pos.x, pos.y, z),
                    ))
                    .id();
                selected.entity = Some(spawned);
            }
        }
        StudioButton::DeleteSelected => {
            if let Some(entity) = selected.entity.take() {
                commands.entity(entity).despawn();
            }
        }
    }
}

/// Synchronizes toolbar readouts, reload pulse badge, active toggle highlights, empty canvas hint,
/// and right-hand inspector values.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn sync_studio_chrome(
    background: Res<BackgroundKind>,
    overlays: Res<CanvasOverlays>,
    catalog: Res<ArtCatalog>,
    view: Res<CanvasView>,
    reload: Res<ReloadStatus>,
    selected: Res<SelectedArt>,
    placed: Query<(&PlacedArt, &Sprite, &Transform)>,
    mut reload_badge: Single<&mut BackgroundColor, With<ReloadBadge>>,
    mut reload_text: Single<(&mut Text, &mut TextColor), With<ReloadBadgeText>>,
    mut zoom_text: Single<&mut Text, (With<ZoomReadoutText>, Without<ReloadBadgeText>)>,
    mut empty_hint: Single<&mut Node, With<EmptyCanvasHint>>,
    mut buttons: Query<(&StudioButton, &mut ToggleHighlight)>,
) {
    // Live reload badge.
    let pulsing = reload.highlight_secs > 0.0;
    reload_badge.set_if_neq(BackgroundColor(if pulsing {
        RELOAD_PULSE_BG
    } else {
        RELOAD_IDLE_BG
    }));
    let label = reload.label();
    if reload_text.0.0 != label {
        reload_text.0.0 = label;
    }
    reload_text.1.set_if_neq(TextColor(if pulsing {
        RELOAD_PULSE_TEXT
    } else {
        RELOAD_IDLE_TEXT
    }));

    // Zoom percentage.
    let zoom_label = format!("{}%", (view.zoom * 100.0).round() as i32);
    if zoom_text.0 != zoom_label {
        zoom_text.0 = zoom_label;
    }

    // Empty-canvas helper pill.
    let hint_display = if placed.is_empty() {
        Display::Flex
    } else {
        Display::None
    };
    if empty_hint.display != hint_display {
        empty_hint.display = hint_display;
    }

    // Active highlight state on toggle / preset buttons.
    let sel_art = selected
        .entity
        .and_then(|entity| placed.get(entity).ok())
        .map(|(art, _, _)| art);

    for (button, mut toggle) in &mut buttons {
        let active = match button {
            StudioButton::SetBackground(kind) => *kind == *background,
            StudioButton::ToggleFrame => overlays.show_frame,
            StudioButton::ToggleGrid => overlays.show_grid,
            StudioButton::SelectCategory(cat) => *cat == catalog.active_category,
            StudioButton::SetTint(tint) => sel_art.is_some_and(|art| art.tint == *tint),
            StudioButton::ToggleFlipX => sel_art.is_some_and(|art| art.flip_x),
            StudioButton::ToggleFlipY => sel_art.is_some_and(|art| art.flip_y),
            StudioButton::SetScale(scale) => {
                sel_art.is_some_and(|art| (art.scale_factor - *scale).abs() < 0.02)
            }
            _ => false,
        };
        if toggle.0 != active {
            toggle.0 = active;
        }
    }
}

/// Updates the right-hand inspector panel visibility and fields for the selected sprite.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn sync_inspector_panel(
    selected: Res<SelectedArt>,
    catalog: Res<ArtCatalog>,
    placed: Query<(&PlacedArt, &Sprite, &Transform)>,
    mut empty_panel: Single<&mut Node, (With<InspectorEmptyPanel>, Without<InspectorDetailPanel>)>,
    mut detail_panel: Single<&mut Node, (With<InspectorDetailPanel>, Without<InspectorEmptyPanel>)>,
    mut title: Single<
        &mut Text,
        (
            With<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorSizeText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorPosText>,
            Without<InspectorScaleText>,
            Without<InspectorRotText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut path_text: Single<
        &mut Text,
        (
            With<InspectorPathText>,
            Without<InspectorTitleText>,
            Without<InspectorSizeText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorPosText>,
            Without<InspectorScaleText>,
            Without<InspectorRotText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut size_text: Single<
        &mut Text,
        (
            With<InspectorSizeText>,
            Without<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorPosText>,
            Without<InspectorScaleText>,
            Without<InspectorRotText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut world_size_text: Single<
        &mut Text,
        (
            With<InspectorWorldSizeText>,
            Without<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorSizeText>,
            Without<InspectorPosText>,
            Without<InspectorScaleText>,
            Without<InspectorRotText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut pos_text: Single<
        &mut Text,
        (
            With<InspectorPosText>,
            Without<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorSizeText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorScaleText>,
            Without<InspectorRotText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut scale_text: Single<
        &mut Text,
        (
            With<InspectorScaleText>,
            Without<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorSizeText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorPosText>,
            Without<InspectorRotText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut rot_text: Single<
        &mut Text,
        (
            With<InspectorRotText>,
            Without<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorSizeText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorPosText>,
            Without<InspectorScaleText>,
            Without<InspectorLayerText>,
        ),
    >,
    mut layer_text: Single<
        &mut Text,
        (
            With<InspectorLayerText>,
            Without<InspectorTitleText>,
            Without<InspectorPathText>,
            Without<InspectorSizeText>,
            Without<InspectorWorldSizeText>,
            Without<InspectorPosText>,
            Without<InspectorScaleText>,
            Without<InspectorRotText>,
        ),
    >,
) {
    let Some(entity) = selected.entity else {
        if empty_panel.display != Display::Flex {
            empty_panel.display = Display::Flex;
        }
        if detail_panel.display != Display::None {
            detail_panel.display = Display::None;
        }
        return;
    };
    let Ok((art, sprite, transform)) = placed.get(entity) else {
        if empty_panel.display != Display::Flex {
            empty_panel.display = Display::Flex;
        }
        if detail_panel.display != Display::None {
            detail_panel.display = Display::None;
        }
        return;
    };

    if empty_panel.display != Display::None {
        empty_panel.display = Display::None;
    }
    if detail_panel.display != Display::Flex {
        detail_panel.display = Display::Flex;
    }

    let entry = catalog
        .index_for_path(&art.path)
        .and_then(|i| catalog.entries.get(i));
    let name = entry.map_or_else(
        || super::catalog::file_name_for_path(&art.path),
        |e| e.file_name.clone(),
    );
    set_text_if_changed(&mut title, name);
    set_text_if_changed(&mut path_text, art.path.clone());

    let px_label = match entry.and_then(|e| e.pixel_size) {
        Some(px) => format!("Pixels: {} x {} px", px.x, px.y),
        None => "Pixels: loading...".into(),
    };
    set_text_if_changed(&mut size_text, px_label);

    let world = sprite
        .custom_size
        .unwrap_or(super::catalog::FALLBACK_WORLD_SIZE);
    set_text_if_changed(
        &mut world_size_text,
        format!(
            "World:  {:.1} x {:.1} u (/{ART_SCALE:.0})",
            world.x * art.scale_factor,
            world.y * art.scale_factor
        ),
    );
    set_text_if_changed(
        &mut pos_text,
        format!(
            "Pos:    {:.0}, {:.0}",
            transform.translation.x, transform.translation.y
        ),
    );
    set_text_if_changed(&mut scale_text, format!("SCALE: {:.2}x", art.scale_factor));
    set_text_if_changed(
        &mut rot_text,
        format!("ROTATE: {:.0} deg", art.rotation_deg),
    );
    set_text_if_changed(&mut layer_text, format!("LAYER: Z {}", art.z_layer));
}

fn set_text_if_changed(text: &mut Text, value: String) {
    if text.0 != value {
        text.0 = value;
    }
}

/// Applies hover, press, active-toggle, and swatch border feedback to studio buttons and palette
/// cards.
#[allow(clippy::type_complexity)]
pub fn style_studio_widgets(
    mut buttons: Query<(
        &StudioButton,
        &Hovered,
        Has<Pressed>,
        &ToggleHighlight,
        Has<DangerButton>,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
    mut cards: Query<
        (&Hovered, &mut BackgroundColor, &mut BorderColor),
        (With<PaletteCard>, Without<StudioButton>),
    >,
    mut scrollbars: Query<(&Scrollbar, &mut Visibility), With<PaletteScrollbar>>,
    areas: Query<&ComputedNode>,
    mut thumbs: Query<
        (&Hovered, &ScrollbarDragState, &mut BackgroundColor),
        (
            With<ScrollbarThumb>,
            Without<StudioButton>,
            Without<PaletteCard>,
        ),
    >,
) {
    for (button, hovered, pressed, toggle, danger, mut bg, mut border) in &mut buttons {
        if matches!(button, StudioButton::SetTint(_)) {
            let border_color = if toggle.0 {
                Color::WHITE
            } else if hovered.get() {
                TEXT_MUTED
            } else {
                Color::srgba(1.0, 1.0, 1.0, 0.15)
            };
            border.set_if_neq(BorderColor::all(border_color));
            continue;
        }
        let color = if pressed {
            BTN_PRESSED_BG
        } else if danger {
            if hovered.get() {
                BTN_DANGER_HOVER_BG
            } else {
                BTN_DANGER_BG
            }
        } else if toggle.0 {
            if hovered.get() {
                BTN_ACTIVE_HOVER_BG
            } else {
                BTN_ACTIVE_BG
            }
        } else if hovered.get() {
            BTN_HOVER_BG
        } else {
            BTN_BG
        };
        bg.set_if_neq(BackgroundColor(color));
    }

    for (hovered, mut bg, mut border) in &mut cards {
        bg.set_if_neq(BackgroundColor(if hovered.get() {
            CARD_HOVER_BG
        } else {
            CARD_BG
        }));
        border.set_if_neq(BorderColor::all(if hovered.get() {
            BTN_ACTIVE_BG
        } else {
            Color::NONE
        }));
    }

    for (scrollbar, mut visibility) in &mut scrollbars {
        let needed = areas.get(scrollbar.target).is_ok_and(can_scroll);
        visibility.set_if_neq(if needed {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }

    for (hovered, drag, mut bg) in &mut thumbs {
        bg.set_if_neq(BackgroundColor(if hovered.get() || drag.dragging {
            SCROLLBAR_ACTIVE_COLOR
        } else {
            SCROLLBAR_COLOR
        }));
    }
}

fn can_scroll(area: &ComputedNode) -> bool {
    area.content_size().y - area.size().y > 0.5
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{fit_within, format_palette_meta};

    #[test]
    fn fits_wide_tall_and_small_images_preserving_aspect_ratio() {
        let wide = fit_within(Vec2::new(1920.0, 1080.0), Vec2::new(52.0, 38.0));
        assert!((wide.x - 52.0).abs() < 1e-3);
        assert!((wide.y - 29.25).abs() < 1e-2);

        let tall = fit_within(Vec2::new(56.0, 72.0), Vec2::new(52.0, 38.0));
        assert!((tall.y - 38.0).abs() < 1e-3);
        assert!((tall.x - 29.555).abs() < 1e-2);

        let tiny = fit_within(Vec2::new(24.0, 24.0), Vec2::new(52.0, 38.0));
        assert!((tiny.x - 38.0).abs() < 1e-3);
        assert!((tiny.y - 38.0).abs() < 1e-3);
    }

    #[test]
    fn formats_palette_card_metadata() {
        assert_eq!(
            format_palette_meta("racing", Some(UVec2::new(48, 30))),
            "racing · 48x30"
        );
        assert_eq!(format_palette_meta("avatars", None), "avatars · loading...");
    }
}
