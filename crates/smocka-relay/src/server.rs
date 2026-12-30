//! In-memory room allocation and packet-forwarding state machine for the Smocka UDP relay.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use rand::RngExt;

use crate::protocol::{JoinRejectReason, MAX_DATAGRAM_BYTES, RelayPacket, RoomCode};
use crate::rate_limit::{DEFAULT_CREATES_PER_MINUTE, DEFAULT_WRONG_CODES_PER_MINUTE, RateLimiter};

/// Default maximum simultaneous active rooms on a relay server.
pub const DEFAULT_MAX_ROOMS: usize = 256;

/// Default maximum remote joiners allowed in a single room (matches Smocka's 8-player cap).
pub const DEFAULT_MAX_PEERS_PER_ROOM: usize = 8;

/// Default time without host traffic before a room expires.
pub const DEFAULT_HOST_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Default time without joiner traffic before that joiner's slot is reclaimed.
pub const DEFAULT_CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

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
/// token randomness) so it can be unit-tested directly or driven by [`crate::run_udp`].
pub struct RelayServer {
    config: RelayServerConfig,
    rooms: HashMap<RoomCode, Room>,
    routes: HashMap<SocketAddr, Route>,
    limiter: RateLimiter,
    events: Vec<RelayEvent>,
}

impl RelayServer {
    pub fn new(config: RelayServerConfig) -> Self {
        Self {
            config,
            rooms: HashMap::new(),
            routes: HashMap::new(),
            limiter: RateLimiter::default(),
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

    /// Process one incoming UDP datagram from `src` at time `now`, encoding any outgoing datagrams
    /// into the caller's reusable `send_buf` and passing `(destination, encoded_bytes)` to `emit`.
    pub fn handle_datagram_into(
        &mut self,
        src: SocketAddr,
        bytes: &[u8],
        now: Instant,
        send_buf: &mut Vec<u8>,
        mut emit: impl FnMut(SocketAddr, &[u8]),
    ) {
        let Some(packet) = RelayPacket::decode(bytes) else {
            return;
        };
        let mut reply = |dest: SocketAddr, packet: &RelayPacket<'_>| {
            packet.encode(send_buf);
            emit(dest, send_buf);
        };
        match packet {
            RelayPacket::CreateRoom { protocol_id, nonce } => {
                self.on_create_room(src, protocol_id, nonce, now, &mut reply);
            }
            RelayPacket::JoinRoom {
                code,
                protocol_id,
                nonce,
            } => {
                self.on_join_room(src, code, protocol_id, nonce, now, &mut reply);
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
                self.on_data_from_host(src, peer_slot, payload, now, &mut reply);
            }
            RelayPacket::DataFromClient { payload } => {
                self.on_data_from_client(src, payload, now, &mut reply);
            }
            // Server-to-peer tags are ignored if sent to the relay.
            RelayPacket::RoomCreated { .. }
            | RelayPacket::JoinedRoom { .. }
            | RelayPacket::JoinRejected { .. }
            | RelayPacket::DataToHost { .. }
            | RelayPacket::DataToClient { .. } => {}
        }
    }

    /// Process one incoming UDP datagram from `src` at time `now` and return zero or more outgoing
    /// `(destination, bytes)` datagrams to send.
    pub fn handle_datagram(
        &mut self,
        src: SocketAddr,
        bytes: &[u8],
        now: Instant,
    ) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut out = Vec::new();
        let mut buf = Vec::with_capacity(MAX_DATAGRAM_BYTES.min(bytes.len() + 32));
        self.handle_datagram_into(src, bytes, now, &mut buf, |dest, packet| {
            out.push((dest, packet.to_vec()));
        });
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
        self.limiter.prune_expired(now);
        removed
    }

    /// Detach any prior host or client route on `src` cleanly without orphaning a room.
    fn detach_route(&mut self, src: SocketAddr) {
        match self.routes.get(&src).copied() {
            Some(Route::Host { code }) => {
                self.remove_room(code, false);
            }
            Some(Route::Client { code, peer_slot }) => {
                self.routes.remove(&src);
                if let Some(room) = self.rooms.get_mut(&code) {
                    room.peers.remove(&peer_slot);
                }
            }
            None => {}
        }
    }

    fn on_create_room(
        &mut self,
        src: SocketAddr,
        protocol_id: u64,
        nonce: u64,
        now: Instant,
        reply: &mut impl FnMut(SocketAddr, &RelayPacket<'_>),
    ) {
        // Idempotent retry: same host socket + nonce returns the already-created room.
        if let Some(Route::Host { code }) = self.routes.get(&src).copied()
            && let Some(room) = self.rooms.get_mut(&code)
            && room.host_addr == src
            && room.host_nonce == nonce
        {
            room.host_last_seen = now;
            reply(
                src,
                &RelayPacket::RoomCreated {
                    code,
                    host_token: room.host_token,
                    nonce,
                },
            );
            return;
        }

        self.detach_route(src);

        if self.rooms.len() >= self.config.max_rooms
            || !self
                .limiter
                .allow_create(src.ip(), now, self.config.max_creates_per_minute_per_ip)
        {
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
        reply(
            src,
            &RelayPacket::RoomCreated {
                code,
                host_token,
                nonce,
            },
        );
    }

    fn on_join_room(
        &mut self,
        src: SocketAddr,
        code: RoomCode,
        protocol_id: u64,
        nonce: u64,
        now: Instant,
        reply: &mut impl FnMut(SocketAddr, &RelayPacket<'_>),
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
            reply(
                src,
                &RelayPacket::JoinedRoom {
                    code,
                    peer_slot,
                    nonce,
                },
            );
            return;
        }

        // Before looking the code up, so a blocked guesser can't tell a right one from a wrong one.
        if self.limiter.is_blocked_guesser(
            src.ip(),
            now,
            self.config.max_wrong_codes_per_minute_per_ip,
        ) {
            reply(
                src,
                &RelayPacket::JoinRejected {
                    reason: JoinRejectReason::TooManyWrongCodes,
                    nonce,
                },
            );
            return;
        }

        self.detach_route(src);

        let Some(room) = self.rooms.get_mut(&code) else {
            reply(
                src,
                &RelayPacket::JoinRejected {
                    reason: JoinRejectReason::NotFound,
                    nonce,
                },
            );
            if self.limiter.count_wrong_code(
                src.ip(),
                now,
                self.config.max_wrong_codes_per_minute_per_ip,
            ) {
                self.events
                    .push(RelayEvent::GuesserBlocked { ip: src.ip() });
            }
            return;
        };

        if room.protocol_id != protocol_id {
            reply(
                src,
                &RelayPacket::JoinRejected {
                    reason: JoinRejectReason::VersionMismatch,
                    nonce,
                },
            );
            return;
        }

        if room.peers.len() >= self.config.max_peers_per_room {
            reply(
                src,
                &RelayPacket::JoinRejected {
                    reason: JoinRejectReason::Full,
                    nonce,
                },
            );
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
        reply(
            src,
            &RelayPacket::JoinedRoom {
                code,
                peer_slot: slot,
                nonce,
            },
        );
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
        reply: &mut impl FnMut(SocketAddr, &RelayPacket<'_>),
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
        reply(peer.addr, &RelayPacket::DataToClient { payload });
    }

    fn on_data_from_client(
        &mut self,
        src: SocketAddr,
        payload: &[u8],
        now: Instant,
        reply: &mut impl FnMut(SocketAddr, &RelayPacket<'_>),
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
        reply(
            room.host_addr,
            &RelayPacket::DataToHost { peer_slot, payload },
        );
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

    #[cfg(test)]
    pub(crate) fn first_room_code(&self) -> Option<RoomCode> {
        self.rooms.keys().next().copied()
    }

    #[cfg(test)]
    pub(crate) fn contains_room(&self, code: &RoomCode) -> bool {
        self.rooms.contains_key(code)
    }

    #[cfg(test)]
    pub(crate) fn allow_create_for_test(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.limiter
            .allow_create(ip, now, self.config.max_creates_per_minute_per_ip)
    }

    #[cfg(test)]
    pub(crate) fn tracked_creators(&self) -> usize {
        self.limiter.tracked_creators()
    }

    #[cfg(test)]
    pub(crate) fn tracked_guessers(&self) -> usize {
        self.limiter.tracked_guessers()
    }
}
