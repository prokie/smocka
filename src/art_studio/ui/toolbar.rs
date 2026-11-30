//! Top toolbar of the Art Studio: title, live file-watcher status badge, background presets,
//! overlay toggles, canvas actions, and zoom percentage readout.

use bevy::picking::Pickable;
use bevy::prelude::*;

use super::{
    EmptyCanvasHint, PANEL_BORDER, RELOAD_IDLE_BG, RELOAD_IDLE_TEXT, RELOAD_PULSE_BG,
    RELOAD_PULSE_TEXT, StudioButton, TEXT_MUTED, TOP_BAR_BG, TOP_BAR_HEIGHT, ToggleHighlight,
    chip_button, divider, text_bundle,
};
use crate::art_studio::canvas::{
    BackgroundKind, CanvasOverlays, CanvasView, PlacedArt, SelectedArt,
};
use crate::art_studio::catalog::{ArtCatalog, ReloadStatus};

/// Top-bar live reload pill container and label.
#[derive(Component)]
pub struct ReloadBadge;

#[derive(Component)]
pub struct ReloadBadgeText;

/// Top-bar zoom percentage label.
#[derive(Component)]
pub struct ZoomReadoutText;

pub(super) fn spawn_top_bar(parent: &mut ChildSpawnerCommands) {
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

/// Shared studio state read when updating toolbar readouts and toggle highlights.
#[derive(bevy::ecs::system::SystemParam)]
pub struct ChromeState<'w> {
    background: Res<'w, BackgroundKind>,
    overlays: Res<'w, CanvasOverlays>,
    catalog: Res<'w, ArtCatalog>,
    view: Res<'w, CanvasView>,
    reload: Res<'w, ReloadStatus>,
    selected: Res<'w, SelectedArt>,
}

type ReloadText<'w, 's> =
    Single<'w, 's, (&'static mut Text, &'static mut TextColor), With<ReloadBadgeText>>;
type ZoomText<'w, 's> =
    Single<'w, 's, &'static mut Text, (With<ZoomReadoutText>, Without<ReloadBadgeText>)>;

/// Synchronizes toolbar readouts, reload pulse badge, active toggle highlights, and empty-canvas
/// helper pill.
pub fn sync_studio_chrome(
    state: ChromeState,
    placed: Query<&PlacedArt>,
    mut reload_badge: Single<&mut BackgroundColor, With<ReloadBadge>>,
    mut reload_text: ReloadText,
    mut zoom_text: ZoomText,
    mut empty_hint: Single<&mut Node, With<EmptyCanvasHint>>,
    mut buttons: Query<(&StudioButton, &mut ToggleHighlight)>,
) {
    let pulsing = state.reload.highlight_secs > 0.0;
    reload_badge.set_if_neq(BackgroundColor(if pulsing {
        RELOAD_PULSE_BG
    } else {
        RELOAD_IDLE_BG
    }));
    let label = state.reload.label();
    if reload_text.0.0 != label {
        reload_text.0.0 = label;
    }
    reload_text.1.set_if_neq(TextColor(if pulsing {
        RELOAD_PULSE_TEXT
    } else {
        RELOAD_IDLE_TEXT
    }));

    let zoom_label = format!("{}%", (state.view.zoom * 100.0).round() as i32);
    if zoom_text.0 != zoom_label {
        zoom_text.0 = zoom_label;
    }

    let hint_display = if placed.is_empty() {
        Display::Flex
    } else {
        Display::None
    };
    if empty_hint.display != hint_display {
        empty_hint.display = hint_display;
    }

    let sel_art = state
        .selected
        .entity
        .and_then(|entity| placed.get(entity).ok());

    for (button, mut toggle) in &mut buttons {
        let active = match button {
            StudioButton::SetBackground(kind) => *kind == *state.background,
            StudioButton::ToggleFrame => state.overlays.show_frame,
            StudioButton::ToggleGrid => state.overlays.show_grid,
            StudioButton::SelectCategory(cat) => *cat == state.catalog.active_category,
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
