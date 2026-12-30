//! Obstacle Course HUD: live rank & stopwatch/grace timer, horizontal progress track with every
//! runner's colored marker, dive cooldown indicator, context-sensitive control hints, and
//! checkpoint/finish banners.

use std::time::Duration;

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline, PeerId};

use crate::PHASE;
use crate::config::DIVE_COOLDOWN;
use crate::course::BuiltCourse;
use crate::course_input::CourseInput;
use crate::movement::run_elapsed_seconds;
use crate::run::{LastCall, RunStatus, running_order};
use crate::runner::{Runner, RunnerState};
use crate::sounds::RunnerCue;
use crate::spectate::Watched;
use smocka_shared::controls::{Controls, InputDevice, Verb};
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::outcome::ordinal;
use smocka_shared::minigames::util::lap_time_label;
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::hud::{HUD_EDGE_MARGIN, HUD_PANEL_BG, HUD_SHADOW, hud_panel_node};
use smocka_shared::ui::waypoints::{OffscreenWaypoint, spawn_waypoint};

const PROGRESS_BAR_WIDTH: f32 = 340.0;

#[derive(Component)]
struct RankText;

#[derive(Component)]
struct ClockText;

#[derive(Component)]
struct ProgressTrack;

#[derive(Component)]
struct ProgressDot(PeerId);

#[derive(Component)]
struct DiveBarFill;

#[derive(Component)]
struct HintText;

#[derive(Component)]
struct BannerText;

#[derive(Component)]
struct CourseObjectiveWaypoint;

#[derive(Resource, Default)]
struct HudBanner {
    text: String,
    remaining: f32,
}

pub(super) struct HudVisualsPlugin;

impl Plugin for HudVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudBanner>();
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(OnExit(PHASE), |mut banner: ResMut<HudBanner>| {
            *banner = HudBanner::default();
        });
        app.add_observer(on_banner_cue);
        app.add_systems(
            Update,
            (
                update_rank_and_clock,
                update_progress_dots,
                update_dive_and_hint,
                update_objective_waypoint,
                update_banner,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn on_banner_cue(trigger: On<RunnerCue>, mut banner: ResMut<HudBanner>) {
    match *trigger.event() {
        RunnerCue::Checkpoint { own: true, .. } => {
            banner.text = "CHECKPOINT!".into();
            banner.remaining = 1.6;
        }
        RunnerCue::Finished {
            place,
            millis,
            own: true,
            ..
        } => {
            banner.text = format!(
                "FINISHED {} ({})",
                ordinal(place),
                lap_time_label(Duration::from_millis(u64::from(millis)))
            );
            banner.remaining = 4.0;
        }
        _ => {}
    }
}

fn spawn_hud(mut commands: Commands) {
    let objective_wp = spawn_waypoint(
        &mut commands,
        PHASE,
        OffscreenWaypoint::new("NEXT", Color::srgb(0.35, 0.90, 1.0)).with_distance(),
    );
    commands
        .entity(objective_wp)
        .insert(CourseObjectiveWaypoint);

    // Top-left: live rank and clock / last-call timer.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(HUD_EDGE_MARGIN),
            top: px(HUD_EDGE_MARGIN),
            row_gap: px(4),
            ..hud_panel_node(14.0, 10.0)
        },
        BackgroundColor(HUD_PANEL_BG),
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![
            (
                RankText,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(22.0),
                    ..default()
                },
                TextColor(Color::WHITE),
                HUD_SHADOW,
                Pickable::IGNORE,
            ),
            (
                ClockText,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(16.0),
                    ..default()
                },
                TextColor(Color::srgb(0.84, 0.90, 0.96)),
                HUD_SHADOW,
                Pickable::IGNORE,
            ),
        ],
    ));

    // Top-center: course progress bar.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: px(20),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            ProgressTrack,
            Node {
                width: px(PROGRESS_BAR_WIDTH),
                height: px(14),
                border_radius: BorderRadius::all(px(7)),
                ..default()
            },
            BackgroundColor(HUD_PANEL_BG),
            Pickable::IGNORE,
        )],
    ));

    // Bottom-center: Dive cooldown bar + control hints inside a dark translucent pill.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: px(HUD_EDGE_MARGIN),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            Node {
                align_items: AlignItems::Center,
                row_gap: px(6),
                ..hud_panel_node(16.0, 8.0)
            },
            BackgroundColor(HUD_PANEL_BG),
            Pickable::IGNORE,
            children![
                (
                    Node {
                        width: px(180),
                        height: px(12),
                        padding: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.02, 0.04, 0.08, 0.8)),
                    Pickable::IGNORE,
                    children![(
                        DiveBarFill,
                        Node {
                            width: percent(100),
                            height: percent(100),
                            border_radius: BorderRadius::all(px(4)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.24, 0.88, 1.0)),
                        Pickable::IGNORE,
                    )],
                ),
                (
                    HintText,
                    Text::new(""),
                    TextFont {
                        font_size: FontSize::Px(14.0),
                        ..default()
                    },
                    TextColor(Color::srgba(0.95, 0.97, 1.0, 0.95)),
                    Pickable::IGNORE,
                ),
            ],
        )],
    ));

    // Center callout banner.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: percent(18),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            BannerText,
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(34.0),
                ..default()
            },
            TextColor(Color::srgb(1.0, 0.92, 0.35)),
            HUD_SHADOW,
            Pickable::IGNORE,
        )],
    ));
}

#[allow(clippy::too_many_arguments)]
fn update_rank_and_clock(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    run: Option<Single<(&StartTick, &BuiltCourse, Option<&LastCall>)>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    runners: Query<(&Runner, &RunnerState, &RunStatus)>,
    mut rank: Single<&mut Text, (With<RankText>, Without<ClockText>)>,
    mut clock: Single<(&mut Text, &mut TextColor), With<ClockText>>,
) {
    let Some((start, course, last_call)) = run.as_deref().copied() else {
        return;
    };
    let you = local_peer_id(&local_client);

    let mut ordered: Vec<(PeerId, RunStatus, f32)> = runners
        .iter()
        .map(|(r, st, status)| (r.owner, *status, course.distance(st.position)))
        .collect();
    ordered.sort_by(|a, b| running_order((a.1, a.2), (b.1, b.2)));

    let total = ordered.len();
    let wanted_rank = you
        .and_then(|id| ordered.iter().position(|(owner, ..)| *owner == id))
        .map_or_else(
            || "Spectating".into(),
            |idx| format!("{} / {total}", ordinal(idx as u32 + 1)),
        );
    if rank.0 != wanted_rank {
        rank.0 = wanted_rank;
    }

    let (wanted_clock, urgent) = if let Some(last_call) = last_call {
        let ticks = (last_call.0 - timeline.tick()).max(0) as u32;
        let secs = (f64::from(ticks) * fixed.timestep().as_secs_f64()).ceil() as u32;
        (format!("Finish up: {secs} s"), true)
    } else {
        let secs = run_elapsed_seconds(*start, timeline.tick(), fixed.timestep());
        (lap_time_label(Duration::from_secs_f32(secs)), false)
    };
    if clock.0.0 != wanted_clock {
        clock.0.0 = wanted_clock;
    }
    clock.1.0 = if urgent {
        Color::srgb(1.0, 0.78, 0.28)
    } else {
        Color::srgb(0.84, 0.90, 0.96)
    };
}

fn update_progress_dots(
    course: Option<Single<&BuiltCourse>>,
    track: Single<Entity, With<ProgressTrack>>,
    runners: Query<(&Runner, &RunnerState)>,
    mut dots: Query<(&ProgressDot, &mut Node)>,
    mut commands: Commands,
) {
    let Some(course) = course else {
        return;
    };

    for (runner, state) in &runners {
        let p = course.progress(state.position);
        let left_px = (p * (PROGRESS_BAR_WIDTH - 14.0)).clamp(0.0, PROGRESS_BAR_WIDTH - 14.0);
        if let Some((_, mut node)) = dots.iter_mut().find(|(d, _)| d.0 == runner.owner) {
            node.left = px(left_px);
        } else {
            commands.entity(*track).with_child((
                ProgressDot(runner.owner),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(left_px),
                    top: px(0),
                    width: px(14),
                    height: px(14),
                    border_radius: BorderRadius::all(px(7)),
                    ..default()
                },
                BackgroundColor(player_color(runner.color)),
                Pickable::IGNORE,
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn update_dive_and_hint(
    controls: Option<Res<Controls>>,
    device: Option<Res<InputDevice>>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    runners: Query<(
        &Runner,
        &RunnerState,
        &RunStatus,
        Has<InputMarker<CourseInput>>,
    )>,
    mut dive_fill: Single<(&mut Node, &mut BackgroundColor), With<DiveBarFill>>,
    mut hint: Single<&mut Text, With<HintText>>,
) {
    let active_device = device.as_deref().copied().unwrap_or_default();
    let switch_hint = controls
        .as_deref()
        .map(|c| c.switch_player_hint(Minigame::ObstacleCourse, active_device))
        .unwrap_or_else(|| match active_device {
            InputDevice::KeyboardMouse => "A / D: switch player".into(),
            InputDevice::Gamepad => "LB / RB: switch player".into(),
        });
    let you = local_peer_id(&local_client);
    let own = runners
        .iter()
        .find(|(r, _, _, is_own)| *is_own || you == Some(r.owner));

    let Some((_, state, status, _)) = own else {
        dive_fill.0.width = percent(0);
        hint.0 = if switch_hint.is_empty() {
            "Spectating".into()
        } else {
            format!("Spectating · {switch_hint}")
        };
        return;
    };

    if *status == RunStatus::Running {
        let ready = (1.0 - state.dive_cooldown / DIVE_COOLDOWN).clamp(0.0, 1.0);
        dive_fill.0.width = percent(ready * 100.0);
        dive_fill.1.0 = if ready >= 0.99 {
            Color::srgb(0.24, 0.92, 1.0)
        } else {
            Color::srgb(0.42, 0.56, 0.72)
        };
        let key_for = |verb: Verb, fallback_kb: &str, fallback_pad: &str| {
            controls
                .as_deref()
                .and_then(|c| c.hud_label(Minigame::ObstacleCourse, verb, active_device))
                .unwrap_or_else(|| match active_device {
                    InputDevice::KeyboardMouse => fallback_kb.into(),
                    InputDevice::Gamepad => fallback_pad.into(),
                })
        };
        let jump = key_for(Verb::Jump, "Space", "A");
        let dive = key_for(Verb::Interact, "E", "X");
        hint.0 = match active_device {
            InputDevice::Gamepad => format!("LStick run · {jump} jump · {dive} dive"),
            InputDevice::KeyboardMouse => {
                format!("WASD / Arrows run · {jump} jump · {dive} dive")
            }
        };
    } else {
        dive_fill.0.width = percent(0);
        let watching = watched
            .0
            .and_then(|id| runners.iter().find(|(r, ..)| r.owner == id))
            .map(|(r, ..)| r.name.as_str());
        hint.0 = match watching {
            Some(name) if !switch_hint.is_empty() => format!("Watching {name} · {switch_hint}"),
            Some(name) => format!("Watching {name}"),
            None => "Finished! Waiting for results...".into(),
        };
    }
}

fn update_banner(
    time: Res<Time>,
    mut state: ResMut<HudBanner>,
    mut text: Single<&mut Text, With<BannerText>>,
) {
    if state.remaining > 0.0 {
        state.remaining = (state.remaining - time.delta_secs()).max(0.0);
    }
    let shown = if state.remaining > 0.0 {
        state.text.as_str()
    } else {
        ""
    };
    if text.0 != shown {
        text.0 = shown.into();
    }
}

/// Next 3D objective along `course` for a runner currently at `checkpoint`: the next checkpoint
/// ahead, or the Finish Plaza once all checkpoints are cleared.
pub(super) fn course_objective_target(
    course: &BuiltCourse,
    checkpoint: u8,
) -> (Vec3, &'static str, Color) {
    if let Some(next) = course
        .checkpoints
        .iter()
        .find(|cp| cp.index == checkpoint.saturating_add(1))
    {
        (
            next.spawn_center + Vec3::Y * 1.8,
            "NEXT",
            Color::srgb(0.35, 0.90, 1.0),
        )
    } else {
        (
            Vec3::new(0.0, course.finish_y + 2.0, course.finish_z),
            "FINISH",
            Color::srgb(1.0, 0.86, 0.28),
        )
    }
}

#[allow(clippy::type_complexity)]
fn update_objective_waypoint(
    course: Option<Single<&BuiltCourse>>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    runners: Query<(
        &Runner,
        &RunnerState,
        &RunStatus,
        Has<InputMarker<CourseInput>>,
    )>,
    mut waypoints: Query<&mut OffscreenWaypoint, With<CourseObjectiveWaypoint>>,
) {
    let Some(course) = course else {
        for mut wp in &mut waypoints {
            wp.enabled = false;
        }
        return;
    };
    let you = local_peer_id(&local_client);
    let own_running = you.is_some_and(|you| {
        runners
            .iter()
            .any(|(r, _, s, _)| r.owner == you && *s == RunStatus::Running)
    });
    let followed = runners
        .iter()
        .find(|(r, _, s, own)| **s == RunStatus::Running && watched.follows(r, *own, own_running))
        .or_else(|| runners.iter().find(|(.., own)| *own));

    for mut wp in &mut waypoints {
        let Some((_, state, status, _)) = followed else {
            wp.enabled = false;
            continue;
        };
        if *status != RunStatus::Running {
            wp.enabled = false;
            continue;
        }
        let (pos, label, color) = course_objective_target(&course, state.checkpoint);
        wp.world_pos = pos;
        if wp.label != label {
            wp.label = label.into();
        }
        wp.color = color;
        wp.enabled = true;
    }
}

#[cfg(test)]
mod tests {
    use super::course_objective_target;
    use crate::config::{CourseLength, HazardSpeed};
    use crate::course::{BuiltCourse, CourseSpec};

    #[test]
    fn course_objective_points_to_next_checkpoint_then_finish() {
        let course = BuiltCourse::generate(CourseSpec {
            seed: 42,
            length: CourseLength::Medium,
            hazards: HazardSpeed::Normal,
            bumps: true,
        });
        assert!(course.checkpoints.len() >= 2);

        let (pos, label, _) = course_objective_target(&course, 0);
        assert_eq!(label, "NEXT");
        assert!((pos.z - course.checkpoints[1].spawn_center.z).abs() < 1e-4);

        let last_index = course.checkpoints.last().unwrap().index;
        let (finish_pos, finish_label, _) = course_objective_target(&course, last_index);
        assert_eq!(finish_label, "FINISH");
        assert!((finish_pos.z - course.finish_z).abs() < 1e-4);
    }
}
