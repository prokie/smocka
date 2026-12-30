//! Each fighter's 3D body, health, active gear, predicted pose and combat state.

use std::f32::consts::{PI, TAU};

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::{AppInterpolationExt, InterpolationFns, InterpolationSampleContext, *};
use serde::{Deserialize, Serialize};

use super::arena::{ArenaId, MeleeLayer};
use super::config::{
    DEFAULT_PITCH, EYE_HEIGHT, FALL_RESCUE_Y, MAX_PITCH, MIN_PITCH, PLAYER_CAPSULE_LENGTH,
    PLAYER_HEIGHT, PLAYER_RADIUS, STAMINA_MAX, WIZARD_MAX_PITCH, WIZARD_MIN_PITCH,
    health_from_setting,
};
use super::loadout::{
    Loadout, MeleeMode, PlayerMeleeLoadout, PlayerMeleeTeam, ShieldKind, Team, TeamPick,
    WeaponKind, assign_teams,
};
use super::round::start_round;
use super::{HEALTH_SETTING, MODE_SETTING, PHASE};
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::party::Party;
use smocka_shared::players::{Player, local_peer_id};

/// Who plays this fighter. Set once at spawn so identity persists even if they disconnect.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Fighter {
    pub owner: PeerId,
    pub name: String,
    /// Colour index into [`PLAYER_COLORS`](smocka_shared::players::PLAYER_COLORS).
    pub color: u8,
    pub team: Option<Team>,
}

/// Authoritative fighter health, replicated to all peers.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    pub remaining: u32,
    pub max: u32,
}

impl Health {
    pub const fn full(max: u32) -> Self {
        Self {
            remaining: max,
            max,
        }
    }

    pub const fn is_alive(self) -> bool {
        self.remaining > 0
    }
}

/// Authoritative weapon, shield and movement speed multiplier for a fighter.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Gear {
    pub weapon: WeaponKind,
    pub shield: Option<ShieldKind>,
    pub shield_hp: u32,
    pub shield_max_hp: u32,
    pub speed_mult: f32,
}

impl Gear {
    /// Build starting gear from a setup-screen [`Loadout`].
    pub fn from_loadout(loadout: Loadout) -> Self {
        let shield = loadout.shield();
        let shield_max_hp = shield.map_or(0, ShieldKind::max_hp);
        Self {
            weapon: loadout.weapon(),
            shield,
            shield_hp: shield_max_hp,
            shield_max_hp,
            speed_mult: loadout.speed_multiplier(),
        }
    }
}

/// Predicted fighter look angles, grounded flag, smoothed walking velocity and decaying knockback.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct FighterState {
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
    pub walk_velocity: Vec2,
    pub knockback: Vec3,
    pub life: u16,
}

impl FighterState {
    /// Standing at `spawn` (feet position), looking toward the centre of the arena.
    pub fn facing_center(spawn: Vec3) -> Self {
        let to_center = Vec3::new(-spawn.x, 0.0, -spawn.z);
        let yaw = if to_center.length_squared() > 1e-6 {
            normalize_angle((-to_center.x).atan2(-to_center.z))
        } else {
            0.0
        };
        Self {
            yaw,
            pitch: DEFAULT_PITCH,
            grounded: true,
            walk_velocity: Vec2::ZERO,
            knockback: Vec3::ZERO,
            life: 0,
        }
    }
}

impl Ease for FighterState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            if start.life != end.life {
                return end;
            }
            FighterState {
                yaw: lerp_angle(start.yaw, end.yaw, t),
                pitch: start.pitch + (end.pitch - start.pitch) * t,
                grounded: if t < 0.5 {
                    start.grounded
                } else {
                    end.grounded
                },
                walk_velocity: start.walk_velocity.lerp(end.walk_velocity, t),
                knockback: start.knockback.lerp(end.knockback, t),
                life: end.life,
            }
        })
    }
}

/// Phase of an in-progress weapon swing with normalized `0.0..=1.0` progress within that phase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SwingPhase {
    /// Pulling weapon back / telegraphing (`0.0..=1.0`).
    Windup(f32),
    /// Fast strike snap across the arc (`0.0..=1.0`).
    Active(f32),
    /// Follow-through & return to guard (`0.0..=1.0`).
    Recovery(f32),
}

/// Predicted swing, block, stagger and stamina state for a fighter.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CombatState {
    pub swing_start: Option<Tick>,
    pub swing_weapon: WeaponKind,
    /// Alternates between `1` and `-1` each swing so slashes flow left/right.
    pub swing_side: i8,
    pub blocking: bool,
    pub block_start: Option<Tick>,
    /// Earliest tick at which raising block grants a fresh parry window (anti parry-spam).
    pub parry_cooldown_until: Option<Tick>,
    pub stagger_until: Option<Tick>,
    /// Earliest tick at which a wizard spell slow expires.
    pub slow_until: Option<Tick>,
    /// Movement speed percentage (`1..=100`) while slowed by a wizard spell.
    pub slow_pct: u8,
    /// Remaining stamina in tenths of a point (`0..=STAMINA_MAX`, where `1000 == 100.0`).
    pub stamina: u16,
    /// Earliest tick at which stamina regeneration may resume after spending stamina.
    pub stamina_regen_at: Option<Tick>,
    /// Previous tick's `strike` input (rising-edge detection so holding LMB cannot spam-chain).
    pub prev_strike: bool,
    /// Buffered fresh strike press valid until this tick (inclusive).
    pub strike_buffer_until: Option<Tick>,
}

impl Default for CombatState {
    fn default() -> Self {
        Self {
            swing_start: None,
            swing_weapon: WeaponKind::default(),
            swing_side: 0,
            blocking: false,
            block_start: None,
            parry_cooldown_until: None,
            stagger_until: None,
            slow_until: None,
            slow_pct: 100,
            stamina: STAMINA_MAX,
            stamina_regen_at: None,
            prev_strike: false,
            strike_buffer_until: None,
        }
    }
}

impl CombatState {
    /// Whether this fighter is currently staggered on `tick`.
    pub fn is_staggered(self, tick: Tick) -> bool {
        self.stagger_until.is_some_and(|until| tick < until)
    }

    /// Whether this fighter is currently slowed by a wizard spell on `tick`.
    pub fn is_slowed(self, tick: Tick) -> bool {
        self.slow_until.is_some_and(|until| tick < until) && self.slow_pct < 100
    }

    /// Movement speed multiplier from active wizard slows (`0.15..=1.0`).
    pub fn slow_multiplier(self, tick: Tick) -> f32 {
        if self.is_slowed(tick) {
            (self.slow_pct as f32 / 100.0).clamp(0.15, 1.0)
        } else {
            1.0
        }
    }

    /// Apply or extend a wizard stagger/stun until `until`.
    pub fn apply_stagger(&mut self, until: Tick) {
        self.stagger_until = Some(match self.stagger_until {
            Some(existing) if existing > until => existing,
            _ => until,
        });
    }

    /// Apply or refresh a wizard movement slow (`pct` in `15..=100`) until `until`.
    pub fn apply_slow(&mut self, tick: Tick, until: Tick, pct: u8) {
        let pct = pct.clamp(15, 100);
        if self.is_slowed(tick) {
            self.slow_pct = self.slow_pct.min(pct);
            self.slow_until = Some(match self.slow_until {
                Some(existing) if existing > until => existing,
                _ => until,
            });
        } else {
            self.slow_pct = pct;
            self.slow_until = Some(until);
        }
    }

    /// Swing phase at `elapsed_secs` after `swing_start`, or `None` once the swing finishes.
    pub fn swing_phase_at(self, elapsed_secs: f32) -> Option<SwingPhase> {
        let _ = self.swing_start?;
        let stats = self.swing_weapon.stats();
        if elapsed_secs < 0.0 {
            return Some(SwingPhase::Windup(0.0));
        }
        if elapsed_secs < stats.windup_secs {
            let t = (elapsed_secs / stats.windup_secs.max(1e-4)).clamp(0.0, 1.0);
            return Some(SwingPhase::Windup(t));
        }
        let active_end = stats.windup_secs + stats.active_secs;
        if elapsed_secs < active_end {
            let t =
                ((elapsed_secs - stats.windup_secs) / stats.active_secs.max(1e-4)).clamp(0.0, 1.0);
            return Some(SwingPhase::Active(t));
        }
        let total = stats.total_secs();
        if elapsed_secs < total {
            let t = ((elapsed_secs - active_end) / stats.recovery_secs.max(1e-4)).clamp(0.0, 1.0);
            return Some(SwingPhase::Recovery(t));
        }
        None
    }

    /// Current swing phase on `tick`, or `None` if not swinging.
    pub fn swing_phase(self, tick: Tick, dt: f32) -> Option<SwingPhase> {
        let start = self.swing_start?;
        let elapsed = (tick - start).max(0) as f32 * dt;
        self.swing_phase_at(elapsed)
    }

    /// Elapsed fraction of the active swing (`0.0..=1.0`), if swinging on `tick`.
    pub fn swing_progress(self, tick: Tick, dt: f32) -> Option<f32> {
        let start = self.swing_start?;
        let elapsed = (tick - start).max(0) as f32 * dt;
        let total = self.swing_weapon.stats().total_secs().max(dt);
        (elapsed <= total).then_some((elapsed / total).clamp(0.0, 1.0))
    }

    /// Whether this fighter is currently mid-swing (cannot raise a block).
    pub fn is_swinging(self, tick: Tick, dt: f32) -> bool {
        let Some(start) = self.swing_start else {
            return false;
        };
        let elapsed = (tick - start).max(0) as f32 * dt;
        let stats = self.swing_weapon.stats();
        elapsed < stats.windup_secs + stats.active_secs
    }

    /// Whether a new swing can start on `tick`.
    pub fn can_swing(self, tick: Tick, dt: f32) -> bool {
        if self.is_staggered(tick) {
            return false;
        }
        let Some(start) = self.swing_start else {
            return true;
        };
        let elapsed = (tick - start).max(0) as f32 * dt;
        elapsed >= self.swing_weapon.stats().total_secs()
    }

    /// Remaining stamina as a normalized `0.0..=1.0` fraction.
    pub fn stamina_fraction(self) -> f32 {
        (self.stamina as f32 / STAMINA_MAX as f32).clamp(0.0, 1.0)
    }

    /// Whether this fighter has enough stamina to pay `cost`.
    pub fn has_stamina_for(self, cost: u16) -> bool {
        self.stamina >= cost
    }

    /// Spend `cost` stamina (saturating at 0) and push out regeneration until `tick + delay_ticks`.
    pub fn spend_stamina(&mut self, cost: u16, tick: Tick, delay_ticks: i32) {
        self.stamina = self.stamina.saturating_sub(cost);
        let until = tick + delay_ticks;
        self.stamina_regen_at = Some(match self.stamina_regen_at {
            Some(existing) if existing > until => existing,
            _ => until,
        });
    }

    /// Restore up to `amount` stamina, clamped to [`STAMINA_MAX`].
    pub fn refund_stamina(&mut self, amount: u16) {
        self.stamina = self.stamina.saturating_add(amount).min(STAMINA_MAX);
    }
}

/// Host-only: tracks a swing's swept active-frame progress and which defenders it has already hit
/// so multi-tick active windows never hit the same defender twice and only apply whiff recovery
/// penalties if the active window finishes without connecting.
#[derive(Component, Clone, Debug, Default)]
pub struct ResolvedSwing {
    /// Start tick of the swing currently being tracked.
    pub swing_start: Option<Tick>,
    /// Normalized `0.0..=1.0` active-phase progress already swept up through the previous tick.
    pub swept_t: f32,
    /// Defenders already hit by this swing (clean, blocked, or parried).
    pub hit_defenders: Vec<Entity>,
    /// Whether this swing has finished its active window (completed or interrupted by a parry).
    pub finished: bool,
}

/// Host-only: previous tick's `interact` button state for rising-edge weapon rack pickups.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PrevInteract(pub bool);

/// Wrap an angle into `(-π, π]`.
pub fn normalize_angle(angle: f32) -> f32 {
    let mut wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped <= -PI {
        wrapped += TAU;
    }
    wrapped
}

/// Clamp vertical look pitch into `[MIN_PITCH, MAX_PITCH]`.
pub fn clamp_pitch(pitch: f32) -> f32 {
    pitch.clamp(MIN_PITCH, MAX_PITCH)
}

/// Clamp vertical look pitch for a floating wizard into `[WIZARD_MIN_PITCH, WIZARD_MAX_PITCH]`.
pub fn clamp_wizard_pitch(pitch: f32) -> f32 {
    pitch.clamp(WIZARD_MIN_PITCH, WIZARD_MAX_PITCH)
}

/// Shortest-arc angular lerp between two yaw angles.
pub fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    normalize_angle(a + normalize_angle(b - a) * t)
}

/// Capsule centre position in world space from feet position.
pub fn body_center_from_feet(feet: Vec3) -> Vec3 {
    feet + Vec3::Y * (PLAYER_HEIGHT * 0.5)
}

/// Eye world position for a fighter whose capsule centre is `body_center`.
pub fn eye_position(body_center: Vec3) -> Vec3 {
    body_center + Vec3::Y * (EYE_HEIGHT - PLAYER_HEIGHT * 0.5)
}

/// Orientation quaternion for `(yaw, pitch)`.
pub fn look_rotation(yaw: f32, pitch: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
}

/// Forward unit aim direction for `(yaw, pitch)`.
pub fn look_direction(yaw: f32, pitch: f32) -> Vec3 {
    look_rotation(yaw, pitch) * Vec3::NEG_Z
}

/// Shared kinematic fighter capsule collider.
pub fn fighter_collider() -> Collider {
    Collider::capsule(PLAYER_RADIUS, PLAYER_CAPSULE_LENGTH)
}

/// Collision layers for a fighter body.
pub fn fighter_collision_layers() -> CollisionLayers {
    CollisionLayers::new(MeleeLayer::Fighter, LayerMask::ALL)
}

fn interpolate_fighter_pose(
    start: (
        Position,
        Rotation,
        LinearVelocity,
        AngularVelocity,
        FighterState,
    ),
    end: (
        Position,
        Rotation,
        LinearVelocity,
        AngularVelocity,
        FighterState,
    ),
    ctx: InterpolationSampleContext,
) -> (
    Position,
    Rotation,
    LinearVelocity,
    AngularVelocity,
    FighterState,
) {
    if start.4.life != end.4.life {
        return end;
    }
    let t = ctx.t;
    (
        Position(start.0.0.lerp(end.0.0, t)),
        Rotation(start.1.0.slerp(end.1.0, t)),
        LinearVelocity(start.2.0.lerp(end.2.0, t)),
        AngularVelocity(start.3.0.lerp(end.3.0, t)),
        FighterState {
            yaw: lerp_angle(start.4.yaw, end.4.yaw, t),
            pitch: start.4.pitch + (end.4.pitch - start.4.pitch) * t,
            grounded: if t < 0.5 {
                start.4.grounded
            } else {
                end.4.grounded
            },
            walk_velocity: start.4.walk_velocity.lerp(end.4.walk_velocity, t),
            knockback: start.4.knockback.lerp(end.4.knockback, t),
            life: end.4.life,
        },
    )
}

/// Registers replicated fighter components, spawns bodies, and rescues fallen fighters.
pub struct BodyPlugin;

impl Plugin for BodyPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Fighter>().replicate();
        app.component::<FighterState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<CombatState>().replicate().predict();
        app.component::<Health>().replicate();
        app.component::<Gear>().replicate();
        app.interpolate_bundle_with::<(
            Position,
            Rotation,
            LinearVelocity,
            AngularVelocity,
            FighterState,
        )>(InterpolationFns::interpolate_with_context(
            interpolate_fighter_pose,
        ));

        app.add_systems(
            OnEnter(PHASE),
            spawn_fighters.after(start_round).run_if(is_host),
        );
        app.add_systems(
            FixedUpdate,
            rescue_fallen_fighters
                .run_if(in_state(PHASE))
                .run_if(is_host),
        );
        app.add_observer(attach_predicted_physics);
    }
}

fn attach_predicted_physics(
    trigger: On<Add<Predicted>>,
    fighters: Query<(), With<Fighter>>,
    mut commands: Commands,
) {
    if fighters.contains(trigger.entity) {
        commands.entity(trigger.entity).insert((
            RigidBody::Kinematic,
            CustomPositionIntegration,
            fighter_collider(),
            fighter_collision_layers(),
        ));
    }
}

type PlayerRow<'w> = (
    &'w Player,
    Option<&'w PlayerMeleeLoadout>,
    Option<&'w PlayerMeleeTeam>,
    &'w ControlledBy,
);

const BLUE_SPAWN_ORDER: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
const RED_SPAWN_ORDER: [usize; 8] = [4, 5, 6, 7, 0, 1, 2, 3];

fn choose_spawns(teams: &[Option<Team>], spawns: &[Vec3; 8]) -> Vec<Vec3> {
    let mut used = [false; 8];
    teams
        .iter()
        .enumerate()
        .map(|(index, team)| {
            let slot = match team {
                Some(Team::Blue) => BLUE_SPAWN_ORDER
                    .iter()
                    .copied()
                    .find(|&s| !used[s])
                    .unwrap_or(BLUE_SPAWN_ORDER[index % BLUE_SPAWN_ORDER.len()]),
                Some(Team::Red) => RED_SPAWN_ORDER
                    .iter()
                    .copied()
                    .find(|&s| !used[s])
                    .unwrap_or(RED_SPAWN_ORDER[index % RED_SPAWN_ORDER.len()]),
                None => index % spawns.len(),
            };
            used[slot] = true;
            spawns[slot]
        })
        .collect()
}

/// Host only: spawn one fighter per participant still here, assigning teams and non-overlapping
/// spawn slots.
///
/// The host's own peer is excluded from [`InterpolationTarget`]: otherwise the host marks
/// joiners' fighters [`Interpolated`] for itself even though it never interpolates them, and
/// `move_fighters` skips interpolated fighters on the host too.
fn spawn_fighters(
    arena: Single<&ArenaId>,
    participants: Single<&Participants>,
    settings: Res<MinigameSettings>,
    party: Option<Single<&Party>>,
    players: Query<PlayerRow>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    let host = local_peer_id(&host);
    let mode = MeleeMode::from_setting(settings.get(MODE_SETTING));
    let max_hp = health_from_setting(settings.get(HEALTH_SETTING));
    let in_party = party.is_some();

    let mut ordered: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(p, ..)| p.id == *id))
        .collect();
    ordered.sort_by_key(|(p, ..)| p.number);

    let teams: Vec<Option<Team>> = if mode == MeleeMode::Teams {
        let picks: Vec<_> = ordered
            .iter()
            .map(|(_, _, pick, _)| {
                if in_party {
                    TeamPick::Auto
                } else {
                    pick.map_or(TeamPick::Auto, |p| p.0)
                }
            })
            .collect();
        assign_teams(&picks, &mut rand::rng())
            .into_iter()
            .map(Some)
            .collect()
    } else {
        vec![None; ordered.len()]
    };

    let layout = arena.layout();
    let spawns = choose_spawns(&teams, layout.spawns);

    for (((player, loadout, _, controlled_by), team), spawn) in
        ordered.into_iter().zip(teams).zip(spawns)
    {
        let loadout = loadout.map_or(Loadout::Knight, |l| l.0);
        let color = team.map_or(player.color, Team::color_index);
        let state = FighterState::facing_center(spawn);
        let center = body_center_from_feet(spawn);
        let rotation = Quat::from_rotation_y(state.yaw);

        debug!(
            "Spawning melee fighter {} ({:?}) with {:?}, team {:?}, hp {max_hp}",
            player.name, player.id, loadout, team
        );

        commands.spawn((
            (
                Fighter {
                    owner: player.id,
                    name: player.name.clone(),
                    color,
                    team,
                },
                Health::full(max_hp),
                Gear::from_loadout(loadout),
                state,
                CombatState::default(),
                super::wizard::WizardState::default(),
                ResolvedSwing::default(),
                PrevInteract::default(),
            ),
            (
                RigidBody::Kinematic,
                CustomPositionIntegration,
                fighter_collider(),
                fighter_collision_layers(),
                Position(center),
                Rotation(rotation),
                LinearVelocity::ZERO,
                AngularVelocity::ZERO,
                Transform::from_translation(center).with_rotation(rotation),
            ),
            (
                DespawnOnExit(PHASE),
                Replicate::to_clients(NetworkTarget::All),
                PredictionTarget::to_clients(NetworkTarget::Single(player.id)),
                InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                    [Some(player.id), host].into_iter().flatten(),
                )),
                ControlledBy {
                    owner: controlled_by.owner,
                    lifetime: Lifetime::SessionBased,
                },
            ),
        ));
    }
}

type FallenFighter<'w> = (
    &'w Fighter,
    &'w mut Position,
    &'w mut Rotation,
    &'w mut LinearVelocity,
    &'w mut FighterState,
    &'w Health,
);

fn rescue_fallen_fighters(arena: Single<&ArenaId>, mut fighters: Query<FallenFighter>) {
    let spawns = arena.layout().spawns;
    for (fighter, mut pos, mut rot, mut vel, mut state, health) in &mut fighters {
        if !health.is_alive() || pos.0.y >= FALL_RESCUE_Y {
            continue;
        }
        let spawn = spawns[0];
        warn!(
            "{} ({:?}) fell out of {:?} at ({:.1}, {:.1}, {:.1}); rescuing",
            fighter.name, fighter.owner, **arena, pos.0.x, pos.0.y, pos.0.z
        );
        let fresh = FighterState {
            life: state.life.wrapping_add(1),
            ..FighterState::facing_center(spawn)
        };
        pos.0 = body_center_from_feet(spawn);
        rot.0 = Quat::from_rotation_y(fresh.yaw);
        vel.0 = Vec3::ZERO;
        *state = fresh;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::arena::{CASTLE_YARD, COLOSSEUM};
    use super::choose_spawns;
    use smocka_shared::minigames::teams::Team;

    #[test]
    fn team_spawns_do_not_overlap_with_five_on_one_team() {
        let cases = [
            (
                "5 Blue vs 1 Red",
                vec![
                    Some(Team::Blue),
                    Some(Team::Blue),
                    Some(Team::Blue),
                    Some(Team::Blue),
                    Some(Team::Blue),
                    Some(Team::Red),
                ],
                Team::Blue,
            ),
            (
                "1 Blue vs 5 Red",
                vec![
                    Some(Team::Blue),
                    Some(Team::Red),
                    Some(Team::Red),
                    Some(Team::Red),
                    Some(Team::Red),
                    Some(Team::Red),
                ],
                Team::Red,
            ),
        ];

        for (label, teams, majority) in cases {
            for (arena_name, spawns) in [
                ("CastleYard", CASTLE_YARD.spawns),
                ("Colosseum", COLOSSEUM.spawns),
            ] {
                let chosen = choose_spawns(&teams, spawns);
                assert_eq!(chosen.len(), teams.len());

                let unique: HashSet<[u32; 3]> = chosen
                    .iter()
                    .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
                    .collect();
                assert_eq!(
                    unique.len(),
                    chosen.len(),
                    "{label} on {arena_name} had overlapping spawns: {chosen:?}"
                );

                let majority_spawns: Vec<_> = teams
                    .iter()
                    .zip(&chosen)
                    .filter(|(t, _)| **t == Some(majority))
                    .map(|(_, s)| *s)
                    .collect();
                for spawn in &majority_spawns[..4] {
                    if majority == Team::Blue {
                        assert!(
                            spawn.z < 0.0,
                            "{label} on {arena_name}: first 4 Blue spawns should be on -Z, got {spawn:?}"
                        );
                    } else {
                        assert!(
                            spawn.z > 0.0,
                            "{label} on {arena_name}: first 4 Red spawns should be on +Z, got {spawn:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn swing_phase_tracks_windup_active_recovery_and_done() {
        use super::{CombatState, SwingPhase};
        use crate::loadout::WeaponKind;
        use lightyear::prelude::Tick;

        let stats = WeaponKind::Longsword.stats();
        let combat = CombatState {
            swing_start: Some(Tick(10)),
            swing_weapon: WeaponKind::Longsword,
            ..Default::default()
        };

        assert!(matches!(
            combat.swing_phase_at(0.0),
            Some(SwingPhase::Windup(t)) if t == 0.0
        ));
        assert!(matches!(
            combat.swing_phase_at(stats.windup_secs * 0.5),
            Some(SwingPhase::Windup(t)) if (t - 0.5).abs() < 1e-4
        ));
        assert!(matches!(
            combat.swing_phase_at(stats.windup_secs + stats.active_secs * 0.5),
            Some(SwingPhase::Active(t)) if (t - 0.5).abs() < 1e-4
        ));
        assert!(matches!(
            combat.swing_phase_at(stats.windup_secs + stats.active_secs + stats.recovery_secs * 0.5),
            Some(SwingPhase::Recovery(t)) if (t - 0.5).abs() < 1e-4
        ));
        assert_eq!(combat.swing_phase_at(stats.total_secs() + 0.01), None);
    }

    #[test]
    fn stamina_spend_refund_and_clamping() {
        use super::CombatState;
        use crate::config::STAMINA_MAX;
        use lightyear::prelude::Tick;

        let mut combat = CombatState::default();
        assert_eq!(combat.stamina, STAMINA_MAX);
        assert!((combat.stamina_fraction() - 1.0).abs() < 1e-5);
        assert!(combat.has_stamina_for(220));

        combat.spend_stamina(300, Tick(10), 30);
        assert_eq!(combat.stamina, STAMINA_MAX - 300);
        assert_eq!(combat.stamina_regen_at, Some(Tick(40)));

        // Shorter delay does not pull back an existing later regen tick.
        combat.spend_stamina(200, Tick(12), 10);
        assert_eq!(combat.stamina, STAMINA_MAX - 500);
        assert_eq!(combat.stamina_regen_at, Some(Tick(40)));

        // Spending more than remaining saturates at 0.
        combat.spend_stamina(2000, Tick(50), 15);
        assert_eq!(combat.stamina, 0);
        assert!(!combat.has_stamina_for(1));

        // Refund clamps at STAMINA_MAX.
        combat.refund_stamina(STAMINA_MAX + 500);
        assert_eq!(combat.stamina, STAMINA_MAX);
    }
}
