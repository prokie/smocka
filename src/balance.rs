//! Runs bots through minigames headlessly as fast as the CPU can step them, and writes per-round
//! outcomes as JSON Lines:
//! `cargo run -- --balance=<output.jsonl> [--rounds=20] [--only=racing,melee]`.
//! Only in development builds. `balance.py` runs it and builds the report.
//!
//! Each worker thread drives a host and bot apps in lockstep over localhost UDP with
//! [`TimeUpdateStrategy::ManualDuration`], advancing one exact simulation tick per update with no
//! sleeping and no window.

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bevy::ecs::error::warn;
use bevy::ecs::schedule::SingleThreadedExecutor;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use lightyear::prelude::client::RemoteTimeline;
use lightyear::prelude::server::ServerUdpIo;
use lightyear::prelude::*;

use crate::SmockaPlugin;
use crate::bots::MinigameBrainsPlugin;
use crate::config::network::TICK_RATE;
use crate::minigames::countdown::has_started;
use crate::minigames::melee::arena::ArenaId as MeleeArena;
use crate::minigames::melee::body::{Fighter, Gear};
use crate::minigames::melee::loadout::{Loadout, PlayerMeleeLoadout};
use crate::minigames::minigolf::ball::BallState;
use crate::minigames::minigolf::round::GolfMatch;
use crate::minigames::outcome::{MinigameEnded, Participants};
use crate::minigames::pong_paddle::{PaddleShape, PlayerPaddleShape};
use crate::minigames::racing::track::TrackId;
use crate::minigames::settings::{MinigameSettings, SettingId};
use crate::minigames::shooter3d::arena::ArenaId as Shooter3dArena;
use crate::minigames::shooter3d::body::Shooter;
use crate::minigames::shooter3d::pickups::HeldWeapon;
use crate::minigames::shooter3d::round::{RoundClock, Scoreboard};
use crate::minigames::shooter3d::team::Shooter3dMode;
use crate::minigames::shootout::arena::ArenaId as ShootoutArena;
use crate::minigames::shootout::gunner::Gunner;
use crate::minigames::shootout::pickups::{BuffKind, GunnerBuff};
use crate::minigames::shootout::team::Team;
use crate::minigames::{Minigame, melee, racing, shooter3d, shootout};
use crate::network::{HostSession, JoinSession, LanDiscoveryConfig, RelayConfig};
use crate::players::Player;
use crate::profile::LocalProfile;
use crate::session::{ReturnToLobby, SessionPhase, SessionRules, StartMinigame};
use crate::shots::file_name;

/// Default number of rounds played per minigame when `--rounds` isn't passed.
pub const DEFAULT_ROUNDS: usize = 20;

/// Exact duration of one 128 Hz simulation tick (7,812,500 ns).
const TICK: Duration = Duration::from_nanos((1_000_000_000.0 / TICK_RATE) as u64);

/// Simulated-time ceiling for a single round so a stuck bot can never hang a run.
const MAX_ROUND_SECS: f64 = 420.0;
const MAX_ROUND_TICKS: u64 = (MAX_ROUND_SECS * TICK_RATE) as u64;

/// Maximum lockstep ticks to wait for bots to join the lobby or return to it.
const MAX_SYNC_TICKS: u64 = 2_000;

/// Stack size per worker thread (Bevy schedules need more than the OS default in dev builds).
const STACK_SIZE: usize = 8 * 1024 * 1024;

/// Play `rounds` headless rounds of every selected minigame and write results as JSON Lines to
/// `output`.
pub fn run(output: PathBuf, only: Vec<String>, rounds: usize) -> AppExit {
    let games = selected_games(&only);
    if games.is_empty() {
        eprintln!("No minigames matched {only:?}");
        return AppExit::error();
    }

    let started = Instant::now();
    let total_rounds = games.len() * rounds;
    let completed = AtomicUsize::new(0);
    let records: Mutex<Vec<RoundRecord>> = Mutex::new(Vec::with_capacity(total_rounds));
    let failed = Mutex::new(None::<String>);

    // Distribute small chunks dynamically across all CPU cores, heaviest/longest minigames first,
    // so slow 3D-physics games don't bottleneck on a single thread after fast games finish.
    let cores = thread::available_parallelism().map_or(4, usize::from);
    let queue = Mutex::new(VecDeque::from(plan_chunks(&games, rounds, cores)));
    let worker_count = cores.min(queue.lock().expect("poisoned").len()).max(1);

    thread::scope(|scope| {
        for worker_id in 0..worker_count {
            let queue = &queue;
            let completed = &completed;
            let records = &records;
            let failed = &failed;
            let result = thread::Builder::new()
                .name(format!("balance-{worker_id}"))
                .stack_size(STACK_SIZE)
                .spawn_scoped(scope, move || {
                    while failed.lock().expect("poisoned").is_none() {
                        let next = queue.lock().expect("poisoned").pop_front();
                        let Some(chunk) = next else {
                            break;
                        };
                        if let Err(err) = run_worker(chunk, completed, total_rounds, records) {
                            let mut slot = failed.lock().expect("poisoned");
                            if slot.is_none() {
                                *slot = Some(err);
                            }
                            break;
                        }
                    }
                });
            if let Err(err) = result {
                let mut slot = failed.lock().expect("poisoned");
                if slot.is_none() {
                    *slot = Some(format!("couldn't spawn worker thread: {err}"));
                }
            }
        }
    });

    if let Some(err) = failed.into_inner().expect("poisoned") {
        eprintln!("Balance run failed: {err}");
        return AppExit::error();
    }

    let mut all = records.into_inner().expect("poisoned");
    all.sort_by_key(|r| (r.game_index, r.round_index));

    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("Can't create {}: {err}", parent.display());
        return AppExit::error();
    }
    let file = match File::create(&output) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("Can't create {}: {err}", output.display());
            return AppExit::error();
        }
    };
    let mut writer = BufWriter::new(file);
    for record in &all {
        if let Err(err) = writeln!(writer, "{}", record.to_json()) {
            eprintln!("Can't write {}: {err}", output.display());
            return AppExit::error();
        }
    }
    if let Err(err) = writer.flush() {
        eprintln!("Can't flush {}: {err}", output.display());
        return AppExit::error();
    }

    println!(
        "Finished {} rounds across {} minigame{} in {:.1}s",
        all.len(),
        games.len(),
        if games.len() == 1 { "" } else { "s" },
        started.elapsed().as_secs_f64()
    );
    AppExit::Success
}

/// Filter [`Minigame::ALL`] by substring match against either slug (`curve-fever`) or display name.
pub fn selected_games(only: &[String]) -> Vec<Minigame> {
    Minigame::ALL
        .into_iter()
        .filter(|&game| {
            if only.is_empty() {
                return true;
            }
            let slug = file_name(game);
            let display = game.info().name.to_lowercase();
            only.iter().any(|needle| {
                let needle = needle.trim().to_lowercase();
                !needle.is_empty() && (slug.contains(&needle) || display.contains(&needle))
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct WorkChunk {
    game: Minigame,
    game_index: usize,
    start_round: usize,
    count: usize,
}

/// Relative simulation cost so the heaviest minigames are scheduled first on the work queue.
fn schedule_priority(game: Minigame) -> u8 {
    match game {
        Minigame::Shooter3d => 0,
        Minigame::Melee => 1,
        Minigame::Minigolf => 2,
        Minigame::Dodge => 3,
        Minigame::BlendIn => 4,
        Minigame::ObstacleCourse => 5,
        Minigame::Racing => 6,
        Minigame::Skiing => 7,
        Minigame::Shootout => 8,
        Minigame::Mimic => 9,
        Minigame::CurveFever => 10,
        Minigame::PongRoyale => 11,
        Minigame::Sumo => 12,
        Minigame::TwoPlayerPong => 13,
    }
}

/// Partition `(games, rounds)` into small chunks ordered heaviest-first for dynamic work-stealing.
fn plan_chunks(games: &[Minigame], rounds: usize, cores: usize) -> Vec<WorkChunk> {
    let mut ordered: Vec<(usize, Minigame)> = games.iter().copied().enumerate().collect();
    ordered.sort_by_key(|&(_, game)| schedule_priority(game));

    let mut chunks = Vec::new();
    for (game_index, game) in ordered {
        // Keep chunks small enough that every core stays busy during the tail of a run, while
        // still amortizing headless lobby setup across a few rounds.
        let target_chunks = (cores / 2).max(4).min(rounds.max(1));
        let chunk_size = rounds.div_ceil(target_chunks).clamp(1, 4);
        let mut cursor = 0;
        while cursor < rounds {
            let count = (rounds - cursor).min(chunk_size);
            chunks.push(WorkChunk {
                game,
                game_index,
                start_round: cursor,
                count,
            });
            cursor += count;
        }
    }
    chunks
}

/// One arena or track choice for minigames that offer several.
#[derive(Clone, Copy)]
struct ArenaChoice {
    setting: SettingId,
    value: u32,
    name: &'static str,
}

fn arena_choices(game: Minigame) -> Vec<ArenaChoice> {
    match game {
        Minigame::Racing => TrackId::ALL
            .into_iter()
            .map(|track| ArenaChoice {
                setting: racing::TRACK_SETTING,
                value: track as u32,
                name: track.name(),
            })
            .collect(),
        Minigame::Shootout => ShootoutArena::ALL
            .into_iter()
            .map(|arena| ArenaChoice {
                setting: shootout::ARENA_SETTING,
                value: arena as u32,
                name: arena.name(),
            })
            .collect(),
        Minigame::Shooter3d => Shooter3dArena::ALL
            .into_iter()
            .map(|arena| ArenaChoice {
                setting: shooter3d::ARENA_SETTING,
                value: arena as u32,
                name: arena.name(),
            })
            .collect(),
        Minigame::Melee => MeleeArena::ALL
            .into_iter()
            .map(|arena| ArenaChoice {
                setting: melee::ARENA_SETTING,
                value: arena as u32,
                name: arena.name(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Human-readable label for a starting seat index (`0`-based) in `game`.
fn seat_label(game: Minigame, slot: usize) -> String {
    match game {
        Minigame::TwoPlayerPong => match slot {
            0 => "Left".into(),
            1 => "Right".into(),
            _ => format!("Seat {}", slot + 1),
        },
        Minigame::Racing => format!("Grid {}", slot + 1),
        Minigame::Shootout | Minigame::Shooter3d | Minigame::Melee => format!("Spawn {}", slot + 1),
        Minigame::Skiing => format!("Gate {}", slot + 1),
        Minigame::ObstacleCourse => format!("Lane {}", slot + 1),
        Minigame::PongRoyale => format!("Seat {}", slot + 1),
        _ => format!("Slot {}", slot + 1),
    }
}

fn loadout_label(loadout: Loadout) -> String {
    format!("{} ({})", loadout.name(), loadout.weapon().name())
}

fn buff_name(buff: Option<BuffKind>) -> &'static str {
    match buff {
        Some(BuffKind::Spread) => "Triple Shot",
        Some(BuffKind::RapidFire) => "Rapid Fire",
        None => "Paint Gun",
    }
}

/// Outcome captured synchronously by the [`MinigameEnded`] observer on the host.
#[derive(Resource, Default)]
struct ObservedEnd {
    ended: Option<CapturedEnd>,
}

struct CapturedEnd {
    abandoned: bool,
    hit_time_limit: bool,
    winner_ids: Vec<PeerId>,
    winner_weapons: Vec<String>,
}

/// Per-round balance data serialized as one JSON line.
#[derive(Debug, Clone)]
struct RoundRecord {
    game_index: usize,
    round_index: usize,
    game: String,
    name: String,
    arena: Option<String>,
    duration_secs: f64,
    hit_time_limit: bool,
    abandoned: bool,
    seats: Vec<String>,
    winner_seats: Vec<String>,
    loadout_kind: Option<String>,
    loadouts: BTreeMap<String, String>,
    winner_loadouts: Vec<String>,
    winner_weapons: Vec<String>,
}

impl RoundRecord {
    fn to_json(&self) -> String {
        let arena = match &self.arena {
            Some(name) => json_str(name),
            None => "null".into(),
        };
        let loadout_kind = match &self.loadout_kind {
            Some(kind) => json_str(kind),
            None => "null".into(),
        };
        let loadouts = self
            .loadouts
            .iter()
            .map(|(k, v)| format!("{}:{}", json_str(k), json_str(v)))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"game\":{},\"name\":{},\"round\":{},\"arena\":{},\"duration_secs\":{:.3},\
            \"hit_time_limit\":{},\"abandoned\":{},\"seats\":{},\"winner_seats\":{},\
            \"loadout_kind\":{},\"loadouts\":{{{loadouts}}},\"winner_loadouts\":{},\
            \"winner_weapons\":{}}}",
            json_str(&self.game),
            json_str(&self.name),
            self.round_index,
            arena,
            self.duration_secs,
            self.hit_time_limit,
            self.abandoned,
            json_str_list(&self.seats),
            json_str_list(&self.winner_seats),
            loadout_kind,
            json_str_list(&self.winner_loadouts),
            json_str_list(&self.winner_weapons),
        )
    }
}

pub(crate) fn json_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_str_list(values: &[String]) -> String {
    let inner = values
        .iter()
        .map(|v| json_str(v))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{inner}]")
}

#[derive(Resource, Clone, Copy)]
struct ActiveGame(Minigame);

/// Build one headless app (host or bot) stepped deterministically by [`TICK`] per update.
fn headless_app(name: &str, game: Minigame, is_host_app: bool) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::input::InputPlugin,
        bevy::state::app::StatesPlugin,
        SmockaPlugin,
        MinigameBrainsPlugin,
    ));
    app.set_error_handler(warn);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(TICK));
    app.insert_resource(LocalProfile { name: name.into() });
    app.insert_resource(RelayConfig::disabled());
    app.insert_resource(LanDiscoveryConfig::disabled());
    app.insert_resource(SessionRules {
        winning_moment: Duration::ZERO,
        results: Duration::ZERO,
    });

    if is_host_app {
        app.insert_resource(ActiveGame(game));
        app.init_resource::<ObservedEnd>();
        app.add_observer(observe_minigame_ended);
    }

    for (_, schedule) in app.world_mut().resource_mut::<Schedules>().iter_mut() {
        schedule.set_executor(SingleThreadedExecutor::new());
    }
    app.finish();
    app.cleanup();
    app
}

#[allow(clippy::too_many_arguments)]
fn observe_minigame_ended(
    ended: On<MinigameEnded>,
    active_game: Res<ActiveGame>,
    timeline: Res<LocalTimeline>,
    mut observed: ResMut<ObservedEnd>,
    clocks: Query<&RoundClock>,
    boards: Query<&Scoreboard>,
    fighters: Query<(&Fighter, &Gear)>,
    shooters: Query<(&Shooter, &HeldWeapon)>,
    gunners: Query<(&Gunner, &GunnerBuff)>,
) {
    let game = active_game.0;
    let captured = match ended.event() {
        MinigameEnded::Abandoned => CapturedEnd {
            abandoned: true,
            hit_time_limit: false,
            winner_ids: Vec::new(),
            winner_weapons: Vec::new(),
        },
        MinigameEnded::Won(result) => {
            let winner_ids: Vec<PeerId> = result.winners().map(|p| p.player).collect();
            let tick = timeline.tick();
            let hit_time_limit = match game {
                Minigame::Dodge | Minigame::BlendIn => result.summary.starts_with("Time's up"),
                Minigame::Shooter3d => match (clocks.iter().next(), boards.iter().next()) {
                    (Some(clock), Some(board)) => {
                        let target_reached = match board.mode {
                            Shooter3dMode::FreeForAll => board
                                .entries
                                .iter()
                                .any(|e| e.knockouts >= clock.target_knockouts),
                            Shooter3dMode::Teams => {
                                board.team_knockouts(Team::Blue) >= clock.target_knockouts
                                    || board.team_knockouts(Team::Red) >= clock.target_knockouts
                            }
                        };
                        tick >= clock.end_tick && !target_reached
                    }
                    _ => false,
                },
                _ => false,
            };
            let winner_weapons = match game {
                Minigame::Melee => winner_ids
                    .iter()
                    .filter_map(|id| {
                        fighters
                            .iter()
                            .find(|(f, _)| f.owner == *id)
                            .map(|(_, gear)| gear.weapon.name().to_string())
                    })
                    .collect(),
                Minigame::Shooter3d => winner_ids
                    .iter()
                    .filter_map(|id| {
                        shooters
                            .iter()
                            .find(|(s, _)| s.owner == *id)
                            .map(|(_, held)| buff_name(held.on(tick)).to_string())
                    })
                    .collect(),
                Minigame::Shootout => winner_ids
                    .iter()
                    .filter_map(|id| {
                        gunners
                            .iter()
                            .find(|(g, _)| g.owner == *id)
                            .map(|(_, buff)| buff_name(buff.active(tick)).to_string())
                    })
                    .collect(),
                _ => Vec::new(),
            };
            CapturedEnd {
                abandoned: false,
                hit_time_limit,
                winner_ids,
                winner_weapons,
            }
        }
    };
    observed.ended = Some(captured);
}

fn step_all(host: &mut App, bots: &mut [App]) {
    host.update();
    for bot in bots.iter_mut() {
        bot.update();
    }
}

fn phase_of(app: &App) -> Option<SessionPhase> {
    app.world()
        .get_resource::<State<SessionPhase>>()
        .map(|s| *s.get())
}

fn remote_ready(app: &mut App) -> bool {
    app.world_mut()
        .query_filtered::<&RemoteTimeline, (With<Client>, With<Connected>)>()
        .iter(app.world())
        .next()
        .is_some_and(|timeline| timeline.last_received_tick().is_some())
}

fn run_worker(
    chunk: WorkChunk,
    completed: &AtomicUsize,
    total_rounds: usize,
    records: &Mutex<Vec<RoundRecord>>,
) -> Result<(), String> {
    let game = chunk.game;
    let bot_count = if game.info().max_players <= 2 { 1 } else { 3 };
    let total_players = bot_count + 1;

    let mut host = headless_app("Host", game, true);
    let any_port = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    HostSession { addr: any_port }
        .apply(host.world_mut())
        .map_err(|err| format!("{game:?}: failed to host: {err}"))?;
    let host_addr = host
        .world_mut()
        .query_filtered::<&LocalAddr, With<ServerUdpIo>>()
        .single(host.world())
        .map_err(|err| format!("{game:?}: missing host LocalAddr: {err}"))?
        .0;

    let mut bots: Vec<App> = (1..=bot_count)
        .map(|idx| {
            let mut bot = headless_app(&format!("Bot {idx}"), game, false);
            JoinSession { addr: host_addr }
                .apply(bot.world_mut())
                .expect("join session");
            bot
        })
        .collect();

    // Wait for all bots to connect, enter Lobby, and sync their remote timeline.
    let mut synced = false;
    for _ in 0..MAX_SYNC_TICKS {
        step_all(&mut host, &mut bots);
        let players_here = host.world_mut().query::<&Player>().iter(host.world()).len();
        if players_here == total_players
            && phase_of(&host) == Some(SessionPhase::Lobby)
            && bots
                .iter_mut()
                .all(|b| phase_of(b) == Some(SessionPhase::Lobby) && remote_ready(b))
        {
            synced = true;
            break;
        }
    }
    if !synced {
        return Err(format!("{game:?}: bots failed to join lobby"));
    }

    // Record each peer's initial order so we can rotate starting positions cleanly every round.
    let mut initial_peers: Vec<(u32, PeerId)> = host
        .world_mut()
        .query::<&Player>()
        .iter(host.world())
        .map(|p| (p.number, p.id))
        .collect();
    initial_peers.sort_by_key(|(num, _)| *num);
    let peer_ring: Vec<PeerId> = initial_peers.into_iter().map(|(_, id)| id).collect();

    let arenas = arena_choices(game);
    let slug = file_name(game);
    let display_name = game.info().name.to_string();

    for offset in 0..chunk.count {
        let round_index = chunk.start_round + offset;

        // Rotate `Player::number` so every peer (host and bots alike) sits in every starting slot
        // equally, removing any host-vs-joiner tick-ordering bias from starting-position stats.
        {
            let world = host.world_mut();
            let mut q = world.query::<&mut Player>();
            for mut player in q.iter_mut(world) {
                if let Some(base) = peer_ring.iter().position(|id| *id == player.id) {
                    player.number = ((base + round_index) % peer_ring.len()) as u32;
                }
            }
        }

        // Pick arena/track evenly across rounds.
        let arena_name = if arenas.is_empty() {
            None
        } else {
            let choice = arenas[round_index % arenas.len()];
            host.world_mut()
                .resource_mut::<MinigameSettings>()
                .set(choice.setting, choice.value);
            Some(choice.name.to_string())
        };

        // Assign balanced weapons/loadouts/paddle shapes across seats.
        let (loadout_kind, peer_loadouts) = assign_round_loadouts(&mut host, game, round_index);

        // Give replication 2 ticks so rotated numbers/loadouts/settings settle before start.
        for _ in 0..4 {
            step_all(&mut host, &mut bots);
        }

        host.world_mut().resource_mut::<ObservedEnd>().ended = None;
        StartMinigame(game).apply(host.world_mut());

        // Step until gameplay begins (or ends early).
        let mut started_play = false;
        for _ in 0..MAX_SYNC_TICKS {
            step_all(&mut host, &mut bots);
            if host.world().resource::<ObservedEnd>().ended.is_some() {
                started_play = true;
                break;
            }
            if phase_of(&host) == Some(SessionPhase::Playing(game))
                && (game == Minigame::Mimic
                    || host
                        .world_mut()
                        .run_system_cached(has_started)
                        .unwrap_or(false))
            {
                started_play = true;
                break;
            }
        }
        if !started_play {
            return Err(format!(
                "{game:?} round {round_index}: never entered Playing"
            ));
        }

        // Snapshot seat order from Participants once Playing starts.
        let participant_ids: Vec<PeerId> = host
            .world_mut()
            .query::<&Participants>()
            .iter(host.world())
            .next()
            .map(|p| p.0.clone())
            .unwrap_or_default();

        // Step gameplay until MinigameEnded fires or safety ceiling is reached.
        let mut play_ticks: u64 = 0;
        let mut minigolf_hole_timed_out = false;
        while host.world().resource::<ObservedEnd>().ended.is_none() && play_ticks < MAX_ROUND_TICKS
        {
            step_all(&mut host, &mut bots);
            play_ticks += 1;

            if game == Minigame::Minigolf && !minigolf_hole_timed_out {
                let tick = host.world().resource::<LocalTimeline>().tick();
                let timed_out = {
                    let world = host.world_mut();
                    let gm = world.query::<&GolfMatch>().iter(world).next().cloned();
                    match gm {
                        Some(gm) if !gm.between_holes && tick >= gm.hole_deadline => {
                            let all_done = world
                                .query::<&BallState>()
                                .iter(world)
                                .all(|b| b.hole == gm.hole_index && b.is_hole_finished());
                            !all_done
                        }
                        _ => false,
                    }
                };
                if timed_out {
                    minigolf_hole_timed_out = true;
                }
            }
        }

        let captured = host.world_mut().resource_mut::<ObservedEnd>().ended.take();
        let (abandoned, hit_time_limit, winner_ids, winner_weapons) = match captured {
            Some(end) => (
                end.abandoned,
                end.hit_time_limit || minigolf_hole_timed_out,
                end.winner_ids,
                end.winner_weapons,
            ),
            None => {
                // Safety ceiling hit: force back to lobby.
                ReturnToLobby.apply(host.world_mut());
                (false, true, Vec::new(), Vec::new())
            }
        };

        let seats: Vec<String> = (0..participant_ids.len())
            .map(|slot| seat_label(game, slot))
            .collect();
        let winner_seats: Vec<String> = winner_ids
            .iter()
            .filter_map(|id| {
                participant_ids
                    .iter()
                    .position(|p| p == id)
                    .map(|slot| seat_label(game, slot))
            })
            .collect();
        let mut loadouts = BTreeMap::new();
        for (slot, peer_id) in participant_ids.iter().enumerate() {
            if let Some(label) = peer_loadouts.get(peer_id) {
                loadouts.insert(seat_label(game, slot), label.clone());
            }
        }
        let winner_loadouts: Vec<String> = winner_ids
            .iter()
            .filter_map(|id| peer_loadouts.get(id).cloned())
            .collect();

        records.lock().expect("poisoned").push(RoundRecord {
            game_index: chunk.game_index,
            round_index,
            game: slug.clone(),
            name: display_name.clone(),
            arena: arena_name,
            duration_secs: play_ticks as f64 / TICK_RATE,
            hit_time_limit,
            abandoned,
            seats,
            winner_seats,
            loadout_kind,
            loadouts,
            winner_loadouts,
            winner_weapons,
        });

        // Wait for host and bots to settle back in Lobby before starting the next round.
        let mut back_in_lobby = false;
        for _ in 0..MAX_SYNC_TICKS {
            step_all(&mut host, &mut bots);
            if phase_of(&host) == Some(SessionPhase::Lobby)
                && bots
                    .iter()
                    .all(|b| phase_of(b) == Some(SessionPhase::Lobby))
            {
                back_in_lobby = true;
                break;
            }
        }
        if !back_in_lobby {
            return Err(format!(
                "{game:?} round {round_index}: didn't return to Lobby"
            ));
        }

        let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
        if done.is_multiple_of(10) || done == total_rounds {
            println!("Progress: {done}/{total_rounds} rounds");
        }
    }

    Ok(())
}

/// Assign balanced starting weapons/loadouts (Melee) or paddle shapes (Pong / Pong Royale) across
/// seats for `round_index`.
fn assign_round_loadouts(
    host: &mut App,
    game: Minigame,
    round_index: usize,
) -> (Option<String>, BTreeMap<PeerId, String>) {
    let world = host.world_mut();
    let mut ordered: Vec<(u32, Entity, PeerId)> = world
        .query::<(Entity, &Player)>()
        .iter(world)
        .map(|(e, p)| (p.number, e, p.id))
        .collect();
    ordered.sort_by_key(|(num, _, _)| *num);

    let mut assigned = BTreeMap::new();
    match game {
        Minigame::Melee => {
            let shift = (round_index / 4) % Loadout::ALL.len();
            for (slot, (_, entity, peer_id)) in ordered.into_iter().enumerate() {
                let loadout = Loadout::ALL[(slot + shift) % Loadout::ALL.len()];
                if let Some(mut pick) = world.get_mut::<PlayerMeleeLoadout>(entity) {
                    pick.0 = loadout;
                }
                assigned.insert(peer_id, loadout_label(loadout));
            }
            (Some("loadout".into()), assigned)
        }
        Minigame::PongRoyale => {
            let shift = (round_index / 4) % PaddleShape::ALL.len();
            for (slot, (_, entity, peer_id)) in ordered.into_iter().enumerate() {
                let shape = PaddleShape::ALL[(slot + shift) % PaddleShape::ALL.len()];
                if let Some(mut pick) = world.get_mut::<PlayerPaddleShape>(entity) {
                    pick.0 = shape;
                }
                assigned.insert(peer_id, shape.name().to_string());
            }
            (Some("paddle".into()), assigned)
        }
        Minigame::TwoPlayerPong => {
            // Cycle through all 12 ordered pairs of distinct paddle shapes so every shape plays
            // every other shape equally from both Left and Right.
            let n = PaddleShape::ALL.len();
            let left_idx = round_index % n;
            let right_idx = (left_idx + 1 + (round_index / n) % (n - 1)) % n;
            let pair = [PaddleShape::ALL[left_idx], PaddleShape::ALL[right_idx]];
            for ((_, entity, peer_id), shape) in ordered.into_iter().zip(pair) {
                if let Some(mut pick) = world.get_mut::<PlayerPaddleShape>(entity) {
                    pick.0 = shape;
                }
                assigned.insert(peer_id, shape.name().to_string());
            }
            (Some("paddle".into()), assigned)
        }
        _ => (None, assigned),
    }
}

#[cfg(test)]
mod tests {
    use super::{arena_choices, json_str, plan_chunks, selected_games};
    use crate::minigames::{Minigame, register_all};

    #[test]
    fn selected_games_filters_by_slug_or_display_name() {
        register_all();
        assert_eq!(selected_games(&[]).len(), Minigame::ALL.len());
        assert_eq!(selected_games(&["sumo".into()]), vec![Minigame::Sumo]);
        assert_eq!(
            selected_games(&["curve-fever".into(), "Minigolf".into()]),
            vec![Minigame::CurveFever, Minigame::Minigolf]
        );
        assert!(selected_games(&["not-a-game".into()]).is_empty());
    }

    #[test]
    fn plan_chunks_covers_exact_round_count_per_game() {
        let games = [Minigame::Melee];
        let chunks = plan_chunks(&games, 25, 8);
        assert!(chunks.len() >= 4);
        let total: usize = chunks.iter().map(|c| c.count).sum();
        assert_eq!(total, 25);
        for pair in chunks.windows(2) {
            assert_eq!(pair[0].start_round + pair[0].count, pair[1].start_round);
        }
    }

    #[test]
    fn arena_choices_cover_every_multi_arena_minigame() {
        assert_eq!(arena_choices(Minigame::Racing).len(), 2);
        assert_eq!(arena_choices(Minigame::Shootout).len(), 4);
        assert_eq!(arena_choices(Minigame::Shooter3d).len(), 4);
        assert_eq!(arena_choices(Minigame::Melee).len(), 2);
        assert!(arena_choices(Minigame::Sumo).is_empty());
    }

    #[test]
    fn json_str_escapes_quotes_and_backslashes() {
        assert_eq!(json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }
}
