//! Swing and block progression, timed parries, shield breaking, and host-authoritative melee hit
//! resolution.

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::arena::MeleeLayer;
use super::body::{CombatState, Fighter, FighterState, Gear, Health, ResolvedSwing, eye_position};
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

/// Radius of the cutting blade capsule used for swept active-frame hit detection (metres).
pub const BLADE_RADIUS: f32 = 0.14;
/// Distance from the fighter's chest origin to the start of the active blade/head (metres), so
/// targets standing behind the attacker are never clipped by the hilt.
pub const BLADE_MIN_REACH: f32 = 0.25;

/// Easing curve shared by swept blade hit detection and knight swing visuals during
/// [`SwingPhase::Active`](super::body::SwingPhase::Active).
pub fn active_sweep_curve(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Ordering key along a swing's sweep so multiple targets touched within the same tick are
/// resolved in physical contact order (nearest-first for Spear thrusts, starting-edge-first for
/// slashes).
fn hit_order_key(
    weapon: WeaponKind,
    attack_origin: Vec3,
    attacker_yaw: f32,
    swing_side: i8,
    hit_point: Vec3,
) -> f32 {
    let rel_xz = Vec2::new(hit_point.x - attack_origin.x, hit_point.z - attack_origin.z);
    let forward = Vec2::new(-attacker_yaw.sin(), -attacker_yaw.cos());
    if weapon == WeaponKind::Spear {
        return rel_xz.dot(forward);
    }
    let left = Vec2::new(-attacker_yaw.cos(), attacker_yaw.sin());
    let side = if swing_side >= 0 { 1.0 } else { -1.0 };
    rel_xz.dot(left).atan2(rel_xz.dot(forward)) * side
}

/// Pure geometric test: does `weapon`'s blade sweeping across normalized active-phase progress
/// `[prev_t, curr_t]` from `attack_origin` along `attacker_yaw` (with `swing_side` `+1`
/// right-to-left or `-1` left-to-right) intersect the defender capsule at `defender_pos`?
///
/// Slashing weapons sweep a blade capsule across `±cone_half_angle_deg`; [`WeaponKind::Spear`]
/// thrusts straight forward along `attacker_yaw` from the hilt out to `reach`. Returns the
/// contact point on the defender capsule when hit.
pub fn swept_blade_hit(
    weapon: WeaponKind,
    attack_origin: Vec3,
    attacker_yaw: f32,
    swing_side: i8,
    prev_t: f32,
    curr_t: f32,
    defender_pos: Vec3,
) -> Option<Vec3> {
    let stats = weapon.stats();
    let max_tip = (stats.reach - BLADE_RADIUS).max(BLADE_MIN_REACH);
    let s0 = active_sweep_curve(prev_t.min(curr_t));
    let s1 = active_sweep_curve(prev_t.max(curr_t));

    let half_seg = PLAYER_CAPSULE_LENGTH * 0.5;
    let clamped_y = attack_origin
        .y
        .clamp(defender_pos.y - half_seg, defender_pos.y + half_seg);
    let defender_closest = Vec3::new(defender_pos.x, clamped_y, defender_pos.z);

    let rel_xz = Vec2::new(
        defender_closest.x - attack_origin.x,
        defender_closest.z - attack_origin.z,
    );
    let forward = Vec2::new(-attacker_yaw.sin(), -attacker_yaw.cos());
    let left = Vec2::new(-attacker_yaw.cos(), attacker_yaw.sin());

    let blade_point = if weapon == WeaponKind::Spear {
        let tip = BLADE_MIN_REACH + (max_tip - BLADE_MIN_REACH) * s1;
        let along = rel_xz.dot(forward).clamp(BLADE_MIN_REACH, tip);
        Vec3::new(
            attack_origin.x + forward.x * along,
            attack_origin.y,
            attack_origin.z + forward.y * along,
        )
    } else {
        let side = if swing_side >= 0 { 1.0 } else { -1.0 };
        let half_arc = stats.cone_half_angle_deg.to_radians();
        let a0 = (-1.0 + 2.0 * s0) * half_arc * side;
        let a1 = (-1.0 + 2.0 * s1) * half_arc * side;
        let (arc_min, arc_max) = if a0 <= a1 { (a0, a1) } else { (a1, a0) };

        let local_fwd = rel_xz.dot(forward);
        let local_left = rel_xz.dot(left);
        let target_angle = local_left.atan2(local_fwd);
        let clamped_angle = target_angle.clamp(arc_min, arc_max);
        let blade_dir = forward * clamped_angle.cos() + left * clamped_angle.sin();
        let along = rel_xz.dot(blade_dir).clamp(BLADE_MIN_REACH, max_tip);
        Vec3::new(
            attack_origin.x + blade_dir.x * along,
            attack_origin.y,
            attack_origin.z + blade_dir.y * along,
        )
    };

    let hit_radius = PLAYER_RADIUS + BLADE_RADIUS;
    (blade_point.distance_squared(defender_closest) <= hit_radius * hit_radius)
        .then_some(defender_closest)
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
        let Some(swing_start) = attacker.combat.swing_start.filter(|_| attacker.alive) else {
            if let Ok((_, _, _, _, _, _, _, mut resolved)) = fighters.get_mut(attacker.entity)
                && resolved.swing_start.is_some()
            {
                *resolved = ResolvedSwing::default();
            }
            continue;
        };
        let stats = attacker.combat.swing_weapon.stats();
        let elapsed = (tick - swing_start).max(0) as f32 * dt;
        if elapsed < stats.windup_secs {
            continue;
        }
        let active_elapsed = elapsed - stats.windup_secs;
        let curr_t = (active_elapsed / stats.active_secs.max(1e-4)).clamp(0.0, 1.0);
        let finishing = active_elapsed >= stats.active_secs;

        let (prev_t, already_hit) = {
            let Ok((_, _, _, _, _, a_combat, a_health, mut resolved)) =
                fighters.get_mut(attacker.entity)
            else {
                continue;
            };
            // Skip if an earlier resolution on this same tick knocked out or parried this attacker.
            if !a_health.is_alive() || a_combat.swing_start != Some(swing_start) {
                continue;
            }
            if resolved.swing_start != Some(swing_start) {
                resolved.swing_start = Some(swing_start);
                resolved.swept_t = 0.0;
                resolved.hit_defenders.clear();
                resolved.finished = false;
            }
            if resolved.finished {
                continue;
            }
            let prev = resolved.swept_t;
            resolved.swept_t = curr_t;
            (prev, resolved.hit_defenders.clone())
        };

        let eye = eye_position(attacker.pos);
        // Aim strikes horizontally at chest height so orbiting the third-person camera down never
        // makes narrow attacks (like the spear) whiff into the floor.
        let attack_origin = attacker.pos + Vec3::Y * 0.25;
        let mut newly_hit: Vec<Entity> = Vec::new();
        let mut swing_stopped = false;

        // Collect all defenders intersected during this tick's sweep and sort them in physical
        // contact order so stop-on-block / Spear stop-on-hit always resolves the earliest target.
        let mut candidates: Vec<(usize, Vec3, f32)> = Vec::new();
        for (idx, defender) in snapshots.iter().enumerate() {
            if defender.entity == attacker.entity || !defender.alive {
                continue;
            }
            if attacker.fighter.team.is_some() && attacker.fighter.team == defender.fighter.team {
                continue;
            }
            if already_hit.contains(&defender.entity) {
                continue;
            }
            let Some(hit_point) = swept_blade_hit(
                attacker.combat.swing_weapon,
                attack_origin,
                attacker.state.yaw,
                attacker.combat.swing_side,
                prev_t,
                curr_t,
                defender.pos,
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
            let order = hit_order_key(
                attacker.combat.swing_weapon,
                attack_origin,
                attacker.state.yaw,
                attacker.combat.swing_side,
                hit_point,
            );
            candidates.push((idx, hit_point, order));
        }
        candidates.sort_by(|(idx_a, pt_a, ord_a), (idx_b, pt_b, ord_b)| {
            ord_a
                .total_cmp(ord_b)
                .then_with(|| {
                    pt_a.distance_squared(attack_origin)
                        .total_cmp(&pt_b.distance_squared(attack_origin))
                })
                .then_with(|| snapshots[*idx_a].owner.cmp(&snapshots[*idx_b].owner))
        });

        for (defender_idx, hit_point, _) in candidates {
            let defender = &snapshots[defender_idx];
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

            newly_hit.push(defender.entity);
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

            // Stop the swing on a parry, an intact block (shield break still cleaves through), or
            // any Spear thrust contact.
            if outcome.parry
                || event_kind == HitKind::Blocked
                || attacker.combat.swing_weapon == WeaponKind::Spear
            {
                swing_stopped = true;
                break;
            }
        }

        if let Ok((_, _, _, _, _, mut a_combat, _, mut resolved)) =
            fighters.get_mut(attacker.entity)
        {
            resolved.hit_defenders.extend(newly_hit);
            if swing_stopped {
                resolved.finished = true;
            } else if finishing {
                resolved.finished = true;
                if resolved.hit_defenders.is_empty() {
                    let extra_ticks = ticks_for(WHIFF_REGEN_EXTRA_SECS, dt);
                    let base = a_combat.stamina_regen_at.unwrap_or(tick);
                    a_combat.stamina_regen_at = Some(base + extra_ticks);
                }
            }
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

    use super::{HitKind, evaluate_strike, guard_covers_attack, swept_blade_hit};
    use crate::body::Gear;
    use crate::loadout::{Loadout, ShieldKind, WeaponKind};

    #[test]
    fn swept_blade_hits_in_front_and_misses_behind_or_out_of_reach() {
        let origin = Vec3::new(0.0, 1.15, 0.0);
        assert!(
            swept_blade_hit(
                WeaponKind::Longsword,
                origin,
                0.0,
                1,
                0.0,
                1.0,
                Vec3::new(0.0, 0.9, -2.0),
            )
            .is_some()
        );
        assert!(
            swept_blade_hit(
                WeaponKind::Longsword,
                origin,
                0.0,
                1,
                0.0,
                1.0,
                Vec3::new(0.0, 0.9, 2.0),
            )
            .is_none()
        );
        assert!(
            swept_blade_hit(
                WeaponKind::Longsword,
                origin,
                0.0,
                1,
                0.0,
                1.0,
                Vec3::new(0.0, 0.9, -5.0),
            )
            .is_none()
        );
    }

    #[test]
    fn slash_sweeps_progressively_from_starting_side_to_follow_through() {
        let origin = Vec3::new(0.0, 1.15, 0.0);
        // Facing -Z with swing_side = +1 sweeps from +X (right) toward -X (left).
        let right_target = Vec3::new(1.1, 0.9, -1.9);
        let left_target = Vec3::new(-1.1, 0.9, -1.9);

        // Early in Active, the blade hits the right side but hasn't reached the left yet.
        assert!(
            swept_blade_hit(
                WeaponKind::Greatsword,
                origin,
                0.0,
                1,
                0.0,
                0.08,
                right_target,
            )
            .is_some()
        );
        assert!(
            swept_blade_hit(
                WeaponKind::Greatsword,
                origin,
                0.0,
                1,
                0.0,
                0.08,
                left_target,
            )
            .is_none()
        );

        // Later in Active, the blade reaches the left side.
        assert!(
            swept_blade_hit(
                WeaponKind::Greatsword,
                origin,
                0.0,
                1,
                0.35,
                0.75,
                left_target,
            )
            .is_some()
        );

        // Opposite swing_side (-1) sweeps left-to-right instead.
        assert!(
            swept_blade_hit(
                WeaponKind::Greatsword,
                origin,
                0.0,
                -1,
                0.0,
                0.08,
                left_target,
            )
            .is_some()
        );
        assert!(
            swept_blade_hit(
                WeaponKind::Greatsword,
                origin,
                0.0,
                -1,
                0.0,
                0.08,
                right_target,
            )
            .is_none()
        );
    }

    #[test]
    fn spear_thrust_extends_forward_over_active_window_and_hits_ramps() {
        let origin = Vec3::new(0.0, 1.15, 0.0);
        let close = Vec3::new(0.0, 0.9, -1.2);
        let far = Vec3::new(0.0, 0.9, -3.1);
        let on_ramp = Vec3::new(0.0, 1.45, -2.0);

        // Early thrust doesn't reach far target yet.
        assert!(swept_blade_hit(WeaponKind::Spear, origin, 0.0, 1, 0.0, 0.12, far).is_none());
        // Full extension hits close, far, and slightly elevated ramp targets.
        assert!(swept_blade_hit(WeaponKind::Spear, origin, 0.0, 1, 0.0, 1.0, close).is_some());
        assert!(swept_blade_hit(WeaponKind::Spear, origin, 0.0, 1, 0.4, 1.0, far).is_some());
        assert!(swept_blade_hit(WeaponKind::Spear, origin, 0.0, 1, 0.0, 1.0, on_ramp).is_some());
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
    fn active_window_hits_once_when_blade_sweeps_over_target_and_penalizes_full_whiffs_once() {
        use avian3d::prelude::{Physics, PhysicsTime, Position};
        use bevy::ecs::system::RunSystemOnce;
        use bevy::prelude::*;
        use lightyear::prelude::{LocalTimeline, PeerId};
        use smocka_shared::network::NetworkPlugin;
        use smocka_shared::physics::PhysicsPlugin;

        use super::{resolve_melee_hits, ticks_for};
        use crate::body::{CombatState, Fighter, FighterState, Health, ResolvedSwing};
        use crate::config::{STAMINA_REGEN_DELAY_SECS, WHIFF_REGEN_EXTRA_SECS};
        use crate::round::MeleeDirector;

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.insert_resource(MeleeDirector::default());
        app.finish();
        app.cleanup();
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);
        let step = app.world().resource::<Time<Fixed>>().timestep();
        app.world_mut()
            .resource_mut::<Time<Fixed>>()
            .advance_by(step);

        let dt = app.world().resource::<Time<Fixed>>().delta_secs();
        let swing_start = app.world().resource::<LocalTimeline>().tick();
        let weapon = WeaponKind::Greatsword;
        let stats = weapon.stats();
        let regen_base = swing_start + ticks_for(STAMINA_REGEN_DELAY_SECS, dt);

        let attacker = app
            .world_mut()
            .spawn((
                Fighter {
                    owner: PeerId::Netcode(1),
                    name: "A".into(),
                    color: 0,
                    team: None,
                },
                Position(Vec3::new(0.0, 0.9, 0.0)),
                FighterState {
                    yaw: 0.0,
                    ..FighterState::facing_center(Vec3::new(0.0, 0.0, 1.0))
                },
                Gear::from_loadout(Loadout::Berserker),
                CombatState {
                    swing_start: Some(swing_start),
                    swing_weapon: weapon,
                    swing_side: 1, // sweeps +X (right) -> -X (left)
                    stamina_regen_at: Some(regen_base),
                    ..default()
                },
                Health::full(100),
                ResolvedSwing::default(),
            ))
            .id();

        // Defender stands on the follow-through (-X) side of the Greatsword arc.
        let defender = app
            .world_mut()
            .spawn((
                Fighter {
                    owner: PeerId::Netcode(2),
                    name: "B".into(),
                    color: 1,
                    team: None,
                },
                Position(Vec3::new(-1.1, 0.9, -1.9)),
                FighterState::facing_center(Vec3::new(-1.1, 0.0, -1.9)),
                Gear::from_loadout(Loadout::Knight),
                CombatState::default(),
                Health::full(100),
                ResolvedSwing::default(),
            ))
            .id();

        let windup_ticks = ticks_for(stats.windup_secs, dt);
        let active_ticks = ticks_for(stats.active_secs, dt);

        // First active tick: blade is still on the +X side, so defender on -X is unharmed.
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(windup_ticks);
        app.world_mut().run_system_once(resolve_melee_hits).unwrap();
        assert_eq!(app.world().get::<Health>(defender).unwrap().remaining, 100);

        // Step through the rest of Active + several Recovery ticks: defender is hit exactly once.
        for _ in 1..=(active_ticks + 5) {
            app.world_mut()
                .resource_mut::<LocalTimeline>()
                .apply_delta(1);
            app.world_mut().run_system_once(resolve_melee_hits).unwrap();
        }
        assert_eq!(
            app.world().get::<Health>(defender).unwrap().remaining,
            100 - stats.damage,
            "defender should take exactly one hit across the entire active window"
        );
        // Because the swing connected, no whiff penalty is added.
        assert_eq!(
            app.world()
                .get::<CombatState>(attacker)
                .unwrap()
                .stamina_regen_at,
            Some(regen_base)
        );

        // Now move defender out of reach and start a second swing that whiffs completely.
        app.world_mut().get_mut::<Position>(defender).unwrap().0 = Vec3::new(0.0, 0.9, -10.0);
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(20);
        let swing2 = app.world().resource::<LocalTimeline>().tick();
        let regen2 = swing2 + ticks_for(STAMINA_REGEN_DELAY_SECS, dt);
        {
            let mut combat = app.world_mut().get_mut::<CombatState>(attacker).unwrap();
            combat.swing_start = Some(swing2);
            combat.stamina_regen_at = Some(regen2);
        }
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(windup_ticks);
        for _ in 0..=(active_ticks + 5) {
            app.world_mut().run_system_once(resolve_melee_hits).unwrap();
            app.world_mut()
                .resource_mut::<LocalTimeline>()
                .apply_delta(1);
        }
        assert_eq!(
            app.world()
                .get::<CombatState>(attacker)
                .unwrap()
                .stamina_regen_at,
            Some(regen2 + ticks_for(WHIFF_REGEN_EXTRA_SECS, dt)),
            "a full whiff adds WHIFF_REGEN_EXTRA_SECS exactly once after Active finishes"
        );
    }

    #[test]
    fn intact_block_and_spear_stop_swings_while_shield_break_cleaves_through() {
        use avian3d::prelude::{Physics, PhysicsTime, Position};
        use bevy::ecs::system::RunSystemOnce;
        use bevy::prelude::*;
        use lightyear::prelude::{LocalTimeline, PeerId};
        use smocka_shared::network::NetworkPlugin;
        use smocka_shared::physics::PhysicsPlugin;

        use super::{resolve_melee_hits, ticks_for};
        use crate::body::{CombatState, Fighter, FighterState, Health, ResolvedSwing};
        use crate::round::MeleeDirector;

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.insert_resource(MeleeDirector::default());
        app.finish();
        app.cleanup();
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);
        let step = app.world().resource::<Time<Fixed>>().timestep();
        app.world_mut()
            .resource_mut::<Time<Fixed>>()
            .advance_by(step);
        let dt = app.world().resource::<Time<Fixed>>().delta_secs();

        // Advance past parry window so a blocker spawned at tick 0 is late-blocking (not parrying).
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(60);

        let spawn_fighter = |app: &mut App, id: u64, pos: Vec3, yaw: f32, loadout: Loadout| {
            app.world_mut()
                .spawn((
                    Fighter {
                        owner: PeerId::Netcode(id),
                        name: format!("P{id}"),
                        color: id as u8,
                        team: None,
                    },
                    Position(pos),
                    FighterState {
                        yaw,
                        ..FighterState::facing_center(Vec3::new(pos.x, 0.0, pos.z))
                    },
                    Gear::from_loadout(loadout),
                    CombatState::default(),
                    Health::full(100),
                    ResolvedSwing::default(),
                ))
                .id()
        };

        let attacker = spawn_fighter(
            &mut app,
            1,
            Vec3::new(0.0, 0.9, 0.0),
            0.0,
            Loadout::Berserker,
        );
        // Blocker on the +X (starting) side of a right-to-left Greatsword slash; unblocked ally on -X.
        let blocker = spawn_fighter(
            &mut app,
            2,
            Vec3::new(0.9, 0.9, -1.9),
            std::f32::consts::PI,
            Loadout::Knight,
        );
        let bystander = spawn_fighter(
            &mut app,
            3,
            Vec3::new(-0.9, 0.9, -1.9),
            std::f32::consts::PI,
            Loadout::Knight,
        );

        // Blocker has held block long enough to be past the parry window.
        let old_block_tick = app.world().resource::<LocalTimeline>().tick() - 50;
        {
            let mut c = app.world_mut().get_mut::<CombatState>(blocker).unwrap();
            c.blocking = true;
            c.block_start = Some(old_block_tick);
        }

        // Case 1: Intact Heater shield catches the Greatsword swing -> bystander stays untouched.
        let gs = WeaponKind::Greatsword.stats();
        let swing1 = app.world().resource::<LocalTimeline>().tick();
        {
            let mut c = app.world_mut().get_mut::<CombatState>(attacker).unwrap();
            c.swing_start = Some(swing1);
            c.swing_weapon = WeaponKind::Greatsword;
            c.swing_side = 1;
        }
        let windup = ticks_for(gs.windup_secs, dt);
        let active = ticks_for(gs.active_secs, dt);
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(windup);
        for _ in 0..=(active + 2) {
            app.world_mut().run_system_once(resolve_melee_hits).unwrap();
            app.world_mut()
                .resource_mut::<LocalTimeline>()
                .apply_delta(1);
        }
        assert!(
            app.world().get::<Gear>(blocker).unwrap().shield_hp < ShieldKind::Heater.max_hp(),
            "blocker's shield should have absorbed the hit"
        );
        assert_eq!(
            app.world().get::<Health>(bystander).unwrap().remaining,
            100,
            "intact shield block should stop the slash before hitting the bystander"
        );

        // Case 2: Low-HP shield breaks on Greatsword hit -> swing cleaves through into bystander.
        app.world_mut().get_mut::<Gear>(blocker).unwrap().shield_hp = 10;
        let swing2 = app.world().resource::<LocalTimeline>().tick();
        {
            let mut c = app.world_mut().get_mut::<CombatState>(attacker).unwrap();
            c.swing_start = Some(swing2);
            c.swing_weapon = WeaponKind::Greatsword;
            c.swing_side = 1;
        }
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(windup);
        for _ in 0..=(active + 2) {
            app.world_mut().run_system_once(resolve_melee_hits).unwrap();
            app.world_mut()
                .resource_mut::<LocalTimeline>()
                .apply_delta(1);
        }
        assert!(
            app.world().get::<Gear>(blocker).unwrap().shield.is_none(),
            "blocker's shield should shatter"
        );
        assert_eq!(
            app.world().get::<Health>(bystander).unwrap().remaining,
            100 - gs.damage,
            "breaking a shield should let the slash cleave through to the bystander"
        );

        // Case 3: Spear thrust stops on the first fighter in line and spares the one behind.
        app.world_mut()
            .get_mut::<Health>(blocker)
            .unwrap()
            .remaining = 100;
        app.world_mut()
            .get_mut::<Health>(bystander)
            .unwrap()
            .remaining = 100;
        app.world_mut()
            .get_mut::<CombatState>(blocker)
            .unwrap()
            .blocking = false;
        app.world_mut().get_mut::<Position>(blocker).unwrap().0 = Vec3::new(0.0, 0.9, -1.4);
        app.world_mut().get_mut::<Position>(bystander).unwrap().0 = Vec3::new(0.0, 0.9, -2.5);
        let sp = WeaponKind::Spear.stats();
        let swing3 = app.world().resource::<LocalTimeline>().tick();
        {
            let mut c = app.world_mut().get_mut::<CombatState>(attacker).unwrap();
            c.swing_start = Some(swing3);
            c.swing_weapon = WeaponKind::Spear;
        }
        app.world_mut()
            .resource_mut::<LocalTimeline>()
            .apply_delta(ticks_for(sp.windup_secs, dt));
        for _ in 0..=(ticks_for(sp.active_secs, dt) + 2) {
            app.world_mut().run_system_once(resolve_melee_hits).unwrap();
            app.world_mut()
                .resource_mut::<LocalTimeline>()
                .apply_delta(1);
        }
        assert_eq!(
            app.world().get::<Health>(blocker).unwrap().remaining,
            100 - sp.damage,
            "nearest fighter should take the Spear hit"
        );
        assert_eq!(
            app.world().get::<Health>(bystander).unwrap().remaining,
            100,
            "Spear thrust should stop on the first target hit"
        );

        // Case 4: Clearing swing_start eagerly clears ResolvedSwing.
        app.world_mut()
            .get_mut::<CombatState>(attacker)
            .unwrap()
            .swing_start = None;
        app.world_mut().run_system_once(resolve_melee_hits).unwrap();
        let resolved = app.world().get::<ResolvedSwing>(attacker).unwrap();
        assert!(resolved.swing_start.is_none());
        assert!(resolved.hit_defenders.is_empty());
    }
}
