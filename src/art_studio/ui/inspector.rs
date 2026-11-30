//! Right inspector sidebar of the Art Studio: shortcut guide when idle, or live metadata, player
//! colour tint swatches, scale, rotation, flip, layer, and duplicate/delete controls when a sprite
//! is selected.

use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use super::{
    BTN_DANGER_BG, CARD_BG, DangerButton, PANEL_BG, PANEL_BORDER, RELOAD_IDLE_BG, RELOAD_IDLE_TEXT,
    SIDEBAR_WIDTH, StudioButton, TEXT_DIM, TEXT_MUTED, ToggleHighlight, compact_button,
    section_heading, shortcut_row, text_bundle,
};
use crate::art_studio::canvas::{PlacedArt, SelectedArt};
use crate::art_studio::catalog::{ArtCatalog, FALLBACK_WORLD_SIZE, file_name_for_path};
use crate::config::display::ART_SCALE;
use crate::players::{PLAYER_COLORS, player_color};

/// Empty-state vs detail panel containers in the right inspector.
#[derive(Component)]
pub struct InspectorEmptyPanel;

#[derive(Component)]
pub struct InspectorDetailPanel;

/// Identifies one live-updated text field inside [`InspectorDetailPanel`], allowing a single query
/// instead of eight disjoint `Single` parameters.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorField {
    Title,
    Path,
    PixelSize,
    WorldSize,
    Position,
    Scale,
    Rotation,
    Layer,
}

pub(super) fn spawn_right_inspector(parent: &mut ChildSpawnerCommands) {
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
                        InspectorField::Title,
                        text_bundle("", 14.5, Color::WHITE),
                        TextLayout::no_wrap(),
                    ));
                    panel.spawn((InspectorField::Path, text_bundle("", 11.0, TEXT_DIM)));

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
                            meta.spawn((
                                InspectorField::PixelSize,
                                text_bundle("", 11.5, Color::WHITE),
                            ));
                            meta.spawn((
                                InspectorField::WorldSize,
                                text_bundle("", 11.5, TEXT_MUTED),
                            ));
                            meta.spawn((
                                InspectorField::Position,
                                text_bundle("", 11.5, TEXT_MUTED),
                            ));
                        });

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

                    panel.spawn((
                        InspectorField::Scale,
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

                    panel.spawn((
                        InspectorField::Rotation,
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

                    panel.spawn((
                        InspectorField::Layer,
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

type EmptyPanel<'w, 's> =
    Single<'w, 's, &'static mut Node, (With<InspectorEmptyPanel>, Without<InspectorDetailPanel>)>;
type DetailPanel<'w, 's> =
    Single<'w, 's, &'static mut Node, (With<InspectorDetailPanel>, Without<InspectorEmptyPanel>)>;

/// Updates the right-hand inspector panel visibility and fields for the selected sprite.
pub fn sync_inspector_panel(
    selected: Res<SelectedArt>,
    catalog: Res<ArtCatalog>,
    placed: Query<(&PlacedArt, &Sprite, &Transform)>,
    mut empty_panel: EmptyPanel,
    mut detail_panel: DetailPanel,
    mut fields: Query<(&InspectorField, &mut Text)>,
) {
    let Some((art, sprite, transform)) = selected.entity.and_then(|entity| placed.get(entity).ok())
    else {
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
    let world = sprite.custom_size.unwrap_or(FALLBACK_WORLD_SIZE);

    for (field, mut text) in &mut fields {
        let value = match field {
            InspectorField::Title => {
                entry.map_or_else(|| file_name_for_path(&art.path), |e| e.file_name.clone())
            }
            InspectorField::Path => art.path.clone(),
            InspectorField::PixelSize => match entry.and_then(|e| e.pixel_size) {
                Some(px) => format!("Pixels: {} x {} px", px.x, px.y),
                None => "Pixels: loading...".into(),
            },
            InspectorField::WorldSize => format!(
                "World:  {:.1} x {:.1} u (/{ART_SCALE:.0})",
                world.x * art.scale_factor,
                world.y * art.scale_factor
            ),
            InspectorField::Position => format!(
                "Pos:    {:.0}, {:.0}",
                transform.translation.x, transform.translation.y
            ),
            InspectorField::Scale => format!("SCALE: {:.2}x", art.scale_factor),
            InspectorField::Rotation => format!("ROTATE: {:.0} deg", art.rotation_deg),
            InspectorField::Layer => format!("LAYER: Z {}", art.z_layer),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}
