//! Tests of the shared crate that need the real minigames: their controls, settings and seats.
//!
//! They can't be in `smocka-shared` itself. Its unit tests are built as a crate of their own, with
//! a minigame registry that the minigame crates, which use the library, never fill.

mod assets;
mod controls;
mod party;
mod preload;
mod profile;
mod session;
mod settings;
