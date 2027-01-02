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

### Playing alone, or with too few players

**Play with bots** in the main menu starts a game just for you, with three bots. Nobody else can
find or join it, and it works without a network connection.

When you host, you can fill up with **bots** too: press **+ Add bot** under the player list in the
lobby, up to eight players in all, or **Remove bot** to take the last one away. When someone joins
a full lobby, a bot makes room for them. Bots leave with the host.

Bots play every minigame, walk the party board, bet in tournaments, and vote to skip every waiting
screen at once, so only people hold a party up.

## Minigames and controls

Play with keyboard or gamepad. These are the defaults — rebind them under **Controls** in the main
menu or in the `Esc` menu during a session. Opened during a minigame or its setup screen, Controls
shows only that minigame's bindings, and **Defaults** resets only those. 3D Shooter, Medieval
Melee, Minigolf and Icefall Keep also share mouse/gamepad look sensitivity and *Invert Y* there.

- **Pong:** `W` / `S` / `↑` / `↓` / left stick move. While waiting for your match, bet on who wins
  the next one with `←` / `→`, `A` / `D`, gamepad LB / RB, or a click: a right call is worth a
  point. Parties of five or more skip it, unless it's the only minigame picked.
- **Racing:** `W` / `↑` / right trigger accelerate, `S` / `↓` / left trigger brake and reverse,
  `A` / `D` / `←` / `→` / left stick steer. Two tracks; press `F3` to draw road edges, checkpoints
  and boost pads over the track.
- **Shootout:** `W` / `A` / `S` / `D` / arrows / left stick move, mouse or right stick aim, left
  click / right trigger fire, `Space` / `Left Shift` / gamepad `A` dodge roll (the bar under you
  shows cooldown). Knocked out, you take over a paint mortar on the wall: the mouse or the move
  controls aim it and firing lobs a bomb over cover. Free-for-All or Teams across four arenas; the
  host picks whether paint balls bounce. `F3` draws cover blocks and pickup spots.
- **Pong Royale:** up to four players, one per side — `W` / `S` / `↑` / `↓` / left stick on left
  or right sides, `A` / `D` / `←` / `→` / left stick on bottom or top.
- **Sumo:** `W` / `A` / `S` / `D` / arrows / left stick move, `Space` / `Left Shift` / gamepad `A`
  Sumo Charge to shove rivals off the shrinking *dohyō*. Out, you sit down beside the ring and throw
  cushions at those still in it: the move controls aim and the charge throws. The host picks ring
  shrink speed, shrink delay and rounds.
- **Mimic:** microphone only (uses the system default input). Listen to the clip, then copy it when
  the screen says *Mimic it now!* Bars show loudness over time after half a second of quiet; during
  playback, each avatar takes the stage and sings along. The host scores pitch contour, rhythm,
  tone and length. Everyone records at the same time, so players in one room will bleed into each
  other's mics. Without a microphone you still play along, but score nothing; if recordings are
  silent, check microphone permissions for the game (or your terminal).
- **Curve Fever:** `A` / `←` / left stick turn left, `D` / `→` / left stick turn right. Steer a
  growing glowing trail with random gaps and seven power-ups; every crash gives +1 point to each
  curve still alive. The host picks speed, power-ups and rounds.
- **3D Shooter:** `W` / `A` / `S` / `D` / arrows / left stick move, mouse or right stick look,
  `Space` / gamepad `A` jump, left click / right trigger fire. First-person paint-ball across four
  arenas. Weapon pads in the spots worth fighting over give a triple shot or rapid fire for 10
  seconds.
- **Dodge:** `W` / `A` / `S` / `D` / arrows / left stick run, `Space` / gamepad `A` jump. Jump over
  laser arms and cannonballs and escape marked danger lanes and circles before they hit. Lost a
  heart? Now and then one to pick up appears where it's hard to get. Knocked out, you take over a
  cannon: the run controls aim it and jump fires. The host picks hearts and which hazards appear.
- **Skiing:** `A` / `D` / `←` / `→` / left stick turn, `W` / `↑` / right trigger tuck (faster,
  turns wider), `S` / `↓` / left trigger brake, `Space` / gamepad `A` jump. Gates and ramps boost
  you, deep snow slows you down, logs can be jumped, and an optional avalanche chases you down a
  new slope each run.
- **Medieval Melee:** `W` / `A` / `S` / `D` / arrows / left stick move, mouse or right stick look,
  scroll wheel zoom, `Space` / gamepad `A` jump, left click / right trigger strike, right click /
  left trigger block and timed parry, `E` / gamepad `X` pick up weapons or shields from arena racks.
  Third-person Free-for-All or Teams melee across two arenas (Castle Yard and Colosseum), with
  starting loadouts on the setup screen and a shrinking sudden-death fire ring.
- **Minigolf:** mouse or right stick (or `A` / `D` / `←` / `→` / left stick) aim, `W` /
  `S` / `↑` / `↓` tilt camera, hold and release left click / right trigger to charge and putt,
  right click / left trigger to cancel a shot, `Space` / gamepad `A` for Course Overview.
  Simultaneous 3D miniature golf across up to 9 handcrafted adventure holes with ramps, spinning
  windmills, water jumps, sliding gates, pinball bumpers, and sand traps. Balls knock each other
  about once they're off the tee, unless the host turns *Ball bumps* off. Fewest total strokes
  wins.
- **Obstacle Course:** `W` / `A` / `S` / `D` / arrows / left stick run, `Space` / gamepad `A` jump,
  `E` / gamepad `X` dive. Race across a floating 3D sky-parkour gauntlet of sweeper bars, wall
  pistons, moving stepping stones, swinging pendulum hammers, conveyor/boost lanes, spinning
  turntables, and trampoline bounce pads, with checkpoints along the way. First across the finish
  line wins.
- **Blend In:** `W` / `A` / `S` / `D` / arrows / left stick walk, `Space` / `Left Shift` / gamepad `A`
  pounce. Everyone on the town square looks the same, and only some of them are players. Stand still
  in your circle to run your secret errand for a point, but a bell rings for everyone when you do.
  Pounce on another player for 2 points and they come back as someone else; pounce on a local and you
  lose one, seeing stars where everyone can see you. The host picks the points to win and how large
  the crowd is.
- **Icefall Keep:** `W` / `A` / `S` / `D` / arrows / left stick move, mouse or right stick look,
  scroll wheel zoom, `Space` / gamepad `A` jump, left click / right trigger attack, right click /
  left trigger your hero's second attack, hold `E` / gamepad `X` to mend the gate, get a friend up
  or ring the Great Bell. Hold a keep under a frozen waterfall together against eight waves of
  frostborn until dawn breaks. Everyone picks a hero on the setup screen: Kestrel (bow), Tempest
  (storm staff), Warden (sword and shield, heals friends) or Bellringer (a heavy bell that stuns).
  The keep falls if the Heartfire goes out or every hero is down at once. The horde's losses charge
  the Great Bell, which brings an avalanche down on the lake. Waves can be a swarm, Rimewings that
  dive over the wall, Rumblers that roll at the gate and burst (shoot one among its own, and it takes
  them along) or Spitters around a Chanter, whose song mends and hurries them. Crowned champions come
  in the middle of the night. Meanwhile ice breaks off the falls onto marked spots, blizzards hide the
  lake, and frostborn dig their way into the courtyard. Fallen ones can leave an ember: walk over it
  for double damage (orange), to heal everyone nearby and the Heartfire (green), or for your second
  attack at once (blue). Won or lost together, the most points come first. The host picks how long the
  night is and how large the horde.

### Session controls

- `Tab` (or gamepad Back): hold during a minigame or tournament wait to view standings.
- `1`–`4` (or gamepad D-pad, or click the corner emote bar between minigames): pop a quick emote.
- `Space`, `Enter`, or gamepad `A`: vote to skip waiting screens (moves on once everyone agrees).
- `Esc`: open the in-session menu (Resume, Controls, Display, Sound, **Back to lobby** for the host
  outside the lobby, or Leave session).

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

## Art and 3D models

### 2D sprites, avatars, and thumbnails

The art is flat and stylized (solid colours, bold outlines), authored for 1080p: 3 texture pixels
per world unit on the 640×360 virtual screen (`ART_SCALE` in `crates/smocka-shared/src/config.rs`).
Sprites are placed by world-unit size, so image resolution never changes gameplay. Draw
player-coloured parts in white or grey so the game can tint them.

- **Sprites:** live in `assets/minigames/<minigame>/`. Replace any PNG in place at 3× its world
  size (e.g. a 16×56 paddle is 48×168 px; a full-screen background is 1920×1080).
- **Avatars:** live in `assets/avatars/` (listed in `AVATARS` in
  `crates/smocka-shared/src/avatars.rs`, matching the player colour order): a white `<name>.png`
  body (tinted per player), `<name>_face.png` drawn as is, and a shared `mouth.png` that opens and
  closes (leave room for it in the same spot on every face).
- **Thumbnails:** each minigame has a `thumbnail.png` (480×270) for its lobby tile, except Racing,
  Shootout, 3D Shooter and Medieval Melee, which show the chosen track or arena
  (`<track>_thumbnail.png` / `<arena>_thumbnail.png`). `assets/menu/gear.png` is the tile settings
  icon.
- **App icon:** `icon/smocka.png` is shown on the game's window (on Windows and X11), and
  `icon/smocka.ico` is built into the Windows executable by `build.rs`.

Placeholders are generated by `uv run --project tools make-art` (`make_art.py`; see [Tools](#tools)),
which also builds the 2D minigames' thumbnails (Shootout and Mimic) from their source sprites.
The 3D minigames' thumbnails are captured from the real game with
`uv run --project tools thumbnails` (`thumbnails.py`). With `cargo run`, edited PNGs hot-reload in
the running game.

### Blender `.glb` models

The 3D models in `assets/minigames/` are generated by `tools/make_models.py`, which runs in Blender.
The `tools/make_*_models.py` scripts it calls list their `--game` names and preview flags at the top:

```sh
blender --background --python tools/make_models.py -- --game all
blender --background --python tools/make_models.py -- --game melee --knight-preview /tmp/knight.png
```

Each model is exported with soft shade baked into its corners (`COLOR_0`) by
`tools/shade_models.py`: darker between parts and close to the ground, with every graphics setting. To
shade a model made in another way, name its file; those that are shaded already are left as they are:

```sh
blender --background --python tools/shade_models.py -- assets/minigames/melee/pillar.glb
```

## Sound

Sound effects are 16-bit WAV files in `assets/minigames/<minigame>/`, plus shared cues in
`assets/minigames/` (`countdown.wav`, `go.wav`, `minigame_won.wav`). Replace any file in place with
the same name. `racing/engine.wav`, `skiing/skis.wav` and `skiing/rumble.wav` loop continuously
(pitch/volume scales with speed and avalanche distance), as does `icefall/wind.wav`, so they should
loop cleanly without clicks.

Placeholders are generated with `uv run --project tools make-sounds` (`make_sounds.py`).

Mimic's reference clips live in `assets/minigames/mimic/`, listed in `CLIPS` in
`crates/minigames/mimic/src/config.rs`. They are CC0 / Public Domain recordings fetched and trimmed
by `uv run --project tools fetch-mimic-sounds` (requires `gst-launch-1.0`). Replace any clip with a
WAV (1–3 s ideal, max 5 s; mono/stereo, 16/24/32-bit or float) or add a file plus a `CLIPS` entry.

The **Sound** menu adjusts master, effects and music volumes live and saves them with your other
settings.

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

The Blender scripts in `tools/` run in [Blender's own Python](#blender-glb-models) instead, so they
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
