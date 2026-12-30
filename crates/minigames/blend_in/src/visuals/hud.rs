//! Blend In's HUD: the clock and the goal at the top, everyone's points on the left, this player's
//! errand at the bottom, who caught whom, "YOU" over their own figure, and a name over whoever isn't
//! a secret any more.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};

use super::figures::FigureVisual;
use crate::PHASE;
use crate::blend_input::{BlendInput, IsOwn};
use crate::config::FIGURE_HEIGHT;
use crate::errands::Errand;
use crate::figure::{Figure, Revealed, Unmasked};
use crate::round::{RoundGoal, Scoreboard, clock};
use crate::square::Stop;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::hud::{
    HUD_BOTTOM_SAFE, HUD_EDGE_MARGIN, HUD_PANEL_BG, HUD_PANEL_RADIUS, hud_panel_node, hud_text,
};
use smocka_shared::ui::scale::{WorldLabelPlacement, place_world_label};

const TAG_BACKGROUND: Color = Color::srgba(0.06, 0.07, 0.13, 0.66);
const LATE_COLOR: Color = Color::srgb(1.0, 0.42, 0.36);
const SOFT_COLOR: Color = Color::srgb(0.80, 0.85, 1.0);
const LOCAL_COLOR: Color = Color::srgb(0.86, 0.82, 0.74);
const TRACK_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.16);
const PROGRESS_COLOR: Color = Color::srgb(1.0, 0.84, 0.36);

/// The clock turns red with this many seconds left.
const LATE_SECONDS: u32 = 15;
/// How far above the ground a tag's lower edge is, in metres, and the space it's centred in, in
/// pixels.
const TAG_HEIGHT: f32 = FIGURE_HEIGHT + 0.30;
const TAG_WIDTH: f32 = 200.0;
/// How much higher the tag of someone who was knocked over is, in metres: whoever did it stands right
/// there, with a tag of their own.
const KNOCKED_OVER_LIFT: f32 = 0.62;
/// About how tall a tag is, in pixels.
const TAG_TALL: f32 = 24.0;
/// How wide the bar on the errand card is, in pixels.
const BAR_WIDTH: f32 = 300.0;
/// How long who caught whom is up, in seconds, and how long it takes to pop up.
const NEWS_LASTS: f32 = 3.0;
const NEWS_POPS_UP: f32 = 0.16;

#[derive(Component)]
struct ClockText;

#[derive(Component)]
struct GoalText;

/// Everyone's points.
#[derive(Component)]
struct ScorePanel;

/// This player's errand, or why they have none now.
#[derive(Component)]
struct ErrandText;

/// The bar on the errand card, and how much of it is full.
#[derive(Component)]
struct ErrandBar;

#[derive(Component)]
struct ErrandProgress;

/// Who caught whom, this many seconds ago. There's one at a time.
#[derive(Component)]
struct News {
    age: f32,
}

/// What's written over the figure `over`, this much higher than usual in metres.
#[derive(Component)]
struct Tag {
    over: Entity,
    lift: f32,
}

/// On a figure that has a [`Tag`]: what's on it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Tagged {
    You,
    Name,
}

/// Shows the HUD.
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(
            Update,
            (
                update_clock,
                update_scores,
                update_errand,
                attach_tags,
                age_news,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_observer(tell_who_was_knocked_over);
        app.add_systems(
            PostUpdate,
            move_tags
                .after(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_hud(mut commands: Commands) {
    // Rows across the screen with something in the middle.
    let across = || Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        justify_content: JustifyContent::Center,
        ..default()
    };
    commands.spawn((
        Node {
            top: px(14),
            ..across()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            Node {
                column_gap: px(18),
                align_items: AlignItems::Center,
                padding: UiRect::axes(px(18), px(7)),
                border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                ..default()
            },
            BackgroundColor(HUD_PANEL_BG),
            Pickable::IGNORE,
            children![
                (ClockText, hud_text("", 24.0, Color::WHITE)),
                (GoalText, hud_text("", 18.0, SOFT_COLOR)),
            ],
        )],
    ));
    commands.spawn((
        ScorePanel,
        Node {
            position_type: PositionType::Absolute,
            left: px(HUD_EDGE_MARGIN),
            top: px(14),
            row_gap: px(4),
            ..hud_panel_node(14.0, 9.0)
        },
        BackgroundColor(HUD_PANEL_BG),
        Visibility::Hidden,
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        Node {
            bottom: px(HUD_BOTTOM_SAFE - 28.0),
            ..across()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            Node {
                align_items: AlignItems::Center,
                row_gap: px(6),
                ..hud_panel_node(20.0, 9.0)
            },
            BackgroundColor(HUD_PANEL_BG),
            Pickable::IGNORE,
            children![
                (ErrandText, hud_text("", 20.0, Color::WHITE)),
                (
                    ErrandBar,
                    Node {
                        width: px(BAR_WIDTH),
                        height: px(7),
                        border_radius: BorderRadius::all(px(3.5)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(TRACK_COLOR),
                    Pickable::IGNORE,
                    children![(
                        ErrandProgress,
                        Node {
                            width: percent(0),
                            height: percent(100),
                            ..default()
                        },
                        BackgroundColor(PROGRESS_COLOR),
                        Pickable::IGNORE,
                    )],
                ),
            ],
        )],
    ));
}

/// Show the time left, and what it takes to win.
fn update_clock(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    round: Option<Single<(&StartTick, &RoundGoal)>>,
    time_text: Single<(&mut Text, &mut TextColor), With<ClockText>>,
    goal_text: Single<&mut Text, (With<GoalText>, Without<ClockText>)>,
) {
    let Some(round) = round else {
        return;
    };
    let (start, goal) = *round;
    let left = goal.seconds_left(*start, timeline.tick(), fixed.timestep());
    let (mut text, mut color) = time_text.into_inner();
    text.set_if_neq(Text::new(clock(left)));
    color.set_if_neq(TextColor(if left <= LATE_SECONDS {
        LATE_COLOR
    } else {
        Color::WHITE
    }));
    goal_text
        .into_inner()
        .set_if_neq(Text::new(format!("First to {}", goal.points_to_win)));
}

/// Show everyone's points, the best first.
fn update_scores(
    boards: Query<&Scoreboard, Changed<Scoreboard>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    panel: Single<(Entity, &mut Visibility), With<ScorePanel>>,
    mut commands: Commands,
) {
    let Some(board) = boards.iter().next() else {
        return;
    };
    let local = local_peer_id(&local_client);
    let (panel, mut visibility) = panel.into_inner();
    visibility.set_if_neq(if board.0.is_empty() {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    });
    commands
        .entity(panel)
        .despawn_children()
        .with_children(|rows| {
            for entry in board.ranked() {
                let own = Some(entry.known.player) == local;
                let size = if own { 19.0 } else { 17.0 };
                rows.spawn((
                    Node {
                        column_gap: px(10),
                        min_width: px(150),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    Pickable::IGNORE,
                    children![
                        hud_text(
                            entry.known.name.clone(),
                            size,
                            player_color(entry.known.color)
                        ),
                        hud_text(entry.points.to_string(), size, Color::WHITE),
                    ],
                ));
            }
        });
}

/// What the card at the bottom says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    Errand(Stop),
    /// They were caught, and will be back.
    Out,
    /// They joined after the start.
    Watching,
    /// The round is over.
    Over,
}

impl Card {
    const fn text(self) -> &'static str {
        match self {
            Self::Errand(stop) => stop.errand(),
            Self::Out => "You were caught! Coming back as someone else…",
            Self::Watching => "Watching this round",
            Self::Over => "So that's who they were!",
        }
    }
}

/// Show what this player has to do now, and how far along they are.
#[allow(clippy::too_many_arguments)]
fn update_errand(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    boards: Query<&Scoreboard>,
    errands: Query<&Errand>,
    own: Query<(), (IsOwn, With<Figure>)>,
    revealed: Query<(), With<Revealed>>,
    text: Single<&mut Text, With<ErrandText>>,
    bar: Single<&mut Node, With<ErrandBar>>,
    progress: Single<&mut Node, (With<ErrandProgress>, Without<ErrandBar>)>,
) {
    // Nothing to say until the round has arrived.
    let Some(board) = boards.iter().next() else {
        return;
    };
    let local = local_peer_id(&local_client);
    // The host has everyone's errands. This player is only to see their own.
    let errand = errands.iter().find(|errand| Some(errand.player) == local);
    let plays = local.is_some_and(|local| board.entry(local).is_some());
    let card = match errand {
        _ if !revealed.is_empty() => Card::Over,
        _ if !plays => Card::Watching,
        Some(errand) if !own.is_empty() => Card::Errand(errand.stop),
        _ => Card::Out,
    };
    text.into_inner().set_if_neq(Text::new(card.text()));
    let has_errand = matches!(card, Card::Errand(_));
    let display = if has_errand {
        Display::Flex
    } else {
        Display::None
    };
    let mut bar = bar.into_inner();
    if bar.display != display {
        bar.display = display;
    }
    let done = errand.filter(|_| has_errand).map_or(0.0, |errand| {
        errand.progress(timeline.tick(), fixed.timestep())
    });
    let width = percent(done.clamp(0.0, 1.0) * 100.0);
    let mut progress = progress.into_inner();
    if progress.width != width {
        progress.width = width;
    }
}

/// Tell everyone who knocked over whom, under the clock.
fn tell_who_was_knocked_over(
    trigger: On<Add<Unmasked>>,
    figures: Query<&Unmasked>,
    shown: Query<Entity, With<News>>,
    mut commands: Commands,
) {
    let Ok(unmasked) = figures.get(trigger.entity) else {
        return;
    };
    for entity in &shown {
        commands.entity(entity).despawn();
    }
    commands.spawn((
        News { age: 0.0 },
        Node {
            position_type: PositionType::Absolute,
            top: px(66),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        UiTransform::from_scale(Vec2::ZERO),
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            Node {
                padding: UiRect::axes(px(18), px(7)),
                border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                ..default()
            },
            BackgroundColor(HUD_PANEL_BG),
            Pickable::IGNORE,
            Children::spawn(SpawnIter(
                news(unmasked)
                    .into_iter()
                    .map(|(words, color)| hud_text(words, 24.0, color))
            )),
        )],
    ));
}

/// Who knocked over whom, in words and their colours.
fn news(unmasked: &Unmasked) -> Vec<(String, Color)> {
    let by = (unmasked.by.name.clone(), player_color(unmasked.by.color));
    match &unmasked.was {
        Some(was) => vec![
            by,
            (" caught ".into(), Color::WHITE),
            (was.name.clone(), player_color(was.color)),
            ("!".into(), Color::WHITE),
        ],
        None => vec![by, (" knocked over a local!".into(), Color::WHITE)],
    }
}

/// Pop the news up, and take it away when it's old.
fn age_news(
    time: Res<Time<Real>>,
    mut news: Query<(Entity, &mut News, &mut UiTransform)>,
    mut commands: Commands,
) {
    for (entity, mut news, mut transform) in &mut news {
        news.age += time.delta_secs();
        if news.age >= NEWS_LASTS {
            commands.entity(entity).despawn();
            continue;
        }
        let up = (news.age / NEWS_POPS_UP).min(1.0);
        let over = 0.18 * (up * std::f32::consts::PI).sin();
        transform.set_if_neq(UiTransform::from_scale(Vec2::splat(up + over)));
    }
}

type Drawn<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Unmasked>,
        Option<&'static Revealed>,
        Has<InputMarker<BlendInput>>,
        Option<&'static Tagged>,
    ),
    With<FigureVisual>,
>;

/// Put "YOU" over this player's own figure, and names over those who aren't a secret any more.
fn attach_tags(figures: Drawn, tags: Query<(Entity, &Tag)>, mut commands: Commands) {
    for (figure, unmasked, revealed, own, tagged) in &figures {
        let (what, text, color) = if let Some(unmasked) = unmasked {
            match &unmasked.was {
                Some(was) => (Tagged::Name, was.name.as_str(), player_color(was.color)),
                None => (Tagged::Name, "just a local", LOCAL_COLOR),
            }
        } else if let Some(Revealed(known)) = revealed {
            let color = player_color(known.color);
            (Tagged::Name, known.name.as_str(), color)
        } else if own {
            (Tagged::You, "YOU", Color::WHITE)
        } else {
            continue;
        };
        if tagged == Some(&what) {
            continue;
        }
        for (tag, _) in tags.iter().filter(|(_, tag)| tag.over == figure) {
            commands.entity(tag).despawn();
        }
        commands.entity(figure).insert(what);
        commands.spawn((
            Tag {
                over: figure,
                lift: if unmasked.is_some() {
                    KNOCKED_OVER_LIFT
                } else {
                    0.0
                },
            },
            Node {
                position_type: PositionType::Absolute,
                width: px(TAG_WIDTH),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
            DespawnOnExit(PHASE),
            children![(
                Node {
                    padding: UiRect::axes(px(7), px(2)),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(TAG_BACKGROUND),
                Pickable::IGNORE,
                children![hud_text(text, 15.0, color)],
            )],
        ));
    }
}

/// Keep each tag over whoever it's for, and take it away with them.
fn move_tags(
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    ui_scale: Res<UiScale>,
    tagged: Query<&GlobalTransform, With<Tagged>>,
    mut tags: Query<(Entity, &Tag, &mut Node, &mut Visibility)>,
    mut commands: Commands,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, camera_transform) = *camera;
    for (entity, tag, mut node, mut visibility) in &mut tags {
        let Ok(figure) = tagged.get(tag.over) else {
            commands.entity(entity).despawn();
            continue;
        };
        place_world_label(
            camera,
            camera_transform,
            &ui_scale,
            WorldLabelPlacement {
                world_pos: figure.translation() + Vec3::Y * (TAG_HEIGHT + tag.lift),
                offset: Vec2::new(-TAG_WIDTH * 0.5, -TAG_TALL),
                max_distance: None,
            },
            &mut node,
            &mut visibility,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;
    use lightyear::prelude::PeerId;

    use super::news;
    use crate::figure::{Known, Unmasked};

    #[test]
    fn everyone_is_told_who_did_it() {
        let known = |name: &str| Known {
            player: PeerId::Netcode(1),
            name: name.into(),
            color: 0,
        };
        let mut unmasked = Unmasked {
            was: Some(known("Bo")),
            by: known("Ada"),
            way: Vec2::X,
        };
        let words = |unmasked: &Unmasked| -> String {
            let words = news(unmasked).into_iter().map(|(words, _)| words);
            words.collect()
        };
        assert_eq!(words(&unmasked), "Ada caught Bo!");
        unmasked.was = None;
        assert_eq!(words(&unmasked), "Ada knocked over a local!");
    }
}
