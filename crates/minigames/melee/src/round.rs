//! Starting and ending a Medieval Melee round: countdown, arena selection, last fighter or last
//! team standing, placements and abandonment.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;

use super::arena::ArenaId;
use super::body::{Fighter, Health};
use super::config::{
    PICKUP_RESPAWN, SUDDEN_DEATH_DELAY, SUDDEN_DEATH_SHRINK, ZONE_DAMAGE_INTERVAL,
};
use super::loadout::{MeleeMode, Team};
use super::{ARENA_SETTING, MODE_SETTING, MeleeSystems, PHASE};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;

/// Host-only timing rules for Medieval Melee (overridable by tests).
#[derive(Resource, Debug, Clone, Copy)]
pub struct MeleeRules {
    pub countdown: Duration,
    pub sudden_death_delay: Duration,
    pub sudden_death_shrink: Duration,
    pub zone_damage_interval: Duration,
    pub pickup_respawn: Duration,
}

impl Default for MeleeRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            sudden_death_delay: SUDDEN_DEATH_DELAY,
            sudden_death_shrink: SUDDEN_DEATH_SHRINK,
            zone_damage_interval: ZONE_DAMAGE_INTERVAL,
            pickup_respawn: PICKUP_RESPAWN,
        }
    }
}

/// Host-only elimination tracker for the running round.
#[derive(Resource, Debug, Default)]
pub struct MeleeDirector {
    pub mode: MeleeMode,
    /// Knocked-out fighters in elimination order: `(fighter, tick)`.
    pub eliminated: Vec<(Fighter, u32)>,
    pub over: bool,
}

impl MeleeDirector {
    pub fn record_elimination(&mut self, fighter: Fighter, tick: u32) {
        if !self
            .eliminated
            .iter()
            .any(|(f, _)| f.owner == fighter.owner)
        {
            self.eliminated.push((fighter, tick));
        }
    }
}

/// Registers round lifecycle systems on the host.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MeleeRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<MeleeDirector>();
        });
        app.add_systems(
            FixedUpdate,
            end_round
                .in_set(MeleeSystems::Finish)
                .run_if(in_state(PHASE))
                .run_if(resource_exists::<MeleeDirector>)
                .run_if(is_host),
        );
    }
}

/// Host only: pick arena, mode and countdown `StartTick` for the round.
pub fn start_round(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<MeleeRules>,
    settings: Res<MinigameSettings>,
    participants: Single<&Participants>,
    mut commands: Commands,
) {
    let arena = ArenaId::from_setting(settings.get(ARENA_SETTING));
    let mode = MeleeMode::from_setting(settings.get(MODE_SETTING));
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Starting Medieval Melee ({}, {}) with {} players",
        mode.name(),
        arena.name(),
        participants.0.len()
    );
    commands.insert_resource(MeleeDirector {
        mode,
        eliminated: Vec::new(),
        over: false,
    });
    commands.spawn((
        start,
        arena,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

fn end_round(
    fighters: Query<(&Fighter, &Health)>,
    mut director: ResMut<MeleeDirector>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let alive: Vec<&Fighter> = fighters
        .iter()
        .filter(|(_, h)| h.is_alive())
        .map(|(f, _)| f)
        .collect();

    if director.mode == MeleeMode::Teams {
        let blue_alive = alive.iter().any(|f| f.team == Some(Team::Blue));
        let red_alive = alive.iter().any(|f| f.team == Some(Team::Red));
        if blue_alive && red_alive {
            return;
        }
        if !blue_alive && !red_alive && director.eliminated.is_empty() {
            info!("Abandoning Medieval Melee: no opposing teams remain");
            director.over = true;
            commands.trigger(MinigameEnded::Abandoned);
            return;
        }
        if director.eliminated.is_empty() {
            info!("Abandoning Medieval Melee: opposing team left before any knockouts");
            director.over = true;
            commands.trigger(MinigameEnded::Abandoned);
            return;
        }
        let winning_team = if blue_alive {
            Some(Team::Blue)
        } else if red_alive {
            Some(Team::Red)
        } else {
            director.eliminated.last().and_then(|(f, _)| f.team)
        };
        let Some(team) = winning_team else {
            director.over = true;
            commands.trigger(MinigameEnded::Abandoned);
            return;
        };
        // Gather all teammates (alive or eliminated) so everyone on the winning team wins 1st.
        let mut all_fighters: Vec<(Fighter, Option<u32>)> =
            alive.iter().map(|&f| (f.clone(), None)).collect();
        for (f, tick) in &director.eliminated {
            if !all_fighters
                .iter()
                .any(|(existing, _)| existing.owner == f.owner)
            {
                all_fighters.push((f.clone(), Some(*tick)));
            }
        }
        all_fighters.sort_by(|a, b| {
            let a_win = a.0.team == Some(team);
            let b_win = b.0.team == Some(team);
            b_win
                .cmp(&a_win)
                .then_with(|| b.1.unwrap_or(u32::MAX).cmp(&a.1.unwrap_or(u32::MAX)))
        });
        let placements: Vec<Placement> = all_fighters
            .iter()
            .enumerate()
            .map(|(idx, (f, _))| {
                let win = f.team == Some(team);
                Placement {
                    player: f.owner,
                    name: f.name.clone(),
                    color: f.color,
                    place: if win { 1 } else { (idx + 1) as u32 },
                    note: f.team.map_or("", Team::name).to_string(),
                }
            })
            .collect();
        let summary = format!("{} team wins", team.name());
        info!("Medieval Melee over: {summary}");
        director.over = true;
        commands.trigger(MinigameEnded::Won(MinigameResult {
            placements,
            summary,
        }));
        return;
    }

    // Free-for-all.
    if alive.len() >= 2 {
        return;
    }
    if director.eliminated.is_empty() {
        info!("Abandoning Medieval Melee: fewer than two fighters remain before any knockouts");
        director.over = true;
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }

    let mut placements = Vec::new();
    if let Some(winner) = alive.first() {
        placements.push(Placement {
            player: winner.owner,
            name: winner.name.clone(),
            color: winner.color,
            place: 1,
            note: "Standing".into(),
        });
    }
    for (fighter, _) in director.eliminated.iter().rev() {
        if placements.iter().any(|p| p.player == fighter.owner) {
            continue;
        }
        let place = placements.len() + 1;
        placements.push(Placement {
            player: fighter.owner,
            name: fighter.name.clone(),
            color: fighter.color,
            place: place as u32,
            note: String::new(),
        });
    }
    let summary = placements
        .first()
        .map_or_else(|| "Draw".into(), |p| format!("{} wins", p.name));
    info!("Medieval Melee over: {summary}");
    director.over = true;
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}
