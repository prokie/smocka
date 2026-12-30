//! Lightweight UDP room-code relay protocol and stateless packet forwarder for Smocka.
//!
//! Both hosts and joiners make outbound UDP connections to the relay, so players can host and join
//! online games with 4-letter room codes without router port forwarding. Lightyear's own Netcode
//! payloads travel opaquely inside [`RelayPacket::DataFromHost`], [`RelayPacket::DataToHost`],
//! [`RelayPacket::DataFromClient`], and [`RelayPacket::DataToClient`].

use std::collections::HashMap;
use std::fmt;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::RngExt;

/// Two-byte magic prefix on every relay packet (`"SM"`), filtering out stray UDP scanners.
pub const MAGIC: [u8; 2] = *b"SM";

/// Maximum UDP datagram accepted by the relay.
///
/// `lightyear_netcode` caps payloads at 1,200 bytes (+ ~30 B header/MAC) and the relay adds at
/// most 5 bytes, so legitimate packets stay around ~1,235 bytes — well below Ethernet (1,500 B),
/// `PPPoE` (1,492 B), and typical VPN MTUs.
pub const MAX_DATAGRAM_BYTES: usize = 1400;

/// Maximum length of a forwarded Lightyear payload (`MAX_DATAGRAM_BYTES` minus the 5-byte host
/// data header).
pub const MAX_PAYLOAD_BYTES: usize = MAX_DATAGRAM_BYTES - 5;

/// Default maximum simultaneous active rooms on a relay server.
pub const DEFAULT_MAX_ROOMS: usize = 256;

/// Default maximum remote joiners allowed in a single room (matches Smocka's 8-player cap).
pub const DEFAULT_MAX_PEERS_PER_ROOM: usize = 8;

/// Default maximum `CreateRoom` requests accepted per source IP per minute.
pub const DEFAULT_CREATES_PER_MINUTE: usize = 12;

/// Default maximum wrong room codes per source IP per minute, before its joins are refused for the
/// rest of that minute. Plenty for typos, even from several players behind one router, but too few
/// to find a room by trying codes.
pub const DEFAULT_WRONG_CODES_PER_MINUTE: usize = 20;

/// How many IPs' room creations a relay remembers at once, so spoofed create packets cannot grow
/// `create_history` without bound.
const MAX_TRACKED_CREATORS: usize = 10_000;

/// How many IPs' wrong codes a relay keeps count of at once. Senders can make up their address, so
/// without a cap they could fill the relay's memory. IPs past it aren't limited, rather than kept
/// from joining.
const MAX_TRACKED_GUESSERS: usize = 10_000;

/// The minute that per-IP limits count over.
const RATE_WINDOW: Duration = Duration::from_secs(60);

/// Default time without host traffic before a room expires.
pub const DEFAULT_HOST_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Default time without joiner traffic before that joiner's slot is reclaimed.
pub const DEFAULT_CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// How often idle hosts and joiners send [`RelayPacket::Keepalive`].
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);

/// 31-character unambiguous alphabet for room codes (omits `0/O` and `1/I/L`).
const ROOM_ALPHABET: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

const TAG_CREATE_ROOM: u8 = 0x01;
const TAG_ROOM_CREATED: u8 = 0x02;
const TAG_JOIN_ROOM: u8 = 0x03;
const TAG_JOINED_ROOM: u8 = 0x04;
const TAG_JOIN_REJECTED: u8 = 0x05;
const TAG_KEEPALIVE: u8 = 0x06;
const TAG_CLOSE_ROOM: u8 = 0x07;
const TAG_DATA_FROM_HOST: u8 = 0x10;
const TAG_DATA_TO_HOST: u8 = 0x11;
const TAG_DATA_FROM_CLIENT: u8 = 0x12;
const TAG_DATA_TO_CLIENT: u8 = 0x13;

/// A 4-character human-friendly room code (e.g. `K7QM`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RoomCode([u8; 4]);

impl RoomCode {
    /// Parse a 4-character room code (case-insensitive, trimmed). Returns `None` if it contains
    /// characters outside the unambiguous room-code alphabet or is the wrong length.
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        let bytes = trimmed.as_bytes();
        if bytes.len() != 4 {
            return None;
        }
        let mut out = [0u8; 4];
        for (slot, &byte) in out.iter_mut().zip(bytes) {
            let upper = byte.to_ascii_uppercase();
            if !ROOM_ALPHABET.contains(&upper) {
                return None;
            }
            *slot = upper;
        }
        Some(Self(out))
    }

    /// Build a [`RoomCode`] from raw wire bytes, validating every character.
    pub fn from_bytes(bytes: [u8; 4]) -> Option<Self> {
        if bytes.iter().all(|b| ROOM_ALPHABET.contains(b)) {
            Some(Self(bytes))
        } else {
            None
        }
    }

    /// Generate a random 4-character room code.
    pub fn random(rng: &mut impl RngExt) -> Self {
        let mut out = [0u8; 4];
        for slot in &mut out {
            let idx = rng.random_range(0..ROOM_ALPHABET.len());
            *slot = ROOM_ALPHABET[idx];
        }
        Self(out)
    }

    /// Raw 4 ASCII uppercase bytes.
    pub const fn as_bytes(self) -> [u8; 4] {
        self.0
    }

    /// Code as a `&str` (always valid ASCII).
    pub fn as_str(&self) -> &str {
        // Every constructor guarantees bytes come from `ROOM_ALPHABET` (valid UTF-8 ASCII).
        std::str::from_utf8(&self.0).unwrap_or("????")
    }
}

impl fmt::Display for RoomCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for RoomCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RoomCode({})", self.as_str())
    }
}

/// Why the relay refused a [`RelayPacket::JoinRoom`] request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum JoinRejectReason {
    /// No active room has this code.
    NotFound = 1,
    /// The room already has the maximum number of remote joiners.
    Full = 2,
    /// The joiner's `PROTOCOL_ID` does not match the host's.
    VersionMismatch = 3,
    /// Too many wrong codes came from the joiner's IP. Games up to 0.2.9 don't know this one, and
    /// time out instead.
    TooManyWrongCodes = 4,
}

impl JoinRejectReason {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::NotFound),
            2 => Some(Self::Full),
            3 => Some(Self::VersionMismatch),
            4 => Some(Self::TooManyWrongCodes),
            _ => None,
        }
    }

    /// Friendly player-facing description of the rejection.
    pub const fn describe(self) -> &'static str {
        match self {
            Self::NotFound => "Room not found. Check the code and try again.",
            Self::Full => "That room is full.",
            Self::VersionMismatch => "The host is running a different version of Smocka.",
            Self::TooManyWrongCodes => "Too many wrong codes. Wait a minute and try again.",
        }
    }
}

/// All control and data packets spoken between Smocka peers and the UDP relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayPacket<'a> {
    /// Host → Relay: allocate a room for `protocol_id`. Retried with the same `nonce`.
    CreateRoom { protocol_id: u64, nonce: u64 },
    /// Relay → Host: room `code` allocated; keep `host_token` for keepalives and closing.
    RoomCreated {
        code: RoomCode,
        host_token: u64,
        nonce: u64,
    },
    /// Client → Relay: attach this socket to room `code`. Retried with the same `nonce`.
    JoinRoom {
        code: RoomCode,
        protocol_id: u64,
        nonce: u64,
    },
    /// Relay → Client: attached to `code` as `peer_slot`.
    JoinedRoom {
        code: RoomCode,
        peer_slot: u16,
        nonce: u64,
    },
    /// Relay → Client: room join failed immediately.
    JoinRejected {
        reason: JoinRejectReason,
        nonce: u64,
    },
    /// Host or Client → Relay: refresh idle timeout for `code`.
    Keepalive { code: RoomCode, token_or_slot: u64 },
    /// Host → Relay: tear down room `code` immediately.
    CloseRoom { code: RoomCode, host_token: u64 },
    /// Host → Relay: forward `payload` to remote client `peer_slot`.
    DataFromHost { peer_slot: u16, payload: &'a [u8] },
    /// Relay → Host: `payload` arrived from remote client `peer_slot`.
    DataToHost { peer_slot: u16, payload: &'a [u8] },
    /// Client → Relay: forward `payload` to this room's host.
    DataFromClient { payload: &'a [u8] },
    /// Relay → Client: `payload` arrived from this room's host.
    DataToClient { payload: &'a [u8] },
}

impl<'a> RelayPacket<'a> {
    /// Encode this packet into `out` (appending after clearing `out`).
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(&MAGIC);
        match *self {
            Self::CreateRoom { protocol_id, nonce } => {
                out.push(TAG_CREATE_ROOM);
                out.extend_from_slice(&protocol_id.to_le_bytes());
                out.extend_from_slice(&nonce.to_le_bytes());
            }
            Self::RoomCreated {
                code,
                host_token,
                nonce,
            } => {
                out.push(TAG_ROOM_CREATED);
                out.extend_from_slice(&code.as_bytes());
                out.extend_from_slice(&host_token.to_le_bytes());
                out.extend_from_slice(&nonce.to_le_bytes());
            }
            Self::JoinRoom {
                code,
                protocol_id,
                nonce,
            } => {
                out.push(TAG_JOIN_ROOM);
                out.extend_from_slice(&code.as_bytes());
                out.extend_from_slice(&protocol_id.to_le_bytes());
                out.extend_from_slice(&nonce.to_le_bytes());
            }
            Self::JoinedRoom {
                code,
                peer_slot,
                nonce,
            } => {
                out.push(TAG_JOINED_ROOM);
                out.extend_from_slice(&code.as_bytes());
                out.extend_from_slice(&peer_slot.to_le_bytes());
                out.extend_from_slice(&nonce.to_le_bytes());
            }
            Self::JoinRejected { reason, nonce } => {
                out.push(TAG_JOIN_REJECTED);
                out.push(reason as u8);
                out.extend_from_slice(&nonce.to_le_bytes());
            }
            Self::Keepalive {
                code,
                token_or_slot,
            } => {
                out.push(TAG_KEEPALIVE);
                out.extend_from_slice(&code.as_bytes());
                out.extend_from_slice(&token_or_slot.to_le_bytes());
            }
            Self::CloseRoom { code, host_token } => {
                out.push(TAG_CLOSE_ROOM);
                out.extend_from_slice(&code.as_bytes());
                out.extend_from_slice(&host_token.to_le_bytes());
            }
            Self::DataFromHost { peer_slot, payload } => {
                out.push(TAG_DATA_FROM_HOST);
                out.extend_from_slice(&peer_slot.to_le_bytes());
                out.extend_from_slice(payload);
            }
            Self::DataToHost { peer_slot, payload } => {
                out.push(TAG_DATA_TO_HOST);
                out.extend_from_slice(&peer_slot.to_le_bytes());
                out.extend_from_slice(payload);
            }
            Self::DataFromClient { payload } => {
                out.push(TAG_DATA_FROM_CLIENT);
                out.extend_from_slice(payload);
            }
            Self::DataToClient { payload } => {
                out.push(TAG_DATA_TO_CLIENT);
                out.extend_from_slice(payload);
            }
        }
    }

    /// Convenience helper returning an owned encoded buffer.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(32);
        self.encode(&mut buf);
        buf
    }

    /// Decode a raw UDP datagram. Returns `None` for invalid magic, unknown tags, or truncated data.
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 3 || bytes.len() > MAX_DATAGRAM_BYTES || bytes[..2] != MAGIC {
            return None;
        }
        let tag = bytes[2];
        let body = &bytes[3..];
        match tag {
            TAG_CREATE_ROOM => {
                if body.len() != 16 {
                    return None;
                }
                Some(Self::CreateRoom {
                    protocol_id: read_u64(body, 0)?,
                    nonce: read_u64(body, 8)?,
                })
            }
            TAG_ROOM_CREATED => {
                if body.len() != 20 {
                    return None;
                }
                Some(Self::RoomCreated {
                    code: RoomCode::from_bytes(body[0..4].try_into().ok()?)?,
                    host_token: read_u64(body, 4)?,
                    nonce: read_u64(body, 12)?,
                })
            }
            TAG_JOIN_ROOM => {
                if body.len() != 20 {
                    return None;
                }
                Some(Self::JoinRoom {
                    code: RoomCode::from_bytes(body[0..4].try_into().ok()?)?,
                    protocol_id: read_u64(body, 4)?,
                    nonce: read_u64(body, 12)?,
                })
            }
            TAG_JOINED_ROOM => {
                if body.len() != 14 {
                    return None;
                }
                Some(Self::JoinedRoom {
                    code: RoomCode::from_bytes(body[0..4].try_into().ok()?)?,
                    peer_slot: read_u16(body, 4)?,
                    nonce: read_u64(body, 6)?,
                })
            }
            TAG_JOIN_REJECTED => {
                if body.len() != 9 {
                    return None;
                }
                Some(Self::JoinRejected {
                    reason: JoinRejectReason::from_byte(body[0])?,
                    nonce: read_u64(body, 1)?,
                })
            }
            TAG_KEEPALIVE => {
                if body.len() != 12 {
                    return None;
                }
                Some(Self::Keepalive {
                    code: RoomCode::from_bytes(body[0..4].try_into().ok()?)?,
                    token_or_slot: read_u64(body, 4)?,
                })
            }
            TAG_CLOSE_ROOM => {
                if body.len() != 12 {
                    return None;
                }
                Some(Self::CloseRoom {
                    code: RoomCode::from_bytes(body[0..4].try_into().ok()?)?,
                    host_token: read_u64(body, 4)?,
                })
            }
            TAG_DATA_FROM_HOST => {
                if body.len() < 2 {
                    return None;
                }
                Some(Self::DataFromHost {
                    peer_slot: read_u16(body, 0)?,
                    payload: &body[2..],
                })
            }
            TAG_DATA_TO_HOST => {
                if body.len() < 2 {
                    return None;
                }
                Some(Self::DataToHost {
                    peer_slot: read_u16(body, 0)?,
                    payload: &body[2..],
                })
            }
            TAG_DATA_FROM_CLIENT => {
                if body.len() > MAX_PAYLOAD_BYTES {
                    return None;
                }
                Some(Self::DataFromClient { payload: body })
            }
            TAG_DATA_TO_CLIENT => {
                if body.len() > MAX_PAYLOAD_BYTES {
                    return None;
                }
                Some(Self::DataToClient { payload: body })
            }
            _ => None,
        }
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice: [u8; 2] = bytes.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice: [u8; 8] = bytes.get(offset..offset + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(slice))
}

/// Configuration limits for [`RelayServer`].
#[derive(Debug, Clone, Copy)]
pub struct RelayServerConfig {
    pub max_rooms: usize,
    pub max_peers_per_room: usize,
    pub host_idle_timeout: Duration,
    pub client_idle_timeout: Duration,
    /// 0 for no limit.
    pub max_creates_per_minute_per_ip: usize,
    /// 0 for no limit.
    pub max_wrong_codes_per_minute_per_ip: usize,
}

impl Default for RelayServerConfig {
    fn default() -> Self {
        Self {
            max_rooms: DEFAULT_MAX_ROOMS,
            max_peers_per_room: DEFAULT_MAX_PEERS_PER_ROOM,
            host_idle_timeout: DEFAULT_HOST_IDLE_TIMEOUT,
            client_idle_timeout: DEFAULT_CLIENT_IDLE_TIMEOUT,
            max_creates_per_minute_per_ip: DEFAULT_CREATES_PER_MINUTE,
            max_wrong_codes_per_minute_per_ip: DEFAULT_WRONG_CODES_PER_MINUTE,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PeerEntry {
    addr: SocketAddr,
    nonce: u64,
    last_seen: Instant,
}

#[derive(Debug)]
struct Room {
    code: RoomCode,
    host_addr: SocketAddr,
    host_token: u64,
    host_nonce: u64,
    protocol_id: u64,
    host_last_seen: Instant,
    next_slot: u16,
    peers: HashMap<u16, PeerEntry>,
}

#[derive(Debug, Clone, Copy)]
enum Route {
    Host { code: RoomCode },
    Client { code: RoomCode, peer_slot: u16 },
}

/// The wrong room codes from one IP in the [`RATE_WINDOW`] that started with the first of them.
#[derive(Debug, Clone, Copy)]
struct WrongCodes {
    since: Instant,
    count: usize,
}

/// Event emitted by [`RelayServer`] for observability/logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayEvent {
    RoomCreated {
        code: RoomCode,
        host: SocketAddr,
    },
    ClientJoined {
        code: RoomCode,
        client: SocketAddr,
        peer_slot: u16,
    },
    RoomClosed {
        code: RoomCode,
        expired: bool,
    },
    ClientExpired {
        code: RoomCode,
        peer_slot: u16,
    },
    /// `ip` sent too many wrong codes, so its joins are refused until its minute is over.
    GuesserBlocked {
        ip: IpAddr,
    },
}

/// In-memory UDP relay state machine. Purely synchronous and deterministic (aside from room-code /
/// token randomness) so it can be unit-tested directly or driven by [`run_udp`].
pub struct RelayServer {
    config: RelayServerConfig,
    rooms: HashMap<RoomCode, Room>,
    routes: HashMap<SocketAddr, Route>,
    create_history: HashMap<IpAddr, Vec<Instant>>,
    wrong_codes: HashMap<IpAddr, WrongCodes>,
    events: Vec<RelayEvent>,
}

impl RelayServer {
    pub fn new(config: RelayServerConfig) -> Self {
        Self {
            config,
            rooms: HashMap::new(),
            routes: HashMap::new(),
            create_history: HashMap::new(),
            wrong_codes: HashMap::new(),
            events: Vec::new(),
        }
    }

    /// Number of currently active rooms.
    pub fn room_count(&self) -> usize {
        self.rooms.len()
    }

    /// Drain human-readable lifecycle events since the last call.
    pub fn drain_events(&mut self) -> impl Iterator<Item = RelayEvent> + '_ {
        self.events.drain(..)
    }

    /// Process one incoming UDP datagram from `src` at time `now` and return zero or more outgoing
    /// `(destination, bytes)` datagrams to send.
    pub fn handle_datagram(
        &mut self,
        src: SocketAddr,
        bytes: &[u8],
        now: Instant,
    ) -> Vec<(SocketAddr, Vec<u8>)> {
        let Some(packet) = RelayPacket::decode(bytes) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match packet {
            RelayPacket::CreateRoom { protocol_id, nonce } => {
                self.on_create_room(src, protocol_id, nonce, now, &mut out);
            }
            RelayPacket::JoinRoom {
                code,
                protocol_id,
                nonce,
            } => {
                self.on_join_room(src, code, protocol_id, nonce, now, &mut out);
            }
            RelayPacket::Keepalive {
                code,
                token_or_slot,
            } => {
                self.on_keepalive(src, code, token_or_slot, now);
            }
            RelayPacket::CloseRoom { code, host_token } => {
                self.on_close_room(src, code, host_token);
            }
            RelayPacket::DataFromHost { peer_slot, payload } => {
                self.on_data_from_host(src, peer_slot, payload, now, &mut out);
            }
            RelayPacket::DataFromClient { payload } => {
                self.on_data_from_client(src, payload, now, &mut out);
            }
            // Server-to-peer tags are ignored if sent to the relay.
            RelayPacket::RoomCreated { .. }
            | RelayPacket::JoinedRoom { .. }
            | RelayPacket::JoinRejected { .. }
            | RelayPacket::DataToHost { .. }
            | RelayPacket::DataToClient { .. } => {}
        }
        out
    }

    /// Expire idle client slots and idle rooms. Returns the number of rooms removed.
    pub fn prune_expired(&mut self, now: Instant) -> usize {
        let mut expired_rooms = Vec::new();
        for (&code, room) in &mut self.rooms {
            if now.saturating_duration_since(room.host_last_seen) >= self.config.host_idle_timeout {
                expired_rooms.push(code);
                continue;
            }
            let mut expired_peers = Vec::new();
            for (&slot, peer) in &room.peers {
                if now.saturating_duration_since(peer.last_seen) >= self.config.client_idle_timeout
                {
                    expired_peers.push((slot, peer.addr));
                }
            }
            for (slot, addr) in expired_peers {
                room.peers.remove(&slot);
                self.routes.remove(&addr);
                self.events.push(RelayEvent::ClientExpired {
                    code,
                    peer_slot: slot,
                });
            }
        }
        let removed = expired_rooms.len();
        for code in expired_rooms {
            self.remove_room(code, true);
        }

        // Trim old rate-limit timestamps so memory stays bounded.
        self.create_history.retain(|_, times| {
            times.retain(|&t| now.saturating_duration_since(t) < RATE_WINDOW);
            !times.is_empty()
        });
        self.wrong_codes
            .retain(|_, wrong| now.saturating_duration_since(wrong.since) < RATE_WINDOW);
        removed
    }

    fn on_create_room(
        &mut self,
        src: SocketAddr,
        protocol_id: u64,
        nonce: u64,
        now: Instant,
        out: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        // Idempotent retry: same host socket + nonce returns the already-created room.
        if let Some(Route::Host { code }) = self.routes.get(&src).copied()
            && let Some(room) = self.rooms.get_mut(&code)
            && room.host_addr == src
            && room.host_nonce == nonce
        {
            room.host_last_seen = now;
            out.push((
                src,
                RelayPacket::RoomCreated {
                    code,
                    host_token: room.host_token,
                    nonce,
                }
                .to_bytes(),
            ));
            return;
        }

        // If this socket previously hosted another room, close the stale one first.
        if let Some(Route::Host { code }) = self.routes.get(&src).copied() {
            self.remove_room(code, false);
        } else if let Some(Route::Client { code, peer_slot }) = self.routes.remove(&src)
            && let Some(room) = self.rooms.get_mut(&code)
        {
            room.peers.remove(&peer_slot);
        }

        if self.rooms.len() >= self.config.max_rooms || !self.allow_create(src.ip(), now) {
            return;
        }

        let mut rng = rand::rng();
        let code = (0..64)
            .map(|_| RoomCode::random(&mut rng))
            .find(|candidate| !self.rooms.contains_key(candidate));
        let Some(code) = code else {
            return;
        };
        let host_token: u64 = rng.random();
        self.rooms.insert(
            code,
            Room {
                code,
                host_addr: src,
                host_token,
                host_nonce: nonce,
                protocol_id,
                host_last_seen: now,
                next_slot: 1,
                peers: HashMap::new(),
            },
        );
        self.routes.insert(src, Route::Host { code });
        self.events
            .push(RelayEvent::RoomCreated { code, host: src });
        out.push((
            src,
            RelayPacket::RoomCreated {
                code,
                host_token,
                nonce,
            }
            .to_bytes(),
        ));
    }

    fn on_join_room(
        &mut self,
        src: SocketAddr,
        code: RoomCode,
        protocol_id: u64,
        nonce: u64,
        now: Instant,
        out: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        // Idempotent retry for an already-attached joiner.
        if let Some(Route::Client {
            code: existing_code,
            peer_slot,
        }) = self.routes.get(&src).copied()
            && existing_code == code
            && let Some(room) = self.rooms.get_mut(&code)
            && let Some(peer) = room.peers.get_mut(&peer_slot)
            && peer.addr == src
            && peer.nonce == nonce
        {
            peer.last_seen = now;
            out.push((
                src,
                RelayPacket::JoinedRoom {
                    code,
                    peer_slot,
                    nonce,
                }
                .to_bytes(),
            ));
            return;
        }

        // Before looking the code up, so a blocked guesser can't tell a right one from a wrong one.
        if self.is_blocked_guesser(src.ip(), now) {
            out.push((
                src,
                RelayPacket::JoinRejected {
                    reason: JoinRejectReason::TooManyWrongCodes,
                    nonce,
                }
                .to_bytes(),
            ));
            return;
        }

        // Detach any prior host or client route on this socket cleanly without orphaning a room.
        match self.routes.get(&src).copied() {
            Some(Route::Host { code: old_code }) => {
                self.remove_room(old_code, false);
            }
            Some(Route::Client {
                code: old_code,
                peer_slot,
            }) => {
                self.routes.remove(&src);
                if let Some(old_room) = self.rooms.get_mut(&old_code) {
                    old_room.peers.remove(&peer_slot);
                }
            }
            None => {}
        }

        let Some(room) = self.rooms.get_mut(&code) else {
            out.push((
                src,
                RelayPacket::JoinRejected {
                    reason: JoinRejectReason::NotFound,
                    nonce,
                }
                .to_bytes(),
            ));
            self.count_wrong_code(src.ip(), now);
            return;
        };

        if room.protocol_id != protocol_id {
            out.push((
                src,
                RelayPacket::JoinRejected {
                    reason: JoinRejectReason::VersionMismatch,
                    nonce,
                }
                .to_bytes(),
            ));
            return;
        }

        if room.peers.len() >= self.config.max_peers_per_room {
            out.push((
                src,
                RelayPacket::JoinRejected {
                    reason: JoinRejectReason::Full,
                    nonce,
                }
                .to_bytes(),
            ));
            return;
        }

        // Allocate a fresh non-zero slot (avoids reusing a slot immediately after a reconnect).
        let mut slot = room.next_slot.max(1);
        while room.peers.contains_key(&slot) {
            slot = slot.wrapping_add(1).max(1);
        }
        room.next_slot = slot.wrapping_add(1).max(1);
        room.peers.insert(
            slot,
            PeerEntry {
                addr: src,
                nonce,
                last_seen: now,
            },
        );
        self.routes.insert(
            src,
            Route::Client {
                code,
                peer_slot: slot,
            },
        );
        self.events.push(RelayEvent::ClientJoined {
            code,
            client: src,
            peer_slot: slot,
        });
        out.push((
            src,
            RelayPacket::JoinedRoom {
                code,
                peer_slot: slot,
                nonce,
            }
            .to_bytes(),
        ));
    }

    fn on_keepalive(&mut self, src: SocketAddr, code: RoomCode, token_or_slot: u64, now: Instant) {
        let Some(room) = self.rooms.get_mut(&code) else {
            return;
        };
        if room.host_addr == src && room.host_token == token_or_slot {
            room.host_last_seen = now;
            return;
        }
        if let Ok(slot) = u16::try_from(token_or_slot)
            && let Some(peer) = room.peers.get_mut(&slot)
            && peer.addr == src
        {
            peer.last_seen = now;
        }
    }

    fn on_close_room(&mut self, src: SocketAddr, code: RoomCode, host_token: u64) {
        let matches = self
            .rooms
            .get(&code)
            .is_some_and(|room| room.host_addr == src && room.host_token == host_token);
        if matches {
            self.remove_room(code, false);
        }
    }

    fn on_data_from_host(
        &mut self,
        src: SocketAddr,
        peer_slot: u16,
        payload: &[u8],
        now: Instant,
        out: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        let Some(Route::Host { code }) = self.routes.get(&src).copied() else {
            return;
        };
        let Some(room) = self.rooms.get_mut(&code) else {
            return;
        };
        if room.host_addr != src {
            return;
        }
        room.host_last_seen = now;
        let Some(peer) = room.peers.get(&peer_slot) else {
            return;
        };
        out.push((peer.addr, RelayPacket::DataToClient { payload }.to_bytes()));
    }

    fn on_data_from_client(
        &mut self,
        src: SocketAddr,
        payload: &[u8],
        now: Instant,
        out: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        let Some(Route::Client { code, peer_slot }) = self.routes.get(&src).copied() else {
            return;
        };
        let Some(room) = self.rooms.get_mut(&code) else {
            return;
        };
        let Some(peer) = room.peers.get_mut(&peer_slot) else {
            return;
        };
        if peer.addr != src {
            return;
        }
        peer.last_seen = now;
        out.push((
            room.host_addr,
            RelayPacket::DataToHost { peer_slot, payload }.to_bytes(),
        ));
    }

    fn remove_room(&mut self, code: RoomCode, expired: bool) {
        let Some(room) = self.rooms.remove(&code) else {
            return;
        };
        self.routes.remove(&room.host_addr);
        for peer in room.peers.values() {
            self.routes.remove(&peer.addr);
        }
        self.events.push(RelayEvent::RoomClosed {
            code: room.code,
            expired,
        });
    }

    fn allow_create(&mut self, ip: IpAddr, now: Instant) -> bool {
        let limit = self.config.max_creates_per_minute_per_ip;
        if limit == 0 {
            return true;
        }
        if !self.create_history.contains_key(&ip)
            && self.create_history.len() >= MAX_TRACKED_CREATORS
        {
            self.create_history.retain(|_, times| {
                times.retain(|&t| now.saturating_duration_since(t) < RATE_WINDOW);
                !times.is_empty()
            });
            if self.create_history.len() >= MAX_TRACKED_CREATORS {
                return false;
            }
        }
        let history = self.create_history.entry(ip).or_default();
        history.retain(|&t| now.saturating_duration_since(t) < RATE_WINDOW);
        if history.len() >= limit {
            return false;
        }
        history.push(now);
        true
    }

    /// Whether `ip` has used up its wrong room codes for now.
    fn is_blocked_guesser(&self, ip: IpAddr, now: Instant) -> bool {
        let limit = self.config.max_wrong_codes_per_minute_per_ip;
        limit != 0
            && self.wrong_codes.get(&ip).is_some_and(|wrong| {
                wrong.count >= limit && now.saturating_duration_since(wrong.since) < RATE_WINDOW
            })
    }

    fn count_wrong_code(&mut self, ip: IpAddr, now: Instant) {
        let limit = self.config.max_wrong_codes_per_minute_per_ip;
        let full = self.wrong_codes.len() >= MAX_TRACKED_GUESSERS;
        if limit == 0 || (full && !self.wrong_codes.contains_key(&ip)) {
            return;
        }
        let fresh = WrongCodes {
            since: now,
            count: 0,
        };
        let wrong = self.wrong_codes.entry(ip).or_insert(fresh);
        if now.saturating_duration_since(wrong.since) >= RATE_WINDOW {
            *wrong = fresh;
        }
        wrong.count += 1;
        if wrong.count == limit {
            self.events.push(RelayEvent::GuesserBlocked { ip });
        }
    }
}

/// Run a [`RelayServer`] loop on a bound `socket` until `stop` becomes `true`, invoking
/// `on_event` for lifecycle logs.
pub fn run_udp(
    socket: UdpSocket,
    config: RelayServerConfig,
    stop: Arc<AtomicBool>,
    mut on_event: impl FnMut(RelayEvent),
) -> std::io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    let mut server = RelayServer::new(config);
    let mut buf = [0u8; MAX_DATAGRAM_BYTES + 64];
    let mut last_prune = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                let now = Instant::now();
                if len <= MAX_DATAGRAM_BYTES {
                    for (dest, packet) in server.handle_datagram(src, &buf[..len], now) {
                        drop(socket.send_to(&packet, dest));
                    }
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock
                        | ErrorKind::TimedOut
                        | ErrorKind::ConnectionReset
                        | ErrorKind::Interrupted
                ) => {}
            Err(err) => return Err(err),
        }

        let now = Instant::now();
        if now.saturating_duration_since(last_prune) >= Duration::from_secs(1) {
            server.prune_expired(now);
            last_prune = now;
        }
        for event in server.drain_events() {
            on_event(event);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    #[test]
    fn room_code_parses_case_insensitively_and_rejects_ambiguous_chars() {
        assert_eq!(RoomCode::parse(" k7qm ").unwrap().as_str(), "K7QM");
        assert_eq!(RoomCode::parse("abcd").unwrap().as_str(), "ABCD");
        for bad in [
            "", "ABC", "ABCDE", "AB0D", "AB1D", "ABOD", "ABID", "ABLD", "12.3",
        ] {
            assert_eq!(RoomCode::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn every_packet_variant_round_trips() {
        let code = RoomCode::parse("K7QM").unwrap();
        let packets = [
            RelayPacket::CreateRoom {
                protocol_id: 42,
                nonce: 99,
            },
            RelayPacket::RoomCreated {
                code,
                host_token: 0xDEAD_BEEF,
                nonce: 99,
            },
            RelayPacket::JoinRoom {
                code,
                protocol_id: 42,
                nonce: 7,
            },
            RelayPacket::JoinedRoom {
                code,
                peer_slot: 3,
                nonce: 7,
            },
            RelayPacket::JoinRejected {
                reason: JoinRejectReason::VersionMismatch,
                nonce: 7,
            },
            RelayPacket::Keepalive {
                code,
                token_or_slot: 123,
            },
            RelayPacket::CloseRoom {
                code,
                host_token: 456,
            },
            RelayPacket::DataFromHost {
                peer_slot: 2,
                payload: b"hello client",
            },
            RelayPacket::DataToHost {
                peer_slot: 2,
                payload: b"hello host",
            },
            RelayPacket::DataFromClient {
                payload: b"client bytes",
            },
            RelayPacket::DataToClient {
                payload: b"host bytes",
            },
        ];
        for packet in packets {
            let encoded = packet.to_bytes();
            assert_eq!(RelayPacket::decode(&encoded), Some(packet));
        }
        assert_eq!(RelayPacket::decode(b""), None);
        assert_eq!(RelayPacket::decode(b"XX\x01"), None);
        assert_eq!(RelayPacket::decode(b"SM\xFF"), None);
    }

    #[test]
    fn create_join_forward_and_close_flow() {
        let mut server = RelayServer::new(RelayServerConfig::default());
        let now = Instant::now();
        let host = addr(10_000);
        let client = addr(10_001);

        // Host creates room; duplicate nonce returns the exact same room & token.
        let create = RelayPacket::CreateRoom {
            protocol_id: 777,
            nonce: 1,
        }
        .to_bytes();
        let replies = server.handle_datagram(host, &create, now);
        assert_eq!(replies.len(), 1);
        let RelayPacket::RoomCreated {
            code,
            host_token,
            nonce: 1,
        } = RelayPacket::decode(&replies[0].1).unwrap()
        else {
            panic!("expected RoomCreated");
        };
        let retry = server.handle_datagram(host, &create, now);
        assert_eq!(retry, replies);
        assert_eq!(server.room_count(), 1);

        // Wrong version is rejected immediately.
        let bad_ver = RelayPacket::JoinRoom {
            code,
            protocol_id: 999,
            nonce: 2,
        }
        .to_bytes();
        let rej = server.handle_datagram(client, &bad_ver, now);
        assert_eq!(
            RelayPacket::decode(&rej[0].1),
            Some(RelayPacket::JoinRejected {
                reason: JoinRejectReason::VersionMismatch,
                nonce: 2,
            })
        );

        // Correct version joins and gets a slot; duplicate nonce is idempotent.
        let join = RelayPacket::JoinRoom {
            code,
            protocol_id: 777,
            nonce: 3,
        }
        .to_bytes();
        let joined = server.handle_datagram(client, &join, now);
        let RelayPacket::JoinedRoom {
            code: joined_code,
            peer_slot,
            nonce: 3,
        } = RelayPacket::decode(&joined[0].1).unwrap()
        else {
            panic!("expected JoinedRoom");
        };
        assert_eq!(joined_code, code);
        assert_eq!(server.handle_datagram(client, &join, now), joined);

        // Client -> Host forwarding tags the payload with peer_slot.
        let from_client = RelayPacket::DataFromClient { payload: b"ping" }.to_bytes();
        let to_host = server.handle_datagram(client, &from_client, now);
        assert_eq!(to_host.len(), 1);
        assert_eq!(to_host[0].0, host);
        assert_eq!(
            RelayPacket::decode(&to_host[0].1),
            Some(RelayPacket::DataToHost {
                peer_slot,
                payload: b"ping",
            })
        );

        // Host -> Client forwarding strips peer_slot and routes to client.
        let from_host = RelayPacket::DataFromHost {
            peer_slot,
            payload: b"pong",
        }
        .to_bytes();
        let to_client = server.handle_datagram(host, &from_host, now);
        assert_eq!(to_client.len(), 1);
        assert_eq!(to_client[0].0, client);
        assert_eq!(
            RelayPacket::decode(&to_client[0].1),
            Some(RelayPacket::DataToClient { payload: b"pong" })
        );

        // Wrong host_token cannot close the room; real host_token closes it.
        let bad_close = RelayPacket::CloseRoom {
            code,
            host_token: host_token ^ 1,
        }
        .to_bytes();
        server.handle_datagram(host, &bad_close, now);
        assert_eq!(server.room_count(), 1);

        let close = RelayPacket::CloseRoom { code, host_token }.to_bytes();
        server.handle_datagram(host, &close, now);
        assert_eq!(server.room_count(), 0);
    }

    #[test]
    fn room_full_and_idle_expiry_work() {
        let config = RelayServerConfig {
            max_peers_per_room: 1,
            host_idle_timeout: Duration::from_secs(10),
            client_idle_timeout: Duration::from_secs(5),
            ..RelayServerConfig::default()
        };
        let mut server = RelayServer::new(config);
        let t0 = Instant::now();
        let host = addr(20_000);
        let c1 = addr(20_001);
        let c2 = addr(20_002);

        let created = server.handle_datagram(
            host,
            &RelayPacket::CreateRoom {
                protocol_id: 1,
                nonce: 1,
            }
            .to_bytes(),
            t0,
        );
        let RelayPacket::RoomCreated {
            code, host_token, ..
        } = RelayPacket::decode(&created[0].1).unwrap()
        else {
            panic!("expected RoomCreated");
        };

        // First client fits; second is rejected as Full.
        let r1 = server.handle_datagram(
            c1,
            &RelayPacket::JoinRoom {
                code,
                protocol_id: 1,
                nonce: 10,
            }
            .to_bytes(),
            t0,
        );
        assert!(matches!(
            RelayPacket::decode(&r1[0].1),
            Some(RelayPacket::JoinedRoom { .. })
        ));
        let r2 = server.handle_datagram(
            c2,
            &RelayPacket::JoinRoom {
                code,
                protocol_id: 1,
                nonce: 11,
            }
            .to_bytes(),
            t0,
        );
        assert_eq!(
            RelayPacket::decode(&r2[0].1),
            Some(RelayPacket::JoinRejected {
                reason: JoinRejectReason::Full,
                nonce: 11,
            })
        );

        // Host keepalive keeps the room alive while c1 expires after 5s, freeing the slot for c2.
        let t6 = t0 + Duration::from_secs(6);
        server.handle_datagram(
            host,
            &RelayPacket::Keepalive {
                code,
                token_or_slot: host_token,
            }
            .to_bytes(),
            t6,
        );
        assert_eq!(server.prune_expired(t6), 0);
        let r2_retry = server.handle_datagram(
            c2,
            &RelayPacket::JoinRoom {
                code,
                protocol_id: 1,
                nonce: 12,
            }
            .to_bytes(),
            t6,
        );
        assert!(matches!(
            RelayPacket::decode(&r2_retry[0].1),
            Some(RelayPacket::JoinedRoom { .. })
        ));

        // After host stops sending for 10s, the whole room expires.
        assert_eq!(server.prune_expired(t6 + Duration::from_secs(11)), 1);
        assert_eq!(server.room_count(), 0);
    }

    /// Have `src` try to join `code`, and return why it was refused, if it was.
    fn try_join(
        server: &mut RelayServer,
        src: SocketAddr,
        code: RoomCode,
        nonce: u64,
        now: Instant,
    ) -> Option<JoinRejectReason> {
        let join = RelayPacket::JoinRoom {
            code,
            protocol_id: 1,
            nonce,
        };
        let replies = server.handle_datagram(src, &join.to_bytes(), now);
        match RelayPacket::decode(&replies[0].1).unwrap() {
            RelayPacket::JoinedRoom { .. } => None,
            RelayPacket::JoinRejected { reason, .. } => Some(reason),
            other => panic!("unexpected reply to a join: {other:?}"),
        }
    }

    /// A server with one room, its code, and a code no room has.
    fn server_with_room(now: Instant) -> (RelayServer, RoomCode, RoomCode) {
        let mut server = RelayServer::new(RelayServerConfig {
            host_idle_timeout: Duration::from_secs(600),
            client_idle_timeout: Duration::from_secs(600),
            ..RelayServerConfig::default()
        });
        let create = RelayPacket::CreateRoom {
            protocol_id: 1,
            nonce: 1,
        };
        server.handle_datagram(addr(30_000), &create.to_bytes(), now);
        let right = *server.rooms.keys().next().unwrap();
        let wrong = ["AAAA", "BBBB"]
            .map(|code| RoomCode::parse(code).unwrap())
            .into_iter()
            .find(|&code| code != right)
            .unwrap();
        (server, right, wrong)
    }

    #[test]
    fn too_many_wrong_codes_block_an_ip_from_joining_for_a_minute() {
        let t0 = Instant::now();
        let (mut server, right, wrong) = server_with_room(t0);
        let from = |ip: u8, port: u16| SocketAddr::from(([10, 0, 0, ip], port));
        // Someone behind the guesser's router, who's already playing.
        assert_eq!(try_join(&mut server, from(1, 1), right, 7, t0), None);

        for guess in 0..DEFAULT_WRONG_CODES_PER_MINUTE as u16 {
            // From a new port each time, which doesn't get around it.
            let refused = try_join(&mut server, from(1, 100 + guess), wrong, 1, t0);
            assert_eq!(refused, Some(JoinRejectReason::NotFound));
        }
        let blocked = Some(JoinRejectReason::TooManyWrongCodes);
        for code in [wrong, right] {
            assert_eq!(try_join(&mut server, from(1, 2), code, 1, t0), blocked);
        }
        let ip = from(1, 0).ip();
        let events: Vec<RelayEvent> = server.drain_events().collect();
        let logged = events
            .iter()
            .filter(|event| **event == RelayEvent::GuesserBlocked { ip })
            .count();
        assert_eq!(logged, 1, "{events:?}");

        // Nobody else is affected, nor whoever already joined.
        assert_eq!(try_join(&mut server, from(2, 1), right, 1, t0), None);
        assert_eq!(try_join(&mut server, from(1, 1), right, 7, t0), None);
        let data = RelayPacket::DataFromClient { payload: b"hi" }.to_bytes();
        assert_eq!(server.handle_datagram(from(1, 1), &data, t0).len(), 1);

        // Over a minute after the first wrong code, with or without pruning.
        let later = t0 + RATE_WINDOW;
        assert_eq!(try_join(&mut server, from(1, 2), right, 1, later), None);
        server.prune_expired(later);
        assert!(server.wrong_codes.is_empty());
    }

    #[test]
    fn wrong_codes_from_made_up_ips_dont_fill_the_memory() {
        let now = Instant::now();
        let (mut server, right, wrong) = server_with_room(now);
        for i in 0..MAX_TRACKED_GUESSERS as u32 + 100 {
            let src = SocketAddr::from((i.to_be_bytes(), 1));
            try_join(&mut server, src, wrong, 1, now);
        }
        assert_eq!(server.wrong_codes.len(), MAX_TRACKED_GUESSERS);
        // Players can still join.
        let player = SocketAddr::from(([200, 0, 0, 1], 1));
        assert_eq!(try_join(&mut server, player, right, 1, now), None);
    }

    #[test]
    fn client_data_packets_enforce_max_payload_so_host_forwarding_fits_datagram_cap() {
        let ok_payload = vec![0xAB; MAX_PAYLOAD_BYTES];
        let encoded_ok = RelayPacket::DataFromClient {
            payload: &ok_payload,
        }
        .to_bytes();
        assert_eq!(
            RelayPacket::decode(&encoded_ok),
            Some(RelayPacket::DataFromClient {
                payload: &ok_payload,
            })
        );
        // Forwarding that max payload to the host fits within MAX_DATAGRAM_BYTES.
        let to_host = RelayPacket::DataToHost {
            peer_slot: 1,
            payload: &ok_payload,
        }
        .to_bytes();
        assert_eq!(to_host.len(), MAX_DATAGRAM_BYTES);
        assert!(RelayPacket::decode(&to_host).is_some());

        // One byte over MAX_PAYLOAD_BYTES would overflow DataToHost (> 1400 B) and must be rejected.
        let too_big = vec![0xCD; MAX_PAYLOAD_BYTES + 1];
        let bad_from_client = RelayPacket::DataFromClient { payload: &too_big }.to_bytes();
        assert!(bad_from_client.len() <= MAX_DATAGRAM_BYTES);
        assert_eq!(RelayPacket::decode(&bad_from_client), None);

        let bad_to_client = RelayPacket::DataToClient { payload: &too_big }.to_bytes();
        assert!(bad_to_client.len() <= MAX_DATAGRAM_BYTES);
        assert_eq!(RelayPacket::decode(&bad_to_client), None);
    }

    #[test]
    fn host_sending_join_room_closes_its_room_instead_of_orphaning_it() {
        let mut server = RelayServer::new(RelayServerConfig::default());
        let now = Instant::now();
        let host_a = addr(30_000);
        let host_b = addr(30_001);

        let created_a = server.handle_datagram(
            host_a,
            &RelayPacket::CreateRoom {
                protocol_id: 1,
                nonce: 1,
            }
            .to_bytes(),
            now,
        );
        let RelayPacket::RoomCreated { code: code_a, .. } =
            RelayPacket::decode(&created_a[0].1).unwrap()
        else {
            panic!("expected RoomCreated");
        };
        let created_b = server.handle_datagram(
            host_b,
            &RelayPacket::CreateRoom {
                protocol_id: 1,
                nonce: 2,
            }
            .to_bytes(),
            now,
        );
        let RelayPacket::RoomCreated { code: code_b, .. } =
            RelayPacket::decode(&created_b[0].1).unwrap()
        else {
            panic!("expected RoomCreated");
        };
        assert_eq!(server.room_count(), 2);

        // host_a switches to joining host_b's room: room A must be cleanly closed, not orphaned.
        let joined = server.handle_datagram(
            host_a,
            &RelayPacket::JoinRoom {
                code: code_b,
                protocol_id: 1,
                nonce: 3,
            }
            .to_bytes(),
            now,
        );
        assert!(matches!(
            RelayPacket::decode(&joined[0].1),
            Some(RelayPacket::JoinedRoom { code, .. }) if code == code_b
        ));
        assert_eq!(server.room_count(), 1);
        assert!(!server.rooms.contains_key(&code_a));
    }

    #[test]
    fn create_history_is_bounded_under_spoofed_ip_flood() {
        let mut server = RelayServer::new(RelayServerConfig {
            max_creates_per_minute_per_ip: 5,
            ..RelayServerConfig::default()
        });
        let now = Instant::now();
        for i in 0..MAX_TRACKED_CREATORS as u32 {
            assert!(server.allow_create(IpAddr::V4(std::net::Ipv4Addr::from(i)), now));
        }
        assert_eq!(server.create_history.len(), MAX_TRACKED_CREATORS);
        assert!(!server.allow_create(
            IpAddr::V4(std::net::Ipv4Addr::from(MAX_TRACKED_CREATORS as u32)),
            now
        ));
        assert_eq!(server.create_history.len(), MAX_TRACKED_CREATORS);
    }
}
