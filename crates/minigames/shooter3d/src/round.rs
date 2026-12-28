//! When a 3D Shooter round starts and ends: the countdown, round clock, scoreboard, damage,
//! placements, and abandoning if fewer than two players are left.

use std::time::Duration;

use avian3d::prelude::CollisionLayers;
use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::arena::ArenaId;
use super::body::{Health, RespawnAt, Shooter, ShooterKnockedOut};
use super::config::{
    RESPAWN_DELAY, SPAWN_SHIELD_DURATION, WEAPON_FIRST_DELAY, WEAPON_RESTOCK_DELAY,
};
use super::team::{PlayerShooter3dTeam, Shooter3dMode, Team, TeamPick, assign_teams};
use super::{
    ARENA_SETTING, KNOCKOUTS_TO_WIN_SETTING, MODE_SETTING, PHASE, Shooter3dSystems,
    TIME_LIMIT_SETTING,
};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::party::Party;
use smocka_shared::players::Player;

/// Host only: timing and win-target overrides for the next 3D Shooter round. Defaults come from
/// [`config`](super::config) and the lobby's [`MinigameSettings`]; tests can shorten them.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shooter3dRules {
    /// How long everyone waits before play starts.
    pub countdown: Duration,
    /// How long a knocked-out player waits before respawning.
    pub respawn_delay: Duration,
    /// How long a freshly respawned player is shielded from damage.
    pub spawn_shield: Duration,
    /// How long after the start the first weapons turn up.
    pub weapon_first_delay: Duration,
    /// How long after a weapon is taken the next one turns up in its place.
    pub weapon_restock_delay: Duration,
    /// When set, overrides [`KNOCKOUTS_TO_WIN_SETTING`].
    pub knockouts_to_win_override: Option<u32>,
    /// When set, overrides [`TIME_LIMIT_SETTING`].
    pub time_limit_override: Option<Duration>,
}

impl Default for Shooter3dRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            respawn_delay: RESPAWN_DELAY,
            spawn_shield: SPAWN_SHIELD_DURATION,
            weapon_first_delay: WEAPON_FIRST_DELAY,
            weapon_restock_delay: WEAPON_RESTOCK_DELAY,
            knockouts_to_win_override: None,
            time_limit_override: None,
        }
    }
}

/// Replicated round clock and win target, spawned on the round entity alongside [`StartTick`] and
/// [`Scoreboard`].
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundClock {
    /// The fixed tick on which the round ends if nobody has reached `target_knockouts` first.
    pub end_tick: Tick,
    /// Knockouts required to win immediately.
    pub target_knockouts: u32,
}

impl RoundClock {
    /// Whole seconds left on the clock at `now` (holding at the full duration while `now < start`).
    pub fn remaining_secs(self, now: Tick, start: Tick, timestep: Duration) -> u32 {
        let effective = if now < start { start } else { now };
        let ticks_left = (self.end_tick - effective).max(0);
        (timestep.as_secs_f64() * f64::from(ticks_left)).ceil() as u32
    }
}

/// One participant's knockouts and deaths in the current round.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ScoreEntry {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub team: Option<Team>,
    pub knockouts: u32,
    pub deaths: u32,
    /// Who knocked them out last, so every peer can tell whose knockout it was.
    pub knocked_out_by: Option<PeerId>,
}

/// Replicated round scoreboard: mode, knockouts and deaths for every participant.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Scoreboard {
    pub mode: Shooter3dMode,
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

    /// Total knockouts scored by `team`.
    pub fn team_knockouts(&self, team: Team) -> u32 {
        self.entries
            .iter()
            .filter(|entry| entry.team == Some(team))
            .map(|entry| entry.knockouts)
            .sum()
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
            entry.knocked_out_by = Some(shooter);
        }
    }

    /// Entries ranked best-first: most knockouts, then fewest deaths.
    pub fn ranked(&self) -> Vec<&ScoreEntry> {
        let mut ranked: Vec<&ScoreEntry> = self.entries.iter().collect();
        ranked.sort_by(|a, b| {
            b.knockouts
                .cmp(&a.knockouts)
                .then_with(|| a.deaths.cmp(&b.deaths))
        });
        ranked
    }
}

/// Final placements for a 3D Shooter round: ranked by knockouts descending, then deaths ascending.
/// Players with the exact same `(knockouts, deaths)` share a place and skip the next place.
pub fn shooter3d_placements(entries: &[ScoreEntry]) -> Vec<Placement> {
    let mut ranked: Vec<&ScoreEntry> = entries.iter().collect();
    ranked.sort_by(|a, b| {
        b.knockouts
            .cmp(&a.knockouts)
            .then_with(|| a.deaths.cmp(&b.deaths))
    });

    let mut placements = Vec::with_capacity(ranked.len());
    let mut previous_score: Option<(u32, u32)> = None;
    let mut current_place = 1_u32;
    for (index, entry) in ranked.into_iter().enumerate() {
        let score = (entry.knockouts, entry.deaths);
        if previous_score != Some(score) {
            current_place = (index + 1) as u32;
            previous_score = Some(score);
        }
        placements.push(Placement {
            player: entry.player,
            name: entry.name.clone(),
            color: entry.color,
            place: current_place,
            note: format!("{} KO · {} D", entry.knockouts, entry.deaths),
        });
    }
    placements
}

/// Compact summary of the final scores, e.g. `"Ada 10 · Bo 7 · Cy 3"`.
pub fn shooter3d_summary(entries: &[ScoreEntry]) -> String {
    let mut ranked: Vec<&ScoreEntry> = entries.iter().collect();
    ranked.sort_by(|a, b| {
        b.knockouts
            .cmp(&a.knockouts)
            .then_with(|| a.deaths.cmp(&b.deaths))
    });
    ranked
        .into_iter()
        .map(|entry| format!("{} {}", entry.name, entry.knockouts))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn team_totals(entries: &[ScoreEntry]) -> (u32, u32) {
    let blue = entries
        .iter()
        .filter(|e| e.team == Some(Team::Blue))
        .map(|e| e.knockouts)
        .sum();
    let red = entries
        .iter()
        .filter(|e| e.team == Some(Team::Red))
        .map(|e| e.knockouts)
        .sum();
    (blue, red)
}

/// Final placements for a team 3D Shooter round: everyone on the winning team ties for 1st,
/// everyone on the losing team ties below them, and on an exact score tie everyone ties for 1st.
/// Within each group, entries are ordered by knockouts descending then deaths ascending.
pub fn team_shooter3d_placements(entries: &[ScoreEntry]) -> Vec<Placement> {
    let (blue_ko, red_ko) = team_totals(entries);
    let winning_team = match blue_ko.cmp(&red_ko) {
        std::cmp::Ordering::Greater => Some(Team::Blue),
        std::cmp::Ordering::Less => Some(Team::Red),
        std::cmp::Ordering::Equal => None,
    };

    let make_placement = |entry: &ScoreEntry, place: u32| Placement {
        player: entry.player,
        name: entry.name.clone(),
        color: entry.color,
        place,
        note: match entry.team {
            Some(team) => format!(
                "{} · {} KO · {} D",
                team.name(),
                entry.knockouts,
                entry.deaths
            ),
            None => format!("{} KO · {} D", entry.knockouts, entry.deaths),
        },
    };
    let sort_group = |group: &mut Vec<&ScoreEntry>| {
        group.sort_by(|a, b| {
            b.knockouts
                .cmp(&a.knockouts)
                .then_with(|| a.deaths.cmp(&b.deaths))
        });
    };

    let Some(winner) = winning_team else {
        let mut all: Vec<&ScoreEntry> = entries.iter().collect();
        sort_group(&mut all);
        return all.into_iter().map(|e| make_placement(e, 1)).collect();
    };

    let (mut winners, mut losers): (Vec<&ScoreEntry>, Vec<&ScoreEntry>) =
        entries.iter().partition(|e| e.team == Some(winner));
    sort_group(&mut winners);
    sort_group(&mut losers);
    let loser_place = (winners.len() + 1) as u32;
    winners
        .into_iter()
        .map(|e| make_placement(e, 1))
        .chain(losers.into_iter().map(|e| make_placement(e, loser_place)))
        .collect()
}

/// Compact summary for a team 3D Shooter round, e.g. `"Blue team wins (10–7)"` or `"Tie (8–8)"`.
pub fn team_shooter3d_summary(entries: &[ScoreEntry]) -> String {
    let (blue_ko, red_ko) = team_totals(entries);
    match blue_ko.cmp(&red_ko) {
        std::cmp::Ordering::Greater => format!("Blue team wins ({blue_ko}–{red_ko})"),
        std::cmp::Ordering::Less => format!("Red team wins ({red_ko}–{blue_ko})"),
        std::cmp::Ordering::Equal => format!("Tie ({blue_ko}–{red_ko})"),
    }
}

/// Host only: deal one hit of damage to `target` from `shooter_id`. When health reaches zero,
/// updates `scoreboard`, schedules respawn via `respawn_at`, disables `target_entity`'s collision
/// layers while down, and returns `true`.
#[allow(clippy::too_many_arguments)]
pub fn apply_damage(
    scoreboard: Option<&mut Scoreboard>,
    commands: &mut Commands,
    target_entity: Entity,
    target: &Shooter,
    health: &mut Health,
    respawn_at: &mut RespawnAt,
    shooter_id: PeerId,
    tick: Tick,
    respawn_delay_ticks: u32,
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
        if let Some(board) = scoreboard {
            board.record_knockout(shooter_id, target.owner);
        }
        respawn_at.0 = Some(tick + respawn_delay_ticks as i32);
        commands.entity(target_entity).insert(CollisionLayers::NONE);
        return true;
    }
    false
}

/// Local only: each [`Scoreboard`] entry's `deaths` this peer has already announced.
#[derive(Component, Debug)]
struct AnnouncedDeaths(Vec<u32>);

/// Trigger [`ShooterKnockedOut`] on every peer for each death that's new on the [`Scoreboard`].
/// The one a peer first sees, joining mid-round, only sets where to count from.
fn announce_knockouts(
    mut boards: Query<(Entity, &Scoreboard, Option<&mut AnnouncedDeaths>), Changed<Scoreboard>>,
    mut commands: Commands,
) {
    for (entity, board, announced) in &mut boards {
        let deaths = board.entries.iter().map(|entry| entry.deaths).collect();
        let Some(mut announced) = announced else {
            commands.entity(entity).insert(AnnouncedDeaths(deaths));
            continue;
        };
        for (entry, before) in board.entries.iter().zip(&announced.0) {
            if entry.deaths <= *before {
                continue;
            }
            let Some(shooter) = entry.knocked_out_by else {
                continue;
            };
            debug!(
                "{} ({:?}) knocked out by {} ({shooter:?})",
                entry.name,
                entry.player,
                board.name_of(shooter).unwrap_or("?")
            );
            commands.trigger(ShooterKnockedOut {
                victim: entry.player,
                shooter,
            });
        }
        announced.0 = deaths;
    }
}

/// Host only: tracks whether the round has already ended so [`MinigameEnded`] fires at most once.
#[derive(Resource, Debug, Default)]
struct Shooter3dDirector {
    over: bool,
}

/// Starts the countdown, clock and scoreboard, and ends or abandons the round, on the host.
/// Announces knockouts on every peer.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Scoreboard>().replicate();
        app.component::<RoundClock>().replicate();
        app.init_resource::<Shooter3dRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(Update, announce_knockouts.run_if(in_state(PHASE)));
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

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct RoundClockParams<'w> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
}

/// Host only: spawn the replicated [`StartTick`] countdown, picked [`ArenaId`], [`RoundClock`],
/// initial [`Scoreboard`] (with team assignments in [`Shooter3dMode::Teams`]), and director for
/// the new round.
pub(super) fn start_round(
    rules: Res<Shooter3dRules>,
    settings: Res<MinigameSettings>,
    party: Option<Single<&Party>>,
    participants: Single<&Participants>,
    players: Query<(&Player, Option<&PlayerShooter3dTeam>)>,
    timing: RoundClockParams,
    mut commands: Commands,
) {
    let arena = ArenaId::from_setting(settings.get(ARENA_SETTING));
    let mode = Shooter3dMode::from_setting(settings.get(MODE_SETTING));
    let start = StartTick::after(
        timing.timeline.tick(),
        rules.countdown,
        timing.fixed.timestep(),
    );
    let target_knockouts = rules
        .knockouts_to_win_override
        .unwrap_or_else(|| settings.get(KNOCKOUTS_TO_WIN_SETTING));
    let time_limit = rules
        .time_limit_override
        .unwrap_or_else(|| Duration::from_secs(u64::from(settings.get(TIME_LIMIT_SETTING)) * 60));
    let clock = RoundClock {
        end_tick: start.0 + countdown_ticks(time_limit, timing.fixed.timestep()) as i32,
        target_knockouts,
    };

    let here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    let teams: Vec<Option<Team>> = match mode {
        Shooter3dMode::FreeForAll => vec![None; here.len()],
        Shooter3dMode::Teams => {
            let in_party = party.is_some();
            let picks: Vec<TeamPick> = here
                .iter()
                .map(|(_, picked)| {
                    if in_party {
                        TeamPick::Auto
                    } else {
                        picked.map_or(TeamPick::Auto, |p| p.0)
                    }
                })
                .collect();
            assign_teams(&picks, &mut rand::rng())
                .into_iter()
                .map(Some)
                .collect()
        }
    };
    let entries: Vec<ScoreEntry> = here
        .into_iter()
        .zip(teams)
        .map(|((player, _), team)| ScoreEntry {
            player: player.id,
            name: player.name.clone(),
            color: team.map_or(player.color, Team::color_index),
            team,
            knockouts: 0,
            deaths: 0,
            knocked_out_by: None,
        })
        .collect();
    info!(
        "3D Shooter ({}, {}, first to {target_knockouts} KO, {} s limit) starts in {} s, on tick {}",
        mode.name(),
        arena.name(),
        time_limit.as_secs(),
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        arena,
        clock,
        Scoreboard { mode, entries },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(Shooter3dDirector::default());
}

/// Host only: abandon if fewer than two participating players (or only one team in team mode)
/// remain, or end the round once the target knockouts are reached or [`RoundClock::end_tick`]
/// expires.
fn end_round(
    mut director: ResMut<Shooter3dDirector>,
    timeline: Res<LocalTimeline>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    round: Option<Single<(&StartTick, &RoundClock, &Scoreboard)>>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let present: Vec<&Player> = players
        .iter()
        .filter(|player| participants.contains(player.id))
        .collect();
    let Some(round) = round else {
        if present.len() < 2 {
            director.over = true;
            info!("Abandoning 3D Shooter: fewer than 2 players left");
            commands.trigger(MinigameEnded::Abandoned);
        }
        return;
    };
    let (start, clock, scoreboard) = *round;
    match scoreboard.mode {
        Shooter3dMode::FreeForAll => {
            if present.len() < 2 {
                director.over = true;
                match present.first() {
                    Some(player) => info!(
                        "Abandoning 3D Shooter: fewer than 2 players left (remaining: {} ({:?}))",
                        player.name, player.id
                    ),
                    None => info!("Abandoning 3D Shooter: every player has left"),
                }
                commands.trigger(MinigameEnded::Abandoned);
                return;
            }
        }
        Shooter3dMode::Teams => {
            let has_blue = present.iter().any(|p| {
                scoreboard
                    .entry(p.id)
                    .is_some_and(|e| e.team == Some(Team::Blue))
            });
            let has_red = present.iter().any(|p| {
                scoreboard
                    .entry(p.id)
                    .is_some_and(|e| e.team == Some(Team::Red))
            });
            if !has_blue || !has_red {
                director.over = true;
                info!(
                    "Abandoning team 3D Shooter: opposing team left (blue={has_blue}, red={has_red})"
                );
                commands.trigger(MinigameEnded::Abandoned);
                return;
            }
        }
    }

    let tick = timeline.tick();
    if !start.has_started(tick) {
        return;
    }

    let target_reached = match scoreboard.mode {
        Shooter3dMode::FreeForAll => scoreboard
            .entries
            .iter()
            .any(|entry| entry.knockouts >= clock.target_knockouts),
        Shooter3dMode::Teams => {
            scoreboard.team_knockouts(Team::Blue) >= clock.target_knockouts
                || scoreboard.team_knockouts(Team::Red) >= clock.target_knockouts
        }
    };
    let time_up = tick >= clock.end_tick;
    if !target_reached && !time_up {
        return;
    }

    director.over = true;
    let (placements, summary) = match scoreboard.mode {
        Shooter3dMode::FreeForAll => (
            shooter3d_placements(&scoreboard.entries),
            shooter3d_summary(&scoreboard.entries),
        ),
        Shooter3dMode::Teams => (
            team_shooter3d_placements(&scoreboard.entries),
            team_shooter3d_summary(&scoreboard.entries),
        ),
    };
    let winners: Vec<&str> = placements
        .iter()
        .filter(|placement| placement.place == 1)
        .map(|placement| placement.name.as_str())
        .collect();
    if target_reached {
        info!("3D Shooter won by {winners:?} ({summary})");
    } else {
        info!("3D Shooter ended on time ({summary}): winner(s) {winners:?}");
    }
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        ScoreEntry, Scoreboard, Shooter3dMode, Team, announce_knockouts, shooter3d_placements,
        shooter3d_summary, team_shooter3d_placements, team_shooter3d_summary,
    };
    use crate::body::ShooterKnockedOut;

    fn entry(id: u64, name: &str, knockouts: u32, deaths: u32) -> ScoreEntry {
        ScoreEntry {
            player: PeerId::Netcode(id),
            name: name.into(),
            color: id as u8,
            team: None,
            knockouts,
            deaths,
            knocked_out_by: None,
        }
    }

    fn team_entry(id: u64, name: &str, team: Team, knockouts: u32, deaths: u32) -> ScoreEntry {
        ScoreEntry {
            player: PeerId::Netcode(id),
            name: name.into(),
            color: team.color_index(),
            team: Some(team),
            knockouts,
            deaths,
            knocked_out_by: None,
        }
    }

    /// Every knockout announced so far, as (shooter, victim).
    #[derive(Resource, Default)]
    struct Announced(Vec<(PeerId, PeerId)>);

    #[test]
    fn knockouts_are_announced_once_each_with_who_did_it() {
        let [ada, bo, cy] = [1, 2, 3].map(PeerId::Netcode);
        let mut world = World::new();
        world.init_resource::<Announced>();
        world.add_observer(
            |knockout: On<ShooterKnockedOut>, mut announced: ResMut<Announced>| {
                announced.0.push((knockout.shooter, knockout.victim));
            },
        );
        // Someone who joins mid-round isn't told about the knockouts before.
        let board = world
            .spawn(Scoreboard {
                mode: Shooter3dMode::FreeForAll,
                entries: vec![
                    entry(1, "Ada", 2, 1),
                    entry(2, "Bo", 0, 2),
                    entry(3, "Cy", 1, 0),
                ],
            })
            .id();
        let announced = |world: &mut World| {
            world.run_system_cached(announce_knockouts).unwrap();
            std::mem::take(&mut world.resource_mut::<Announced>().0)
        };
        assert_eq!(announced(&mut world), []);

        // Two at once, as when they arrive in one packet.
        let mut scores = world.get_mut::<Scoreboard>(board).unwrap();
        scores.record_knockout(ada, cy);
        scores.record_knockout(cy, bo);
        assert_eq!(announced(&mut world), [(cy, bo), (ada, cy)]);
        assert_eq!(announced(&mut world), []);
    }

    #[test]
    fn placements_rank_by_knockouts_then_fewer_deaths_and_share_exact_ties() {
        let entries = [
            entry(1, "Cy", 3, 5),
            entry(2, "Ada", 10, 2),
            entry(3, "Bo", 7, 4),
            entry(4, "Di", 7, 4),
            entry(5, "Eli", 7, 1),
        ];
        let placements = shooter3d_placements(&entries);
        let ranked: Vec<(&str, u32)> = placements
            .iter()
            .map(|p| (p.name.as_str(), p.place))
            .collect();
        // Ada (10 KO) 1st; Eli (7 KO, 1 D) 2nd; Bo & Di (7 KO, 4 D) tie for 3rd; Cy (3 KO) 5th.
        assert_eq!(
            ranked,
            [("Ada", 1), ("Eli", 2), ("Bo", 3), ("Di", 3), ("Cy", 5)]
        );
    }

    #[test]
    fn summary_lists_ranked_players_and_knockouts() {
        let entries = [
            entry(1, "Cy", 3, 5),
            entry(2, "Ada", 10, 2),
            entry(3, "Bo", 7, 4),
        ];
        assert_eq!(shooter3d_summary(&entries), "Ada 10 · Bo 7 · Cy 3");
    }

    #[test]
    fn team_placements_tie_winners_and_losers_and_handle_draw() {
        let entries = [
            team_entry(1, "Ada", Team::Blue, 6, 2),
            team_entry(2, "Bo", Team::Blue, 4, 3),
            team_entry(3, "Cy", Team::Red, 5, 4),
            team_entry(4, "Di", Team::Red, 2, 6),
        ];
        let placements = team_shooter3d_placements(&entries);
        let ranked: Vec<(&str, u32)> = placements
            .iter()
            .map(|p| (p.name.as_str(), p.place))
            .collect();
        assert_eq!(ranked, [("Ada", 1), ("Bo", 1), ("Cy", 3), ("Di", 3)]);
        assert_eq!(placements[0].note, "Blue · 6 KO · 2 D");
        assert_eq!(team_shooter3d_summary(&entries), "Blue team wins (10–7)");

        let tie = [
            team_entry(1, "Ada", Team::Blue, 5, 2),
            team_entry(2, "Cy", Team::Red, 5, 3),
        ];
        let tied = team_shooter3d_placements(&tie);
        assert!(tied.iter().all(|p| p.place == 1));
        assert_eq!(team_shooter3d_summary(&tie), "Tie (5–5)");
    }
}
