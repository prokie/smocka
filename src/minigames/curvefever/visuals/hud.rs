//! Curve Fever's top bar with the round and everyone's points, the banner between rounds, and the
//! local player's inverted-controls warning border and countdown pill.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, Tick};

use crate::config::network::TICK_RATE;
use crate::minigames::curvefever::config::INVERT_TICKS;
use crate::minigames::curvefever::curve::{CurveAlive, CurveEffects};
use crate::minigames::curvefever::round::CurveFeverBoard;
use crate::minigames::curvefever::{CurveInput, PHASE};
use crate::players::player_color;

const ROUND_HUD_FONT_SIZE: f32 = 18.0;
const SCORE_HUD_FONT_SIZE: f32 = 17.0;
const ROUND_NOTE_FONT_SIZE: f32 = 34.0;
/// Between the top bar and the arena's far wall.
const ROUND_NOTE_TOP_MARGIN: f32 = 36.0;
const ROUND_NOTE_COLOR: Color = Color::srgba(1.0, 0.9, 0.38, 0.98);

const INVERT_BANNER_TOP_MARGIN: f32 = 40.0;
const INVERT_BANNER_FONT_SIZE: f32 = 22.0;
const INVERT_BANNER_BG: Color = Color::srgba(0.28, 0.04, 0.14, 0.90);
const INVERT_BANNER_BORDER: Color = Color::srgb(1.0, 0.30, 0.55);
const INVERT_BANNER_TEXT_COLOR: Color = Color::srgb(1.0, 0.85, 0.92);
const INVERT_BAR_TRACK: Color = Color::srgba(1.0, 0.30, 0.55, 0.22);
const INVERT_BAR_FILL: Color = Color::srgb(1.0, 0.32, 0.55);

#[derive(Component)]
struct RoundHud;

#[derive(Component)]
struct ScoreStrip;

#[derive(Component)]
struct RoundBanner;

/// Full-screen pulsing magenta border shown in peripheral vision while the local player's
/// controls are flipped.
#[derive(Component)]
struct InvertBorder;

/// Top warning pill shown while the local player's controls are flipped.
#[derive(Component)]
struct InvertBanner;

/// Countdown text inside [`InvertBanner`].
#[derive(Component)]
struct InvertBannerText;

/// Shrinking progress bar inside [`InvertBanner`].
#[derive(Component)]
struct InvertProgressBar;

/// Cached scoreboard signature so we only rebuild the top score strip when scores change.
#[derive(Resource, Default)]
struct ShownScores(Vec<(String, u8, u32)>);

/// Shows the top bar, the round banner, and the local inverted-controls warning.
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ShownScores>();
        });
        app.add_systems(
            Update,
            (update_hud, update_invert_warning).run_if(in_state(PHASE)),
        );
    }
}

/// Remaining seconds of inverted controls on `tick`, or `None` if not inverted.
pub(super) fn invert_remaining_secs(effects: CurveEffects, tick: Tick) -> Option<f32> {
    let until = effects.invert_until?;
    let ticks_left = until - tick;
    (ticks_left > 0).then_some(ticks_left as f32 / TICK_RATE as f32)
}

/// Share of the invert duration left (`0.0..=1.0`) for the countdown progress bar.
fn invert_progress(remaining_secs: f32) -> f32 {
    let full = INVERT_TICKS as f32 / TICK_RATE as f32;
    (remaining_secs / full).clamp(0.0, 1.0)
}

fn spawn_hud(mut commands: Commands) {
    commands.insert_resource(ShownScores::default());

    // Pulsing screen-edge border when controls are flipped.
    commands.spawn((
        InvertBorder,
        DespawnOnExit(PHASE),
        Pickable::IGNORE,
        Visibility::Hidden,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100.0),
            height: percent(100.0),
            border: UiRect::all(px(6.0)),
            ..default()
        },
        BorderColor::all(Color::srgba(1.0, 0.22, 0.48, 0.65)),
    ));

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

    // Warning pill + live countdown bar shown while the local player's controls are flipped.
    commands
        .spawn((
            InvertBanner,
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: px(INVERT_BANNER_TOP_MARGIN),
                width: percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .with_children(|wrap| {
            wrap.spawn((
                Pickable::IGNORE,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Stretch,
                    row_gap: px(5.0),
                    padding: UiRect::axes(px(16.0), px(7.0)),
                    border: UiRect::all(px(2.0)),
                    border_radius: BorderRadius::all(px(10.0)),
                    ..default()
                },
                BackgroundColor(INVERT_BANNER_BG),
                BorderColor::all(INVERT_BANNER_BORDER),
            ))
            .with_children(|pill| {
                pill.spawn((
                    InvertBannerText,
                    Pickable::IGNORE,
                    Text::new(""),
                    TextFont {
                        font_size: FontSize::Px(INVERT_BANNER_FONT_SIZE),
                        ..default()
                    },
                    TextColor(INVERT_BANNER_TEXT_COLOR),
                    TextLayout::justify(Justify::Center),
                ));
                pill.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: percent(100.0),
                        height: px(4.0),
                        border_radius: BorderRadius::all(px(2.0)),
                        ..default()
                    },
                    BackgroundColor(INVERT_BAR_TRACK),
                ))
                .with_children(|track| {
                    track.spawn((
                        InvertProgressBar,
                        Pickable::IGNORE,
                        Node {
                            width: percent(100.0),
                            height: percent(100.0),
                            border_radius: BorderRadius::all(px(2.0)),
                            ..default()
                        },
                        BackgroundColor(INVERT_BAR_FILL),
                    ));
                });
            });
        });
}

type RoundHudFilter = (With<RoundHud>, Without<RoundBanner>);
type RoundBannerFilter = (With<RoundBanner>, Without<RoundHud>);
type InvertBorderFilter = (With<InvertBorder>, Without<InvertBanner>);
type InvertBannerFilter = (With<InvertBanner>, Without<InvertBorder>);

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

/// Show the pulsing border and countdown banner while the local player's alive curve has flipped
/// controls.
#[allow(clippy::too_many_arguments)]
fn update_invert_warning(
    time: Res<Time>,
    timeline: Option<Res<LocalTimeline>>,
    board: Option<Single<&CurveFeverBoard>>,
    own: Query<(&CurveAlive, &CurveEffects), With<InputMarker<CurveInput>>>,
    mut border: Single<(&mut Visibility, &mut BorderColor), InvertBorderFilter>,
    mut banner: Single<&mut Visibility, InvertBannerFilter>,
    mut text: Single<&mut Text, With<InvertBannerText>>,
    mut bar: Single<&mut Node, With<InvertProgressBar>>,
) {
    let tick = timeline.map_or(Tick(0), |timeline| timeline.tick());
    let round_active = board.is_some_and(|board| board.round_note.is_none());
    let remaining = if round_active {
        own.iter()
            .next()
            .filter(|(alive, _)| alive.0)
            .and_then(|(_, effects)| invert_remaining_secs(*effects, tick))
    } else {
        None
    };

    let Some(secs) = remaining else {
        border.0.set_if_neq(Visibility::Hidden);
        banner.set_if_neq(Visibility::Hidden);
        return;
    };

    border.0.set_if_neq(Visibility::Inherited);
    banner.set_if_neq(Visibility::Inherited);
    let pulse = 0.5 + 0.5 * (time.elapsed_secs() * 10.0).sin();
    let alpha = 0.45 + 0.35 * pulse;
    *border.1 = BorderColor::all(Color::srgba(1.0, 0.22, 0.48, alpha));

    let label = format!("⇄ CONTROLS FLIPPED! {secs:.1}s");
    if text.0 != label {
        text.0 = label;
    }
    let width = percent(invert_progress(secs) * 100.0);
    if bar.width != width {
        bar.width = width;
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::input::native::InputMarker;
    use lightyear::prelude::{LocalTimeline, Tick};

    use super::{
        InvertBanner, InvertBannerText, InvertBorder, invert_progress, invert_remaining_secs,
        spawn_hud, update_invert_warning,
    };
    use crate::minigames::curvefever::CurveInput;
    use crate::minigames::curvefever::config::INVERT_TICKS;
    use crate::minigames::curvefever::curve::{CurveAlive, CurveEffects};
    use crate::minigames::curvefever::round::CurveFeverBoard;

    #[test]
    fn invert_remaining_and_progress_track_ticks_cleanly() {
        let mut effects = CurveEffects::default();
        assert_eq!(invert_remaining_secs(effects, Tick(10)), None);
        effects.grant_invert(Tick(10));
        let full = invert_remaining_secs(effects, Tick(10)).unwrap();
        assert!((full - 3.5).abs() < 0.05, "full={full}");
        assert!((invert_progress(full) - 1.0).abs() < 1e-3);
        assert_eq!(
            invert_remaining_secs(effects, Tick(10) + INVERT_TICKS as i32),
            None
        );
    }

    #[test]
    fn invert_warning_shows_while_inverted_and_hides_when_expired_or_dead() {
        let mut world = World::new();
        world.init_resource::<Time>();
        let mut timeline = LocalTimeline::default();
        timeline.apply_delta(100);
        world.insert_resource(timeline);
        world.run_system_once(spawn_hud).unwrap();
        let board = world
            .spawn(CurveFeverBoard {
                round: 1,
                total_rounds: 3,
                scores: Vec::new(),
                round_note: None,
                speed_scale: 1.0,
            })
            .id();
        let curve = world
            .spawn((
                CurveAlive(true),
                CurveEffects::default(),
                InputMarker::<CurveInput>::default(),
            ))
            .id();

        let shown = |world: &mut World| {
            let banner = *world
                .query_filtered::<&Visibility, With<InvertBanner>>()
                .single(world)
                .unwrap();
            let border = *world
                .query_filtered::<&Visibility, With<InvertBorder>>()
                .single(world)
                .unwrap();
            banner == Visibility::Inherited && border == Visibility::Inherited
        };

        // Not inverted yet -> hidden.
        world.run_system_once(update_invert_warning).unwrap();
        assert!(!shown(&mut world));

        // Inverted -> visible with countdown text.
        world
            .get_mut::<CurveEffects>(curve)
            .unwrap()
            .grant_invert(Tick(100));
        world.run_system_once(update_invert_warning).unwrap();
        assert!(shown(&mut world));
        let text = world
            .query_filtered::<&Text, With<InvertBannerText>>()
            .single(&world)
            .unwrap()
            .0
            .clone();
        assert!(text.contains("CONTROLS FLIPPED!"), "got: {text}");

        // Round note pauses warning.
        world.get_mut::<CurveFeverBoard>(board).unwrap().round_note = Some("Round over".into());
        world.run_system_once(update_invert_warning).unwrap();
        assert!(!shown(&mut world));
        world.get_mut::<CurveFeverBoard>(board).unwrap().round_note = None;

        // Dead curve hides warning.
        world.get_mut::<CurveAlive>(curve).unwrap().0 = false;
        world.run_system_once(update_invert_warning).unwrap();
        assert!(!shown(&mut world));
    }
}
