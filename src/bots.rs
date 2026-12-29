//! Bots: players that play by themselves. They let one person play every minigame and whole
//! parties alone, and give the headless players of `tools/dev.sh` something to do.
//!
//! A bot is an ordinary joiner: a copy of the game without a window, connected to the host over
//! UDP, whose [`BrainPlugin`] works the controls. It knows only what's replicated to every joiner,
//! and to the host it's a player like any other.
//!
//! [`BrainPlugin`] plays for:
//!
//! - the bots the host adds in the lobby (see [`ChangeBots`]) or starts a solo session with, each on
//!   a thread of its own inside the host's process, and
//! - players started with `--headless`, unless they're also started with `--idle`.
//!
//! Each minigame has its own brain, in the `bot` module of its crate. It runs every tick, right
//! after the minigame has read the keyboard and gamepad (which a bot doesn't have), and replaces
//! that input with its own (see [`play`](smocka_shared::bots::play)). A new minigame needs a brain
//! too, added in [`BrainPlugin`], or bots stand still in it.

mod board;
mod brain;
mod crew;

pub use brain::{BrainPlugin, MinigameBrainsPlugin};
pub use crew::{BotNamesInOrder, Bots, BotsAtStart, ChangeBots, CrewPlugin, MAX_SEATS, SOLO_BOTS};
