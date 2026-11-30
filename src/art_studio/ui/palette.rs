//! Left sidebar of the Art Studio: searchable, category-filtered, scrollable list of draggable art
//! cards and their drag/click placement observers.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::picking::prelude::*;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::UiGlobalTransform;
use bevy::ui_widgets::{ControlOrientation, ScrollArea, Scrollbar, ScrollbarThumb, TextInput};
use bevy::window::PrimaryWindow;

use super::{
    CARD_BG, PANEL_BG, PANEL_BORDER, SCROLLBAR_COLOR, SCROLLBAR_MIN_THUMB, SCROLLBAR_WIDTH,
    SIDEBAR_WIDTH, StudioButton, TEXT_DIM, TEXT_MUTED, THUMB_BG, THUMB_BOX_H, THUMB_BOX_W,
    THUMB_INNER_H, THUMB_INNER_W, TOP_BAR_BG, chip_button, text_bundle,
};
use crate::art_studio::canvas::{
    CanvasCamera, CanvasView, CanvasViewport, PaletteDragState, PlacedArt, SNAP_STEP, SearchField,
    SelectedArt, cursor_in_viewport, cursor_to_world, snap_vec2, spawn_placed_art,
    viewport_logical_center,
};
use crate::art_studio::catalog::ArtCatalog;

/// A draggable card in the left palette referencing `ArtCatalog::entries[self.0]`.
#[derive(Component, Debug, Clone, Copy)]
pub struct PaletteCard(pub usize);

/// Thumbnail `ImageNode` inside a palette card; resized to preserve aspect ratio once loaded.
#[derive(Component, Debug, Clone, Copy)]
pub struct PaletteThumb(pub usize);

/// Subtitle text (`"racing · 48x30"`) inside a palette card.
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

pub fn format_palette_meta(category: &str, pixel_size: Option<UVec2>) -> String {
    match pixel_size {
        Some(size) => format!("{category} · {}x{}", size.x, size.y),
        None => format!("{category} · loading..."),
    }
}

pub(super) fn spawn_left_palette(parent: &mut ChildSpawnerCommands) {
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

            sidebar.spawn((
                PaletteCountText,
                text_bundle("Loading assets...", 11.0, TEXT_DIM),
                Node {
                    flex_shrink: 0.0,
                    ..default()
                },
            ));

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

/// Shared canvas/selection resources used when spawning art from a palette card.
#[derive(SystemParam)]
pub struct PaletteSpawnParams<'w, 's> {
    catalog: Res<'w, ArtCatalog>,
    camera: Single<'w, 's, (&'static Camera, &'static GlobalTransform), With<CanvasCamera>>,
    view: ResMut<'w, CanvasView>,
    selected: ResMut<'w, SelectedArt>,
    commands: Commands<'w, 's>,
}

/// Observer: starts dragging an art asset from a palette card straight onto the canvas.
pub fn on_palette_card_drag_start(
    trigger: On<PointerDragStart>,
    cards: Query<&PaletteCard>,
    mut drag: ResMut<PaletteDragState>,
    mut spawn: PaletteSpawnParams,
) {
    if trigger.button != PointerButton::Primary {
        return;
    }
    let Ok(card) = cards.get(trigger.entity) else {
        return;
    };
    let Some(world_pos) = cursor_to_world(trigger.pointer.position, spawn.camera.0, spawn.camera.1)
    else {
        return;
    };
    if let Some(spawned) = spawn_placed_art(
        &mut spawn.commands,
        &spawn.catalog,
        &mut spawn.view,
        card.0,
        world_pos,
    ) {
        drag.entity = Some(spawned);
        spawn.selected.entity = Some(spawned);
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
        ui_state.suppress_next_card_click = trigger.distance.length() >= 8.0;
    }
}

/// Observer: clicking a palette card spawns that art cleanly at the center of the visible canvas.
pub fn on_palette_card_click(
    trigger: On<PointerClick>,
    cards: Query<&PaletteCard>,
    window: Single<&Window, With<PrimaryWindow>>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    mut ui_state: ResMut<PaletteUiState>,
    mut spawn: PaletteSpawnParams,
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
    let base_world =
        cursor_to_world(center_px, spawn.camera.0, spawn.camera.1).unwrap_or(Vec2::ZERO);
    let step = (spawn.view.click_cascade % 6) as f32;
    spawn.view.click_cascade = spawn.view.click_cascade.wrapping_add(1);
    let offset = Vec2::new(step * 14.0 - 28.0, -step * 14.0 + 28.0) / spawn.view.zoom.max(0.5);
    if let Some(spawned) = spawn_placed_art(
        &mut spawn.commands,
        &spawn.catalog,
        &mut spawn.view,
        card.0,
        base_world + offset,
    ) {
        spawn.selected.entity = Some(spawned);
        debug!(
            "Placed {} at canvas center",
            spawn.catalog.entries[card.0].path
        );
    }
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
