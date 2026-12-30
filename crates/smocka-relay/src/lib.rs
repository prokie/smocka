//! Lightweight UDP room-code relay protocol and stateless packet forwarder for Smocka.
//!
//! Both hosts and joiners make outbound UDP connections to the relay, so players can host and join
//! online games with 4-letter room codes without router port forwarding. Lightyear's own Netcode
//! payloads travel opaquely inside [`RelayPacket::DataFromHost`], [`RelayPacket::DataToHost`],
//! [`RelayPacket::DataFromClient`], and [`RelayPacket::DataToClient`].

mod protocol;
mod rate_limit;
mod server;
mod udp;

pub use protocol::{
    JoinRejectReason, KEEPALIVE_INTERVAL, MAGIC, MAX_DATAGRAM_BYTES, MAX_PAYLOAD_BYTES,
    RelayPacket, RoomCode,
};
pub use rate_limit::{DEFAULT_CREATES_PER_MINUTE, DEFAULT_WRONG_CODES_PER_MINUTE};
pub use server::{
    DEFAULT_CLIENT_IDLE_TIMEOUT, DEFAULT_HOST_IDLE_TIMEOUT, DEFAULT_MAX_PEERS_PER_ROOM,
    DEFAULT_MAX_ROOMS, RelayEvent, RelayServer, RelayServerConfig,
};
pub use udp::run_udp;

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, SocketAddr};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::rate_limit::{MAX_TRACKED_CREATORS, MAX_TRACKED_GUESSERS, RATE_WINDOW};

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
        let right = server.first_room_code().unwrap();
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
        assert_eq!(server.tracked_guessers(), 0);
    }

    #[test]
    fn wrong_codes_from_made_up_ips_dont_fill_the_memory() {
        let now = Instant::now();
        let (mut server, right, wrong) = server_with_room(now);
        for i in 0..MAX_TRACKED_GUESSERS as u32 + 100 {
            let src = SocketAddr::from((i.to_be_bytes(), 1));
            try_join(&mut server, src, wrong, 1, now);
        }
        assert_eq!(server.tracked_guessers(), MAX_TRACKED_GUESSERS);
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
        assert!(!server.contains_room(&code_a));
    }

    #[test]
    fn create_history_is_bounded_under_spoofed_ip_flood() {
        let mut server = RelayServer::new(RelayServerConfig {
            max_creates_per_minute_per_ip: 5,
            ..RelayServerConfig::default()
        });
        let now = Instant::now();
        for i in 0..MAX_TRACKED_CREATORS as u32 {
            assert!(server.allow_create_for_test(IpAddr::V4(std::net::Ipv4Addr::from(i)), now));
        }
        assert_eq!(server.tracked_creators(), MAX_TRACKED_CREATORS);
        assert!(!server.allow_create_for_test(
            IpAddr::V4(std::net::Ipv4Addr::from(MAX_TRACKED_CREATORS as u32)),
            now
        ));
        assert_eq!(server.tracked_creators(), MAX_TRACKED_CREATORS);
    }
}
