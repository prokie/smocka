//! A label for each active player in Pong Royale, pinned radially outside their goal edge on the
//! polygon, showing their name and how many lives they have left. When a player is knocked out and
//! their side is removed, their label goes away with it.

use bevy::prelude::*;
use lightyear::prelude::PeerId;
use lightyear::prelude::input::native::InputMarker;

use crate::minigames::pong_royale::arena::ArenaLayout;
use crate::minigames::pong_royale::paddles::{Lives, Paddle};
use crate::minigames::pong_royale::play::ArenaState;
use crate::minigames::pong_royale::{PHASE, RoyaleInput};
use crate::minigames::tabletop::{Pinned, pinned, to_world};
use crate::players::player_color;

const LABEL_BACKGROUND: Color = Color::srgba(0.07, 0.05, 0.14, 0.72);
const LABEL_FONT_SIZE: f32 = 17.0;
/// How far outside each goal line (in world units) the player's label sits.
const LABEL_OUTSET: f32 = 22.0;

/// The label for an active player, keyed by their [`PeerId`].
#[derive(Component, Debug)]
pub(super) struct PlayerLabel {
    owner: PeerId,
    name: String,
    color: u8,
}

/// Shows the radial player labels.
pub(super) struct LabelsPlugin;

impl Plugin for LabelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(add_label);
        app.add_systems(Update, update_labels.run_if(in_state(PHASE)));
    }
}

/// Where `seat`'s label sits in 3D world space: radially outside their goal line.
fn label_world_position(layout: ArenaLayout, seat: u8) -> Vec3 {
    to_world(
        layout.seat_normal(seat) * (layout.apothem() + LABEL_OUTSET),
        0.0,
    )
}

/// What a player's label says: their name (with "(you)" for the local player) and a heart per life.
fn label_text(name: &str, you: bool, lives: u32) -> String {
    let you = if you { " (you)" } else { "" };
    let hearts = "♥".repeat(lives as usize);
    format!("{name}{you}\n{hearts}")
}

/// Spawn a radial label for a newly arrived paddle, unless one for that owner already exists.
fn add_label(
    trigger: On<Add<Paddle>>,
    arena: Option<Single<&ArenaState>>,
    paddles: Query<&Paddle>,
    labels: Query<&PlayerLabel>,
    mut commands: Commands,
) {
    let Ok(paddle) = paddles.get(trigger.entity) else {
        return;
    };
    if labels.iter().any(|label| label.owner == paddle.owner) {
        return;
    }
    let layout = arena.map_or_else(|| ArenaLayout::for_players(4), |arena| arena.layout());
    commands
        .spawn(pinned(PHASE, label_world_position(layout, paddle.seat)))
        .with_child((
            PlayerLabel {
                owner: paddle.owner,
                name: paddle.name.clone(),
                color: paddle.color,
            },
            Text::default(),
            TextFont::from_font_size(LABEL_FONT_SIZE),
            TextLayout::justify(Justify::Center),
            TextColor(player_color(paddle.color)),
            Node {
                padding: UiRect::axes(px(10), px(4)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(LABEL_BACKGROUND),
            Pickable::IGNORE,
        ));
}

/// Keep every active player's label pinned outside their current seat and updated with their lives.
/// Despawn labels whose players have been eliminated or left.
pub(super) fn update_labels(
    arena: Option<Single<&ArenaState>>,
    paddles: Query<(&Paddle, &Lives, Has<InputMarker<RoyaleInput>>)>,
    mut pins: Query<&mut Pinned>,
    mut labels: Query<(&PlayerLabel, &ChildOf, &mut Text, &mut TextColor)>,
    mut commands: Commands,
) {
    let Some(arena) = arena else {
        return;
    };
    let layout = arena.layout();
    for (label, parent, mut text, mut color) in &mut labels {
        let Some((paddle, lives, you)) = paddles
            .iter()
            .find(|(paddle, _, _)| paddle.owner == label.owner)
        else {
            commands.entity(parent.parent()).despawn();
            continue;
        };
        if let Ok(mut pin) = pins.get_mut(parent.parent()) {
            pin.set_if_neq(Pinned {
                at: label_world_position(layout, paddle.seat),
            });
        }
        text.set_if_neq(Text::new(label_text(&label.name, you, lives.0)));
        color.set_if_neq(TextColor(player_color(label.color)));
    }
}

#[cfg(test)]
mod tests {
    use super::{label_text, label_world_position};
    use crate::minigames::pong_royale::arena::ArenaLayout;
    use crate::minigames::pong_royale::config::{MAX_PLAYERS, MIN_PLAYERS};
    use crate::minigames::pong_royale::visuals::{VIEW_HALF_HEIGHT, camera_at_rest};

    #[test]
    fn a_label_shows_name_you_marker_and_lives() {
        assert_eq!(label_text("Ada", false, 3), "Ada\n♥♥♥");
        assert_eq!(label_text("Bo", true, 1), "Bo (you)\n♥");
    }

    #[test]
    fn every_radial_label_stays_inside_the_camera_frustum() {
        let aspect = 16.0 / 9.0;
        for players in MIN_PLAYERS as u8..=MAX_PLAYERS as u8 {
            let layout = ArenaLayout::for_players(players);
            let half_height = VIEW_HALF_HEIGHT * layout.camera_zoom();
            let half_width = half_height * aspect;
            for viewer_seat in 0..players {
                let cam_inv = camera_at_rest(layout.viewer_yaw(viewer_seat))
                    .to_matrix()
                    .inverse();
                for seat in 0..players {
                    let p = cam_inv.transform_point3(label_world_position(layout, seat));
                    assert!(p.z < 0.0, "{players}p viewer={viewer_seat} seat={seat}");
                    let (x, y) = (p.x / -p.z, p.y / -p.z);
                    assert!(
                        y.abs() < half_height,
                        "{players}p viewer={viewer_seat} seat={seat}: y={y} >= {half_height}"
                    );
                    assert!(
                        x.abs() < half_width,
                        "{players}p viewer={viewer_seat} seat={seat}: x={x} >= {half_width}"
                    );
                }
            }
        }
    }
}
