//! Studio UI chrome: shared theme constants, widget builders, layout shell, button action dispatch,
//! and hover/toggle styling. The three panes live in focused submodules:
//! - [`toolbar`]: top bar and live file-watcher status chrome.
//! - [`palette`]: searchable, category-filtered, draggable left art palette.
//! - [`inspector`]: right-hand selection metadata, tint swatches, transform, and layer controls.

mod inspector;
mod palette;
mod toolbar;

use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Pressed, UiGlobalTransform};
use bevy::ui_widgets::{Activate, Button, Scrollbar, ScrollbarDragState, ScrollbarThumb};
use bevy::window::PrimaryWindow;

pub use inspector::sync_inspector_panel;
pub use palette::{
    PaletteCard, PaletteScrollbar, PaletteUiState, follow_search_input, on_palette_card_click,
    on_palette_card_drag, on_palette_card_drag_end, on_palette_card_drag_start,
    sync_palette_metadata, sync_palette_ui,
};
pub use toolbar::sync_studio_chrome;

use super::canvas::{
    BackgroundKind, CanvasCamera, CanvasOverlays, CanvasView, CanvasViewport, PlacedArt,
    SelectedArt, arrange_filtered_art, fit_camera_to_bounds, layer_to_z, placed_art_bounds,
    set_camera_view, viewport_logical_size,
};
use super::catalog::ArtCatalog;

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

/// Floating empty-canvas hint, hidden once any sprite is placed.
#[derive(Component)]
pub struct EmptyCanvasHint;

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
            toolbar::spawn_top_bar(root);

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
                palette::spawn_left_palette(main_row);
                spawn_canvas_viewport(main_row);
                inspector::spawn_right_inspector(main_row);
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

/// Bundled state mutated by [`on_studio_button`].
#[derive(SystemParam)]
pub struct StudioActionParams<'w, 's> {
    background: ResMut<'w, BackgroundKind>,
    overlays: ResMut<'w, CanvasOverlays>,
    catalog: ResMut<'w, ArtCatalog>,
    asset_server: Res<'w, AssetServer>,
    view: ResMut<'w, CanvasView>,
    selected: ResMut<'w, SelectedArt>,
    window: Single<'w, 's, &'static Window, With<PrimaryWindow>>,
    viewport:
        Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<CanvasViewport>>,
    camera: Single<'w, 's, (&'static mut Transform, &'static mut Projection), With<CanvasCamera>>,
    placed_entities: Query<'w, 's, Entity, With<PlacedArt>>,
    placed: Query<
        'w,
        's,
        (&'static mut PlacedArt, &'static Sprite, &'static Transform),
        Without<CanvasCamera>,
    >,
}

/// Observer: handles every toolbar, category chip, and inspector button activation.
pub fn on_studio_button(
    trigger: On<Activate>,
    buttons: Query<&StudioButton>,
    mut ctx: StudioActionParams,
    mut commands: Commands,
) {
    let Ok(action) = buttons.get(trigger.entity) else {
        return;
    };
    match action {
        StudioButton::SetBackground(kind) => *ctx.background = *kind,
        StudioButton::ToggleFrame => ctx.overlays.show_frame = !ctx.overlays.show_frame,
        StudioButton::ToggleGrid => ctx.overlays.show_grid = !ctx.overlays.show_grid,
        StudioButton::ArrangeFiltered => {
            let vp_size = viewport_logical_size(&ctx.viewport, &ctx.window);
            arrange_filtered_art(
                &mut commands,
                &ctx.catalog,
                &mut ctx.view,
                &mut ctx.selected,
                &ctx.placed_entities,
                &mut ctx.camera,
                vp_size,
            );
        }
        StudioButton::FitAll => {
            let vp_size = viewport_logical_size(&ctx.viewport, &ctx.window);
            let bounds = placed_art_bounds(ctx.placed.iter());
            let (center, zoom) = fit_camera_to_bounds(bounds, vp_size, 0.08);
            let (cam_transform, cam_projection) = &mut *ctx.camera;
            set_camera_view(cam_transform, cam_projection, &mut ctx.view, center, zoom);
        }
        StudioButton::ResetView => {
            let (cam_transform, cam_projection) = &mut *ctx.camera;
            set_camera_view(
                cam_transform,
                cam_projection,
                &mut ctx.view,
                Vec2::ZERO,
                1.0,
            );
        }
        StudioButton::ClearCanvas => {
            for entity in &ctx.placed_entities {
                commands.entity(entity).despawn();
            }
            ctx.selected.entity = None;
            ctx.view.next_z_layer = 1;
            ctx.view.click_cascade = 0;
            info!("Cleared Art Studio canvas");
        }
        StudioButton::RescanDisk => {
            let diff = ctx.catalog.sync_with_disk(&ctx.asset_server);
            info!(
                "Rescanned assets/: +{} added, -{} removed ({} total)",
                diff.added,
                diff.removed,
                ctx.catalog.entries.len()
            );
        }
        StudioButton::SelectCategory(category) => {
            ctx.catalog.set_category(category.clone());
        }
        StudioButton::SetTint(tint) => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.tint = *tint;
            }
        }
        StudioButton::SetScale(scale) => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.scale_factor = scale.clamp(0.1, 16.0);
            }
        }
        StudioButton::MultiplyScale(factor) => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.scale_factor = (art.scale_factor * *factor).clamp(0.1, 16.0);
            }
        }
        StudioButton::RotateBy(deg) => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.rotation_deg = (art.rotation_deg + *deg).rem_euclid(360.0);
            }
        }
        StudioButton::ResetRotation => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.rotation_deg = 0.0;
            }
        }
        StudioButton::ToggleFlipX => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.flip_x = !art.flip_x;
            }
        }
        StudioButton::ToggleFlipY => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.flip_y = !art.flip_y;
            }
        }
        StudioButton::LayerStep(delta) => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((mut art, _, _)) = ctx.placed.get_mut(entity)
            {
                art.z_layer += *delta;
                ctx.view.next_z_layer = ctx.view.next_z_layer.max(art.z_layer + 1);
            }
        }
        StudioButton::LayerFront => {
            if let Some(entity) = ctx.selected.entity {
                let top = ctx
                    .placed
                    .iter()
                    .map(|(art, _, _)| art.z_layer)
                    .max()
                    .unwrap_or(0)
                    + 1;
                if let Ok((mut art, _, _)) = ctx.placed.get_mut(entity) {
                    art.z_layer = top;
                    ctx.view.next_z_layer = ctx.view.next_z_layer.max(top + 1);
                }
            }
        }
        StudioButton::LayerBack => {
            if let Some(entity) = ctx.selected.entity {
                let bottom = ctx
                    .placed
                    .iter()
                    .map(|(art, _, _)| art.z_layer)
                    .min()
                    .unwrap_or(1)
                    - 1;
                if let Ok((mut art, _, _)) = ctx.placed.get_mut(entity) {
                    art.z_layer = bottom;
                }
            }
        }
        StudioButton::DuplicateSelected => {
            if let Some(entity) = ctx.selected.entity
                && let Ok((art, sprite, transform)) = ctx.placed.get(entity)
            {
                let mut copy = art.clone();
                copy.z_layer = ctx.view.allocate_z_layer();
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
                ctx.selected.entity = Some(spawned);
            }
        }
        StudioButton::DeleteSelected => {
            if let Some(entity) = ctx.selected.entity.take() {
                commands.entity(entity).despawn();
            }
        }
    }
}

type StudioButtonStyleQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static StudioButton,
        &'static Hovered,
        Has<Pressed>,
        &'static ToggleHighlight,
        Has<DangerButton>,
        &'static mut BackgroundColor,
        &'static mut BorderColor,
    ),
>;

type PaletteCardStyleQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static Hovered,
        &'static mut BackgroundColor,
        &'static mut BorderColor,
    ),
    (With<PaletteCard>, Without<StudioButton>),
>;

type ScrollbarThumbStyleQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static Hovered,
        &'static ScrollbarDragState,
        &'static mut BackgroundColor,
    ),
    (
        With<ScrollbarThumb>,
        Without<StudioButton>,
        Without<PaletteCard>,
    ),
>;

/// Applies hover, press, active-toggle, and swatch border feedback to studio buttons and palette
/// cards.
pub fn style_studio_widgets(
    mut buttons: StudioButtonStyleQuery,
    mut cards: PaletteCardStyleQuery,
    mut scrollbars: Query<(&Scrollbar, &mut Visibility), With<PaletteScrollbar>>,
    areas: Query<&ComputedNode>,
    mut thumbs: ScrollbarThumbStyleQuery,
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
