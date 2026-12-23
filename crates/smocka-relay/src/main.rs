//! Standalone UDP relay binary for Smocka (`smocka-relay`).
//!
//! Run on a server with one open UDP port (e.g. `smocka-relay --bind 0.0.0.0:443`).

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use smocka_relay::{DEFAULT_MAX_ROOMS, RelayEvent, RelayServerConfig, run_udp};

const DEFAULT_BIND: &str = "0.0.0.0:443";

fn main() {
    let mut bind_str = DEFAULT_BIND.to_string();
    let mut max_rooms = DEFAULT_MAX_ROOMS;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                eprintln!(
                    "smocka-relay — lightweight UDP room-code relay for Smocka\n\n\
                     USAGE:\n    smocka-relay [--bind <ip:port>] [--max-rooms <n>]\n\n\
                     DEFAULTS:\n    --bind {DEFAULT_BIND}\n    --max-rooms {DEFAULT_MAX_ROOMS}"
                );
                return;
            }
            "--bind" => {
                bind_str = args.next().unwrap_or_else(|| {
                    eprintln!("--bind requires an ip:port value");
                    std::process::exit(2);
                });
            }
            "--max-rooms" => {
                let raw = args.next().unwrap_or_else(|| {
                    eprintln!("--max-rooms requires a number");
                    std::process::exit(2);
                });
                max_rooms = raw.parse().unwrap_or_else(|_| {
                    eprintln!("Invalid --max-rooms value: {raw}");
                    std::process::exit(2);
                });
            }
            other => {
                if let Some(val) = other.strip_prefix("--bind=") {
                    bind_str = val.to_string();
                } else if let Some(val) = other.strip_prefix("--max-rooms=") {
                    max_rooms = val.parse().unwrap_or_else(|_| {
                        eprintln!("Invalid --max-rooms value: {val}");
                        std::process::exit(2);
                    });
                } else {
                    eprintln!("Unknown argument: {other} (try --help)");
                    std::process::exit(2);
                }
            }
        }
    }

    let bind_addr: SocketAddr = bind_str.parse().unwrap_or_else(|err| {
        eprintln!("Invalid --bind address {bind_str:?}: {err}");
        std::process::exit(2);
    });
    let socket = UdpSocket::bind(bind_addr).unwrap_or_else(|err| {
        eprintln!("Failed to bind UDP socket on {bind_addr}: {err}");
        std::process::exit(1);
    });
    log(&format!(
        "smocka-relay listening on udp://{bind_addr} (max_rooms={max_rooms})"
    ));

    let config = RelayServerConfig {
        max_rooms,
        ..RelayServerConfig::default()
    };
    let stop = Arc::new(AtomicBool::new(false));
    if let Err(err) = run_udp(socket, config, stop, |event| match event {
        RelayEvent::RoomCreated { code, host } => {
            log(&format!("Room {code} created by {host}"));
        }
        RelayEvent::ClientJoined {
            code,
            client,
            peer_slot,
        } => {
            log(&format!("Room {code}: {client} joined as slot {peer_slot}"));
        }
        RelayEvent::RoomClosed { code, expired } => {
            let how = if expired { "expired" } else { "closed" };
            log(&format!("Room {code} {how}"));
        }
        RelayEvent::ClientExpired { code, peer_slot } => {
            log(&format!("Room {code}: slot {peer_slot} expired"));
        }
        RelayEvent::GuesserBlocked { ip } => {
            log(&format!(
                "{ip} sent too many wrong room codes: refusing its joins for now"
            ));
        }
    }) {
        eprintln!("Relay error: {err}");
        std::process::exit(1);
    }
}

fn log(message: &str) {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    eprintln!("[{secs}] {message}");
}
