//! A label for each player in Pong Royale, beside the arena, saying which side is theirs and how
//! many lives they have left.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::ViewerSide;
use crate::config::display::VIEW_WIDTH;
use crate::minigames::pong_royale::arena::Side;
use crate::minigames::pong_royale::config::ARENA_HALF;
use crate::minigames::pong_royale::paddles::{Lives, Paddle};
use crate::minigames::pong_royale::{PHASE, RoyaleInput};
use crate::minigames::tabletop::{Pinned, pinned, to_world};
use crate::players::player_color;

/// A label for a player who's out.
const OUT_COLOR: Color = Color::srgb(0.45, 0.45, 0.5);
const LABEL_BACKGROUND: Color = Color::srgba(0.07, 0.05, 0.14, 0.72);
const LABEL_FONT_SIZE: f32 = 20.0;

/// Labels are over the space either side of the arena, in world units.
const LABEL_X: f32 = (ARENA_HALF + VIEW_WIDTH / 2.0) / 2.0 + 6.0;
const LABEL_END_Y: f32 = ARENA_HALF - 30.0;

/// The label for whoever plays `side`, made when their paddle first arrives and kept after they
/// go out. Holds their name, since their paddle goes when they do.
#[derive(Component, Debug)]
pub(super) struct SideLabel {
    pub(super) side: Side,
    name: String,
    pub(super) color: u8,
}

/// Shows the labels.
pub(super) struct LabelsPlugin;

impl Plugin for LabelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(add_label);
        app.add_systems(Update, update_labels.run_if(in_state(PHASE)));
    }
}

/// Where `side`'s label goes: the left and right players' beside their own side, the bottom
/// player's low on the right and the top player's high on the left.
fn label_position(side: Side) -> Vec2 {
    match side {
        Side::Left => Vec2::new(-LABEL_X, 0.0),
        Side::Right => Vec2::new(LABEL_X, 0.0),
        Side::Bottom => Vec2::new(LABEL_X, -LABEL_END_Y),
        Side::Top => Vec2::new(-LABEL_X, LABEL_END_Y),
    }
}

/// Where `side`'s label goes in 3D world space when `viewer` sits at the bottom of the screen.
fn label_world_position(side: Side, viewer: Side) -> Vec3 {
    let screen_side = side.seen_from(viewer);
    let turn = Quat::from_rotation_y(viewer.viewer_yaw());
    turn * to_world(label_position(screen_side), 0.0)
}

/// What `side`'s label says: an arrow to their side and their name (and "you" for this player),
/// then a heart for each life left, or that they're out.
fn label_text(side: Side, name: &str, you: bool, lives: Option<u32>) -> String {
    let you = if you { " (you)" } else { "" };
    let lives = match lives {
        Some(lives) => "♥".repeat(lives as usize),
        None => "out".into(),
    };
    format!("{} {name}{you}\n{lives}", side.arrow())
}

/// Label a new paddle's side, unless it has a label already.
fn add_label(
    trigger: On<Add<Paddle>>,
    viewer: Option<Res<ViewerSide>>,
    paddles: Query<&Paddle>,
    labels: Query<&SideLabel>,
    mut commands: Commands,
) {
    let Ok(paddle) = paddles.get(trigger.entity) else {
        return;
    };
    if labels.iter().any(|label| label.side == paddle.side) {
        return;
    }
    let viewer = viewer.map_or(Side::Bottom, |viewer| viewer.0);
    commands
        .spawn(pinned(PHASE, label_world_position(paddle.side, viewer)))
        .with_child((
            SideLabel {
                side: paddle.side,
                name: paddle.name.clone(),
                color: paddle.color,
            },
            Text::default(),
            TextFont::from_font_size(LABEL_FONT_SIZE),
            TextLayout::justify(Justify::Center),
            TextColor(player_color(paddle.color)),
            Node {
                padding: UiRect::axes(px(12), px(6)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(LABEL_BACKGROUND),
            Pickable::IGNORE,
        ));
}

/// Keep each player's label up to date: their lives, screen-relative position and arrow, or that
/// they're out once their paddle has gone.
pub(super) fn update_labels(
    viewer: Option<Res<ViewerSide>>,
    paddles: Query<(&Paddle, &Lives, Has<InputMarker<RoyaleInput>>)>,
    mut pins: Query<&mut Pinned>,
    mut labels: Query<(&SideLabel, &ChildOf, &mut Text, &mut TextColor)>,
) {
    let viewer = viewer.map_or(Side::Bottom, |viewer| viewer.0);
    for (label, parent, mut text, mut color) in &mut labels {
        let screen_side = label.side.seen_from(viewer);
        if let Ok(mut pin) = pins.get_mut(parent.parent()) {
            pin.set_if_neq(Pinned {
                at: label_world_position(label.side, viewer),
            });
        }
        let playing = paddles
            .iter()
            .find(|(paddle, _, _)| paddle.side == label.side);
        let you = playing.is_some_and(|(_, _, you)| you);
        let lives = playing.map(|(_, lives, _)| lives.0);
        text.set_if_neq(Text::new(label_text(screen_side, &label.name, you, lives)));
        let shade = if lives.is_some() {
            player_color(label.color)
        } else {
            OUT_COLOR
        };
        color.set_if_neq(TextColor(shade));
    }
}

#[cfg(test)]
mod tests {
    use super::{label_position, label_text, label_world_position};
    use crate::minigames::pong_royale::arena::Side;
    use crate::minigames::pong_royale::visuals::camera_at_rest;
    use crate::minigames::tabletop::to_world;

    #[test]
    fn a_label_points_to_its_side_and_shows_lives_or_out() {
        assert_eq!(label_text(Side::Top, "Ada", false, Some(3)), "↑ Ada\n♥♥♥");
        assert_eq!(label_text(Side::Left, "Bo", true, Some(1)), "← Bo (you)\n♥");
        assert_eq!(label_text(Side::Right, "Cy", false, None), "→ Cy\nout");
    }

    #[test]
    fn rotated_labels_project_identically_to_default_view() {
        let default_inv = camera_at_rest(Side::Bottom).to_matrix().inverse();
        for viewer in Side::ALL {
            assert_eq!(viewer.seen_from(viewer).arrow(), "↓");
            let viewer_inv = camera_at_rest(viewer).to_matrix().inverse();
            for side in Side::ALL {
                let screen_side = side.seen_from(viewer);
                let expected =
                    default_inv.transform_point3(to_world(label_position(screen_side), 0.0));
                let actual = viewer_inv.transform_point3(label_world_position(side, viewer));
                assert!(
                    actual.distance(expected) < 1e-4,
                    "viewer={viewer:?} side={side:?}: actual={actual} expected={expected}"
                );
            }
        }
    }
}
