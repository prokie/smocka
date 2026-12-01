# 3D Shooter: plan

A first-person paint-ball arena: up to 8 players, a short timed free-for-all with respawns.
Most knockouts wins. Built in small steps. Each step compiles, passes the checks in `CLAUDE.md`,
and is worth a commit.

This is a **new minigame alongside Shootout**, which stays as it is. The working name is
"3D Shooter": `Minigame::Shooter3d`, `src/minigames/shooter3d/`. Rename it once it has a real name.

Where this plan says to reuse or port something from Shootout, copy the pattern into
`shooter3d/`. Don't change `shootout/` to fit it. If some code really should be shared, move it to
a shared module (as `minigames/smoothing.rs` is) in its own commit, with Shootout behaving exactly
as before and its tests unchanged.

## Decisions

These are the recommended choices. Change them here before starting, because later steps depend
on them.

| Question | Choice | Why |
|---|---|---|
| Camera | **First person**, crosshair in the centre | Aiming is a ray from the camera, with no camera-vs-wall collision. Third person can come later (see Later). |
| Shots | **Paint balls** (fast projectiles with a little drop), not hitscan | This is the netcode Shootout already uses: the host decides hits from its own positions, and players lead their targets. Hitscan would need host-side rewinding (lag compensation) to feel fair. |
| Mode | **Timed free-for-all with respawns.** First to N knockouts, or most knockouts when time runs out | Nobody sits out a party round after being knocked out early. |
| Physics | **Our own, no engine.** Players and cover are axis-aligned boxes (AABBs). Shots are swept segments against them | Deterministic and cheap to re-run during Lightyear rollback, and unit-testable as pure functions, like `shootout/movement.rs`. Avoids an extra crate that has to keep up with Bevy and Lightyear versions. |
| Art | **Bevy primitives** (`Cuboid`, `Capsule3d`, `Sphere`) with `StandardMaterial` in player colours. No glTF | Nothing new to embed in release builds, and no asset pipeline needed. Models can replace them later. |
| Netcode | **Like Shootout.** The host is authoritative. Each player predicts their own body, and everyone else is interpolated. Shots are sent as `ShotFired` messages, not replicated entities | Already proven in this codebase, including the `--lag` tests. |

## How it fits together

### Modules

The layout mirrors `shootout/`. Every file has a `//!` doc comment.

- `shooter3d.rs`: `PHASE`, `INFO`, `SettingId`s, `Shooter3dSystems` (the order of the
  `FixedUpdate` sets), and `Shooter3dPlugin`.
- `config.rs`: every tunable number (speeds, gravity, sizes, cooldowns, timings).
- `arena.rs`: arena layouts as data: blocks (`min`/`max` `Vec3`) and spawn points.
- `collision.rs`: pure functions: box-vs-blocks movement, segment-vs-box hits.
- `body.rs`: the replicated player components, spawning, respawning.
- `shooter_input.rs`: `ShooterInput`, mouse look, cursor grab, buffering.
- `movement.rs`: walking, jumping, gravity, player-vs-player separation.
- `shots.rs`: firing, `ShotFired`, stepping paint balls, hits.
- `round.rs`: the director: health, knockouts, the scoreboard, the clock, the end with placements.
- `visuals.rs` (+ `visuals/`): camera, meshes, lights, HUD, effects. Local only.
- `sounds.rs`: local only.

The core plugins must not touch `Mesh`, `StandardMaterial` or windows. Everything visual goes in
`Shooter3dVisualsPlugin`, so headless tests keep working, as with every other minigame.

### What's replicated

| Data | Kind | Who writes it | Others |
|---|---|---|---|
| `Shooter { owner, name, color }` | component, set once | host | replicated |
| `Body { position: Vec3, yaw, pitch, vertical_speed, grounded, life: u16 }` | component | host; predicted by its owner | interpolated |
| `Health`, `RespawnAt(Option<Tick>)` | component | host only (never predicted) | replicated |
| `NextShot(Option<Tick>)` | component | host; predicted by its owner | — |
| `Scoreboard` (knockouts, deaths per player) and `RoundClock` (end tick) | one entity | host | replicated |
| `ShotFired { shooter, color, origin: Vec3, direction: Vec3, tick }` | message, host → others | host | each peer simulates its own cosmetic ball |
| `StartTick` | existing countdown | host | — |

Notes:

- **`ShooterInput` sends yaw and pitch as absolute angles, not mouse deltas.** A lost or
  repeated input then can't add up to drift, and rollback replays exactly. The host wraps yaw,
  clamps pitch, and treats non-finite values as "keep the current angle", like
  `ShootoutInput::aim_angle`.
- **`Body::life` goes up by one on every respawn.** `Ease` for `Body` returns `end` when the two
  `life` values differ, and smoothing (`PreviousTick`) snaps the same way. Otherwise respawning
  players slide across the map.
- **Mouse look stays local and instant.** The local camera takes yaw and pitch from the latest
  local look, not from `Body`. Rollback corrections then move the body, never the player's view.

### Tick order (`FixedUpdate`, chained, only in `PHASE`)

`Move` → `Fire` → `MoveBalls` → `Respawn` → `Finish`.

`Move`, `Fire` and the clock run only once the countdown is over (`has_started`), as in
`shootout.rs`.

## Steps

### Step 0: 3D groundwork (no gameplay)

- **Bevy features in `Cargo.toml`.** Add `bevy_pbr`, `bevy_light` and `tonemapping_luts`, which
  the default `Tonemapping` needs, or the screen goes pink. Check the full list against
  `3d_api` / `3d_bevy_render` in Bevy 0.20.1's `Cargo.toml`.
  - Measure the build time and the release binary size (`--no-default-features`) before and
    after, and note both here.
- **`gameplay_camera_3d(phase)` in `camera.rs`.** A `GameplayCamera` + `Camera3d` +
  `DespawnOnExit`. Check that the `UiCamera` (2D, order 1) still draws menus and HUD over it, and
  that the two cameras don't conflict over MSAA or HDR.
- **`Verb::Jump` in `controls.rs`.** Default controls: Space, and the gamepad's South button.
  - Check that saved control files without `Jump` still load and get the default.
  - It shows on the Controls screen once a minigame lists it.
- **Tests:** the existing suite still passes, and a unit test covers the camera helper.

### Step 1: an empty arena you can start

- **Add the minigame.** Add `Minigame::Shooter3d` (to `ALL`, `info`, `thumbnail`, the plugins, and
  the tests in `minigames.rs`) with `INFO`: 2–8 players, no settings yet, controls
  Up/Down/Left/Right/Jump/Fire.
  - The thumbnail is a placeholder from `tools/make_art.py`.
- **Arena data.** One layout in `arena.rs`: floor, four outer walls, a few cover blocks, two
  raised platforms, and 8 spawn points.
- **Visuals.** The camera at the first spawn point looking at the middle, the blocks as cuboids,
  one directional light with shadows, ambient light, and a sky colour.
- **Start and abandon.** The host spawns a `StartTick` (the existing countdown shows). Abandon
  with `MinigameEnded::Abandoned` when fewer than 2 players are left, logging why.
- **Tests:**
  - Integration: the host and a joiner both reach `PHASE`, and it's abandoned when the joiner
    leaves.
  - Unit: spawns are inside the arena and not inside blocks.
- **Lobby visibility.** It shows in the lobby from here on. Don't cut a release until step 4, or
  hide its tile until then.

### Step 2: walking, looking and jumping

- **Players.** The host spawns a `Shooter` + `Body` per participant, with
  `PredictionTarget`/`InterpolationTarget`/`ControlledBy` as in `shootout/gunner.rs`, including
  how the host's own player is left out of `InterpolationTarget`.
- **Input.**
  - `ShooterInput { move_x: i8, move_z: i8, yaw, pitch, jump, fire }`, buffered in
    `FixedPreUpdate` like `shootout_input.rs`.
  - Mouse look reads `AccumulatedMouseMotion` in `Update` into a local `LookAngles` resource. The
    gamepad's right stick turns at a set rate.
  - Mouse sensitivity is a `config.rs` constant for now.
- **Cursor grab.**
  - Grab it while playing, the window is focused, and no `SessionMenuScreen` is open.
  - Release it on Esc, on focus loss, and on leaving `PHASE`.
  - Check the Bevy 0.20 cursor API (`CursorOptions`) before writing it.
- **Movement (`movement.rs`).** All of it pure functions with unit tests:
  - Walk relative to yaw, with diagonals no faster.
  - Gravity, and jumping only when grounded.
  - Move the player's box one axis at a time against the blocks, so players slide along walls
    and land on platforms.
  - Push players apart, using the host's and joiner's split from `separate_gunners`.
- **Drawing.**
  - Other players: a capsule in their colour with a visor showing where they look, and a name
    tag.
  - Your own body isn't drawn. A simple box "gun" is parented to the camera.
  - Smoothed with `PreviousTick<Body>` (`minigames/smoothing.rs`).
- **Tests:**
  - Integration: a joiner holding W moves on the host too. Jumping lands back on the floor.
  - Integration: setting a look angle on the joiner turns its body on the host.
  - Unit: walking into a wall slides, landing on a platform stops the fall, and you can't jump
    in mid-air.

### Step 3: shooting and knockouts

- **Firing.**
  - Fire with a cooldown (`NextShot`, predicted).
  - The shooter draws its own ball at once, guarded against rollback duplicates like
    `LastLocalShot`.
  - The host spawns the authoritative ball, caught up from the shot's tick (port
    `catch_up_shot`), and sends `ShotFired` to everyone else.
- **Paint balls.** Each tick: a step with a little gravity, then a swept segment against blocks
  (a splat) and against player boxes, ignoring the shooter (a hit, host only).
- **Damage.** `Health` drops by one per hit (start with 4). At 0 the player is knocked out:
  `Scoreboard` +1 for the shooter and +1 death for the target. Trigger a local
  `ShooterKnockedOut` event for effects.
  - Call `PartyStats::record_shot_fired` / `record_shot_hit` so the existing awards count this
    minigame.
- **HUD.** Crosshair, health, and a hit marker when your shot lands.
- **Logs.** `debug!` for hits and knockouts, with names.
- **Tests:**
  - Unit: segment vs box (hit, miss, grazing an edge, starting inside).
  - Unit: catch-up stops at a wall.
  - Integration: a joiner shooting the host's still player takes its health down, and knocks it
    out after enough hits. Model this on `tests/integration/shootout.rs`.

### Step 4: respawning and a whole round (playable)

- **Respawning.** A knocked-out player waits `RESPAWN_DELAY` (about 2 s) with the camera held
  where they went down. Then the host moves them to the free spawn point furthest from other
  players, with full health and `life + 1`, and gives them a short spawn shield.
- **Ending the round.** It ends at `KNOCKOUTS_TO_WIN` or when `RoundClock` runs out.
  - Placements: by knockouts, then fewer deaths. Equal players share a place, as
    `shootout_placements` does.
  - The summary is like `"Ada 10 · Bo 7 · Cy 3"`.
- **Settings.** "Knockouts to win" (5–20, default 10) and "Time limit" (2–5 min, default 3), as
  `SettingId`s.
- **HUD.** Round clock, your knockouts, and the leader. Tab shows the full scoreboard.
- **Logs.** `info!` for the win (who, score) and for the round ending on time.
- **Tests:**
  - Unit: placements with ties, and picking a spawn point.
  - Integration: a round played to the target ends with the right winner. A round run out on
    time ends too (use short `Shooter3dRules` in tests, like `ShootoutRules`).
- **Milestone:** playable from start to finish. Play it over `--lag=average`.

### Step 5: watching and spectators

- Players beyond `max_players`, and anyone watching, get a camera that follows a player (a key
  or button cycles through them) with that player's HUD name shown. Reuse `menu/watching.rs`
  for the "Watching" line.
- **Tests:** integration: a third peer with `max_players` lowered in a test watches instead of
  playing.

### Step 6: feel

Everything in this step is local, nothing sent.

- **Sounds.** Reuse `shootout/*.wav` at first: shot, hit, knockout, wall hit, and a respawn
  sound.
- **Paint splats** where balls hit blocks: Bevy's decals if 0.20 has them (check), otherwise
  thin quads just off the surface. Cap how many there are.
- **Kill feed** (top right), a damage flash, a small camera kick on firing, and a knockout
  freeze/shake from the impact-feedback idea in `ideas.md`.
- **Emotes** over players' heads (`emotes.rs`).

### Step 7: arenas and options

- 2–3 more layouts and an "Arena" setting with thumbnails, as Shootout's `ARENA_SETTING` does.
- Mouse sensitivity and invert Y on the Controls screen, saved with `Controls`.
- Update `README.md` (controls, the minigame's section) and `ideas.md`.

### Step 8: netcode check-up

- Integration tests with `lagged_pair`, like `a_race_holds_up_over_an_average_connection`:
  moving, jumping and shooting stay in line over `LagPreset::Average`.
- Look at the `max_rollback_ticks` note in `TODO.md` (racing). Jumping makes prediction errors
  easier to see than walking does.
- Decide whether hits need host-side lag compensation, from playtests. If they do: keep a few
  hundred ms of `Body` history per player on the host, and test shots against where the target
  was on the shooter's screen (its input tick minus the interpolation delay).

## Check these first (APIs and risks)

- Bevy 0.20.1's feature names and the cursor grab API. Check against
  `~/.cargo/registry/src/*/bevy-0.20.1/`, not from memory.
- A 3D gameplay camera and the 2D UI camera on the same window: MSAA and HDR must match, or the
  UI disappears or warns.
- Shadows on weak GPUs: if it's slow, turn down the shadow map size or the cascades in
  `config.rs`.
- Build time and binary size after adding 3D (step 0). Release builds embed `assets/`, but
  primitives add nothing there.
- 8 players × `Body` at `SEND_INTERVAL` (64 Hz): small, but check bandwidth with 8 local peers.

## Later (not in this plan)

- Third-person camera, headshots (a second, smaller box), weapon pickups (reuse Shootout's
  buffs), team mode (reuse `shootout/team.rs`), destructible cover, and models in place of
  capsules.
- The generic input setup from `TODO.md` ([3/5]) would remove most of `shooter_input.rs`'s
  wiring. Worth doing before step 2 if it's going to be done at all.
