//! 3D paint balls: firing with cooldowns, broadcasting [`ShotFired`] messages, lag catch-up,
//! stepping with gravity, and swept hit detection via Avian3d's [`SpatialQuery`].
//!
//! Paint balls are never replicated as entities: each peer simulates its own locally. The shooting
//! peer spawns a cosmetic ball immediately (guarded against Lightyear rollback duplicates by
//! `LastLocalShot`), while the host spawns an authoritative ball, broadcasts [`ShotFired`] to
//! everyone else, decides hits and knockouts, and sends [`ShotHit`] back to the shooter for its
//! HUD hit marker.

use std::time::Duration;

use avian3d::prelude::*;
use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::core::time::{TickDelta, TickInstant};
use lightyear::prelude::client::RemoteTimeline;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::{PingManager, server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::arena::ShooterLayer;
use super::body::{
    Health, NextShot, RespawnAt, Shooter, ShooterState, SpawnShield, eye_position, look_direction,
    look_rotation,
};
use super::config::{
    FIRE_COOLDOWN_TICKS, MUZZLE_FORWARD_OFFSET, PAINT_BALL_GRAVITY, PAINT_BALL_MAX_TICKS,
    PAINT_BALL_RADIUS, PAINT_BALL_SPEED, PLAYER_CAPSULE_LENGTH, PLAYER_RADIUS,
    RAPID_FIRE_COOLDOWN_TICKS, SPREAD_ANGLE,
};
use super::pickups::HeldWeapon;
use super::round::{Scoreboard, Shooter3dRules, apply_damage};
use super::shooter_input::ShooterInput;
use super::team::Team;
use super::{PHASE, Shooter3dSystems};
use smocka_shared::minigames::countdown::countdown_ticks;
use smocka_shared::minigames::smoothing::PreviousTick;
use smocka_shared::network::is_host;
use smocka_shared::party::PartyStats;
use smocka_shared::players::local_peer_id;
use smocka_shared::session::{WinningMoment, undecided};
use smocka_shootout::pickups::BuffKind;
use smocka_shootout::shots::DrawnShot;

/// The channel 3D Shooter shot and hit-confirmation messages travel on: reliable and unordered,
/// since each shot carries its own starting tick and flies independently.
pub struct Shooter3dChannel;

/// Host to other peers: a player fired a paint ball. Sent to every remote client other than the
/// shooter (who already spawned their own cosmetic ball).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ShotFired {
    /// Who fired it (also who it cannot hit).
    pub shooter: PeerId,
    /// The shooter's colour index, for tinting the paint ball even if they leave.
    pub color: u8,
    /// The shooter's team in team mode (blocks friendly fire), or `None` in free-for-all.
    pub team: Option<Team>,
    /// Where the ball starts in world space.
    pub origin: Vec3,
    /// Initial unit flight direction.
    pub direction: Vec3,
    /// The tick on which the shot was fired.
    pub tick: Tick,
}

/// Host to shooting client: one of your paint balls hit an opponent, so flash the HUD hit marker.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotHit {
    /// Whether this hit knocked the target out.
    pub knockout: bool,
}

/// Local only: triggered on the shooting peer when the host confirms their shot hit an opponent,
/// so [`Shooter3dVisualsPlugin`](super::Shooter3dVisualsPlugin) can flash the HUD hit marker.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalHitConfirmed {
    pub knockout: bool,
}

/// Local only: triggered when a paint ball splats against static arena geometry (walls, cover,
/// platforms, ramps or floor).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct PaintBallWallHit {
    pub position: Vec3,
    pub normal: Vec3,
    pub color: u8,
}

/// Local only: triggered when a paint ball hits a player.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct PaintBallPlayerHit {
    pub victim: PeerId,
    pub position: Vec3,
    /// Horizontal direction the paint ball was travelling on impact (points away from the shooter).
    pub direction: Vec3,
    pub color: u8,
}

/// A paint ball in flight. Never replicated: every peer steps its own local entities, and only
/// the host's `authoritative` balls deal damage or record knockouts.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PaintBall {
    pub shooter: PeerId,
    pub color: u8,
    pub team: Option<Team>,
    pub velocity: Vec3,
    pub ticks_left: u16,
    pub authoritative: bool,
}

/// Whether `ball` may hit `target`: never hits its own shooter or a teammate.
pub fn can_hit(ball: &PaintBall, target: &Shooter) -> bool {
    if target.owner == ball.shooter {
        return false;
    }
    !matches!((ball.team, target.team), (Some(a), Some(b)) if a == b)
}

/// World-space position of a [`PaintBall`], smoothed between fixed ticks when rendered.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PaintBallPosition(pub Vec3);

impl Ease for PaintBallPosition {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            PaintBallPosition(start.0.lerp(end.0, t))
        })
    }
}

/// Joiners only: the latest shot this client already spawned cosmetic balls for from its own
/// shooter, preventing duplicate balls when Lightyear rolls back and replays that tick, or a later
/// one on which the host hadn't received the fire input yet.
#[derive(Resource, Default, Debug)]
struct LastLocalShot(Option<DrawnShot>);

/// Registers [`ShotFired`], [`ShotHit`], firing, lag catch-up, and swept paint-ball hit detection.
pub struct ShotsPlugin;

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_channel::<Shooter3dChannel>(ChannelSettings {
            mode: ChannelMode::UnorderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<ShotFired>()
            .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<ShotHit>()
            .add_direction(NetworkDirection::ServerToClient);

        app.init_resource::<LastLocalShot>();
        app.add_systems(OnEnter(PHASE), reset_last_local_shot);
        app.add_systems(
            FixedUpdate,
            (
                fire_shooters_host
                    .in_set(Shooter3dSystems::Fire)
                    .run_if(is_host),
                fire_shooter_local
                    .in_set(Shooter3dSystems::Fire)
                    .run_if(not(is_host)),
                step_paint_balls
                    .in_set(Shooter3dSystems::MoveBalls)
                    .run_if(not(resource_exists::<Rollback>)),
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (receive_shots, receive_hit_confirmations)
                .run_if(in_state(PHASE).and_then(not(is_host))),
        );
    }
}

fn reset_last_local_shot(mut last: ResMut<LastLocalShot>) {
    last.0 = None;
}

/// Where a shot leaves a player standing at capsule centre `body_center` aiming along `direction`.
/// Starts slightly in front of the eye along the crosshair ray unless an arena surface is closer
/// (preventing shots from clipping through a wall when pressed right up against it).
pub fn muzzle_origin(spatial_query: &SpatialQuery, body_center: Vec3, direction: Vec3) -> Vec3 {
    let eye = eye_position(body_center);
    let Ok(dir) = Dir3::new(direction) else {
        return eye;
    };
    let arena_filter = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
    let ball_shape = Collider::sphere(PAINT_BALL_RADIUS);
    let cast = ShapeCastConfig::from_max_distance(MUZZLE_FORWARD_OFFSET);
    if spatial_query
        .cast_shape(&ball_shape, eye, Quat::IDENTITY, dir, &cast, &arena_filter)
        .is_some()
    {
        eye
    } else {
        eye + *dir * MUZZLE_FORWARD_OFFSET
    }
}

/// Ticks between two shots with `weapon` (or the ordinary gun).
pub fn fire_cooldown_ticks(weapon: Option<BuffKind>) -> u32 {
    match weapon {
        Some(BuffKind::RapidFire) => RAPID_FIRE_COOLDOWN_TICKS,
        Some(BuffKind::Spread) | None => FIRE_COOLDOWN_TICKS,
    }
}

/// Which way each paint ball of one shot with `weapon` (or the ordinary gun) flies, for a player
/// looking along `(yaw, pitch)`. A fan is level on their screen however far up or down they look.
pub fn shot_directions(
    yaw: f32,
    pitch: f32,
    weapon: Option<BuffKind>,
) -> impl Iterator<Item = Vec3> {
    let fan: &[f32] = match weapon {
        Some(BuffKind::Spread) => &[0.0, -SPREAD_ANGLE, SPREAD_ANGLE],
        Some(BuffKind::RapidFire) | None => &[0.0],
    };
    let looking = look_rotation(yaw, pitch);
    fan.iter()
        .map(move |&aside| looking * Quat::from_rotation_y(aside) * Vec3::NEG_Z)
}

/// Result of sweeping a paint ball from `start` to `end` against colliders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepHit {
    pub entity: Entity,
    /// Fraction `0.0..=1.0` along the swept segment.
    pub t: f32,
    pub position: Vec3,
    pub normal: Vec3,
}

/// Sweep a sphere of radius [`PAINT_BALL_RADIUS`] from `start` to `end` through Avian3d's
/// [`SpatialQuery`], returning the earliest hit matching `filter`.
pub fn sweep_ball(
    spatial_query: &SpatialQuery,
    ball_shape: &Collider,
    start: Vec3,
    end: Vec3,
    filter: &SpatialQueryFilter,
) -> Option<SweepHit> {
    let delta = end - start;
    let Ok((dir, length)) = Dir3::new_and_length(delta) else {
        return None;
    };
    let cast = ShapeCastConfig::from_max_distance(length);
    let hit = spatial_query.cast_shape(ball_shape, start, Quat::IDENTITY, dir, &cast, filter)?;
    let t = (hit.distance / length).clamp(0.0, 1.0);
    Some(SweepHit {
        entity: hit.entity,
        t,
        position: start.lerp(end, t),
        normal: hit.normal1,
    })
}

/// Advance a paint ball by `(now - shot_tick).max(0)` fixed ticks of `dt` seconds, applying
/// [`PAINT_BALL_GRAVITY`] each tick and testing against static arena colliders. Returns `None` if
/// the shot already splatted on a wall/floor/cover or expired while in transit.
pub fn catch_up_shot(
    spatial_query: &SpatialQuery,
    origin: Vec3,
    mut velocity: Vec3,
    shot_tick: Tick,
    now: Tick,
    dt: f32,
) -> Option<(Vec3, Vec3, u16)> {
    let ticks = (now - shot_tick).max(0) as u32;
    if ticks >= u32::from(PAINT_BALL_MAX_TICKS) {
        return None;
    }
    let mut position = origin;
    let arena_filter = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
    let ball_shape = Collider::sphere(PAINT_BALL_RADIUS);
    for _ in 0..ticks {
        velocity.y -= PAINT_BALL_GRAVITY * dt;
        let next = position + velocity * dt;
        if sweep_ball(spatial_query, &ball_shape, position, next, &arena_filter).is_some() {
            return None;
        }
        position = next;
    }
    Some((position, velocity, PAINT_BALL_MAX_TICKS - ticks as u16))
}

fn spawn_paint_ball(commands: &mut Commands, origin: Vec3, ball: PaintBall) {
    commands.spawn((
        ball,
        PaintBallPosition(origin),
        PreviousTick(PaintBallPosition(origin)),
        DespawnOnExit(PHASE),
    ));
}

type RemoteShotLinks<'w, 's> = Query<
    'w,
    's,
    (&'static RemoteId, &'static mut MessageSender<ShotFired>),
    (With<ClientOf>, Without<Client>),
>;

type RemoteHitLinks<'w, 's> = Query<
    'w,
    's,
    (&'static RemoteId, &'static mut MessageSender<ShotHit>),
    (With<ClientOf>, Without<Client>),
>;

type HostShooter<'w> = (
    &'w Shooter,
    &'w Position,
    &'w ShooterState,
    &'w Health,
    &'w mut NextShot,
    &'w HeldWeapon,
    Option<&'w ActionState<ShooterInput>>,
);

type LocalShooter<'w> = (
    &'w Shooter,
    &'w Position,
    &'w ShooterState,
    &'w Health,
    &'w mut NextShot,
    &'w HeldWeapon,
    &'w ActionState<ShooterInput>,
);

/// Host only: fire alive shooters holding Fire whose cooldown is up, with the weapon they hold:
/// spawn authoritative balls, record [`PartyStats::record_shot_fired`], and broadcast [`ShotFired`] to other remote clients.
fn fire_shooters_host(
    timeline: Res<LocalTimeline>,
    spatial_query: SpatialQuery,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut shooters: Query<HostShooter>,
    mut links: RemoteShotLinks,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    for (shooter, pos, state, health, mut next_shot, held, input) in &mut shooters {
        if !health.is_alive() {
            continue;
        }
        let firing = input.is_some_and(|input| input.0.fire);
        if !firing || !next_shot.ready(tick) {
            continue;
        }
        let weapon = held.on(tick);
        next_shot.0 = Some(tick + fire_cooldown_ticks(weapon) as i32);
        let aim = look_direction(state.yaw, state.pitch);
        let origin = muzzle_origin(&spatial_query, pos.0, aim);
        for direction in shot_directions(state.yaw, state.pitch, weapon) {
            if let Some(stats) = party_stats.as_deref_mut() {
                stats.record_shot_fired(shooter.owner);
            }
            spawn_paint_ball(
                &mut commands,
                origin,
                PaintBall {
                    shooter: shooter.owner,
                    color: shooter.color,
                    team: shooter.team,
                    velocity: direction * PAINT_BALL_SPEED,
                    ticks_left: PAINT_BALL_MAX_TICKS,
                    authoritative: true,
                },
            );
            let shot = ShotFired {
                shooter: shooter.owner,
                color: shooter.color,
                team: shooter.team,
                origin,
                direction,
                tick,
            };
            for (remote_id, mut sender) in &mut links {
                if remote_id.0 != shooter.owner {
                    sender.send::<Shooter3dChannel>(shot);
                }
            }
        }
    }
}

/// Joiners only: update predicted [`NextShot`] and spawn this player's own cosmetic balls at once,
/// guarded by [`LastLocalShot`] so Lightyear rollback never spawns duplicates.
fn fire_shooter_local(
    timeline: Res<LocalTimeline>,
    spatial_query: SpatialQuery,
    mut last_shot: ResMut<LastLocalShot>,
    mut shooter: Single<LocalShooter, With<InputMarker<ShooterInput>>>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let (shooter, pos, state, health, ref mut next_shot, held, input) = *shooter;
    if !health.is_alive() || !input.0.fire || !next_shot.ready(tick) {
        return;
    }
    let weapon = held.on(tick);
    let cooldown = fire_cooldown_ticks(weapon);
    next_shot.0 = Some(tick + cooldown as i32);
    if last_shot.0.is_some_and(|last| last.covers(tick, cooldown)) {
        return;
    }
    last_shot.0 = Some(DrawnShot { tick, cooldown });
    let aim = look_direction(state.yaw, state.pitch);
    let origin = muzzle_origin(&spatial_query, pos.0, aim);
    for direction in shot_directions(state.yaw, state.pitch, weapon) {
        spawn_paint_ball(
            &mut commands,
            origin,
            PaintBall {
                shooter: shooter.owner,
                color: shooter.color,
                team: shooter.team,
                velocity: direction * PAINT_BALL_SPEED,
                ticks_left: PAINT_BALL_MAX_TICKS,
                authoritative: false,
            },
        );
    }
}

type RemoteShotReceivers<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut MessageReceiver<ShotFired>,
        Option<&'static RemoteTimeline>,
        Option<&'static PingManager>,
    ),
    (With<Client>, Without<LinkOf>),
>;

fn estimate_host_tick(
    last_received_tick: Option<Tick>,
    rtt: Duration,
    tick_duration: Duration,
) -> Option<Tick> {
    let tick = last_received_tick?;
    let half_rtt = TickDelta::from_duration(rtt / 2, tick_duration);
    Some((TickInstant::from(tick) + half_rtt).tick())
}

/// Joiners only: spawn cosmetic paint balls for other players' shots received from the host,
/// caught up to the host's timeline so lagged shots don't appear late.
fn receive_shots(
    fixed: Res<Time<Fixed>>,
    spatial_query: SpatialQuery,
    mut receivers: RemoteShotReceivers,
    mut commands: Commands,
) {
    let dt = fixed.timestep().as_secs_f32();
    for (mut receiver, remote_timeline, ping_manager) in &mut receivers {
        let host_tick = estimate_host_tick(
            remote_timeline.and_then(RemoteTimeline::last_received_tick),
            ping_manager.map_or(Duration::ZERO, PingManager::rtt),
            fixed.timestep(),
        );
        for shot in receiver.receive() {
            if !shot.origin.is_finite() || !shot.direction.is_finite() {
                continue;
            }
            let Some(dir) = shot.direction.try_normalize() else {
                continue;
            };
            let velocity = dir * PAINT_BALL_SPEED;
            let (position, velocity, ticks_left) = match host_tick {
                Some(now) => {
                    match catch_up_shot(&spatial_query, shot.origin, velocity, shot.tick, now, dt) {
                        Some(state) => state,
                        None => continue,
                    }
                }
                None => (shot.origin, velocity, PAINT_BALL_MAX_TICKS),
            };
            spawn_paint_ball(
                &mut commands,
                position,
                PaintBall {
                    shooter: shot.shooter,
                    color: shot.color,
                    team: shot.team,
                    velocity,
                    ticks_left,
                    authoritative: false,
                },
            );
        }
    }
}

type RemoteHitReceivers<'w, 's> =
    Query<'w, 's, &'static mut MessageReceiver<ShotHit>, (With<Client>, Without<LinkOf>)>;

/// Joiners only: forward host-confirmed [`ShotHit`] messages into local [`LocalHitConfirmed`]
/// events for the HUD hit marker.
fn receive_hit_confirmations(mut receivers: RemoteHitReceivers, mut commands: Commands) {
    for mut receiver in &mut receivers {
        for hit in receiver.receive() {
            commands.trigger(LocalHitConfirmed {
                knockout: hit.knockout,
            });
        }
    }
}

#[derive(SystemParam)]
struct HostHitBookkeeping<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    rules: Res<'w, Shooter3dRules>,
    scoreboard: Option<Single<'w, 's, &'static mut Scoreboard>>,
    party_stats: Option<ResMut<'w, PartyStats>>,
    hit_links: RemoteHitLinks<'w, 's>,
    local_client: Query<'w, 's, &'static LocalId, (With<Client>, With<Connected>)>,
    winning_moment: Option<Single<'w, 's, &'static WinningMoment>>,
}

type ShooterTarget<'w> = (
    Entity,
    &'w Shooter,
    &'w Position,
    &'w mut Health,
    &'w mut RespawnAt,
    &'w SpawnShield,
);

/// Step every paint ball with gravity and test its swept segment against arena colliders and
/// players. Authoritative balls (host) use Avian's [`SpatialQuery`] against both arena and player
/// colliders and deal damage until the round is won; cosmetic balls (joiners) use [`SpatialQuery`] against arena
/// colliders and a capsule check against interpolated opponents.
fn step_paint_balls(
    time: Res<Time>,
    spatial_query: SpatialQuery,
    mut host: HostHitBookkeeping,
    mut balls: Query<(Entity, &mut PaintBall, &mut PaintBallPosition)>,
    mut shooters: Query<ShooterTarget>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let tick = host.timeline.tick();
    let respawn_delay_ticks = countdown_ticks(host.rules.respawn_delay, host.fixed.timestep());
    let ball_shape = Collider::sphere(PAINT_BALL_RADIUS);
    let arena_and_players = LayerMask::from([ShooterLayer::Arena, ShooterLayer::Player]);
    let arena_only = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
    let host_owner = local_peer_id(&host.local_client);
    let undecided = undecided(host.winning_moment);

    for (ball_entity, mut ball, mut position) in &mut balls {
        if ball.ticks_left == 0 {
            commands.entity(ball_entity).despawn();
            continue;
        }
        ball.ticks_left -= 1;

        let start = position.0;
        ball.velocity.y -= PAINT_BALL_GRAVITY * dt;
        let end = start + ball.velocity * dt;

        if ball.authoritative {
            let mut excluded = EntityHashSet::new();
            for (entity, shooter, _, health, _, _) in &shooters {
                if !can_hit(&ball, shooter) || !health.is_alive() {
                    excluded.insert(entity);
                }
            }
            let filter = SpatialQueryFilter {
                mask: arena_and_players,
                excluded_entities: excluded,
            };
            match sweep_ball(&spatial_query, &ball_shape, start, end, &filter) {
                Some(hit) => {
                    commands.entity(ball_entity).despawn();
                    if let Ok((
                        target_entity,
                        target_shooter,
                        _,
                        mut health,
                        mut respawn_at,
                        shield,
                    )) = shooters.get_mut(hit.entity)
                    {
                        commands.trigger(PaintBallPlayerHit {
                            victim: target_shooter.owner,
                            position: hit.position,
                            direction: ball.velocity.with_y(0.0).normalize_or_zero(),
                            color: ball.color,
                        });
                        if shield.active(tick) || !undecided {
                            continue;
                        }
                        let knocked_out = apply_damage(
                            host.scoreboard.as_deref_mut().map(|board| &mut **board),
                            &mut commands,
                            target_entity,
                            target_shooter,
                            &mut health,
                            &mut respawn_at,
                            ball.shooter,
                            tick,
                            respawn_delay_ticks,
                        );
                        if let Some(stats) = host.party_stats.as_deref_mut() {
                            stats.record_shot_hit(ball.shooter, target_shooter.owner, knocked_out);
                        }
                        if Some(ball.shooter) == host_owner {
                            commands.trigger(LocalHitConfirmed {
                                knockout: knocked_out,
                            });
                        } else {
                            for (remote_id, mut sender) in &mut host.hit_links {
                                if remote_id.0 == ball.shooter {
                                    sender.send::<Shooter3dChannel>(ShotHit {
                                        knockout: knocked_out,
                                    });
                                }
                            }
                        }
                    } else {
                        commands.trigger(PaintBallWallHit {
                            position: hit.position,
                            normal: hit.normal,
                            color: ball.color,
                        });
                    }
                }
                None => {
                    position.0 = end;
                }
            }
        } else {
            let wall = sweep_ball(&spatial_query, &ball_shape, start, end, &arena_only);
            let player_hit = shooters
                .iter()
                .filter(|(_, shooter, _, health, _, _)| {
                    can_hit(&ball, shooter) && health.is_alive()
                })
                .filter_map(|(_, shooter, pos, ..)| {
                    segment_hits_vertical_capsule(start, end, pos.0)
                        .map(|t| (t, start.lerp(end, t), shooter.owner))
                })
                .min_by(|(a, ..), (b, ..)| a.total_cmp(b));

            match (player_hit, wall) {
                (Some((t_player, hit_pos, victim)), Some(wall_hit)) if t_player <= wall_hit.t => {
                    commands.entity(ball_entity).despawn();
                    commands.trigger(PaintBallPlayerHit {
                        victim,
                        position: hit_pos,
                        direction: ball.velocity.with_y(0.0).normalize_or_zero(),
                        color: ball.color,
                    });
                }
                (Some((_, hit_pos, victim)), None) => {
                    commands.entity(ball_entity).despawn();
                    commands.trigger(PaintBallPlayerHit {
                        victim,
                        position: hit_pos,
                        direction: ball.velocity.with_y(0.0).normalize_or_zero(),
                        color: ball.color,
                    });
                }
                (_, Some(wall_hit)) => {
                    commands.entity(ball_entity).despawn();
                    commands.trigger(PaintBallWallHit {
                        position: wall_hit.position,
                        normal: wall_hit.normal,
                        color: ball.color,
                    });
                }
                (None, None) => {
                    position.0 = end;
                }
            }
        }
    }
}

/// Approximate swept-segment hit fraction against an upright player capsule (used only for
/// cosmetic joiner balls against interpolated opponents that intentionally carry no `RigidBody`).
fn segment_hits_vertical_capsule(start: Vec3, end: Vec3, capsule_center: Vec3) -> Option<f32> {
    let half_seg = PLAYER_CAPSULE_LENGTH * 0.5;
    let hit_radius = PLAYER_RADIUS + PAINT_BALL_RADIUS;
    let delta = end - start;
    // Check horizontal distance to the capsule axis, then clamp the Y coordinate onto the capsule's
    // vertical spine segment to test exact capsule distance.
    let seg_len_sq = delta.length_squared();
    let mut best_t = None;
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let p = start + delta * t;
        let spine_y =
            p.y.clamp(capsule_center.y - half_seg, capsule_center.y + half_seg);
        let closest = Vec3::new(capsule_center.x, spine_y, capsule_center.z);
        if p.distance_squared(closest) <= hit_radius * hit_radius {
            best_t = Some(t);
            break;
        }
    }
    if best_t.is_none() && seg_len_sq > 1e-6 {
        // Also check the exact closest approach in XZ to the vertical axis.
        let d_xz = Vec2::new(delta.x, delta.z);
        let d_xz_sq = d_xz.length_squared();
        if d_xz_sq > 1e-6 {
            let to_cap = Vec2::new(capsule_center.x - start.x, capsule_center.z - start.z);
            let t = (to_cap.dot(d_xz) / d_xz_sq).clamp(0.0, 1.0);
            let p = start + delta * t;
            let spine_y =
                p.y.clamp(capsule_center.y - half_seg, capsule_center.y + half_seg);
            let closest = Vec3::new(capsule_center.x, spine_y, capsule_center.z);
            if p.distance_squared(closest) <= hit_radius * hit_radius {
                best_t = Some(t);
            }
        }
    }
    best_t
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::*;
    use bevy::ecs::entity::EntityHashSet;
    use bevy::ecs::system::SystemState;
    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{catch_up_shot, sweep_ball};
    use crate::arena::{COURTYARD, ShooterLayer, spawn_layout_colliders};
    use crate::body::{body_center_from_feet, player_collider, player_collision_layers};
    use crate::config::{ARENA_HALF_X, PAINT_BALL_RADIUS, PAINT_BALL_SPEED};
    use smocka_shared::network::NetworkPlugin;
    use smocka_shared::physics::PhysicsPlugin;

    fn arena_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();
        app.world_mut().resource_mut::<Time<Physics>>().unpause();
        spawn_layout_colliders(&mut app.world_mut().commands(), &COURTYARD);
        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);
        app
    }

    #[test]
    fn spatial_query_shot_hits_player_capsule_stops_at_cover_and_ignores_shooter() {
        let mut app = arena_app();
        // Spawn a shooter at (-4, 0, 0) and a target at (+4, 0, 0) — the central cover block sits
        // between them at x in [-1.5, 1.5], y in [0, 2.2], z in [-2.5, 2.5].
        let shooter_pos = body_center_from_feet(Vec3::new(-4.0, 0.0, 0.0));
        let target_pos = body_center_from_feet(Vec3::new(4.0, 0.0, 0.0));
        let open_target_pos = body_center_from_feet(Vec3::new(-4.0, 0.0, -5.0));

        let shooter = app
            .world_mut()
            .spawn((
                RigidBody::Kinematic,
                player_collider(),
                player_collision_layers(),
                Position(shooter_pos),
                Rotation::IDENTITY,
            ))
            .id();
        let covered_target = app
            .world_mut()
            .spawn((
                RigidBody::Kinematic,
                player_collider(),
                player_collision_layers(),
                Position(target_pos),
                Rotation::IDENTITY,
            ))
            .id();
        let open_target = app
            .world_mut()
            .spawn((
                RigidBody::Kinematic,
                player_collider(),
                player_collision_layers(),
                Position(open_target_pos),
                Rotation::IDENTITY,
            ))
            .id();

        app.update();
        app.world_mut().run_schedule(FixedPostUpdate);

        let mut sys = SystemState::<SpatialQuery>::new(app.world_mut());
        let query = sys.get(app.world()).unwrap();
        let ball = Collider::sphere(PAINT_BALL_RADIUS);
        let mut excluded = EntityHashSet::new();
        excluded.insert(shooter);
        let filter = SpatialQueryFilter {
            mask: LayerMask::from([ShooterLayer::Arena, ShooterLayer::Player]),
            excluded_entities: excluded,
        };

        // 1. Shot starting inside the shooter aimed at the open target ignores the shooter and
        //    hits the open target's capsule.
        let hit = sweep_ball(&query, &ball, shooter_pos, open_target_pos, &filter)
            .expect("should hit open target");
        assert_eq!(hit.entity, open_target);

        // 2. Shot aimed straight through the central cover stops on the cover, never reaching
        //    the target behind it.
        let blocked = sweep_ball(&query, &ball, shooter_pos, target_pos, &filter)
            .expect("should hit central cover");
        assert_ne!(blocked.entity, covered_target);
        assert!(
            blocked.position.x < -1.0,
            "stopped on west face of central cover: {}",
            blocked.position
        );
    }

    #[test]
    fn catch_up_shot_advances_with_gravity_and_stops_at_a_wall() {
        let mut app = arena_app();
        let mut sys = SystemState::<SpatialQuery>::new(app.world_mut());
        let query = sys.get(app.world()).unwrap();
        let dt = 1.0 / 128.0;

        // Open-air shot caught up by 16 ticks (125 ms) moves forward and drops slightly from gravity.
        let origin = Vec3::new(0.0, 2.0, -9.0);
        let velocity = Vec3::new(PAINT_BALL_SPEED, 0.0, 0.0);
        let (pos, vel, ticks_left) =
            catch_up_shot(&query, origin, velocity, Tick(100), Tick(116), dt)
                .expect("open shot should still be in flight");
        assert!(pos.x > origin.x + 4.0, "moved forward: {pos}");
        assert!(pos.y < origin.y, "dropped under gravity: {pos}");
        assert!(vel.y < 0.0);
        assert!(ticks_left < 384);

        // Shot aimed straight into the nearby east wall (x = ARENA_HALF_X) splats during catch-up.
        let near_wall = Vec3::new(ARENA_HALF_X - 2.0, 1.5, -9.0);
        let splatted = catch_up_shot(&query, near_wall, velocity, Tick(100), Tick(132), dt);
        assert!(splatted.is_none(), "should stop at the east wall");
    }

    #[test]
    fn each_weapon_fires_its_own_way() {
        use super::{fire_cooldown_ticks, shot_directions};
        use crate::body::{look_direction, look_rotation};
        use crate::config::{FIRE_COOLDOWN_TICKS, SPREAD_ANGLE};
        use smocka_shootout::pickups::BuffKind;

        let (yaw, pitch) = (0.8, 1.1);
        let aim = look_direction(yaw, pitch);
        for weapon in [None, Some(BuffKind::RapidFire)] {
            let shots: Vec<Vec3> = shot_directions(yaw, pitch, weapon).collect();
            assert_eq!(shots.len(), 1, "{weapon:?}");
            assert!(shots[0].distance(aim) < 1e-5, "{weapon:?}");
        }
        assert!(fire_cooldown_ticks(Some(BuffKind::RapidFire)) < FIRE_COOLDOWN_TICKS);
        assert_eq!(fire_cooldown_ticks(None), FIRE_COOLDOWN_TICKS);

        let fan: Vec<Vec3> = shot_directions(yaw, pitch, Some(BuffKind::Spread)).collect();
        assert_eq!(fan.len(), 3);
        assert!(fan[0].distance(aim) < 1e-5, "one goes where they aim");
        let right = look_rotation(yaw, pitch) * Vec3::X;
        for shot in &fan[1..] {
            assert!((shot.angle_between(aim) - SPREAD_ANGLE).abs() < 1e-3);
            // Straight to the side, even looking up.
            assert!((shot.dot(right).abs() - SPREAD_ANGLE.sin()).abs() < 1e-4);
        }
        assert!(fan[1].dot(right) * fan[2].dot(right) < 0.0, "either side");
    }

    #[test]
    fn a_joiner_draws_each_of_their_shots_once() {
        use bevy::ecs::system::RunSystemOnce;
        use lightyear::prelude::input::native::{ActionState, InputMarker};
        use lightyear::prelude::{LocalTimeline, PeerId};

        use super::{LastLocalShot, PaintBall, fire_shooter_local};
        use crate::body::{Health, NextShot, Shooter, ShooterState};
        use crate::config::{FIRE_COOLDOWN_TICKS, RAPID_FIRE_COOLDOWN_TICKS};
        use crate::pickups::HeldWeapon;
        use crate::shooter_input::ShooterInput;
        use smocka_shootout::pickups::{ActiveBuff, BuffKind};

        let mut app = arena_app();
        app.init_resource::<LastLocalShot>();
        let shooter = app
            .world_mut()
            .spawn((
                Shooter {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                    team: None,
                },
                Position(body_center_from_feet(Vec3::new(-4.0, 0.0, -5.0))),
                ShooterState {
                    yaw: 0.0,
                    pitch: 0.0,
                    grounded: true,
                    life: 0,
                },
                Health::full(3),
                NextShot::default(),
                HeldWeapon::default(),
                ActionState(ShooterInput {
                    fire: true,
                    ..default()
                }),
                InputMarker::<ShooterInput>::default(),
            ))
            .id();
        // Simulate `tick` (again, if it's an earlier one): how many balls have been drawn so far.
        let balls_after = |app: &mut App, tick: u32| {
            let mut timeline = LocalTimeline::default();
            timeline.apply_delta(tick as i32);
            app.insert_resource(timeline);
            let world = app.world_mut();
            world.run_system_once(fire_shooter_local).unwrap();
            world.query::<&PaintBall>().iter(world).count()
        };
        // What a rollback does when the host has another next shot than this app predicted.
        let correct_next_shot = |app: &mut App, next: Option<Tick>| {
            app.world_mut().get_mut::<NextShot>(shooter).unwrap().0 = next;
        };

        assert_eq!(balls_after(&mut app, 40), 1);
        // The input reached the host late, so it hadn't fired yet on tick 40, nor on tick 45.
        for tick in [40, 45] {
            correct_next_shot(&mut app, None);
            assert_eq!(balls_after(&mut app, tick), 1, "tick {tick}");
        }
        let second = 45 + FIRE_COOLDOWN_TICKS;
        assert_eq!(balls_after(&mut app, second), 2);

        // The host had already handed out Rapid Fire by then, which arrives only now.
        app.world_mut().get_mut::<HeldWeapon>(shooter).unwrap().0 = Some(ActiveBuff {
            kind: BuffKind::RapidFire,
            until: Tick(1000),
        });
        let third = second + RAPID_FIRE_COOLDOWN_TICKS;
        correct_next_shot(&mut app, Some(Tick(third)));
        assert_eq!(balls_after(&mut app, third), 3);
    }

    #[test]
    fn paint_balls_skip_the_shooter_and_teammates_but_hit_opponents() {
        use lightyear::prelude::PeerId;

        use super::{PaintBall, can_hit};
        use crate::body::Shooter;
        use crate::team::Team;

        let ball = |shooter, team| PaintBall {
            shooter: PeerId::Netcode(shooter),
            color: 0,
            team,
            velocity: Vec3::NEG_Z,
            ticks_left: 10,
            authoritative: true,
        };
        let shooter = |owner, team| Shooter {
            owner: PeerId::Netcode(owner),
            name: format!("P{owner}"),
            color: 0,
            team,
        };

        let ffa_ball = ball(1, None);
        assert!(!can_hit(&ffa_ball, &shooter(1, None)));
        assert!(can_hit(&ffa_ball, &shooter(2, None)));

        let blue_ball = ball(1, Some(Team::Blue));
        assert!(!can_hit(&blue_ball, &shooter(1, Some(Team::Blue))));
        assert!(!can_hit(&blue_ball, &shooter(2, Some(Team::Blue))));
        assert!(can_hit(&blue_ball, &shooter(3, Some(Team::Red))));
    }
}
