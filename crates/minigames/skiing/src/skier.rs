//! Each player's skier. The host spawns one per participant, side by side on the start line. Every
//! player in the run predicts every skier, so they agree on who's ahead and who bumped whom;
//! everyone else interpolates them.

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::{MAX_HEADING, START_SPACING};
use super::run::{RunStatus, start_run};
use super::slope::Course;
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::network::is_host;
use smocka_shared::players::Player;

/// Who skis. Set once at spawn, copied from the [`Player`] so it keeps them even if the player
/// leaves.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Skier {
    pub owner: PeerId,
    pub name: String,
    /// Colour index for [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
}

/// Where a skier is and how they move. Everything [`step`](super::movement::step) and
/// [`bump`](super::bumps::bump) read or write must live here, or rollback would re-run them from
/// the wrong state.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SkierState {
    /// The point between the skis, in metres. Down the slope is `-z`.
    pub position: Vec3,
    /// Which way they ski over the slope, in radians from straight down it: positive is to the
    /// right. Never more than [`MAX_HEADING`] either way.
    pub heading: f32,
    /// How fast they ski that way, over the ground.
    pub speed: f32,
    /// How fast they slide to the right on top of that, after a shove. Wears off.
    pub shove: f32,
    /// How fast they rise. On the snow, as fast as the snow does.
    pub rising: f32,
    /// Whether they're on the snow, or a ramp.
    pub grounded: bool,
    /// How long they've been continuously airborne, in seconds.
    pub air_time: f32,
    /// How much longer they're boosted, in seconds.
    pub boost: f32,
    /// How much longer they tumble after hitting something, in seconds.
    pub tumble: f32,
    /// How much longer they can't hit anything after that, in seconds.
    pub safe: f32,
    /// Whether Jump was let go since the last jump, so holding it doesn't keep jumping.
    pub jump_ready: bool,
}

impl SkierState {
    /// A skier standing still at `position`, facing straight down the slope.
    pub fn standing_at(position: Vec3) -> Self {
        Self {
            position,
            heading: 0.0,
            speed: 0.0,
            shove: 0.0,
            rising: 0.0,
            grounded: true,
            air_time: 0.0,
            boost: 0.0,
            tumble: 0.0,
            safe: 0.0,
            jump_ready: true,
        }
    }

    /// How far down the slope they are from the start line.
    pub fn down(self) -> f32 {
        -self.position.z
    }

    /// How fast they move over the ground: to the right (x) and down the slope (y).
    pub fn velocity(self) -> Vec2 {
        let (across, down) = self.heading.sin_cos();
        Vec2::new(across * self.speed + self.shove, down * self.speed)
    }

    /// Whether they can hit things, and bump others.
    pub fn is_solid(self) -> bool {
        self.tumble <= 0.0 && self.safe <= 0.0
    }
}

impl Ease for SkierState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| SkierState {
            // Avoid 1-ULP drift from `a * (1 - t) + a * t` when a skier is standing still.
            position: if start.position == end.position {
                start.position
            } else {
                start.position.lerp(end.position, t)
            },
            // Never past straight across, so the short way round is the only way.
            heading: start.heading.lerp(end.heading, t),
            speed: start.speed.lerp(end.speed, t),
            rising: start.rising.lerp(end.rising, t),
            air_time: start.air_time.lerp(end.air_time, t),
            ..end
        })
    }
}

const _: () = assert!(MAX_HEADING < std::f32::consts::FRAC_PI_2);

/// Registers the replicated skier components.
pub struct SkierPlugin;

impl Plugin for SkierPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Skier>().replicate();
        app.component::<SkierState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.add_systems(
            OnEnter(PHASE),
            spawn_skiers.after(start_run).run_if(is_host),
        );
    }
}

/// Where skier `index` of `count` starts: side by side on the start line.
pub fn start_place(index: usize, count: usize) -> f32 {
    (index as f32 - (count.max(1) - 1) as f32 / 2.0) * START_SPACING
}

/// Host only: one skier per participant still here.
///
/// Everyone in the run predicts every skier, with the others' inputs passed on by the host (see
/// [`SkiInputPlugin`](super::ski_input::SkiInputPlugin)).
fn spawn_skiers(
    mut commands: Commands,
    participants: Single<&Participants>,
    run: Single<&Course>,
    players: Query<(&Player, &ControlledBy)>,
) {
    let here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    info!(
        "Skiing between {} players: {:?}",
        here.len(),
        here.iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>()
    );
    let skiers: Vec<PeerId> = here.iter().map(|(player, _)| player.id).collect();
    for (index, (player, link)) in here.into_iter().enumerate() {
        let x = start_place(index, skiers.len());
        commands.spawn((
            Skier {
                owner: player.id,
                name: player.name.clone(),
                color: player.color,
            },
            SkierState::standing_at(run.on_surface(x, 0.0)),
            RunStatus::Skiing,
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            PredictionTarget::to_clients(NetworkTarget::from(skiers.clone())),
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(skiers.iter().copied())),
            // Despawned when its player's client disconnects.
            ControlledBy {
                owner: link.owner,
                lifetime: Lifetime::default(),
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{SkierState, start_place};
    use crate::config::{BUMP_DISTANCE, MAX_PLAYERS, PISTE_HALF_WIDTH};

    #[test]
    fn everyone_starts_on_the_run_with_room_between_them() {
        for count in 1..=MAX_PLAYERS {
            let places: Vec<f32> = (0..count).map(|index| start_place(index, count)).collect();
            assert!((places.iter().sum::<f32>()).abs() < 1e-4, "in the middle");
            assert!(places.iter().all(|x| x.abs() < PISTE_HALF_WIDTH - 2.0));
            for pair in places.windows(2) {
                assert!(pair[1] - pair[0] > 2.0 * BUMP_DISTANCE);
            }
        }
    }

    #[test]
    fn turning_right_goes_right() {
        let state = SkierState {
            heading: 0.5,
            speed: 10.0,
            ..SkierState::standing_at(Vec3::ZERO)
        };
        let velocity = state.velocity();
        assert!(velocity.x > 4.0 && velocity.y > 8.0, "{velocity}");
        assert!((velocity.length() - 10.0).abs() < 1e-4);
    }
}
