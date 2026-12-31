//! Each hero's body, health and score, and spawning them.

use std::f32::consts::{PI, TAU};

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::prelude::{AppInterpolationExt, InterpolationFns, InterpolationSampleContext, *};
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::{
    AIM_RIGHT, AIM_UP, BLAZE_MIGHT, DEFAULT_PITCH, PLAYER_CAPSULE_LENGTH, PLAYER_HEIGHT,
    PLAYER_RADIUS,
};
use super::fortress::{KeepLayer, SPAWNS};
use super::heroes::{HeroKind, PlayerHero};
use super::round::start_round;
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};

/// Who this is. Set as it spawns.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Hero {
    pub owner: PeerId,
    pub name: String,
    /// Index into [`PLAYER_COLORS`](smocka_shared::players::PLAYER_COLORS).
    pub color: u8,
    pub kind: HeroKind,
}

/// The host's word on how a hero is doing.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Vitals {
    pub health: f32,
    pub max: f32,
    /// How far along they are to getting up again (0 to 1), while knocked out.
    pub revival: f32,
    /// Can't be hurt until then.
    pub safe_until: Option<Tick>,
    /// Strikes harder until then, thanks to an ember.
    pub blaze_until: Option<Tick>,
}

impl Vitals {
    pub const fn full(max: f32) -> Self {
        Self {
            health: max,
            max,
            revival: 0.0,
            safe_until: None,
            blaze_until: None,
        }
    }

    pub fn is_up(self) -> bool {
        self.health > 0.0
    }

    pub fn is_safe(self, tick: Tick) -> bool {
        self.safe_until.is_some_and(|until| tick < until)
    }

    /// For how many more ticks they strike harder.
    pub fn blaze_left(self, tick: Tick) -> u32 {
        self.blaze_until
            .map_or(0, |until| (until - tick).max(0) as u32)
    }

    /// How many times as hard as usual they strike.
    pub fn might(self, tick: Tick) -> f32 {
        if self.blaze_left(tick) > 0 {
            BLAZE_MIGHT
        } else {
            1.0
        }
    }
}

/// What a hero did for the keep so far.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub points: u32,
    pub kills: u32,
    pub revives: u32,
}

/// Host only: how long ago a hero was last hurt, and fractions of a point not yet given.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Ledger {
    pub unhurt_secs: f32,
    pub loose_points: f32,
}

/// How a hero stands and moves. Predicted.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct HeroState {
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
    pub walk_velocity: Vec2,
    pub knockback: Vec3,
    /// Goes up as they come back somewhere else, so nobody sees them slide there.
    pub life: u16,
}

impl HeroState {
    /// Looking out at the lake.
    pub const START: Self = Self {
        yaw: 0.0,
        pitch: DEFAULT_PITCH,
        grounded: true,
        walk_velocity: Vec2::ZERO,
        knockback: Vec3::ZERO,
        life: 0,
    };
}

/// When a hero last attacked. Predicted.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deeds {
    pub attack: Option<Tick>,
    pub special: Option<Tick>,
}

impl Deeds {
    /// How long ago, on `tick`, `since` was, in seconds.
    pub fn secs_since(since: Option<Tick>, tick: Tick, dt: f32) -> Option<f32> {
        since.map(|since| (tick - since).max(0) as f32 * dt)
    }

    pub fn can_attack(self, kind: HeroKind, tick: Tick, dt: f32) -> bool {
        Self::secs_since(self.attack, tick, dt).is_none_or(|secs| secs >= kind.stats().attack_secs)
    }

    pub fn can_use_special(self, kind: HeroKind, tick: Tick, dt: f32) -> bool {
        self.special_ready(kind, tick, dt) >= 1.0
    }

    /// How far the second attack is to being ready again, from 0 to 1.
    pub fn special_ready(self, kind: HeroKind, tick: Tick, dt: f32) -> f32 {
        Self::secs_since(self.special, tick, dt).map_or(1.0, |secs| {
            (secs / kind.stats().special_cooldown_secs).min(1.0)
        })
    }
}

/// `angle` within `(-π, π]`.
pub fn normalize_angle(angle: f32) -> f32 {
    let wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped <= -PI {
        wrapped + TAU
    } else {
        wrapped
    }
}

pub fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    normalize_angle(a + normalize_angle(b - a) * t)
}

pub fn look_rotation(yaw: f32, pitch: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
}

pub fn look_direction(yaw: f32, pitch: f32) -> Vec3 {
    look_rotation(yaw, pitch) * Vec3::NEG_Z
}

/// The middle of a body whose feet are at `feet`.
pub fn body_center(feet: Vec3) -> Vec3 {
    feet + Vec3::Y * PLAYER_HEIGHT / 2.0
}

/// Where a hero whose middle is at `center` shoots from. The camera looks through it too.
pub fn aim_origin(center: Vec3, yaw: f32) -> Vec3 {
    center + Vec3::Y * AIM_UP + Quat::from_rotation_y(yaw) * Vec3::X * AIM_RIGHT
}

fn body() -> impl Bundle {
    (
        RigidBody::Kinematic,
        CustomPositionIntegration,
        Collider::capsule(PLAYER_RADIUS, PLAYER_CAPSULE_LENGTH),
        CollisionLayers::new(KeepLayer::Hero, LayerMask::ALL),
    )
}

type Pose = (
    Position,
    Rotation,
    LinearVelocity,
    AngularVelocity,
    HeroState,
);

fn interpolate_pose(start: Pose, end: Pose, ctx: InterpolationSampleContext) -> Pose {
    if start.4.life != end.4.life {
        return end;
    }
    let t = ctx.t;
    (
        Position(start.0.0.lerp(end.0.0, t)),
        Rotation(start.1.0.slerp(end.1.0, t)),
        LinearVelocity(start.2.0.lerp(end.2.0, t)),
        AngularVelocity(start.3.0.lerp(end.3.0, t)),
        blend(start.4, end.4, t),
    )
}

fn blend(start: HeroState, end: HeroState, t: f32) -> HeroState {
    HeroState {
        yaw: lerp_angle(start.yaw, end.yaw, t),
        pitch: start.pitch.lerp(end.pitch, t),
        grounded: if t < 0.5 {
            start.grounded
        } else {
            end.grounded
        },
        walk_velocity: start.walk_velocity.lerp(end.walk_velocity, t),
        knockback: start.knockback.lerp(end.knockback, t),
        life: end.life,
    }
}

impl Ease for HeroState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            if start.life == end.life {
                blend(start, end, t)
            } else {
                end
            }
        })
    }
}

pub struct BodyPlugin;

impl Plugin for BodyPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Hero>().replicate();
        app.component::<HeroState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Deeds>().replicate().predict();
        app.component::<Vitals>().replicate();
        app.component::<Tally>().replicate();
        app.interpolate_bundle_with::<Pose>(InterpolationFns::interpolate_with_context(
            interpolate_pose,
        ));
        app.add_systems(
            OnEnter(PHASE),
            spawn_heroes.after(start_round).run_if(is_host),
        );
        app.add_observer(give_predicted_bodies);
    }
}

fn give_predicted_bodies(
    trigger: On<Add<Predicted>>,
    heroes: Query<(), With<Hero>>,
    mut commands: Commands,
) {
    if heroes.contains(trigger.entity) {
        commands.entity(trigger.entity).insert(body());
    }
}

/// Host only: spawn a hero for everyone who plays. The host's own peer isn't an
/// [`InterpolationTarget`], as it would then leave the others' heroes standing still.
fn spawn_heroes(
    participants: Single<&Participants>,
    players: Query<(&Player, Option<&PlayerHero>, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    let host = local_peer_id(&host);
    let seated = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, ..)| player.id == *id));
    for ((player, hero, controlled_by), spawn) in seated.zip(SPAWNS.into_iter().cycle()) {
        let kind = hero.map_or(HeroKind::default(), |hero| hero.0);
        let center = body_center(spawn);
        debug!(
            "Spawning {} ({:?}) as {}",
            player.name,
            player.id,
            kind.name()
        );
        commands.spawn((
            (
                Hero {
                    owner: player.id,
                    name: player.name.clone(),
                    color: player.color,
                    kind,
                },
                Vitals::full(kind.stats().health),
                HeroState::START,
                Deeds::default(),
                Tally::default(),
                Ledger::default(),
            ),
            (
                body(),
                Position(center),
                Rotation::default(),
                LinearVelocity::ZERO,
                AngularVelocity::ZERO,
                Transform::from_translation(center),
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
