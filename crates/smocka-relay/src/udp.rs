//! Blocking UDP socket driver for [`RelayServer`].

use std::io::ErrorKind;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::protocol::MAX_DATAGRAM_BYTES;
use crate::server::{RelayEvent, RelayServer, RelayServerConfig};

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
    let mut recv_buf = [0u8; MAX_DATAGRAM_BYTES + 64];
    let mut send_buf = Vec::with_capacity(MAX_DATAGRAM_BYTES);
    let mut last_prune = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut recv_buf) {
            Ok((len, src)) => {
                let now = Instant::now();
                if len <= MAX_DATAGRAM_BYTES {
                    server.handle_datagram_into(
                        src,
                        &recv_buf[..len],
                        now,
                        &mut send_buf,
                        |dest, packet| {
                            drop(socket.send_to(packet, dest));
                        },
                    );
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
