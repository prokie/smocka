//! Medieval Melee HUD: crosshair, hit/parry marker, HP & shield bars, active gear, weapon-rack
//! interact prompt, alive/team counter, sudden-death banner, and spectator hint.

use bevy::ecs::system::SystemParam;
use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId};

use crate::controls::InputDevice;
use crate::menu::callouts::{TextEffect, WorldPopupSpec, spawn_screen_callout, spawn_world_popup};
use crate::menu::hud::{HUD_BOTTOM_SAFE, HUD_PANEL_BG, HUD_PANEL_RADIUS, HUD_SHADOW};
use crate::minigames::melee::PHASE;
use crate::minigames::melee::body::{CombatState, Fighter, FighterState, Gear, Health};
use crate::minigames::melee::combat::{HitKind, MeleeCombatFeedback};
use crate::minigames::melee::loadout::Team;
use crate::minigames::melee::pickups::{WeaponRack, find_nearby_rack};
use crate::minigames::melee::spectate::Watched;
use crate::minigames::melee::zone::FireRing;
use crate::players::local_peer_id;

const HP_COLOR: Color = Color::srgb(0.86, 0.26, 0.26);
const SHIELD_COLOR: Color = Color::srgb(0.45, 0.72, 1.0);
const STAMINA_COLOR: Color = Color::srgb(0.42, 0.84, 0.42);
const STAMINA_LOW_COLOR: Color = Color::srgb(0.88, 0.56, 0.20);

#[derive(Resource, Default)]
struct HitMarker {
    remaining: f32,
    color: Color,
}

#[derive(Component)]
struct Crosshair;

#[derive(Component)]
struct HitMarkerUi;

#[derive(Component)]
struct StatusText;

#[derive(Component)]
struct GearText;

#[derive(Component)]
struct PromptText;

#[derive(Component)]
struct TopCounterText;

#[derive(Component)]
struct SuddenDeathBanner;

#[derive(Component)]
struct MeleeCallout;

#[derive(Component)]
struct HpFill;

#[derive(Component)]
struct ShieldFill;

#[derive(Component)]
struct StaminaFill;

pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HitMarker>();
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_observer(on_combat_feedback);
        app.add_systems(Update, update_hud.run_if(in_state(PHASE)));
    }
}

fn spawn_hud(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![
            (
                Crosshair,
                Pickable::IGNORE,
                Node {
                    width: px(6),
                    height: px(6),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.85)),
            ),
            (
                HitMarkerUi,
                Pickable::IGNORE,
                Text::new("X"),
                TextFont::from_font_size(22.0),
                TextColor(Color::srgb(1.0, 0.85, 0.25)),
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
                Visibility::Hidden,
            ),
        ],
    ));

    // Top-center alive counter & sudden death warning.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(6),
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![
            (
                TopCounterText,
                Pickable::IGNORE,
                Text::new(""),
                TextFont::from_font_size(20.0),
                TextColor(Color::WHITE),
                HUD_SHADOW,
                BackgroundColor(HUD_PANEL_BG),
                Node {
                    padding: UiRect::axes(px(14), px(6)),
                    border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                    ..default()
                },
            ),
            (
                SuddenDeathBanner,
                Pickable::IGNORE,
                Text::new("SUDDEN DEATH — FIRE RING CLOSING"),
                TextFont::from_font_size(16.0),
                TextColor(Color::srgb(1.0, 0.55, 0.22)),
                HUD_SHADOW,
                BackgroundColor(HUD_PANEL_BG),
                Node {
                    padding: UiRect::axes(px(12), px(4)),
                    border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                    ..default()
                },
                Visibility::Hidden,
            ),
        ],
    ));

    // Center-low interact prompt.
    commands.spawn((
        PromptText,
        Pickable::IGNORE,
        Text::new(""),
        TextFont::from_font_size(18.0),
        TextColor(Color::srgb(1.0, 0.90, 0.45)),
        HUD_SHADOW,
        Node {
            position_type: PositionType::Absolute,
            bottom: percent(22),
            left: percent(0),
            right: percent(0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
        DespawnOnExit(PHASE),
    ));

    // Bottom-left HP & Shield bars + Gear label (clear above the "Esc: menu" pill).
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(20),
            bottom: px(HUD_BOTTOM_SAFE),
            flex_direction: FlexDirection::Column,
            row_gap: px(6),
            padding: UiRect::all(px(12)),
            border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
            min_width: px(240),
            ..default()
        },
        BackgroundColor(HUD_PANEL_BG),
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![
            (
                StatusText,
                Pickable::IGNORE,
                Text::new(""),
                TextFont::from_font_size(14.0),
                TextColor(Color::srgb(0.85, 0.85, 0.90)),
            ),
            (
                Node {
                    width: px(220),
                    height: px(14),
                    border_radius: BorderRadius::all(px(4)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.2, 0.1, 0.1, 0.85)),
                Pickable::IGNORE,
                children![(
                    HpFill,
                    Pickable::IGNORE,
                    Node {
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    BackgroundColor(HP_COLOR),
                )],
            ),
            (
                Node {
                    width: px(220),
                    height: px(10),
                    border_radius: BorderRadius::all(px(4)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.1, 0.15, 0.25, 0.85)),
                Pickable::IGNORE,
                children![(
                    ShieldFill,
                    Pickable::IGNORE,
                    Node {
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    BackgroundColor(SHIELD_COLOR),
                )],
            ),
            (
                Node {
                    width: px(220),
                    height: px(8),
                    border_radius: BorderRadius::all(px(4)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.10, 0.22, 0.12, 0.85)),
                Pickable::IGNORE,
                children![(
                    StaminaFill,
                    Pickable::IGNORE,
                    Node {
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    BackgroundColor(STAMINA_COLOR),
                )],
            ),
            (
                GearText,
                Pickable::IGNORE,
                Text::new(""),
                TextFont::from_font_size(15.0),
                TextColor(Color::WHITE),
            ),
        ],
    ));
}

fn on_combat_feedback(
    trigger: On<MeleeCombatFeedback>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    existing_callouts: Query<Entity, With<MeleeCallout>>,
    mut marker: ResMut<HitMarker>,
    mut commands: Commands,
) {
    let event = trigger.event().0;
    let you = local_peer_id(&local_client);

    if you == Some(event.attacker) {
        marker.remaining = 0.22;
        marker.color = match event.kind {
            HitKind::Clean => Color::WHITE,
            HitKind::Blocked => Color::srgb(0.65, 0.80, 1.0),
            HitKind::Parried => Color::srgb(1.0, 0.88, 0.25),
            HitKind::ShieldBroken => Color::srgb(1.0, 0.55, 0.18),
            HitKind::KnockedOut => Color::srgb(1.0, 0.25, 0.25),
        };
    }

    if you == Some(event.attacker) || you == Some(event.defender) {
        let banner = match event.kind {
            HitKind::Parried => Some(("PARRY!", 42.0, Color::srgb(1.0, 0.90, 0.28), 1.05)),
            HitKind::ShieldBroken => {
                Some(("SHIELD BREAK!", 38.0, Color::srgb(1.0, 0.56, 0.18), 1.15))
            }
            HitKind::Clean | HitKind::Blocked | HitKind::KnockedOut => None,
        };
        if let Some((text, size, color, duration)) = banner {
            for entity in &existing_callouts {
                commands.entity(entity).despawn();
            }
            spawn_screen_callout(
                &mut commands,
                PHASE,
                MeleeCallout,
                text,
                size,
                color,
                TextEffect::impact_shake(),
                duration,
                24.0,
            );
        }
    }

    if you != Some(event.defender) {
        let popup = match event.kind {
            HitKind::Parried => Some(
                WorldPopupSpec::new(
                    "PARRY!",
                    event.position + Vec3::Y * 0.55,
                    Color::srgb(1.0, 0.90, 0.28),
                )
                .with_font_size(20.0)
                .with_duration(1.0)
                .with_effect(TextEffect::impact_shake()),
            ),
            HitKind::ShieldBroken => Some(
                WorldPopupSpec::new(
                    "GUARD BREAK!",
                    event.position + Vec3::Y * 0.55,
                    Color::srgb(1.0, 0.56, 0.18),
                )
                .with_font_size(20.0)
                .with_duration(1.1)
                .with_effect(TextEffect::impact_shake()),
            ),
            HitKind::KnockedOut => Some(
                WorldPopupSpec::new(
                    "KO!",
                    event.position + Vec3::Y * 0.65,
                    Color::srgb(1.0, 0.30, 0.28),
                )
                .with_font_size(24.0)
                .with_duration(1.35)
                .with_rise_speed(1.6)
                .with_effect(TextEffect::impact_shake()),
            ),
            HitKind::Clean | HitKind::Blocked => None,
        };
        if let Some(spec) = popup {
            spawn_world_popup(&mut commands, PHASE, spec);
        }
    }
}

type TopTextFilter = (
    With<TopCounterText>,
    Without<StatusText>,
    Without<GearText>,
    Without<PromptText>,
);
type StatusTextFilter = (
    With<StatusText>,
    Without<TopCounterText>,
    Without<GearText>,
    Without<PromptText>,
);
type GearTextFilter = (
    With<GearText>,
    Without<TopCounterText>,
    Without<StatusText>,
    Without<PromptText>,
);
type PromptTextFilter = (
    With<PromptText>,
    Without<TopCounterText>,
    Without<StatusText>,
    Without<GearText>,
);

type HpBarFilter = (With<HpFill>, Without<ShieldFill>, Without<StaminaFill>);
type ShieldBarFilter = (With<ShieldFill>, Without<HpFill>, Without<StaminaFill>);
type StaminaBarFilter = (With<StaminaFill>, Without<HpFill>, Without<ShieldFill>);

#[derive(SystemParam)]
struct HudBars<'w, 's> {
    hp: Query<'w, 's, &'static mut Node, HpBarFilter>,
    shield: Query<'w, 's, &'static mut Node, ShieldBarFilter>,
    stamina: Query<'w, 's, (&'static mut Node, &'static mut BackgroundColor), StaminaBarFilter>,
}

#[allow(clippy::too_many_arguments)]
fn update_hud(
    time: Res<Time>,
    device: Option<Res<InputDevice>>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<(
        &Fighter,
        &FighterState,
        &Health,
        &Gear,
        &CombatState,
        &Transform,
    )>,
    racks: Query<(Entity, &WeaponRack)>,
    ring: Option<Single<&FireRing>>,
    mut marker: ResMut<HitMarker>,
    mut marker_q: Query<(&mut Visibility, &mut TextColor), With<HitMarkerUi>>,
    mut top_q: Query<&mut Text, TopTextFilter>,
    mut banner_q: Query<&mut Visibility, (With<SuddenDeathBanner>, Without<HitMarkerUi>)>,
    mut status_q: Query<&mut Text, StatusTextFilter>,
    mut gear_q: Query<&mut Text, GearTextFilter>,
    mut prompt_q: Query<&mut Text, PromptTextFilter>,
    mut bars: HudBars,
) {
    let dt = time.delta_secs();
    marker.remaining = (marker.remaining - dt).max(0.0);
    for (mut vis, mut color) in &mut marker_q {
        *vis = if marker.remaining > 0.0 {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        color.0 = marker.color;
    }

    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, _, h, ..)| f.owner == you && h.is_alive())
    });

    let team_mode = fighters.iter().any(|(f, ..)| f.team.is_some());
    let top_label = if team_mode {
        let blue = fighters
            .iter()
            .filter(|(f, _, h, ..)| f.team == Some(Team::Blue) && h.is_alive())
            .count();
        let red = fighters
            .iter()
            .filter(|(f, _, h, ..)| f.team == Some(Team::Red) && h.is_alive())
            .count();
        format!("Blue {blue}  —  Red {red}")
    } else {
        let alive = fighters.iter().filter(|(_, _, h, ..)| h.is_alive()).count();
        format!("{alive} fighters standing")
    };
    for mut text in &mut top_q {
        if text.0 != top_label {
            text.0.clone_from(&top_label);
        }
    }

    let sd_active = ring.is_some_and(|r| r.active);
    for mut vis in &mut banner_q {
        *vis = if sd_active {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }

    let viewed = fighters.iter().find(|(f, _, h, ..)| {
        h.is_alive() && watched.sees_through(f, Some(f.owner) == you, own_alive)
    });
    if let Some((fighter, state, health, gear, combat, tf)) = viewed {
        let hp_pct = (health.remaining as f32 / health.max.max(1) as f32 * 100.0).clamp(0.0, 100.0);
        for mut node in &mut bars.hp {
            node.width = percent(hp_pct);
        }
        let sh_pct = if gear.shield_max_hp > 0 {
            (gear.shield_hp as f32 / gear.shield_max_hp as f32 * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        for mut node in &mut bars.shield {
            node.width = percent(sh_pct);
        }
        let stam_pct = (combat.stamina_fraction() * 100.0).clamp(0.0, 100.0);
        let stam_color = if combat.has_stamina_for(gear.weapon.stats().stamina_cost) {
            STAMINA_COLOR
        } else {
            STAMINA_LOW_COLOR
        };
        for (mut node, mut bg) in &mut bars.stamina {
            node.width = percent(stam_pct);
            bg.0 = stam_color;
        }
        let status = if own_alive {
            format!("HP {}/{}", health.remaining, health.max)
        } else {
            let hint = match device.as_deref().copied().unwrap_or_default() {
                InputDevice::KeyboardMouse => "A/D/Click to switch",
                InputDevice::Gamepad => "LB / RB to switch",
            };
            format!("Watching {} ({hint})", fighter.name)
        };
        for mut text in &mut status_q {
            if text.0 != status {
                text.0.clone_from(&status);
            }
        }
        let gear_str = match gear.shield {
            Some(s) => format!(
                "{}  ·  {} ({})",
                gear.weapon.name(),
                s.name(),
                gear.shield_hp
            ),
            None => gear.weapon.name().to_string(),
        };
        for mut text in &mut gear_q {
            if text.0 != gear_str {
                text.0.clone_from(&gear_str);
            }
        }
        let prompt = if own_alive {
            find_nearby_rack(tf.translation, state.yaw, racks.iter())
                .map(|(_, _, offer)| format!("[E] Pick up {}", offer.name()))
                .unwrap_or_default()
        } else {
            String::new()
        };
        for mut text in &mut prompt_q {
            if text.0 != prompt {
                text.0.clone_from(&prompt);
            }
        }
    }
}
