//! Each player's runner on the Obstacle Course: replicated identity and predicted/interpolated
//! physical state.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::course::BuiltCourse;
use super::run::{RunStatus, start_run};
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};

/// Who controls this runner. Set once at spawn so identity persists even if they disconnect.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Runner {
    pub owner: PeerId,
    pub name: String,
    /// Colour index into [`PLAYER_COLORS`](smocka_shared::players::PLAYER_COLORS).
    pub color: u8,
    /// Starting lane slot (`0..total`) used for non-overlapping checkpoint respawns.
    pub slot: u8,
    /// Total participants at start (used to center checkpoint respawn slots).
    pub total: u8,
}

/// Complete deterministic platformer state of one runner, replicated and predicted by all active
/// players.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct RunnerState {
    /// Point between the runner's feet, in metres. Forward along the course is `-z`.
    pub position: Vec3,
    pub velocity: Vec3,
    /// Facing angle in radians (`0.0` = `-Z` forward, positive turns left / CCW from above).
    pub facing: f32,
    pub grounded: bool,
    pub coyote_time: f32,
    pub jump_buffer: f32,
    pub jump_held_prev: bool,
    pub dive_timer: f32,
    pub dive_cooldown: f32,
    pub dive_held_prev: bool,
    pub stumble: f32,
    pub checkpoint: u8,
    pub respawn_flash: f32,
    /// Incremented on fall respawn so interpolation snaps cleanly instead of lerping through space.
    pub life: u16,
}

impl RunnerState {
    /// A runner standing ready at `position`, facing straight down `-Z`.
    pub fn standing_at(position: Vec3) -> Self {
        Self {
            position,
            velocity: Vec3::ZERO,
            facing: 0.0,
            grounded: true,
            coyote_time: 0.0,
            jump_buffer: 0.0,
            jump_held_prev: false,
            dive_timer: 0.0,
            dive_cooldown: 0.0,
            dive_held_prev: false,
            stumble: 0.0,
            checkpoint: 0,
            respawn_flash: 0.0,
            life: 0,
        }
    }
}

pub fn normalize_angle(angle: f32) -> f32 {
    let mut wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped <= -PI {
        wrapped += TAU;
    }
    wrapped
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    normalize_angle(a + normalize_angle(b - a) * t)
}

impl Ease for RunnerState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            if start.life != end.life {
                return end;
            }
            RunnerState {
                position: if start.position == end.position {
                    start.position
                } else {
                    start.position.lerp(end.position, t)
                },
                velocity: start.velocity.lerp(end.velocity, t),
                facing: lerp_angle(start.facing, end.facing, t),
                ..end
            }
        })
    }
}

/// Registers replicated runner components and spawns runners when a run starts.
pub struct RunnerPlugin;

impl Plugin for RunnerPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Runner>().replicate();
        app.component::<RunnerState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.add_systems(
            OnEnter(PHASE),
            spawn_runners.after(start_run).run_if(is_host),
        );
    }
}

/// Host only: spawn one runner per participant side-by-side on the Start Deck.
fn spawn_runners(
    course: Single<&BuiltCourse>,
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
    let total = here.len();
    let active_ids: Vec<PeerId> = here.iter().map(|(player, _)| player.id).collect();
    let exclude_interp: Vec<PeerId> = active_ids.iter().copied().chain(host_id).collect();

    info!("Spawning {total} obstacle course runners");
    for (slot, (player, link)) in here.into_iter().enumerate() {
        let spawn = course.checkpoint_spawn(0, slot, total);
        commands.spawn((
            Runner {
                owner: player.id,
                name: player.name.clone(),
                color: player.color,
                slot: slot as u8,
                total: total as u8,
            },
            RunnerState::standing_at(spawn),
            RunStatus::Running,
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
