//! What Smocka's minigames and menus share: the session, networking, players, parties, controls and
//! looks. It doesn't know about any minigame's own code: see [`minigames`].

pub mod app_state;
pub mod avatars;
pub mod bots;
pub mod camera;
pub mod config;
pub mod controls;
pub mod display;
#[cfg(not(feature = "dev"))]
pub mod embedded_assets;
pub mod emotes;
pub mod minigames;
pub mod network;
pub mod party;
pub mod physics;
pub mod players;
pub mod profile;
pub mod session;
pub mod shuffle_bag;
pub mod sound;
pub mod standings;
pub mod tournament;
pub mod ui;
pub mod updater;
