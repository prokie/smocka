//! UDP LAN discovery so players on the same local network (or same machine) see hosted games in
//! the main menu and can join directly over UDP without using the relay.
//!
//! Disabled by default ([`LanDiscoveryConfig::disabled`]) so headless tests never bind port
//! [`LAN_DISCOVERY_PORT`] or broadcast onto the LAN; `main.rs` enables it for the real game, and
//! tests use [`LanDiscoveryConfig::loopback_host`] / [`LanDiscoveryConfig::loopback_client`].

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use lightyear::prelude::LocalAddr;
use lightyear::prelude::server::ServerUdpIo;

use super::{Hosting, SoloServer};
use crate::app_state::AppState;
use crate::config::network::{LAN_DISCOVERY_PORT, PROTOCOL_ID};
use crate::players::Player;
use crate::profile::{LocalProfile, clean_name};
use crate::session::SessionPhase;

const PROBE_MAGIC: [u8; 4] = *b"SMKQ";
const ANNOUNCE_MAGIC: [u8; 4] = *b"SMKL";
const PROBE_LEN: usize = 4 + 8;
const ANNOUNCE_HEADER_LEN: usize = 4 + 8 + 8 + 2 + 1 + 1 + 1;
const MAX_NAME_BYTES: usize = 64;
const MAX_DISCOVERY_PACKET: usize = 128;
const FLAG_IN_GAME: u8 = 1;

const PROBE_INTERVAL: Duration = Duration::from_secs(1);
const STALE_AFTER: Duration = Duration::from_millis(3500);

/// Decoded host announcement returned in reply to a LAN discovery probe.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AnnouncePayload {
    session_id: u64,
    game_port: u16,
    player_count: u8,
    in_game: bool,
    host_name: String,
}

fn encode_probe(protocol_id: u64) -> [u8; PROBE_LEN] {
    let mut buf = [0u8; PROBE_LEN];
    buf[..4].copy_from_slice(&PROBE_MAGIC);
    buf[4..12].copy_from_slice(&protocol_id.to_le_bytes());
    buf
}

fn decode_probe(bytes: &[u8], expected_protocol_id: u64) -> bool {
    if bytes.len() != PROBE_LEN || bytes[..4] != PROBE_MAGIC {
        return false;
    }
    let protocol_id = u64::from_le_bytes(bytes[4..12].try_into().expect("8 bytes"));
    protocol_id == expected_protocol_id
}

fn encode_announce(protocol_id: u64, payload: &AnnouncePayload) -> Vec<u8> {
    let mut name_bytes = payload.host_name.as_bytes();
    if name_bytes.len() > MAX_NAME_BYTES {
        let mut end = MAX_NAME_BYTES;
        while !payload.host_name.is_char_boundary(end) {
            end -= 1;
        }
        name_bytes = &name_bytes[..end];
    }
    let mut buf = Vec::with_capacity(ANNOUNCE_HEADER_LEN + name_bytes.len());
    buf.extend_from_slice(&ANNOUNCE_MAGIC);
    buf.extend_from_slice(&protocol_id.to_le_bytes());
    buf.extend_from_slice(&payload.session_id.to_le_bytes());
    buf.extend_from_slice(&payload.game_port.to_le_bytes());
    buf.push(payload.player_count);
    buf.push(u8::from(payload.in_game) * FLAG_IN_GAME);
    buf.push(name_bytes.len() as u8);
    buf.extend_from_slice(name_bytes);
    buf
}

fn decode_announce(bytes: &[u8], expected_protocol_id: u64) -> Option<AnnouncePayload> {
    if bytes.len() < ANNOUNCE_HEADER_LEN || bytes.len() > MAX_DISCOVERY_PACKET {
        return None;
    }
    if bytes[..4] != ANNOUNCE_MAGIC {
        return None;
    }
    let protocol_id = u64::from_le_bytes(bytes[4..12].try_into().ok()?);
    if protocol_id != expected_protocol_id {
        return None;
    }
    let session_id = u64::from_le_bytes(bytes[12..20].try_into().ok()?);
    let game_port = u16::from_le_bytes(bytes[20..22].try_into().ok()?);
    if game_port == 0 {
        return None;
    }
    let player_count = bytes[22];
    let in_game = (bytes[23] & FLAG_IN_GAME) != 0;
    let name_len = usize::from(bytes[24]);
    if name_len > MAX_NAME_BYTES || ANNOUNCE_HEADER_LEN + name_len != bytes.len() {
        return None;
    }
    let raw_name = std::str::from_utf8(&bytes[ANNOUNCE_HEADER_LEN..]).ok()?;
    let cleaned = clean_name(raw_name);
    let host_name = if cleaned.is_empty() {
        "Host".into()
    } else {
        cleaned
    };
    Some(AnnouncePayload {
        session_id,
        game_port,
        player_count,
        in_game,
        host_name,
    })
}

/// Configuration for UDP LAN discovery. Defaults to [`Self::disabled`] so headless tests never
/// bind port [`LAN_DISCOVERY_PORT`] or broadcast onto the network.
#[derive(Resource, Debug, Clone)]
pub struct LanDiscoveryConfig {
    enabled: bool,
    bind_addr: SocketAddr,
    probe_targets: Vec<SocketAddr>,
}

impl Default for LanDiscoveryConfig {
    fn default() -> Self {
        Self::disabled()
    }
}

impl LanDiscoveryConfig {
    /// Disabled: neither answers LAN probes nor broadcasts them.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            bind_addr: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)),
            probe_targets: Vec::new(),
        }
    }

    /// Enabled on the standard LAN discovery port ([`LAN_DISCOVERY_PORT`]), probing both the
    /// limited broadcast address and loopback (for two windows on the same machine).
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            bind_addr: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, LAN_DISCOVERY_PORT)),
            probe_targets: vec![
                SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, LAN_DISCOVERY_PORT)),
                SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, LAN_DISCOVERY_PORT)),
            ],
        }
    }

    /// Host-only loopback configuration bound to an OS-assigned port (`127.0.0.1:0`), for tests.
    pub fn loopback_host() -> Self {
        Self {
            enabled: true,
            bind_addr: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)),
            probe_targets: Vec::new(),
        }
    }

    /// Client-only loopback configuration probing a specific local host beacon port, for tests.
    pub fn loopback_client(port: u16) -> Self {
        Self {
            enabled: true,
            bind_addr: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)),
            probe_targets: vec![SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))],
        }
    }
}

/// A hosted game discovered on the local network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredLanGame {
    pub addr: SocketAddr,
    pub host_name: String,
    pub player_count: u8,
    pub in_game: bool,
}

#[derive(Debug, Clone)]
struct LanEntry {
    session_id: u64,
    game: DiscoveredLanGame,
    last_seen: Instant,
}

/// Currently discovered LAN games shown in the main menu.
#[derive(Resource, Debug, Default, Clone)]
pub struct LanGames {
    entries: Vec<LanEntry>,
    sorted: Vec<DiscoveredLanGame>,
}

impl LanGames {
    /// Discovered games sorted stably by host name and address.
    pub fn games(&self) -> &[DiscoveredLanGame] {
        &self.sorted
    }

    fn rebuild_sorted(&mut self) {
        self.sorted = self.entries.iter().map(|e| e.game.clone()).collect();
        self.sorted.sort_by(|a, b| {
            a.host_name
                .to_lowercase()
                .cmp(&b.host_name.to_lowercase())
                .then_with(|| a.addr.cmp(&b.addr))
        });
    }

    fn upsert(&mut self, session_id: u64, game: DiscoveredLanGame, now: Instant) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.session_id == session_id) {
            entry.last_seen = now;
            let addr = if game.addr.ip().is_loopback() && !entry.game.addr.ip().is_loopback() {
                game.addr
            } else {
                entry.game.addr
            };
            let updated = DiscoveredLanGame { addr, ..game };
            if entry.game == updated {
                return false;
            }
            entry.game = updated;
            self.rebuild_sorted();
            return true;
        }
        self.entries.push(LanEntry {
            session_id,
            game,
            last_seen: now,
        });
        self.rebuild_sorted();
        true
    }

    fn expire(&mut self, now: Instant, timeout: Duration) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| now.saturating_duration_since(entry.last_seen) <= timeout);
        if self.entries.len() == before {
            return false;
        }
        self.rebuild_sorted();
        true
    }

    fn clear(&mut self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.entries.clear();
        self.sorted.clear();
        true
    }

    /// Replace the visible game list directly (used by menu unit tests).
    #[doc(hidden)]
    pub fn set_games_for_test(&mut self, games: Vec<DiscoveredLanGame>) {
        let now = Instant::now();
        self.entries = games
            .into_iter()
            .enumerate()
            .map(|(index, game)| LanEntry {
                session_id: index as u64 + 1,
                game,
                last_seen: now,
            })
            .collect();
        self.rebuild_sorted();
    }
}

/// Active host UDP socket answering LAN discovery probes. Removed as soon as hosting stops.
#[derive(Resource)]
pub struct LanHostBeacon {
    socket: UdpSocket,
    session_id: u64,
}

impl LanHostBeacon {
    /// Local UDP port this beacon is bound to, if known.
    pub fn local_port(&self) -> Option<u16> {
        self.socket.local_addr().ok().map(|addr| addr.port())
    }
}

#[derive(Resource)]
struct LanBrowser {
    socket: UdpSocket,
    next_probe: Instant,
}

/// Installs UDP LAN discovery for hosting and the main menu browser.
pub(super) struct LanDiscoveryPlugin;

impl Plugin for LanDiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LanDiscoveryConfig>();
        app.init_resource::<LanGames>();
        app.add_systems(OnExit(AppState::MainMenu), stop_lan_browser);
        app.add_systems(
            Update,
            (
                serve_lan_probes,
                poll_lan_browser.run_if(in_state(AppState::MainMenu)),
            ),
        );
    }
}

fn open_nonblocking_socket(addr: SocketAddr, broadcast: bool) -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind(addr)?;
    socket.set_nonblocking(true)?;
    if broadcast {
        socket.set_broadcast(true)?;
    }
    Ok(socket)
}

#[allow(clippy::too_many_arguments)]
fn serve_lan_probes(
    config: Res<LanDiscoveryConfig>,
    hosting: Hosting,
    solo: Query<(), With<SoloServer>>,
    server_addrs: Query<&LocalAddr, With<ServerUdpIo>>,
    players: Query<&Player>,
    profile: Option<Res<LocalProfile>>,
    phase: Option<Res<State<SessionPhase>>>,
    beacon: Option<Res<LanHostBeacon>>,
    mut warned_bind_error: Local<bool>,
    mut commands: Commands,
) {
    if !config.enabled || !hosting.is_hosting() || !solo.is_empty() {
        if beacon.is_some() {
            commands.remove_resource::<LanHostBeacon>();
        }
        *warned_bind_error = false;
        return;
    }

    let Some(beacon) = beacon else {
        match open_nonblocking_socket(config.bind_addr, false) {
            Ok(socket) => {
                debug!(
                    "LAN discovery beacon listening on {:?}",
                    socket.local_addr().ok()
                );
                commands.insert_resource(LanHostBeacon {
                    socket,
                    session_id: rand::random(),
                });
                *warned_bind_error = false;
            }
            Err(err) => {
                if !*warned_bind_error {
                    warn!(
                        "Couldn't start LAN discovery beacon on {}: {err}",
                        config.bind_addr
                    );
                    *warned_bind_error = true;
                }
            }
        }
        return;
    };

    let Some(game_port) = server_addrs
        .iter()
        .map(|addr| addr.0.port())
        .find(|&port| port != 0)
    else {
        return;
    };

    let host_name = players
        .iter()
        .find(|p| p.is_host())
        .map(|p| p.name.clone())
        .or_else(|| profile.map(|p| p.name.clone()))
        .map(|name| clean_name(&name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Host".into());
    let player_count = players.iter().len().clamp(1, u8::MAX as usize) as u8;
    let in_game = !matches!(
        phase.as_deref().map(State::get),
        None | Some(SessionPhase::Lobby)
    );
    let announce = AnnouncePayload {
        session_id: beacon.session_id,
        game_port,
        player_count,
        in_game,
        host_name,
    };

    let mut buf = [0u8; MAX_DISCOVERY_PACKET];
    loop {
        match beacon.socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                if decode_probe(&buf[..len], PROTOCOL_ID) {
                    let packet = encode_announce(PROTOCOL_ID, &announce);
                    if let Err(err) = beacon.socket.send_to(&packet, src)
                        && err.kind() != ErrorKind::WouldBlock
                    {
                        debug!("Failed to reply to LAN probe from {src}: {err}");
                    }
                }
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) => {
                debug!("LAN discovery beacon recv error: {err}");
                break;
            }
        }
    }
}

fn stop_lan_browser(mut commands: Commands, mut lan_games: ResMut<LanGames>) {
    commands.remove_resource::<LanBrowser>();
    if lan_games.bypass_change_detection().clear() {
        lan_games.set_changed();
    }
}

fn poll_lan_browser(
    config: Res<LanDiscoveryConfig>,
    browser: Option<ResMut<LanBrowser>>,
    mut lan_games: ResMut<LanGames>,
    mut warned_bind_error: Local<bool>,
    mut commands: Commands,
) {
    if !config.enabled {
        if browser.is_some() {
            commands.remove_resource::<LanBrowser>();
        }
        *warned_bind_error = false;
        return;
    }

    let now = Instant::now();
    let Some(mut browser) = browser else {
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        match open_nonblocking_socket(bind_addr, true) {
            Ok(socket) => {
                commands.insert_resource(LanBrowser {
                    socket,
                    next_probe: now,
                });
                *warned_bind_error = false;
            }
            Err(err) => {
                if !*warned_bind_error {
                    warn!("Couldn't start LAN discovery browser: {err}");
                    *warned_bind_error = true;
                }
            }
        }
        return;
    };

    if now >= browser.next_probe {
        let probe = encode_probe(PROTOCOL_ID);
        for &target in &config.probe_targets {
            if let Err(err) = browser.socket.send_to(&probe, target)
                && err.kind() != ErrorKind::WouldBlock
            {
                debug!("LAN discovery probe to {target} failed: {err}");
            }
        }
        browser.next_probe = now + PROBE_INTERVAL;
    }

    let games = lan_games.bypass_change_detection();
    let mut changed = false;
    let mut buf = [0u8; MAX_DISCOVERY_PACKET];
    loop {
        match browser.socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                if let Some(announce) = decode_announce(&buf[..len], PROTOCOL_ID) {
                    let game = DiscoveredLanGame {
                        addr: SocketAddr::new(src.ip(), announce.game_port),
                        host_name: announce.host_name,
                        player_count: announce.player_count,
                        in_game: announce.in_game,
                    };
                    changed |= games.upsert(announce.session_id, game, now);
                }
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) => {
                debug!("LAN discovery browser recv error: {err}");
                break;
            }
        }
    }
    changed |= games.expire(now, STALE_AFTER);
    if changed {
        lan_games.set_changed();
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
    use std::time::{Duration, Instant};

    use super::{
        ANNOUNCE_MAGIC, AnnouncePayload, DiscoveredLanGame, LanGames, MAX_DISCOVERY_PACKET,
        decode_announce, decode_probe, encode_announce, encode_probe,
    };

    #[test]
    fn probe_and_announce_packets_round_trip_and_reject_bad_data() {
        let protocol = 0x1234_5678_9abc_def0;
        let probe = encode_probe(protocol);
        assert!(decode_probe(&probe, protocol));
        assert!(!decode_probe(&probe, protocol ^ 1));
        assert!(!decode_probe(&probe[..5], protocol));

        let payload = AnnouncePayload {
            session_id: 0xdead_beef_cafe_babe,
            game_port: 5000,
            player_count: 3,
            in_game: true,
            host_name: "Ada".into(),
        };
        let encoded = encode_announce(protocol, &payload);
        assert_eq!(decode_announce(&encoded, protocol), Some(payload.clone()));
        assert_eq!(decode_announce(&encoded, protocol ^ 1), None);
        assert_eq!(decode_announce(&encoded[..10], protocol), None);

        // Zero port is rejected.
        let zero_port = encode_announce(
            protocol,
            &AnnouncePayload {
                game_port: 0,
                ..payload
            },
        );
        assert_eq!(decode_announce(&zero_port, protocol), None);

        // Wrong magic is rejected.
        let mut bad_magic = encoded;
        bad_magic[0] = b'X';
        assert_eq!(decode_announce(&bad_magic, protocol), None);

        // Invalid UTF-8 in host name is rejected.
        let mut bad_utf8 = Vec::new();
        bad_utf8.extend_from_slice(&ANNOUNCE_MAGIC);
        bad_utf8.extend_from_slice(&protocol.to_le_bytes());
        bad_utf8.extend_from_slice(&1u64.to_le_bytes());
        bad_utf8.extend_from_slice(&5000u16.to_le_bytes());
        bad_utf8.push(1);
        bad_utf8.push(0);
        bad_utf8.push(2);
        bad_utf8.extend_from_slice(&[0xff, 0xfe]);
        assert_eq!(decode_announce(&bad_utf8, protocol), None);
    }

    #[test]
    fn lan_games_tracks_updates_sorts_and_expires_stale_entries() {
        let base = Instant::now();
        let addr_a: SocketAddr = "192.168.1.10:5000".parse().unwrap();
        let addr_b: SocketAddr = "192.168.1.20:5000".parse().unwrap();
        let mut list = LanGames::default();

        assert!(list.upsert(
            2,
            DiscoveredLanGame {
                addr: addr_b,
                host_name: "Zoe".into(),
                player_count: 1,
                in_game: false,
            },
            base,
        ));
        assert!(list.upsert(
            1,
            DiscoveredLanGame {
                addr: addr_a,
                host_name: "Ada".into(),
                player_count: 2,
                in_game: false,
            },
            base,
        ));
        // Duplicate unchanged update does not report dirty.
        assert!(!list.upsert(
            1,
            DiscoveredLanGame {
                addr: addr_a,
                host_name: "Ada".into(),
                player_count: 2,
                in_game: false,
            },
            base + Duration::from_secs(1),
        ));
        assert_eq!(list.games()[0].host_name, "Ada");
        assert_eq!(list.games()[1].host_name, "Zoe");

        // Updating status reports dirty.
        assert!(list.upsert(
            1,
            DiscoveredLanGame {
                addr: addr_a,
                host_name: "Ada".into(),
                player_count: 3,
                in_game: true,
            },
            base + Duration::from_secs(2),
        ));
        assert_eq!(list.games()[0].player_count, 3);
        assert!(list.games()[0].in_game);

        // Expire Zoe (last seen at `base`), keep Ada (last seen at `base + 2s`).
        assert!(list.expire(base + Duration::from_secs(4), Duration::from_millis(3500)));
        assert_eq!(list.games().len(), 1);
        assert_eq!(list.games()[0].host_name, "Ada");
    }

    #[test]
    fn same_session_over_loopback_and_lan_deduplicates_to_one_entry() {
        let base = Instant::now();
        let lan_addr: SocketAddr = "192.168.1.10:5000".parse().unwrap();
        let loopback_addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let mut list = LanGames::default();

        assert!(list.upsert(
            7,
            DiscoveredLanGame {
                addr: lan_addr,
                host_name: "Host".into(),
                player_count: 1,
                in_game: false,
            },
            base,
        ));
        // Same host replying via loopback replaces the LAN address and stays a single entry.
        assert!(list.upsert(
            7,
            DiscoveredLanGame {
                addr: loopback_addr,
                host_name: "Host".into(),
                player_count: 1,
                in_game: false,
            },
            base,
        ));
        // Subsequent LAN reply does not flap back or mark the list dirty.
        assert!(!list.upsert(
            7,
            DiscoveredLanGame {
                addr: lan_addr,
                host_name: "Host".into(),
                player_count: 1,
                in_game: false,
            },
            base + Duration::from_secs(1),
        ));
        assert_eq!(list.games().len(), 1);
        assert_eq!(list.games()[0].addr, loopback_addr);
    }

    #[test]
    fn loopback_host_and_browser_discover_each_other() {
        let protocol = 42;
        let loopback = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
        let host = UdpSocket::bind(loopback).unwrap();
        let browser = UdpSocket::bind(loopback).unwrap();
        host.set_nonblocking(true).unwrap();
        browser.set_nonblocking(true).unwrap();

        let probe = encode_probe(protocol);
        browser.send_to(&probe, host.local_addr().unwrap()).unwrap();

        let mut buf = [0u8; MAX_DISCOVERY_PACKET];
        let (len, src) = host.recv_from(&mut buf).unwrap();
        assert!(decode_probe(&buf[..len], protocol));

        let announce = encode_announce(
            protocol,
            &AnnouncePayload {
                session_id: 99,
                game_port: 5432,
                player_count: 2,
                in_game: false,
                host_name: "Ada".into(),
            },
        );
        host.send_to(&announce, src).unwrap();

        let (len, from) = browser.recv_from(&mut buf).unwrap();
        let decoded = decode_announce(&buf[..len], protocol).unwrap();
        assert_eq!(from.ip(), std::net::IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(decoded.session_id, 99);
        assert_eq!(decoded.game_port, 5432);
        assert_eq!(decoded.player_count, 2);
        assert!(!decoded.in_game);
        assert_eq!(decoded.host_name, "Ada");
    }
}
