//! When a round of Blend In starts and ends: the countdown, the crowd, the points, the time limit
//! and the placements.
//!
//! The round ends once someone has enough points, or when time is up. Then every player's figure is
//! [`Revealed`], so everyone sees who they'd been walking past.

use std::cmp::Reverse;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use super::config::{ARRIVAL_INTERVAL, OUT_TIME, TIME_LIMIT, crowd_size};
use super::errands::give_errands;
use super::figure::{FigureSpawner, FigureState, Known, Person, Revealed};
use super::square::random_spots;
use super::townsfolk::Townsperson;
use super::{BlendInSystems, CROWD_SETTING, PHASE, POINTS_SETTING};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};

/// Host only: how the next round of Blend In goes. Tests change it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlendInRules {
    /// How long everyone waits where they are, to find themselves, before they can move.
    pub countdown: Duration,
    /// How long the round lasts at most, from the end of the countdown.
    pub time_limit: Duration,
    /// How many townsfolk there are, instead of the host's pick.
    pub crowd: Option<usize>,
    /// How long a player who was caught stays away at least.
    pub out_time: Duration,
    /// How often newcomers walk in.
    pub arrival_interval: Duration,
}

impl Default for BlendInRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            time_limit: TIME_LIMIT,
            crowd: None,
            out_time: OUT_TIME,
            arrival_interval: ARRIVAL_INTERVAL,
        }
    }
}

/// What ends the round. On the round's entity, next to its [`StartTick`].
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundGoal {
    /// The tick time is up on.
    pub ends: Tick,
    pub points_to_win: u32,
}

impl RoundGoal {
    /// Whole seconds left on tick `now` of a round that starts on tick `start`, rounded up. The
    /// clock waits for the start.
    pub fn seconds_left(self, start: StartTick, now: Tick, timestep: Duration) -> u32 {
        let ticks_left = (self.ends - now.max(start.0)).max(0);
        (timestep.as_secs_f64() * f64::from(ticks_left)).ceil() as u32
    }
}

/// How one player is doing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ScoreEntry {
    pub known: Known,
    pub points: u32,
    pub errands: u32,
    /// How many players they caught, and how many townsfolk they knocked over.
    pub catches: u32,
    pub blunders: u32,
    /// How often they were caught.
    pub caught: u32,
}

impl ScoreEntry {
    pub fn new(known: Known) -> Self {
        Self {
            known,
            points: 0,
            errands: 0,
            catches: 0,
            blunders: 0,
            caught: 0,
        }
    }

    /// What they're ranked by, the most first.
    fn rank(&self) -> Reverse<(u32, u32)> {
        Reverse((self.points, self.catches))
    }
}

/// How everyone is doing. On the round's entity.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Scoreboard(pub Vec<ScoreEntry>);

impl Scoreboard {
    pub fn entry(&self, player: PeerId) -> Option<&ScoreEntry> {
        self.0.iter().find(|entry| entry.known.player == player)
    }

    pub(super) fn entry_mut(&mut self, player: PeerId) -> Option<&mut ScoreEntry> {
        self.0.iter_mut().find(|entry| entry.known.player == player)
    }

    /// Everyone, the one doing best first.
    pub fn ranked(&self) -> Vec<&ScoreEntry> {
        let mut ranked: Vec<&ScoreEntry> = self.0.iter().collect();
        ranked.sort_by_key(|entry| entry.rank());
        ranked
    }
}

/// Host only: what goes on in this round. Exists while playing.
#[derive(Resource, Debug)]
pub struct BlendInDirector {
    /// Players who were caught, and the tick from which they can come back.
    out: Vec<(PeerId, Tick)>,
    out_time: Duration,
    /// How many townsfolk there should be.
    pub(super) crowd: usize,
    /// The tick the next people walk in on.
    pub(super) next_arrivals: Tick,
    /// Set once the round has handed control back to the session, so it only does that once.
    over: bool,
}

impl BlendInDirector {
    /// Whether the round has ended.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Keep `player` away for a while, from tick `now`.
    pub(super) fn caught(&mut self, player: PeerId, now: Tick, timestep: Duration) {
        let back = now + countdown_ticks(self.out_time, timestep) as i32;
        self.out.push((player, back));
    }

    /// The players who can come back on tick `now`, up to `most` of them. They're no longer out.
    pub(super) fn take_returning(&mut self, now: Tick, most: usize) -> Vec<PeerId> {
        let mut returning = Vec::new();
        self.out.retain(|(player, back)| {
            let comes = now >= *back && returning.len() < most;
            if comes {
                returning.push(*player);
            }
            !comes
        });
        returning
    }
}

/// Sets rounds up and ends them.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<RoundGoal>().replicate();
        app.component::<Scoreboard>().replicate();
        app.init_resource::<BlendInRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<BlendInDirector>();
        });
        app.add_systems(
            FixedUpdate,
            end_round
                .in_set(BlendInSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<BlendInDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: count down to the start (see
/// [`countdown`](smocka_shared::minigames::countdown)), and put the players on the square somewhere
/// among the townsfolk.
#[allow(clippy::too_many_arguments)]
fn start_round(
    rules: Res<BlendInRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    let timestep = fixed.timestep();
    let start = StartTick::after(timeline.tick(), rules.countdown, timestep);
    let goal = RoundGoal {
        ends: start.0 + countdown_ticks(rules.time_limit, timestep) as i32,
        points_to_win: settings.get(POINTS_SETTING),
    };
    let crowd = rules
        .crowd
        .unwrap_or_else(|| crowd_size(settings.get(CROWD_SETTING)));
    let here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    info!(
        "Blend In (first to {} points, {crowd} townsfolk) between {} players: {:?}. Starts in {} s, \
         on tick {}, and ends by tick {}",
        goal.points_to_win,
        here.len(),
        here.iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>(),
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0,
        goal.ends.0
    );

    let board = here
        .iter()
        .map(|(player, _)| ScoreEntry::new(Known::from(*player)))
        .collect();
    commands.spawn((
        start,
        goal,
        Scoreboard(board),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));

    let mut rng = rand::rng();
    let mut spawner = FigureSpawner::new(local_peer_id(&host));
    let mut cast: Vec<Option<_>> = here.into_iter().map(Some).collect();
    cast.resize_with(cast.len() + crowd, || None);
    // Neither where someone starts nor their number says what they are.
    cast.shuffle(&mut rng);
    let spots = random_spots(cast.len(), &mut rng);
    for (who, spot) in cast.into_iter().zip(spots) {
        let way = Vec2::from_angle(rng.random_range(0..8) as f32 * std::f32::consts::FRAC_PI_4);
        let state = FigureState::standing_at(spot, way);
        if let Some((player, link)) = who {
            give_errands(&mut commands, player.id, link.owner, spot, &mut rng);
            spawner.player(&mut commands, state, Known::from(player), link.owner);
        } else {
            let someone = Townsperson::standing_about(start.0, timestep, &mut rng);
            spawner.townsperson(&mut commands, state, someone);
        }
    }
    commands.insert_resource(spawner);
    commands.insert_resource(BlendInDirector {
        out: Vec::new(),
        out_time: rules.out_time,
        crowd,
        next_arrivals: start.0 + countdown_ticks(rules.arrival_interval, timestep) as i32,
        over: false,
    });
}

/// Host only: finish once someone has enough points or time is up, or abandon the round if everyone
/// else left. Those who left aren't placed.
fn end_round(
    timeline: Res<LocalTimeline>,
    mut round: Single<(&RoundGoal, &mut Scoreboard)>,
    mut director: ResMut<BlendInDirector>,
    players: Query<&Player>,
    figures: Query<(Entity, &Person)>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let (goal, board) = &mut *round;
    let is_here = |entry: &ScoreEntry| players.iter().any(|it| it.id == entry.known.player);
    if !board.0.iter().all(is_here) {
        board.0.retain(is_here);
    }
    if board.0.len() < 2 {
        director.over = true;
        info!("Abandoning Blend In: {} player(s) left", board.0.len());
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }
    let best = board.0.iter().map(|entry| entry.points).max().unwrap_or(0);
    let won = best >= goal.points_to_win;
    if !won && timeline.tick() < goal.ends {
        return;
    }
    director.over = true;

    for (entity, person) in &figures {
        commands.entity(entity).insert(Revealed(person.0.clone()));
    }
    let summary = if won {
        format!("First to {} points", goal.points_to_win)
    } else {
        "Time's up".into()
    };
    let placements = blend_in_placements(board);
    let winners: Vec<&str> = placements
        .iter()
        .filter(|placement| placement.place == 1)
        .map(|placement| placement.name.as_str())
        .collect();
    info!("Blend In over ({summary}): winner(s) {winners:?}");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// Final placements: by the most points, and then by who caught the most players. Those who did as
/// well as each other share a place, and the next place skips ahead.
pub fn blend_in_placements(board: &Scoreboard) -> Vec<Placement> {
    let ranked = board.ranked();
    ranked
        .iter()
        .map(|entry| {
            let better = ranked.iter().filter(|other| other.rank() < entry.rank());
            let points = match entry.points {
                1 => "1 point".into(),
                points => format!("{points} points"),
            };
            Placement {
                player: entry.known.player,
                name: entry.known.name.clone(),
                color: entry.known.color,
                place: better.count() as u32 + 1,
                note: format!("{points} · {} caught", entry.catches),
            }
        })
        .collect()
}

/// Whole seconds as `M:SS`.
pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use lightyear::prelude::{PeerId, Tick};

    use super::{BlendInDirector, RoundGoal, ScoreEntry, Scoreboard, blend_in_placements, clock};
    use crate::figure::Known;
    use smocka_shared::minigames::countdown::StartTick;
    use smocka_shared::minigames::outcome::Placement;

    const TIMESTEP: Duration = Duration::from_millis(10);

    fn entry(name: &str, points: u32, catches: u32) -> ScoreEntry {
        ScoreEntry {
            points,
            catches,
            ..ScoreEntry::new(Known {
                player: PeerId::Netcode(name.len() as u64),
                name: name.into(),
                color: 0,
            })
        }
    }

    #[test]
    fn points_decide_then_catches_and_then_they_share_the_place() {
        let board = Scoreboard(vec![
            entry("Ada", 4, 1),
            entry("Bo", 8, 0),
            entry("Cy", 4, 1),
            entry("Dee", 4, 2),
            entry("Eve", 1, 0),
        ]);
        let placed: Vec<String> = blend_in_placements(&board)
            .iter()
            .map(Placement::describe)
            .collect();
        assert_eq!(
            placed,
            [
                "1st Bo (8 points · 0 caught)",
                "2nd Dee (4 points · 2 caught)",
                "3rd Ada (4 points · 1 caught)",
                "3rd Cy (4 points · 1 caught)",
                "5th Eve (1 point · 0 caught)",
            ]
        );
    }

    #[test]
    fn whoever_was_caught_comes_back_after_a_while() {
        let mut director = BlendInDirector {
            out: Vec::new(),
            out_time: Duration::from_secs(1),
            crowd: 0,
            next_arrivals: Tick(0),
            over: false,
        };
        let [ada, bo, cy] = [1, 2, 3].map(PeerId::Netcode);
        director.caught(ada, Tick(100), TIMESTEP);
        director.caught(bo, Tick(100), TIMESTEP);
        director.caught(cy, Tick(150), TIMESTEP);
        assert_eq!(director.take_returning(Tick(199), 4), []);
        assert_eq!(director.take_returning(Tick(200), 1), [ada]);
        assert_eq!(director.take_returning(Tick(249), 4), [bo]);
        assert_eq!(director.take_returning(Tick(250), 4), [cy]);
        assert_eq!(director.take_returning(Tick(999), 4), []);
    }

    #[test]
    fn the_clock_waits_for_the_start_and_stops_at_zero() {
        let goal = RoundGoal {
            ends: Tick(6100),
            points_to_win: 8,
        };
        let left = |now| goal.seconds_left(StartTick(Tick(100)), Tick(now), TIMESTEP);
        assert_eq!([left(0), left(100), left(6050), left(7000)], [60, 60, 1, 0]);
        assert_eq!(clock(61), "1:01");
    }
}
