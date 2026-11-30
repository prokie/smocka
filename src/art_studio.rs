//! Live-reloading Art Studio development window (`cargo run -- art`).
//!
//! Discovers every image asset under `assets/`, groups them by folder, and lets you drag them
//! directly onto a pan/zoom 2D canvas calibrated to Smocka's `640×360` virtual screen
//! ([`ART_SCALE`](crate::config::display::ART_SCALE) = 3). With Bevy's `file_watcher` enabled,
//! overwriting any PNG or re-running `python3 tools/make_art.py` updates every placed sprite and
//! palette preview live without restarting.

mod canvas;
mod catalog;
mod ui;

use bevy::input_focus::tab_navigation::TabNavigationPlugin;
use bevy::prelude::*;

use crate::menu::use_ui_font;

/// Standalone development plugin for previewing, arranging, tinting, and hot-reloading all art
/// assets under `assets/`.
pub struct ArtStudioPlugin;

impl Plugin for ArtStudioPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TabNavigationPlugin>() {
            app.add_plugins(TabNavigationPlugin);
        }

        app.init_resource::<catalog::ReloadStatus>()
            .init_resource::<catalog::RescanTimer>()
            .init_resource::<canvas::BackgroundKind>()
            .init_resource::<canvas::CanvasOverlays>()
            .init_resource::<canvas::CanvasView>()
            .init_resource::<canvas::SelectedArt>()
            .init_resource::<canvas::SpriteDragState>()
            .init_resource::<canvas::PaletteDragState>()
            .init_resource::<canvas::PanState>()
            .init_resource::<canvas::CanvasClickConsumed>()
            .init_resource::<ui::PaletteUiState>();

        app.add_systems(PreStartup, use_ui_font);
        app.add_systems(
            Startup,
            (
                catalog::init_catalog,
                canvas::setup_canvas,
                ui::spawn_studio_ui,
            ),
        );

        app.add_observer(canvas::on_placed_art_press)
            .add_observer(canvas::on_placed_art_drag_start)
            .add_observer(canvas::on_placed_art_drag)
            .add_observer(canvas::on_placed_art_drag_end)
            .add_observer(ui::on_palette_card_drag_start)
            .add_observer(ui::on_palette_card_drag)
            .add_observer(ui::on_palette_card_drag_end)
            .add_observer(ui::on_palette_card_click)
            .add_observer(ui::on_studio_button);

        app.add_systems(
            Update,
            (
                (
                    catalog::poll_disk_for_new_art,
                    catalog::track_image_asset_events,
                    catalog::backfill_loaded_sizes,
                    catalog::tick_reload_status,
                ),
                (
                    ui::follow_search_input,
                    ui::sync_palette_ui,
                    ui::sync_palette_metadata,
                )
                    .chain(),
                (
                    canvas::deselect_on_empty_canvas_click,
                    canvas::handle_canvas_pan_and_zoom,
                    canvas::handle_canvas_shortcuts,
                    canvas::sync_placed_art_sprites,
                    canvas::sync_backdrop,
                    canvas::draw_canvas_gizmos,
                ),
                (
                    ui::sync_studio_chrome,
                    ui::sync_inspector_panel,
                    ui::style_studio_widgets,
                ),
            ),
        );
    }
}
