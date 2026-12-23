//! Paddle shape and skin picker shown on Pong and Pong Royale setup screens.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use lightyear::prelude::*;

use crate::menu::MenuButton;
use crate::menu::widgets::{BUTTON_COLOR, HINT_COLOR, ROW_FONT_SIZE, label, text_slot_width};
use crate::minigames::Minigame;
use crate::minigames::paddle_skin::{PaddleSkin, PlayerPaddleSkin};
use crate::minigames::pong_paddle::{
    PADDLE_SPRITE_HEIGHT, PADDLE_SPRITE_WIDTH, PaddleShape, PlayerPaddleShape,
};
use crate::players::{Player, local_peer_id, player_color};

/// Width and height of one paddle shape or skin choice card, in pixels.
pub(super) const SHAPE_CARD_WIDTH: f32 = 216.0;
const SHAPE_CARD_HEIGHT: f32 = 96.0;
const SHAPE_PREVIEW_SCALE: f32 = 1.3;

/// A clickable card picking a [`PaddleShape`] on the setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddleShapeCard(pub PaddleShape);

/// A clickable card picking a [`PaddleSkin`] on the setup screen.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddleSkinCard(pub PaddleSkin);

/// A paddle drawn on a [`PaddleShapeCard`] or [`PaddleSkinCard`] in this player's colour: the
/// [colour layer](PaddleSkin::color_layer) on this node, and the skin's art, if any, on a
/// [`PaddlePreviewArt`] child in front of it. A `None` shape or skin follows this player's pick,
/// so shape cards show the picked skin and skin cards the picked shape.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddlePreview {
    shape: Option<PaddleShape>,
    skin: Option<PaddleSkin>,
    /// The shape and skin the images show now; `None` until [`update_paddle_cards`] loads them.
    shown: Option<(PaddleShape, PaddleSkin)>,
}

/// The skin art layer of a [`PaddlePreview`]. Hidden for skins without art.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct PaddlePreviewArt;

/// Whether `game` lets every player pick a [`PaddleShape`] on the setup screen.
pub fn has_paddle_pick(game: Minigame) -> bool {
    matches!(game, Minigame::TwoPlayerPong | Minigame::PongRoyale)
}

/// Width reserved for the paddle shape name at the end of a setup player row so picking between
/// `"Classic"`, `"Bumper"`, `"Wedge"` and `"Split"` never shifts the screen's columns.
pub(super) fn paddle_shape_slot_width() -> f32 {
    let max_chars = PaddleShape::ALL
        .iter()
        .map(|shape| shape.name().chars().count())
        .max()
        .unwrap_or(0);
    text_slot_width(max_chars, ROW_FONT_SIZE)
}

/// Spawn the paddle shape and skin pickers into the setup screen's right column.
pub(super) fn spawn_paddle_picker(
    right: Entity,
    image: &impl Fn(&'static str) -> Handle<Image>,
    commands: &mut Commands,
) {
    commands
        .entity(right)
        .with_child(label("Your paddle", 20.0, HINT_COLOR));
    let grid = commands.spawn(paddle_card_grid()).id();
    for shape in PaddleShape::ALL {
        let card = spawn_paddle_card(
            (PaddleShapeCard(shape), MenuButton::PickPaddleShape(shape)),
            paddle_preview(Some(shape), None, image(shape.image())),
            (shape.name(), shape.summary()),
            commands,
        );
        commands.entity(grid).add_child(card);
    }
    commands.entity(right).add_child(grid);
    commands
        .entity(right)
        .with_child(label("Style", 20.0, HINT_COLOR));
    let skins = commands.spawn(paddle_card_grid()).id();
    for skin in PaddleSkin::ALL {
        let card = spawn_paddle_card(
            (PaddleSkinCard(skin), MenuButton::PickPaddleSkin(skin)),
            // update_paddle_cards swaps in this player's shape.
            paddle_preview(None, Some(skin), image(PaddleShape::default().image())),
            (skin.name(), skin.summary()),
            commands,
        );
        commands.entity(skins).add_child(card);
    }
    commands.entity(right).add_child(skins);
}

/// Two columns of paddle cards.
fn paddle_card_grid() -> Node {
    Node {
        display: Display::Grid,
        grid_template_columns: RepeatedGridTrack::px(2, SHAPE_CARD_WIDTH),
        column_gap: px(12),
        row_gap: px(12),
        ..default()
    }
}

/// A paddle drawn on a setup screen card (see [`PaddlePreview`]), starting out as `image` until
/// [`update_paddle_cards`] loads the right layers.
fn paddle_preview(
    shape: Option<PaddleShape>,
    skin: Option<PaddleSkin>,
    image: Handle<Image>,
) -> impl Bundle {
    (
        PaddlePreview {
            shape,
            skin,
            shown: None,
        },
        ImageNode::new(image),
        Node {
            width: px(PADDLE_SPRITE_WIDTH * SHAPE_PREVIEW_SCALE),
            height: px(PADDLE_SPRITE_HEIGHT * SHAPE_PREVIEW_SCALE),
            flex_shrink: 0.0,
            ..default()
        },
        children![(
            PaddlePreviewArt,
            ImageNode::default(),
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
        )],
    )
}

/// A clickable card with a paddle `preview`, a name and a one-line summary. `card` holds the
/// card's marker and the [`MenuButton`] it presses.
fn spawn_paddle_card(
    card: impl Bundle,
    preview: impl Bundle,
    (name, summary): (&'static str, &'static str),
    commands: &mut Commands,
) -> Entity {
    commands
        .spawn((
            card,
            Button,
            Hovered::default(),
            TabIndex(0),
            Node {
                width: px(SHAPE_CARD_WIDTH),
                height: px(SHAPE_CARD_HEIGHT),
                column_gap: px(14),
                padding: UiRect::horizontal(px(14)),
                align_items: AlignItems::Center,
                border: px(2).all(),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(BUTTON_COLOR),
            BorderColor::all(Color::NONE),
            children![
                preview,
                (
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(4),
                        ..default()
                    },
                    children![
                        label(name, 20.0, Color::WHITE),
                        label(summary, 13.0, HINT_COLOR),
                    ],
                ),
            ],
        ))
        .id()
}

/// The art layers of every [`PaddlePreview`].
type PreviewArt<'w, 's> = Query<
    'w,
    's,
    (&'static mut ImageNode, &'static mut Visibility),
    (With<PaddlePreviewArt>, Without<PaddlePreview>),
>;

/// Highlight this player's picked paddle shape and skin cards, and draw every [`PaddlePreview`]
/// in their colour, with their picks.
pub(super) fn update_paddle_cards(
    players: Query<(
        &Player,
        Option<&PlayerPaddleShape>,
        Option<&PlayerPaddleSkin>,
    )>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    assets: Res<AssetServer>,
    mut shape_cards: Query<(&PaddleShapeCard, &mut BorderColor), Without<PaddleSkinCard>>,
    mut skin_cards: Query<(&PaddleSkinCard, &mut BorderColor), Without<PaddleShapeCard>>,
    mut previews: Query<(&mut PaddlePreview, &mut ImageNode, &Children)>,
    mut art: PreviewArt,
) {
    let you = local_peer_id(&clients);
    let local = you.and_then(|you| players.iter().find(|(player, ..)| player.id == you));
    let picked_shape = local
        .and_then(|(_, shape, _)| shape.map(|shape| shape.0))
        .unwrap_or_default();
    let picked_skin = local
        .and_then(|(_, _, skin)| skin.map(|skin| skin.0))
        .unwrap_or_default();
    let tint = local.map_or(Color::WHITE, |(player, ..)| player_color(player.color));

    let highlight =
        |picked: bool| BorderColor::all(if picked { Color::WHITE } else { Color::NONE });
    for (PaddleShapeCard(shape), mut border) in &mut shape_cards {
        border.set_if_neq(highlight(*shape == picked_shape));
    }
    for (PaddleSkinCard(skin), mut border) in &mut skin_cards {
        border.set_if_neq(highlight(*skin == picked_skin));
    }

    for (mut preview, mut image, children) in &mut previews {
        if image.color != tint {
            image.color = tint;
        }
        let shape = preview.shape.unwrap_or(picked_shape);
        let skin = preview.skin.unwrap_or(picked_skin);
        if preview.shown == Some((shape, skin)) {
            continue;
        }
        preview.shown = Some((shape, skin));
        image.image = assets.load(skin.color_layer(shape));
        for child in children.iter() {
            let Ok((mut art_image, mut visibility)) = art.get_mut(child) else {
                continue;
            };
            match skin.art(shape) {
                Some(path) => {
                    art_image.image = assets.load(path);
                    *visibility = Visibility::Inherited;
                }
                None => *visibility = Visibility::Hidden,
            }
        }
    }
}
