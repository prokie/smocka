//! Fallen Wizards: when a fighter is knocked out in Medieval Melee, they ascend above the arena
//! as a spectral floating wizard who can cast dramatic, non-damaging arena spells (Arcane Meteor,
//! Gravity Vortex, and Frostquake) to launch, pull, slow, and stun living fighters and send the
//! battlefield flying.

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::arena::MeleeLayer;
use super::body::{CombatState, Fighter, FighterState, Health, look_direction};
use super::combat::{MeleeChannel, ticks_for};
use super::config::{
    ARENA_HALF_X, ARENA_HALF_Z, FROSTQUAKE_COOLDOWN_SECS, FROSTQUAKE_IMPACT_DELAY_SECS,
    FROSTQUAKE_KNOCKBACK_HORIZ, FROSTQUAKE_KNOCKBACK_UP, FROSTQUAKE_RADIUS, FROSTQUAKE_SLOW_PCT,
    FROSTQUAKE_SLOW_SECS, FROSTQUAKE_STUN_RADIUS, FROSTQUAKE_STUN_SECS, METEOR_COOLDOWN_SECS,
    METEOR_IMPACT_DELAY_SECS, METEOR_KNOCKBACK_HORIZ, METEOR_KNOCKBACK_UP, METEOR_RADIUS,
    METEOR_STUN_SECS, VORTEX_COOLDOWN_SECS, VORTEX_DURATION_SECS, VORTEX_END_POP_HORIZ,
    VORTEX_END_POP_UP, VORTEX_PULL_SPEED, VORTEX_RADIUS, VORTEX_SLOW_PCT, VORTEX_SWIRL_SPEED,
    WIZARD_AIM_LIFT_Y, WIZARD_AIM_RANGE, WIZARD_AIM_SHOULDER_X, WIZARD_ASCEND_SPEED,
    WIZARD_BOUNDS_MARGIN, WIZARD_FLY_SPEED, WIZARD_MAX_Y, WIZARD_MIN_Y, WIZARD_START_Y,
};
use super::melee_input::MeleeInput;
use super::{MeleeSystems, PHASE};
use smocka_shared::network::{Simulated, is_host};

/// Which chaotic non-damaging spell a fallen wizard casts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpellKind {
    /// Sky-falling arcane meteor: brief telegraph, then massive world-heaving blast that launches
    /// fighters skyward and stuns them.
    #[default]
    Meteor,
    /// Swirling gravity cyclone: pulls fighters inward and around while slowing them, then bursts
    /// outward on collapse.
    Vortex,
    /// Glacial seismic shatter: erupts giant ice spires, deeply slows fighters in a wide ring, and
    /// stuns anyone near the epicenter.
    Frostquake,
}

impl SpellKind {
    pub const ALL: [SpellKind; 3] = [SpellKind::Meteor, SpellKind::Vortex, SpellKind::Frostquake];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Meteor => "Meteor",
            Self::Vortex => "Vortex",
            Self::Frostquake => "Frostquake",
        }
    }

    pub const fn cooldown_secs(self) -> f32 {
        match self {
            Self::Meteor => METEOR_COOLDOWN_SECS,
            Self::Vortex => VORTEX_COOLDOWN_SECS,
            Self::Frostquake => FROSTQUAKE_COOLDOWN_SECS,
        }
    }

    pub const fn radius(self) -> f32 {
        match self {
            Self::Meteor => METEOR_RADIUS,
            Self::Vortex => VORTEX_RADIUS,
            Self::Frostquake => FROSTQUAKE_RADIUS,
        }
    }
}

/// Lifecycle phase of a broadcasted wizard spell.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellPhase {
    /// Spell just cast (meteor telegraph & fall, vortex cyclone start, or frostquake lightning).
    Cast,
    /// Spell impact / detonation (meteor explosion, vortex collapse pop, or frostquake shatter).
    Impact,
}

/// Host-to-client message describing a wizard spell cast or impact for world-movement VFX & audio.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct WizardSpellEvent {
    pub kind: SpellKind,
    pub phase: SpellPhase,
    pub caster: PeerId,
    pub caster_color: u8,
    pub origin: Vec3,
    pub target: Vec3,
}

/// Local event triggered on both host and joiners for every [`WizardSpellEvent`].
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct LocalWizardSpell(pub WizardSpellEvent);

/// Replicated, predicted floating wizard state attached to every [`Fighter`]. Inactive while the
/// fighter is alive; activates immediately when their health hits zero.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct WizardState {
    pub active: bool,
    pub position: Vec3,
    pub meteor_ready_at: Option<Tick>,
    pub vortex_ready_at: Option<Tick>,
    pub frost_ready_at: Option<Tick>,
    pub prev_strike: bool,
    pub prev_block: bool,
    pub prev_interact: bool,
    pub last_cast_tick: Option<Tick>,
    pub last_cast_spell: SpellKind,
}

impl WizardState {
    /// Ready tick for `spell`, if on cooldown.
    pub const fn ready_at(self, spell: SpellKind) -> Option<Tick> {
        match spell {
            SpellKind::Meteor => self.meteor_ready_at,
            SpellKind::Vortex => self.vortex_ready_at,
            SpellKind::Frostquake => self.frost_ready_at,
        }
    }

    /// Whether `spell` is off cooldown on `tick`.
    pub fn is_ready(self, spell: SpellKind, tick: Tick) -> bool {
        self.ready_at(spell).is_none_or(|ready| tick >= ready)
    }

    /// Remaining cooldown fraction in `0.0..=1.0` (`0.0` = ready, `1.0` = just cast).
    pub fn cooldown_fraction(self, spell: SpellKind, tick: Tick, dt: f32) -> f32 {
        let Some(ready) = self.ready_at(spell) else {
            return 0.0;
        };
        if tick >= ready {
            return 0.0;
        }
        let remaining_secs = (ready - tick).max(0) as f32 * dt;
        (remaining_secs / spell.cooldown_secs().max(1e-4)).clamp(0.0, 1.0)
    }

    fn set_ready_at(&mut self, spell: SpellKind, ready: Tick) {
        match spell {
            SpellKind::Meteor => self.meteor_ready_at = Some(ready),
            SpellKind::Vortex => self.vortex_ready_at = Some(ready),
            SpellKind::Frostquake => self.frost_ready_at = Some(ready),
        }
    }
}

impl Ease for WizardState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            if !start.active || !end.active {
                return end;
            }
            WizardState {
                position: start.position.lerp(end.position, t),
                ..end
            }
        })
    }
}

/// Host-only marker tracking the last `last_cast_tick` already spawned by this wizard.
#[derive(Component, Default, Clone, Copy, Debug)]
struct HostResolvedCast(Option<Tick>);

/// Host-only in-flight or ongoing arena spell applying non-damaging physics, slows, and stuns.
#[derive(Component, Debug, Clone)]
struct HostActiveSpell {
    kind: SpellKind,
    caster: PeerId,
    caster_color: u8,
    origin: Vec3,
    target: Vec3,
    remaining_secs: f32,
}

/// Registers Fallen Wizard replication, flight, spell casting, and host-authoritative effects.
pub struct WizardPlugin;

impl Plugin for WizardPlugin {
    fn build(&self, app: &mut App) {
        app.component::<WizardState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.register_message::<WizardSpellEvent>()
            .add_direction(NetworkDirection::ServerToClient);

        app.add_systems(
            FixedUpdate,
            (
                step_wizards.in_set(MeleeSystems::Move),
                (spawn_host_spells, step_host_spells)
                    .chain()
                    .in_set(MeleeSystems::Combat)
                    .run_if(is_host),
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            receive_spell_events
                .run_if(in_state(PHASE))
                .run_if(not(is_host)),
        );
    }
}

/// Clamp a wizard's floating position neatly over the arena.
pub fn clamp_wizard_position(pos: Vec3) -> Vec3 {
    let max_x = ARENA_HALF_X + WIZARD_BOUNDS_MARGIN;
    let max_z = ARENA_HALF_Z + WIZARD_BOUNDS_MARGIN;
    Vec3::new(
        pos.x.clamp(-max_x, max_x),
        pos.y.clamp(WIZARD_MIN_Y, WIZARD_MAX_Y),
        pos.z.clamp(-max_z, max_z),
    )
}

/// Where the line of sight of a wizard at `position` passes it, over its right shoulder. Its camera
/// is behind this point and its spells are aimed from it, so they land where the crosshair is.
pub fn wizard_aim_origin(position: Vec3, yaw: f32) -> Vec3 {
    let right = Quat::from_rotation_y(yaw) * Vec3::X;
    position + Vec3::Y * WIZARD_AIM_LIFT_Y + right * WIZARD_AIM_SHOULDER_X
}

/// The `(yaw, pitch)` with which a wizard at `position` has `target` in its crosshair, or as close
/// to it as it gets when `target` is right below.
pub fn wizard_aim_at(position: Vec3, target: Vec3) -> (f32, f32) {
    let to_target = target - position;
    let distance = to_target.xz().length().max(0.1);
    let aside = (WIZARD_AIM_SHOULDER_X / distance).min(1.0);
    let yaw = (-to_target.x).atan2(-to_target.z) + aside.asin();
    let ahead = (distance * (1.0 - aside * aside).sqrt()).max(0.1);
    (yaw, (to_target.y - WIZARD_AIM_LIFT_Y).atan2(ahead))
}

/// Compute where a wizard at `position` looking along `(yaw, pitch)` targets on the arena geometry
/// or floor plane. Shared between host spell execution and the client's aiming reticle.
pub fn resolve_spell_target(
    position: Vec3,
    yaw: f32,
    pitch: f32,
    spatial_query: &SpatialQuery,
) -> Vec3 {
    let origin = wizard_aim_origin(position, yaw);
    let dir = look_direction(yaw, pitch).normalize_or(Vec3::NEG_Z);
    let filter = SpatialQueryFilter::from_mask(MeleeLayer::Arena);
    if let Ok(ray_dir) = Dir3::new(dir)
        && let Some(hit) = spatial_query.cast_ray(origin, ray_dir, WIZARD_AIM_RANGE, true, &filter)
    {
        let p = origin + dir * hit.distance;
        // If aiming at a tall outer wall, project onto the floor just inside the wall so spells
        // erupt on the playable battlefield rather than high up on stone masonry.
        let clamped_x = p.x.clamp(-ARENA_HALF_X + 0.8, ARENA_HALF_X - 0.8);
        let clamped_z = p.z.clamp(-ARENA_HALF_Z + 0.8, ARENA_HALF_Z - 0.8);
        let y = if p.y > 2.2 { 0.0 } else { p.y.max(0.0) };
        return Vec3::new(clamped_x, y, clamped_z);
    }
    fallback_ground_target(origin, dir)
}

/// Fallback floor intersection when a raycast misses arena geometry (e.g. aiming near the horizon).
pub fn fallback_ground_target(origin: Vec3, dir: Vec3) -> Vec3 {
    let point = if dir.y < -0.05 {
        let t = (-origin.y / dir.y).clamp(0.0, WIZARD_AIM_RANGE);
        origin + dir * t
    } else {
        let horiz = dir.with_y(0.0).normalize_or(Vec3::NEG_Z);
        origin + horiz * 16.0
    };
    Vec3::new(
        point.x.clamp(-ARENA_HALF_X + 0.8, ARENA_HALF_X - 0.8),
        0.0,
        point.z.clamp(-ARENA_HALF_Z + 0.8, ARENA_HALF_Z - 0.8),
    )
}

type SimulatedWizardRow<'w> = (
    &'static Position,
    &'static Health,
    &'static mut FighterState,
    &'static mut WizardState,
    Option<&'static ActionState<MeleeInput>>,
);

/// Deterministic wizard ascension, free-flight movement, and spell cooldown/trigger updates run on
/// the host and each wizard's predicted owner.
fn step_wizards(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut wizards: Query<SimulatedWizardRow, (With<Fighter>, Simulated)>,
) {
    let dt = time.delta_secs();
    let tick = timeline.tick();

    for (body_pos, health, mut state, mut wizard, action) in &mut wizards {
        if health.is_alive() {
            if wizard.active {
                *wizard = WizardState::default();
            }
            continue;
        }
        let input = action.map(|a| a.0).unwrap_or_default();

        if !wizard.active {
            // Ascend above where the fighter fell; latch current inputs so buttons held at death
            // don't immediately misfire a spell on the first tick.
            wizard.active = true;
            wizard.position =
                clamp_wizard_position(Vec3::new(body_pos.0.x, WIZARD_START_Y, body_pos.0.z));
            wizard.prev_strike = input.strike;
            wizard.prev_block = input.block;
            wizard.prev_interact = input.interact;
            continue;
        }

        let yaw = input.yaw_angle().unwrap_or(state.yaw);
        let pitch = input.wizard_pitch_angle().unwrap_or(state.pitch);
        if (state.yaw - yaw).abs() > 1e-5 || (state.pitch - pitch).abs() > 1e-5 {
            state.yaw = yaw;
            state.pitch = pitch;
        }

        // Fly freely along horizontal look basis + vertical pitch component when moving forward/back,
        // plus Jump to climb straight up.
        let forward_3d = look_direction(yaw, pitch);
        let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let wish = smocka_shared::controls::analog_vec2(input.move_x, input.move_z);
        let mut velocity = (right * wish.x + forward_3d * wish.y) * WIZARD_FLY_SPEED;
        if input.jump {
            velocity.y += WIZARD_ASCEND_SPEED;
        }
        let next_pos = clamp_wizard_position(wizard.position + velocity * dt);
        if next_pos != wizard.position {
            wizard.position = next_pos;
        }

        let strike_pressed = input.strike && !wizard.prev_strike;
        let block_pressed = input.block && !wizard.prev_block;
        let interact_pressed = input.interact && !wizard.prev_interact;
        wizard.prev_strike = input.strike;
        wizard.prev_block = input.block;
        wizard.prev_interact = input.interact;

        let chosen = if strike_pressed && wizard.is_ready(SpellKind::Meteor, tick) {
            Some(SpellKind::Meteor)
        } else if block_pressed && wizard.is_ready(SpellKind::Vortex, tick) {
            Some(SpellKind::Vortex)
        } else if interact_pressed && wizard.is_ready(SpellKind::Frostquake, tick) {
            Some(SpellKind::Frostquake)
        } else {
            None
        };

        if let Some(spell) = chosen {
            let cd_ticks = ticks_for(spell.cooldown_secs(), dt);
            wizard.set_ready_at(spell, tick + cd_ticks);
            wizard.last_cast_tick = Some(tick);
            wizard.last_cast_spell = spell;
        }
    }
}

type HostWizardRow<'w> = (
    Entity,
    &'w Fighter,
    &'w FighterState,
    &'w WizardState,
    Option<&'w mut HostResolvedCast>,
);

/// Host only: whenever a wizard triggers a new spell cast, compute its battlefield target, spawn
/// the authoritative [`HostActiveSpell`], and broadcast `SpellPhase::Cast` to all peers.
fn spawn_host_spells(
    spatial_query: SpatialQuery,
    mut wizards: Query<HostWizardRow>,
    mut senders: Query<&mut MessageSender<WizardSpellEvent>, With<ClientOf>>,
    mut commands: Commands,
) {
    for (entity, fighter, state, wizard, resolved) in &mut wizards {
        if !wizard.active {
            continue;
        }
        let Some(cast_tick) = wizard.last_cast_tick else {
            continue;
        };
        let already = resolved.as_ref().and_then(|r| r.0);
        if already == Some(cast_tick) {
            continue;
        }
        if let Some(mut resolved) = resolved {
            resolved.0 = Some(cast_tick);
        } else {
            commands
                .entity(entity)
                .insert(HostResolvedCast(Some(cast_tick)));
        }

        let spell = wizard.last_cast_spell;
        let target = resolve_spell_target(wizard.position, state.yaw, state.pitch, &spatial_query);
        let duration = match spell {
            SpellKind::Meteor => METEOR_IMPACT_DELAY_SECS,
            SpellKind::Vortex => VORTEX_DURATION_SECS,
            SpellKind::Frostquake => FROSTQUAKE_IMPACT_DELAY_SECS,
        };
        debug!(
            "Wizard {} ({:?}) cast {:?} at ({:.1}, {:.1}, {:.1})",
            fighter.name, fighter.owner, spell, target.x, target.y, target.z
        );

        commands.spawn((
            HostActiveSpell {
                kind: spell,
                caster: fighter.owner,
                caster_color: fighter.color,
                origin: wizard.position,
                target,
                remaining_secs: duration,
            },
            DespawnOnExit(PHASE),
        ));

        let event = WizardSpellEvent {
            kind: spell,
            phase: SpellPhase::Cast,
            caster: fighter.owner,
            caster_color: fighter.color,
            origin: wizard.position,
            target,
        };
        broadcast_spell_event(event, &mut senders, &mut commands);
    }
}

type TargetFighterRow<'w> = (
    &'w Position,
    &'w Health,
    &'w mut FighterState,
    &'w mut CombatState,
);

/// Host only: advance active spells, applying zero-damage knockback, vortex pull, slows, and stuns
/// to living fighters.
fn step_host_spells(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut spells: Query<(Entity, &mut HostActiveSpell)>,
    mut fighters: Query<TargetFighterRow, With<Fighter>>,
    mut senders: Query<&mut MessageSender<WizardSpellEvent>, With<ClientOf>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let tick = timeline.tick();

    for (entity, mut spell) in &mut spells {
        spell.remaining_secs -= dt;

        // Vortex pulls, swirls, and slows continuously while active.
        if spell.kind == SpellKind::Vortex && spell.remaining_secs > 0.0 {
            let slow_ticks = ticks_for(0.35, dt);
            for (pos, health, mut state, mut combat) in &mut fighters {
                if !health.is_alive() {
                    continue;
                }
                let to_center = (spell.target - pos.0).with_y(0.0);
                let dist = to_center.length();
                if dist > VORTEX_RADIUS {
                    continue;
                }
                let strength = (1.0 - dist / VORTEX_RADIUS).clamp(0.25, 1.0);
                let inward = to_center.try_normalize().unwrap_or(Vec3::X);
                let tangent = Vec3::new(-inward.z, 0.0, inward.x);
                let pull = (inward * VORTEX_PULL_SPEED + tangent * VORTEX_SWIRL_SPEED) * strength;
                // Blend smoothly into horizontal knockback so movement responds immediately without
                // infinite velocity stacking.
                let next_horiz = state.knockback.with_y(0.0).lerp(pull, (dt * 10.0).min(1.0));
                state.knockback = Vec3::new(next_horiz.x, state.knockback.y, next_horiz.z);
                combat.apply_slow(tick, tick + slow_ticks, VORTEX_SLOW_PCT);
            }
            continue;
        }

        if spell.remaining_secs > 0.0 {
            continue;
        }

        // Detonate / finish spell (ALWAYS 0 HP damage!).
        match spell.kind {
            SpellKind::Meteor => {
                let stun_ticks = ticks_for(METEOR_STUN_SECS, dt);
                for (pos, health, mut state, mut combat) in &mut fighters {
                    if !health.is_alive() {
                        continue;
                    }
                    let offset = (pos.0 - spell.target).with_y(0.0);
                    let dist = offset.length();
                    if dist > METEOR_RADIUS {
                        continue;
                    }
                    let falloff = (1.0 - dist / METEOR_RADIUS).clamp(0.45, 1.0);
                    let dir = offset.try_normalize().unwrap_or(Vec3::X);
                    let impulse = dir * (METEOR_KNOCKBACK_HORIZ * falloff)
                        + Vec3::Y * (METEOR_KNOCKBACK_UP * falloff);
                    state.knockback = Vec3::new(
                        state.knockback.x + impulse.x,
                        state.knockback.y.max(impulse.y),
                        state.knockback.z + impulse.z,
                    );
                    combat.apply_stagger(tick + stun_ticks);
                    combat.blocking = false;
                    combat.block_start = None;
                }
            }
            SpellKind::Vortex => {
                for (pos, health, mut state, _) in &mut fighters {
                    if !health.is_alive() {
                        continue;
                    }
                    let offset = (pos.0 - spell.target).with_y(0.0);
                    let dist = offset.length();
                    if dist > VORTEX_RADIUS {
                        continue;
                    }
                    let falloff = (1.0 - dist / VORTEX_RADIUS).clamp(0.4, 1.0);
                    let dir = offset.try_normalize().unwrap_or(Vec3::Z);
                    state.knockback = Vec3::new(
                        dir.x * VORTEX_END_POP_HORIZ * falloff,
                        state.knockback.y.max(VORTEX_END_POP_UP * falloff),
                        dir.z * VORTEX_END_POP_HORIZ * falloff,
                    );
                }
            }
            SpellKind::Frostquake => {
                let slow_ticks = ticks_for(FROSTQUAKE_SLOW_SECS, dt);
                let stun_ticks = ticks_for(FROSTQUAKE_STUN_SECS, dt);
                for (pos, health, mut state, mut combat) in &mut fighters {
                    if !health.is_alive() {
                        continue;
                    }
                    let offset = (pos.0 - spell.target).with_y(0.0);
                    let dist = offset.length();
                    if dist > FROSTQUAKE_RADIUS {
                        continue;
                    }
                    let falloff = (1.0 - dist / FROSTQUAKE_RADIUS).clamp(0.4, 1.0);
                    let dir = offset.try_normalize().unwrap_or(Vec3::NEG_Z);
                    state.knockback = Vec3::new(
                        state.knockback.x + dir.x * FROSTQUAKE_KNOCKBACK_HORIZ * falloff,
                        state.knockback.y.max(FROSTQUAKE_KNOCKBACK_UP * falloff),
                        state.knockback.z + dir.z * FROSTQUAKE_KNOCKBACK_HORIZ * falloff,
                    );
                    combat.apply_slow(tick, tick + slow_ticks, FROSTQUAKE_SLOW_PCT);
                    if dist <= FROSTQUAKE_STUN_RADIUS {
                        combat.apply_stagger(tick + stun_ticks);
                        combat.blocking = false;
                        combat.block_start = None;
                    }
                }
            }
        }

        let impact_event = WizardSpellEvent {
            kind: spell.kind,
            phase: SpellPhase::Impact,
            caster: spell.caster,
            caster_color: spell.caster_color,
            origin: spell.origin,
            target: spell.target,
        };
        broadcast_spell_event(impact_event, &mut senders, &mut commands);
        commands.entity(entity).despawn();
    }
}

fn broadcast_spell_event(
    event: WizardSpellEvent,
    senders: &mut Query<&mut MessageSender<WizardSpellEvent>, With<ClientOf>>,
    commands: &mut Commands,
) {
    commands.trigger(LocalWizardSpell(event));
    for mut sender in senders.iter_mut() {
        sender.send::<MeleeChannel>(event);
    }
}

fn receive_spell_events(
    mut receivers: Query<&mut MessageReceiver<WizardSpellEvent>>,
    mut commands: Commands,
) {
    for mut receiver in &mut receivers {
        for event in receiver.receive() {
            commands.trigger(LocalWizardSpell(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_position_clamps_to_sky_bounds_above_arena() {
        let low = clamp_wizard_position(Vec3::new(0.0, -4.0, 0.0));
        assert_eq!(low.y, WIZARD_MIN_Y);

        let high = clamp_wizard_position(Vec3::new(100.0, 50.0, -100.0));
        assert_eq!(high.y, WIZARD_MAX_Y);
        assert_eq!(high.x, ARENA_HALF_X + WIZARD_BOUNDS_MARGIN);
        assert_eq!(high.z, -(ARENA_HALF_Z + WIZARD_BOUNDS_MARGIN));
    }

    #[test]
    fn fallback_ground_target_projects_onto_arena_floor() {
        let origin = Vec3::new(0.0, 8.0, 0.0);
        let down_forward = Vec3::new(0.0, -0.8, -0.6).normalize();
        let target = fallback_ground_target(origin, down_forward);
        assert_eq!(target.y, 0.0);
        assert!(target.z < -4.0 && target.z > -ARENA_HALF_Z);
    }

    #[test]
    fn wizards_can_get_anyone_in_their_crosshair() {
        let wizard = Vec3::new(3.0, 6.5, -2.0);
        for target in [
            Vec3::new(3.0, 0.9, -12.0),
            Vec3::new(-9.0, 0.9, 7.0),
            Vec3::new(4.5, 2.0, -1.0),
            Vec3::new(14.0, 0.9, -2.0),
        ] {
            let (yaw, pitch) = wizard_aim_at(wizard, target);
            let to_target = target - wizard_aim_origin(wizard, yaw);
            let missed_by = to_target.reject_from(look_direction(yaw, pitch)).length();
            assert!(missed_by < 0.01, "{target}: {missed_by}");
        }

        // Right below, it can't, but it's a small miss in a sane direction.
        let (yaw, pitch) = wizard_aim_at(wizard, wizard.with_y(0.9));
        assert!(yaw.is_finite() && pitch < -1.2);
    }

    #[test]
    fn cooldown_fraction_tracks_remaining_time_cleanly() {
        let mut wizard = WizardState {
            active: true,
            ..default()
        };
        let dt = 1.0 / 128.0;
        assert!(wizard.is_ready(SpellKind::Meteor, Tick(10)));
        assert_eq!(
            wizard.cooldown_fraction(SpellKind::Meteor, Tick(10), dt),
            0.0
        );

        let cd_ticks = ticks_for(SpellKind::Meteor.cooldown_secs(), dt);
        wizard.set_ready_at(SpellKind::Meteor, Tick(10) + cd_ticks);
        assert!(!wizard.is_ready(SpellKind::Meteor, Tick(10)));
        let frac = wizard.cooldown_fraction(SpellKind::Meteor, Tick(10), dt);
        assert!((frac - 1.0).abs() < 0.02, "expected ~1.0, got {frac}");
        assert!(wizard.is_ready(SpellKind::Meteor, Tick(10) + cd_ticks));
    }
}
