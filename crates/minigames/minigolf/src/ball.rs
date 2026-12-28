//! Each player's golf ball: replicated identity and predicted/interpolated physical state.

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::BALL_RADIUS;
use super::course::{hole_layout, normalize_angle};
use super::round::{GolfMatch, start_match};
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};

/// Who owns this golf ball. Set once at spawn so identity persists even if they disconnect.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GolfBall {
    pub owner: PeerId,
    pub name: String,
    /// Colour index into [`PLAYER_COLORS`](smocka_shared::players::PLAYER_COLORS).
    pub color: u8,
}

/// Lifecycle phase of a golf ball on the current hole.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum BallPhase {
    /// Stationary and ready to aim and charge a putt.
    Aiming {
        /// Current power charge in `[0.0, 1.0]`.
        charge: f32,
        /// Sweep direction: `+1` charging up, `-1` bouncing back down.
        charge_dir: i8,
        /// Set when the player cancels a charge; stays true until `Fire` is released.
        canceled: bool,
    },
    /// Rolling or flying across the course.
    Rolling {
        /// Seconds spent below `SETTLE_SPEED` on gentle ground.
        settle_time: f32,
    },
    /// Splashed into water or fell off the course; resetting after `timer` seconds.
    OutOfBounds {
        /// Remaining delay before teleporting back to `last_safe_pos`.
        timer: f32,
    },
    /// Ball dropped cleanly into the cup for this hole.
    Sunk,
    /// Reached `MAX_STROKES_PER_HOLE` on this hole.
    StrokeLimit,
}

impl Default for BallPhase {
    fn default() -> Self {
        Self::Aiming {
            charge: 0.0,
            charge_dir: 1,
            canceled: false,
        }
    }
}

/// Complete deterministic state of one golf ball, replicated and predicted by all active players.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BallState {
    /// Ball center position in world metres.
    pub position: Vec3,
    /// Ball linear velocity in m/s.
    pub velocity: Vec3,
    /// Resting position before the current stroke, used to reset after water/OOB.
    pub last_safe_pos: Vec3,
    /// Horizontal aim yaw in radians (`0.0` = `-Z` forward).
    pub aim_yaw: f32,
    pub phase: BallPhase,
    /// Strokes taken on the current hole.
    pub strokes: u8,
    /// 0-based hole index this state belongs to (snaps interpolation on hole changes).
    pub hole: u8,
}

impl BallState {
    /// Place a fresh ball resting on the tee of `hole`.
    pub fn at_tee(hole: u8, tee_surface: Vec3, tee_yaw: f32) -> Self {
        let pos = tee_surface + Vec3::Y * BALL_RADIUS;
        Self {
            position: pos,
            velocity: Vec3::ZERO,
            last_safe_pos: pos,
            aim_yaw: tee_yaw,
            phase: BallPhase::default(),
            strokes: 0,
            hole,
        }
    }

    /// Whether the player has completed the current hole (sunk or hit stroke limit).
    pub const fn is_hole_finished(self) -> bool {
        matches!(self.phase, BallPhase::Sunk | BallPhase::StrokeLimit)
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    normalize_angle(a + normalize_angle(b - a) * t)
}

impl Ease for BallState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            // Snap cleanly across hole transitions or OOB teleports.
            if start.hole != end.hole || start.position.distance_squared(end.position) > 9.0 {
                return end;
            }
            BallState {
                position: if start.position == end.position {
                    start.position
                } else {
                    start.position.lerp(end.position, t)
                },
                velocity: start.velocity.lerp(end.velocity, t),
                aim_yaw: lerp_angle(start.aim_yaw, end.aim_yaw, t),
                ..end
            }
        })
    }
}

/// Registers replicated ball components and spawns balls when a match begins.
pub struct BallPlugin;

impl Plugin for BallPlugin {
    fn build(&self, app: &mut App) {
        app.component::<GolfBall>().replicate();
        app.component::<BallState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.add_systems(
            OnEnter(PHASE),
            spawn_balls.after(start_match).run_if(is_host),
        );
    }
}

/// Host only: spawn one ball per participant on Hole 1's tee.
///
/// Every active participant predicts every ball (with rebroadcast inputs) so both ghost mode and
/// `Ball bumps: On` stay deterministic. Spectators (excluding the host peer) interpolate.
fn spawn_balls(
    golf_match: Single<&GolfMatch>,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    let host_id = local_peer_id(&host);
    let here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    let hole = hole_layout(golf_match.hole_index);
    let active_ids: Vec<PeerId> = here.iter().map(|(player, _)| player.id).collect();
    let exclude_interp: Vec<PeerId> = active_ids.iter().copied().chain(host_id).collect();

    info!(
        "Spawning {} minigolf balls on Hole {} ({})",
        here.len(),
        hole.number,
        hole.name
    );

    for (player, link) in here {
        commands.spawn((
            GolfBall {
                owner: player.id,
                name: player.name.clone(),
                color: player.color,
            },
            BallState::at_tee(golf_match.hole_index, hole.tee, hole.tee_yaw),
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            PredictionTarget::to_clients(NetworkTarget::from(active_ids.clone())),
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                exclude_interp.iter().copied(),
            )),
            ControlledBy {
                owner: link.owner,
                lifetime: Lifetime::default(),
            },
        ));
    }
}
