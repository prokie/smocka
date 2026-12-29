//! Paint balls: firing, broadcasting shots as where, which way and on which tick rather than as
//! replicated entities, and stepping balls with swept hit detection (see [`check_ball_step`]).
//!
//! Each peer simulates paint balls along their straight lines locally. The shooting peer spawns
//! its own cosmetic ball immediately on the tick it fires (preventing duplicates across rollback),
//! while the host spawns an authoritative ball, broadcasts [`ShotFired`] to everyone else, and
//! decides hits, hit points and knockouts.

mod ballistics;

pub use ballistics::{
    BallHit, WallImpact, catch_up_shot, check_ball_step, reflect, segment_exits_rect,
    segment_hits_circle, segment_hits_rect, wall_hit,
};

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::core::time::{TickDelta, TickInstant};
use lightyear::prelude::client::RemoteTimeline;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::{PingManager, server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::arena::ArenaId;
use super::config::{
    FIRE_COOLDOWN_TICKS, MUZZLE_OFFSET, PAINT_BALL_BOUNCES, PAINT_BALL_SPEED,
    RAPID_FIRE_COOLDOWN_TICKS, SPREAD_ANGLE,
};
use super::gunner::{Gunner, GunnerState, Health, NextShot};
use super::pickups::{BuffKind, GunnerBuff};
use super::round::{ShootoutDirector, Target, apply_damage};
use super::shootout_input::ShootoutInput;
use super::team::Team;
use super::{PHASE, ShootoutSystems, paint_ball_bounces};
use smocka_shared::minigames::settings::{MinigameSettings, PublishedSettings};
use smocka_shared::minigames::smoothing::PreviousTick;
use smocka_shared::minigames::util::normalize_angle;
use smocka_shared::network::is_host;
use smocka_shared::party::PartyStats;
use smocka_shared::session::{WinningMoment, undecided};

/// The channel shootout shots travel on: reliable and unordered, since each shot carries its own
/// starting tick and flies independently.
pub struct ShootoutChannel;

/// Host to other peers: a gunner fired a paint ball. Sent to everyone except the shooter (who
/// already drew their own) and the host's own client (which already holds the authoritative ball).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ShotFired {
    /// Who fired it (also who it cannot hit).
    pub shooter: PeerId,
    /// The shooter's colour index (personal or team), for tinting the ball even if they leave.
    pub color: u8,
    /// The shooter's team in team mode, so paint balls pass harmlessly through teammates.
    pub team: Option<Team>,
    /// Where the ball starts, in world units (the barrel tip).
    pub origin: Vec2,
    /// Direction of travel, in radians anticlockwise from facing right (+x).
    pub angle: f32,
    /// The tick on which the shot was fired.
    pub tick: Tick,
}

/// A paint ball in flight. Never replicated: every peer spawns and steps its own local entities,
/// and only the host's `authoritative` balls deal damage or knock gunners out.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PaintBall {
    pub shooter: PeerId,
    pub color: u8,
    pub team: Option<Team>,
    pub velocity: Vec2,
    /// How many more walls it ricochets off before it splats.
    pub bounces_left: u8,
    pub authoritative: bool,
}

/// Local only: triggered when a paint ball hits the border wall or a cover block, so
/// [`sounds`](super::sounds) can play a splat and
/// [`ShootoutVisualsPlugin`](super::ShootoutVisualsPlugin) can leave a decal.
#[derive(Event, Debug, Clone, Copy)]
pub struct PaintBallWallHit {
    pub position: Vec2,
    pub color: u8,
}

/// Local only: triggered when a paint ball hits a gunner, so
/// [`ShootoutVisualsPlugin`](super::ShootoutVisualsPlugin) can leave a paint splat on the floor.
#[derive(Event, Debug, Clone, Copy)]
pub struct PaintBallGunnerHit {
    pub position: Vec2,
    pub color: u8,
}

/// Where a [`PaintBall`] is, in world units. Smoothed between fixed ticks when drawn.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PaintBallPosition(pub Vec2);

impl Ease for PaintBallPosition {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            PaintBallPosition(start.0.lerp(end.0, t))
        })
    }
}

/// Local only (on joiners): the latest shot this client spawned a cosmetic paint ball for from its
/// own gunner, so a Lightyear rollback replaying that tick — or clearing `NextShot` at a later tick
/// inside the same cooldown because the host hadn't received the fire input yet — doesn't spawn a
/// duplicate. Reset each shootout.
#[derive(Resource, Default, Debug)]
struct LastLocalShot(Option<DrawnShot>);

/// A shot this client already spawned its cosmetic paint balls for. Also used by
/// 3D Shooter.
#[derive(Debug, Clone, Copy)]
pub struct DrawnShot {
    pub tick: Tick,
    /// In ticks, going by the buff known at the time.
    pub cooldown: u32,
}

impl DrawnShot {
    /// Whether a shot on `tick` is this one again rather than the next one. `cooldown` is what the
    /// buff known now gives: buffs arrive from the host a bit late, so Rapid Fire may already have
    /// shortened this shot's cooldown there.
    pub fn covers(self, tick: Tick, cooldown: u32) -> bool {
        tick < self.tick + self.cooldown.min(cooldown) as i32
    }
}

/// Registers [`ShotFired`] and runs firing and paint ball movement on every peer.
pub struct ShotsPlugin;

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_channel::<ShootoutChannel>(ChannelSettings {
            mode: ChannelMode::UnorderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<ShotFired>()
            .add_direction(NetworkDirection::ServerToClient);

        app.init_resource::<LastLocalShot>();
        app.add_systems(OnEnter(PHASE), reset_last_local_shot);
        app.add_systems(
            FixedUpdate,
            (
                fire_gunners_host
                    .in_set(ShootoutSystems::Fire)
                    .run_if(is_host),
                fire_gunner_local
                    .in_set(ShootoutSystems::Fire)
                    .run_if(not(is_host)),
                step_paint_balls
                    .in_set(ShootoutSystems::MoveBalls)
                    .run_if(not(resource_exists::<Rollback>)),
            )
                .run_if(in_state(PHASE)),
        );
        // Runs in `Update` so shots aren't missed on high-refresh frames with zero fixed ticks.
        app.add_systems(
            Update,
            receive_shots.run_if(in_state(PHASE).and_then(not(is_host))),
        );
    }
}

fn reset_last_local_shot(mut last: ResMut<LastLocalShot>) {
    last.0 = None;
}

/// Where a shot leaves `state`'s barrel, in world units.
pub fn muzzle_position(state: GunnerState) -> Vec2 {
    state.position + Vec2::from_angle(state.aim) * MUZZLE_OFFSET
}

/// Fire cooldown in fixed ticks given a gunner's active weapon buff.
pub fn fire_cooldown_ticks(buff: Option<BuffKind>) -> u32 {
    match buff {
        Some(BuffKind::RapidFire) => RAPID_FIRE_COOLDOWN_TICKS,
        _ => FIRE_COOLDOWN_TICKS,
    }
}

/// Angle offsets (in radians from `state.aim`) fired per trigger pull given a gunner's active buff.
pub fn shot_angle_offsets(buff: Option<BuffKind>) -> &'static [f32] {
    match buff {
        Some(BuffKind::Spread) => &[-SPREAD_ANGLE, 0.0, SPREAD_ANGLE],
        _ => &[0.0],
    }
}

/// Whether `ball` can hit `gunner`: paint balls ignore their own shooter and, in team mode, pass
/// harmlessly through teammates.
pub fn can_hit(ball: &PaintBall, gunner: &Gunner) -> bool {
    gunner.owner != ball.shooter && ball.team.is_none_or(|team| gunner.team != Some(team))
}

fn spawn_paint_ball(commands: &mut Commands, origin: Vec2, ball: PaintBall) {
    commands.spawn((
        ball,
        PaintBallPosition(origin),
        PreviousTick(PaintBallPosition(origin)),
        DespawnOnExit(PHASE),
    ));
}

/// Remote client links that receive [`ShotFired`] from the host (excludes the host's own client).
type RemoteShotLinks<'w, 's> = Query<
    'w,
    's,
    (&'static RemoteId, &'static mut MessageSender<ShotFired>),
    (With<ClientOf>, Without<Client>),
>;

/// The components read when this peer's own predicted gunner fires locally.
type LocalGunner<'w> = (
    &'w Gunner,
    &'w GunnerState,
    &'w mut NextShot,
    Option<&'w GunnerBuff>,
    &'w ActionState<ShootoutInput>,
);

/// The components read when the host fires gunners.
type HostGunner<'w> = (
    &'w Gunner,
    &'w GunnerState,
    &'w mut NextShot,
    Option<&'w GunnerBuff>,
    Option<&'w ActionState<ShootoutInput>>,
);

/// Host only: fire gunners holding Fire whose cooldown is up, spawn authoritative balls, and
/// broadcast [`ShotFired`] to every remote client other than the shooter.
fn fire_gunners_host(
    timeline: Res<LocalTimeline>,
    settings: Res<MinigameSettings>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut gunners: Query<HostGunner>,
    mut links: RemoteShotLinks,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let bounces_left = paint_ball_bounces(&settings);
    for (gunner, state, mut next_shot, buff, input) in &mut gunners {
        let firing = input.is_some_and(|input| input.0.fire);
        if !firing || !next_shot.ready(tick) {
            continue;
        }
        let active_buff = buff.and_then(|buff| buff.active(tick));
        next_shot.0 = Some(tick + fire_cooldown_ticks(active_buff) as i32);
        let origin = muzzle_position(*state);
        for &offset in shot_angle_offsets(active_buff) {
            let angle = normalize_angle(state.aim + offset);
            let velocity = Vec2::from_angle(angle) * PAINT_BALL_SPEED;
            if let Some(stats) = party_stats.as_deref_mut() {
                stats.record_shot_fired(gunner.owner);
            }
            spawn_paint_ball(
                &mut commands,
                origin,
                PaintBall {
                    shooter: gunner.owner,
                    color: gunner.color,
                    team: gunner.team,
                    velocity,
                    bounces_left,
                    authoritative: true,
                },
            );
            let shot = ShotFired {
                shooter: gunner.owner,
                color: gunner.color,
                team: gunner.team,
                origin,
                angle,
                tick,
            };
            for (remote_id, mut sender) in &mut links {
                if remote_id.0 != gunner.owner {
                    sender.send::<ShootoutChannel>(shot);
                }
            }
        }
    }
}

/// Joiners only: how many times a new paint ball ricochets, from the settings the host published.
fn published_bounces(settings: Option<Single<&PublishedSettings>>) -> u8 {
    settings.map_or(PAINT_BALL_BOUNCES, |settings| paint_ball_bounces(&settings))
}

/// Joiners only: update this player's predicted [`NextShot`] and spawn their own cosmetic paint
/// ball the moment they fire, without waiting for a round trip to the host.
fn fire_gunner_local(
    timeline: Res<LocalTimeline>,
    settings: Option<Single<&PublishedSettings>>,
    mut last_shot: ResMut<LastLocalShot>,
    mut gunner: Single<LocalGunner, With<InputMarker<ShootoutInput>>>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let (gunner, state, ref mut next_shot, buff, input) = *gunner;
    if !input.0.fire || !next_shot.ready(tick) {
        return;
    }
    let active_buff = buff.and_then(|buff| buff.active(tick));
    let cooldown = fire_cooldown_ticks(active_buff);
    next_shot.0 = Some(tick + cooldown as i32);
    // A Lightyear rollback replays earlier ticks — and if the host hadn't received our fire input
    // by a later tick, rollback clears `NextShot` inside our cooldown too. Keep `NextShot` in sync
    // with the host, but don't draw a second cosmetic ball before the previous shot's cooldown has
    // elapsed.
    if last_shot.0.is_some_and(|last| last.covers(tick, cooldown)) {
        return;
    }
    last_shot.0 = Some(DrawnShot { tick, cooldown });
    let origin = muzzle_position(*state);
    let bounces_left = published_bounces(settings);
    for &offset in shot_angle_offsets(active_buff) {
        let angle = normalize_angle(state.aim + offset);
        let velocity = Vec2::from_angle(angle) * PAINT_BALL_SPEED;
        spawn_paint_ball(
            &mut commands,
            origin,
            PaintBall {
                shooter: gunner.owner,
                color: gunner.color,
                team: gunner.team,
                velocity,
                bounces_left,
                authoritative: false,
            },
        );
    }
}

/// Remote client receivers for [`ShotFired`] along with the estimated host timeline.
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

/// Joiners only: spawn cosmetic paint balls for other players' shots sent by the host, caught up
/// to where the host's timeline currently has them so lagged shots don't appear late.
fn receive_shots(
    fixed: Res<Time<Fixed>>,
    arena: Option<Single<&ArenaId>>,
    settings: Option<Single<&PublishedSettings>>,
    mut receivers: RemoteShotReceivers,
    mut commands: Commands,
) {
    let dt = fixed.timestep().as_secs_f32();
    let cover = arena.map(|id| **id).unwrap_or_default().layout().cover;
    let bounces = published_bounces(settings);
    for (mut receiver, remote_timeline, ping_manager) in &mut receivers {
        let host_tick = estimate_host_tick(
            remote_timeline.and_then(RemoteTimeline::last_received_tick),
            ping_manager.map_or(Duration::ZERO, PingManager::rtt),
            fixed.timestep(),
        );
        for shot in receiver.receive() {
            if !shot.origin.is_finite() || !shot.angle.is_finite() {
                continue;
            }
            let velocity = Vec2::from_angle(shot.angle) * PAINT_BALL_SPEED;
            let (position, velocity, bounces_left) = match host_tick {
                Some(now) => {
                    match catch_up_shot(shot.origin, velocity, bounces, shot.tick, now, dt, cover) {
                        Some(state) => state,
                        None => continue,
                    }
                }
                None => (shot.origin, velocity, bounces),
            };
            spawn_paint_ball(
                &mut commands,
                position,
                PaintBall {
                    shooter: shot.shooter,
                    color: shot.color,
                    team: shot.team,
                    velocity,
                    bounces_left,
                    authoritative: false,
                },
            );
        }
    }
}

/// Optional host-only bookkeeping updated when an authoritative paint ball hits a gunner.
#[derive(SystemParam)]
struct ShotHitState<'w, 's> {
    arena: Option<Single<'w, 's, &'static ArenaId>>,
    party_stats: Option<ResMut<'w, PartyStats>>,
    director: Option<ResMut<'w, ShootoutDirector>>,
    winning_moment: Option<Single<'w, 's, &'static WinningMoment>>,
}

/// Move every paint ball along its line and check the stretch it covered against the walls,
/// cover and other gunners. A ball ricochets off walls until it has no
/// [`bounces_left`](PaintBall::bounces_left), then splats on the next one. Only the host's
/// authoritative balls reduce [`Health`] and knock gunners out, until the shootout is won.
fn step_paint_balls(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    mut state: ShotHitState,
    mut balls: Query<(Entity, &mut PaintBall, &mut PaintBallPosition)>,
    mut gunners: Query<(Entity, &Gunner, &GunnerState, &mut Health)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let tick = timeline.tick();
    let cover = state
        .arena
        .as_deref()
        .map(|id| **id)
        .unwrap_or_default()
        .layout()
        .cover;
    let undecided = undecided(state.winning_moment);
    for (ball_entity, mut ball, mut position) in &mut balls {
        let start = position.0;
        let end = start + ball.velocity * dt;
        let hit = check_ball_step(
            start,
            end,
            cover,
            gunners
                .iter()
                .filter(|(_, gunner, _, health)| health.remaining > 0 && can_hit(&ball, gunner))
                .map(|(entity, _, state, _)| (entity, state.position)),
        );
        match hit {
            Some(BallHit::Wall(impact)) => {
                let hit_pos = start.lerp(end, impact.t);
                commands.trigger(PaintBallWallHit {
                    position: hit_pos,
                    color: ball.color,
                });
                if impact.t > 0.0 && ball.bounces_left > 0 {
                    ball.bounces_left -= 1;
                    ball.velocity = reflect(ball.velocity, impact.normal);
                    let nudged = hit_pos + impact.normal * 0.05;
                    let after_bounce = nudged + ball.velocity * ((1.0 - impact.t) * dt);
                    position.0 = if wall_hit(nudged, after_bounce, cover).is_none() {
                        after_bounce
                    } else {
                        nudged
                    };
                } else {
                    commands.entity(ball_entity).despawn();
                }
            }
            Some(BallHit::Gunner { t, target }) => {
                commands.entity(ball_entity).despawn();
                commands.trigger(PaintBallGunnerHit {
                    position: start.lerp(end, t),
                    color: ball.color,
                });
                if ball.authoritative
                    && undecided
                    && let Ok((entity, gunner, at, mut health)) = gunners.get_mut(target)
                {
                    let source = format!("{:?}", ball.shooter);
                    let knocked_out = apply_damage(
                        state.director.as_deref_mut(),
                        &mut commands,
                        Target {
                            entity,
                            gunner,
                            position: at.position,
                        },
                        &mut health,
                        tick,
                        &source,
                    );
                    if let Some(stats) = state.party_stats.as_deref_mut() {
                        stats.record_shot_hit(ball.shooter, gunner.owner, knocked_out);
                    }
                }
            }
            None => {
                position.0 = end;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::input::native::{ActionState, InputMarker};
    use lightyear::prelude::{LocalTimeline, PeerId, Tick};

    use super::{
        LastLocalShot, PaintBall, can_hit, fire_cooldown_ticks, fire_gunner_local,
        shot_angle_offsets,
    };
    use crate::config::{FIRE_COOLDOWN_TICKS, RAPID_FIRE_COOLDOWN_TICKS, SPREAD_ANGLE};
    use crate::gunner::{Gunner, GunnerState, NextShot};
    use crate::pickups::{ActiveBuff, BuffKind, GunnerBuff};
    use crate::shootout_input::ShootoutInput;
    use crate::team::Team;

    #[test]
    fn weapon_buffs_adjust_fire_cooldown_and_spread_fan() {
        assert_eq!(fire_cooldown_ticks(None), FIRE_COOLDOWN_TICKS);
        assert_eq!(
            fire_cooldown_ticks(Some(BuffKind::RapidFire)),
            RAPID_FIRE_COOLDOWN_TICKS
        );
        assert_eq!(
            fire_cooldown_ticks(Some(BuffKind::Spread)),
            FIRE_COOLDOWN_TICKS
        );
        assert_eq!(shot_angle_offsets(None), &[0.0]);
        assert_eq!(shot_angle_offsets(Some(BuffKind::RapidFire)), &[0.0]);
        assert_eq!(
            shot_angle_offsets(Some(BuffKind::Spread)),
            &[-SPREAD_ANGLE, 0.0, SPREAD_ANGLE]
        );
    }

    #[test]
    fn step_paint_balls_is_skipped_during_rollback() {
        use std::time::Duration;

        use bevy::prelude::*;
        use lightyear::prelude::{LocalTimeline, Rollback};

        use super::{PaintBallPosition, ShootoutSystems, step_paint_balls};
        use crate::PHASE;
        use smocka_shared::session::SessionPhase;

        let mut app = App::new();
        app.insert_resource(State::new(SessionPhase::Playing(
            smocka_shared::minigames::Minigame::Shootout,
        )));
        app.init_resource::<LocalTimeline>();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(16));
        app.insert_resource(time);
        app.add_systems(
            Update,
            step_paint_balls
                .in_set(ShootoutSystems::MoveBalls)
                .run_if(not(resource_exists::<Rollback>))
                .run_if(in_state(PHASE)),
        );
        let ball = app
            .world_mut()
            .spawn((
                PaintBall {
                    shooter: PeerId::Netcode(1),
                    color: 0,
                    team: None,
                    velocity: Vec2::X * 100.0,
                    bounces_left: 0,
                    authoritative: false,
                },
                PaintBallPosition(Vec2::new(0.0, 140.0)),
            ))
            .id();

        app.world_mut().insert_resource(Rollback::FromState);
        app.update();
        assert_eq!(
            app.world().get::<PaintBallPosition>(ball).unwrap().0,
            Vec2::new(0.0, 140.0),
            "ball must not step during rollback"
        );

        app.world_mut().remove_resource::<Rollback>();
        app.update();
        assert!(
            app.world().get::<PaintBallPosition>(ball).unwrap().0.x > 0.0,
            "ball should step once rollback ends"
        );
    }

    #[test]
    fn estimate_host_tick_advances_last_received_tick_by_half_rtt() {
        use std::time::Duration;

        use lightyear::prelude::Tick;

        let tick_duration = Duration::from_secs_f64(1.0 / 64.0);
        assert_eq!(
            super::estimate_host_tick(None, Duration::from_millis(100), tick_duration),
            None
        );
        // 100 ms RTT -> 50 ms one-way -> 3.2 ticks at 64 Hz -> floor to +3 ticks.
        assert_eq!(
            super::estimate_host_tick(Some(Tick(100)), Duration::from_millis(100), tick_duration),
            Some(Tick(103))
        );
        assert_eq!(
            super::estimate_host_tick(Some(Tick(100)), Duration::ZERO, tick_duration),
            Some(Tick(100))
        );
    }

    #[test]
    fn paint_balls_skip_the_shooter_and_teammates_but_hit_opponents() {
        let ball = |shooter, team| PaintBall {
            shooter: PeerId::Netcode(shooter),
            color: 0,
            team,
            velocity: Vec2::X,
            bounces_left: 1,
            authoritative: true,
        };
        let gunner = |owner, team| Gunner {
            owner: PeerId::Netcode(owner),
            name: format!("P{owner}"),
            color: 0,
            team,
        };

        // Free-for-all: skips only the shooter.
        let ffa_ball = ball(1, None);
        assert!(!can_hit(&ffa_ball, &gunner(1, None)));
        assert!(can_hit(&ffa_ball, &gunner(2, None)));

        // Teams: skips shooter and teammates, hits the opposing team.
        let blue_ball = ball(1, Some(Team::Blue));
        assert!(!can_hit(&blue_ball, &gunner(1, Some(Team::Blue))));
        assert!(!can_hit(&blue_ball, &gunner(2, Some(Team::Blue))));
        assert!(can_hit(&blue_ball, &gunner(3, Some(Team::Red))));
    }

    /// A joiner's app with just [`fire_gunner_local`], and their own gunner, which holds Fire.
    fn firing_joiner() -> (App, Entity) {
        let mut app = App::new();
        app.init_resource::<LocalTimeline>();
        app.init_resource::<LastLocalShot>();
        app.add_systems(Update, fire_gunner_local);
        let gunner = app
            .world_mut()
            .spawn((
                Gunner {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                    team: None,
                },
                GunnerState::at(Vec2::ZERO),
                NextShot::default(),
                GunnerBuff::default(),
                ActionState(ShootoutInput {
                    fire: true,
                    ..default()
                }),
                InputMarker::<ShootoutInput>::default(),
            ))
            .id();
        (app, gunner)
    }

    /// Simulate `tick` (again, if it's an earlier one), and return how many balls have been drawn
    /// so far.
    fn balls_after(app: &mut App, tick: u32) -> usize {
        let mut timeline = LocalTimeline::default();
        timeline.apply_delta(tick as i32);
        app.insert_resource(timeline);
        app.update();
        let world = app.world_mut();
        world.query::<&PaintBall>().iter(world).count()
    }

    fn next_shot(app: &App, gunner: Entity) -> Option<Tick> {
        app.world().get::<NextShot>(gunner).unwrap().0
    }

    /// What a rollback does when the host has another `next` than this app predicted.
    fn correct_next_shot(app: &mut App, gunner: Entity, next: Option<Tick>) {
        app.world_mut().get_mut::<NextShot>(gunner).unwrap().0 = next;
    }

    fn give_rapid_fire(app: &mut App, gunner: Entity, until: u32) {
        app.world_mut().get_mut::<GunnerBuff>(gunner).unwrap().0 = Some(ActiveBuff {
            kind: BuffKind::RapidFire,
            until: Tick(until),
        });
    }

    #[test]
    fn local_shot_does_not_duplicate_when_rollback_clears_next_shot_within_cooldown() {
        let (mut app, gunner) = firing_joiner();

        // Initial predicted shot on tick 40 spawns 1 cosmetic ball.
        assert_eq!(balls_after(&mut app, 40), 1);
        assert_eq!(
            next_shot(&app, gunner),
            Some(Tick(40) + FIRE_COOLDOWN_TICKS as i32)
        );

        // Same-tick rollback replay keeps NextShot without duplicating.
        correct_next_shot(&mut app, gunner, None);
        assert_eq!(balls_after(&mut app, 40), 1);

        // Host hadn't received the fire input yet by tick 60, so rollback resets NextShot to None
        // at tick 60 (still inside the cooldown from tick 40): updates NextShot without spawning a
        // duplicate cosmetic ball.
        correct_next_shot(&mut app, gunner, None);
        assert_eq!(balls_after(&mut app, 60), 1);
        assert_eq!(
            next_shot(&app, gunner),
            Some(Tick(60) + FIRE_COOLDOWN_TICKS as i32)
        );

        // Once the new NextShot cooldown expires (tick 60 + FIRE_COOLDOWN_TICKS), firing again
        // spawns a second ball cleanly. Give RapidFire for this shot, then let it expire before the
        // third shot to verify the shorter cooldown from when the second shot was fired is kept.
        let second_tick = 60 + FIRE_COOLDOWN_TICKS;
        give_rapid_fire(&mut app, gunner, second_tick + 10);
        assert_eq!(balls_after(&mut app, second_tick), 2);
        assert_eq!(
            balls_after(&mut app, second_tick + RAPID_FIRE_COOLDOWN_TICKS),
            3
        );
    }

    #[test]
    fn every_shot_is_drawn_when_rapid_fire_arrives_after_firing_with_it() {
        let (mut app, gunner) = firing_joiner();

        // The host already gave this gunner Rapid Fire, but this app doesn't know when it fires.
        assert_eq!(balls_after(&mut app, 40), 1);

        // Then the buff arrives, along with the host's shorter cooldown for that shot.
        give_rapid_fire(&mut app, gunner, 1000);
        let second_tick = 40 + RAPID_FIRE_COOLDOWN_TICKS;
        correct_next_shot(&mut app, gunner, Some(Tick(second_tick)));

        // The host fires again as soon as that's over, so the ball must be drawn here too.
        assert_eq!(balls_after(&mut app, second_tick - 1), 1);
        assert_eq!(balls_after(&mut app, second_tick), 2);
        assert_eq!(
            balls_after(&mut app, second_tick + RAPID_FIRE_COOLDOWN_TICKS),
            3
        );

        // Replaying the last shot's tick still doesn't draw it twice.
        correct_next_shot(&mut app, gunner, None);
        assert_eq!(
            balls_after(&mut app, second_tick + RAPID_FIRE_COOLDOWN_TICKS),
            3
        );
    }
}
