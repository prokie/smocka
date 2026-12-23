//! Each fighter's 3D body, health, active gear, predicted pose and combat state.

use std::f32::consts::{PI, TAU};

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::{AppInterpolationExt, InterpolationFns, InterpolationSampleContext, *};
use serde::{Deserialize, Serialize};

use super::arena::{ArenaId, MeleeLayer};
use super::config::{
    DEFAULT_PITCH, EYE_HEIGHT, FALL_RESCUE_Y, MAX_PITCH, MIN_PITCH, PLAYER_CAPSULE_LENGTH,
    PLAYER_HEIGHT, PLAYER_RADIUS, health_from_setting,
};
use super::loadout::{
    Loadout, MeleeMode, PlayerMeleeLoadout, PlayerMeleeTeam, ShieldKind, Team, TeamPick,
    WeaponKind, assign_teams,
};
use super::round::start_round;
use super::{HEALTH_SETTING, MODE_SETTING, PHASE};
use crate::minigames::outcome::Participants;
use crate::minigames::settings::MinigameSettings;
use crate::network::is_host;
use crate::party::Party;
use crate::players::{Player, local_peer_id};

/// Who plays this fighter. Set once at spawn so identity persists even if they disconnect.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Fighter {
    pub owner: PeerId,
    pub name: String,
    /// Colour index into [`PLAYER_COLORS`](crate::players::PLAYER_COLORS).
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

/// Predicted fighter look angles, grounded flag and decaying horizontal knockback.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct FighterState {
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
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
                knockback: start.knockback.lerp(end.knockback, t),
                life: end.life,
            }
        })
    }
}

/// Predicted swing, block and stagger state for a fighter.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CombatState {
    pub swing_start: Option<Tick>,
    pub swing_weapon: WeaponKind,
    /// Alternates between `1` and `-1` each swing so slashes flow left/right.
    pub swing_side: i8,
    pub blocking: bool,
    pub block_start: Option<Tick>,
    pub stagger_until: Option<Tick>,
}

impl CombatState {
    /// Whether this fighter is currently staggered on `tick`.
    pub fn is_staggered(self, tick: Tick) -> bool {
        self.stagger_until.is_some_and(|until| tick < until)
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
}

/// Host-only: tracks which swing start tick has already resolved its hit window.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ResolvedSwing(pub Option<Tick>);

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
    use crate::minigames::teams::Team;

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
}
