//! Interactive 2D world canvas for the Art Studio: pan/zoom camera, procedural checkerboard
//! backdrop, placed art sprites, drag-and-drop manipulation, shelf auto-arrangement, and gizmo
//! overlays.

use bevy::asset::RenderAssetUsages;
use bevy::camera::ScalingMode;
use bevy::ecs::system::SystemParam;
use bevy::image::ImageSampler;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::input_focus::InputFocus;
use bevy::picking::Pickable;
use bevy::picking::prelude::*;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::{SpritePickingMode, SpritePickingSettings};
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;

use crate::camera::GameplayCamera;
use crate::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use crate::players::player_color;

use super::catalog::{ArtCatalog, FALLBACK_WORLD_SIZE};

/// Minimum and maximum canvas zoom multipliers (`1.0` = 1 world unit per logical pixel).
pub const MIN_ZOOM: f32 = 0.12;
pub const MAX_ZOOM: f32 = 12.0;

/// Grid spacing in world units when the grid overlay is visible or Shift-snapping is held.
pub const GRID_STEP: f32 = 32.0;
pub const SNAP_STEP: f32 = 8.0;

/// Size of one checkerboard cell in world units.
const CHECKER_CELL_WORLD: f32 = 16.0;
/// Pixels per side of the procedural checkerboard image (each pixel is one cell with nearest filtering).
const CHECKER_TEXTURE_CELLS: u32 = 256;
/// Z-depth of the canvas backdrop, well behind all placed art.
const BACKDROP_Z: f32 = -500.0;
/// Spacing between Z layers in world units.
const LAYER_Z_STEP: f32 = 0.5;
/// Alpha used while dragging an asset from the palette before it enters the open canvas.
const OFF_CANVAS_DRAG_ALPHA: f32 = 0.55;

/// Marker for the Art Studio's 2D world camera.
#[derive(Component)]
pub struct CanvasCamera;

/// Marker for the transparent center UI node defining the interactive canvas viewport rect.
#[derive(Component)]
pub struct CanvasViewport;

/// Marker for the procedural checkerboard backdrop sprite.
#[derive(Component)]
pub struct CanvasBackdrop;

/// Marker for the palette search input, used to suppress single-key shortcuts while typing.
#[derive(Component)]
pub struct SearchField;

/// A piece of art placed on the studio canvas.
#[derive(Component, Debug, Clone)]
pub struct PlacedArt {
    /// Asset-relative path, e.g. `"minigames/racing/car.png"`.
    pub path: String,
    /// Optional player colour tint (`None` = untinted white, `Some(index)` = `PLAYER_COLORS[index]`).
    pub tint: Option<u8>,
    /// User scale multiplier applied on top of the native world size (`pixel_size / ART_SCALE`).
    pub scale_factor: f32,
    /// Counter-clockwise rotation in degrees.
    pub rotation_deg: f32,
    /// Layer ordering index; higher renders on top.
    pub z_layer: i32,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl PlacedArt {
    /// Creates a new placed sprite with default untinted, unrotated, 1× settings.
    pub fn new(path: String, z_layer: i32) -> Self {
        Self {
            path,
            tint: None,
            scale_factor: 1.0,
            rotation_deg: 0.0,
            z_layer,
            flip_x: false,
            flip_y: false,
        }
    }

    /// Tint colour applied to the sprite.
    pub fn color(&self) -> Color {
        self.tint.map_or(Color::WHITE, player_color)
    }
}

/// Canvas background presets for checking transparency, white art, and dark outlines.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundKind {
    #[default]
    Checker,
    Dark,
    Grey,
    Light,
}

impl BackgroundKind {
    pub const ALL: [Self; 4] = [Self::Checker, Self::Dark, Self::Grey, Self::Light];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Checker => "Checker",
            Self::Dark => "Dark",
            Self::Grey => "Grey",
            Self::Light => "Light",
        }
    }

    pub const fn clear_color(self) -> Color {
        match self {
            Self::Checker => Color::srgb(0.16, 0.18, 0.22),
            Self::Dark => Color::srgb(0.08, 0.09, 0.12),
            Self::Grey => Color::srgb(0.45, 0.45, 0.47),
            Self::Light => Color::srgb(0.88, 0.89, 0.91),
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Checker => Self::Dark,
            Self::Dark => Self::Grey,
            Self::Grey => Self::Light,
            Self::Light => Self::Checker,
        }
    }
}

/// Toggles for world-space helper gizmos drawn over the canvas.
#[derive(Resource, Debug, Clone, Copy)]
pub struct CanvasOverlays {
    /// Show the `640×360` Smocka virtual viewport outline centered at `(0, 0)`.
    pub show_frame: bool,
    /// Show a world-space grid aligned to [`GRID_STEP`].
    pub show_grid: bool,
}

impl Default for CanvasOverlays {
    fn default() -> Self {
        Self {
            show_frame: true,
            show_grid: false,
        }
    }
}

/// Current zoom level and placement cascade counter for the canvas.
#[derive(Resource, Debug)]
pub struct CanvasView {
    /// Current zoom multiplier (`1.0` = 1 world unit per logical pixel).
    pub zoom: f32,
    /// Next Z layer assigned to newly placed sprites.
    pub next_z_layer: i32,
    /// Small offset counter so consecutive click-to-place spawns don't stack invisibly.
    pub click_cascade: u32,
}

impl Default for CanvasView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            next_z_layer: 1,
            click_cascade: 0,
        }
    }
}

impl CanvasView {
    pub fn allocate_z_layer(&mut self) -> i32 {
        let layer = self.next_z_layer;
        self.next_z_layer += 1;
        layer
    }
}

/// Currently selected placed art entity on the canvas.
#[derive(Resource, Default, Debug)]
pub struct SelectedArt {
    pub entity: Option<Entity>,
}

/// Tracks an active drag of a placed sprite on the canvas.
#[derive(Resource, Default, Debug)]
pub struct SpriteDragState {
    pub entity: Option<Entity>,
    pub grab_offset: Vec2,
}

/// Tracks an active drag starting from a left-sidebar palette card onto the canvas.
#[derive(Resource, Default, Debug)]
pub struct PaletteDragState {
    pub entity: Option<Entity>,
}

/// Tracks middle-mouse / right-mouse / `Space+Left` camera panning.
#[derive(Resource, Default, Debug)]
pub struct PanState {
    pub active: bool,
    pub last_cursor: Vec2,
}

/// Set when a sprite press occurred this frame so empty-canvas click detection doesn't immediately
/// clear selection.
#[derive(Resource, Default, Debug)]
pub struct CanvasClickConsumed(pub bool);

/// Spawns the 2D canvas camera and procedural checkerboard backdrop.
pub fn setup_canvas(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut picking_settings: ResMut<SpritePickingSettings>,
) {
    // Bounding-box picking makes hollow rings, thin lines, and tiny particles effortless to grab.
    picking_settings.picking_mode = SpritePickingMode::BoundingBox;

    commands.spawn((
        CanvasCamera,
        GameplayCamera,
        Camera2d,
        Camera {
            order: 0,
            clear_color: ClearColorConfig::Custom(BackgroundKind::default().clear_color()),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::WindowSize,
            scale: 1.0,
            ..OrthographicProjection::default_2d()
        }),
    ));

    let checker = images.add(build_checkerboard_image(CHECKER_TEXTURE_CELLS));
    let world_extent = CHECKER_TEXTURE_CELLS as f32 * CHECKER_CELL_WORLD;
    commands.spawn((
        CanvasBackdrop,
        Pickable::IGNORE,
        Sprite {
            image: checker,
            custom_size: Some(Vec2::splat(world_extent)),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, BACKDROP_Z),
    ));
}

/// Builds a crisp nearest-neighbor checkerboard texture (`cells × cells`, 1 pixel per cell).
fn build_checkerboard_image(cells: u32) -> Image {
    let dark = [40u8, 44, 54, 255];
    let light = [56u8, 61, 74, 255];
    let mut data = Vec::with_capacity((cells * cells * 4) as usize);
    for y in 0..cells {
        for x in 0..cells {
            let color = if (x + y).is_multiple_of(2) {
                dark
            } else {
                light
            };
            data.extend_from_slice(&color);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: cells,
            height: cells,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Spawns one [`PlacedArt`] sprite from `catalog` at `world_pos` and returns its entity.
pub fn spawn_placed_art(
    commands: &mut Commands,
    catalog: &ArtCatalog,
    view: &mut CanvasView,
    catalog_index: usize,
    world_pos: Vec2,
) -> Option<Entity> {
    let entry = catalog.entries.get(catalog_index)?;
    let z_layer = view.allocate_z_layer();
    let world_size = entry.world_size().unwrap_or(FALLBACK_WORLD_SIZE);
    let placed = PlacedArt::new(entry.path.clone(), z_layer);
    let entity = commands
        .spawn((
            placed,
            Pickable::default(),
            Sprite {
                image: entry.handle.clone(),
                custom_size: Some(world_size),
                color: Color::WHITE,
                ..default()
            },
            Transform::from_xyz(world_pos.x, world_pos.y, layer_to_z(z_layer)),
        ))
        .id();
    Some(entity)
}

/// Converts an integer Z layer to a world-space Z coordinate.
pub fn layer_to_z(z_layer: i32) -> f32 {
    z_layer as f32 * LAYER_Z_STEP
}

/// Checks whether a logical window coordinate falls inside the open [`CanvasViewport`] area.
pub fn cursor_in_viewport(
    logical_pos: Vec2,
    viewport: &Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
) -> bool {
    let Ok((node, transform)) = viewport.single() else {
        return true;
    };
    let inv = node.inverse_scale_factor();
    if inv <= 0.0 {
        return false;
    }
    node.contains_point(*transform, logical_pos / inv)
}

/// Returns the logical center point of [`CanvasViewport`], or window center as fallback.
pub fn viewport_logical_center(
    viewport: &Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    window: &Window,
) -> Vec2 {
    if let Ok((node, transform)) = viewport.single() {
        let inv = node.inverse_scale_factor();
        if inv > 0.0 {
            return transform.translation * inv;
        }
    }
    Vec2::new(window.width() * 0.5, window.height() * 0.5)
}

/// Returns the logical `(width, height)` of [`CanvasViewport`].
pub fn viewport_logical_size(
    viewport: &Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    window: &Window,
) -> Vec2 {
    if let Ok((node, _)) = viewport.single() {
        let inv = node.inverse_scale_factor();
        if inv > 0.0 {
            return node.size() * inv;
        }
    }
    Vec2::new(window.width(), window.height())
}

/// Converts a logical cursor position into 2D world coordinates on the canvas camera.
pub fn cursor_to_world(
    logical_pos: Vec2,
    camera: &Camera,
    cam_transform: &GlobalTransform,
) -> Option<Vec2> {
    camera.viewport_to_world_2d(cam_transform, logical_pos).ok()
}

/// Computes non-overlapping shelf-packed center positions for items of `sizes`, centered around
/// `(0, 0)`.
pub fn pack_shelf_layout(sizes: &[Vec2], gap: f32, max_row_width: f32) -> Vec<Vec2> {
    if sizes.is_empty() {
        return Vec::new();
    }

    // Group items into rows without exceeding `max_row_width` (except for a single extra-wide item).
    let mut rows: Vec<Vec<(usize, Vec2)>> = Vec::new();
    let mut current_row: Vec<(usize, Vec2)> = Vec::new();
    let mut row_width = 0.0f32;

    for (index, &size) in sizes.iter().enumerate() {
        let added_width = if current_row.is_empty() {
            size.x
        } else {
            gap + size.x
        };
        if !current_row.is_empty() && row_width + added_width > max_row_width {
            rows.push(std::mem::take(&mut current_row));
            row_width = size.x;
        } else {
            row_width += added_width;
        }
        current_row.push((index, size));
    }
    if !current_row.is_empty() {
        rows.push(current_row);
    }

    let row_heights: Vec<f32> = rows
        .iter()
        .map(|row| row.iter().map(|(_, size)| size.y).fold(0.0f32, f32::max))
        .collect();
    let total_height: f32 =
        row_heights.iter().sum::<f32>() + gap * rows.len().saturating_sub(1) as f32;

    let mut positions = vec![Vec2::ZERO; sizes.len()];
    let mut cursor_y = total_height * 0.5;
    for (row, &row_h) in rows.iter().zip(&row_heights) {
        let total_w: f32 =
            row.iter().map(|(_, s)| s.x).sum::<f32>() + gap * row.len().saturating_sub(1) as f32;
        let mut cursor_x = -total_w * 0.5;
        let center_y = cursor_y - row_h * 0.5;
        for &(index, size) in row {
            positions[index] = Vec2::new(cursor_x + size.x * 0.5, center_y);
            cursor_x += size.x + gap;
        }
        cursor_y -= row_h + gap;
    }
    positions
}

/// Computes the camera center and zoom needed to frame `bounds` cleanly inside `viewport_size`.
pub fn fit_camera_to_bounds(
    bounds: Rect,
    viewport_size: Vec2,
    padding_fraction: f32,
) -> (Vec2, f32) {
    let size = bounds.size().max(Vec2::splat(32.0));
    let usable = (viewport_size * (1.0 - padding_fraction * 2.0)).max(Vec2::splat(64.0));
    let zoom = (usable.x / size.x)
        .min(usable.y / size.y)
        .clamp(MIN_ZOOM, MAX_ZOOM);
    (bounds.center(), zoom)
}

/// Snaps `pos` to multiples of `step`.
pub fn snap_vec2(pos: Vec2, step: f32) -> Vec2 {
    (pos / step).round() * step
}

/// Replaces all placed art on the canvas with a tidy shelf layout of the currently filtered
/// catalog entries and frames them in view.
pub fn arrange_filtered_art(
    commands: &mut Commands,
    catalog: &ArtCatalog,
    view: &mut CanvasView,
    selected: &mut SelectedArt,
    existing: &Query<Entity, With<PlacedArt>>,
    camera: &mut Single<(&mut Transform, &mut Projection), With<CanvasCamera>>,
    viewport_size: Vec2,
) {
    for entity in existing.iter() {
        commands.entity(entity).despawn();
    }
    selected.entity = None;
    view.next_z_layer = 1;
    view.click_cascade = 0;

    let mut indices = catalog.filtered_indices();
    if indices.is_empty() {
        return;
    }

    // Group by category, then roughly by height so shelves stay compact and easy to scan.
    indices.sort_by(|&a, &b| {
        let ea = &catalog.entries[a];
        let eb = &catalog.entries[b];
        let ha = ea.world_size().unwrap_or(FALLBACK_WORLD_SIZE).y;
        let hb = eb.world_size().unwrap_or(FALLBACK_WORLD_SIZE).y;
        ea.category
            .cmp(&eb.category)
            .then_with(|| hb.total_cmp(&ha))
            .then_with(|| ea.file_name.cmp(&eb.file_name))
    });

    let sizes: Vec<Vec2> = indices
        .iter()
        .map(|&idx| {
            catalog.entries[idx]
                .world_size()
                .unwrap_or(FALLBACK_WORLD_SIZE)
        })
        .collect();

    let total_area: f32 = sizes.iter().map(|s| (s.x + 24.0) * (s.y + 24.0)).sum();
    let widest = sizes.iter().map(|s| s.x).fold(VIEW_WIDTH, f32::max);
    let target_row_width = (total_area.sqrt() * 1.45).max(widest).max(VIEW_WIDTH);
    let positions = pack_shelf_layout(&sizes, 24.0, target_row_width);

    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for ((&idx, &pos), &size) in indices.iter().zip(&positions).zip(&sizes) {
        let _ = spawn_placed_art(commands, catalog, view, idx, pos);
        min = min.min(pos - size * 0.5);
        max = max.max(pos + size * 0.5);
    }

    if min.x.is_finite() && max.x.is_finite() {
        let (center, zoom) =
            fit_camera_to_bounds(Rect::from_corners(min, max), viewport_size, 0.08);
        let (cam_transform, cam_projection) = &mut **camera;
        set_camera_view(cam_transform, cam_projection, view, center, zoom);
    }
    info!("Arranged {} art assets on the canvas", indices.len());
}

/// Computes a bounding [`Rect`] covering every sprite in `items`, or the `640×360` virtual screen
/// frame when empty.
pub fn placed_art_bounds<'a>(
    items: impl IntoIterator<Item = (&'a PlacedArt, &'a Sprite, &'a Transform)>,
) -> Rect {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for (art, sprite, transform) in items {
        let size = sprite.custom_size.unwrap_or(FALLBACK_WORLD_SIZE) * art.scale_factor;
        let pos = transform.translation.truncate();
        // Conservative half-extent that covers arbitrary rotations.
        let half = Vec2::splat(size.length() * 0.5).min(size * 0.72);
        min = min.min(pos - half);
        max = max.max(pos + half);
    }
    if min.x.is_finite() && max.x.is_finite() {
        Rect::from_corners(min, max)
    } else {
        Rect::from_center_size(Vec2::ZERO, Vec2::new(VIEW_WIDTH, VIEW_HEIGHT))
    }
}

/// Sets the canvas camera position and zoom directly.
pub fn set_camera_view(
    cam_transform: &mut Transform,
    projection: &mut Projection,
    view: &mut CanvasView,
    center: Vec2,
    zoom: f32,
) {
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    view.zoom = zoom;
    cam_transform.translation.x = center.x;
    cam_transform.translation.y = center.y;
    if let Projection::Orthographic(ortho) = projection {
        ortho.scale = 1.0 / zoom;
    }
}

/// Keeps every placed sprite's size, tint, flip, scale, rotation, and Z coordinate synchronized
/// with [`PlacedArt`] and with live hot-reloaded image dimensions.
pub fn sync_placed_art_sprites(
    catalog: Res<ArtCatalog>,
    palette_drag: Res<PaletteDragState>,
    window: Single<&Window, With<PrimaryWindow>>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    mut sprites: Query<(Entity, &PlacedArt, &mut Sprite, &mut Transform)>,
) {
    let drag_over_canvas = window
        .cursor_position()
        .is_some_and(|pos| cursor_in_viewport(pos, &viewport));

    for (entity, art, mut sprite, mut transform) in &mut sprites {
        let mut color = art.color();
        if palette_drag.entity == Some(entity) && !drag_over_canvas {
            color = color.with_alpha(OFF_CANVAS_DRAG_ALPHA);
        }
        if sprite.color != color {
            sprite.color = color;
        }
        if sprite.flip_x != art.flip_x {
            sprite.flip_x = art.flip_x;
        }
        if sprite.flip_y != art.flip_y {
            sprite.flip_y = art.flip_y;
        }
        if let Some(index) = catalog.index_for_path(&art.path)
            && let Some(world_size) = catalog.entries[index].world_size()
            && sprite.custom_size != Some(world_size)
        {
            sprite.custom_size = Some(world_size);
        }
        let target_scale = Vec3::splat(art.scale_factor);
        if transform.scale != target_scale {
            transform.scale = target_scale;
        }
        let target_rot = Quat::from_rotation_z(art.rotation_deg.to_radians());
        if !transform.rotation.abs_diff_eq(target_rot, 1e-4) {
            transform.rotation = target_rot;
        }
        let target_z = layer_to_z(art.z_layer);
        if (transform.translation.z - target_z).abs() > 1e-4 {
            transform.translation.z = target_z;
        }
    }
}

type BackdropQuery<'w, 's> = Single<
    'w,
    's,
    (
        &'static mut Visibility,
        &'static mut Transform,
        &'static mut Sprite,
    ),
    (With<CanvasBackdrop>, Without<CanvasCamera>),
>;

/// Synchronizes camera clear color and infinite camera-snapped checkerboard backdrop.
pub fn sync_backdrop(
    background: Res<BackgroundKind>,
    mut camera: Single<(&mut Camera, &Transform, &Projection), With<CanvasCamera>>,
    mut backdrop: BackdropQuery,
) {
    let (cam, cam_transform, cam_projection) = &mut *camera;
    let target_clear = background.clear_color();
    if !matches!(cam.clear_color, ClearColorConfig::Custom(c) if c == target_clear) {
        cam.clear_color = ClearColorConfig::Custom(target_clear);
    }

    let (backdrop_vis, backdrop_transform, backdrop_sprite) = &mut *backdrop;
    let show_checker = *background == BackgroundKind::Checker;
    let target_vis = if show_checker {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if **backdrop_vis != target_vis {
        **backdrop_vis = target_vis;
    }
    if !show_checker {
        return;
    }

    let ortho_scale = match cam_projection {
        Projection::Orthographic(ortho) => ortho.scale,
        _ => 1.0,
    };
    // Double the cell size in powers of two when zoomed very far out so the single quad always
    // covers the entire window without aliasing into moire.
    let cell_scale = if ortho_scale > 2.5 { 2.0 } else { 1.0 };
    let cell_world = CHECKER_CELL_WORLD * cell_scale;
    let period = cell_world * 2.0;
    let snapped_x = (cam_transform.translation.x / period).round() * period;
    let snapped_y = (cam_transform.translation.y / period).round() * period;
    backdrop_transform.translation.x = snapped_x;
    backdrop_transform.translation.y = snapped_y;
    let extent = CHECKER_TEXTURE_CELLS as f32 * cell_world;
    backdrop_sprite.custom_size = Some(Vec2::splat(extent));
}

/// Observer: pressing a placed sprite selects it and prevents empty-canvas deselect.
pub fn on_placed_art_press(
    trigger: On<PointerPress>,
    keys: Res<ButtonInput<KeyCode>>,
    placed: Query<(), With<PlacedArt>>,
    mut selected: ResMut<SelectedArt>,
    mut consumed: ResMut<CanvasClickConsumed>,
) {
    if trigger.button != PointerButton::Primary || keys.pressed(KeyCode::Space) {
        return;
    }
    if placed.contains(trigger.entity) {
        selected.entity = Some(trigger.entity);
        consumed.0 = true;
    }
}

/// Observer: starts dragging a placed sprite in world space.
pub fn on_placed_art_drag_start(
    trigger: On<PointerDragStart>,
    keys: Res<ButtonInput<KeyCode>>,
    placed: Query<&Transform, With<PlacedArt>>,
    camera: Single<(&Camera, &GlobalTransform), With<CanvasCamera>>,
    mut selected: ResMut<SelectedArt>,
    mut drag: ResMut<SpriteDragState>,
) {
    if trigger.button != PointerButton::Primary || keys.pressed(KeyCode::Space) {
        return;
    }
    let Ok(transform) = placed.get(trigger.entity) else {
        return;
    };
    let Some(world_pos) = cursor_to_world(trigger.pointer.position, camera.0, camera.1) else {
        return;
    };
    selected.entity = Some(trigger.entity);
    drag.entity = Some(trigger.entity);
    drag.grab_offset = transform.translation.truncate() - world_pos;
}

/// Observer: moves the dragged sprite under the cursor (Shift snaps to [`SNAP_STEP`]).
pub fn on_placed_art_drag(
    trigger: On<PointerDrag>,
    keys: Res<ButtonInput<KeyCode>>,
    camera: Single<(&Camera, &GlobalTransform), With<CanvasCamera>>,
    drag: Res<SpriteDragState>,
    mut placed: Query<&mut Transform, With<PlacedArt>>,
) {
    if trigger.button != PointerButton::Primary || drag.entity != Some(trigger.entity) {
        return;
    }
    let Ok(mut transform) = placed.get_mut(trigger.entity) else {
        return;
    };
    let Some(world_pos) = cursor_to_world(trigger.pointer.position, camera.0, camera.1) else {
        return;
    };
    let mut target = world_pos + drag.grab_offset;
    if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        target = snap_vec2(target, SNAP_STEP);
    }
    transform.translation.x = target.x;
    transform.translation.y = target.y;
}

/// Observer: ends a sprite drag.
pub fn on_placed_art_drag_end(trigger: On<PointerDragEnd>, mut drag: ResMut<SpriteDragState>) {
    if drag.entity == Some(trigger.entity) {
        drag.entity = None;
    }
}

/// Clears selection (and unfocuses the search bar) when clicking empty space inside the canvas.
pub fn deselect_on_empty_canvas_click(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window, With<PrimaryWindow>>,
    viewport: Query<(&ComputedNode, &UiGlobalTransform), With<CanvasViewport>>,
    mut selected: ResMut<SelectedArt>,
    mut consumed: ResMut<CanvasClickConsumed>,
    mut focus: ResMut<InputFocus>,
) {
    let was_consumed = std::mem::take(&mut consumed.0);
    if !mouse.just_pressed(MouseButton::Left) || keys.pressed(KeyCode::Space) {
        return;
    }
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    if !cursor_in_viewport(cursor, &viewport) {
        return;
    }
    focus.clear();
    if !was_consumed {
        selected.entity = None;
    }
}

/// Bundled viewport and camera state for [`handle_canvas_pan_and_zoom`].
#[derive(SystemParam)]
pub struct CanvasPanZoomParams<'w, 's> {
    window: Single<'w, 's, &'static Window, With<PrimaryWindow>>,
    viewport:
        Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<CanvasViewport>>,
    pan: ResMut<'w, PanState>,
    view: ResMut<'w, CanvasView>,
    camera: Single<
        'w,
        's,
        (
            &'static Camera,
            &'static GlobalTransform,
            &'static mut Transform,
            &'static mut Projection,
        ),
        With<CanvasCamera>,
    >,
}

/// Handles canvas panning (middle/right drag or `Space + Left` drag) and zoom-to-cursor via scroll
/// wheel when the pointer is over the canvas viewport.
pub fn handle_canvas_pan_and_zoom(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut wheel: MessageReader<MouseWheel>,
    mut ctx: CanvasPanZoomParams,
) {
    let cursor = ctx.window.cursor_position();
    let over_canvas = cursor.is_some_and(|pos| cursor_in_viewport(pos, &ctx.viewport));

    // Start pan on right/middle press or Space + Left inside the canvas.
    let pan_started = mouse.just_pressed(MouseButton::Middle)
        || mouse.just_pressed(MouseButton::Right)
        || (mouse.just_pressed(MouseButton::Left) && keys.pressed(KeyCode::Space));
    let pan_held = mouse.pressed(MouseButton::Middle)
        || mouse.pressed(MouseButton::Right)
        || (mouse.pressed(MouseButton::Left) && keys.pressed(KeyCode::Space));

    if pan_started
        && over_canvas
        && let Some(pos) = cursor
    {
        ctx.pan.active = true;
        ctx.pan.last_cursor = pos;
    }
    if !pan_held {
        ctx.pan.active = false;
    }
    let (cam, cam_global, cam_transform, cam_projection) = &mut *ctx.camera;
    if ctx.pan.active
        && let Some(pos) = cursor
    {
        let delta = pos - ctx.pan.last_cursor;
        ctx.pan.last_cursor = pos;
        if delta != Vec2::ZERO
            && let Projection::Orthographic(ortho) = &**cam_projection
        {
            cam_transform.translation.x -= delta.x * ortho.scale;
            cam_transform.translation.y += delta.y * ortho.scale;
        }
    }

    // Zoom toward the cursor on scroll wheel when hovering the canvas.
    let mut scroll_steps = 0.0f32;
    for ev in wheel.read() {
        let delta = match ev.unit {
            MouseScrollUnit::Line => ev.y,
            MouseScrollUnit::Pixel => ev.y / 48.0,
        };
        scroll_steps += delta;
    }
    if scroll_steps.abs() > 1e-4
        && over_canvas
        && let Some(pos) = cursor
        && let Projection::Orthographic(ortho) = &mut **cam_projection
    {
        let old_scale = ortho.scale;
        let world_before = cursor_to_world(pos, cam, cam_global);
        let new_zoom = (ctx.view.zoom * 1.15f32.powf(scroll_steps)).clamp(MIN_ZOOM, MAX_ZOOM);
        let new_scale = 1.0 / new_zoom;
        ctx.view.zoom = new_zoom;
        ortho.scale = new_scale;
        if let Some(world_before) = world_before {
            let cam_xy = cam_transform.translation.truncate();
            let shift = (world_before - cam_xy) * (1.0 - new_scale / old_scale);
            cam_transform.translation.x += shift.x;
            cam_transform.translation.y += shift.y;
        }
    }
}

/// Draws the `640×360` Smocka virtual screen outline, optional world grid, and selected sprite
/// bounding box using Bevy [`Gizmos`].
pub fn draw_canvas_gizmos(
    overlays: Res<CanvasOverlays>,
    background: Res<BackgroundKind>,
    selected: Res<SelectedArt>,
    camera: Single<(&Transform, &Projection), With<CanvasCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    placed: Query<(&PlacedArt, &Sprite, &Transform), Without<CanvasCamera>>,
    mut gizmos: Gizmos,
) {
    let ortho_scale = match camera.1 {
        Projection::Orthographic(ortho) => ortho.scale,
        _ => 1.0,
    };
    let light_bg = *background == BackgroundKind::Light;

    if overlays.show_grid {
        let half_w = window.width() * 0.5 * ortho_scale + GRID_STEP;
        let half_h = window.height() * 0.5 * ortho_scale + GRID_STEP;
        let cx = camera.0.translation.x;
        let cy = camera.0.translation.y;
        let step = if ortho_scale > 2.5 {
            GRID_STEP * 2.0
        } else {
            GRID_STEP
        };
        let min_x = ((cx - half_w) / step).floor() as i32;
        let max_x = ((cx + half_w) / step).ceil() as i32;
        let min_y = ((cy - half_h) / step).floor() as i32;
        let max_y = ((cy + half_h) / step).ceil() as i32;

        let line_color = if light_bg {
            Color::srgba(0.15, 0.18, 0.24, 0.16)
        } else {
            Color::srgba(0.85, 0.9, 1.0, 0.10)
        };
        let axis_color = if light_bg {
            Color::srgba(0.2, 0.45, 0.8, 0.35)
        } else {
            Color::srgba(0.45, 0.72, 1.0, 0.25)
        };

        for gx in min_x..=max_x {
            let x = gx as f32 * step;
            let color = if gx == 0 { axis_color } else { line_color };
            gizmos.line_2d(Vec2::new(x, cy - half_h), Vec2::new(x, cy + half_h), color);
        }
        for gy in min_y..=max_y {
            let y = gy as f32 * step;
            let color = if gy == 0 { axis_color } else { line_color };
            gizmos.line_2d(Vec2::new(cx - half_w, y), Vec2::new(cx + half_w, y), color);
        }
    }

    if overlays.show_frame {
        let frame_color = if light_bg {
            Color::srgba(0.12, 0.36, 0.78, 0.70)
        } else {
            Color::srgba(0.45, 0.78, 1.0, 0.55)
        };
        gizmos.rect_2d(
            Isometry2d::IDENTITY,
            Vec2::new(VIEW_WIDTH, VIEW_HEIGHT),
            frame_color,
        );
        // Subtle center origin crosshair inside the virtual screen.
        let cross = 8.0 * ortho_scale.clamp(0.4, 2.0);
        let cross_color = frame_color.with_alpha(0.45);
        gizmos.line_2d(Vec2::new(-cross, 0.0), Vec2::new(cross, 0.0), cross_color);
        gizmos.line_2d(Vec2::new(0.0, -cross), Vec2::new(0.0, cross), cross_color);
    }

    if let Some(entity) = selected.entity
        && let Ok((art, sprite, transform)) = placed.get(entity)
    {
        let size = sprite.custom_size.unwrap_or(FALLBACK_WORLD_SIZE) * art.scale_factor;
        let pad = 2.0 * ortho_scale;
        let padded = size + Vec2::splat(pad * 2.0);
        let iso = Isometry2d::new(
            transform.translation.truncate(),
            Rot2::radians(art.rotation_deg.to_radians()),
        );
        let accent = Color::srgb(0.35, 0.85, 1.0);
        gizmos.rect_2d(iso, padded, accent);

        // Small corner ticks for quick visual clarity at any zoom.
        let half = padded * 0.5;
        let handle_size = Vec2::splat(5.0 * ortho_scale);
        for corner in [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ] {
            let world_corner = iso * corner;
            gizmos.rect_2d(
                Isometry2d::new(world_corner, iso.rotation),
                handle_size,
                Color::WHITE,
            );
        }
    }
}

/// Bundled canvas state mutated by [`handle_canvas_shortcuts`].
#[derive(SystemParam)]
pub struct CanvasShortcutParams<'w, 's> {
    focus: ResMut<'w, InputFocus>,
    search_fields: Query<'w, 's, (), With<SearchField>>,
    selected: ResMut<'w, SelectedArt>,
    background: ResMut<'w, BackgroundKind>,
    overlays: ResMut<'w, CanvasOverlays>,
    view: ResMut<'w, CanvasView>,
    catalog: ResMut<'w, ArtCatalog>,
    asset_server: Res<'w, AssetServer>,
    window: Single<'w, 's, &'static Window, With<PrimaryWindow>>,
    viewport:
        Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<CanvasViewport>>,
    camera: Single<'w, 's, (&'static mut Transform, &'static mut Projection), With<CanvasCamera>>,
    placed: Query<
        'w,
        's,
        (&'static mut PlacedArt, &'static Sprite, &'static Transform),
        Without<CanvasCamera>,
    >,
}

/// Keyboard shortcuts for transforming the selected sprite, managing layers, and controlling view.
pub fn handle_canvas_shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    mut ctx: CanvasShortcutParams,
    mut commands: Commands,
) {
    let typing = ctx
        .focus
        .get()
        .is_some_and(|entity| ctx.search_fields.contains(entity));
    if typing {
        if keys.just_pressed(KeyCode::Escape) {
            ctx.focus.clear();
        }
        return;
    }

    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let ctrl = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);

    if keys.just_pressed(KeyCode::Escape) {
        ctx.selected.entity = None;
    }
    if keys.just_pressed(KeyCode::KeyG) {
        ctx.overlays.show_grid = !ctx.overlays.show_grid;
    }
    if keys.just_pressed(KeyCode::KeyB) {
        *ctx.background = ctx.background.next();
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::Numpad0) {
        let (cam_transform, cam_projection) = &mut *ctx.camera;
        set_camera_view(
            cam_transform,
            cam_projection,
            &mut ctx.view,
            Vec2::ZERO,
            1.0,
        );
    }
    if keys.just_pressed(KeyCode::KeyF) {
        let size = viewport_logical_size(&ctx.viewport, &ctx.window);
        let bounds = placed_art_bounds(ctx.placed.iter());
        let (center, zoom) = fit_camera_to_bounds(bounds, size, 0.08);
        let (cam_transform, cam_projection) = &mut *ctx.camera;
        set_camera_view(cam_transform, cam_projection, &mut ctx.view, center, zoom);
    }
    if keys.just_pressed(KeyCode::KeyR) && !ctrl {
        let diff = ctx.catalog.sync_with_disk(&ctx.asset_server);
        info!(
            "Manual rescan of assets/: +{} added, -{} removed ({} total)",
            diff.added,
            diff.removed,
            ctx.catalog.entries.len()
        );
    }

    let Some(sel_entity) = ctx.selected.entity else {
        return;
    };

    if keys.any_just_pressed([KeyCode::Delete, KeyCode::Backspace]) {
        commands.entity(sel_entity).despawn();
        ctx.selected.entity = None;
        return;
    }

    if keys.just_pressed(KeyCode::KeyD) {
        if let Ok((art, sprite, transform)) = ctx.placed.get(sel_entity) {
            let mut copy = art.clone();
            copy.z_layer = ctx.view.allocate_z_layer();
            let pos = transform.translation.truncate() + Vec2::new(16.0, -16.0);
            let spawned = commands
                .spawn((
                    copy,
                    Pickable::default(),
                    sprite.clone(),
                    Transform::from_xyz(pos.x, pos.y, layer_to_z(ctx.view.next_z_layer - 1)),
                ))
                .id();
            ctx.selected.entity = Some(spawned);
        }
        return;
    }

    let Ok((mut art, _, _)) = ctx.placed.get_mut(sel_entity) else {
        ctx.selected.entity = None;
        return;
    };

    let rot_step = if shift { 45.0 } else { 15.0 };
    if keys.just_pressed(KeyCode::KeyQ) {
        art.rotation_deg = (art.rotation_deg + rot_step).rem_euclid(360.0);
    }
    if keys.just_pressed(KeyCode::KeyE) {
        art.rotation_deg = (art.rotation_deg - rot_step).rem_euclid(360.0);
    }
    if keys.just_pressed(KeyCode::KeyH) {
        art.flip_x = !art.flip_x;
    }
    if keys.just_pressed(KeyCode::KeyV) {
        art.flip_y = !art.flip_y;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        art.z_layer += 1;
        ctx.view.next_z_layer = ctx.view.next_z_layer.max(art.z_layer + 1);
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        art.z_layer -= 1;
    }
    if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
        art.scale_factor = (art.scale_factor * 1.25).clamp(0.1, 16.0);
    }
    if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
        art.scale_factor = (art.scale_factor / 1.25).clamp(0.1, 16.0);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        BackgroundKind, MAX_ZOOM, MIN_ZOOM, fit_camera_to_bounds, pack_shelf_layout, snap_vec2,
    };

    #[test]
    fn shelf_packing_places_items_without_overlap() {
        let sizes = vec![
            Vec2::new(100.0, 60.0),
            Vec2::new(80.0, 40.0),
            Vec2::new(120.0, 50.0),
            Vec2::new(60.0, 60.0),
        ];
        let positions = pack_shelf_layout(&sizes, 20.0, 220.0);
        assert_eq!(positions.len(), sizes.len());

        for i in 0..sizes.len() {
            let ri = Rect::from_center_size(positions[i], sizes[i]);
            for j in (i + 1)..sizes.len() {
                let rj = Rect::from_center_size(positions[j], sizes[j]);
                assert!(
                    ri.intersect(rj).is_empty(),
                    "items {i} ({ri:?}) and {j} ({rj:?}) overlap"
                );
            }
        }
    }

    #[test]
    fn fit_camera_centers_bounds_and_clamps_zoom() {
        let bounds = Rect::from_center_size(Vec2::new(40.0, -20.0), Vec2::new(640.0, 360.0));
        let (center, zoom) = fit_camera_to_bounds(bounds, Vec2::new(800.0, 600.0), 0.1);
        assert_eq!(center, Vec2::new(40.0, -20.0));
        assert!((zoom - 1.0).abs() < 1e-4, "expected zoom ~1.0, got {zoom}");

        let (_, tiny_zoom) = fit_camera_to_bounds(
            Rect::from_center_size(Vec2::ZERO, Vec2::splat(100_000.0)),
            Vec2::new(800.0, 600.0),
            0.1,
        );
        assert!((tiny_zoom - MIN_ZOOM).abs() < 1e-5);

        let (_, huge_zoom) = fit_camera_to_bounds(
            Rect::from_center_size(Vec2::ZERO, Vec2::splat(1.0)),
            Vec2::new(800.0, 600.0),
            0.1,
        );
        assert!((huge_zoom - MAX_ZOOM).abs() < 1e-5);
    }

    #[test]
    fn snapping_rounds_to_grid_multiples() {
        assert_eq!(
            snap_vec2(Vec2::new(11.0, -13.0), 8.0),
            Vec2::new(8.0, -16.0)
        );
    }

    #[test]
    fn background_cycles_through_all_presets() {
        let mut bg = BackgroundKind::Checker;
        for _ in 0..BackgroundKind::ALL.len() {
            bg = bg.next();
        }
        assert_eq!(bg, BackgroundKind::Checker);
    }
}
