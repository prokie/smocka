//! Icefall Keep's HUD: how far the night has come and how the keep is doing on top, this player's
//! hero in the corner, everyone's points at the side, and what the help button would do.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline, PeerId};

use crate::PHASE;
use crate::body::{Deeds, Hero, Tally, Vitals};
use crate::combat::{Help, help_at};
use crate::config::{RETURN_SECS, WAVES};
use crate::embers::EmberKind;
use crate::foes::{Foe, FoeHealth, FoeKind};
use crate::happenings::{Happened, Happening};
use crate::hazards::Omen;
use crate::heroes::HeroKind;
use crate::round::{Night, Siege, Theme};
use crate::spectate::Watched;
use crate::visuals::hazards::ember_color;
use smocka_shared::controls::{Controls, InputDevice, Verb};
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::world_bar::health_bar_color;
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::callouts::{
    TextEffect, WorldPopupSpec, spawn_screen_callout, spawn_world_popup,
};
use smocka_shared::ui::hud::{
    HUD_BOTTOM_SAFE, HUD_EDGE_MARGIN, HUD_PANEL_BG, HUD_PANEL_RADIUS, HUD_TOP_SAFE, hud_panel_node,
    hud_text,
};

const PALE: Color = Color::srgb(0.84, 0.90, 1.0);
const NIGHT_COLOR: Color = Color::srgb(0.42, 0.56, 1.0);
const DAWN_COLOR: Color = Color::srgb(1.0, 0.76, 0.40);
const GATE_COLOR: Color = Color::srgb(0.86, 0.60, 0.36);
const FIRE_COLOR: Color = Color::srgb(1.0, 0.50, 0.20);
const BELL_COLOR: Color = Color::srgb(1.0, 0.82, 0.38);
const SPECIAL_COLOR: Color = Color::srgb(0.46, 0.84, 1.0);
const FROST_COLOR: Color = Color::srgb(0.40, 0.80, 1.0);
const ALARM_COLOR: Color = Color::srgb(1.0, 0.36, 0.32);
const CROWN_COLOR: Color = Color::srgb(1.0, 0.78, 0.36);
const GROOVE: Color = Color::srgba(0.02, 0.04, 0.09, 0.80);
/// Below this share, the gate's and the Heartfire's bars blink.
const IN_DANGER: f32 = 0.30;
const MOST_ROWS: usize = 8;

/// A bar, by what it shows.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Gauge {
    Night,
    Gate,
    Heartfire,
    Bell,
    Health,
    Special,
    Boss,
}

/// A line of text, by what it says.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Wave,
    Clock,
    Gate,
    Heartfire,
    Bell,
    Hero,
    Special,
    Blaze,
    Boss,
    Prompt,
    Down,
    DownHint,
}

/// A line of the scoreboard, from the top.
#[derive(Component)]
struct Row(usize);

#[derive(Component)]
struct BossPanel;

#[derive(Component)]
struct HeroPanel;

#[derive(Component)]
struct HitMark;

#[derive(Component)]
struct Announcement;

/// How long ago this player last hit something and got knocked out, in seconds.
#[derive(Resource)]
struct Recent {
    hit: f32,
    killed: bool,
    down: f32,
}

impl Default for Recent {
    fn default() -> Self {
        Self {
            hit: f32::INFINITY,
            killed: false,
            down: 0.0,
        }
    }
}

pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Recent>();
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_observer(announce);
        app.add_systems(
            Update,
            (read_gauges, read_lines, keep_score, mark_hits, show_panels).run_if(in_state(PHASE)),
        );
    }
}

/// A bar `width` by `height` pixels.
fn gauge(kind: Gauge, width: Val, height: f32, color: Color) -> impl Bundle {
    (
        Node {
            width,
            height: px(height),
            border_radius: BorderRadius::all(px(height / 2.0)),
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(GROOVE),
        Pickable::IGNORE,
        children![(
            kind,
            Node {
                width: percent(100),
                height: percent(100),
                border_radius: BorderRadius::all(px(height / 2.0)),
                ..default()
            },
            BackgroundColor(color),
            Pickable::IGNORE,
        )],
    )
}

fn line(kind: Line, size: f32, color: Color) -> impl Bundle {
    (kind, hud_text("", size, color), TextLayout::no_wrap())
}

/// A name over a bar, taking up its share of a row.
fn labelled(line_kind: Line, kind: Gauge, color: Color) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: px(0),
            row_gap: px(3),
            ..default()
        },
        Pickable::IGNORE,
        children![
            line(line_kind, 13.0, PALE),
            gauge(kind, percent(100), 9.0, color),
        ],
    )
}

fn row(gap: f32) -> Node {
    Node {
        width: percent(100),
        flex_direction: FlexDirection::Row,
        justify_content: JustifyContent::SpaceBetween,
        column_gap: px(gap),
        ..default()
    }
}

/// Something as wide as the screen, with what's in it in the middle.
fn across(top: Val, bottom: Val) -> Node {
    Node {
        position_type: PositionType::Absolute,
        top,
        bottom,
        width: percent(100),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: px(8),
        ..default()
    }
}

fn spawn_hud(mut recent: ResMut<Recent>, mut commands: Commands) {
    *recent = Recent::default();
    let root = || (Pickable::IGNORE, DespawnOnExit(PHASE));

    // The night, and how the keep is doing.
    commands.spawn((
        across(px(12), auto()),
        root(),
        children![
            (
                Node {
                    width: px(470),
                    row_gap: px(7),
                    ..hud_panel_node(16.0, 9.0)
                },
                BackgroundColor(HUD_PANEL_BG),
                Pickable::IGNORE,
                children![
                    (
                        row(12.0),
                        Pickable::IGNORE,
                        children![
                            line(Line::Wave, 18.0, Color::WHITE),
                            line(Line::Clock, 18.0, PALE)
                        ],
                    ),
                    gauge(Gauge::Night, percent(100), 7.0, NIGHT_COLOR),
                    (
                        row(16.0),
                        Pickable::IGNORE,
                        children![
                            labelled(Line::Gate, Gauge::Gate, GATE_COLOR),
                            labelled(Line::Heartfire, Gauge::Heartfire, FIRE_COLOR),
                            labelled(Line::Bell, Gauge::Bell, BELL_COLOR),
                        ],
                    ),
                ],
            ),
            (
                BossPanel,
                Node {
                    width: px(560),
                    row_gap: px(4),
                    align_items: AlignItems::Center,
                    ..hud_panel_node(14.0, 7.0)
                },
                BackgroundColor(HUD_PANEL_BG),
                Pickable::IGNORE,
                Visibility::Hidden,
                children![
                    line(Line::Boss, 16.0, FROST_COLOR),
                    gauge(Gauge::Boss, percent(100), 13.0, FROST_COLOR),
                ],
            ),
        ],
    ));

    // The crosshair.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        root(),
        children![
            (
                Node {
                    width: px(6),
                    height: px(6),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.88)),
                Pickable::IGNORE,
            ),
            (
                HitMark,
                hud_text("X", 22.0, Color::WHITE),
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
                Visibility::Hidden,
            ),
        ],
    ));

    // What the help button does, and being knocked out.
    commands.spawn((
        across(auto(), percent(21)),
        root(),
        children![
            line(Line::Down, 34.0, ALARM_COLOR),
            line(Line::DownHint, 18.0, PALE),
            line(Line::Prompt, 19.0, Color::srgb(1.0, 0.90, 0.52)),
        ],
    ));

    // This player's hero.
    commands.spawn((
        HeroPanel,
        Node {
            position_type: PositionType::Absolute,
            left: px(HUD_EDGE_MARGIN),
            bottom: px(HUD_BOTTOM_SAFE),
            width: px(286),
            row_gap: px(6),
            ..hud_panel_node(14.0, 11.0)
        },
        BackgroundColor(HUD_PANEL_BG),
        root(),
        children![
            line(Line::Hero, 16.0, Color::WHITE),
            line(Line::Blaze, 14.0, ember_color(EmberKind::Blaze)),
            gauge(Gauge::Health, percent(100), 15.0, health_bar_color(1.0)),
            gauge(Gauge::Special, percent(100), 9.0, SPECIAL_COLOR),
            line(Line::Special, 14.0, PALE),
        ],
    ));

    // Who has done most for the keep.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(HUD_EDGE_MARGIN),
                top: px(HUD_TOP_SAFE),
                row_gap: px(3),
                min_width: px(190),
                border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                ..hud_panel_node(12.0, 8.0)
            },
            BackgroundColor(HUD_PANEL_BG),
            root(),
        ))
        .with_children(|board| {
            for index in 0..MOST_ROWS {
                board.spawn((
                    Row(index),
                    hud_text("", 14.0, PALE),
                    TextLayout::no_wrap(),
                    Node {
                        display: Display::None,
                        ..default()
                    },
                ));
            }
        });
}

/// How long is left, as "4:05".
fn clock(secs: f32) -> String {
    let secs = secs.max(0.0).ceil() as u32;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn percentage(share: f32) -> String {
    // It's only at 0 when there's nothing left.
    format!("{}%", (share.clamp(0.0, 1.0) * 100.0).ceil() as u32)
}

/// The Colossus, or else the champion that has lost the most: who's on top of the screen, and how
/// much health they have left, from 0 to 1.
fn biggest<'a>(foes: impl Iterator<Item = (&'a Foe, &'a FoeHealth)>) -> Option<(Foe, f32)> {
    foes.filter(|(foe, _)| foe.champion || foe.kind == FoeKind::Colossus)
        .map(|(foe, health)| (*foe, health.0 / foe.max_health))
        .min_by(|(a, left_a), (b, left_b)| {
            let small = |foe: &Foe| foe.kind != FoeKind::Colossus;
            small(a).cmp(&small(b)).then(left_a.total_cmp(left_b))
        })
}

type NightClock<'w> = (&'w StartTick, &'w Night, &'w Siege);

/// How bright something in danger is `now`.
fn blink(now: f32) -> f32 {
    0.5 + 0.5 * (now * 7.0).sin()
}

#[allow(clippy::too_many_arguments)]
fn read_gauges(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    watched: Res<Watched>,
    clock: Option<Single<NightClock>>,
    heroes: Query<(&Hero, &Vitals, &Deeds)>,
    foes: Query<(&Foe, &FoeHealth)>,
    mut gauges: Query<(&Gauge, &mut Node, &mut BackgroundColor)>,
) {
    let Some(clock) = clock else {
        return;
    };
    let (start, night, siege) = clock.into_inner();
    let (tick, dt) = (timeline.tick(), fixed.timestep().as_secs_f32());
    let passed = night.passed(*start, tick);
    let hero = heroes
        .iter()
        .find(|(hero, ..)| Some(hero.owner) == watched.0);
    let now = time.elapsed_secs();
    let warned = |share: f32, color: Color| {
        if share < IN_DANGER {
            color.mix(&ALARM_COLOR, blink(now))
        } else {
            color
        }
    };
    for (gauge, mut node, mut color) in &mut gauges {
        let (share, shown) = match gauge {
            Gauge::Night => (passed, NIGHT_COLOR.mix(&DAWN_COLOR, passed.powi(2))),
            Gauge::Gate => {
                let share = siege.gate_share();
                let danger = if siege.gate_broken { 0.0 } else { share };
                (share, warned(danger, GATE_COLOR))
            }
            Gauge::Heartfire => {
                let share = siege.heart / siege.heart_max;
                (share, warned(share, FIRE_COLOR))
            }
            Gauge::Bell if siege.bell >= 1.0 => {
                (1.0, BELL_COLOR.mix(&Color::WHITE, 0.6 * blink(now)))
            }
            Gauge::Bell => (siege.bell, BELL_COLOR.mix(&Color::BLACK, 0.25)),
            Gauge::Health => {
                let share = hero.map_or(0.0, |(_, vitals, _)| vitals.health / vitals.max);
                (share, health_bar_color(share))
            }
            Gauge::Special => {
                let share = hero.map_or(0.0, |(hero, _, deeds)| {
                    deeds.special_ready(hero.kind, tick, dt)
                });
                let dim = if share < 1.0 { 0.45 } else { 0.0 };
                (share, SPECIAL_COLOR.mix(&Color::BLACK, dim))
            }
            Gauge::Boss => biggest(foes.iter()).map_or((0.0, FROST_COLOR), |(foe, share)| {
                let color = if foe.champion {
                    CROWN_COLOR
                } else {
                    FROST_COLOR
                };
                (share, color)
            }),
        };
        let width = percent(share.clamp(0.0, 1.0) * 100.0);
        if node.width != width {
            node.width = width;
        }
        color.set_if_neq(BackgroundColor(shown));
    }
}

/// Which button does `verb`, as this player has it.
fn key(controls: Option<&Controls>, device: InputDevice, verb: Verb) -> String {
    let bound = controls.and_then(|c| c.hud_label(Minigame::IcefallKeep, verb, device));
    bound.unwrap_or_else(|| {
        match (verb, device) {
            (Verb::Block, InputDevice::KeyboardMouse) => "Right Click",
            (Verb::Block, InputDevice::Gamepad) => "LT",
            (_, InputDevice::KeyboardMouse) => "E",
            (_, InputDevice::Gamepad) => "X",
        }
        .into()
    })
}

#[allow(clippy::too_many_arguments)]
fn read_lines(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    controls: Option<Res<Controls>>,
    device: Option<Res<InputDevice>>,
    watched: Res<Watched>,
    you: Query<&LocalId, (With<Client>, With<Connected>)>,
    clock_of_night: Option<Single<NightClock>>,
    heroes: Query<(&Hero, &Vitals, &Deeds, &Transform)>,
    foes: Query<(&Foe, &FoeHealth)>,
    mut recent: ResMut<Recent>,
    mut lines: Query<(&Line, &mut Text, &mut TextColor)>,
) {
    let Some(clock_of_night) = clock_of_night else {
        return;
    };
    let (start, night, siege) = clock_of_night.into_inner();
    let (tick, dt) = (timeline.tick(), fixed.timestep().as_secs_f32());
    let you = local_peer_id(&you);
    let device = device.as_deref().copied().unwrap_or_default();
    let controls = controls.as_deref();
    let seen = heroes
        .iter()
        .find(|(hero, ..)| Some(hero.owner) == watched.0);
    let own = seen.filter(|(hero, ..)| Some(hero.owner) == you);
    let is_down = own.is_some_and(|(_, vitals, ..)| !vitals.is_up());
    recent.down = if is_down {
        recent.down + time.delta_secs()
    } else {
        0.0
    };
    let help = own.filter(|_| !is_down).and_then(|(hero, _, _, at)| {
        let downed = heroes
            .iter()
            .filter(|(other, vitals, ..)| !vitals.is_up() && other.owner != hero.owner)
            .map(|(other, _, _, at)| (other.owner, at.translation));
        help_at(at.translation, siege, downed)
    });
    let boss = biggest(foes.iter()).map(|(foe, _)| foe);
    for (line, mut text, mut color) in &mut lines {
        let says = match line {
            Line::Boss => boss.map_or(String::new(), |foe| {
                let name = foe.kind.name().to_uppercase();
                if foe.champion {
                    color.set_if_neq(TextColor(CROWN_COLOR));
                    format!("CROWNED {name}")
                } else {
                    color.set_if_neq(TextColor(FROST_COLOR));
                    name
                }
            }),
            Line::Blaze => {
                let left = seen.map_or(0, |(_, vitals, ..)| vitals.blaze_left(tick));
                if left > 0 {
                    format!("BLAZE  x2 damage  {:.0} s", (left as f32 * dt).ceil())
                } else {
                    String::new()
                }
            }
            Line::Wave if siege.wave == 0 => "The horde gathers".into(),
            Line::Wave if siege.wave >= WAVES => "Last wave".into(),
            Line::Wave => format!("Wave {} of {WAVES}", siege.wave),
            Line::Clock => {
                let secs = night.ticks as f32 * dt * (1.0 - night.passed(*start, tick));
                format!("{} until dawn", clock(secs))
            }
            Line::Gate if siege.gate_broken => "Gate  BROKEN".into(),
            Line::Gate => format!("Gate  {}", percentage(siege.gate_share())),
            Line::Heartfire => {
                format!("Heartfire  {}", percentage(siege.heart / siege.heart_max))
            }
            Line::Bell if siege.bell >= 1.0 => "Great Bell  RING IT!".into(),
            Line::Bell => format!("Great Bell  {}%", (siege.bell * 100.0) as u32),
            Line::Hero => seen.map_or(String::new(), |(hero, vitals, ..)| {
                let health = vitals.health.ceil() as u32;
                let kind = hero.kind.name();
                if own.is_some() {
                    format!("{kind}   {health} / {}", vitals.max as u32)
                } else {
                    let hint = controls.map_or(String::new(), |c| {
                        c.switch_player_hint(Minigame::IcefallKeep, device)
                    });
                    format!("{} ({kind})   {hint}", hero.name)
                }
            }),
            Line::Special => own.map_or(String::new(), |(hero, _, deeds, _)| {
                let name = hero.kind.special_name();
                let ready = deeds.special_ready(hero.kind, tick, dt);
                if ready >= 1.0 {
                    format!("[{}] {name}", key(controls, device, Verb::Block))
                } else {
                    let left = (1.0 - ready) * hero.kind.stats().special_cooldown_secs;
                    format!("{name} in {:.0} s", left.ceil())
                }
            }),
            Line::Prompt => help.map_or(String::new(), |help| {
                let button = key(controls, device, Verb::Interact);
                match help {
                    Help::Revive(friend) => {
                        let name = heroes
                            .iter()
                            .find(|(hero, ..)| hero.owner == friend)
                            .map_or("them", |(hero, ..)| &hero.name);
                        format!("Hold [{button}] to get {name} up")
                    }
                    Help::RingBell => format!("[{button}] Ring the Great Bell"),
                    Help::Mend if siege.gate_broken => {
                        format!("Hold [{button}] to raise the gate again")
                    }
                    Help::Mend => format!("Hold [{button}] to mend the gate"),
                }
            }),
            Line::Down if is_down => "YOU'RE DOWN!".into(),
            Line::DownHint if is_down => own.map_or(String::new(), |(_, vitals, ..)| {
                if vitals.revival > 0.0 {
                    format!("Getting up... {}", percentage(vitals.revival))
                } else {
                    let left = (RETURN_SECS - recent.down).max(0.0).ceil();
                    format!("A friend can get you up. Otherwise you're back in {left} s")
                }
            }),
            Line::Down | Line::DownHint => String::new(),
        };
        if text.0 != says {
            text.0 = says;
        }
    }
}

/// Everyone by points, the most first.
fn ranked<'a>(
    heroes: impl Iterator<Item = (&'a Hero, &'a Tally, bool)>,
) -> Vec<(PeerId, String, u8)> {
    let mut all: Vec<_> = heroes.collect();
    all.sort_by_key(|(hero, tally, _)| (std::cmp::Reverse(tally.points), hero.owner));
    all.into_iter()
        .map(|(hero, tally, up)| {
            let down = if up { "" } else { "  (down)" };
            let says = format!("{:>5}  {}{down}", tally.points, hero.name);
            (hero.owner, says, hero.color)
        })
        .collect()
}

fn keep_score(
    heroes: Query<(&Hero, &Tally, &Vitals)>,
    mut rows: Query<(&Row, &mut Text, &mut TextColor, &mut Node)>,
) {
    let ranked = ranked(
        heroes
            .iter()
            .map(|(hero, tally, vitals)| (hero, tally, vitals.is_up())),
    );
    for (Row(index), mut text, mut color, mut node) in &mut rows {
        let row = ranked.get(*index);
        let display = if row.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        if let Some((_, says, tint)) = row {
            if text.0 != *says {
                text.0.clone_from(says);
            }
            color.set_if_neq(TextColor(player_color(*tint)));
        }
    }
}

fn mark_hits(
    time: Res<Time>,
    mut recent: ResMut<Recent>,
    mut marks: Query<(&mut Visibility, &mut TextColor), With<HitMark>>,
) {
    recent.hit += time.delta_secs();
    let lasts = if recent.killed { 0.26 } else { 0.14 };
    for (mut visibility, mut color) in &mut marks {
        visibility.set_if_neq(if recent.hit < lasts {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        color.set_if_neq(TextColor(if recent.killed {
            ALARM_COLOR
        } else {
            Color::WHITE
        }));
    }
}

fn show_panels(
    watched: Res<Watched>,
    foes: Query<&Foe>,
    mut boss: Query<&mut Visibility, (With<BossPanel>, Without<HeroPanel>)>,
    mut hero: Query<&mut Visibility, (With<HeroPanel>, Without<BossPanel>)>,
) {
    let shown = |yes: bool| {
        if yes {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        }
    };
    let fights = foes
        .iter()
        .any(|foe| foe.champion || foe.kind == FoeKind::Colossus);
    for mut visibility in &mut boss {
        visibility.set_if_neq(shown(fights));
    }
    for mut visibility in &mut hero {
        visibility.set_if_neq(shown(watched.0.is_some()));
    }
}

/// What's written large when `happening` does, if it matters to everyone: the words, their size and
/// colour, and for how long.
fn headline(happening: Happening) -> Option<(String, f32, Color, f32)> {
    Some(match happening {
        Happening::Wave { number, .. } if number >= WAVES => {
            ("THE GLACIER COLOSSUS COMES!".into(), 40.0, FROST_COLOR, 3.2)
        }
        Happening::Wave { number, theme } => {
            let what = match theme {
                Theme::Mixed => "",
                Theme::Swarm => ": THE SWARM",
                Theme::Wings => ": WINGS OVER THE WALL",
                Theme::Siege => ": GATEBREAKERS",
                Theme::Barrage => ": SLUSH AND SONG",
            };
            (format!("WAVE {number}{what}"), 40.0, PALE, 2.4)
        }
        Happening::Omen(Omen::Icefall) => (
            "ICE IS BREAKING OFF THE FALLS!".into(),
            36.0,
            FROST_COLOR,
            2.4,
        ),
        Happening::Omen(Omen::Blizzard) => ("A BLIZZARD ROLLS IN!".into(), 36.0, Color::WHITE, 2.4),
        Happening::Omen(Omen::Burrow) => (
            "THEY'RE DIGGING INTO THE YARD!".into(),
            36.0,
            ALARM_COLOR,
            2.6,
        ),
        Happening::Omen(Omen::Flare) => (
            "The Heartfire flares: grab an ember!".into(),
            32.0,
            FIRE_COLOR,
            2.8,
        ),
        Happening::Roar { .. } => ("THE COLOSSUS ROARS!".into(), 42.0, FROST_COLOR, 2.4),
        Happening::GateBroke => ("THE GATE IS BROKEN!".into(), 40.0, ALARM_COLOR, 2.4),
        Happening::GateStands => ("The gate stands again".into(), 30.0, GATE_COLOR, 1.8),
        Happening::BellReady => ("THE GREAT BELL IS READY!".into(), 34.0, BELL_COLOR, 2.6),
        Happening::BellRang { .. } => ("AVALANCHE!".into(), 46.0, Color::WHITE, 2.0),
        Happening::Dawn => ("DAWN BREAKS!".into(), 54.0, DAWN_COLOR, 4.0),
        Happening::Fell => ("THE KEEP HAS FALLEN".into(), 46.0, ALARM_COLOR, 4.0),
        _ => return None,
    })
}

fn announce(
    trigger: On<Happened>,
    you: Query<&LocalId, (With<Client>, With<Connected>)>,
    heroes: Query<&Hero>,
    announced: Query<Entity, With<Announcement>>,
    mut recent: ResMut<Recent>,
    mut commands: Commands,
) {
    let you = local_peer_id(&you);
    let happening = trigger.event().0;
    if let Some((words, size, color, secs)) = headline(happening) {
        for entity in &announced {
            commands.entity(entity).despawn();
        }
        spawn_screen_callout(
            &mut commands,
            PHASE,
            Announcement,
            words,
            size,
            color,
            TextEffect::impact_shake(),
            secs,
            25.0,
        );
    }
    let popup = match happening {
        Happening::FoeHurt {
            kind,
            at,
            damage,
            by,
            killed,
        } if by.is_some() && by == you => {
            recent.hit = 0.0;
            recent.killed = killed;
            let up = kind.stats().height + 0.3;
            let color = if killed { BELL_COLOR } else { Color::WHITE };
            let size = if killed { 20.0 } else { 16.0 };
            let words = format!("{}", damage.ceil() as u32);
            Some(WorldPopupSpec::new(words, at + Vec3::Y * up, color).with_font_size(size))
        }
        Happening::HeroUp {
            hero,
            at,
            by: Some(by),
        } if Some(by) == you || Some(hero) == you => {
            let friend = if Some(by) == you { hero } else { by };
            let name = heroes
                .iter()
                .find(|other| other.owner == friend)
                .map_or("A friend", |hero| &hero.name);
            let words = if Some(by) == you {
                format!("{name} is back up!")
            } else {
                format!("{name} got you up!")
            };
            Some(WorldPopupSpec::new(words, at + Vec3::Y, DAWN_COLOR).with_font_size(20.0))
        }
        Happening::EmberTaken { hero, kind, at } if Some(hero) == you => {
            let words = match kind {
                EmberKind::Blaze => "BLAZE! Double damage",
                EmberKind::Warmth => "WARMTH! Everyone nearby heals",
                EmberKind::SecondWind => "SECOND WIND! Special ready",
            };
            let color = ember_color(kind);
            Some(WorldPopupSpec::new(words, at + Vec3::Y * 1.2, color).with_font_size(22.0))
        }
        Happening::Special {
            kind: HeroKind::Warden,
            at,
            ..
        } => {
            Some(WorldPopupSpec::new("RALLY!", at + Vec3::Y * 1.3, BELL_COLOR).with_font_size(20.0))
        }
        _ => None,
    };
    if let Some(popup) = popup {
        spawn_world_popup(&mut commands, PHASE, popup.with_duration(0.85));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_counts_down_in_minutes_and_seconds() {
        for (secs, says) in [
            (300.0, "5:00"),
            (299.2, "5:00"),
            (65.0, "1:05"),
            (0.0, "0:00"),
        ] {
            assert_eq!(clock(secs), says);
        }
        assert_eq!(clock(-3.0), "0:00");
    }

    #[test]
    fn a_gate_that_still_stands_never_shows_zero() {
        assert_eq!(percentage(0.001), "1%");
        assert_eq!(percentage(0.0), "0%");
        assert_eq!(percentage(1.0), "100%");
    }

    #[test]
    fn the_colossus_comes_before_champions_and_those_before_nobody() {
        let foe = |kind, champion| Foe {
            kind,
            max_health: 100.0,
            champion,
            born: lightyear::prelude::Tick(0),
        };
        let (brute, crowned) = (foe(FoeKind::Brute, false), foe(FoeKind::Brute, true));
        let (spitter, boss) = (foe(FoeKind::Spitter, true), foe(FoeKind::Colossus, false));
        let (full, hurt) = (FoeHealth(100.0), FoeHealth(40.0));
        assert_eq!(biggest([(&brute, &hurt)].into_iter()), None);
        let champions = [(&crowned, &full), (&spitter, &hurt), (&brute, &hurt)];
        assert_eq!(biggest(champions.into_iter()), Some((spitter, 0.4)));
        let all = [(&spitter, &hurt), (&boss, &full)];
        assert_eq!(biggest(all.into_iter()), Some((boss, 1.0)));
    }

    #[test]
    fn the_scoreboard_goes_by_points() {
        let hero = |id: u64, name: &str| Hero {
            owner: PeerId::Netcode(id),
            name: name.into(),
            color: 0,
            kind: HeroKind::Warden,
        };
        let tally = |points| Tally {
            points,
            ..default()
        };
        let (ann, bo) = (hero(1, "Ann"), hero(2, "Bo"));
        let (few, many) = (tally(10), tally(250));
        let rows = ranked([(&ann, &few, true), (&bo, &many, false)].into_iter());
        assert_eq!(rows[0].0, bo.owner);
        assert!(rows[0].1.contains("Bo  (down)"));
        assert!(rows[1].1.contains("10  Ann"));
    }
}
