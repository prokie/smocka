//! Development-only automation harnesses (`--shots`, `--thumbnails`, `--speed`, `--balance`).
//! Compiled out of release builds (`--no-default-features`).

pub mod balance;
pub mod cli;
pub(crate) mod harness;
pub mod shots;
pub mod speed;
pub mod thumbnails;
