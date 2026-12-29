//! Swing and block progression, timed parries, shield breaking, and host-authoritative melee hit
//! resolution.

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::arena::MeleeLayer;
use super::body::{
    CombatState, Fighter, FighterState, Gear, Health, ResolvedSwing, eye_position, look_direction,
};
use super::config::{
    BLADE_GUARD_DAMAGE_SHARE, BLADE_PARRY_WINDOW_SECS, BLOCK_ARC_HALF_DEG, BLOCK_KNOCKBACK,
    GUARD_BREAK_STAGGER_SECS, PARRY_COOLDOWN_SECS, PARRY_KNOCKBACK, PARRY_STAGGER_SECS,
    PARRY_STAMINA_REFUND, PLAYER_CAPSULE_LENGTH, PLAYER_RADIUS, SHIELD_BREAK_STAGGER_SECS,
    STAMINA_BLOCK_REGEN_SHARE, STAMINA_MAX, STAMINA_REGEN_DELAY_SECS, STAMINA_REGEN_PER_SEC,
    STRIKE_BUFFER_SECS, WHIFF_REGEN_EXTRA_SECS,
};
use super::loadout::WeaponKind;
use super::melee_input::MeleeInput;
use super::round::MeleeDirector;
use super::{MeleeSystems, PHASE};
use smocka_shared::network::is_host;
use smocka_shared::party::PartyStats;
use smocka_shared::session::undecided;

/// Reliable ordered channel for Medieval Melee hit feedback and pickup events.
pub struct MeleeChannel;

/// Outcome of one melee strike against a defender.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitKind {
    Clean,
    Blocked,
    Parried,
    ShieldBroken,
    KnockedOut,
}

/// Host-to-client combat feedback message for sounds, particles, hit markers and kill feed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MeleeHitEvent {
    pub kind: HitKind,
    pub attacker: PeerId,
    pub defender: PeerId,
    pub weapon: WeaponKind,
    pub position: Vec3,
    pub damage: u32,
}

/// Local event fired on both host and joiners for every [`MeleeHitEvent`].
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct MeleeCombatFeedback(pub MeleeHitEvent);

/// Local event fired when any fighter starts a weapon swing.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwingStarted {
    pub fighter: PeerId,
    pub weapon: WeaponKind,
}

/// Registers melee networking channel, combat events, swing progression and hit resolution.
pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.add_channel::<MeleeChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<MeleeHitEvent>()
            .add_direction(NetworkDirection::ServerToClient);

        app.add_systems(
            FixedUpdate,
            (
                step_combat_states,
                resolve_melee_hits.run_if(is_host).run_if(undecided),
            )
                .chain()
                .in_set(MeleeSystems::Combat)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            receive_hit_events
                .run_if(in_state(PHASE))
                .run_if(not(is_host)),
        );
    }
}

pub(super) fn ticks_for(secs: f32, dt: f32) -> i32 {
    (secs / dt).ceil().max(1.0) as i32
}

/// Deterministic swing/block/stamina update run on host and predicted owner.
fn step_combat_states(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    rollback: Option<Res<Rollback>>,
    mut fighters: Query<(
        &Fighter,
        &Health,
        &Gear,
        &mut CombatState,
        &ActionState<MeleeInput>,
    )>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let tick = timeline.tick();
    let parry_cd_ticks = ticks_for(PARRY_COOLDOWN_SECS, dt);
    let regen_delay_ticks = ticks_for(STAMINA_REGEN_DELAY_SECS, dt);
    let buffer_ticks = ticks_for(STRIKE_BUFFER_SECS, dt);

    for (fighter, health, gear, mut combat, action) in &mut fighters {
        let input = action.0;
        if !health.is_alive() {
            combat.swing_start = None;
            combat.blocking = false;
            combat.block_start = None;
            combat.strike_buffer_until = None;
            combat.prev_strike = false;
            continue;
        }
        if combat.is_staggered(tick) {
            if combat.blocking {
                combat.parry_cooldown_until = Some(tick + parry_cd_ticks);
            }
            combat.blocking = false;
            combat.block_start = None;
            combat.strike_buffer_until = None;
            combat.prev_strike = input.strike;
            continue;
        }

        let strike_just_pressed = input.strike && !combat.prev_strike;
        combat.prev_strike = input.strike;
        if strike_just_pressed {
            combat.strike_buffer_until = Some(tick + buffer_ticks);
        }
        let wants_strike = combat
            .strike_buffer_until
            .is_some_and(|until| tick <= until);
        let stats = gear.weapon.stats();
        let swinging = combat.is_swinging(tick, dt);

        if wants_strike && combat.can_swing(tick, dt) && combat.has_stamina_for(stats.stamina_cost)
        {
            if combat.blocking {
                combat.parry_cooldown_until = Some(tick + parry_cd_ticks);
            }
            combat.swing_start = Some(tick);
            combat.swing_weapon = gear.weapon;
            combat.swing_side = if combat.swing_side >= 0 { -1 } else { 1 };
            combat.blocking = false;
            combat.block_start = None;
            combat.strike_buffer_until = None;
            combat.spend_stamina(stats.stamina_cost, tick, regen_delay_ticks);
            if rollback.is_none() {
                commands.trigger(SwingStarted {
                    fighter: fighter.owner,
                    weapon: gear.weapon,
                });
            }
        } else if input.block && !swinging {
            if !combat.blocking {
                combat.blocking = true;
                let can_parry = combat
                    .parry_cooldown_until
                    .is_none_or(|until| tick >= until);
                combat.block_start = can_parry.then_some(tick);
            }
        } else if combat.blocking {
            combat.blocking = false;
            combat.block_start = None;
            combat.parry_cooldown_until = Some(tick + parry_cd_ticks);
        }

        if combat.swing_phase(tick, dt).is_none()
            && combat.stamina < STAMINA_MAX
            && combat.stamina_regen_at.is_none_or(|at| tick >= at)
        {
            let rate = if combat.blocking {
                STAMINA_REGEN_PER_SEC * STAMINA_BLOCK_REGEN_SHARE
            } else {
                STAMINA_REGEN_PER_SEC
            };
            let gain = (rate * dt).round().max(1.0) as u16;
            combat.stamina = combat.stamina.saturating_add(gain).min(STAMINA_MAX);
        }
    }
}

/// Snapshot of a fighter used during hit resolution to satisfy the borrow checker cleanly.
struct FighterSnapshot {
    entity: Entity,
    owner: PeerId,
    fighter: Fighter,
    pos: Vec3,
    state: FighterState,
    gear: Gear,
    combat: CombatState,
    alive: bool,
}

/// Pure geometric check: is `defender_pos` within `reach` and `cone_half_deg` of an attack from
/// `attacker_eye` along `attacker_dir`?
pub fn in_melee_cone(
    attacker_eye: Vec3,
    attacker_dir: Vec3,
    defender_pos: Vec3,
    reach: f32,
    cone_half_deg: f32,
) -> Option<Vec3> {
    let half_seg = PLAYER_CAPSULE_LENGTH * 0.5;
    let bottom = defender_pos - Vec3::Y * half_seg;
    let top = defender_pos + Vec3::Y * half_seg;
    // Closest point on defender's capsule centerline to the eye-level attack ray.
    let seg_dir = top - bottom;
    let t = if seg_dir.length_squared() > 1e-6 {
        ((attacker_eye - bottom).dot(seg_dir) / seg_dir.length_squared()).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let closest = bottom + seg_dir * t;
    let to_target = closest - attacker_eye;
    let dist = to_target.length();
    if dist > reach + PLAYER_RADIUS || dist < 1e-4 {
        return None;
    }
    let cos_angle = attacker_dir.dot(to_target / dist);
    if cos_angle < cone_half_deg.to_radians().cos() {
        return None;
    }
    Some(closest)
}

/// Whether `defender`'s frontal guard covers an incoming attack originating at `attacker_pos`.
pub fn guard_covers_attack(defender_pos: Vec3, defender_yaw: f32, attacker_pos: Vec3) -> bool {
    let to_attacker = (attacker_pos - defender_pos).with_y(0.0);
    let Some(dir) = to_attacker.try_normalize() else {
        return true;
    };
    let forward = Vec3::new(-defender_yaw.sin(), 0.0, -defender_yaw.cos());
    forward.dot(dir) >= BLOCK_ARC_HALF_DEG.to_radians().cos()
}

/// Resolved effect of a melee strike against a single defender.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeOutcome {
    pub kind: HitKind,
    pub hp_damage: u32,
    pub shield_damage: u32,
    pub shield_broken: bool,
    pub parry: bool,
    pub block_stamina_cost: u16,
    pub knockback_dir: Vec3,
    pub knockback_speed: f32,
}

/// Pure rules for clean, blocked, parried, shield-broken and blade-guard outcomes.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_strike(
    weapon: WeaponKind,
    defender_gear: Gear,
    defender_blocking: bool,
    block_age_secs: f32,
    defender_staggered: bool,
    from_front: bool,
    attacker_pos: Vec3,
    defender_pos: Vec3,
    defender_hp: u32,
) -> StrikeOutcome {
    let stats = weapon.stats();
    let horiz = (defender_pos - attacker_pos).with_y(0.0);
    let kb_dir = horiz.try_normalize().unwrap_or(Vec3::NEG_Z);

    if defender_blocking && from_front && !defender_staggered {
        let parry_window = defender_gear
            .shield
            .map_or(BLADE_PARRY_WINDOW_SECS, |s| s.parry_window_secs());
        if block_age_secs <= parry_window {
            return StrikeOutcome {
                kind: HitKind::Parried,
                hp_damage: 0,
                shield_damage: 0,
                shield_broken: false,
                parry: true,
                block_stamina_cost: 0,
                knockback_dir: -kb_dir,
                knockback_speed: PARRY_KNOCKBACK,
            };
        }
        if defender_gear.shield.is_some() {
            if stats.shield_damage >= defender_gear.shield_hp {
                let overflow_hp = ((stats.damage as f32) * 0.35).round() as u32;
                let kind = if overflow_hp >= defender_hp {
                    HitKind::KnockedOut
                } else {
                    HitKind::ShieldBroken
                };
                return StrikeOutcome {
                    kind,
                    hp_damage: overflow_hp.min(defender_hp),
                    shield_damage: defender_gear.shield_hp,
                    shield_broken: true,
                    parry: false,
                    block_stamina_cost: 0,
                    knockback_dir: kb_dir,
                    knockback_speed: stats.knockback,
                };
            }
            return StrikeOutcome {
                kind: HitKind::Blocked,
                hp_damage: 0,
                shield_damage: stats.shield_damage,
                shield_broken: false,
                parry: false,
                block_stamina_cost: (stats.shield_damage as u16).saturating_mul(6),
                knockback_dir: kb_dir,
                knockback_speed: BLOCK_KNOCKBACK,
            };
        }
        // Blade guard (no shield): reduced damage passes through.
        let chip = ((stats.damage as f32) * BLADE_GUARD_DAMAGE_SHARE).round() as u32;
        let kind = if chip >= defender_hp {
            HitKind::KnockedOut
        } else {
            HitKind::Blocked
        };
        return StrikeOutcome {
            kind,
            hp_damage: chip.min(defender_hp),
            shield_damage: 0,
            shield_broken: false,
            parry: false,
            block_stamina_cost: (stats.damage as u16).saturating_mul(7),
            knockback_dir: kb_dir,
            knockback_speed: BLOCK_KNOCKBACK,
        };
    }

    let kind = if stats.damage >= defender_hp {
        HitKind::KnockedOut
    } else {
        HitKind::Clean
    };
    StrikeOutcome {
        kind,
        hp_damage: stats.damage.min(defender_hp),
        shield_damage: 0,
        shield_broken: false,
        parry: false,
        block_stamina_cost: 0,
        knockback_dir: kb_dir,
        knockback_speed: stats.knockback,
    }
}

type CombatFighterRow<'w> = (
    Entity,
    &'w Fighter,
    &'w Position,
    &'w mut FighterState,
    &'w mut Gear,
    &'w mut CombatState,
    &'w mut Health,
    &'w mut ResolvedSwing,
);

#[allow(clippy::too_many_arguments)]
fn resolve_melee_hits(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    spatial_query: SpatialQuery,
    mut fighters: Query<CombatFighterRow>,
    mut senders: Query<&mut MessageSender<MeleeHitEvent>, With<ClientOf>>,
    mut director: ResMut<MeleeDirector>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let tick = timeline.tick();
    let arena_filter = SpatialQueryFilter::from_mask(MeleeLayer::Arena);

    let snapshots: Vec<FighterSnapshot> = fighters
        .iter()
        .map(
            |(entity, f, pos, state, gear, combat, health, _)| FighterSnapshot {
                entity,
                owner: f.owner,
                fighter: f.clone(),
                pos: pos.0,
                state: *state,
                gear: *gear,
                combat: *combat,
                alive: health.is_alive(),
            },
        )
        .collect();

    let mut events_to_send: Vec<MeleeHitEvent> = Vec::new();

    for attacker in &snapshots {
        if !attacker.alive {
            continue;
        }
        let Some(swing_start) = attacker.combat.swing_start else {
            continue;
        };
        let stats = attacker.combat.swing_weapon.stats();
        let active_tick = swing_start + ticks_for(stats.windup_secs, dt);
        if tick < active_tick {
            continue;
        }
        let Ok((_, _, _, _, _, _, _, mut resolved)) = fighters.get_mut(attacker.entity) else {
            continue;
        };
        if resolved.0 == Some(swing_start) {
            continue;
        }
        resolved.0 = Some(swing_start);

        let eye = eye_position(attacker.pos);
        // Aim strikes horizontally at chest height so orbiting the third-person camera down never
        // makes narrow attacks (like the spear) whiff into the floor.
        let attack_origin = attacker.pos + Vec3::Y * 0.25;
        let dir = look_direction(attacker.state.yaw, 0.0);
        let mut hit_any = false;

        for defender in &snapshots {
            if defender.entity == attacker.entity || !defender.alive {
                continue;
            }
            if attacker.fighter.team.is_some() && attacker.fighter.team == defender.fighter.team {
                continue;
            }
            let Some(hit_point) = in_melee_cone(
                attack_origin,
                dir,
                defender.pos,
                stats.reach,
                stats.cone_half_angle_deg,
            ) else {
                continue;
            };
            // Ensure walls or pillars aren't blocking the strike.
            let to_hit = hit_point - eye;
            let dist = to_hit.length();
            if dist > 0.05
                && let Ok(ray_dir) = Dir3::new(to_hit / dist)
                && spatial_query
                    .cast_ray(eye, ray_dir, dist, true, &arena_filter)
                    .is_some()
            {
                continue;
            }

            let block_age = defender
                .combat
                .block_start
                .map_or(f32::INFINITY, |start| (tick - start).max(0) as f32 * dt);
            let from_front = guard_covers_attack(defender.pos, defender.state.yaw, attacker.pos);
            let current_hp = fighters
                .get(defender.entity)
                .map(|(_, _, _, _, _, _, h, _)| h.remaining)
                .unwrap_or(0);
            if current_hp == 0 {
                continue;
            }

            hit_any = true;
            let outcome = evaluate_strike(
                attacker.combat.swing_weapon,
                defender.gear,
                defender.combat.blocking,
                block_age,
                defender.combat.is_staggered(tick),
                from_front,
                attacker.pos,
                defender.pos,
                current_hp,
            );

            let mut event_kind = outcome.kind;

            if outcome.parry {
                if let Ok((_, _, _, mut a_state, _, mut a_combat, _, _)) =
                    fighters.get_mut(attacker.entity)
                {
                    a_combat.swing_start = None;
                    a_combat.stagger_until = Some(tick + ticks_for(PARRY_STAGGER_SECS, dt));
                    a_state.knockback = outcome.knockback_dir * outcome.knockback_speed;
                }
                if let Ok((_, _, _, _, _, mut d_combat, _, _)) = fighters.get_mut(defender.entity) {
                    d_combat.refund_stamina(PARRY_STAMINA_REFUND);
                    d_combat.parry_cooldown_until = None;
                }
            } else if let Ok((_, _, _, mut d_state, mut d_gear, mut d_combat, mut d_health, _)) =
                fighters.get_mut(defender.entity)
            {
                d_health.remaining = d_health.remaining.saturating_sub(outcome.hp_damage);
                d_state.knockback = outcome.knockback_dir * outcome.knockback_speed;
                if outcome.shield_broken {
                    d_gear.shield = None;
                    d_gear.shield_hp = 0;
                    d_gear.shield_max_hp = 0;
                    d_combat.blocking = false;
                    d_combat.block_start = None;
                    d_combat.parry_cooldown_until = Some(tick + ticks_for(PARRY_COOLDOWN_SECS, dt));
                    d_combat.stagger_until = Some(tick + ticks_for(SHIELD_BREAK_STAGGER_SECS, dt));
                } else if outcome.shield_damage > 0 {
                    d_gear.shield_hp = d_gear.shield_hp.saturating_sub(outcome.shield_damage);
                }
                if outcome.block_stamina_cost > 0 && !outcome.shield_broken && d_health.is_alive() {
                    d_combat.spend_stamina(
                        outcome.block_stamina_cost,
                        tick,
                        ticks_for(STAMINA_REGEN_DELAY_SECS, dt),
                    );
                    if d_combat.stamina == 0 {
                        d_combat.blocking = false;
                        d_combat.block_start = None;
                        d_combat.parry_cooldown_until =
                            Some(tick + ticks_for(PARRY_COOLDOWN_SECS, dt));
                        d_combat.stagger_until =
                            Some(tick + ticks_for(GUARD_BREAK_STAGGER_SECS, dt));
                        event_kind = HitKind::ShieldBroken;
                    }
                }
                if !d_health.is_alive() {
                    d_combat.swing_start = None;
                    d_combat.blocking = false;
                    director.record_elimination(defender.fighter.clone(), tick.0);
                    if let Some(stats) = party_stats.as_mut() {
                        stats.record_shot_hit(attacker.owner, defender.owner, true);
                    }
                    info!(
                        "{} ({:?}) knocked out {} ({:?}) with {}",
                        attacker.fighter.name,
                        attacker.owner,
                        defender.fighter.name,
                        defender.owner,
                        attacker.combat.swing_weapon.name()
                    );
                } else if outcome.hp_damage > 0
                    && let Some(stats) = party_stats.as_mut()
                {
                    stats.record_shot_hit(attacker.owner, defender.owner, false);
                }
            }

            let event = MeleeHitEvent {
                kind: event_kind,
                attacker: attacker.owner,
                defender: defender.owner,
                weapon: attacker.combat.swing_weapon,
                position: hit_point,
                damage: outcome.hp_damage,
            };
            events_to_send.push(event);
            commands.trigger(MeleeCombatFeedback(event));
        }

        if !hit_any
            && let Ok((_, _, _, _, _, mut a_combat, _, _)) = fighters.get_mut(attacker.entity)
        {
            let extra_ticks = ticks_for(WHIFF_REGEN_EXTRA_SECS, dt);
            let base = a_combat.stamina_regen_at.unwrap_or(tick);
            a_combat.stamina_regen_at = Some(base + extra_ticks);
        }
    }

    for event in events_to_send {
        for mut sender in &mut senders {
            sender.send::<MeleeChannel>(event);
        }
    }
}

fn receive_hit_events(
    mut receivers: Query<&mut MessageReceiver<MeleeHitEvent>, (With<Client>, Without<LinkOf>)>,
    mut commands: Commands,
) {
    for mut receiver in &mut receivers {
        for event in receiver.receive() {
            commands.trigger(MeleeCombatFeedback(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{HitKind, evaluate_strike, guard_covers_attack, in_melee_cone};
    use crate::body::{Gear, look_direction};
    use crate::loadout::{Loadout, ShieldKind, WeaponKind};

    #[test]
    fn melee_cone_hits_in_front_and_misses_behind_or_out_of_reach() {
        let eye = Vec3::new(0.0, 1.55, 0.0);
        let forward = Vec3::NEG_Z;
        assert!(in_melee_cone(eye, forward, Vec3::new(0.0, 0.9, -2.0), 2.35, 32.0).is_some());
        assert!(in_melee_cone(eye, forward, Vec3::new(0.0, 0.9, 2.0), 2.35, 32.0).is_none());
        assert!(in_melee_cone(eye, forward, Vec3::new(0.0, 0.9, -5.0), 2.35, 32.0).is_none());
    }

    #[test]
    fn parry_block_shield_break_and_clean_hit_rules_work() {
        let knight = Gear::from_loadout(Loadout::Knight);
        let from_front =
            guard_covers_attack(Vec3::new(0.0, 0.0, -2.0), std::f32::consts::PI, Vec3::ZERO);
        assert!(from_front);

        // Timed parry inside Buckler/Heater window.
        let parry = evaluate_strike(
            WeaponKind::Longsword,
            knight,
            true,
            0.05,
            false,
            true,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -2.0),
            100,
        );
        assert_eq!(parry.kind, HitKind::Parried);
        assert!(parry.parry);
        assert_eq!(parry.hp_damage, 0);
        assert_eq!(parry.block_stamina_cost, 0);

        // Late block absorbs damage into shield and costs defender stamina.
        let blocked = evaluate_strike(
            WeaponKind::Longsword,
            knight,
            true,
            0.40,
            false,
            true,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -2.0),
            100,
        );
        assert_eq!(blocked.kind, HitKind::Blocked);
        assert_eq!(blocked.hp_damage, 0);
        assert_eq!(
            blocked.shield_damage,
            WeaponKind::Longsword.stats().shield_damage
        );
        assert!(blocked.block_stamina_cost > 0);

        // Blade guard (no shield) takes chip damage and costs stamina.
        let berserker = Gear::from_loadout(Loadout::Berserker);
        let blade_block = evaluate_strike(
            WeaponKind::Longsword,
            berserker,
            true,
            0.40,
            false,
            true,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -2.0),
            100,
        );
        assert_eq!(blade_block.kind, HitKind::Blocked);
        assert!(blade_block.hp_damage > 0);
        assert!(blade_block.block_stamina_cost > 0);

        // Clean unblocked hit costs no block stamina.
        let clean = evaluate_strike(
            WeaponKind::Longsword,
            knight,
            false,
            f32::INFINITY,
            false,
            true,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -2.0),
            100,
        );
        assert_eq!(clean.kind, HitKind::Clean);
        assert_eq!(clean.block_stamina_cost, 0);

        // Battle axe breaks a low-HP shield and deals overflow damage.
        let worn = Gear {
            shield: Some(ShieldKind::Buckler),
            shield_hp: 20,
            shield_max_hp: 50,
            ..knight
        };
        let broken = evaluate_strike(
            WeaponKind::BattleAxe,
            worn,
            true,
            0.40,
            false,
            true,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -2.0),
            100,
        );
        assert_eq!(broken.kind, HitKind::ShieldBroken);
        assert!(broken.shield_broken);
        assert!(broken.hp_damage > 0);
    }

    #[test]
    fn horizontal_strike_cone_hits_flat_and_ramp_targets() {
        let spear = WeaponKind::Spear.stats();
        let origin = Vec3::new(0.0, 0.9, 0.0) + Vec3::Y * 0.25;
        let dir = look_direction(0.0, 0.0);

        // Close-range target on flat ground is hit even with Spear's narrow cone.
        let close = Vec3::new(0.0, 0.9, -1.2);
        assert!(
            in_melee_cone(origin, dir, close, spear.reach, spear.cone_half_angle_deg).is_some()
        );

        // Target slightly up a ramp stays inside the cone.
        let on_ramp = Vec3::new(0.0, 1.45, -2.0);
        assert!(
            in_melee_cone(origin, dir, on_ramp, spear.reach, spear.cone_half_angle_deg).is_some()
        );
    }
}
