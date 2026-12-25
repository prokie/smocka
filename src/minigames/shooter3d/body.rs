//! Each player's 3D figure in the arena: spawning, respawning, spawn shield, and teleport-safe
//! interpolation.
//!
//! The host spawns one [`Shooter`] per participant with a kinematic Avian3d capsule (`Position`,
//! `Rotation`, `LinearVelocity`, `RigidBody::Kinematic`, `CustomPositionIntegration`). A joiner
//! predicts their own shooter (attaching the kinematic physics components when Lightyear creates
//! the [`Predicted`] entity) and interpolates everyone else's without a `RigidBody`. The host
//! holds every shooter authoritatively and is excluded from [`InterpolationTarget`].

use std::f32::consts::{PI, TAU};

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{
    AppInterpolationExt, InterpolationFns, InterpolationSampleContext, VisualCorrection, *,
};
use serde::{Deserialize, Serialize};

use super::arena::{ArenaId, ShooterLayer};
use super::config::{
    EYE_HEIGHT, MAX_HEALTH, MAX_PITCH, PLAYER_CAPSULE_LENGTH, PLAYER_HEIGHT, PLAYER_RADIUS,
};
use super::pickups::HeldWeapon;
use super::round::{Scoreboard, Shooter3dRules, start_round};
use super::shooter_input::{LookAngles, ShooterInput};
use super::team::{Shooter3dMode, Team, team_spawns};
use super::{PHASE, Shooter3dSystems};
use crate::minigames::countdown::countdown_ticks;
use crate::minigames::outcome::Participants;
use crate::network::is_host;
use crate::players::{Player, local_peer_id};

/// Local only: triggered on every peer when it sees `shooter` knock `victim` out, so visual and
/// audio effects can react.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShooterKnockedOut {
    pub victim: PeerId,
    pub shooter: PeerId,
}

/// Local only: triggered on every peer when it sees the player `0` take a hit and stay up.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShooterHurt(pub PeerId);

/// Local only: triggered on every peer when it sees the player `0` back in the arena after a
/// knockout.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShooterRespawned(pub PeerId);

/// How many hits this shooter can still take before being knocked out. Authoritative on the host,
/// replicated to everyone (never predicted: only the host decides hits).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    pub remaining: u32,
    pub max: u32,
}

impl Health {
    /// Full health for a player that takes `max` hits to knock out.
    pub const fn full(max: u32) -> Self {
        Self {
            remaining: max,
            max,
        }
    }

    /// Whether the player is still up and fighting.
    pub const fn is_alive(self) -> bool {
        self.remaining > 0
    }
}

/// The tick on which a knocked-out shooter will respawn (`None` while alive). Authoritative on
/// the host and replicated (never predicted).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RespawnAt(pub Option<Tick>);

/// The tick until which a freshly respawned shooter is protected from incoming hits (`None` when
/// not shielded). Authoritative on the host and replicated (never predicted).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpawnShield(pub Option<Tick>);

impl SpawnShield {
    /// Whether spawn protection is active on `tick`.
    pub fn active(self, tick: Tick) -> bool {
        self.0.is_some_and(|until| tick < until)
    }
}

/// The earliest tick on which this shooter may fire again (`None` before its first shot).
/// Predicted by the shooter's owner so client and host share the exact same fire rate.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NextShot(pub Option<Tick>);

impl NextShot {
    /// Whether the shooter is off cooldown on `tick`.
    pub fn ready(self, tick: Tick) -> bool {
        self.0.is_none_or(|next| tick >= next)
    }
}

/// Who plays this shooter. Set once at spawn, copied from [`Player`] so it keeps its identity even
/// if the player disconnects mid-round.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Shooter {
    pub owner: PeerId,
    pub name: String,
    /// Colour index for [`player_color`](crate::players::player_color): the player's own colour
    /// in free-for-all, or their [`Team::color_index`] in team mode.
    pub color: u8,
    /// Which team this shooter fights for in [`Shooter3dMode::Teams`], or `None` in free-for-all.
    pub team: Option<Team>,
}

/// Look angles, grounded state and respawn counter for a [`Shooter`]. Position and velocity live
/// in Avian3d's `Position`, `Rotation` and `LinearVelocity` (synced by `LightyearAvianPlugin`).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ShooterState {
    /// Horizontal look angle in radians, CCW around +Y from facing `-Z` (Bevy's default forward).
    /// Wrapped into `-π..π`.
    pub yaw: f32,
    /// Vertical look angle in radians, positive looking up. Clamped to `[-MAX_PITCH, MAX_PITCH]`.
    pub pitch: f32,
    /// Whether the player is currently standing on walkable ground.
    pub grounded: bool,
    /// Incremented on every respawn so interpolation snaps instead of sliding across the arena.
    pub life: u16,
}

impl ShooterState {
    /// Standing on the ground at `spawn` (feet coordinates), looking toward the middle of the arena.
    pub fn facing_center(spawn: Vec3) -> Self {
        let to_center = Vec3::new(-spawn.x, 0.0, -spawn.z);
        // Forward for yaw is (-sin(yaw), 0, -cos(yaw)), so yaw = atan2(-dx, -dz).
        let yaw = if to_center.length_squared() > 1e-6 {
            normalize_angle((-to_center.x).atan2(-to_center.z))
        } else {
            0.0
        };
        Self {
            yaw,
            pitch: 0.0,
            grounded: true,
            life: 0,
        }
    }
}

impl Ease for ShooterState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            if start.life != end.life {
                return end;
            }
            ShooterState {
                yaw: lerp_angle(start.yaw, end.yaw, t),
                pitch: start.pitch + (end.pitch - start.pitch) * t,
                grounded: if t < 0.5 {
                    start.grounded
                } else {
                    end.grounded
                },
                life: end.life,
            }
        })
    }
}

/// Bundle interpolation rule for a shooter's full physics + state pose. Wins over Lightyear
/// Avian's 4-component bundle rule (5 members > 4) so respawns (`life` change) snap `Position`
/// and `Rotation` cleanly instead of sliding across the arena.
fn interpolate_shooter_pose(
    start: (
        Position,
        Rotation,
        LinearVelocity,
        AngularVelocity,
        ShooterState,
    ),
    end: (
        Position,
        Rotation,
        LinearVelocity,
        AngularVelocity,
        ShooterState,
    ),
    ctx: InterpolationSampleContext,
) -> (
    Position,
    Rotation,
    LinearVelocity,
    AngularVelocity,
    ShooterState,
) {
    if start.4.life != end.4.life {
        return end;
    }
    let (pos, rot, lin_vel, ang_vel) = lightyear::avian3d::types::position_rotation::hermite(
        (start.0, start.1, start.2, start.3),
        (end.0, end.1, end.2, end.3),
        ctx,
    );
    let state = ShooterState::interpolating_curve_unbounded(start.4, end.4).sample_unchecked(ctx.t);
    (pos, rot, lin_vel, ang_vel, state)
}

/// Wrap `angle` into `-π..π`.
pub fn normalize_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Interpolate from `start` to `end` the short way round, `t` of the way (0 to 1), in `-π..π`.
pub fn lerp_angle(start: f32, end: f32, t: f32) -> f32 {
    let turn = normalize_angle(end - start);
    normalize_angle(start + turn * t)
}

/// Clamp a vertical look pitch to `[-MAX_PITCH, MAX_PITCH]`.
pub fn clamp_pitch(pitch: f32) -> f32 {
    pitch.clamp(-MAX_PITCH, MAX_PITCH)
}

/// Capsule centre position in world space for a player whose feet stand at `feet`.
pub fn body_center_from_feet(feet: Vec3) -> Vec3 {
    feet + Vec3::Y * (PLAYER_HEIGHT * 0.5)
}

/// Eye position in world space for a player whose capsule centre is at `body_center`.
pub fn eye_position(body_center: Vec3) -> Vec3 {
    body_center + Vec3::Y * (EYE_HEIGHT - PLAYER_HEIGHT * 0.5)
}

/// Camera orientation for someone looking along `(yaw, pitch)`.
pub fn look_rotation(yaw: f32, pitch: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
}

/// Unit aim direction in world space for `(yaw, pitch)`.
pub fn look_direction(yaw: f32, pitch: f32) -> Vec3 {
    look_rotation(yaw, pitch) * Vec3::NEG_Z
}

/// The capsule collider shared by every simulated player body.
pub fn player_collider() -> Collider {
    Collider::capsule(PLAYER_RADIUS, PLAYER_CAPSULE_LENGTH)
}

/// Collision layers for a simulated player body.
pub fn player_collision_layers() -> CollisionLayers {
    CollisionLayers::new(ShooterLayer::Player, LayerMask::ALL)
}

/// Pick the spawn point (feet position) from `spawns` whose nearest alive opponent in `others` is
/// furthest away. Falls back to `spawns[0]` when no other players are alive.
pub fn pick_respawn_point(spawns: &[Vec3], others: &[Vec3]) -> Vec3 {
    debug_assert!(!spawns.is_empty());
    if others.is_empty() {
        return spawns[0];
    }
    spawns
        .iter()
        .copied()
        .max_by(|a, b| {
            let min_sq = |spawn: Vec3| {
                let center = body_center_from_feet(spawn);
                others
                    .iter()
                    .map(|other| center.distance_squared(*other))
                    .min_by(f32::total_cmp)
                    .unwrap_or(f32::INFINITY)
            };
            min_sq(*a).total_cmp(&min_sq(*b))
        })
        .unwrap_or(spawns[0])
}

/// Local only: tracks the last [`ShooterState::life`] seen on an entity so respawn teleports can
/// clear Lightyear's visual correction and re-seed local camera look angles.
#[derive(Component, Clone, Copy, Debug)]
struct LastSeenLife(u16);

/// Local only: the last [`Health::remaining`] this peer saw on a shooter, to notice hits.
#[derive(Component, Clone, Copy, Debug)]
struct SeenHealth(u32);

/// Registers replicated shooter components, spawns player bodies, and handles respawning.
pub struct BodyPlugin;

impl Plugin for BodyPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Shooter>().replicate();
        app.component::<ShooterState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Health>().replicate();
        app.component::<RespawnAt>().replicate();
        app.component::<SpawnShield>().replicate();
        app.component::<NextShot>().replicate().predict();
        app.interpolate_bundle_with::<(
            Position,
            Rotation,
            LinearVelocity,
            AngularVelocity,
            ShooterState,
        )>(InterpolationFns::interpolate_with_context(
            interpolate_shooter_pose,
        ));

        app.add_systems(
            OnEnter(PHASE),
            // The round entity says which arena they spawn in.
            spawn_shooters.after(start_round).run_if(is_host),
        );
        app.add_systems(
            FixedUpdate,
            (respawn_shooters, rescue_fallen_shooters)
                .in_set(Shooter3dSystems::Respawn)
                .run_if(is_host)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (snap_on_respawn, announce_hits).run_if(in_state(PHASE)),
        );
        app.add_observer(attach_predicted_physics);
    }
}

/// Owning joiner only: Lightyear replicates `Position`/`Rotation`/`LinearVelocity` onto the
/// [`Predicted`] entity, but not `RigidBody` or `Collider`. Attach them so client prediction runs
/// the same `MoveAndSlide` simulation as the host. `Interpolated` entities intentionally get no
/// `RigidBody`.
fn attach_predicted_physics(
    trigger: On<Add<Predicted>>,
    shooters: Query<(), (With<Shooter>, Without<RigidBody>)>,
    mut commands: Commands,
) {
    if shooters.contains(trigger.entity) {
        commands.entity(trigger.entity).insert((
            RigidBody::Kinematic,
            CustomPositionIntegration,
            player_collider(),
            player_collision_layers(),
        ));
    }
}

type RespawnShooter<'w> = (
    Entity,
    &'w Shooter,
    &'w mut Position,
    &'w mut Rotation,
    &'w mut LinearVelocity,
    &'w mut AngularVelocity,
    &'w mut ShooterState,
    &'w mut Health,
    &'w mut RespawnAt,
    &'w mut SpawnShield,
);

/// Below this height, an alive shooter has slipped outside the arena and is returned to a safe
/// spawn point.
const FALL_RESCUE_Y: f32 = -5.0;

type FallenShooter<'w> = (
    Entity,
    &'w Shooter,
    &'w mut Position,
    &'w mut Rotation,
    &'w mut LinearVelocity,
    &'w mut AngularVelocity,
    &'w mut ShooterState,
    &'w Health,
);

/// Host only: safety net returning any alive shooter who falls out of the arena to a safe spawn.
fn rescue_fallen_shooters(arena: Single<&ArenaId>, mut shooters: Query<FallenShooter>) {
    let others: Vec<Vec3> = shooters
        .iter()
        .filter(|(_, _, pos, _, _, _, _, health)| health.is_alive() && pos.0.y >= FALL_RESCUE_Y)
        .map(|(_, _, pos, ..)| pos.0)
        .collect();
    for (_, shooter, mut pos, mut rot, mut vel, mut ang_vel, mut state, health) in &mut shooters {
        if !health.is_alive() || pos.0.y >= FALL_RESCUE_Y {
            continue;
        }
        let spawn = pick_respawn_point(arena.layout().spawns, &others);
        let next_life = state.life.wrapping_add(1);
        let fresh = ShooterState {
            life: next_life,
            ..ShooterState::facing_center(spawn)
        };
        warn!(
            "{} ({:?}) fell out of {:?} at ({:.1}, {:.1}, {:.1}); rescuing to spawn",
            shooter.name, shooter.owner, **arena, pos.0.x, pos.0.y, pos.0.z
        );
        pos.0 = body_center_from_feet(spawn);
        rot.0 = Quat::from_rotation_y(fresh.yaw);
        vel.0 = Vec3::ZERO;
        ang_vel.0 = Vec3::ZERO;
        *state = fresh;
    }
}

/// Host only: respawn any knocked-out shooter whose [`RespawnAt`] tick has arrived at the spawn
/// point furthest from currently alive players, with full health, bumped [`ShooterState::life`],
/// and a short [`SpawnShield`].
fn respawn_shooters(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<Shooter3dRules>,
    arena: Single<&ArenaId>,
    mut shooters: Query<RespawnShooter>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let due: Vec<Entity> = shooters
        .iter()
        .filter(|(_, _, _, _, _, _, _, _, respawn, _)| respawn.0.is_some_and(|at| tick >= at))
        .map(|(entity, ..)| entity)
        .collect();
    if due.is_empty() {
        return;
    }

    let shield_ticks = countdown_ticks(rules.spawn_shield, fixed.timestep());
    for entity in due {
        let my_team = shooters.get(entity).ok().and_then(|(_, s, ..)| s.team);
        let enemies: Vec<Vec3> = shooters
            .iter()
            .filter(|(other, shooter, _, _, _, _, _, health, _, _)| {
                *other != entity
                    && health.is_alive()
                    && my_team.is_none_or(|team| shooter.team != Some(team))
            })
            .map(|(_, _, pos, ..)| pos.0)
            .collect();
        let others = if enemies.is_empty() && my_team.is_some() {
            shooters
                .iter()
                .filter(|(other, _, _, _, _, _, _, health, _, _)| {
                    *other != entity && health.is_alive()
                })
                .map(|(_, _, pos, ..)| pos.0)
                .collect()
        } else {
            enemies
        };
        let spawn = pick_respawn_point(arena.layout().spawns, &others);
        let Ok((
            _,
            shooter,
            mut pos,
            mut rot,
            mut vel,
            mut ang_vel,
            mut state,
            mut health,
            mut respawn,
            mut shield,
        )) = shooters.get_mut(entity)
        else {
            continue;
        };

        let next_life = state.life.wrapping_add(1);
        let fresh = ShooterState {
            life: next_life,
            ..ShooterState::facing_center(spawn)
        };
        let center = body_center_from_feet(spawn);
        pos.0 = center;
        rot.0 = Quat::from_rotation_y(fresh.yaw);
        vel.0 = Vec3::ZERO;
        ang_vel.0 = Vec3::ZERO;
        *state = fresh;
        *health = Health::full(MAX_HEALTH);
        respawn.0 = None;
        shield.0 = (shield_ticks > 0).then(|| tick + shield_ticks as i32);
        commands.entity(entity).insert(player_collision_layers());
        debug!(
            "{} ({:?}) respawned at ({:.1}, {:.1}, {:.1}) (life {})",
            shooter.name, shooter.owner, spawn.x, spawn.y, spawn.z, next_life
        );
    }
}

type TrackedLives<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Shooter,
        &'static ShooterState,
        Option<&'static mut LastSeenLife>,
        Has<InputMarker<ShooterInput>>,
    ),
>;

/// Clear Lightyear's visual-correction offset whenever a shooter respawns (`life` increments) so
/// its camera or body snaps cleanly to the new spawn, re-seed local [`LookAngles`] to face the
/// arena centre from the new spawn point, and trigger [`ShooterRespawned`].
fn snap_on_respawn(
    mut commands: Commands,
    mut look: ResMut<LookAngles>,
    mut tracked: TrackedLives,
) {
    for (entity, shooter, state, last_seen, is_local) in &mut tracked {
        match last_seen {
            None => {
                commands.entity(entity).insert(LastSeenLife(state.life));
            }
            Some(mut last) if last.0 != state.life => {
                last.0 = state.life;
                commands
                    .entity(entity)
                    .remove::<(VisualCorrection<Position>, VisualCorrection<Rotation>)>();
                if is_local {
                    look.set(state.yaw, state.pitch);
                }
                commands.trigger(ShooterRespawned(shooter.owner));
            }
            Some(_) => {}
        }
    }
}

/// Trigger [`ShooterHurt`] for every shooter whose replicated [`Health`] dropped but who is still
/// up. Knockouts are announced from the scoreboard, which knows who did it (see
/// [`round`](super::round)).
fn announce_hits(
    mut commands: Commands,
    mut shooters: Query<(Entity, &Shooter, &Health, Option<&mut SeenHealth>), Changed<Health>>,
) {
    for (entity, shooter, health, seen) in &mut shooters {
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(SeenHealth(health.remaining));
            continue;
        };
        if health.is_alive() && health.remaining < seen.0 {
            commands.trigger(ShooterHurt(shooter.owner));
        }
        seen.0 = health.remaining;
    }
}

/// Host only: spawn one [`Shooter`] per participant still in the session, each on its own spawn
/// point, using the team assignments already recorded on [`Scoreboard`] by [`start_round`]. The
/// host's own peer is excluded from [`InterpolationTarget`] so the host never marks remote
/// players [`Interpolated`].
fn spawn_shooters(
    mut commands: Commands,
    participants: Single<&Participants>,
    arena: Single<&ArenaId>,
    scoreboard: Single<&Scoreboard>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
) {
    let host = local_peer_id(&host);
    let here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();

    let assignments: Vec<(Option<Team>, u8)> = here
        .iter()
        .map(|(player, _)| match scoreboard.entry(player.id) {
            Some(entry) => (entry.team, entry.color),
            None => (None, player.color),
        })
        .collect();
    let spawns: Vec<Vec3> = match scoreboard.mode {
        Shooter3dMode::FreeForAll => arena.layout().spawns[..here.len()].to_vec(),
        Shooter3dMode::Teams => {
            let teams: Vec<Team> = assignments
                .iter()
                .map(|(team, _)| team.unwrap_or(Team::Blue))
                .collect();
            team_spawns(&teams, arena.layout().spawns)
        }
    };

    info!(
        "3D Shooter ({}) between {} players: {:?}",
        scoreboard.mode.name(),
        here.len(),
        here.iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>()
    );

    for (((player, link), (team, color)), spawn) in here.into_iter().zip(assignments).zip(spawns) {
        let owner = player.id;
        let state = ShooterState::facing_center(spawn);
        let center = body_center_from_feet(spawn);
        commands.spawn((
            (
                Shooter {
                    owner,
                    name: player.name.clone(),
                    color,
                    team,
                },
                state,
                Health::full(MAX_HEALTH),
                RespawnAt::default(),
                SpawnShield::default(),
                NextShot::default(),
                HeldWeapon::default(),
            ),
            (
                RigidBody::Kinematic,
                CustomPositionIntegration,
                player_collider(),
                player_collision_layers(),
                Position(center),
                Rotation(Quat::from_rotation_y(state.yaw)),
                LinearVelocity::ZERO,
                AngularVelocity::ZERO,
            ),
            (
                DespawnOnExit(PHASE),
                Replicate::to_clients(NetworkTarget::All),
                PredictionTarget::to_clients(NetworkTarget::Single(owner)),
                InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                    [Some(owner), host].into_iter().flatten(),
                )),
                // Despawned when its player's client disconnects.
                ControlledBy {
                    owner: link.owner,
                    lifetime: Lifetime::default(),
                },
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use bevy::prelude::*;

    use super::{ShooterState, body_center_from_feet, normalize_angle, pick_respawn_point};
    use crate::minigames::shooter3d::arena::COURTYARD;

    #[test]
    fn facing_center_points_forward_toward_the_origin() {
        let state = ShooterState::facing_center(Vec3::new(0.0, 0.0, 10.0));
        let forward = Quat::from_rotation_y(state.yaw) * Vec3::NEG_Z;
        assert!(forward.distance(Vec3::NEG_Z) < 1e-5, "{forward}");

        let state = ShooterState::facing_center(Vec3::new(-10.0, 0.0, 0.0));
        let forward = Quat::from_rotation_y(state.yaw) * Vec3::NEG_Z;
        assert!(forward.distance(Vec3::X) < 1e-5, "{forward}");

        let state = ShooterState::facing_center(Vec3::new(10.0, 0.0, -10.0));
        let forward = Quat::from_rotation_y(state.yaw) * Vec3::NEG_Z;
        let expected = Vec3::new(-1.0, 0.0, 1.0).normalize();
        assert!(forward.distance(expected) < 1e-5, "{forward}");
    }

    #[test]
    fn shooter_state_ease_snaps_across_respawns_and_interpolates_normally_otherwise() {
        let a = ShooterState {
            yaw: -PI + 0.1,
            pitch: 0.0,
            grounded: true,
            life: 0,
        };
        let b = ShooterState {
            yaw: PI - 0.1,
            pitch: 0.4,
            grounded: false,
            life: 0,
        };
        let mid = ShooterState::interpolating_curve_unbounded(a, b).sample_unchecked(0.5);
        // Short way around across ±π is ±π (not 0).
        assert!(normalize_angle(mid.yaw - PI).abs() < 1e-4, "{}", mid.yaw);
        assert!((mid.pitch - 0.2).abs() < 1e-5);

        let respawned = ShooterState {
            yaw: FRAC_PI_2,
            pitch: 0.0,
            grounded: true,
            life: 1,
        };
        let snapped =
            ShooterState::interpolating_curve_unbounded(a, respawned).sample_unchecked(0.25);
        assert_eq!(snapped, respawned);
    }

    #[test]
    fn pick_respawn_point_chooses_the_spawn_furthest_from_all_alive_players() {
        let spawns = COURTYARD.spawns;
        // With nobody alive, picks the first spawn.
        assert_eq!(pick_respawn_point(spawns, &[]), spawns[0]);

        // Opponent standing at the NW corner (-13, 0, -9) -> opposite SE corner (13, 0, 9) wins.
        let nw = body_center_from_feet(Vec3::new(-13.0, 0.0, -9.0));
        assert_eq!(pick_respawn_point(spawns, &[nw]), Vec3::new(13.0, 0.0, 9.0));

        // Opponents at both NW (-13, 0, -9) and SE (13, 0, 9) -> NE or SW corner wins (distance > 18 m).
        let se = body_center_from_feet(Vec3::new(13.0, 0.0, 9.0));
        let picked = pick_respawn_point(spawns, &[nw, se]);
        assert!(
            picked == Vec3::new(13.0, 0.0, -9.0) || picked == Vec3::new(-13.0, 0.0, 9.0),
            "expected NE or SW corner, got {picked}"
        );
    }
}
