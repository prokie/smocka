# Smocka

A multiplayer party game, built with [Bevy](https://bevyengine.org/) and
[Lightyear](https://github.com/cBournhonesque/lightyear). Players gather in a shared session and
play short minigames over LAN or internet room codes.

## Download and play

Download the single-file executable for your system from the
[Releases page](https://github.com/prokie/smocka/releases) and run it — all art, models and sound
are built in, with nothing to unzip.

- **Everyone needs the same version.** The main menu shows the version under the title and checks
  GitHub Releases in the background for a newer build. When one is available, an **Update to vX**
  button downloads this system's build, replaces the executable in place, and restarts (if you
  started playing meanwhile, once you're back in the main menu). Turn off automatic checks with the
  **Update check** toggle in the bottom-right corner of the main menu. A player on another version
  can't join: their join times out.
- **First launch (unsigned builds):** on **Windows**, click *More info → Run anyway*. On **Linux**,
  mark the file executable (`chmod +x smocka-*`). On **macOS** (Apple Silicon), mark it executable
  and right-click → *Open*, or run `xattr -dr com.apple.quarantine smocka-*`.
- **Same network** (home Wi-Fi or LAN): join with the host's local IP address, such as
  `192.168.1.10`.
- **Over the internet:** the host's lobby shows a 4-letter **room code** (with a *Copy* button).
  Others type it into the join field on the main menu — no port forwarding needed, as traffic goes
  through the [relay server](#relay-server). If the relay can't be reached, the lobby says so; the
  host can then forward **UDP port 5000** and others can join with the host's public IP instead.

## Running from source

Requires **Rust (edition 2024)** and Bevy's native platform dependencies (see the
[Bevy setup guide](https://bevyengine.org/learn/quick-start/getting-started/setup/)).

```sh
cargo run
```

Command-line shortcuts for development:

```sh
cargo run -- host                  # host straight away
cargo run -- join                  # join a host on this machine
cargo run -- join 192.168.1.10     # join an address or 4-letter room code (default port 5000)
cargo run -- host --bots=3         # host with three bots (0 to 7), to play alone
cargo run -- host --name=Ada       # play as "Ada" this run without changing the saved name
cargo run -- join --mute           # play without sound
cargo run -- join --lag=poor       # simulate a bad internet connection (see below)
cargo run -- join --relay=off      # disable room codes (or --relay=host:port for a custom relay)
cargo run -- join --headless       # join without a window, playing by itself
```

`--headless` (with `host` or `join`) runs without a window or GPU, and plays by itself just as bots
do. A headless host also starts a new party whenever the lobby has enough players, so
`cargo run -- host --headless --bots=3 --relay=off` plays party after party and logs how they go.
Add `--idle` for a headless player that joins but does nothing.

### Two players on one machine

`tools/dev.sh` builds once and launches a host on the left half of the secondary monitor and a
joiner on the right (`SMOCKA_MONITOR=primary tools/dev.sh` uses the primary monitor); closing the
joiner closes both. On Windows PowerShell, use `tools/dev.ps1` instead (e.g. `.\tools\dev.ps1`,
`.\tools\dev.ps1 -Monitor primary`, `.\tools\dev.ps1 -Players 4 -Windows 1`,
`.\tools\dev.ps1 -Lag average`); the `SMOCKA_*` environment variables work in both. `tools/dev.sh`
also runs under Git Bash / MSYS2 on Windows. The layout uses `--left` / `--right` and
`--secondary`, which also work standalone. Because Wayland doesn't let apps position windows,
`tools/dev.sh` runs on X11 (XWayland) on Linux.
Debug logs from both clients appear inline with `[host]` / `[join]` prefixes (unless `RUST_LOG` is
set) and are saved in `logs/host.log` and `logs/join.log` until the next run. The joiner starts
with `--mute` so audio plays once.

Set `SMOCKA_PLAYERS=N` (or `-Players N`) to add headless joiners (no window) up to `N` players in
total, and `SMOCKA_WINDOWS=1` (or `-Windows 1`) to make every joiner headless so only the host has
a window, e.g. `SMOCKA_WINDOWS=1 SMOCKA_PLAYERS=4 tools/dev.sh` or
`.\tools\dev.ps1 -Windows 1 -Players 4`. Closing the host then closes the joiners. Headless
joiners play by themselves (see `--headless` above). Unlike bots added in the lobby, each is a
process of its own with its own log, and `SMOCKA_LAG` slows its connection down too.

### Simulating internet lag

Pass `--lag` (`good`, `average` [default], or `poor`), or run `SMOCKA_LAG=average tools/dev.sh`
(`.\tools\dev.ps1 -Lag average` on Windows PowerShell) to apply it to both windows. Incoming packets are delayed, jittered and occasionally dropped. Each
side adds half the delay, so with `--lag` on both ends the round trip is roughly 40 ms (`good`),
100 ms (`average`), or 200 ms (`poor`), with 0.2%, 2% or 10% packet loss. The host's local player
never lags.

## Development

Checks run in CI (`.github/workflows/ci.yml`) on every push to `main` and every pull request:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Shipped single-file releases build with `--no-default-features`, which embeds `assets/` and drops
the dev file watcher.

The game is split into crates, in layers. Nothing may use a layer above its own:

1. `crates/smocka-shared`: what everything else builds on, such as the session, networking,
   players, controls, and the looks and sounds minigames have in common.
2. `crates/minigames/`: a crate for each minigame, with its bots' brain. `src/minigames.rs`
   registers them all and adds their plugins. 3D Shooter uses a few pieces of Shootout.
3. The rest of `src/`: running bots, menus, music and `main.rs`.

`crates/smocka-relay` is the [relay server](#relay-server). The game's crates share the version in
the root `Cargo.toml`, because it decides who can play together.

To see bots play every minigame to the end, in real time (about six minutes):

```sh
cargo test --test integration -- --ignored --nocapture bots_play_every_minigame
```

To view game `debug!` logs without noisy graphics output:

```sh
RUST_LOG=info,smocka=debug,wgpu=error,naga=warn cargo run
```

To make or replace art, 3D models and sounds, see [docs/assets.md](docs/assets.md).

### Tools

`tools/` is a [uv](https://docs.astral.sh/uv/) project with the Python tools, which are in
`tools/src/smocka_tools/`. uv gets Python and what they need by itself. Run them from the repository
root:

```sh
uv run --project tools shots take            # pictures of every menu and minigame
uv run --project tools shots compare main    # a page showing what's different from main
uv run --project tools thumbnails            # 3D lobby thumbnails from the real game
uv run --project tools balance               # bot balance report across every minigame
uv run --project tools speed record          # uncapped frame times in every minigame
uv run --project tools speed compare main    # what got clearly slower than main
uv run --project tools make-art              # the placeholder art and 2D thumbnails
uv run --project tools make-sounds           # the placeholder sounds
uv run --project tools fetch-mimic-sounds    # Mimic's clips
```

After changing one, lint, format and type-check them:

```sh
uv run --directory tools ruff check
uv run --directory tools ruff format
uv run --directory tools ty check
```

The Blender scripts in `tools/` run in [Blender's own Python](docs/assets.md#blender-glb-models) instead, so they
aren't part of this.

### Comparing pictures

To see what a change does to how the game looks, take pictures before and after it:

```sh
git switch main
uv run --project tools shots take
git switch my-branch
uv run --project tools shots take
uv run --project tools shots compare main --open
```

`take` builds the game and opens it. It hosts with three bots, goes through the menus and starts every
minigame, and closes again after about two minutes. Add `--only racing,lobby` for just the pictures
with those in their names. Pictures are kept in `screenshots/` (which git ignores), by commit, or in
`uncommitted` for changes that aren't committed yet.

Most menus look the same every time, so any difference is a change to the game. Minigames are random
and played live, so their pictures always differ, and are for looking through. So are those of the few
menus with something random on them.

### Measuring frame times

`speed` works like `shots`, saving results under `speeds/` (which git ignores) per commit or in
`uncommitted`:

```sh
uv run --project tools speed record            # ~5 s per minigame, VSync and FPS cap off
uv run --project tools speed compare main      # lists anything clearly slower than main
```

Add `--only racing,melee` for specific minigames or `--seconds 8` for a longer sample. `compare`
ignores small run-to-run variation (requires both +10% and +0.30 ms on median, or +20% and +0.80 ms
on the slowest 1% of frames) before calling a minigame clearly slower.

### Checking balance

`balance` plays minigames headlessly with bots as fast as the CPU can step them (no window) and
reports round lengths (median, shortest, longest), time-limit rates, and win rates by starting
position, arena/track, and weapon/loadout:

```sh
uv run --project tools balance                        # 20 rounds of every minigame
uv run --project tools balance --only melee --rounds 40
```

### Making a release

1. Bump `version` under `[workspace.package]` in `Cargo.toml` and commit it with the updated
   `Cargo.lock` (players must match versions to play together).
2. Tag the commit and push the tag:
   ```sh
   git tag v0.2.10
   git push origin v0.2.10
   ```
3. `.github/workflows/release.yml` builds Linux, Windows and macOS zips and publishes the GitHub
   Release. It fails if the tag doesn't match `Cargo.toml`.

Release notes are generated automatically by [git-cliff](https://git-cliff.org) using `cliff.toml`,
grouping commits by first word (Add…, Fix…, Remove…, and Changed). Write commit messages as
one-line, imperative summaries a player can read. Preview notes locally with
`git cliff --unreleased`.

## Relay server

Online games use a small UDP relay (`crates/smocka-relay`) so players join with a 4-letter room code
without forwarding ports. The default relay is `DEFAULT_RELAY_ADDR` in
`crates/smocka-shared/src/config.rs`; override it with `--relay=host:port` or disable it with
`--relay=off`.

To self-host the relay on Linux with systemd (here on UDP port 5001):

1. Build and install (or grab `smocka-relay` from the Releases page):
   ```sh
   cargo build -r -p smocka-relay
   sudo install -m 0755 target/release/smocka-relay /usr/local/bin/smocka-relay
   ```
2. Stop any manually started instance (`sudo ss -ulnp | grep :5001` should be empty):
   ```sh
   pkill -f smocka-relay || true
   ```
3. Create the unit file:
   ```sh
   sudo tee /etc/systemd/system/smocka-relay.service > /dev/null <<'UNIT'
   [Unit]
   Description=Smocka UDP relay
   After=network-online.target
   Wants=network-online.target

   [Service]
   ExecStart=/usr/local/bin/smocka-relay --bind 0.0.0.0:5001
   Restart=always
   RestartSec=2
   DynamicUser=yes

   [Install]
   WantedBy=multi-user.target
   UNIT
   sudo systemd-analyze verify /etc/systemd/system/smocka-relay.service
   ```
4. Enable and start it:
   ```sh
   sudo systemctl daemon-reload
   sudo systemctl enable --now smocka-relay
   ```
   `journalctl -u smocka-relay -n 10` should log `smocka-relay listening on udp://0.0.0.0:5001`.
5. Open the UDP port in your firewall and router. Players connect to port `443` by default, so
   either forward external UDP `443` to `5001` or bind the relay directly to the port clients use.

See `smocka-relay --help` for options (`--bind`, `--max-rooms`). To update after pulling changes:

```sh
cargo build -r -p smocka-relay && sudo install -m 0755 target/release/smocka-relay /usr/local/bin/smocka-relay && sudo systemctl restart smocka-relay
```
