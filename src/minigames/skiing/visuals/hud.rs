//! Skiing's HUD: your place, speed and how far is left, a map of the run with everyone and the
//! avalanche on it, a warning when that's close, how you finished, and names over the others.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, Tick};

use super::{Drawn, FollowSkiers, Own, Run};
use crate::camera::GameplayCamera;
use crate::minigames::outcome::ordinal;
use crate::minigames::skiing::run::{LastCall, RunStatus, running_order, time_label};
use crate::minigames::skiing::skier::Skier;
use crate::minigames::skiing::{PHASE, SkiInput};
use crate::players::player_color;

const MARGIN: f32 = 16.0;
const PLACE_TEXT_SIZE: f32 = 40.0;
const DETAIL_TEXT_SIZE: f32 = 22.0;
const RESULT_TEXT_SIZE: f32 = 40.0;
const LAST_CALL_TEXT_SIZE: f32 = 30.0;
const PANEL_COLOR: Color = Color::srgba(0.05, 0.08, 0.15, 0.55);
const DETAIL_COLOR: Color = Color::srgb(0.86, 0.92, 1.0);

/// The map: a line down the right side of the screen, in screen pixels.
const MAP_HEIGHT: f32 = 340.0;
const MAP_WIDTH: f32 = 8.0;
const MAP_LINE_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.75);
const MAP_AVALANCHE_COLOR: Color = Color::srgb(0.95, 0.30, 0.25);
const OWN_DOT: f32 = 16.0;
const OTHER_DOT: f32 = 12.0;

/// The avalanche is worth a warning this close behind, in metres.
const WARN_FROM: f32 = 36.0;
const WARN_COLOR: Color = Color::srgb(1.0, 0.36, 0.28);
const WARN_TEXT_SIZE: f32 = 28.0;

/// How high above their feet a skier's name is, in metres.
const TAG_HEIGHT: f32 = 2.15;
const TAG_WIDTH: f32 = 160.0;
const TAG_TEXT_SIZE: f32 = 14.0;
/// Names further away than this would only be in the way.
const TAG_REACH: f32 = 110.0;

#[derive(Component)]
struct PlaceText;

#[derive(Component)]
struct DetailText;

/// How you finished, and how long the others have left.
#[derive(Component)]
struct ResultText;

#[derive(Component)]
struct LastCallText;

#[derive(Component)]
struct AvalancheWarning;

#[derive(Component)]
struct RunMap;

/// How much of the map the avalanche has covered.
#[derive(Component)]
struct MapAvalanche;

/// A skier's dot on the map.
#[derive(Component)]
struct MapDot {
    skier: Entity,
    size: f32,
}

/// A skier's name, over them.
#[derive(Component)]
struct NameTag {
    skier: Entity,
}

/// Marker on a skier with a [`MapDot`].
#[derive(Component)]
struct OnMap;

/// Shows the HUD.
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(
            Update,
            (
                add_to_hud,
                show_standing,
                show_result,
                show_last_call,
                warn_of_avalanche,
                update_map,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_with_names
                .after(TransformSystems::Propagate)
                .after(FollowSkiers)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_hud(mut commands: Commands) {
    commands
        .spawn((
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                top: px(MARGIN),
                left: px(MARGIN),
                padding: UiRect::axes(px(14), px(8)),
                border_radius: BorderRadius::all(px(10)),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            BackgroundColor(PANEL_COLOR),
        ))
        .with_children(|panel| {
            panel.spawn((PlaceText, label("", PLACE_TEXT_SIZE, Color::WHITE)));
            panel.spawn((DetailText, label("", DETAIL_TEXT_SIZE, DETAIL_COLOR)));
        });

    let middle = |top: f32| Node {
        position_type: PositionType::Absolute,
        top: percent(top),
        width: percent(100),
        justify_content: JustifyContent::Center,
        ..default()
    };
    commands
        .spawn((DespawnOnExit(PHASE), Pickable::IGNORE, middle(15.0)))
        .with_child((ResultText, label("", RESULT_TEXT_SIZE, Color::WHITE)));
    commands
        .spawn((DespawnOnExit(PHASE), Pickable::IGNORE, middle(23.5)))
        .with_child((LastCallText, label("", LAST_CALL_TEXT_SIZE, DETAIL_COLOR)));
    commands
        .spawn((DespawnOnExit(PHASE), Pickable::IGNORE, middle(86.0)))
        .with_children(|row| {
            row.spawn((
                AvalancheWarning,
                Visibility::Hidden,
                label("", WARN_TEXT_SIZE, WARN_COLOR),
                Node {
                    padding: UiRect::axes(px(14), px(5)),
                    border_radius: BorderRadius::all(px(8)),
                    ..default()
                },
                BackgroundColor(PANEL_COLOR),
            ));
        });

    commands
        .spawn((
            DespawnOnExit(PHASE),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                right: px(MARGIN),
                top: percent(50),
                margin: UiRect::top(px(-MAP_HEIGHT / 2.0 - 12.0)),
                padding: UiRect::axes(px(16), px(12)),
                border_radius: BorderRadius::all(px(12)),
                ..default()
            },
            BackgroundColor(PANEL_COLOR),
        ))
        .with_children(|panel| {
            panel
                .spawn((
                    RunMap,
                    Pickable::IGNORE,
                    Node {
                        width: px(MAP_WIDTH),
                        height: px(MAP_HEIGHT),
                        border_radius: BorderRadius::all(px(MAP_WIDTH / 2.0)),
                        ..default()
                    },
                    BackgroundColor(MAP_LINE_COLOR),
                ))
                .with_children(|map| {
                    map.spawn((
                        MapAvalanche,
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100),
                            height: px(0),
                            border_radius: BorderRadius::all(px(MAP_WIDTH / 2.0)),
                            ..default()
                        },
                        BackgroundColor(MAP_AVALANCHE_COLOR),
                    ));
                    // The finish.
                    map.spawn((
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            bottom: px(-2),
                            left: px(-7),
                            width: px(MAP_WIDTH + 14.0),
                            height: px(4),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                    ));
                });
        });
}

fn label(text: &str, size: f32, color: Color) -> impl Bundle + use<> {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(color),
        TextShadow {
            offset: Vec2::splat(1.5),
            color: Color::srgba(0.0, 0.0, 0.0, 0.55),
        },
        Pickable::IGNORE,
    )
}

type NewSkiers<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Skier, Has<InputMarker<SkiInput>>),
    (With<Drawn>, Without<OnMap>),
>;

/// Put every new skier on the map, and a name over those who aren't you.
fn add_to_hud(
    skiers: NewSkiers,
    map: Option<Single<Entity, With<RunMap>>>,
    mut commands: Commands,
) {
    let Some(map) = map else {
        return;
    };
    for (entity, skier, own) in &skiers {
        commands.entity(entity).insert(OnMap);
        let color = player_color(skier.color);
        let size = if own { OWN_DOT } else { OTHER_DOT };
        let dot = commands
            .spawn((
                MapDot {
                    skier: entity,
                    size,
                },
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    width: px(size),
                    height: px(size),
                    left: px((MAP_WIDTH - size) / 2.0),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(color),
                BorderColor::all(if own {
                    Color::WHITE
                } else {
                    Color::srgb(0.08, 0.10, 0.16)
                }),
                ZIndex(i32::from(own)),
            ))
            .id();
        commands.entity(*map).add_child(dot);
        if own {
            continue;
        }
        commands
            .spawn((
                NameTag { skier: entity },
                Node {
                    position_type: PositionType::Absolute,
                    width: px(TAG_WIDTH),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                Visibility::Hidden,
                Pickable::IGNORE,
                DespawnOnExit(PHASE),
            ))
            .with_child((
                Text::new(skier.name.clone()),
                TextFont::from_font_size(TAG_TEXT_SIZE),
                TextColor(color),
                Node {
                    padding: UiRect::axes(px(7), px(2)),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(PANEL_COLOR),
                Pickable::IGNORE,
            ));
    }
}

/// Change `text` to `now`, if it isn't that already.
fn set_text(text: &mut Mut<Text>, now: String) {
    if text.0 != now {
        text.0 = now;
    }
}

type PlaceFilter = (With<PlaceText>, Without<DetailText>);
type DetailFilter = (With<DetailText>, Without<PlaceText>);

/// Your place, speed and how far is left. Spectators see how many are still skiing.
fn show_standing(
    run: Run,
    skiers: Query<(&Drawn, &RunStatus, Has<InputMarker<SkiInput>>)>,
    mut place: Single<&mut Text, PlaceFilter>,
    mut detail: Single<&mut Text, DetailFilter>,
) {
    let Some(course) = run.course() else {
        return;
    };
    let Some((own, own_status, _)) = skiers.iter().find(|(.., own)| *own) else {
        let skiing = skiers
            .iter()
            .filter(|(_, status, _)| **status == RunStatus::Skiing)
            .count();
        set_text(&mut place, "Watching".into());
        set_text(&mut detail, format!("{skiing} still skiing"));
        return;
    };
    let standing = (*own_status, own.0.down());
    let ahead = skiers
        .iter()
        .filter(|(drawn, status, _)| running_order((**status, drawn.0.down()), standing).is_lt())
        .count();
    let now = format!("{} / {}", ordinal(ahead as u32 + 1), skiers.iter().len());
    set_text(&mut place, now);
    let left = course.length() - own.0.down();
    let now = if *own_status == RunStatus::Skiing {
        detail_label(own.0.velocity().length(), left.max(0.0))
    } else {
        String::new()
    };
    set_text(&mut detail, now);
}

/// Speed in km/h, from metres per second, and metres left.
fn detail_label(speed: f32, left: f32) -> String {
    format!("{:.0} km/h   {left:.0} m to go", speed * 3.6)
}

fn show_result(
    own: Query<(&RunStatus, &Drawn), Own>,
    mut text: Single<&mut Text, With<ResultText>>,
) {
    let now = own.single().map_or(String::new(), |(status, drawn)| {
        result_label(*status, drawn.0.down())
    });
    set_text(&mut text, now);
}

/// How your run went, once it's over.
fn result_label(status: RunStatus, down: f32) -> String {
    match status {
        RunStatus::Skiing => String::new(),
        RunStatus::Finished { place, millis } => {
            format!("Finished {} in {}", ordinal(place), time_label(millis))
        }
        RunStatus::Buried => format!("Buried after {down:.0} m!"),
    }
}

fn show_last_call(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    last_call: Option<Single<&LastCall>>,
    mut text: Single<&mut Text, With<LastCallText>>,
) {
    let now = last_call.map_or(String::new(), |last_call| {
        last_call_label(last_call.0, timeline.tick(), fixed.timestep().as_secs_f32())
    });
    set_text(&mut text, now);
}

/// How long the run goes on for until tick `ends`, in whole seconds, rounded up.
fn last_call_label(ends: Tick, now: Tick, timestep: f32) -> String {
    let seconds = ((ends - now).max(0) as f32 * timestep).ceil();
    format!("Run ends in {seconds}")
}

/// Say how close the avalanche is once it's close, pulsing faster the closer it gets.
fn warn_of_avalanche(
    time: Res<Time>,
    run: Run,
    own: Query<(&Drawn, &RunStatus), Own>,
    warning: Single<(&mut Text, &mut TextColor, &mut Visibility), With<AvalancheWarning>>,
    mut beat: Local<f32>,
) {
    let (mut text, mut color, mut visibility) = warning.into_inner();
    let gap = own
        .single()
        .ok()
        .filter(|(_, status)| **status == RunStatus::Skiing)
        .and_then(|(drawn, _)| Some(drawn.0.down() - run.avalanche_front()?))
        .filter(|gap| *gap < WARN_FROM);
    let Some(gap) = gap else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    let near = 1.0 - (gap / WARN_FROM).clamp(0.0, 1.0);
    *beat += time.delta_secs() * 5.0_f32.lerp(20.0, near);
    let light = 0.5 + 0.5 * beat.sin();
    color.0 = WARN_COLOR.mix(&Color::WHITE, light * near);
    set_text(&mut text, format!("Avalanche {:.0} m behind", gap.max(0.0)));
    visibility.set_if_neq(Visibility::Inherited);
}

/// How far down the map a place `down` the run is, in pixels.
fn on_map(down: f32, length: f32) -> f32 {
    (down / length).clamp(0.0, 1.0) * MAP_HEIGHT
}

fn update_map(
    run: Run,
    skiers: Query<(&Drawn, &RunStatus)>,
    mut dots: Query<(Entity, &MapDot, &mut Node, &mut BackgroundColor)>,
    mut avalanche: Single<&mut Node, (With<MapAvalanche>, Without<MapDot>)>,
    mut commands: Commands,
) {
    let Some(course) = run.course() else {
        return;
    };
    let covered = px(run
        .avalanche_front()
        .map_or(0.0, |front| on_map(front, course.length())));
    if avalanche.height != covered {
        avalanche.height = covered;
    }
    for (entity, dot, mut node, mut color) in &mut dots {
        let Ok((drawn, status)) = skiers.get(dot.skier) else {
            commands.entity(entity).despawn();
            continue;
        };
        node.top = px(on_map(drawn.0.down(), course.length()) - dot.size / 2.0);
        if *status == RunStatus::Buried && color.0.alpha() > 0.5 {
            color.0 = color.0.with_alpha(0.35);
        }
    }
}

/// Keep every name over its skier, and take it away with them. Buried skiers have none.
fn follow_with_names(
    camera: Single<(&Camera, &GlobalTransform), With<GameplayCamera>>,
    skiers: Query<(&Drawn, &RunStatus)>,
    mut tags: Query<(Entity, &NameTag, &mut Node, &mut Visibility, &mut ZIndex)>,
    mut commands: Commands,
) {
    let (camera, camera_transform) = *camera;
    for (entity, tag, mut node, mut visibility, mut z_index) in &mut tags {
        let Ok((drawn, status)) = skiers.get(tag.skier) else {
            commands.entity(entity).despawn();
            continue;
        };
        let head = drawn.0.position + Vec3::Y * TAG_HEIGHT;
        let away = camera_transform.translation().distance(head);
        let shown = camera
            .world_to_viewport(camera_transform, head)
            .ok()
            .filter(|_| away < TAG_REACH && *status != RunStatus::Buried);
        let Some(at) = shown else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        node.left = px(at.x - TAG_WIDTH / 2.0);
        // Its bottom is on that point: this is about how tall it is.
        node.top = px(at.y - 22.0);
        visibility.set_if_neq(Visibility::Inherited);
        z_index.set_if_neq(ZIndex(-(away * 10.0) as i32));
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::Tick;

    use super::{MAP_HEIGHT, detail_label, last_call_label, on_map, result_label};
    use crate::minigames::skiing::run::RunStatus;

    #[test]
    fn says_how_your_run_went() {
        assert_eq!(result_label(RunStatus::Skiing, 10.0), "");
        let finished = RunStatus::Finished {
            place: 2,
            millis: 41_320,
        };
        assert_eq!(result_label(finished, 900.0), "Finished 2nd in 41.32 s");
        assert_eq!(
            result_label(RunStatus::Buried, 412.3),
            "Buried after 412 m!"
        );
    }

    #[test]
    fn counts_down_the_last_call_in_whole_seconds() {
        let timestep = 1.0 / 128.0;
        let label = |now: u32| last_call_label(Tick(1280), Tick(now), timestep);
        assert_eq!(label(0), "Run ends in 10");
        assert_eq!(label(1), "Run ends in 10");
        assert_eq!(label(1279), "Run ends in 1");
        assert_eq!(label(1290), "Run ends in 0");
    }

    #[test]
    fn the_map_runs_from_the_start_to_the_finish() {
        assert!(on_map(-20.0, 900.0).abs() < 1e-6);
        assert!((on_map(450.0, 900.0) - MAP_HEIGHT / 2.0).abs() < 1e-3);
        assert!((on_map(950.0, 900.0) - MAP_HEIGHT).abs() < 1e-3);
        assert_eq!(detail_label(25.0, 312.4), "90 km/h   312 m to go");
    }
}
