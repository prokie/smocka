//! Lightyear 0.31 UDP relay transports (`RelayServerIo` and `RelayClientIo`) so players can host
//! and join online games with 4-letter room codes without port forwarding.
//!
//! `RelayServerIo` attaches to the same `HostServer` entity as `ServerUdpIo`, tagging its own
//! child `LinkOf` entities with [`RelayLinkOfIO`] so LAN/direct-IP and relayed internet players
//! share one lobby seamlessly.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use lightyear::core::time::Instant as LightyearInstant;
use lightyear::link::{
    Link, LinkReceiveSystems, LinkStart, LinkSystems, Linked, Linking, RecvPayload, Unlink,
    UnlinkReason, Unlinked,
};
use lightyear::prelude::{
    AppComponentExt, Disconnected, DisconnectedReason, Endpoint, LinkOf, NetworkTarget, Replicate,
};
use serde::{Deserialize, Serialize};
pub use smocka_relay::RoomCode;
use smocka_relay::{KEEPALIVE_INTERVAL, MAX_DATAGRAM_BYTES, MAX_PAYLOAD_BYTES, RelayPacket};

use crate::app_state::{AppState, SessionEndReason};
use crate::config::network::{DEFAULT_RELAY_PORT, PROTOCOL_ID};

const CONTROL_RETRY_INTERVAL: Duration = Duration::from_millis(250);
const HOST_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const CLIENT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// How Smocka finds the UDP relay server. Defaults to [`RelayConfig::disabled`] so headless tests
/// never reach out over the internet; `src/main.rs` enables [`DEFAULT_RELAY_ADDR`](crate::config::network::DEFAULT_RELAY_ADDR)
/// unless overridden by `--relay`.
#[derive(Resource, Debug, Clone, Default)]
pub struct RelayConfig {
    target: RelayTarget,
}

#[derive(Debug, Clone, Default)]
enum RelayTarget {
    #[default]
    Disabled,
    Resolved(SocketAddr),
    Pending {
        spec: String,
    },
    Resolving {
        spec: String,
        slot: Arc<Mutex<Option<Result<SocketAddr, String>>>>,
    },
}

/// Resolution status returned by [`RelayConfig::poll_addr`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayResolution {
    Disabled,
    Pending,
    Ready(SocketAddr),
    Failed(String),
}

impl RelayConfig {
    /// Disable the relay (LAN / direct IP only).
    pub fn disabled() -> Self {
        Self {
            target: RelayTarget::Disabled,
        }
    }

    /// Use an already-known relay socket address (e.g. `127.0.0.1:<port>` in tests).
    pub fn with_addr(addr: SocketAddr) -> Self {
        Self {
            target: RelayTarget::Resolved(addr),
        }
    }

    /// Parse a relay endpoint string (`"off"`, `"ip:port"`, `"host:port"`, or `"ip"`/`"host"`,
    /// which defaults to [`DEFAULT_RELAY_PORT`]). Hostnames are resolved asynchronously on
    /// `IoTaskPool` when [`poll_addr`](Self::poll_addr) is first called, so parsing never blocks or
    /// requires a running task pool.
    pub fn from_endpoint(spec: &str) -> Self {
        let trimmed = spec.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("off") {
            return Self::disabled();
        }
        if let Ok(addr) = trimmed.parse::<SocketAddr>() {
            return Self::with_addr(addr);
        }
        if let Ok(ip) = trimmed.parse::<IpAddr>() {
            return Self::with_addr(SocketAddr::new(ip, DEFAULT_RELAY_PORT));
        }
        let with_port = if trimmed.contains(':') {
            trimmed.to_string()
        } else {
            format!("{trimmed}:{DEFAULT_RELAY_PORT}")
        };
        if let Ok(addr) = with_port.parse::<SocketAddr>() {
            return Self::with_addr(addr);
        }
        Self {
            target: RelayTarget::Pending { spec: with_port },
        }
    }

    /// Whether a relay endpoint is configured (even if DNS resolution is still in flight).
    pub fn is_enabled(&self) -> bool {
        !matches!(self.target, RelayTarget::Disabled)
    }

    /// Human-readable target description for logs.
    pub fn describe(&self) -> String {
        match &self.target {
            RelayTarget::Disabled => "off".into(),
            RelayTarget::Resolved(addr) => addr.to_string(),
            RelayTarget::Pending { spec } | RelayTarget::Resolving { spec, .. } => spec.clone(),
        }
    }

    /// Check the current resolved address without blocking.
    pub fn poll_addr(&mut self) -> RelayResolution {
        if let RelayTarget::Pending { spec } = &self.target {
            let spec = spec.clone();
            let slot = Arc::new(Mutex::new(None));
            let bg_slot = Arc::clone(&slot);
            let lookup = spec.clone();
            IoTaskPool::get()
                .spawn(async move {
                    let result = resolve_host(&lookup);
                    if let Ok(mut guard) = bg_slot.lock() {
                        *guard = Some(result);
                    }
                })
                .detach();
            self.target = RelayTarget::Resolving { spec, slot };
            return RelayResolution::Pending;
        }
        match &self.target {
            RelayTarget::Disabled => RelayResolution::Disabled,
            RelayTarget::Resolved(addr) => RelayResolution::Ready(*addr),
            RelayTarget::Pending { .. } => RelayResolution::Pending,
            RelayTarget::Resolving { spec, slot } => {
                let finished = slot.lock().ok().and_then(|guard| guard.clone());
                match finished {
                    None => RelayResolution::Pending,
                    Some(Ok(addr)) => {
                        info!("Resolved relay {spec} -> {addr}");
                        self.target = RelayTarget::Resolved(addr);
                        RelayResolution::Ready(addr)
                    }
                    Some(Err(err)) => RelayResolution::Failed(err),
                }
            }
        }
    }
}

fn resolve_host(host_port: &str) -> Result<SocketAddr, String> {
    let mut addrs = host_port
        .to_socket_addrs()
        .map_err(|err| format!("Couldn't resolve relay {host_port}: {err}"))?;
    let mut fallback = None;
    for addr in &mut addrs {
        if addr.is_ipv4() {
            return Ok(addr);
        }
        if fallback.is_none() {
            fallback = Some(addr);
        }
    }
    fallback.ok_or_else(|| format!("Relay {host_port} resolved to no addresses"))
}

/// Host-local status of the relay room for the current hosted session.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub enum RelayRoomStatus {
    /// Not hosting via the relay.
    #[default]
    Idle,
    /// Resolving the relay address or waiting for `RoomCreated`.
    Connecting,
    /// Room is active and reachable via this 4-letter code.
    Ready(RoomCode),
    /// Relay couldn't be reached; hosting continues for LAN / direct IP.
    Unavailable(String),
}

/// Replicated 4-letter room code for the active session, spawned by the host once the relay
/// allocates a room so everyone in the lobby can see and copy it.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionRoomCode(pub [u8; 4]);

impl SessionRoomCode {
    pub fn new(code: RoomCode) -> Self {
        Self(code.as_bytes())
    }

    pub fn code(self) -> Option<RoomCode> {
        RoomCode::from_bytes(self.0)
    }
}

/// Marker on child `LinkOf` entities owned by [`RelayServerIo`], holding the relay-assigned
/// `peer_slot` so `RelayServerIo` and `ServerUdpIo` can share one `HostServer` endpoint.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayLinkOfIO(pub u16);

#[derive(Debug, Clone, Copy)]
enum PeerLinkStatus {
    Spawning(Entity),
    Spawned(Entity),
}

#[derive(Debug)]
enum HostRelayState {
    WaitingAddress {
        started: Instant,
    },
    Creating {
        relay_addr: SocketAddr,
        started: Instant,
        last_sent: Option<Instant>,
    },
    Active {
        relay_addr: SocketAddr,
        code: RoomCode,
        host_token: u64,
        last_sent: Instant,
    },
    Failed,
}

/// Host-side UDP relay transport attached to `HostServer` alongside `ServerUdpIo`.
#[derive(Component)]
pub struct RelayServerIo {
    socket: Option<UdpSocket>,
    nonce: u64,
    state: HostRelayState,
    peers: HashMap<u16, PeerLinkStatus>,
    send_buf: Vec<u8>,
}

impl RelayServerIo {
    pub fn new() -> std::io::Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket: Some(socket),
            nonce: rand::random(),
            state: HostRelayState::WaitingAddress {
                started: Instant::now(),
            },
            peers: HashMap::new(),
            send_buf: Vec::with_capacity(MAX_DATAGRAM_BYTES),
        })
    }

    /// Best-effort `CloseRoom` notification to the relay and socket shutdown.
    pub fn close_room(&mut self) {
        if let (
            Some(socket),
            HostRelayState::Active {
                relay_addr,
                code,
                host_token,
                ..
            },
        ) = (&self.socket, &self.state)
        {
            RelayPacket::CloseRoom {
                code: *code,
                host_token: *host_token,
            }
            .encode(&mut self.send_buf);
            drop(socket.send_to(&self.send_buf, *relay_addr));
            info!("Closed relay room {code}");
        }
        self.socket = None;
        self.state = HostRelayState::Failed;
    }
}

impl Drop for RelayServerIo {
    fn drop(&mut self) {
        self.close_room();
    }
}

#[derive(Debug)]
enum ClientRelayState {
    Idle,
    WaitingAddress {
        started: Instant,
    },
    Joining {
        relay_addr: SocketAddr,
        started: Instant,
        last_sent: Option<Instant>,
    },
    Joined {
        relay_addr: SocketAddr,
        peer_slot: u16,
        last_sent: Instant,
    },
    Failed,
}

/// Client-side UDP relay transport replacing `UdpIo` when joining by 4-letter [`RoomCode`].
#[derive(Component)]
#[require(Link)]
pub struct RelayClientIo {
    code: RoomCode,
    socket: Option<UdpSocket>,
    nonce: u64,
    state: ClientRelayState,
    send_buf: Vec<u8>,
}

impl RelayClientIo {
    pub fn new(code: RoomCode) -> Self {
        Self {
            code,
            socket: None,
            nonce: rand::random(),
            state: ClientRelayState::Idle,
            send_buf: Vec::with_capacity(MAX_DATAGRAM_BYTES),
        }
    }
}

/// Registers [`SessionRoomCode`] replication, [`RelayConfig`], [`RelayRoomStatus`], and the host
/// and client UDP relay transport systems.
pub struct RelayPlugin;

impl Plugin for RelayPlugin {
    fn build(&self, app: &mut App) {
        app.component::<SessionRoomCode>().replicate();
        app.init_resource::<RelayConfig>();
        app.init_resource::<RelayRoomStatus>();

        app.add_observer(relay_client_link);
        app.add_observer(relay_client_unlink);
        app.add_observer(relay_server_unlink);

        app.add_systems(Startup, warm_up_relay_lookup);
        app.add_systems(
            PreUpdate,
            (
                relay_server_receive.in_set(LinkSystems::Receive),
                relay_client_receive.in_set(LinkReceiveSystems::BufferToLink),
            ),
        );
        app.add_systems(
            PostUpdate,
            (relay_server_send, relay_client_send).in_set(LinkSystems::Send),
        );
    }
}

/// Kick off background DNS resolution for a hostname relay endpoint at app startup (while the
/// player is still on the menu) so slow DNS doesn't eat into the host/join handshake timeouts.
fn warm_up_relay_lookup(mut config: ResMut<RelayConfig>) {
    if IoTaskPool::try_get().is_some() {
        config.poll_addr();
    }
}

fn relay_server_unlink(
    trigger: On<Unlink>,
    mut servers: Query<&mut RelayServerIo>,
    mut status: ResMut<RelayRoomStatus>,
) {
    if let Ok(mut server) = servers.get_mut(trigger.entity) {
        server.close_room();
        *status = RelayRoomStatus::Idle;
    }
}

fn relay_server_receive(
    mut config: ResMut<RelayConfig>,
    mut status: ResMut<RelayRoomStatus>,
    mut servers: Query<(Entity, &mut RelayServerIo)>,
    mut links: Query<Option<&mut Link>>,
    mut commands: Commands,
) {
    let now = Instant::now();
    let mut buf = [0u8; MAX_DATAGRAM_BYTES];

    for (endpoint_entity, mut relay) in &mut servers {
        let relay = &mut *relay;
        let Some(socket) = relay.socket.as_ref() else {
            continue;
        };

        // Advance handshake / keepalive state machine.
        match relay.state {
            HostRelayState::WaitingAddress { started } => match config.poll_addr() {
                RelayResolution::Ready(addr) => {
                    relay.state = HostRelayState::Creating {
                        relay_addr: addr,
                        started: now,
                        last_sent: None,
                    };
                }
                RelayResolution::Pending => {
                    if now.saturating_duration_since(started) >= HOST_HANDSHAKE_TIMEOUT {
                        warn!("Timed out resolving relay address; hosting LAN only");
                        relay.state = HostRelayState::Failed;
                        *status =
                            RelayRoomStatus::Unavailable("Relay unreachable (LAN only)".into());
                    }
                    continue;
                }
                RelayResolution::Disabled => {
                    relay.state = HostRelayState::Failed;
                    *status = RelayRoomStatus::Idle;
                    continue;
                }
                RelayResolution::Failed(err) => {
                    warn!("{err}; hosting LAN only");
                    relay.state = HostRelayState::Failed;
                    *status = RelayRoomStatus::Unavailable("Relay unreachable (LAN only)".into());
                    continue;
                }
            },
            HostRelayState::Failed => continue,
            HostRelayState::Creating { .. } | HostRelayState::Active { .. } => {}
        }

        if let HostRelayState::Creating {
            relay_addr,
            started,
            ref mut last_sent,
        } = relay.state
        {
            if now.saturating_duration_since(started) >= HOST_HANDSHAKE_TIMEOUT {
                warn!("Relay at {relay_addr} did not respond; hosting LAN only");
                relay.state = HostRelayState::Failed;
                *status = RelayRoomStatus::Unavailable("Relay unreachable (LAN only)".into());
                continue;
            }
            let due = last_sent
                .is_none_or(|prev| now.saturating_duration_since(prev) >= CONTROL_RETRY_INTERVAL);
            if due {
                RelayPacket::CreateRoom {
                    protocol_id: PROTOCOL_ID,
                    nonce: relay.nonce,
                }
                .encode(&mut relay.send_buf);
                drop(socket.send_to(&relay.send_buf, relay_addr));
                *last_sent = Some(now);
            }
        } else if let HostRelayState::Active {
            relay_addr,
            code,
            host_token,
            ref mut last_sent,
        } = relay.state
            && now.saturating_duration_since(*last_sent) >= KEEPALIVE_INTERVAL
        {
            RelayPacket::Keepalive {
                code,
                token_or_slot: host_token,
            }
            .encode(&mut relay.send_buf);
            drop(socket.send_to(&relay.send_buf, relay_addr));
            *last_sent = now;
        }

        let expected_addr = match relay.state {
            HostRelayState::Creating { relay_addr, .. }
            | HostRelayState::Active { relay_addr, .. } => relay_addr,
            _ => continue,
        };

        loop {
            match socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    if src != expected_addr {
                        continue;
                    }
                    let Some(packet) = RelayPacket::decode(&buf[..len]) else {
                        continue;
                    };
                    match packet {
                        RelayPacket::RoomCreated {
                            code,
                            host_token,
                            nonce,
                        } if nonce == relay.nonce => {
                            if matches!(relay.state, HostRelayState::Creating { .. }) {
                                info!("Relay room {code} ready via {expected_addr}");
                                relay.state = HostRelayState::Active {
                                    relay_addr: expected_addr,
                                    code,
                                    host_token,
                                    last_sent: now,
                                };
                                *status = RelayRoomStatus::Ready(code);
                                commands.spawn((
                                    SessionRoomCode::new(code),
                                    DespawnOnEnter(AppState::MainMenu),
                                    Replicate::to_clients(NetworkTarget::All),
                                ));
                            }
                        }
                        RelayPacket::DataToHost { peer_slot, payload }
                            if matches!(relay.state, HostRelayState::Active { .. }) =>
                        {
                            let recv_payload = RecvPayload::from(payload);
                            match relay.peers.get(&peer_slot).copied() {
                                Some(PeerLinkStatus::Spawning(_)) => {}
                                Some(PeerLinkStatus::Spawned(entity)) => {
                                    match links.get_mut(entity) {
                                        Ok(Some(mut link)) => {
                                            link.recv.push(recv_payload, LightyearInstant::now());
                                        }
                                        _ => {
                                            // Stale child entity; remove so next packet respawns cleanly.
                                            relay.peers.remove(&peer_slot);
                                        }
                                    }
                                }
                                None => {
                                    let mut link = Link::default();
                                    link.recv.push(recv_payload, LightyearInstant::now());
                                    let entity = commands
                                        .spawn((
                                            LinkOf {
                                                endpoint: endpoint_entity,
                                            },
                                            link,
                                            Linked,
                                            RelayLinkOfIO(peer_slot),
                                        ))
                                        .id();
                                    debug!(
                                        "Relay peer slot {peer_slot} connected; spawned LinkOf {entity}"
                                    );
                                    relay
                                        .peers
                                        .insert(peer_slot, PeerLinkStatus::Spawning(entity));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::ConnectionReset => continue,
                Err(err) => {
                    error!("Error receiving from relay: {err}");
                    break;
                }
            }
        }

        relay.peers.retain(|_, entry| match *entry {
            PeerLinkStatus::Spawning(entity) => {
                *entry = PeerLinkStatus::Spawned(entity);
                true
            }
            PeerLinkStatus::Spawned(entity) => links.get(entity).is_ok(),
        });
    }
}

fn relay_server_send(
    mut servers: Query<(&mut RelayServerIo, &Endpoint)>,
    mut links: Query<(&mut Link, &RelayLinkOfIO)>,
) {
    let now = Instant::now();
    for (mut relay, endpoint) in &mut servers {
        let relay = &mut *relay;
        let (Some(socket), HostRelayState::Active { relay_addr, .. }) =
            (relay.socket.as_ref(), &relay.state)
        else {
            continue;
        };
        let relay_addr = *relay_addr;
        let mut sent_any = false;

        for &peer_entity in endpoint.collection() {
            let Ok((mut link, RelayLinkOfIO(peer_slot))) = links.get_mut(peer_entity) else {
                continue;
            };
            for payload in link.send.drain() {
                if payload.len() > MAX_PAYLOAD_BYTES {
                    warn!(
                        "Dropping oversized host packet ({} B > {MAX_PAYLOAD_BYTES} B) for relay slot {peer_slot}",
                        payload.len()
                    );
                    continue;
                }
                RelayPacket::DataFromHost {
                    peer_slot: *peer_slot,
                    payload: payload.as_ref(),
                }
                .encode(&mut relay.send_buf);
                if let Err(err) = socket.send_to(&relay.send_buf, relay_addr) {
                    error!("Error sending relay packet to {relay_addr}: {err}");
                } else {
                    sent_any = true;
                }
            }
        }

        if sent_any
            && let HostRelayState::Active {
                ref mut last_sent, ..
            } = relay.state
        {
            *last_sent = now;
        }
    }
}

fn relay_client_link(
    trigger: On<LinkStart>,
    mut query: Query<&mut RelayClientIo, (Without<Linking>, Without<Linked>)>,
    mut commands: Commands,
) -> Result {
    if let Ok(mut relay) = query.get_mut(trigger.entity) {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;
        relay.socket = Some(socket);
        relay.nonce = rand::random();
        relay.state = ClientRelayState::WaitingAddress {
            started: Instant::now(),
        };
        info!("Joining relay room {}", relay.code);
        commands.entity(trigger.entity).insert(Linking);
    }
    Ok(())
}

fn relay_client_unlink(
    trigger: On<Unlink>,
    mut query: Query<&mut RelayClientIo, Without<Unlinked>>,
) {
    if let Ok(mut relay) = query.get_mut(trigger.entity) {
        relay.socket = None;
        relay.state = ClientRelayState::Idle;
    }
}

fn fail_relay_client(
    commands: &mut Commands,
    entity: Entity,
    reason: &mut Option<ResMut<SessionEndReason>>,
    friendly: String,
    technical: String,
) {
    warn!("Relay join failed: {technical}");
    if let Some(reason) = reason.as_mut() {
        reason.0 = Some(friendly);
    }
    commands.trigger(Unlink {
        entity,
        reason: UnlinkReason::TransportError(technical.clone()),
    });
    commands.entity(entity).insert(Disconnected {
        reason: DisconnectedReason::TransportError(technical),
    });
}

type RelayClientParts = (Entity, &'static mut Link, &'static mut RelayClientIo);
type ActiveRelayClient = Or<(With<Linking>, With<Linked>)>;

fn relay_client_receive(
    mut config: ResMut<RelayConfig>,
    mut reason: Option<ResMut<SessionEndReason>>,
    mut query: Query<RelayClientParts, ActiveRelayClient>,
    mut commands: Commands,
) {
    let now = Instant::now();
    let mut buf = [0u8; MAX_DATAGRAM_BYTES];

    for (entity, mut link, mut relay) in &mut query {
        let relay = &mut *relay;
        let Some(socket) = relay.socket.as_ref() else {
            continue;
        };

        match relay.state {
            ClientRelayState::WaitingAddress { started } => match config.poll_addr() {
                RelayResolution::Ready(addr) => {
                    relay.state = ClientRelayState::Joining {
                        relay_addr: addr,
                        started: now,
                        last_sent: None,
                    };
                }
                RelayResolution::Pending => {
                    if now.saturating_duration_since(started) >= CLIENT_HANDSHAKE_TIMEOUT {
                        relay.state = ClientRelayState::Failed;
                        fail_relay_client(
                            &mut commands,
                            entity,
                            &mut reason,
                            "Couldn't reach the relay server. Check your internet connection."
                                .into(),
                            "Relay DNS resolution timed out".into(),
                        );
                    }
                    continue;
                }
                RelayResolution::Disabled => {
                    relay.state = ClientRelayState::Failed;
                    fail_relay_client(
                        &mut commands,
                        entity,
                        &mut reason,
                        "Room codes are disabled (--relay=off). Use an IP address instead.".into(),
                        "Relay disabled".into(),
                    );
                    continue;
                }
                RelayResolution::Failed(err) => {
                    relay.state = ClientRelayState::Failed;
                    fail_relay_client(
                        &mut commands,
                        entity,
                        &mut reason,
                        "Couldn't reach the relay server. Check your internet connection.".into(),
                        err,
                    );
                    continue;
                }
            },
            ClientRelayState::Idle | ClientRelayState::Failed => continue,
            ClientRelayState::Joining { .. } | ClientRelayState::Joined { .. } => {}
        }

        if let ClientRelayState::Joining {
            relay_addr,
            started,
            ref mut last_sent,
        } = relay.state
        {
            if now.saturating_duration_since(started) >= CLIENT_HANDSHAKE_TIMEOUT {
                relay.state = ClientRelayState::Failed;
                fail_relay_client(
                    &mut commands,
                    entity,
                    &mut reason,
                    "Couldn't reach the relay server. Check your internet connection.".into(),
                    format!("Relay {relay_addr} join timed out"),
                );
                continue;
            }
            let due = last_sent
                .is_none_or(|prev| now.saturating_duration_since(prev) >= CONTROL_RETRY_INTERVAL);
            if due {
                RelayPacket::JoinRoom {
                    code: relay.code,
                    protocol_id: PROTOCOL_ID,
                    nonce: relay.nonce,
                }
                .encode(&mut relay.send_buf);
                drop(socket.send_to(&relay.send_buf, relay_addr));
                *last_sent = Some(now);
            }
        } else if let ClientRelayState::Joined {
            relay_addr,
            peer_slot,
            ref mut last_sent,
        } = relay.state
            && now.saturating_duration_since(*last_sent) >= KEEPALIVE_INTERVAL
        {
            RelayPacket::Keepalive {
                code: relay.code,
                token_or_slot: u64::from(peer_slot),
            }
            .encode(&mut relay.send_buf);
            drop(socket.send_to(&relay.send_buf, relay_addr));
            *last_sent = now;
        }

        let expected_addr = match relay.state {
            ClientRelayState::Joining { relay_addr, .. }
            | ClientRelayState::Joined { relay_addr, .. } => relay_addr,
            _ => continue,
        };

        loop {
            match socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    if src != expected_addr {
                        continue;
                    }
                    let Some(packet) = RelayPacket::decode(&buf[..len]) else {
                        continue;
                    };
                    match packet {
                        RelayPacket::JoinedRoom {
                            code,
                            peer_slot,
                            nonce,
                        } if nonce == relay.nonce && code == relay.code => {
                            if matches!(relay.state, ClientRelayState::Joining { .. }) {
                                info!(
                                    "Joined relay room {code} (slot {peer_slot}) via {expected_addr}"
                                );
                                relay.state = ClientRelayState::Joined {
                                    relay_addr: expected_addr,
                                    peer_slot,
                                    last_sent: now,
                                };
                                commands.entity(entity).insert(Linked);
                            }
                        }
                        RelayPacket::JoinRejected {
                            reason: reject,
                            nonce,
                        } if nonce == relay.nonce => {
                            relay.state = ClientRelayState::Failed;
                            fail_relay_client(
                                &mut commands,
                                entity,
                                &mut reason,
                                reject.describe().into(),
                                format!("Relay rejected join to {}: {reject:?}", relay.code),
                            );
                            break;
                        }
                        RelayPacket::DataToClient { payload }
                            if matches!(relay.state, ClientRelayState::Joined { .. }) =>
                        {
                            link.recv
                                .push(RecvPayload::from(payload), LightyearInstant::now());
                        }
                        _ => {}
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::ConnectionReset => continue,
                Err(err) => {
                    error!("Error receiving from relay: {err}");
                    break;
                }
            }
        }
    }
}

fn relay_client_send(mut query: Query<(&mut Link, &mut RelayClientIo), With<Linked>>) {
    let now = Instant::now();
    for (mut link, mut relay) in &mut query {
        let relay = &mut *relay;
        let (Some(socket), ClientRelayState::Joined { relay_addr, .. }) =
            (relay.socket.as_ref(), &relay.state)
        else {
            continue;
        };
        let relay_addr = *relay_addr;
        let mut sent_any = false;
        for payload in link.send.drain() {
            if payload.len() > MAX_PAYLOAD_BYTES {
                warn!(
                    "Dropping oversized client packet ({} B > {MAX_PAYLOAD_BYTES} B)",
                    payload.len()
                );
                continue;
            }
            RelayPacket::DataFromClient {
                payload: payload.as_ref(),
            }
            .encode(&mut relay.send_buf);
            if let Err(err) = socket.send_to(&relay.send_buf, relay_addr) {
                error!("Error sending relay packet to {relay_addr}: {err}");
            } else {
                sent_any = true;
            }
        }
        if sent_any
            && let ClientRelayState::Joined {
                ref mut last_sent, ..
            } = relay.state
        {
            *last_sent = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6};

    use super::{DEFAULT_RELAY_PORT, RelayConfig, RelayResolution};

    #[test]
    fn from_endpoint_handles_off_ipv4_ipv6_and_hostnames_without_task_pool() {
        assert!(!RelayConfig::from_endpoint("").is_enabled());
        assert!(!RelayConfig::from_endpoint("off").is_enabled());
        assert!(!RelayConfig::from_endpoint(" OFF ").is_enabled());

        let mut ipv4_bare = RelayConfig::from_endpoint("127.0.0.1");
        assert_eq!(
            ipv4_bare.poll_addr(),
            RelayResolution::Ready(SocketAddr::from(([127, 0, 0, 1], DEFAULT_RELAY_PORT)))
        );

        let mut ipv4_port = RelayConfig::from_endpoint("127.0.0.1:41234");
        assert_eq!(
            ipv4_port.poll_addr(),
            RelayResolution::Ready(SocketAddr::from(([127, 0, 0, 1], 41234)))
        );

        let mut ipv6_bare = RelayConfig::from_endpoint("::1");
        assert_eq!(
            ipv6_bare.poll_addr(),
            RelayResolution::Ready(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::LOCALHOST,
                DEFAULT_RELAY_PORT,
                0,
                0
            )))
        );

        let mut ipv6_port = RelayConfig::from_endpoint("[::1]:41234");
        assert_eq!(
            ipv6_port.poll_addr(),
            RelayResolution::Ready(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::LOCALHOST,
                41234,
                0,
                0
            )))
        );

        let hostname = RelayConfig::from_endpoint("relay.example.com");
        assert!(hostname.is_enabled());
        assert_eq!(
            hostname.describe(),
            format!("relay.example.com:{DEFAULT_RELAY_PORT}")
        );
    }

    #[test]
    fn relay_plugin_starts_hostname_resolution_at_startup() {
        use bevy::prelude::*;

        use super::RelayTarget;
        use crate::network::NetworkPlugin;

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
        ));
        app.insert_resource(RelayConfig::from_endpoint("relay.invalid:443"));
        app.finish();
        app.cleanup();
        app.update();

        let config = app.world().resource::<RelayConfig>();
        assert!(
            !matches!(config.target, RelayTarget::Pending { .. }),
            "hostname lookup should kick off in Startup, not wait for Host/Join"
        );
    }
}
