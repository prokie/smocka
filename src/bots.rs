//! Bots: players that play by themselves. They let one person play every minigame and whole
//! parties alone, and give the headless players of `tools/dev.sh` something to do.
//!
//! A bot is an ordinary joiner: a copy of the game without a window, connected to the host over
//! UDP, whose [`BrainPlugin`] works the controls. It knows only what's replicated to every joiner,
//! and to the host it's a player like any other, so no minigame has to know about bots.
//!
//! [`BrainPlugin`] plays for:
//!
//! - the bots the host adds in the lobby (see [`ChangeBots`]), each on a thread of its own inside
//!   the host's process, and
//! - players started with `--headless`, unless they're also started with `--idle`.
//!
//! Each minigame has its own brain in a submodule. It runs every tick, right after the minigame
//! has read the keyboard and gamepad (which a bot doesn't have), and replaces that input with its
//! own. A new minigame needs a brain here too, or bots stand still in it.

mod board;
mod brain;
mod crew;
mod curvefever;
mod dodge;
mod look;
mod map;
mod melee;
mod mimic;
mod minigolf;
mod obstacle_course;
mod pong;
mod pong_royale;
mod racing;
mod senses;
mod shooter3d;
mod shootout;
mod skiing;
mod sumo;
mod terrain;

pub use brain::BrainPlugin;
pub use crew::{Bots, BotsAtStart, ChangeBots, CrewPlugin, MAX_SEATS};
