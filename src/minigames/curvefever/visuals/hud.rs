//! Curve Fever's top bar with the round and everyone's points, and the banner between rounds.

use bevy::prelude::*;

use crate::minigames::curvefever::PHASE;
use crate::minigames::curvefever::round::CurveFeverBoard;
use crate::players::player_color;

const ROUND_HUD_FONT_SIZE: f32 = 18.0;
const SCORE_HUD_FONT_SIZE: f32 = 17.0;
const ROUND_NOTE_FONT_SIZE: f32 = 34.0;
/// Between the top bar and the arena's far wall.
const ROUND_NOTE_TOP_MARGIN: f32 = 36.0;
const ROUND_NOTE_COLOR: Color = Color::srgba(1.0, 0.9, 0.38, 0.98);

#[derive(Component)]
struct RoundHud;

#[derive(Component)]
struct ScoreStrip;

#[derive(Component)]
struct RoundBanner;

/// Cached scoreboard signature so we only rebuild the top score strip when scores change.
#[derive(Resource, Default)]
struct ShownScores(Vec<(String, u8, u32)>);

/// Shows the top bar and the banner.
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ShownScores>();
        });
        app.add_systems(Update, update_hud.run_if(in_state(PHASE)));
    }
}

fn spawn_hud(mut commands: Commands) {
    commands.insert_resource(ShownScores::default());
    // Above the arena's far wall.
    commands
        .spawn((
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                top: px(6.0),
                left: px(16.0),
                right: px(16.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(16.0),
                ..default()
            },
        ))
        .with_children(|bar| {
            bar.spawn((
                RoundHud,
                Pickable::IGNORE,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(ROUND_HUD_FONT_SIZE),
                    ..default()
                },
                TextColor(Color::srgba(0.86, 0.9, 0.98, 0.92)),
            ));
            bar.spawn((
                ScoreStrip,
                Pickable::IGNORE,
                Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(16.0),
                    ..default()
                },
            ));
        });

    commands.spawn((
        RoundBanner,
        DespawnOnExit(PHASE),
        Pickable::IGNORE,
        Visibility::Hidden,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(ROUND_NOTE_FONT_SIZE),
            ..default()
        },
        TextColor(ROUND_NOTE_COLOR),
        Node {
            position_type: PositionType::Absolute,
            top: px(ROUND_NOTE_TOP_MARGIN),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
    ));
}

type RoundHudFilter = (With<RoundHud>, Without<RoundBanner>);
type RoundBannerFilter = (With<RoundBanner>, Without<RoundHud>);

fn update_hud(
    board: Option<Single<&CurveFeverBoard>>,
    mut round_text: Single<&mut Text, RoundHudFilter>,
    mut banner: Single<(&mut Text, &mut Visibility), RoundBannerFilter>,
    score_strip: Single<(Entity, Option<&Children>), With<ScoreStrip>>,
    mut shown: ResMut<ShownScores>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };

    let round_label = if board.total_rounds > 1 {
        format!("Round {} / {}", board.round, board.total_rounds)
    } else {
        "Curve Fever".into()
    };
    if round_text.0 != round_label {
        round_text.0 = round_label;
    }

    match &board.round_note {
        Some(note) => {
            if banner.0.0 != *note {
                banner.0.0.clone_from(note);
            }
            banner.1.set_if_neq(Visibility::Inherited);
        }
        None => {
            banner.1.set_if_neq(Visibility::Hidden);
        }
    }

    let mut ordered: Vec<(String, u8, u32)> = board
        .scores
        .iter()
        .map(|s| (s.name.clone(), s.color, s.points))
        .collect();
    ordered.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    if shown.0 != ordered {
        shown.0.clone_from(&ordered);
        let (strip_entity, children) = *score_strip;
        if let Some(children) = children {
            for child in children.iter() {
                commands.entity(child).despawn();
            }
        }
        commands.entity(strip_entity).with_children(|strip| {
            for (name, color_idx, pts) in &ordered {
                let accent = player_color(*color_idx);
                strip.spawn((
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: px(6.0),
                        ..default()
                    },
                    children![
                        (
                            Pickable::IGNORE,
                            Node {
                                width: px(10.0),
                                height: px(10.0),
                                border_radius: BorderRadius::MAX,
                                ..default()
                            },
                            BackgroundColor(accent),
                        ),
                        (
                            Pickable::IGNORE,
                            Text::new(format!("{name} {pts}")),
                            TextFont {
                                font_size: FontSize::Px(SCORE_HUD_FONT_SIZE),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ),
                    ],
                ));
            }
        });
    }
}
