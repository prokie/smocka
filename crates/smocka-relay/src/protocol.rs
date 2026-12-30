//! Wire protocol types, room codes, and packet encoding/decoding for the Smocka UDP relay.

use std::fmt;
use std::time::Duration;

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
