# AGENTS.md

Smocka is a Rust (edition 2024) multiplayer party game built with Bevy, Lightyear, and Avian3D.

## Workspace
- `.` (`smocka`): binary, menus, music, and wiring (`src/minigames.rs`, `src/bots.rs`).
- `crates/smocka-shared`: shared session, party, tournament, network, UI, and minigame utilities.
- `crates/minigames/*`: one crate per minigame (simulation plugin, visuals plugin, and `bot` brain).
- `crates/smocka-relay`: standalone UDP room-code relay server.

## Commands
Target a single crate or integration module while iterating:
- `cargo test -p <crate>`
- `cargo test --test integration <module>`

Run the full CI suite before finishing:
- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`

Release builds use `--no-default-features` (embeds `assets/` and disables Bevy's file watcher).

## Invariants & Gotchas
- **Headless / visuals split:** Keep simulation and networking (`MinigamesPlugin`) separate from local visuals and audio (`MinigameVisualsPlugin`) so headless tests and bots run without a renderer.
- **Replication order & versioning:** Keep Lightyear plugin/component registration order deterministic across peers. `PROTOCOL_ID` is hashed from workspace `version` in `Cargo.toml`; don't bump `version` unless cutting a release.
- **Integration tests:** Add new suites as modules in `tests/integration/main.rs` rather than new files directly under `tests/` (keeps Bevy/Lightyear linked once).
- **Adding a minigame:** Follow the checklist in `src/minigames.rs` and wire a `bot` brain into `src/bots/brain.rs` (otherwise bots stand still without a compiler error).
- **Assets:** All art, audio, and `.glb` models live in root `assets/` (never inside crate subdirectories).
- **Bevy / Lightyear / Avian3D APIs:** These crates break APIs across releases — don't code from memory; check exact versions in `Cargo.lock` and inspect `~/.cargo/registry/src/` (or matching docs.rs) when unsure.
- **Logging:** Use Bevy's `info!`/`warn!`/`error!`/`debug!` (never `println!`), log once per state/event on both host and clients with player/cause context, and never log inside per-tick systems.
- **Bugs:** If you spot a bug unrelated to your current task, flag it and suggest a separate PR with a fix (or a minimal repro/issue) rather than mixing it into the current change.

## Commits
Write player-facing, one-line imperative summaries (`Add ...`, `Fix ...`, `Remove ...`) — **not** Conventional Commits (`feat:`, `fix:`). `cliff.toml` builds release notes by grouping on the first word; start test-only commits with `Test ...` so they are omitted.
