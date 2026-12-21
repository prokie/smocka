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
| Physics | **Avian3d (`avian3d 0.8`) + `lightyear/avian3d`.** Static colliders for arenas, kinematic capsules with `MoveAndSlide` for players, `SpatialQuery` for shots | Supports ramps, stairs, angled cover, and future glTF/trimesh maps out of the box. `lightyear_avian3d` (`0.31`) integrates `Position` replication, rollback, frame interpolation, and optional lag compensation directly. |
| Art | **Bevy primitives** (`Cuboid`, `Capsule3d`, `Sphere`) with `StandardMaterial` in player colours. No glTF | Nothing new to embed in release builds, and no asset pipeline needed. Models can replace them later. |
| Netcode | **Like Shootout.** The host is authoritative. Each player predicts their own body, and everyone else is interpolated. Shots are sent as `ShotFired` messages, not replicated entities | Already proven in this codebase, including the `--lag` tests. |

## How it fits together

### Modules

The layout mirrors `shootout/`. Every file has a `//!` doc comment.

- `shooter3d.rs`: `PHASE`, `INFO`, `SettingId`s, `Shooter3dSystems` (the order of the
  `FixedUpdate` sets), and `Shooter3dPlugin`.
- `config.rs`: every tunable number (speeds, gravity, sizes, cooldowns, timings).
- `arena.rs`: arena layouts as data (blocks, ramps, platforms, spawn points) and spawning their
  static Avian `RigidBody::Static` + `Collider` entities.
- `body.rs`: the replicated player components (`Shooter`, `ShooterState`, Avian `Position` /
  `LinearVelocity`), spawning (`RigidBody::Kinematic` + `Collider::capsule` on host and owner),
  and respawning.
- `shooter_input.rs`: `ShooterInput`, mouse look, cursor grab, buffering (using the shared
  `controls::actions` and `mark_controlled`).
- `movement.rs`: walking, jumping, gravity, and wall/ramp sliding via Avian's `MoveAndSlide`,
  plus player-vs-player separation.
- `shots.rs`: firing, `ShotFired`, stepping paint balls, and hit detection via Avian's
  `SpatialQuery` (`cast_ray` / `cast_shape`) with `CollisionLayers`.
- `round.rs`: the director: health, knockouts, the scoreboard, the clock, the end with placements.
- `spectate.rs`: which player a spectator watches. Local only.
- `visuals.rs` (+ `visuals/`): camera, meshes, lights, HUD, effects. Local only.
- `sounds.rs`: local only.

The core plugins must not touch `Mesh`, `StandardMaterial` or windows. Arena colliders live in the
core plugin so headless tests run full physics; everything visual goes in `Shooter3dVisualsPlugin`,
as with every other minigame.

### What's replicated

| Data | Kind | Who writes it | Others |
|---|---|---|---|
| `Shooter { owner, name, color }` | component, set once | host | replicated |
| `Position`, `LinearVelocity` (Avian) | components (`LightyearAvianPlugin`) | host; predicted by its owner | interpolated (no `RigidBody`) |
| `ShooterState { yaw, pitch, grounded, life: u16 }` | component | host; predicted by its owner | interpolated |
| `Health`, `RespawnAt(Option<Tick>)` | component | host only (never predicted) | replicated |
| `NextShot(Option<Tick>)` | component | host; predicted by its owner | — |
| `Scoreboard` (knockouts, deaths and last knocked out by, per player) and `RoundClock` (end tick) | one entity | host | replicated |
| `ShotFired { shooter, color, origin: Vec3, direction: Vec3, tick }` | message, host → others | host | each peer simulates its own cosmetic ball |
| `StartTick`, `ArenaId` (which layout) | on the same entity as `Scoreboard` | host | replicated |

Notes:

- **Avian + Lightyear mode:** use `LightyearAvianPlugin` in its default
  `AvianReplicationMode::Position { sync_to_transform: false }`, and disable Avian's
  `PhysicsTransformPlugin` and `PhysicsInterpolationPlugin`. `Position` is canonical and
  `LightyearAvianPlugin` writes it to `Transform` in `PostUpdate`.
- **No `RigidBody` on `Interpolated` players:** per `lightyear_avian3d`, only the host and the
  owning (`Predicted`) client insert `RigidBody::Kinematic` + `Collider::capsule` on a player;
  `Interpolated` peers receive `Position` and render from `Transform` without running physics on
  them.
- **`ShooterInput` sends yaw and pitch as absolute angles, not mouse deltas.** A lost or
  repeated input then can't add up to drift, and rollback replays exactly. The host wraps yaw,
  clamps pitch, and treats non-finite values as "keep the current angle", like
  `ShootoutInput::aim_angle`.
- **`ShooterState::life` goes up by one on every respawn.** `Ease` for `ShooterState` returns
  `end` when `life` differs, and teleporting `Position` on respawn resets interpolation/correction
  so respawning players snap instead of sliding across the map.
- **Mouse look stays local and instant.** The local camera takes yaw and pitch from the latest
  local look, not from `ShooterState`. Rollback corrections then move the body, never the player's
  view.

### Tick order (`FixedUpdate`, chained, only in `PHASE`)

`Move` → `Fire` → `MoveBalls` → `Respawn` → `Finish`.

`Move`, `Fire` and the clock run only once the countdown is over (`has_started`), as in
`shootout.rs`.

## Steps

### Step 0: 3D & Avian3d groundwork (no gameplay)

- **Bevy 3D & Avian3d in `Cargo.toml`.**
  - Add `bevy_pbr`, `bevy_light` and `tonemapping_luts`, which the default `Tonemapping` needs, or
    the screen goes pink. Check the full list against `3d_api` / `3d_bevy_render` in Bevy 0.20.1's
    `Cargo.toml`.
  - Add `avian3d = "0.8"` (with minimal features for headless compatibility) and enable Lightyear's
    `"avian3d"` feature.
  - Wire `PhysicsPlugins::default().build().disable::<PhysicsTransformPlugin>().disable::<PhysicsInterpolationPlugin>()`
    and `LightyearAvianPlugin::default()` in `SmockaPlugin` (after `NetworkPlugin`), with
    `Time<Physics>` paused by default and unpaused only while in 3D minigames so 2D minigames and
    menus pay no physics cost.
  - Measure the build time and the release binary size (`--no-default-features`) before and
    after, and note both here.
    - Before (2D only): `7m 41s` (`461.7 s`), `85.2 MiB` (`89,333,536` bytes).
    - After (`bevy_pbr` + `bevy_light` + `tonemapping_luts` + `zstd_rust` + `avian3d 0.8` +
      `lightyear/avian3d`): `9m 15s` (`555.2 s`, `+1m 34s`), `108.1 MiB` (`113,332,568` bytes,
      `+22.9 MiB`).
- **`gameplay_camera_3d(phase)` in `camera.rs`.** A `GameplayCamera` + `Camera3d` +
  `DespawnOnExit`. Check that the `UiCamera` (2D, order 1) still draws menus and HUD over it, and
  that the two cameras don't conflict over MSAA or HDR.
- **`Verb::Jump` in `controls.rs`.** Default controls: Space, and the gamepad's South button (plus
  `actions::Jump` in `controls::actions`).
  - Check that saved control files without `Jump` still load and get the default.
  - It shows on the Controls screen once a minigame lists it.
- **Tests:** the existing suite still passes (confirming headless `TestApp` works with Avian3d
  installed and paused), and a unit test covers the camera helper.

### Step 1: an empty arena you can start

- **Add the minigame.** Add `Minigame::Shooter3d` (to `ALL`, `info`, `thumbnail`, the plugins, and
  the tests in `minigames.rs`) with `INFO`: 2–8 players, no settings yet, controls
  Up/Down/Left/Right/Jump/Fire.
  - The thumbnail is a placeholder from `tools/make_art.py`.
- **Arena data & colliders.** One layout in `arena.rs`: floor, four outer walls, a few cover
  blocks, two raised platforms with ramps, and 8 spawn points. Core plugin spawns static
  `RigidBody::Static` + `Collider` entities (with `DespawnOnExit(PHASE)`) and unpauses
  `Time<Physics>` for `PHASE`.
- **Visuals.** The camera at the first spawn point looking at the middle, arena geometry rendered
  as cuboids/ramps, one directional light with shadows, ambient light, and a sky colour.
- **Start and abandon.** The host spawns a `StartTick` (the existing countdown shows). Abandon
  with `MinigameEnded::Abandoned` when fewer than 2 players are left, logging why.
- **Tests:**
  - Integration: the host and a joiner both reach `PHASE`, and it's abandoned when the joiner
    leaves.
  - Unit: spawns are inside the arena and don't overlap arena colliders.
- **Lobby visibility.** It shows in the lobby from here on. Don't cut a release until step 4, or
  hide its tile until then.

### Step 2: walking, looking and jumping

- **Players.** The host spawns a `Shooter` + `ShooterState` + `Position` + `LinearVelocity` +
  `RigidBody::Kinematic` + `Collider::capsule` per participant, with
  `PredictionTarget`/`InterpolationTarget`/`ControlledBy` as in `shootout/gunner.rs`, including
  how the host's own player is left out of `InterpolationTarget`. On the owning (`Predicted`)
  client, attach `RigidBody::Kinematic` + `Collider::capsule` via observer; never attach
  `RigidBody` on `Interpolated` peers.
- **Input.**
  - `ShooterInput { move_x: i8, move_z: i8, yaw, pitch, jump, fire }`, buffered in
    `FixedPreUpdate` reading `controls::actions::*` and using `mark_controlled`.
  - Mouse look reads `AccumulatedMouseMotion` in `Update` into a local `LookAngles` resource. The
    gamepad's right stick turns at a set rate.
  - Mouse sensitivity is a `config.rs` constant for now.
- **Cursor grab.**
  - Grab it while playing, the window is focused, and no `SessionMenuScreen` is open.
  - Release it on Esc, on focus loss, and on leaving `PHASE`.
  - Check the Bevy 0.20 cursor API (`CursorOptions`) before writing it.
- **Movement (`movement.rs`).** Kinematic controller using Avian's `MoveAndSlide` `SystemParam`:
  - Walk relative to yaw, with diagonals no faster.
  - Gravity, ground check (slope limit), and jumping only when grounded.
  - `MoveAndSlide::move_and_slide` slides smoothly along walls, climbs ramps, and lands on
    platforms.
  - Player-vs-player collision/separation via `CollisionLayers` (respecting host vs joiner
    prediction ownership).
- **Drawing.**
  - Other players: a capsule in their colour with a visor showing where they look, and a name
    tag (attached once `Position` is present on `Interpolated` entities).
  - Your own body isn't drawn. A simple box "gun" is parented to the camera.
  - `LightyearAvianPlugin` handles `Position` → `Transform` syncing and frame interpolation.
- **Tests:**
  - Integration: a joiner holding W moves on the host too. Jumping lands back on the floor.
  - Integration: setting a look angle on the joiner turns its body on the host.
  - Unit / headless app: walking into a wall slides, climbing a ramp gains height, landing on a
    platform stops the fall, and you can't jump in mid-air.

### Step 3: shooting and knockouts

- **Firing.**
  - Fire with a cooldown (`NextShot`, predicted).
  - The shooter draws its own ball at once, guarded against rollback duplicates like
    `LastLocalShot`.
  - The host spawns the authoritative ball, caught up from the shot's tick (port
    `catch_up_shot`), and sends `ShotFired` to everyone else.
- **Paint balls.** Each tick: step with a little gravity, then test the swept segment with
  Avian's `SpatialQuery` (`cast_ray` / `cast_shape` with `SpatialQueryFilter` excluding the
  shooter) against arena colliders (a splat) and player colliders (a hit, host only).
- **Damage.** `Health` drops by one per hit (start with 4). At 0 the player is knocked out:
  `Scoreboard` +1 for the shooter and +1 death for the target. Trigger a local
  `ShooterKnockedOut` event for effects.
  - Call `PartyStats::record_shot_fired` / `record_shot_hit` so the existing awards count this
    minigame.
- **HUD.** Crosshair, health, and a hit marker when your shot lands.
- **Logs.** `debug!` for hits and knockouts, with names.
- **Tests:**
  - Headless unit: `SpatialQuery` shot hits a player capsule, stops at cover, ignores the shooter.
  - Headless unit: catch-up stops at a wall.
  - Integration: a joiner shooting the host's still player takes its health down, and knocks it
    out after enough hits. Model this on `tests/integration/shootout.rs`.

### Step 4: respawning and a whole round (playable)

- **Respawning.** A knocked-out player waits `RESPAWN_DELAY` (about 2 s) with the camera held
  where they went down (collider disabled / excluded via `CollisionLayers` while down). Then the
  host moves `Position` to the free spawn point furthest from other players, zeros
  `LinearVelocity`, restores full health, bumps `ShooterState::life + 1`, and gives them a short
  spawn shield. Ensure interpolation snaps across the teleport rather than sliding.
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

- Players beyond `max_players`, and anyone who joins mid-round, see through a player's eyes, with
  that player's health, status and knockouts on the HUD and their name above the "Watching" line
  (`menu/watching.rs`, unchanged). Strafe left/right or Fire switches player; if the watched
  player leaves, it moves on to another.
- Knocked-out players don't watch others: their camera stays where they went down (step 4).
- **Tests:** integration: a peer that joins mid-round watches instead of playing, switches
  players, and moves on when the watched one leaves.

### Step 6: feel

Everything in this step is local. The one thing sent is who knocked each player out last, in the
`Scoreboard`, which is sent on every knockout anyway. Without it, a joiner can't tell who did what
when two knockouts arrive in one packet.

- **Events.** Every peer triggers `ShooterHurt`, `ShooterKnockedOut` and `ShooterRespawned` from
  replicated state, and the effects react to those.
- **Sounds.** `shootout/*.wav` for now: shot, splat, hit, knockout and respawn, quieter further
  from the camera. Being hit is the hit sound, slowed down.
- **Paint splats** (`visuals/splats.rs`) where balls hit blocks: thin quads just off the surface,
  moved in from the edges of the face, 200 at most. Bevy 0.20's decals need a depth prepass
  (forward) or bindless textures (clustered), too much for weak GPUs.
- **Kill feed** (`visuals/kill_feed.rs`, top right, with the emote feed moved below it).
- **Feel** (`visuals/feel.rs`): the gun and camera kick on firing, a red flash at the screen's
  edges when hit, a freeze and shake when knocked out, and a smaller shake for whoever did it.
- **Emotes** over players' heads (`menu/emotes.rs`), as flat pictures in the arena so walls hide
  them. Your own go in the corner feed.

### Step 7: arenas and options

- **Arenas.** Courtyard, plus Bridge (a deck to walk over or under), Pillars (flat, tall cover) and
  Pyramid (a hill of two steps). All share one floor and outer walls (`SHELL`), and each is the
  same turned half way round.
- **Setting.** `ARENA_SETTING` picks an `ArenaId`, as in Shootout, and the lobby tile shows its
  thumbnail. The `ArenaId` is on the round entity next to `StartTick`, so a joiner has the
  colliders before anyone can move.
- Mouse and gamepad sensitivity and Invert Y are on the Controls screen (`AimSettings` in
  `controls.rs`, added earlier).
- `README.md` and `ideas.md` updated.
- **Tests:**
  - Unit, for every arena: spawns are clear, both halves match, ramps lead somewhere, and nobody
    can jump over the outer walls. Walking over and under the bridge, and up the pyramid.
  - Integration: a joiner and a late watcher get the arena the host picked, two rounds in a row.

### Step 8: netcode check-up

- Integration tests with `lagged_pair`, like `a_race_holds_up_over_an_average_connection`:
  moving, jumping and shooting stay in line over `LagPreset::Average`.
- Look at the `max_rollback_ticks` note in `TODO.md` (racing). Jumping makes prediction errors
  easier to see than walking does.
- Decide whether hits need host-side lag compensation, from playtests. If they do: enable
  `lightyear_avian3d`'s built-in `lag_compensation` feature (`LagCompensationPlugin` +
  `LagCompensationSpatialQuery`) to test shots against where the target was on the shooter's
  screen.

## Check these first (APIs and risks)

- Bevy 0.20.1's feature names and the cursor grab API. Check against
  `~/.cargo/registry/src/*/bevy-0.20.1/`, not from memory.
- `avian3d` 0.8 + `lightyear_avian3d` 0.31 footguns (see
  `~/.cargo/registry/src/*/lightyear_avian3d-0.31.0/src/plugin.rs`):
  - Disable `PhysicsTransformPlugin` and `PhysicsInterpolationPlugin` on `PhysicsPlugins`.
  - Never add `RigidBody` to `Interpolated` entities; attach visuals only once `Position` (and
    `Rotation`, if replicated) are present.
  - Verify `Time<Physics>` pause/unpause cleanly isolates 2D minigames and headless tests.
  - Verify respawn teleports snap cleanly without `FrameInterpolate` / correction sliding across
    the arena.
- A 3D gameplay camera and the 2D UI camera on the same window: MSAA and HDR must match, or the
  UI disappears or warns.
- Shadows on weak GPUs: if it's slow, turn down the shadow map size or the cascades in
  `config.rs`.
- Build time and binary size after adding 3D + Avian3d (step 0). Release builds embed `assets/`,
  but primitives add nothing there.
- 8 players × `Position` + `LinearVelocity` + `ShooterState` at `SEND_INTERVAL` (64 Hz): check
  bandwidth and rollback cost with 8 local peers.

## Later (not in this plan)

See *3D Shooter* in `ideas.md`.
