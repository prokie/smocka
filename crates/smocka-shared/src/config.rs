//! Settings shared by the whole game: networking, the session's screens, parties and the virtual
//! screen. Each minigame keeps its own in its folder, such as `minigames::racing::config`.

pub mod network {
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
    use std::time::Duration;

    pub const TICK_RATE: f64 = 128.0;
    pub const SEND_INTERVAL: Duration = Duration::from_nanos((2.0 * 1e9 / TICK_RATE) as u64);

    /// UDP port the host listens on, and the port joiners use if they don't give one.
    pub const SERVER_PORT: u16 = 5000;
    /// UDP port hosts listen on for LAN discovery probes (and clients probe on the local network).
    pub const LAN_DISCOVERY_PORT: u16 = 5001;
    /// Where the host listens: every network interface, so players on the same network can join.
    pub const HOST_ADDR: SocketAddr =
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, SERVER_PORT));
    /// The address the menu suggests joining: a host on this machine.
    pub const SERVER_ADDR: SocketAddr =
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, SERVER_PORT));

    /// Default UDP port for the Smocka room-code relay server.
    pub const DEFAULT_RELAY_PORT: u16 = 443;
    /// Default relay server used for 4-letter room codes when hosting or joining online.
    pub const DEFAULT_RELAY_ADDR: &str = "tallunden.duckdns.org:443";

    /// This build's version, from `Cargo.toml`. Shown in the main menu.
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// Must match between host and joining clients, or the host ignores the join (which then
    /// times out). Derived from [`VERSION`], so players on different versions can't play
    /// together: another version may register replicated components differently and break in
    /// confusing ways. Bump the version in `Cargo.toml` for every release.
    pub const PROTOCOL_ID: u64 = fnv1a(VERSION.as_bytes());

    /// The 64-bit FNV-1a hash of `bytes`: simple, stable across builds and platforms, and usable
    /// in a `const`.
    const fn fnv1a(bytes: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut i = 0;
        while i < bytes.len() {
            hash ^= bytes[i] as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
            i += 1;
        }
        hash
    }

    pub const PRIVATE_KEY: [u8; 32] = [0; 32];

    #[cfg(test)]
    mod tests {
        use super::fnv1a;

        #[test]
        fn different_versions_get_different_protocol_ids() {
            assert_ne!(fnv1a(b"0.1.0"), fnv1a(b"0.1.1"));
            assert_ne!(fnv1a(b"0.1.0"), fnv1a(b"0.2.0"));
            // The published FNV-1a test vector, so the hash can't silently change.
            assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        }
    }
}

pub mod session {
    use std::time::Duration;

    /// The fewest players the host can start a minigame with.
    pub const MIN_PLAYERS: usize = 2;
    /// How long a won minigame stays on screen before its results, so everyone sees the knockout,
    /// goal or finish that decided it.
    pub const WINNING_MOMENT_DURATION: Duration = Duration::from_millis(1500);
    /// How long the results of a minigame, with everyone's standings next to them, stay up before
    /// the session moves on.
    pub const RESULTS_DURATION: Duration = Duration::from_secs(7);
    /// How long the screen before each tournament match stays up, unless
    /// [`TournamentRules`](crate::tournament::TournamentRules) says otherwise. Leaves time to bet.
    pub const NEXT_MATCH_DURATION: Duration = Duration::from_secs(6);
}

/// Parties: a set number of rounds, each a minigame the game picks. See [`crate::party`].
pub mod party {
    use std::time::Duration;

    /// How many rounds a party has, unless the host picks another number in the lobby.
    pub const ROUNDS: u32 = 5;
    /// The fewest rounds the host can pick.
    pub const MIN_ROUNDS: u32 = 1;
    /// The most rounds the host can pick.
    pub const MAX_ROUNDS: u32 = 20;
    /// The most players for whom a party still picks a minigame played as a tournament, such as
    /// Pong. With more, everyone would mostly watch: eight players take seven matches.
    pub const MAX_TOURNAMENT_PLAYERS: usize = 4;
    /// How long players have to vote on the coming round's minigame.
    pub const VOTE_DURATION: Duration = Duration::from_secs(5);
    /// How many candidate minigames are offered on each round's ballot.
    pub const VOTE_CHOICES: usize = 3;
    /// How long the chosen minigame is announced (and preloaded) before it starts.
    pub const NEXT_ROUND_DURATION: Duration = Duration::from_secs(3);
    /// How much longer a round then waits for players who are still loading its minigame. After
    /// that it starts anyway, and they see the rest of it appear while they play.
    pub const LOADING_WAIT: Duration = Duration::from_secs(5);
    /// How long the party's winner is shown before everyone goes back to the lobby.
    pub const WINNER_DURATION: Duration = Duration::from_secs(8);
}

pub mod display {
    /// Width of the virtual screen in world units. The camera scales it to fit the window, and
    /// all gameplay sizes and speeds are in these units.
    pub const VIEW_WIDTH: f32 = 640.0;
    /// Height of the virtual screen in world units. See [`VIEW_WIDTH`].
    pub const VIEW_HEIGHT: f32 = 360.0;

    /// Texture pixels per world unit: art is drawn for a 1080p screen (3 × 640×360), and every
    /// sprite is given its size in world units, so the art's resolution never affects gameplay.
    /// A 4K screen scales the art up 2× and a 720p one down 1.5×, both fine with linear filtering
    /// and no mipmaps.
    pub const ART_SCALE: f32 = 3.0;
}
