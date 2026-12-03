//! When a 3D Shooter round starts and ends: the countdown, scoreboard, damage/knockouts, and
//! abandoning if fewer than two players are left.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::body::{Health, Shooter, ShooterKnockedOut};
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

/// One participant's knockouts and deaths in the current round.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ScoreEntry {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub knockouts: u32,
    pub deaths: u32,
}

/// Replicated round scoreboard: knockouts and deaths for every participant.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Scoreboard {
    pub entries: Vec<ScoreEntry>,
}

impl Scoreboard {
    /// Look up `player`'s entry on the scoreboard.
    pub fn entry(&self, player: PeerId) -> Option<&ScoreEntry> {
        self.entries.iter().find(|entry| entry.player == player)
    }

    /// Name of `player` if present on the scoreboard.
    pub fn name_of(&self, player: PeerId) -> Option<&str> {
        self.entry(player).map(|entry| entry.name.as_str())
    }

    /// Record a knockout scored by `shooter` against `victim`.
    pub fn record_knockout(&mut self, shooter: PeerId, victim: PeerId) {
        if shooter != victim
            && let Some(entry) = self.entries.iter_mut().find(|e| e.player == shooter)
        {
            entry.knockouts += 1;
        }
        if let Some(entry) = self.entries.iter_mut().find(|e| e.player == victim) {
            entry.deaths += 1;
        }
    }
}

/// Host only: deal one hit of damage to `target` from `shooter_id`. When health reaches zero,
/// updates `scoreboard`, triggers [`ShooterKnockedOut`], and returns `true`.
pub fn apply_damage(
    scoreboard: Option<&mut Scoreboard>,
    commands: &mut Commands,
    target: &Shooter,
    health: &mut Health,
    hit_position: Vec3,
    shooter_id: PeerId,
) -> bool {
    if !health.is_alive() {
        return false;
    }
    health.remaining = health.remaining.saturating_sub(1);
    let shooter_name = scoreboard
        .as_deref()
        .and_then(|board| board.name_of(shooter_id))
        .map_or_else(|| format!("{shooter_id:?}"), str::to_owned);
    debug!(
        "{} ({:?}) hit by {} ({}/{} hp left)",
        target.name, target.owner, shooter_name, health.remaining, health.max
    );
    if health.remaining == 0 {
        debug!(
            "{} ({:?}) knocked out by {} ({:?})",
            target.name, target.owner, shooter_name, shooter_id
        );
        if let Some(board) = scoreboard {
            board.record_knockout(shooter_id, target.owner);
        }
        commands.trigger(ShooterKnockedOut {
            victim: target.owner,
            shooter: shooter_id,
            position: hit_position,
            color: target.color,
        });
        return true;
    }
    false
}

/// Host only: tracks whether the round has already ended so [`MinigameEnded`] fires at most once.
#[derive(Resource, Debug, Default)]
struct Shooter3dDirector {
    over: bool,
}

/// Host only: starts the countdown and scoreboard, and abandons the round if fewer than two
/// players remain.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Scoreboard>().replicate();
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

/// Host only: spawn the replicated [`StartTick`] countdown, initial [`Scoreboard`], and director
/// for the new round.
fn start_round(
    rules: Res<Shooter3dRules>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    let entries = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|player| player.id == *id))
        .map(|player| ScoreEntry {
            player: player.id,
            name: player.name.clone(),
            color: player.color,
            knockouts: 0,
            deaths: 0,
        })
        .collect();
    info!(
        "3D Shooter starts in {} s, on tick {}",
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        Scoreboard { entries },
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
