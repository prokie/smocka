//! When a 3D Shooter round starts and ends: the countdown and abandoning if fewer than two
//! players are left.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;

use super::{PHASE, Shooter3dSystems};
use crate::minigames::countdown::{START_COUNTDOWN, StartTick};
use crate::minigames::outcome::{MinigameEnded, Participants};
use crate::network::is_host;
use crate::players::Player;

/// Host only: timing for the next 3D Shooter round. Defaults to [`START_COUNTDOWN`]; tests can
/// shorten it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shooter3dRules {
    /// How long everyone waits before play starts.
    pub countdown: Duration,
}

impl Default for Shooter3dRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
        }
    }
}

/// Host only: tracks whether the round has already ended so [`MinigameEnded`] fires at most once.
#[derive(Resource, Debug, Default)]
struct Shooter3dDirector {
    over: bool,
}

/// Host only: starts the countdown and abandons the round if fewer than two players remain.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shooter3dRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<Shooter3dDirector>();
        });
        app.add_systems(
            FixedUpdate,
            end_round
                .in_set(Shooter3dSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<Shooter3dDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: spawn the replicated [`StartTick`] countdown and director for the new round.
fn start_round(
    rules: Res<Shooter3dRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "3D Shooter starts in {} s, on tick {}",
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(Shooter3dDirector::default());
}

/// Host only: abandon the round when fewer than two participating players are still in the session.
fn end_round(
    mut director: ResMut<Shooter3dDirector>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let present: Vec<&Player> = players
        .iter()
        .filter(|player| participants.contains(player.id))
        .collect();
    if present.len() >= 2 {
        return;
    }
    director.over = true;
    match present.first() {
        Some(player) => info!(
            "Abandoning 3D Shooter: fewer than 2 players left (remaining: {} ({:?}))",
            player.name, player.id
        ),
        None => info!("Abandoning 3D Shooter: every player has left"),
    }
    commands.trigger(MinigameEnded::Abandoned);
}
