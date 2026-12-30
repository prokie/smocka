//! Minigolf HUD: hole badge & timer, live scorecard leaderboard, power meter, stroke
//! counter, context-sensitive control hints, and sink/between-hole banners.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};

use super::balls::power_color;
use crate::PHASE;
use crate::ball::{BallPhase, BallState, GolfBall};
use crate::config::MAX_STROKES_PER_HOLE;
use crate::course::hole_layout;
use crate::minigolf_input::MinigolfInput;
use crate::round::{GolfMatch, format_par_delta, stroke_callout};
use crate::sounds::BallCue;
use crate::spectate::Watched;
use smocka_shared::controls::{Controls, InputDevice, Verb};
use smocka_shared::minigames::Minigame;
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::callouts::{
    PrettyText, TextEffect, WorldPopupSpec, pretty_text_node, spawn_world_popup,
};
use smocka_shared::ui::hud::{
    HUD_EDGE_MARGIN, HUD_PANEL_BG, HUD_SHADOW, HUD_TOP_SAFE, hud_panel_node,
};

const POWER_BAR_WIDTH: f32 = 280.0;
const POWER_BAR_HEIGHT: f32 = 18.0;

#[derive(Component)]
struct HoleTitleText;

#[derive(Component)]
struct TimerText;

#[derive(Component)]
struct LeaderboardList;

#[derive(Component)]
struct PowerBarFrame;

#[derive(Component)]
struct PowerBarFill;

#[derive(Component)]
struct StrokeText;

#[derive(Component)]
struct HintText;

#[derive(Component)]
struct CenterBannerText;

/// Local-only transient banner shown for ~2.2 s after sinking a putt (e.g. `"BIRDIE!"`).
#[derive(Resource, Default)]
struct SinkCallout {
    text: String,
    remaining: f32,
}

pub(super) struct HudVisualsPlugin;

impl Plugin for HudVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SinkCallout>();
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(OnExit(PHASE), |mut callout: ResMut<SinkCallout>| {
            *callout = SinkCallout::default();
        });
        app.add_observer(on_ball_sunk);
        app.add_systems(
            Update,
            (
                update_hole_and_timer,
                update_leaderboard,
                update_power_and_hints,
                update_center_banner,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn on_ball_sunk(
    trigger: On<BallCue>,
    golf_match: Option<Single<&GolfMatch>>,
    mut callout: ResMut<SinkCallout>,
    mut commands: Commands,
) {
    let BallCue::Sunk {
        position,
        strokes,
        own,
        ..
    } = *trigger.event()
    else {
        return;
    };
    let par = golf_match.map_or(3, |m| hole_layout(m.hole_index).par);
    let label = stroke_callout(strokes, par);
    let accent = if strokes == 1 || strokes + 2 <= par {
        Color::srgb(1.0, 0.88, 0.26)
    } else if strokes < par {
        Color::srgb(0.45, 1.0, 0.55)
    } else if strokes == par {
        Color::srgb(0.85, 0.96, 1.0)
    } else {
        Color::srgb(0.95, 0.82, 0.68)
    };
    spawn_world_popup(
        &mut commands,
        PHASE,
        WorldPopupSpec::new(label, position + Vec3::Y * 0.55, accent)
            .with_font_size(24.0)
            .with_duration(1.55)
            .with_rise_speed(1.3)
            .with_effect(TextEffect::pop_wave()),
    );
    if !own {
        return;
    }
    callout.text = format!(
        "{label}  ({strokes} stroke{})",
        if strokes == 1 { "" } else { "s" }
    );
    callout.remaining = 2.4;
}

fn spawn_hud(mut commands: Commands) {
    // Top-left: Hole info + timer.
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
                HoleTitleText,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(20.0),
                    ..default()
                },
                TextColor(Color::WHITE),
                HUD_SHADOW,
                Pickable::IGNORE,
            ),
            (
                TimerText,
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

    // Top-right: Live leaderboard (offset below the top-right FPS badge).
    commands.spawn((
        LeaderboardList,
        Node {
            position_type: PositionType::Absolute,
            right: px(HUD_EDGE_MARGIN),
            top: px(HUD_TOP_SAFE),
            row_gap: px(4),
            min_width: px(190),
            ..hud_panel_node(14.0, 10.0)
        },
        BackgroundColor(HUD_PANEL_BG),
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
    ));

    // Bottom-center: Power meter, stroke counter, and hints inside a dark translucent pill.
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
                    PowerBarFrame,
                    Node {
                        width: px(POWER_BAR_WIDTH),
                        height: px(POWER_BAR_HEIGHT),
                        padding: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.04, 0.06, 0.09, 0.85)),
                    Pickable::IGNORE,
                    children![(
                        PowerBarFill,
                        Node {
                            width: percent(0),
                            height: percent(100),
                            border_radius: BorderRadius::all(px(4)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.20, 0.92, 0.36)),
                        Pickable::IGNORE,
                    )],
                ),
                (
                    StrokeText,
                    Text::new(""),
                    TextFont {
                        font_size: FontSize::Px(18.0),
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    Pickable::IGNORE,
                ),
                (
                    HintText,
                    Text::new(""),
                    TextFont {
                        font_size: FontSize::Px(14.0),
                        ..default()
                    },
                    TextColor(Color::srgba(0.92, 0.95, 0.98, 0.95)),
                    Pickable::IGNORE,
                ),
            ],
        )],
    ));

    // Center banner for sink callouts & between-hole announcements.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: percent(20),
            width: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            CenterBannerText,
            pretty_text_node(),
            PrettyText::new("", 34.0, Color::srgb(1.0, 0.92, 0.38), TextEffect::None),
            Pickable::IGNORE,
        )],
    ));
}

fn update_hole_and_timer(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    golf_match: Option<Single<&GolfMatch>>,
    mut title: Single<&mut Text, (With<HoleTitleText>, Without<TimerText>)>,
    mut timer: Single<(&mut Text, &mut TextColor), With<TimerText>>,
) {
    let Some(golf_match) = golf_match else {
        return;
    };
    let hole = hole_layout(golf_match.hole_index);
    let wanted_title = format!(
        "Hole {} / {} — {} · Par {}",
        hole.number, golf_match.total_holes, hole.name, hole.par
    );
    if title.0 != wanted_title {
        title.0 = wanted_title;
    }

    let ticks_left = (golf_match.effective_deadline() - timeline.tick()).max(0) as u32;
    let secs_left = (f64::from(ticks_left) * fixed.timestep().as_secs_f64()).ceil() as u32;
    let wanted_timer = if golf_match.between_holes {
        "Next hole coming up...".into()
    } else if golf_match.grace_deadline.is_some() {
        format!("Finish up: {secs_left} s")
    } else {
        format!("Time left: {secs_left} s")
    };
    if timer.0.0 != wanted_timer {
        timer.0.0 = wanted_timer;
    }
    let urgent =
        !golf_match.between_holes && (golf_match.grace_deadline.is_some() || secs_left <= 10);
    timer.1.0 = if urgent {
        Color::srgb(1.0, 0.78, 0.28)
    } else {
        Color::srgb(0.84, 0.90, 0.96)
    };
}

fn update_leaderboard(
    golf_match: Option<Single<&GolfMatch>>,
    balls: Query<(&GolfBall, &BallState)>,
    list: Single<Entity, With<LeaderboardList>>,
    mut last_key: Local<String>,
    mut commands: Commands,
) {
    let Some(golf_match) = golf_match else {
        return;
    };

    let mut rows: Vec<(u32, u8, String, String)> = golf_match
        .scores
        .iter()
        .map(|s| {
            let live = balls.iter().find(|(b, _)| b.owner == s.player);
            // Words, as the UI font has no `✓` or `✗`.
            let status = match live {
                Some((_, st)) if st.phase == BallPhase::Sunk => format!("in {}", st.strokes),
                Some((_, st)) if st.phase == BallPhase::StrokeLimit => {
                    format!("max {MAX_STROKES_PER_HOLE}")
                }
                Some((_, st)) => format!("{}", st.strokes),
                None => "-".into(),
            };
            let delta = format_par_delta(s.par_delta());
            let right = format!("{status}  ({delta})");
            (s.total_strokes, s.color, s.name.clone(), right)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));

    let key = rows
        .iter()
        .map(|(t, _, n, r)| format!("{t}:{n}:{r}"))
        .collect::<Vec<_>>()
        .join("|");
    if *last_key == key {
        return;
    }
    *last_key = key;

    commands.entity(*list).despawn_children();
    for (_, color_idx, name, right) in rows {
        commands.entity(*list).with_child((
            Node {
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(14),
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
            children![
                (
                    Text::new(name),
                    TextFont {
                        font_size: FontSize::Px(15.0),
                        ..default()
                    },
                    TextColor(player_color(color_idx)),
                    Pickable::IGNORE,
                ),
                (
                    Text::new(right),
                    TextFont {
                        font_size: FontSize::Px(15.0),
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    Pickable::IGNORE,
                ),
            ],
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn update_power_and_hints(
    controls: Option<Res<Controls>>,
    device: Option<Res<InputDevice>>,
    watched: Res<Watched>,
    golf_match: Option<Single<&GolfMatch>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    balls: Query<(&GolfBall, &BallState, Has<InputMarker<MinigolfInput>>)>,
    mut frame_vis: Single<&mut Visibility, With<PowerBarFrame>>,
    mut fill: Single<(&mut Node, &mut BackgroundColor), With<PowerBarFill>>,
    mut stroke_text: Single<&mut Text, (With<StrokeText>, Without<HintText>)>,
    mut hint_text: Single<&mut Text, (With<HintText>, Without<StrokeText>)>,
) {
    let active_device = device.as_deref().copied().unwrap_or_default();
    let key_for = |verb: Verb, fallback_kb: &str, fallback_pad: &str| {
        controls
            .as_deref()
            .and_then(|c| c.hud_label(Minigame::Minigolf, verb, active_device))
            .unwrap_or_else(|| match active_device {
                InputDevice::KeyboardMouse => fallback_kb.into(),
                InputDevice::Gamepad => fallback_pad.into(),
            })
    };
    let switch_hint = controls
        .as_deref()
        .map(|c| c.switch_player_hint(Minigame::Minigolf, active_device))
        .unwrap_or_else(|| match active_device {
            InputDevice::KeyboardMouse => "A / D: switch player".into(),
            InputDevice::Gamepad => "LB / RB: switch player".into(),
        });
    let overview = key_for(Verb::Jump, "Space", "A");
    let you = local_peer_id(&local_client);
    let own = balls
        .iter()
        .find(|(b, _, is_own)| *is_own || you == Some(b.owner));

    let Some((_, state, _)) = own else {
        frame_vis.set_if_neq(Visibility::Hidden);
        stroke_text.0 = "Spectating".into();
        hint_text.0 = if switch_hint.is_empty() {
            format!("{overview} overview")
        } else {
            format!("{switch_hint} · {overview} overview")
        };
        return;
    };

    let between = golf_match.is_some_and(|m| m.between_holes);
    match state.phase {
        BallPhase::Aiming {
            charge, canceled, ..
        } if !between => {
            frame_vis.set_if_neq(Visibility::Inherited);
            let shown_charge = if canceled { 0.0 } else { charge };
            fill.0.width = percent(shown_charge * 100.0);
            fill.1.0 = power_color(shown_charge);
            let next_stroke = state.strokes + 1;
            stroke_text.0 = format!("Stroke {next_stroke} / {MAX_STROKES_PER_HOLE}");
            let putt = key_for(Verb::Fire, "Left Click", "RT");
            let cancel = key_for(Verb::Block, "Right Click", "LT");
            hint_text.0 = format!(
                "Hold {putt} to charge & release to putt · {cancel} cancel · {overview} overview"
            );
        }
        BallPhase::Rolling { .. } => {
            frame_vis.set_if_neq(Visibility::Hidden);
            stroke_text.0 = format!("Stroke {} / {MAX_STROKES_PER_HOLE}", state.strokes);
            hint_text.0 = "Rolling...".into();
        }
        BallPhase::OutOfBounds { .. } => {
            frame_vis.set_if_neq(Visibility::Hidden);
            stroke_text.0 = "Out of bounds — resetting...".into();
            hint_text.0 = String::new();
        }
        BallPhase::Sunk | BallPhase::StrokeLimit => {
            frame_vis.set_if_neq(Visibility::Hidden);
            let watching_name = watched
                .0
                .and_then(|id| balls.iter().find(|(b, _, _)| b.owner == id))
                .map(|(b, _, _)| b.name.as_str());
            stroke_text.0 = if state.phase == BallPhase::Sunk {
                format!("In the hole! ({} strokes)", state.strokes)
            } else {
                format!("Stroke limit ({MAX_STROKES_PER_HOLE})")
            };
            hint_text.0 = match watching_name {
                Some(name) if !switch_hint.is_empty() => format!("Watching {name} · {switch_hint}"),
                Some(name) => format!("Watching {name}"),
                None => "Waiting for next hole...".into(),
            };
        }
        BallPhase::Aiming { .. } => {
            frame_vis.set_if_neq(Visibility::Hidden);
            stroke_text.0 = String::new();
            hint_text.0 = String::new();
        }
    }
}

fn update_center_banner(
    time: Res<Time>,
    golf_match: Option<Single<&GolfMatch>>,
    mut callout: ResMut<SinkCallout>,
    mut banner: Single<&mut PrettyText, With<CenterBannerText>>,
) {
    if callout.remaining > 0.0 {
        callout.remaining = (callout.remaining - time.delta_secs()).max(0.0);
    }
    let (shown, effect) = if let Some(note) = golf_match.and_then(|m| m.hole_note.as_deref()) {
        (note.to_string(), TextEffect::None)
    } else if callout.remaining > 0.0 {
        (callout.text.clone(), TextEffect::pop_wave())
    } else {
        (String::new(), TextEffect::None)
    };
    if banner.content != shown || banner.effect != effect {
        banner.content = shown;
        banner.effect = effect;
    }
}
