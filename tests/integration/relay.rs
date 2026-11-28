//! End-to-end integration tests for the UDP room-code relay: a real `smocka-relay` server bound
//! to `127.0.0.1:0`, hosting + joining by 4-letter code, simultaneous LAN + internet joiners,
//! rejection errors, and switching between relay and direct IP on the reused client entity.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bevy::prelude::*;
use smocka::app_state::{AppState, SessionEndReason};
use smocka::network::{JoinRoomSession, RelayConfig, RelayRoomStatus, RoomCode, SessionRoomCode};
use smocka::session::SessionPhase;
use smocka_relay::{RelayServerConfig, run_udp};

use crate::common::{TestApp, update_until_within};

struct TestRelay {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TestRelay {
    fn start() -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind test relay");
        let addr = socket.local_addr().expect("relay local_addr");
        let stop = Arc::new(AtomicBool::new(false));
        let bg_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            drop(run_udp(
                socket,
                RelayServerConfig::default(),
                bg_stop,
                |_| {},
            ));
        });
        Self {
            addr,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for TestRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            drop(handle.join());
        }
    }
}

fn relayed_app(relay_addr: SocketAddr) -> TestApp {
    let mut app = TestApp::new();
    app.0
        .world_mut()
        .insert_resource(RelayConfig::with_addr(relay_addr));
    app
}

fn room_code(app: &mut TestApp) -> Option<RoomCode> {
    match app.0.world().resource::<RelayRoomStatus>() {
        RelayRoomStatus::Ready(code) => Some(*code),
        _ => None,
    }
}

fn replicated_room_code(app: &mut TestApp) -> Option<RoomCode> {
    app.0
        .world_mut()
        .query::<&SessionRoomCode>()
        .iter(app.0.world())
        .find_map(|c| c.code())
}

#[test]
fn host_gets_room_code_and_relayed_and_direct_joiners_share_one_lobby() {
    let relay = TestRelay::start();
    let mut host = relayed_app(relay.addr);
    let direct_addr = host.start_hosting();

    update_until_within(&mut [&mut host], Duration::from_secs(3), |apps| {
        apps[0].app_state() == AppState::InSession && room_code(apps[0]).is_some()
    });
    let code = room_code(&mut host).expect("host should have a room code");

    // Internet joiner connects purely via the 4-letter room code.
    let mut internet = relayed_app(relay.addr);
    JoinRoomSession { code }
        .apply(internet.0.world_mut())
        .expect("start relayed join");

    // Direct LAN joiner connects to the same host by IP:port at the same time.
    let mut lan = TestApp::join(direct_addr);

    update_until_within(
        &mut [&mut host, &mut internet, &mut lan],
        Duration::from_secs(5),
        |apps| {
            apps.iter_mut().all(|app| {
                app.app_state() == AppState::InSession
                    && app.phase() == Some(SessionPhase::Lobby)
                    && app.players() == 3
                    && replicated_room_code(app) == Some(code)
            })
        },
    );
}

#[test]
fn joining_an_unknown_room_code_returns_to_menu_with_room_not_found() {
    let relay = TestRelay::start();
    let mut client = relayed_app(relay.addr);
    let bogus = RoomCode::parse("ZZZZ").unwrap();
    JoinRoomSession { code: bogus }
        .apply(client.0.world_mut())
        .expect("start relayed join");

    update_until_within(&mut [&mut client], Duration::from_secs(3), |apps| {
        apps[0].app_state() == AppState::MainMenu
    });
    let reason = client
        .0
        .world()
        .resource::<SessionEndReason>()
        .0
        .clone()
        .unwrap_or_default();
    assert!(
        reason.contains("Room not found"),
        "expected room-not-found reason, got: {reason:?}"
    );
}

#[test]
fn client_can_switch_from_relay_join_to_direct_ip_join() {
    let relay = TestRelay::start();
    let mut host = relayed_app(relay.addr);
    let direct_addr = host.start_hosting();

    update_until_within(&mut [&mut host], Duration::from_secs(3), |apps| {
        room_code(apps[0]).is_some()
    });
    let code = room_code(&mut host).unwrap();

    // First join via relay.
    let mut client = relayed_app(relay.addr);
    JoinRoomSession { code }
        .apply(client.0.world_mut())
        .expect("start relayed join");
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(5),
        |apps| apps[1].app_state() == AppState::InSession && apps[0].players() == 2,
    );

    // Leave, then rejoin the same host via direct IP on the reused client entity.
    client.leave();
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(3),
        |apps| apps[1].app_state() == AppState::MainMenu && apps[0].players() == 1,
    );

    client.start_joining(direct_addr);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(5),
        |apps| apps[1].app_state() == AppState::InSession && apps[0].players() == 2,
    );
}
