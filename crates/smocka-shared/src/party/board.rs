//! The party board game played between minigames: simultaneous turns, skill-based timing dice,
//! branching junctions, Bolts, moving Power Battery Stations, tile-clash bumps, and tile effects.
//!
//! All board rules run on the host inside [`BoardPlugin`]. Clients receive the replicated
//! [`BoardState`] and send [`BoardRequest`]s over [`BoardChannel`] via [`RollDice`],
//! [`PickBranch`], and [`UseItem`]. Local 3D visuals, sounds, and HUD live in
//! [`BoardVisualsPlugin`].

pub mod items;
pub mod layout;
pub mod visuals;

pub use items::{BoardItem, EMP_MINE_DAMAGE, MAGNET_STEAL_BOLTS, MAX_ITEMS, SHOCK_PUNCH_DAMAGE};
pub use visuals::BoardVisualsPlugin;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use rand::RngExt;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use super::PartyStats;
use crate::config::session::MIN_PLAYERS;
use crate::minigames::outcome::MinigameResult;
use crate::network::is_host;
use crate::players::Player;
use crate::session::{CurrentPhase, SessionPhase, can_start};
use layout::{BATTERY_TILES, TILE_COUNT, TileKind, tile, tile_before};

/// Bolts every player starts a board party with.
pub const STARTING_BOLTS: u32 = 10;
/// Bolts required to claim the Power Battery Station when passing or landing on it.
pub const BATTERY_COST: u32 = 20;
/// Maximum (and starting/respawn) HP for every player on the board.
pub const MAX_HP: u32 = 30;
/// Bonus bolts awarded for landing on the Start plaza.
pub const START_TILE_BOLTS: u32 = 2;
/// HP healed when landing on the Start plaza.
pub const START_TILE_HEAL: u32 = 10;
/// Bonus bolts awarded for landing on a [`TileKind::BonusBolts`] space.
pub const BONUS_TILE_BOLTS: u32 = 4;
/// Bolts lost when landing on a [`TileKind::LoseBolts`] space (clamped at 0).
pub const LOSE_TILE_BOLTS: u32 = 3;
/// Bonus bolts awarded when landing on [`TileKind::Item`] with a full item bag.
pub const FULL_BAG_BOLTS: u32 = 3;
/// HP damage dealt by landing on a [`TileKind::Damage`] space.
pub const DAMAGE_TILE_HP: u32 = 10;
/// HP damage dealt by landing on a Shrine Storm-charged tile.
pub const STORM_TILE_DAMAGE: u32 = 10;
/// HP damage dealt to each player when two or more rivals finish moving on the same non-Start tile.
pub const BUMP_CLASH_DAMAGE: u32 = 5;
/// Default number of random tiles charged by the Island Shrine each board round.
pub const DEFAULT_STORM_TILES: usize = 2;
/// Maximum bolts dropped (or stolen by the killer) when a player is knocked out at 0 HP.
pub const KO_BOLT_DROP: u32 = 6;

/// Bolts awarded at the end of a minigame for finishing in `place` (1-indexed).
pub fn minigame_bolts_for_place(place: u32) -> u32 {
    match place {
        1 => 8,
        2 => 5,
        3 => 3,
        _ => 2,
    }
}

/// Map a skill timing meter position (`0.0..=1.0`, center `0.5` = sweet spot) to a die face
/// (`1..=6`).
pub fn skill_die_value(meter: f32) -> u8 {
    let dist = (meter.clamp(0.0, 1.0) - 0.5).abs();
    if dist <= 0.06 {
        6
    } else if dist <= 0.15 {
        5
    } else if dist <= 0.25 {
        4
    } else if dist <= 0.35 {
        3
    } else if dist <= 0.43 {
        2
    } else {
        1
    }
}

/// Quantize a normalized meter position (`0.0..=1.0`) into `0..=200` for compact network messages.
pub fn quantize_meter(meter: f32) -> u8 {
    (meter.clamp(0.0, 1.0) * 200.0).round() as u8
}

/// Convert a quantized meter value (`0..=200`) back into `0.0..=1.0`.
pub fn dequantize_meter(timing: u8) -> f32 {
    f32::from(timing.min(200)) / 200.0
}

/// Ordered reliable client-to-server channel for board round actions.
pub struct BoardChannel;

/// Client-to-server board action sent on [`BoardChannel`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardRequest {
    /// Lock in a skill-meter roll (`timing` in `0..=200`) for interactive prompt `phase_seq`.
    RollDice { phase_seq: u32, timing: u8 },
    /// Pick outgoing branch `choice` (`0` or `1`) at a junction for prompt `phase_seq`.
    PickBranch { phase_seq: u32, choice: u8 },
    /// Use the item in `slot` during Planning, targeting `target` if the item requires a rival.
    UseItem {
        phase_seq: u32,
        slot: u8,
        target: Option<PeerId>,
    },
}

/// An armed EMP mine planted on a board tile by `owner`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardMine {
    pub tile: u8,
    pub owner: PeerId,
}

/// One player's persistent and per-round state on the board.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BoardPlayer {
    pub id: PeerId,
    pub number: u32,
    pub name: String,
    pub color: u8,
    /// Current tile index (`0..layout::TILE_COUNT`).
    pub tile: u8,
    /// Tile this player stepped from on their most recent hop, for smooth local animation.
    pub prev_tile: u8,
    /// Power Batteries claimed so far (primary win condition).
    pub batteries: u32,
    /// Bolts currently held (spent on Power Batteries and used as tiebreaker).
    pub bolts: u32,
    /// Current hit points (`0..=MAX_HP`). Dropping to 0 triggers a knockout and respawn at tile 0.
    pub hp: u32,
    /// Items currently carried (up to [`MAX_ITEMS`]).
    pub items: Vec<BoardItem>,
    /// Bolts awarded by the most recent finished minigame (shown on Standings).
    pub last_bolts_gained: u32,
    /// Whether this player activated [`BoardItem::OverclockDice`] for this round's roll.
    pub overclocked: bool,
    /// Whether this player has already used their one item during this round's Planning phase.
    pub used_item: bool,
    /// Locked die face(s) for this round (`None` until the player locks in their skill roll).
    pub locked_dice: Option<Vec<u8>>,
    /// Steps remaining to move during [`BoardPhase::Stepping`].
    pub pending_steps: u8,
    /// Outgoing branch index chosen at the player's current junction (`None` until picked).
    pub branch_choice: Option<u8>,
}

impl BoardPlayer {
    /// Total pips locked in for this round, if the player has rolled.
    pub fn locked_roll_total(&self) -> Option<u8> {
        self.locked_dice
            .as_ref()
            .map(|dice| dice.iter().copied().sum())
    }

    /// Whether this player is paused at a junction and still needs to pick a branch.
    pub fn needs_branch(&self) -> bool {
        self.pending_steps > 0 && tile(self.tile).next.len() > 1 && self.branch_choice.is_none()
    }
}

/// Current simultaneous phase of the board round.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardPhase {
    /// Every player can use up to one item and lock in their skill-based dice roll at once.
    Planning,
    /// Showing every player's spinning 3D die settling onto their rolled face(s).
    Rolling,
    /// All players with remaining steps hop forward one tile per beat simultaneously.
    Stepping,
    /// One or more moving players reached a junction and are picking a branch simultaneously.
    ChoosingBranches,
    /// Brief celebration pause after a player claims a Power Battery mid-step.
    CelebratingBattery,
    /// Showing tile-clash bumps and landed tile effects at the end of movement.
    Resolving,
    /// Board round finished; transitioning to the minigame next.
    RoundComplete,
}

/// Discrete board events for local sounds and 3D particle bursts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoardEvent {
    #[default]
    None,
    RoundStarted,
    DiceRolled,
    Stepped,
    BatteryClaimed {
        player: PeerId,
        tile: u8,
    },
    BoltsChanged {
        player: PeerId,
        tile: u8,
        delta: i32,
    },
    ItemUsed {
        user: PeerId,
        item: BoardItem,
        tile: u8,
    },
    ItemGained {
        player: PeerId,
        item: BoardItem,
        tile: u8,
    },
    Damaged {
        victim: PeerId,
        tile: u8,
        amount: u32,
    },
    KnockedOut {
        victim: PeerId,
        killer: Option<PeerId>,
        tile: u8,
        bolts_lost: u32,
    },
    TileClash {
        tile: u8,
    },
}

/// Maximum number of recent [`BoardEvent`] entries kept in [`BoardState::recent_events`] so
/// simultaneous multi-player steps and tile resolutions don't overwrite each other's feedback.
pub const MAX_RECENT_EVENTS: usize = 16;

/// Replicated board state for the current party. Spawned by the host when a party starts and
/// despawned when returning to the lobby or main menu.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BoardState {
    pub players: Vec<BoardPlayer>,
    /// Deterministic resolution order (updated from minigame placements) used when two players
    /// reach the Power Battery Station on the same step or resolve simultaneous tile effects.
    pub priority_order: Vec<PeerId>,
    /// Incremented on every interactive prompt so stale client requests are ignored.
    pub phase_seq: u32,
    pub phase: BoardPhase,
    /// Tile currently holding the Power Battery Station.
    pub battery_tile: u8,
    /// Armed EMP mines currently on the board.
    pub mines: Vec<BoardMine>,
    /// Tiles currently charged by the Island Shrine storm (landing here deals [`STORM_TILE_DAMAGE`]).
    pub hazard_tiles: Vec<u8>,
    /// Short player-facing status banner replicated to every peer.
    pub announcement: String,
    /// Monotonic counter incremented whenever a new [`BoardEvent`] is appended to
    /// [`recent_events`](Self::recent_events).
    pub event_seq: u32,
    /// Recent `(event_seq, BoardEvent)` entries in chronological order, bounded by
    /// [`MAX_RECENT_EVENTS`].
    pub recent_events: Vec<(u32, BoardEvent)>,
}

impl BoardState {
    /// Initialise a fresh board for `players`, all starting at tile `0` with [`STARTING_BOLTS`],
    /// [`MAX_HP`], and one random starter item.
    pub fn new(players: &[Player], rng: &mut impl RngExt) -> Self {
        let mut sorted: Vec<&Player> = players.iter().collect();
        sorted.sort_by_key(|player| player.number);
        let board_players: Vec<BoardPlayer> = sorted
            .iter()
            .map(|player| BoardPlayer {
                id: player.id,
                number: player.number,
                name: player.name.clone(),
                color: player.color,
                tile: 0,
                prev_tile: 0,
                batteries: 0,
                bolts: STARTING_BOLTS,
                hp: MAX_HP,
                items: vec![BoardItem::random(rng)],
                last_bolts_gained: 0,
                overclocked: false,
                used_item: false,
                locked_dice: None,
                pending_steps: 0,
                branch_choice: None,
            })
            .collect();
        let priority_order: Vec<PeerId> = board_players.iter().map(|player| player.id).collect();
        let battery_tile = BATTERY_TILES
            .choose(rng)
            .copied()
            .unwrap_or(BATTERY_TILES[0]);
        Self {
            players: board_players,
            priority_order,
            phase_seq: 1,
            phase: BoardPhase::Planning,
            battery_tile,
            mines: Vec::new(),
            hazard_tiles: Vec::new(),
            announcement: "Use an item or time your roll!".into(),
            event_seq: 1,
            recent_events: vec![(1, BoardEvent::RoundStarted)],
        }
    }

    /// Look up a player on the board by `id`.
    pub fn player(&self, id: PeerId) -> Option<&BoardPlayer> {
        self.players.iter().find(|player| player.id == id)
    }

    fn player_mut(&mut self, id: PeerId) -> Option<&mut BoardPlayer> {
        self.players.iter_mut().find(|player| player.id == id)
    }

    /// Whether every player on the board has locked in their roll for this round.
    pub fn all_rolled(&self) -> bool {
        !self.players.is_empty()
            && self
                .players
                .iter()
                .all(|player| player.locked_dice.is_some())
    }

    /// Whether any player still has steps left to move this round.
    pub fn any_moving(&self) -> bool {
        self.players.iter().any(|player| player.pending_steps > 0)
    }

    /// IDs of players currently paused at a junction waiting to pick an outgoing branch.
    pub fn players_needing_branch(&self) -> Vec<PeerId> {
        self.players
            .iter()
            .filter(|player| player.needs_branch())
            .map(|player| player.id)
            .collect()
    }

    /// The most recently recorded [`BoardEvent`], or [`BoardEvent::None`] if empty.
    pub fn last_event(&self) -> BoardEvent {
        self.recent_events
            .last()
            .map_or(BoardEvent::None, |&(_, event)| event)
    }

    /// All buffered `(event_seq, BoardEvent)` entries recorded after `seen_seq`, in order.
    ///
    /// If `seen_seq` is no longer in the buffer (e.g. a brand-new board or a peer that lagged
    /// behind by more than [`MAX_RECENT_EVENTS`]), returns the entire buffer.
    pub fn events_since(&self, seen_seq: u32) -> &[(u32, BoardEvent)] {
        if self.event_seq == seen_seq {
            return &[];
        }
        if let Some(pos) = self
            .recent_events
            .iter()
            .position(|&(seq, _)| seq == seen_seq)
        {
            return &self.recent_events[pos + 1..];
        }
        &self.recent_events
    }

    fn record_event(&mut self, event: BoardEvent) {
        self.event_seq = self.event_seq.wrapping_add(1);
        if self.recent_events.len() >= MAX_RECENT_EVENTS {
            self.recent_events.remove(0);
        }
        self.recent_events.push((self.event_seq, event));
    }

    /// Reset per-round state for a new simultaneous board round with the `present` players.
    pub fn begin_round(&mut self, present: &[PeerId]) {
        self.players.retain(|player| present.contains(&player.id));
        self.priority_order.retain(|id| present.contains(id));
        for player in &self.players {
            if !self.priority_order.contains(&player.id) {
                self.priority_order.push(player.id);
            }
        }
        for player in &mut self.players {
            player.overclocked = false;
            player.used_item = false;
            player.locked_dice = None;
            player.pending_steps = 0;
            player.branch_choice = None;
        }
        self.phase_seq = self.phase_seq.wrapping_add(1);
        self.mines.retain(|mine| present.contains(&mine.owner));
        if self.players.is_empty() {
            self.phase = BoardPhase::RoundComplete;
            self.announcement.clear();
        } else {
            self.phase = BoardPhase::Planning;
            self.announcement = "Use an item or time your roll!".into();
            self.record_event(BoardEvent::RoundStarted);
        }
    }

    /// Pick up to `count` fresh storm-charged tiles for the new round (excluding Start and the
    /// current Power Battery Station tile).
    pub fn refresh_hazards(&mut self, count: usize, rng: &mut impl RngExt) {
        self.hazard_tiles = pick_hazard_tiles(count, self.battery_tile, rng);
    }
}

fn pick_hazard_tiles(count: usize, battery_tile: u8, rng: &mut impl RngExt) -> Vec<u8> {
    if count == 0 {
        return Vec::new();
    }
    let mut pool: Vec<u8> = (1..TILE_COUNT as u8)
        .filter(|&id| id != battery_tile)
        .collect();
    let mut chosen = Vec::with_capacity(count.min(pool.len()));
    for _ in 0..count.min(pool.len()) {
        let index = rng.random_range(0..pool.len());
        chosen.push(pool.swap_remove(index));
    }
    chosen
}

/// Host only: timings and test overrides for the board game.
#[derive(Resource, Debug, Clone)]
pub struct BoardRules {
    /// Auto-roll timeout during [`BoardPhase::Planning`] for any player who has not locked in.
    pub plan_timeout: Duration,
    /// Auto-pick timeout during [`BoardPhase::ChoosingBranches`].
    pub branch_timeout: Duration,
    /// How long the simultaneous 3D dice roll animation lasts before stepping starts.
    pub roll_duration: Duration,
    /// Delay per simultaneous tile hop.
    pub step_duration: Duration,
    /// Pause while celebrating a claimed Power Battery.
    pub battery_duration: Duration,
    /// Pause after resolving tile clashes and landed tile effects.
    pub resolve_duration: Duration,
    /// Pause after the round resolves before launching the minigame.
    pub round_complete_duration: Duration,
    /// Optional fixed die value for deterministic tests (`None` = skill meter / random).
    pub fixed_roll: Option<u8>,
    /// Optional fixed item granted by [`TileKind::Item`] for deterministic tests.
    pub fixed_item: Option<BoardItem>,
    /// Number of tiles charged by the Island Shrine storm at the start of each board round.
    pub storm_tiles: usize,
}

impl Default for BoardRules {
    fn default() -> Self {
        Self {
            plan_timeout: Duration::from_secs(15),
            branch_timeout: Duration::from_secs(12),
            roll_duration: Duration::from_millis(1150),
            step_duration: Duration::from_millis(320),
            battery_duration: Duration::from_millis(1500),
            resolve_duration: Duration::from_millis(1600),
            round_complete_duration: Duration::from_millis(1000),
            fixed_roll: None,
            fixed_item: None,
            storm_tiles: DEFAULT_STORM_TILES,
        }
    }
}

impl BoardRules {
    /// Zero-delay rules so integration tests can breeze through board rounds automatically.
    pub fn instant() -> Self {
        Self {
            plan_timeout: Duration::ZERO,
            branch_timeout: Duration::ZERO,
            roll_duration: Duration::ZERO,
            step_duration: Duration::ZERO,
            battery_duration: Duration::ZERO,
            resolve_duration: Duration::ZERO,
            round_complete_duration: Duration::ZERO,
            fixed_roll: None,
            fixed_item: None,
            storm_tiles: 0,
        }
    }
}

/// Host only: timer driving the current [`BoardPhase`].
#[derive(Resource, Debug)]
struct BoardTimer(Timer);

impl BoardTimer {
    fn set(&mut self, duration: Duration) {
        self.0 = Timer::new(duration, TimerMode::Once);
    }
}

/// Command: the local player locks in their skill-based dice roll at `meter` (`0.0..=1.0`).
/// Applies immediately on the host, or sends [`BoardRequest::RollDice`] from a joiner.
#[derive(Debug, Clone, Copy)]
pub struct RollDice {
    pub meter: f32,
}

impl Default for RollDice {
    fn default() -> Self {
        Self { meter: 0.5 }
    }
}

impl RollDice {
    /// Create a roll command at normalized skill-meter position `meter` (`0.0..=1.0`).
    pub const fn new(meter: f32) -> Self {
        Self { meter }
    }
}

impl Command for RollDice {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(phase_seq) = world
            .query::<&BoardState>()
            .iter(world)
            .next()
            .map(|board| board.phase_seq)
        else {
            return;
        };
        let timing = quantize_meter(self.meter);
        if world.run_system_cached(is_host).unwrap_or(false) {
            let local = {
                let mut clients =
                    world.query_filtered::<&LocalId, (With<Client>, With<Connected>)>();
                clients.iter(world).next().map(|id| id.0)
            };
            if let Some(actor_id) = local {
                apply_roll_in_world(world, actor_id, phase_seq, timing);
            }
            return;
        }
        let mut senders = world
            .query_filtered::<&mut MessageSender<BoardRequest>, (With<Client>, With<Connected>)>();
        if let Some(mut sender) = senders.iter_mut(world).next() {
            debug!("Sending board RollDice (phase_seq={phase_seq}, timing={timing})");
            sender.send::<BoardChannel>(BoardRequest::RollDice { phase_seq, timing });
        }
    }
}

/// Command: the local player picks outgoing branch `.0` (`0` = left, `1` = right) at a junction.
#[derive(Debug, Clone, Copy)]
pub struct PickBranch(pub u8);

impl Command for PickBranch {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(phase_seq) = world
            .query::<&BoardState>()
            .iter(world)
            .next()
            .map(|board| board.phase_seq)
        else {
            return;
        };
        if world.run_system_cached(is_host).unwrap_or(false) {
            let local = {
                let mut clients =
                    world.query_filtered::<&LocalId, (With<Client>, With<Connected>)>();
                clients.iter(world).next().map(|id| id.0)
            };
            if let Some(actor_id) = local {
                apply_branch_in_world(world, actor_id, phase_seq, self.0);
            }
            return;
        }
        let mut senders = world
            .query_filtered::<&mut MessageSender<BoardRequest>, (With<Client>, With<Connected>)>();
        if let Some(mut sender) = senders.iter_mut(world).next() {
            debug!(
                "Sending board PickBranch choice={} (phase_seq={phase_seq})",
                self.0
            );
            sender.send::<BoardChannel>(BoardRequest::PickBranch {
                phase_seq,
                choice: self.0,
            });
        }
    }
}

/// Command: the local player uses the board item in `slot` (targeting `target` when required).
#[derive(Debug, Clone, Copy)]
pub struct UseItem {
    pub slot: u8,
    pub target: Option<PeerId>,
}

impl Command for UseItem {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(phase_seq) = world
            .query::<&BoardState>()
            .iter(world)
            .next()
            .map(|board| board.phase_seq)
        else {
            return;
        };
        if world.run_system_cached(is_host).unwrap_or(false) {
            let local = {
                let mut clients =
                    world.query_filtered::<&LocalId, (With<Client>, With<Connected>)>();
                clients.iter(world).next().map(|id| id.0)
            };
            if let Some(actor_id) = local {
                apply_use_item_in_world(world, actor_id, phase_seq, self.slot, self.target);
            }
            return;
        }
        let mut senders = world
            .query_filtered::<&mut MessageSender<BoardRequest>, (With<Client>, With<Connected>)>();
        if let Some(mut sender) = senders.iter_mut(world).next() {
            debug!(
                "Sending board UseItem slot={} target={:?} (phase_seq={phase_seq})",
                self.slot, self.target
            );
            sender.send::<BoardChannel>(BoardRequest::UseItem {
                phase_seq,
                slot: self.slot,
                target: self.target,
            });
        }
    }
}

/// A player's ranked position on the board (most Power Batteries first, then most Bolts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardStanding {
    /// 1 for the leader. Players tied on both batteries and bolts share a place.
    pub place: u32,
    pub player: BoardPlayer,
}

/// Rank every player on `board` by `(batteries, bolts)` descending, with joining order as display
/// tiebreaker.
pub fn board_standings(board: &BoardState) -> Vec<BoardStanding> {
    let mut players = board.players.clone();
    players.sort_by_key(|player| {
        (
            Reverse(player.batteries),
            Reverse(player.bolts),
            player.number,
        )
    });
    let scores: Vec<(u32, u32)> = players
        .iter()
        .map(|player| (player.batteries, player.bolts))
        .collect();
    players
        .into_iter()
        .map(|player| {
            let score = (player.batteries, player.bolts);
            let place = 1 + scores.iter().filter(|&&other| other > score).count() as u32;
            BoardStanding { place, player }
        })
        .collect()
}

/// Players tied for 1st place on `board` (most Batteries, tie-broken by most Bolts).
pub fn board_party_winners(board: &BoardState) -> Vec<BoardPlayer> {
    board_standings(board)
        .into_iter()
        .filter(|standing| standing.place == 1)
        .map(|standing| standing.player)
        .collect()
}

/// Host only: award bolts on `board` from a finished minigame's `result`, record them in `stats`,
/// and reorder `board.priority_order` by finish placement for the next board round.
pub fn award_minigame_bolts(
    board: &mut BoardState,
    result: &MinigameResult,
    mut stats: Option<&mut PartyStats>,
) {
    for player in &mut board.players {
        player.last_bolts_gained = 0;
    }
    let mut next_order = Vec::with_capacity(board.players.len());
    for placement in &result.placements {
        let gained = minigame_bolts_for_place(placement.place);
        if let Some(player) = board.player_mut(placement.player) {
            player.bolts += gained;
            player.last_bolts_gained = gained;
            if let Some(stats) = stats.as_deref_mut() {
                stats.record_bolts_earned(player.id, gained);
            }
            if !next_order.contains(&player.id) {
                next_order.push(player.id);
            }
            info!(
                "{} ({:?}) earns +{gained} bolts from minigame (now {} bolts, {} batteries)",
                player.name, player.id, player.bolts, player.batteries
            );
        }
    }
    let mut rest: Vec<&BoardPlayer> = board
        .players
        .iter()
        .filter(|player| !next_order.contains(&player.id))
        .collect();
    rest.sort_by_key(|player| player.number);
    for player in rest {
        next_order.push(player.id);
    }
    board.priority_order = next_order;
}

/// Registers board replication, channels, messages, and host simultaneous-round logic.
pub struct BoardPlugin;

impl Plugin for BoardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BoardRules>();
        app.component::<BoardState>().replicate();
        app.add_channel::<BoardChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ClientToServer);
        app.register_message::<BoardRequest>()
            .add_direction(NetworkDirection::ClientToServer);

        app.add_systems(
            OnEnter(SessionPhase::Board),
            enter_board_round.run_if(is_host),
        );
        app.add_systems(OnExit(SessionPhase::Board), |mut commands: Commands| {
            commands.remove_resource::<BoardTimer>();
        });
        app.add_systems(
            Update,
            (
                prune_disconnected_board_players,
                apply_board_requests,
                advance_board,
            )
                .chain()
                .run_if(is_host)
                .run_if(in_state(SessionPhase::Board)),
        );
    }
}

/// Host only: prepare `BoardState` for the start of a simultaneous board round.
fn enter_board_round(
    rules: Res<BoardRules>,
    players: Query<&Player>,
    mut board: Option<Single<&mut BoardState>>,
    mut phase: Single<&mut CurrentPhase>,
    mut commands: Commands,
) {
    let present: Vec<PeerId> = players.iter().map(|player| player.id).collect();
    if !can_start(present.len()) {
        info!(
            "Ending board party: only {} player(s) left (need {MIN_PLAYERS})",
            present.len()
        );
        phase.0 = SessionPhase::Lobby;
        return;
    }
    let Some(board) = board.as_deref_mut() else {
        error!("Entered SessionPhase::Board with no BoardState");
        phase.0 = SessionPhase::Lobby;
        return;
    };
    board.begin_round(&present);
    board.refresh_hazards(rules.storm_tiles, &mut rand::rng());
    if board.phase == BoardPhase::RoundComplete {
        commands.insert_resource(BoardTimer(Timer::new(
            rules.round_complete_duration,
            TimerMode::Once,
        )));
    } else {
        commands.insert_resource(BoardTimer(Timer::new(rules.plan_timeout, TimerMode::Once)));
    }
    info!(
        "Simultaneous board round started with {} players (Battery Station on tile {})",
        board.players.len(),
        board.battery_tile
    );
}

/// Host only: remove players who disconnected during the board round, ending the party if fewer
/// than [`MIN_PLAYERS`] remain and advancing if all remaining players are now ready.
fn prune_disconnected_board_players(
    rules: Res<BoardRules>,
    players: Query<&Player>,
    mut board: Option<Single<&mut BoardState>>,
    mut timer: Option<ResMut<BoardTimer>>,
    mut phase: Single<&mut CurrentPhase>,
) {
    let present: Vec<PeerId> = players.iter().map(|player| player.id).collect();
    if !can_start(present.len()) {
        info!("Ending board party: only {} player(s) left", present.len());
        phase.0 = SessionPhase::Lobby;
        return;
    }
    let Some(board) = board.as_deref_mut() else {
        return;
    };
    let had_departed = board.players.iter().any(|p| !present.contains(&p.id))
        || board.priority_order.iter().any(|id| !present.contains(id));
    if !had_departed {
        return;
    }

    board.players.retain(|player| present.contains(&player.id));
    board.priority_order.retain(|id| present.contains(id));
    board.mines.retain(|mine| present.contains(&mine.owner));

    let Some(timer) = timer.as_deref_mut() else {
        return;
    };
    match board.phase {
        BoardPhase::Planning if board.all_rolled() => {
            begin_rolling_phase(board, &rules, timer);
        }
        BoardPhase::ChoosingBranches if board.players_needing_branch().is_empty() => {
            board.phase = BoardPhase::Stepping;
            timer.set(Duration::ZERO);
        }
        _ => {}
    }
}

/// Host only: apply [`BoardRequest`]s sent by any present remote client if `phase_seq` matches.
fn apply_board_requests(
    rules: Res<BoardRules>,
    mut board: Option<Single<&mut BoardState>>,
    mut timer: Option<ResMut<BoardTimer>>,
    mut stats: Option<ResMut<PartyStats>>,
    mut links: Query<(&RemoteId, &mut MessageReceiver<BoardRequest>), With<ClientOf>>,
) {
    let (Some(board), Some(timer)) = (board.as_deref_mut(), timer.as_deref_mut()) else {
        return;
    };
    for (remote_id, mut receiver) in &mut links {
        for request in receiver.receive() {
            match request {
                BoardRequest::RollDice { phase_seq, timing } => {
                    try_roll(
                        board,
                        remote_id.0,
                        phase_seq,
                        timing,
                        stats.as_deref_mut(),
                        &rules,
                        timer,
                    );
                }
                BoardRequest::PickBranch { phase_seq, choice } => {
                    try_pick_branch(board, remote_id.0, phase_seq, choice, timer);
                }
                BoardRequest::UseItem {
                    phase_seq,
                    slot,
                    target,
                } => {
                    try_use_item(
                        board,
                        remote_id.0,
                        phase_seq,
                        slot,
                        target,
                        stats.as_deref_mut(),
                    );
                }
            }
        }
    }
}

fn apply_roll_in_world(world: &mut World, actor_id: PeerId, phase_seq: u32, timing: u8) {
    let Some(rules) = world.get_resource::<BoardRules>().cloned() else {
        return;
    };
    if !world.contains_resource::<BoardTimer>() {
        return;
    }
    let mut stats = world.remove_resource::<PartyStats>();
    world.resource_scope(|world, mut timer: Mut<BoardTimer>| {
        if let Ok(mut board) = world.query::<&mut BoardState>().single_mut(world) {
            try_roll(
                &mut board,
                actor_id,
                phase_seq,
                timing,
                stats.as_mut(),
                &rules,
                &mut timer,
            );
        }
    });
    if let Some(stats) = stats {
        world.insert_resource(stats);
    }
}

fn apply_branch_in_world(world: &mut World, actor_id: PeerId, phase_seq: u32, choice: u8) {
    if !world.contains_resource::<BoardTimer>() {
        return;
    }
    world.resource_scope(|world, mut timer: Mut<BoardTimer>| {
        if let Ok(mut board) = world.query::<&mut BoardState>().single_mut(world) {
            try_pick_branch(&mut board, actor_id, phase_seq, choice, &mut timer);
        }
    });
}

fn apply_use_item_in_world(
    world: &mut World,
    actor_id: PeerId,
    phase_seq: u32,
    slot: u8,
    target: Option<PeerId>,
) {
    let mut stats = world.remove_resource::<PartyStats>();
    if let Ok(mut board) = world.query::<&mut BoardState>().single_mut(world) {
        try_use_item(
            &mut board,
            actor_id,
            phase_seq,
            slot,
            target,
            stats.as_mut(),
        );
    }
    if let Some(stats) = stats {
        world.insert_resource(stats);
    }
}

fn try_roll(
    board: &mut BoardState,
    actor_id: PeerId,
    phase_seq: u32,
    timing: u8,
    stats: Option<&mut PartyStats>,
    rules: &BoardRules,
    timer: &mut BoardTimer,
) {
    if board.phase_seq != phase_seq || board.phase != BoardPhase::Planning {
        return;
    }
    let Some(player) = board.player_mut(actor_id) else {
        return;
    };
    if player.locked_dice.is_some() {
        return;
    }
    let die = rules.fixed_roll.map_or_else(
        || skill_die_value(dequantize_meter(timing)),
        |fixed| fixed.clamp(1, 6),
    );
    let dice = if player.overclocked {
        vec![die, die]
    } else {
        vec![die]
    };
    let total: u8 = dice.iter().copied().sum();
    let name = player.name.clone();
    player.locked_dice = Some(dice);
    player.pending_steps = total;
    player.overclocked = false;

    if let Some(stats) = stats {
        stats.record_dice_roll(actor_id, total);
    }
    debug!("{name} ({actor_id:?}) locked skill roll {total} (timing={timing})");

    if board.all_rolled() {
        begin_rolling_phase(board, rules, timer);
    } else {
        let ready = board
            .players
            .iter()
            .filter(|p| p.locked_dice.is_some())
            .count();
        board.announcement = format!("{name} locked in! ({ready}/{} ready)", board.players.len());
    }
}

fn begin_rolling_phase(board: &mut BoardState, rules: &BoardRules, timer: &mut BoardTimer) {
    board.phase = BoardPhase::Rolling;
    let summary: Vec<String> = board
        .players
        .iter()
        .filter_map(|p| Some(format!("{}: {}", p.name, p.locked_roll_total()?)))
        .collect();
    board.announcement = summary.join("  |  ");
    board.record_event(BoardEvent::DiceRolled);
    timer.set(rules.roll_duration);
}

/// Apply `amount` HP damage to `victim_id` on `at_tile`. If HP reaches 0, drops up to
/// [`KO_BOLT_DROP`] bolts (giving them to `killer_id` if present), respawns the victim on tile `0`
/// with [`MAX_HP`], clears their remaining movement, and returns `(true, bolts_lost)`.
fn apply_damage(
    board: &mut BoardState,
    victim_id: PeerId,
    killer_id: Option<PeerId>,
    amount: u32,
    at_tile: u8,
    stats: Option<&mut PartyStats>,
) -> (bool, u32) {
    let Some(victim) = board.player_mut(victim_id) else {
        return (false, 0);
    };
    victim.hp = victim.hp.saturating_sub(amount);
    if victim.hp > 0 {
        board.record_event(BoardEvent::Damaged {
            victim: victim_id,
            tile: at_tile,
            amount,
        });
        return (false, 0);
    }

    let lost = victim.bolts.min(KO_BOLT_DROP);
    victim.bolts -= lost;
    victim.hp = MAX_HP;
    victim.tile = 0;
    victim.prev_tile = 0;
    victim.pending_steps = 0;
    victim.branch_choice = None;
    if let Some(killer) = killer_id {
        if let Some(attacker) = board.player_mut(killer) {
            attacker.bolts += lost;
        }
        if let Some(stats) = stats {
            stats.record_board_knockout(killer, victim_id);
            if lost > 0 {
                stats.record_bolts_earned(killer, lost);
            }
        }
    }
    board.record_event(BoardEvent::KnockedOut {
        victim: victim_id,
        killer: killer_id,
        tile: at_tile,
        bolts_lost: lost,
    });
    (true, lost)
}

fn try_use_item(
    board: &mut BoardState,
    actor_id: PeerId,
    phase_seq: u32,
    slot: u8,
    target: Option<PeerId>,
    mut stats: Option<&mut PartyStats>,
) {
    if board.phase_seq != phase_seq || board.phase != BoardPhase::Planning {
        return;
    }
    let Some(actor) = board.player(actor_id) else {
        return;
    };
    if actor.used_item || actor.locked_dice.is_some() {
        return;
    }
    let actor_name = actor.name.clone();
    let actor_tile = actor.tile;
    let Some(&item) = actor.items.get(usize::from(slot)) else {
        return;
    };

    enum ResolvedItem {
        OverclockDice,
        ShockGlove(PeerId),
        BoltMagnet(PeerId),
        WarpLink(PeerId),
        EmpMine,
        StationWarp,
    }

    let resolve_rival = || {
        let rivals: Vec<PeerId> = board
            .players
            .iter()
            .filter(|player| player.id != actor_id)
            .map(|player| player.id)
            .collect();
        match target {
            Some(id) if rivals.contains(&id) => Some(id),
            None if rivals.len() == 1 => Some(rivals[0]),
            _ => None,
        }
    };

    let resolved = match item {
        BoardItem::OverclockDice => ResolvedItem::OverclockDice,
        BoardItem::ShockGlove => {
            let Some(rival_id) = resolve_rival() else {
                return;
            };
            ResolvedItem::ShockGlove(rival_id)
        }
        BoardItem::BoltMagnet => {
            let Some(rival_id) = resolve_rival() else {
                return;
            };
            ResolvedItem::BoltMagnet(rival_id)
        }
        BoardItem::WarpLink => {
            let Some(rival_id) = resolve_rival() else {
                return;
            };
            ResolvedItem::WarpLink(rival_id)
        }
        BoardItem::EmpMine => ResolvedItem::EmpMine,
        BoardItem::StationWarp => ResolvedItem::StationWarp,
    };

    let resolved_target = match resolved {
        ResolvedItem::ShockGlove(id)
        | ResolvedItem::BoltMagnet(id)
        | ResolvedItem::WarpLink(id) => Some(id),
        ResolvedItem::OverclockDice | ResolvedItem::EmpMine | ResolvedItem::StationWarp => None,
    };

    if let Some(player) = board.player_mut(actor_id) {
        player.items.remove(usize::from(slot));
        player.used_item = true;
    }
    if let Some(stats) = stats.as_deref_mut() {
        stats.record_item_used(actor_id);
    }

    match resolved {
        ResolvedItem::OverclockDice => {
            if let Some(player) = board.player_mut(actor_id) {
                player.overclocked = true;
            }
            board.announcement = format!("{actor_name} activated Overclock (2x Roll)!");
            board.record_event(BoardEvent::ItemUsed {
                user: actor_id,
                item,
                tile: actor_tile,
            });
        }
        ResolvedItem::ShockGlove(rival_id) => {
            let (rival_name, rival_tile) = board
                .player(rival_id)
                .map_or_else(|| (String::new(), 0), |p| (p.name.clone(), p.tile));
            let (ko, stolen) = apply_damage(
                board,
                rival_id,
                Some(actor_id),
                SHOCK_PUNCH_DAMAGE,
                rival_tile,
                stats,
            );
            board.announcement = if ko {
                format!("{actor_name} KO'd {rival_name}! (+{stolen} Bolts)")
            } else {
                format!("{actor_name} shocked {rival_name} for {SHOCK_PUNCH_DAMAGE} HP!")
            };
        }
        ResolvedItem::BoltMagnet(rival_id) => {
            let (rival_name, rival_tile, stolen) = board.player_mut(rival_id).map_or_else(
                || (String::new(), 0, 0),
                |rival| {
                    let stolen = rival.bolts.min(MAGNET_STEAL_BOLTS);
                    rival.bolts -= stolen;
                    (rival.name.clone(), rival.tile, stolen)
                },
            );
            if let Some(player) = board.player_mut(actor_id) {
                player.bolts += stolen;
            }
            if stolen > 0
                && let Some(stats) = stats
            {
                stats.record_bolts_earned(actor_id, stolen);
            }
            board.announcement = format!("{actor_name} stole {stolen} Bolts from {rival_name}!");
            board.record_event(BoardEvent::ItemUsed {
                user: actor_id,
                item,
                tile: rival_tile,
            });
        }
        ResolvedItem::WarpLink(rival_id) => {
            let (rival_name, rival_tile) = board
                .player(rival_id)
                .map_or_else(|| (String::new(), 0), |p| (p.name.clone(), p.tile));
            if let Some(player) = board.player_mut(actor_id) {
                player.prev_tile = actor_tile;
                player.tile = rival_tile;
            }
            if let Some(rival) = board.player_mut(rival_id) {
                rival.prev_tile = rival_tile;
                rival.tile = actor_tile;
            }
            board.announcement = format!("{actor_name} swapped tiles with {rival_name}!");
            board.record_event(BoardEvent::ItemUsed {
                user: actor_id,
                item,
                tile: rival_tile,
            });
        }
        ResolvedItem::EmpMine => {
            board.mines.retain(|mine| mine.tile != actor_tile);
            board.mines.push(BoardMine {
                tile: actor_tile,
                owner: actor_id,
            });
            board.announcement = format!("{actor_name} planted an EMP Mine!");
            board.record_event(BoardEvent::ItemUsed {
                user: actor_id,
                item,
                tile: actor_tile,
            });
        }
        ResolvedItem::StationWarp => {
            let dest = tile_before(board.battery_tile);
            if let Some(player) = board.player_mut(actor_id) {
                player.prev_tile = actor_tile;
                player.tile = dest;
            }
            board.announcement = format!("{actor_name} warped near the Battery Station!");
            board.record_event(BoardEvent::ItemUsed {
                user: actor_id,
                item,
                tile: dest,
            });
        }
    }

    debug!("{actor_name} ({actor_id:?}) used {item:?} (target={resolved_target:?})");
}

fn try_pick_branch(
    board: &mut BoardState,
    actor_id: PeerId,
    phase_seq: u32,
    choice: u8,
    timer: &mut BoardTimer,
) {
    if board.phase_seq != phase_seq || board.phase != BoardPhase::ChoosingBranches {
        return;
    }
    let Some(player) = board.player_mut(actor_id) else {
        return;
    };
    if !player.needs_branch() {
        return;
    }
    let outgoing = tile(player.tile).next;
    if usize::from(choice) >= outgoing.len() {
        return;
    }
    player.branch_choice = Some(choice);

    if board.players_needing_branch().is_empty() {
        board.phase = BoardPhase::Stepping;
        timer.set(Duration::ZERO);
    }
}

/// Host only: tick [`BoardTimer`] and advance the simultaneous board state machine by at most one
/// transition per frame.
fn advance_board(
    time: Res<Time>,
    rules: Res<BoardRules>,
    mut board: Option<Single<&mut BoardState>>,
    mut timer: Option<ResMut<BoardTimer>>,
    mut stats: Option<ResMut<PartyStats>>,
    mut phase: Single<&mut CurrentPhase>,
) {
    let (Some(board), Some(timer)) = (board.as_deref_mut(), timer.as_deref_mut()) else {
        return;
    };
    if !timer.0.tick(time.delta()).is_finished() {
        return;
    }
    let mut rng = rand::rng();
    match board.phase {
        BoardPhase::Planning => {
            // Auto-roll any player who did not lock in before plan_timeout.
            for player in &mut board.players {
                if player.locked_dice.is_none() {
                    let die = rules
                        .fixed_roll
                        .map_or_else(|| rng.random_range(1..=6), |fixed| fixed.clamp(1, 6));
                    let dice = if player.overclocked {
                        vec![die, die]
                    } else {
                        vec![die]
                    };
                    let total: u8 = dice.iter().copied().sum();
                    player.locked_dice = Some(dice);
                    player.pending_steps = total;
                    player.overclocked = false;
                    if let Some(stats) = stats.as_deref_mut() {
                        stats.record_dice_roll(player.id, total);
                    }
                }
            }
            begin_rolling_phase(board, &rules, timer);
        }
        BoardPhase::Rolling | BoardPhase::CelebratingBattery => {
            board.phase = BoardPhase::Stepping;
            timer.set(rules.step_duration);
        }
        BoardPhase::Stepping => {
            if !board.any_moving() {
                resolve_end_of_movement(board, stats.as_deref_mut(), &rules, timer, &mut rng);
                return;
            }
            if !board.players_needing_branch().is_empty() {
                board.phase_seq = board.phase_seq.wrapping_add(1);
                board.phase = BoardPhase::ChoosingBranches;
                board.announcement = "Choose your path!".into();
                timer.set(rules.branch_timeout);
                return;
            }
            step_all_moving_players(board, stats.as_deref_mut(), &rules, timer, &mut rng);
        }
        BoardPhase::ChoosingBranches => {
            for player in &mut board.players {
                if player.needs_branch() {
                    player.branch_choice = Some(0);
                }
            }
            board.phase = BoardPhase::Stepping;
            timer.set(Duration::ZERO);
        }
        BoardPhase::Resolving => {
            board.phase = BoardPhase::RoundComplete;
            board.announcement = "Minigame time!".into();
            timer.set(rules.round_complete_duration);
        }
        BoardPhase::RoundComplete => {
            info!("Board round finished: moving to NextRound");
            phase.0 = SessionPhase::NextRound;
        }
    }
}

fn step_all_moving_players(
    board: &mut BoardState,
    mut stats: Option<&mut PartyStats>,
    rules: &BoardRules,
    timer: &mut BoardTimer,
    rng: &mut impl RngExt,
) {
    let order = board.priority_order.clone();
    let mut claimed_battery = false;
    let mut special_event = false;

    for actor_id in order {
        let Some((from, choice, name)) = board
            .player(actor_id)
            .and_then(|p| (p.pending_steps > 0).then(|| (p.tile, p.branch_choice, p.name.clone())))
        else {
            continue;
        };

        let outgoing = tile(from).next;
        let next_tile = if outgoing.len() > 1 {
            let idx = usize::from(choice.unwrap_or(0)).min(outgoing.len() - 1);
            outgoing[idx]
        } else {
            outgoing[0]
        };

        if let Some(player) = board.player_mut(actor_id) {
            player.prev_tile = from;
            player.tile = next_tile;
            player.pending_steps = player.pending_steps.saturating_sub(1);
            player.branch_choice = None;
        }

        // Check armed rival EMP mines on the tile we just stepped onto.
        if let Some(mine_index) = board
            .mines
            .iter()
            .position(|mine| mine.tile == next_tile && mine.owner != actor_id)
        {
            let mine = board.mines.remove(mine_index);
            let owner_name = board
                .player(mine.owner)
                .map_or_else(|| "a rival".into(), |p| p.name.clone());
            let (ko, stolen) = apply_damage(
                board,
                actor_id,
                Some(mine.owner),
                EMP_MINE_DAMAGE,
                next_tile,
                stats.as_deref_mut(),
            );
            special_event = true;
            board.announcement = if ko {
                format!("{name} hit {owner_name}'s EMP Mine and was KO'd! (-{stolen} Bolts)")
            } else {
                format!("{name} hit {owner_name}'s EMP Mine! (-{EMP_MINE_DAMAGE} HP)")
            };
            continue;
        }

        let can_claim_battery = board
            .player(actor_id)
            .is_some_and(|p| next_tile == board.battery_tile && p.bolts >= BATTERY_COST);

        if can_claim_battery {
            if let Some(player) = board.player_mut(actor_id) {
                player.bolts -= BATTERY_COST;
                player.batteries += 1;
                let total_batteries = player.batteries;
                info!(
                    "{name} ({actor_id:?}) claimed Power Battery #{total_batteries} on tile {next_tile}"
                );
            }
            if let Some(stats) = stats.as_deref_mut() {
                stats.record_battery(actor_id);
            }
            let old_station = board.battery_tile;
            board.battery_tile = next_battery_tile(old_station, rng);
            let new_station = board.battery_tile;
            board.hazard_tiles.retain(|&id| id != new_station);
            board.announcement = format!("{name} claimed a Power Battery!");
            board.record_event(BoardEvent::BatteryClaimed {
                player: actor_id,
                tile: next_tile,
            });
            claimed_battery = true;
            special_event = true;
        }
    }

    if claimed_battery {
        board.phase = BoardPhase::CelebratingBattery;
        timer.set(rules.battery_duration);
    } else {
        if !special_event {
            board.record_event(BoardEvent::Stepped);
        }
        board.phase = BoardPhase::Stepping;
        timer.set(rules.step_duration);
    }
}

fn next_battery_tile(current: u8, rng: &mut impl RngExt) -> u8 {
    let candidates: Vec<u8> = BATTERY_TILES
        .iter()
        .copied()
        .filter(|&id| id != current)
        .collect();
    candidates.choose(rng).copied().unwrap_or(current)
}

fn resolve_end_of_movement(
    board: &mut BoardState,
    mut stats: Option<&mut PartyStats>,
    rules: &BoardRules,
    timer: &mut BoardTimer,
    rng: &mut impl RngExt,
) {
    let order = board.priority_order.clone();
    let mut notes: Vec<String> = Vec::new();
    let mut ko_by_clash: HashSet<PeerId> = HashSet::new();

    // 1. Tile-clash bumps: any non-Start tile with 2+ rivals deals BUMP_CLASH_DAMAGE to each.
    let mut tile_counts = [0usize; TILE_COUNT];
    for player in &board.players {
        tile_counts[usize::from(player.tile) % TILE_COUNT] += 1;
    }
    let clash_tiles: Vec<u8> = (1..TILE_COUNT as u8)
        .filter(|&id| tile_counts[usize::from(id)] >= 2)
        .collect();
    for &clash_tile in &clash_tiles {
        let victims: Vec<(PeerId, String)> = order
            .iter()
            .filter_map(|&id| {
                let p = board.player(id)?;
                (p.tile == clash_tile).then(|| (id, p.name.clone()))
            })
            .collect();
        let mut any_ko = false;
        for (victim_id, victim_name) in &victims {
            let (ko, lost) = apply_damage(
                board,
                *victim_id,
                None,
                BUMP_CLASH_DAMAGE,
                clash_tile,
                stats.as_deref_mut(),
            );
            if ko {
                any_ko = true;
                ko_by_clash.insert(*victim_id);
                notes.push(format!("{victim_name} KO'd in clash (-{lost}B)"));
            }
        }
        if !any_ko {
            board.record_event(BoardEvent::TileClash { tile: clash_tile });
            notes.push(format!("Tile clash! (-{BUMP_CLASH_DAMAGE} HP)"));
        }
    }

    // 2. Resolve each surviving player's landed tile effect in priority order.
    for actor_id in order {
        if ko_by_clash.contains(&actor_id) {
            continue;
        }
        if let Some(note) = resolve_player_tile(board, actor_id, stats.as_deref_mut(), rules, rng) {
            notes.push(note);
        }
    }

    board.announcement = if notes.is_empty() {
        "Everyone landed safely.".into()
    } else {
        notes.truncate(2);
        notes.join("  |  ")
    };
    board.phase = BoardPhase::Resolving;
    timer.set(rules.resolve_duration);
}

fn resolve_player_tile(
    board: &mut BoardState,
    actor_id: PeerId,
    mut stats: Option<&mut PartyStats>,
    rules: &BoardRules,
    rng: &mut impl RngExt,
) -> Option<String> {
    let player = board.player(actor_id)?;
    let landed = player.tile;
    let name = player.name.clone();

    if let Some(index) = board.hazard_tiles.iter().position(|&id| id == landed) {
        board.hazard_tiles.remove(index);
        let (ko, lost) = apply_damage(board, actor_id, None, STORM_TILE_DAMAGE, landed, stats);
        return Some(if ko {
            format!("Storm KO'd {name}! (-{lost}B)")
        } else {
            format!("Storm hit {name}! (-{STORM_TILE_DAMAGE} HP)")
        });
    }

    let kind = tile(landed).kind;
    let mut delta: i32 = 0;
    let note = match kind {
        TileKind::Start => {
            if let Some(player) = board.player_mut(actor_id) {
                player.bolts += START_TILE_BOLTS;
                player.hp = (player.hp + START_TILE_HEAL).min(MAX_HP);
            }
            if let Some(stats) = stats.as_deref_mut() {
                stats.record_bolts_earned(actor_id, START_TILE_BOLTS);
            }
            delta = START_TILE_BOLTS as i32;
            Some(format!(
                "{name}: +{START_TILE_BOLTS}B & +{START_TILE_HEAL} HP"
            ))
        }
        TileKind::Neutral => None,
        TileKind::BonusBolts => {
            if let Some(player) = board.player_mut(actor_id) {
                player.bolts += BONUS_TILE_BOLTS;
            }
            if let Some(stats) = stats.as_deref_mut() {
                stats.record_bolts_earned(actor_id, BONUS_TILE_BOLTS);
            }
            delta = BONUS_TILE_BOLTS as i32;
            Some(format!("{name}: +{BONUS_TILE_BOLTS} Bolts"))
        }
        TileKind::LoseBolts => {
            if let Some(player) = board.player_mut(actor_id) {
                let lost = player.bolts.min(LOSE_TILE_BOLTS);
                player.bolts -= lost;
                delta = -(lost as i32);
            }
            Some(format!("{name}: -{LOSE_TILE_BOLTS} Bolts"))
        }
        TileKind::Item => {
            let has_room = board
                .player(actor_id)
                .is_some_and(|player| player.items.len() < MAX_ITEMS);
            if has_room {
                let item = rules.fixed_item.unwrap_or_else(|| BoardItem::random(rng));
                if let Some(player) = board.player_mut(actor_id) {
                    player.items.push(item);
                }
                board.record_event(BoardEvent::ItemGained {
                    player: actor_id,
                    item,
                    tile: landed,
                });
                Some(format!("{name} got {}", item.name()))
            } else {
                if let Some(player) = board.player_mut(actor_id) {
                    player.bolts += FULL_BAG_BOLTS;
                }
                if let Some(stats) = stats.as_deref_mut() {
                    stats.record_bolts_earned(actor_id, FULL_BAG_BOLTS);
                }
                delta = FULL_BAG_BOLTS as i32;
                Some(format!("{name} bag full: +{FULL_BAG_BOLTS}B"))
            }
        }
        TileKind::Damage => {
            let (ko, lost) = apply_damage(board, actor_id, None, DAMAGE_TILE_HP, landed, stats);
            Some(if ko {
                format!("{name} KO'd by hazard (-{lost}B)")
            } else {
                format!("{name} took {DAMAGE_TILE_HP} HP")
            })
        }
        TileKind::Mystery => {
            let (mystery_delta, mystery_note) =
                apply_mystery_tile(board, actor_id, &name, stats, rng);
            delta = mystery_delta;
            Some(mystery_note)
        }
    };

    if delta != 0 {
        board.record_event(BoardEvent::BoltsChanged {
            player: actor_id,
            tile: landed,
            delta,
        });
    }
    note
}

fn apply_mystery_tile(
    board: &mut BoardState,
    actor_id: PeerId,
    name: &str,
    mut stats: Option<&mut PartyStats>,
    rng: &mut impl RngExt,
) -> (i32, String) {
    match rng.random_range(0..4u8) {
        0 => {
            const JACKPOT: u32 = 6;
            if let Some(player) = board.player_mut(actor_id) {
                player.bolts += JACKPOT;
            }
            if let Some(stats) = stats.as_deref_mut() {
                stats.record_bolts_earned(actor_id, JACKPOT);
            }
            (JACKPOT as i32, format!("Jackpot! {name} +{JACKPOT}B"))
        }
        1 => {
            const PICKPOCKET: u32 = 4;
            let lost = board.player_mut(actor_id).map_or(0, |player| {
                let lost = player.bolts.min(PICKPOCKET);
                player.bolts -= lost;
                lost
            });
            (-(lost as i32), format!("Trap! {name} -{lost}B"))
        }
        2 => {
            const RAIN: u32 = 3;
            for player in &mut board.players {
                player.bolts += RAIN;
                if let Some(stats) = stats.as_deref_mut() {
                    stats.record_bolts_earned(player.id, RAIN);
                }
            }
            (RAIN as i32, format!("Bolt Rain! All +{RAIN}B"))
        }
        _ => {
            const HEIST: u32 = 3;
            let victim = board
                .players
                .iter()
                .filter(|player| player.id != actor_id && player.bolts > 0)
                .max_by_key(|player| (player.bolts, Reverse(player.number)))
                .map(|player| (player.id, player.name.clone()));
            if let Some((victim_id, victim_name)) = victim {
                let stolen = board.player_mut(victim_id).map_or(0, |victim| {
                    let stolen = victim.bolts.min(HEIST);
                    victim.bolts -= stolen;
                    stolen
                });
                if let Some(player) = board.player_mut(actor_id) {
                    player.bolts += stolen;
                }
                if let Some(stats) = stats.as_deref_mut() {
                    stats.record_bolts_earned(actor_id, stolen);
                }
                (
                    stolen as i32,
                    format!("{name} stole {stolen}B from {victim_name}"),
                )
            } else {
                const CONSOLATION: u32 = 3;
                if let Some(player) = board.player_mut(actor_id) {
                    player.bolts += CONSOLATION;
                }
                if let Some(stats) = stats {
                    stats.record_bolts_earned(actor_id, CONSOLATION);
                }
                (
                    CONSOLATION as i32,
                    format!("Mystery! {name} +{CONSOLATION}B"),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{
        BATTERY_COST, BUMP_CLASH_DAMAGE, BoardItem, BoardMine, BoardPhase, BoardRules, BoardState,
        BoardTimer, DAMAGE_TILE_HP, EMP_MINE_DAMAGE, FULL_BAG_BOLTS, KO_BOLT_DROP,
        MAGNET_STEAL_BOLTS, MAX_HP, MAX_ITEMS, SHOCK_PUNCH_DAMAGE, STARTING_BOLTS,
        STORM_TILE_DAMAGE, award_minigame_bolts, board_party_winners, board_standings,
        dequantize_meter, minigame_bolts_for_place, quantize_meter, resolve_end_of_movement,
        skill_die_value, step_all_moving_players, try_roll, try_use_item,
    };
    use crate::minigames::outcome::{MinigameResult, Placement};
    use crate::party::board::layout::tile_before;
    use crate::players::Player;

    fn player(number: u32, name: &str) -> Player {
        Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: name.into(),
            color: (number - 1) as u8,
        }
    }

    #[test]
    fn skill_die_meter_is_symmetric_and_peaks_at_center() {
        assert_eq!(skill_die_value(0.5), 6);
        assert_eq!(skill_die_value(0.45), 6);
        assert_eq!(skill_die_value(0.55), 6);
        assert_eq!(skill_die_value(0.40), 5);
        assert_eq!(skill_die_value(0.60), 5);
        assert_eq!(skill_die_value(0.30), 4);
        assert_eq!(skill_die_value(0.70), 4);
        assert_eq!(skill_die_value(0.20), 3);
        assert_eq!(skill_die_value(0.80), 3);
        assert_eq!(skill_die_value(0.10), 2);
        assert_eq!(skill_die_value(0.90), 2);
        assert_eq!(skill_die_value(0.0), 1);
        assert_eq!(skill_die_value(1.0), 1);
        assert_eq!(skill_die_value(dequantize_meter(quantize_meter(0.5))), 6);
        assert_eq!(skill_die_value(dequantize_meter(quantize_meter(0.0))), 1);
    }

    #[test]
    fn board_standings_rank_batteries_then_bolts_and_share_ties() {
        let mut rng = rand::rng();
        let mut board = BoardState::new(
            &[player(1, "Ada"), player(2, "Bo"), player(3, "Cy")],
            &mut rng,
        );
        board.players[0].batteries = 1;
        board.players[0].bolts = 5;
        board.players[1].batteries = 0;
        board.players[1].bolts = 40;
        board.players[2].batteries = 1;
        board.players[2].bolts = 5;

        let ranked = board_standings(&board);
        assert_eq!(ranked[0].place, 1);
        assert_eq!(ranked[0].player.name, "Ada");
        assert_eq!(ranked[1].place, 1);
        assert_eq!(ranked[1].player.name, "Cy");
        assert_eq!(ranked[2].place, 3);
        assert_eq!(ranked[2].player.name, "Bo");

        let winners: Vec<String> = board_party_winners(&board)
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(winners, ["Ada", "Cy"]);
    }

    #[test]
    fn award_minigame_bolts_rewards_placements_and_reorders_priority() {
        let mut rng = rand::rng();
        let (ada, bo, cy) = (player(1, "Ada"), player(2, "Bo"), player(3, "Cy"));
        let mut board = BoardState::new(&[ada.clone(), bo.clone(), cy.clone()], &mut rng);
        let result = MinigameResult {
            placements: vec![
                Placement::new(&cy, 1),
                Placement::new(&ada, 2),
                Placement::new(&bo, 3),
            ],
            summary: String::new(),
        };

        award_minigame_bolts(&mut board, &result, None);
        assert_eq!(
            board.player(cy.id).unwrap().bolts,
            STARTING_BOLTS + minigame_bolts_for_place(1)
        );
        assert_eq!(
            board.player(ada.id).unwrap().bolts,
            STARTING_BOLTS + minigame_bolts_for_place(2)
        );
        assert_eq!(
            board.player(bo.id).unwrap().bolts,
            STARTING_BOLTS + minigame_bolts_for_place(3)
        );
        assert_eq!(board.priority_order, [cy.id, ada.id, bo.id]);
    }

    #[test]
    fn simultaneous_rolls_enter_rolling_once_everyone_locks_in() {
        let mut rng = rand::rng();
        let (ada, bo) = (player(1, "Ada"), player(2, "Bo"));
        let mut board = BoardState::new(&[ada.clone(), bo.clone()], &mut rng);
        let rules = BoardRules::instant();
        let mut timer = BoardTimer(bevy::time::Timer::default());
        let seq = board.phase_seq;

        try_roll(
            &mut board,
            ada.id,
            seq,
            quantize_meter(0.5),
            None,
            &rules,
            &mut timer,
        );
        assert_eq!(board.phase, BoardPhase::Planning);
        assert_eq!(board.player(ada.id).unwrap().locked_roll_total(), Some(6));

        try_roll(
            &mut board,
            bo.id,
            seq,
            quantize_meter(0.0),
            None,
            &rules,
            &mut timer,
        );
        assert_eq!(board.phase, BoardPhase::Rolling);
        assert_eq!(board.player(bo.id).unwrap().locked_roll_total(), Some(1));
    }

    #[test]
    fn stepping_onto_battery_station_claims_battery_and_relocates() {
        let mut rng = rand::rng();
        let (ada, bo) = (player(1, "Ada"), player(2, "Bo"));
        let mut board = BoardState::new(&[ada.clone(), bo], &mut rng);
        board.battery_tile = 5;
        board.players[0].tile = 4;
        board.players[0].bolts = BATTERY_COST + 3;
        board.players[0].pending_steps = 2;

        let rules = BoardRules::instant();
        let mut timer = BoardTimer(bevy::time::Timer::default());
        step_all_moving_players(&mut board, None, &rules, &mut timer, &mut rng);

        let ada_state = board.player(ada.id).unwrap();
        assert_eq!(ada_state.tile, 5);
        assert_eq!(ada_state.batteries, 1);
        assert_eq!(ada_state.bolts, 3);
        assert_eq!(ada_state.pending_steps, 1);
        assert_ne!(board.battery_tile, 5);
        assert_eq!(board.phase, BoardPhase::CelebratingBattery);
    }

    #[test]
    fn items_apply_effects_in_planning_and_knockouts_steal_bolts() {
        let mut rng = rand::rng();
        let (ada, bo) = (player(1, "Ada"), player(2, "Bo"));
        let mut board = BoardState::new(&[ada.clone(), bo.clone()], &mut rng);

        // Shock Glove zaps Bo (15 HP), then a second zap KOs Bo, steals bolts, respawns at 0.
        board.players[0].items = vec![BoardItem::ShockGlove, BoardItem::ShockGlove];
        board.players[1].tile = 9;
        board.players[1].bolts = 10;
        let seq = board.phase_seq;
        try_use_item(&mut board, ada.id, seq, 0, Some(bo.id), None);
        assert_eq!(board.player(bo.id).unwrap().hp, MAX_HP - SHOCK_PUNCH_DAMAGE);
        assert_eq!(board.phase, BoardPhase::Planning);

        board.players[0].used_item = false;
        try_use_item(&mut board, ada.id, seq, 0, Some(bo.id), None);
        let bo_after = board.player(bo.id).unwrap();
        assert_eq!(bo_after.hp, MAX_HP);
        assert_eq!(bo_after.tile, 0);
        assert_eq!(bo_after.bolts, 10 - KO_BOLT_DROP);
        assert_eq!(
            board.player(ada.id).unwrap().bolts,
            STARTING_BOLTS + KO_BOLT_DROP
        );

        // Bolt Magnet steals up to MAGNET_STEAL_BOLTS.
        board.players[0].used_item = false;
        board.players[0].items = vec![BoardItem::BoltMagnet];
        board.players[1].bolts = 10;
        let ada_bolts_before = board.players[0].bolts;
        try_use_item(&mut board, ada.id, seq, 0, Some(bo.id), None);
        assert_eq!(
            board.player(ada.id).unwrap().bolts,
            ada_bolts_before + MAGNET_STEAL_BOLTS
        );
        assert_eq!(board.player(bo.id).unwrap().bolts, 10 - MAGNET_STEAL_BOLTS);

        // Warp Link swaps tiles.
        board.players[0].used_item = false;
        board.players[0].tile = 2;
        board.players[1].tile = 11;
        board.players[0].items = vec![BoardItem::WarpLink];
        try_use_item(&mut board, ada.id, seq, 0, Some(bo.id), None);
        assert_eq!(board.player(ada.id).unwrap().tile, 11);
        assert_eq!(board.player(bo.id).unwrap().tile, 2);

        // Station Warp moves right behind battery_tile.
        board.players[0].used_item = false;
        board.battery_tile = 9;
        board.players[0].items = vec![BoardItem::StationWarp];
        try_use_item(&mut board, ada.id, seq, 0, None, None);
        assert_eq!(board.player(ada.id).unwrap().tile, tile_before(9));

        // Overclock Dice doubles the next skill roll.
        board.players[0].used_item = false;
        board.players[0].items = vec![BoardItem::OverclockDice];
        try_use_item(&mut board, ada.id, seq, 0, None, None);
        assert!(board.player(ada.id).unwrap().overclocked);
    }

    #[test]
    fn mines_tile_clashes_damage_and_item_tiles_work() {
        let mut rng = rand::rng();
        let (ada, bo) = (player(1, "Ada"), player(2, "Bo"));
        let mut board = BoardState::new(&[ada.clone(), bo.clone()], &mut rng);
        let rules = BoardRules {
            fixed_item: Some(BoardItem::EmpMine),
            ..BoardRules::instant()
        };
        let mut timer = BoardTimer(bevy::time::Timer::default());

        // Own mine on tile 1 does not hurt Ada; rival Bo stepping on it takes EMP_MINE_DAMAGE.
        board.mines.push(BoardMine {
            tile: 1,
            owner: ada.id,
        });
        board.players[0].pending_steps = 1;
        board.players[1].pending_steps = 1;
        step_all_moving_players(&mut board, None, &rules, &mut timer, &mut rng);
        assert_eq!(board.player(ada.id).unwrap().hp, MAX_HP);
        assert_eq!(board.player(bo.id).unwrap().hp, MAX_HP - EMP_MINE_DAMAGE);
        assert!(board.mines.is_empty());

        // Tile clash: both Ada and Bo end movement on non-Start tile 8 -> both take BUMP_CLASH_DAMAGE.
        board.players[0].tile = 8;
        board.players[0].hp = MAX_HP;
        board.players[1].tile = 8;
        board.players[1].hp = MAX_HP;
        resolve_end_of_movement(&mut board, None, &rules, &mut timer, &mut rng);
        assert_eq!(board.player(ada.id).unwrap().hp, MAX_HP - BUMP_CLASH_DAMAGE);
        assert_eq!(board.player(bo.id).unwrap().hp, MAX_HP - BUMP_CLASH_DAMAGE);

        // Damage tile (tile 4) deals DAMAGE_TILE_HP; Item tile (tile 2) grants item then FULL_BAG_BOLTS.
        board.players[0].tile = 4;
        board.players[0].hp = MAX_HP;
        board.players[1].tile = 2;
        board.players[1].items.clear();
        resolve_end_of_movement(&mut board, None, &rules, &mut timer, &mut rng);
        assert_eq!(board.player(ada.id).unwrap().hp, MAX_HP - DAMAGE_TILE_HP);
        assert_eq!(board.player(bo.id).unwrap().items, [BoardItem::EmpMine]);

        board.players[1].items = vec![BoardItem::EmpMine; MAX_ITEMS];
        let bolts_before = board.players[1].bolts;
        board.players[0].tile = 8; // Neutral
        resolve_end_of_movement(&mut board, None, &rules, &mut timer, &mut rng);
        assert_eq!(
            board.player(bo.id).unwrap().bolts,
            bolts_before + FULL_BAG_BOLTS
        );

        // Storm-charged tile deals STORM_TILE_DAMAGE and clears its charge.
        board.players[1].tile = 16;
        board.players[1].hp = STORM_TILE_DAMAGE;
        board.hazard_tiles = vec![16];
        resolve_end_of_movement(&mut board, None, &rules, &mut timer, &mut rng);
        assert!(board.hazard_tiles.is_empty());
        assert_eq!(board.player(bo.id).unwrap().tile, 0);
        assert_eq!(board.player(bo.id).unwrap().hp, MAX_HP);
    }

    #[test]
    fn simultaneous_board_events_are_preserved_in_order() {
        use super::BoardEvent;
        use rand::SeedableRng;
        use rand::rngs::StdRng;

        let mut rng = StdRng::seed_from_u64(42);
        let ada = player(1, "Ada");
        let bo = player(2, "Bo");
        let mut board = BoardState::new(&[ada.clone(), bo.clone()], &mut rng);
        let seen = board.event_seq;

        board.record_event(BoardEvent::BoltsChanged {
            player: ada.id,
            tile: 1,
            delta: 3,
        });
        board.record_event(BoardEvent::Damaged {
            victim: bo.id,
            tile: 4,
            amount: 2,
        });

        let pending = board.events_since(seen);
        assert_eq!(pending.len(), 2);
        assert!(matches!(pending[0].1, BoardEvent::BoltsChanged { .. }));
        assert!(matches!(pending[1].1, BoardEvent::Damaged { .. }));
        assert!(board.events_since(board.event_seq).is_empty());

        // A stale sequence from an earlier party still replays a fresh board's events.
        let fresh = BoardState::new(&[ada, bo], &mut rng);
        assert_eq!(fresh.events_since(99), &[(1, BoardEvent::RoundStarted)]);
    }

    #[test]
    fn host_board_commands_do_not_panic_when_board_resources_are_absent() {
        let mut world = bevy::prelude::World::new();
        super::apply_roll_in_world(&mut world, PeerId::Netcode(1), 1, 128);
        super::apply_branch_in_world(&mut world, PeerId::Netcode(1), 1, 0);
    }
}
