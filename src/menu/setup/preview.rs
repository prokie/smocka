//! What the setup screen's live 3D previews share: a panel with a portrait taken by a camera of its
//! own, a badge, and bars for what's shown in it.

use bevy::camera::RenderTarget;
use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::ui_widgets::Button;
use bevy::world_serialization::WorldInstanceReady;

use super::paddles::SHAPE_CARD_WIDTH;
use crate::menu::MenuButton;
use crate::menu::widgets::{BUTTON_COLOR, HINT_COLOR, label};
use crate::session::SessionPhase;

/// Dedicated render layer for the offscreen 3D previews (isolated from gameplay layer `0` and the
/// menu backdrop diorama on `MENU_SCENE_LAYER = 1`).
const PREVIEW_LAYER: usize = 2;

const PREVIEW_TEXTURE_SIZE: u32 = 360;
const PREVIEW_DISPLAY_SIZE: f32 = 152.0;
/// As wide as the two columns of cards below it.
pub(super) const SHOWCASE_WIDTH: f32 = SHAPE_CARD_WIDTH * 2.0 + 12.0;

const STAGE_BG: Color = Color::srgba(0.08, 0.09, 0.14, 1.0);
const PANEL_BG: Color = Color::srgba(0.10, 0.11, 0.16, 0.92);
const PANEL_BORDER: Color = Color::srgba(1.0, 0.84, 0.36, 0.55);
const BADGE_BG: Color = Color::srgb(0.88, 0.68, 0.22);
const BADGE_TEXT: Color = Color::srgb(0.08, 0.07, 0.06);

/// Root entity of an offscreen 3D preview stage (despawned on exit from its setup screen).
#[derive(Component)]
pub(super) struct PreviewStage;

pub(super) fn preview_layer() -> RenderLayers {
    RenderLayers::layer(PREVIEW_LAYER)
}

/// The panel a preview is shown in, with the portrait on the left and the rest beside it.
pub(super) fn showcase_panel() -> impl Bundle {
    (
        Node {
            width: px(SHOWCASE_WIDTH),
            padding: UiRect::all(px(12)),
            column_gap: px(16),
            align_items: AlignItems::Center,
            border: px(2).all(),
            border_radius: BorderRadius::all(px(10)),
            ..default()
        },
        BackgroundColor(PANEL_BG),
        BorderColor::all(PANEL_BORDER),
        Pickable::IGNORE,
    )
}

/// Where the picture from [`spawn_portrait_camera`] is shown.
pub(super) fn portrait_node() -> impl Bundle {
    (
        ImageNode::default(),
        Node {
            width: px(PREVIEW_DISPLAY_SIZE),
            height: px(PREVIEW_DISPLAY_SIZE),
            border: px(1).all(),
            border_radius: BorderRadius::all(px(8)),
            flex_shrink: 0.0,
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(STAGE_BG),
        BorderColor::all(Color::srgba(1.0, 1.0, 1.0, 0.14)),
        Pickable::IGNORE,
    )
}

/// A name with a bright pill at the end of its line, which says `badge`.
pub(super) fn title_row<T: Component>(marker: T, title: &str, badge: &str) -> impl Bundle {
    (
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: px(8),
            ..default()
        },
        Pickable::IGNORE,
        children![
            (marker, label(title, 24.0, Color::WHITE), Pickable::IGNORE),
            (
                Node {
                    padding: UiRect::axes(px(8), px(3)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(BADGE_BG),
                Pickable::IGNORE,
                children![(label(badge, 11.0, BADGE_TEXT), Pickable::IGNORE)],
            ),
        ],
    )
}

/// A named bar that's `value` (0 to 1) full. The fill has the `kind` component, to find it by.
pub(super) fn stat_row<K: Component>(
    title: &str,
    kind: K,
    color: Color,
    value: f32,
) -> impl Bundle {
    (
        Node {
            width: percent(100),
            align_items: AlignItems::Center,
            column_gap: px(10),
            ..default()
        },
        Pickable::IGNORE,
        children![
            (
                Node {
                    width: px(58),
                    flex_shrink: 0.0,
                    ..default()
                },
                Pickable::IGNORE,
                children![(label(title, 13.0, HINT_COLOR), Pickable::IGNORE)],
            ),
            (
                Node {
                    flex_grow: 1.0,
                    height: px(8),
                    border_radius: BorderRadius::all(px(4)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.12)),
                Pickable::IGNORE,
                children![(
                    kind,
                    Node {
                        width: percent(value * 100.0),
                        height: percent(100),
                        border_radius: BorderRadius::all(px(4)),
                        ..default()
                    },
                    BackgroundColor(color),
                    Pickable::IGNORE,
                )],
            ),
        ],
    )
}

const CARD_SELECTED_BORDER: Color = Color::srgb(1.0, 0.84, 0.36);
const CARD_IDLE_BORDER: Color = Color::srgba(1.0, 1.0, 1.0, 0.14);

/// Two columns of [`choice_card`]s.
pub(super) fn card_grid() -> Node {
    Node {
        display: Display::Grid,
        grid_template_columns: RepeatedGridTrack::px(2, SHAPE_CARD_WIDTH),
        column_gap: px(12),
        row_gap: px(12),
        ..default()
    }
}

/// A card that picks something, with a pill that has the `badge` component for the picked one.
pub(super) fn choice_card<B: Component>(
    button: MenuButton,
    badge: B,
    name: &str,
    summary: &str,
) -> impl Bundle {
    (
        button,
        Button,
        Hovered::default(),
        TabIndex(0),
        Node {
            width: px(SHAPE_CARD_WIDTH),
            height: px(68),
            padding: UiRect::horizontal(px(14)),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            row_gap: px(4),
            border: px(2).all(),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        BackgroundColor(BUTTON_COLOR),
        choice_border(false),
        children![
            (
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    column_gap: px(6),
                    ..default()
                },
                children![
                    label(name, 20.0, Color::WHITE),
                    (
                        badge,
                        badge_visibility(false),
                        Node {
                            padding: UiRect::axes(px(6), px(2)),
                            border_radius: BorderRadius::all(px(4)),
                            ..default()
                        },
                        BackgroundColor(BADGE_BG),
                        children![label("ACTIVE", 10.0, BADGE_TEXT)],
                    ),
                ],
            ),
            label(summary, 13.0, HINT_COLOR),
        ],
    )
}

/// The outline of a [`choice_card`], when it's the picked one or not.
pub(super) fn choice_border(picked: bool) -> BorderColor {
    BorderColor::all(if picked {
        CARD_SELECTED_BORDER
    } else {
        CARD_IDLE_BORDER
    })
}

/// Whether a [`choice_card`]'s pill shows.
pub(super) fn badge_visibility(picked: bool) -> Visibility {
    if picked {
        Visibility::Visible
    } else {
        Visibility::Hidden
    }
}

/// Spawn a camera at `eye_height` that looks slightly down on what stands at the origin of the
/// preview layer, at `look_height`, until `phase` ends. Returns the picture it takes.
pub(super) fn spawn_portrait_camera(
    phase: SessionPhase,
    eye_height: f32,
    look_height: f32,
    images: &mut Assets<Image>,
    commands: &mut Commands,
) -> Handle<Image> {
    let picture = images.add(Image::new_target_texture(
        PREVIEW_TEXTURE_SIZE,
        PREVIEW_TEXTURE_SIZE,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.spawn((
        PreviewStage,
        DespawnOnExit(phase),
        Camera3d::default(),
        Msaa::Off,
        Camera {
            order: -2,
            clear_color: ClearColorConfig::Custom(STAGE_BG),
            ..default()
        },
        RenderTarget::Image(picture.clone().into()),
        Tonemapping::AgX,
        preview_layer(),
        AmbientLight {
            color: Color::srgb(0.75, 0.80, 0.92),
            brightness: 560.0,
            ..default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 34.0_f32.to_radians(),
            ..default()
        }),
        Transform::from_xyz(0.0, eye_height, 3.65)
            .looking_at(Vec3::new(0.0, look_height, 0.0), Vec3::Y),
    ));
    picture
}

/// Tag every descendant spawned by a `.glb` under a [`PreviewStage`] with the preview layer once
/// when the GLB finishes loading.
pub(super) fn propagate_preview_layer_on_ready(
    trigger: On<WorldInstanceReady>,
    parents: Query<&ChildOf>,
    stages: Query<(), With<PreviewStage>>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    let in_preview = stages.contains(trigger.entity)
        || parents
            .iter_ancestors(trigger.entity)
            .any(|ancestor| stages.contains(ancestor));
    if !in_preview {
        return;
    }
    let layer = preview_layer();
    commands.entity(trigger.entity).insert(layer.clone());
    for entity in children.iter_descendants(trigger.entity) {
        commands.entity(entity).insert(layer.clone());
    }
}
