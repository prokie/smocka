# Smocka

A multiplayer party game, built with [Bevy](https://bevyengine.org/) and [Lightyear](https://github.com/cBournhonesque/lightyear). Players gather in a shared session and play a series of short minigames against each other.

## Download and play

Download the single-file executable for your system from the
[Releases page](https://github.com/prokie/smocka/releases) and run it — all art and sound are
built in, with nothing to unzip.

- **Everyone needs the same version.** The main menu shows it under the title and checks GitHub
  Releases in the background for a newer build. When one is available, an **Update to vX** button
  downloads this system's build, replaces the executable in place, and restarts. You can
  turn off automatic update checks with the **Update check** toggle in the bottom-right corner of
  the main menu. A player on another version can't join: their join times out.
- The builds aren't signed, so the first launch shows a warning. On **Windows**, click
  *More info → Run anyway*. On **Linux**, mark the file executable (`chmod +x smocka-*`). On
  **macOS**, mark it executable and right-click → *Open* (or run
  `xattr -dr com.apple.quarantine smocka-*`). The macOS build is for Apple Silicon.
- **Same network** (home Wi-Fi or LAN): join with the host's local address, such as
  `192.168.1.10`.
- **Over the internet:** the host's lobby shows a 4-letter **room code** (with a *Copy* button).
  The others type it into the join field on the main menu. No port forwarding needed: the game
  connects through a relay server (see [Relay server](#relay-server)). If the relay can't be
  reached, the lobby says so. The host can then forward **UDP port 5000** on their router to their
  computer, and the others join with the host's public IP address instead.

## Requirements

- Rust (edition 2024)
- Bevy's native dependencies for your platform (see the
  [Bevy setup guide](https://bevyengine.org/learn/quick-start/getting-started/setup/))

## Running

```sh
cargo run
```

To skip the menu while developing:

```sh
cargo run -- host                # host straight away
cargo run -- join                # join a host on this machine
cargo run -- join 192.168.1.10   # join another machine (port 5000 unless given)
cargo run -- host --name=Ada     # play as "Ada" this time, without changing the saved name
cargo run -- join --mute         # play without sound
cargo run -- join --lag=poor     # play as if over a bad internet connection (see below)
cargo run -- art                 # open the live-reloading Art Studio window
```

To test two players on one machine, `tools/dev.sh` builds once and starts a host on the left half
of the secondary monitor and a joiner on the right (`SMOCKA_MONITOR=primary tools/dev.sh` for
the primary one); closing the joiner closes both. The halves come from `--left` / `--right`, plus
`--secondary`, which also work on their own. Wayland doesn't let apps place their windows,
so the script runs the game on X11 (XWayland) there. It shows the game's debug logs from both
players (unless `RUST_LOG` is set), each line marked `[host]` or `[join]`, and keeps each
player's log in `logs/host.log` and `logs/join.log` until the next run. Only the host plays sound:
the joiner runs with `--mute`.

To try the game as if over the internet, use `--lag` (`--lag=good`, `--lag=average`, the default,
or `--lag=poor`), or `SMOCKA_LAG=average tools/dev.sh` to give it to both windows. Every packet
the game receives is then held back, jittered and sometimes dropped. Each player's `--lag` adds
half the connection, so with it on both ends the round trip is about 40 ms (good), 100 ms
(average) or 200 ms (poor), with 0.2%, 2% or 10% of packets lost. The host's own player never
lags, as for real.

## Controls

Keyboard or gamepad. These are the defaults: change them with **Controls** in the main menu, or in
the `Esc` menu during a session. Opened during a minigame or its setup screen, Controls shows only
that minigame's, and its **Defaults** button resets only those.

- **Pong:** `W` / `↑` / left stick up, `S` / `↓` / left stick down. While you wait for your match,
  bet on who wins the next one with `←` / `→`, `A` / `D`, gamepad LB / RB or a click: a right call
  is worth a point.
- **Racing:** `W` / `↑` / right trigger accelerate, `S` / `↓` / left trigger brake and reverse,
  `A` / `←` and `D` / `→` / left stick steer. `F3` draws the track's road edges, checkpoints
  and boost pads over the art.
- **Shootout:** `W` / `A` / `S` / `D` / arrows / left stick move, mouse or right stick aim,
  left click / right trigger fire, `Space` / `Left Shift` / gamepad `A` dodge roll the way you're
  moving (the bar under you shows when you can again). `F3` draws the arena's cover blocks and
  pickup spots over the art.
- **Pong Royale:** `W` / `S` / `↑` / `↓` / left stick move a paddle on the left or right side,
  `A` / `D` / `←` / `→` / left stick one on the bottom or top.
- **3D Shooter:** `W` / `A` / `S` / `D` / arrows / left stick move, mouse or right stick look,
  `Space` / gamepad `A` jump, left click / right trigger fire. Controls also has mouse and gamepad
  look sensitivity and *Invert Y*. The host picks one of four arenas.
- **Dodge:** `W` / `A` / `S` / `D` / arrows / left stick run, `Space` / gamepad `A` jump. Jump over
  the laser arms and the cannonballs, and run from the marked lanes and circles before something
  lands on them. The host picks how many hearts everyone has and which hazards come.
- **Skiing:** `A` / `D` / `←` / `→` / left stick turn, `W` / `↑` / right trigger tuck (faster, but
  turns wider), `S` / `↓` / left trigger brake, `Space` / gamepad `A` jump. Gates and ramps boost
  you, deep snow slows you down, and logs can be jumped. First down wins, and the avalanche buries
  whoever it catches. The host picks how long the run is, how much is in the way, and whether
  there's an avalanche. Every run is on a new slope.
- **Mimic:** no controls, just a microphone (the system's default input). Listen to the sound,
  then copy it when the screen says *Mimic it now!*. Bars show how loud the sound is over time,
  after half a second of quiet: while you record, a line sweeps across them and your own bars
  grow in your colour, so you can keep time. When the attempts play back, each player's avatar
  takes the stage and sings along. Everyone records at the same time, so players
  in one room will be heard on each other's microphones. Without a microphone you still play
  along, but score nothing. If your attempts come out silent, check that the game (or the terminal
  it was started from) is allowed to use the microphone.
- **Session:** Hold `Tab` (or gamepad Back) during a minigame, tournament wait, or results screen
  to view the current standings. Press `1`–`4` (or gamepad D-pad) at any time in a session — or
  click the corner emote bar between minigames — to pop a quick emote over your character or on
  the HUD. Press `Space`, `Enter`, or gamepad `A` on waiting screens to vote
  to skip (moves on once everyone agrees). `Esc` leaves the session, except for the host outside
  the lobby: it takes everyone back to the lobby, ending the minigame or party.

## Art

The art is flat and stylized (solid colours, bold outlines), drawn for a 1080p screen: 3 texture
pixels per world unit of the 640×360 virtual screen (`ART_SCALE` in `src/config.rs`). Every
sprite is given its size in world units, so an image's resolution never changes gameplay; 4K
screens scale it up and smaller ones down, with smooth filtering.

Sprites live in `assets/minigames/<minigame>/`. To replace one, overwrite the PNG with the same
name, at 3× its size in world units (e.g. a 16×10 car is 48×30 pixels; a full-screen background is
1920×1080), keeping the same proportions. Draw player-coloured parts in white or grey: the game
tints them.

Every player colour has an avatar, a little character in `assets/avatars/` (listed in `AVATARS`
in `src/avatars.rs`, in the same order as the colours): a white `<name>.png` body that the game
tints, and a `<name>_face.png` drawn over it as it is. All of them share `mouth.png`, which the
game opens and closes, so leave room for it in the same place on every face.

Each minigame also has a `thumbnail.png` (480×270) for its tile in the lobby, except racing,
shootout and 3D Shooter, whose tiles show the picked track or arena:
`racing/<track>_thumbnail.png`, `shootout/<arena>_thumbnail.png` and
`shooter3d/<arena>_thumbnail.png`. `assets/menu/gear.png` is the settings icon on the tiles.

The placeholders come from `python3 tools/make_art.py`, which makes the 2D minigames' thumbnails
from their art, so replacing the art and running it again updates them. Run `cargo run -- art` to
open the Art Studio window, drag any image from `assets/` onto a `640×360` canvas, test player
colour tints and layering, and watch sprites hot-reload live whenever you save a PNG or re-run
`tools/make_art.py`. Each racing track's art
(`racing/figure_eight.png`, `racing/oval.png`) must match its `Layout` in
`src/minigames/racing/track.rs`, as must the copy of those layouts in the script; press `F3` in a
race to check. Boost pads aren't in the track art: the game draws `racing/boost_pad.png` wherever
a `Layout` puts one.

3D Shooter's arenas are built from the blocks and ramps in `src/minigames/shooter3d/arena.rs`, and
covered in `shooter3d/floor.png`, `wall.png`, `crate.png` (cover), `plate.png` (platforms),
`chevrons.png` (ramps) and `stripes.png` (along the top of cover). Those are drawn in white and grey
and have to repeat without a seam (`wall.png` only sideways): the game tints them with each arena's
own colours, in `src/minigames/shooter3d/visuals/scenery.rs`. The script draws the thumbnails from
its own copy of the layouts and about the same colours, so change both and run it again. Everything
else in 3D Shooter is built in code out of simple shapes, in the same folder: the players
(`characters.rs`, one 3D figure for each avatar), the paint gun (`gun.rs`), and what's beyond the
walls (`backdrop.rs`).

Dodge's arena is built in code too (`src/minigames/dodge/visuals.rs`): its only art is
`dodge/heart.png`, in white, for the HUD.

Everything in Skiing is built in code (`src/minigames/skiing/visuals/`), so its only art is the
thumbnail.

Pong, Pong Royale and Curve Fever are played flat, but drawn in 3D on a table built in code. They
share the table, its camera and its lights (`src/minigames/tabletop.rs`), and lights, rings and
flying bits for hits (`bursts.rs`). Pong's and Pong Royale's paddles (`paddle_model.rs`) have the
outline of their shape, with the art of the player's skin on top (see
`assets/minigames/two_player_pong/skins/README.md`). Curve Fever's power-ups show
`curvefever/powerup_*.png`.

The 3D minigames (all but Shootout and Mimic) share how they're lit and how hits feel. In code, get
the sun, its shadows, the fill light and glow from `src/minigames/lighting.rs`, which follows the
**Display** settings, the materials of particles from `src/minigames/effect_materials.rs`, and
shakes and freezes from `src/minigames/impact.rs`, which Shootout uses too.

## Sound

Sounds are 16-bit WAV files next to each minigame's art in `assets/minigames/<minigame>/`, plus
`assets/minigames/minigame_won.wav` for the jingle when any minigame is won. To replace one,
overwrite the WAV with the same name. `racing/engine.wav` loops, and the game plays it faster the
faster your car goes, so it should be a short, steady hum that loops without a click.
`skiing/skis.wav` and `skiing/rumble.wav` (the avalanche) loop too, and get louder with speed and as
the avalanche gets closer.

The placeholders come from `python3 tools/make_sounds.py`, which needs nothing outside Python's
standard library.

Mimic's sounds to copy are in `assets/minigames/mimic/`, listed with their names in `CLIPS` in
`src/minigames/mimic/config.rs`. They are real CC0 / Public Domain recordings fetched and trimmed
by `python3 tools/fetch_mimic_sounds.py` (requires `gst-launch-1.0`; sources and licenses are in
[CREDITS.md](CREDITS.md)). You can replace any of them with another WAV recording of the same
name, ideally 1 to 3 seconds long (at most 5), at any sample rate, mono or stereo, 16, 24 or
32-bit or float WAV. To add a sound, add its file and an entry in
`CLIPS`. The host scores each attempt on pitch (rising and falling with the sound, whatever the
player's own pitch), rhythm, tone and length: the weights and tolerances are at the top of
`src/minigames/mimic/analysis.rs`.

**Sound** in the main menu sets three volumes: master, effects and music. They change sounds
already playing too, and are saved with the other settings. In code, play every sound with
`sound::play_sound` (or spawn it with a `sound::Sound`) so it follows them.

There's no music yet, but the game is ready for it: put an Ogg Vorbis file (`.ogg`) under
`assets/`, then queue `PlayMusic(assets.load("music/theme.ogg"))` from `src/sound.rs` where it
should start. It loops until `StopMusic` or the next `PlayMusic`, at the music volume.

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
```

`--workspace` includes the relay server in `crates/smocka-relay`.

GitHub Actions runs these checks on every push to `main` and every pull request
(`.github/workflows/ci.yml`).

Integration tests run real host and client apps headlessly over localhost UDP. Add new suites as
modules in `tests/integration/main.rs`, not as new files under `tests/`.

To also see the game's `debug!` logs (goals, car spawns and the like):

```sh
RUST_LOG=info,smocka=debug,wgpu=error,naga=warn cargo run
```

`RUST_LOG` replaces Bevy's default log filter, so the last two parts keep the graphics libraries
quiet again.

### Making a release

1. Bump `version` in `Cargo.toml` (and commit it, with the updated `Cargo.lock`). The version
   decides who can play together, so every release needs a new one.
2. Tag the commit with the same version and push the tag:
   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```
3. `.github/workflows/release.yml` builds Linux, Windows and macOS zips and publishes them as a
   GitHub Release. It fails if the tag doesn't match the version in `Cargo.toml`.

The release notes are written for you: a download link per system, then every commit since the
previous tag, grouped by its first word (Add…, Fix…, Remove…, everything else under Changed) by
[git-cliff](https://git-cliff.org) using `cliff.toml`. So write commit messages as one-line,
imperative summaries a player could read. To preview the notes before tagging, run
`git cliff --unreleased`.

## Relay server

Online games use a small UDP relay (`crates/smocka-relay`) so players can join with a 4-letter
room code instead of the host forwarding a port. The game uses `tallunden.duckdns.org:443` unless
started with `--relay=host:port` (or `--relay=off` for LAN only); the default is
`DEFAULT_RELAY_ADDR` in `src/config.rs`.

To run your own relay on a Linux server as a systemd service, here on UDP port 5001:

1. Build and install it (or take `smocka-relay` from the relay zip on the Releases page):
   ```sh
   cargo build -r -p smocka-relay
   sudo install -m 0755 target/release/smocka-relay /usr/local/bin/smocka-relay
   ```
2. Stop any relay you started by hand, so the port is free (`sudo ss -ulnp | grep :5001` should
   print nothing):
   ```sh
   pkill -f smocka-relay || true
   ```
3. Create the service. Ports above 1024 need no extra capabilities; `DynamicUser` runs it as a
   throwaway unprivileged user:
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
4. Start it now and on every boot:
   ```sh
   sudo systemctl daemon-reload
   sudo systemctl enable --now smocka-relay
   ```
   `journalctl -u smocka-relay -n 10` should show `smocka-relay listening on udp://0.0.0.0:5001`,
   and rooms being created and joined after that.
5. Let UDP traffic reach that port: open it in the server's firewall, and forward it on the
   router. Players reach the relay at the port the game is given (443 by default), so either
   forward external UDP 443 to the server's 5001, or bind the relay to the port players use.

`smocka-relay --help` lists the options (`--bind`, `--max-rooms`).

To update the relay after pulling changes to `crates/smocka-relay`:

```sh
cargo build -r -p smocka-relay && sudo install -m 0755 target/release/smocka-relay /usr/local/bin/smocka-relay && sudo systemctl restart smocka-relay
```
