//! Pong's HUD: both players' names and goals along the top of the screen.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use crate::minigames::two_player_pong::config::SCORE_FONT_SIZE;
use crate::minigames::two_player_pong::paddles::{Paddle, Side};
use crate::minigames::two_player_pong::score::PongScore;
use crate::minigames::two_player_pong::{PHASE, PongInput};
use crate::players::{local_peer_id, player_color};
use crate::tournament::Tournament;

const NAME_FONT_SIZE: f32 = 20.0;
const TOP_MARGIN: f32 = 12.0;
const HALF_BACKGROUND: Color = Color::srgba(0.05, 0.07, 0.15, 0.72);

/// Local text showing one side's score.
#[derive(Component)]
struct ScoreText(Side);

/// Local text showing who is playing on one side of the arena.
#[derive(Component)]
struct PlayerNameText(Side);

/// Shows the HUD.
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_scoreboard);
        app.add_systems(
            Update,
            (update_score_text, update_name_text).run_if(in_state(PHASE)),
        );
    }
}

/// Two halves that meet in the middle of the screen, however long the names are: each side's name
/// and then its score towards the middle.
fn spawn_scoreboard(mut commands: Commands) {
    commands
        .spawn((
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                top: px(TOP_MARGIN),
                width: percent(100),
                column_gap: px(10),
                ..default()
            },
        ))
        .with_children(|bar| {
            for side in [Side::Left, Side::Right] {
                let (direction, justify) = match side {
                    Side::Left => (FlexDirection::Row, JustifyContent::FlexEnd),
                    Side::Right => (FlexDirection::RowReverse, JustifyContent::FlexStart),
                };
                bar.spawn((
                    Pickable::IGNORE,
                    Node {
                        // The same width for both, whatever is in them.
                        flex_basis: px(0),
                        flex_grow: 1.0,
                        justify_content: match side {
                            Side::Left => JustifyContent::FlexEnd,
                            Side::Right => JustifyContent::FlexStart,
                        },
                        ..default()
                    },
                    children![(
                        Pickable::IGNORE,
                        Node {
                            flex_direction: direction,
                            justify_content: justify,
                            align_items: AlignItems::Center,
                            column_gap: px(16),
                            padding: UiRect::axes(px(16), px(3)),
                            border_radius: BorderRadius::all(px(8)),
                            ..default()
                        },
                        BackgroundColor(HALF_BACKGROUND),
                        children![
                            (
                                PlayerNameText(side),
                                Pickable::IGNORE,
                                Text::default(),
                                TextFont::from_font_size(NAME_FONT_SIZE),
                                // Takes the colour of this side's player once their paddle has
                                // arrived.
                                TextColor(Color::WHITE),
                            ),
                            (
                                ScoreText(side),
                                Pickable::IGNORE,
                                Text::new("0"),
                                TextFont::from_font_size(SCORE_FONT_SIZE),
                                TextColor(Color::WHITE),
                            ),
                        ],
                    )],
                ));
            }
        });
}

/// Show the latest [`PongScore`], each side in its player's colour.
fn update_score_text(
    score: Single<&PongScore>,
    paddles: Query<&Paddle>,
    mut texts: Query<(&ScoreText, &mut Text, &mut TextColor)>,
) {
    for (ScoreText(side), mut text, mut color) in &mut texts {
        text.set_if_neq(Text::new(score.of(*side).to_string()));
        if let Some(paddle) = paddles.iter().find(|paddle| paddle.side == *side) {
            color.set_if_neq(TextColor(player_color(paddle.color)));
        }
    }
}

/// What one side's player name label shows: their name, plus `" (you)"` on this player's side, or
/// `" (your bet)"` on the side of the player they bet on to win this match of a [`Tournament`].
fn player_name_label(name: &str, you: bool, your_bet: bool) -> String {
    if you {
        format!("{name} (you)")
    } else if your_bet {
        format!("{name} (your bet)")
    } else {
        name.to_string()
    }
}

/// Show each side's player name in their colour once their paddle has arrived.
fn update_name_text(
    paddles: Query<(&Paddle, Has<InputMarker<PongInput>>)>,
    tournament: Option<Single<&Tournament>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut texts: Query<(&PlayerNameText, &mut Text, &mut TextColor)>,
) {
    let bet = tournament
        .zip(local_peer_id(&clients))
        .and_then(|(tournament, you)| tournament.bets.pick(you));
    for (PlayerNameText(side), mut text, mut color) in &mut texts {
        if let Some((paddle, you)) = paddles.iter().find(|(paddle, _)| paddle.side == *side) {
            let shown = player_name_label(&paddle.name, you, bet == Some(paddle.owner));
            text.set_if_neq(Text::new(shown));
            color.set_if_neq(TextColor(player_color(paddle.color)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::player_name_label;

    #[test]
    fn player_name_marks_the_local_side_and_the_one_you_bet_on() {
        assert_eq!(player_name_label("Ada", true, false), "Ada (you)");
        assert_eq!(player_name_label("Bo", false, false), "Bo");
        assert_eq!(player_name_label("Cy", false, true), "Cy (your bet)");
    }
}
