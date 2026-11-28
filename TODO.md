# TODO

Priority scale: **5** (very important) → **1** (not important).

APIs noted below were checked against the Lightyear 0.31 / Bevy 0.20.1 sources in `~/.cargo/registry`.

## Priority 5 — Very important

- [ ] **[5/5] Playing over the internet without port forwarding.** Today the host forwards UDP port
      5000 (documented in the README), which is the biggest barrier to casual online play with
      friends. Alternatives: a relay server, or Steam networking. Lightyear 0.31 ships
      `lightyear_steam` and `lightyear_p2p` crates (not looked into yet).

## Priority 4 — Important

- [ ] **[4/5] Skid marks depend on the frame rate.** `leave_skid_marks` runs in `Update` and divides
      each change in `CarState` by the frame's `delta_secs`. Cars driven in `FixedUpdate` (all
      of them on the host and on a driver's machine) only change on 128 Hz ticks. On a 144–240 Hz
      screen, a frame with a tick sees 7.8 ms of driving in a 4–7 ms frame, so cornering and
      braking look up to ~1.9× harder and marks start too easily. At 60 Hz, 2 or 3 ticks per
      frame make it swing between 0.9× and 1.4×. Moving the system to `FixedUpdate` would break
      interpolated cars (every car, for a spectator), which change every frame. Divide by
      the time the change covers instead: ticks run × the fixed timestep for driven cars, the
      frame time for interpolated ones. Or read the state the car is drawn at
      (`smoothed`, in `minigames/smoothing.rs`): it moves on by exactly the frame's time for
      every car, so dividing by `delta_secs` is right, and marks line up with the drawn car.

      How many marks there are, and how dark they look, depends on the frame rate too.
      `leave_skid_marks` spawns one sprite per rear wheel per frame, and `fade_skid_marks`
      rewrites every mark's colour every frame: up to ~3,500 live sprites with 4 skidding cars
      at 144 Hz, ~11,500 with 8 at 240 Hz. Each strip reaches `WIDTH / 4` past both ends, so
      neighbours overlap by 0.8 units. At 240 Hz a car at top speed moves ~0.83 units a frame,
      so almost the whole mark is drawn twice (alpha ~0.70 instead of 0.45), and slower skids
      three times. At 60 Hz only ~24% is. Lay a strip only once the wheel has moved a set
      distance (2–3 units, keeping the last point per wheel in `SkidTrail`), and cap how many
      there are.
- [ ] **[4/5] The host draws the joiner's Pong paddle and the ball a tick at a time.** They're
      replicated with `InterpolationTarget`s that include the host's own player
      (`AllExceptSingle(owner)`, `All`), so the host marks them `Interpolated` though it never
      interpolates them, and `remember_previous_tick` (`minigames/smoothing.rs`) leaves them
      unsmoothed: they stutter on screens faster than 128 Hz. Leave the host's own player out of
      those targets, as racing (`spawn_cars`), shootout (`spawn_gunners`), and sumo (`spawn_cars`)
      do.
- [ ] **[4/5] Music.** Everything is ready (`PlayMusic` / `StopMusic` in `sound.rs`, the Sound
      screen's Music volume slider, Ogg Vorbis support) except the tracks. Pick where each starts,
      e.g. a theme on `OnEnter(AppState::MainMenu)`. Switching tracks cuts straight over; fading
      between them needs `bevy_kira_audio` (check it supports Bevy 0.20 first) or fading
      `AudioSink` volumes by hand.
- [ ] **[4/5] Find games on the local network.** The host announces itself (UDP broadcast or mDNS),
      and the menu lists games to click instead of typing an IP address.

## Priority 3 — Medium

- [ ] **[3/5] The Esc hint and the watching line overlap on narrow windows.** Both sit 8 px from the
      bottom: the hint on the left (`spawn_menu_hint` in `menu.rs`, `"Esc: menu"`), `WatchingText`
      centred (`menu/watching.rs`). In Fira Mono, `"Watching: Player 1 vs Player 2 (semi-final)"`
      is ~540 px wide, so in a 640 px window (`--left`/`--right` on a 1280 px screen) or with two
      16-character names on windows narrower than ~850 px, it overlaps the hint. Move one of them
      up.
- [ ] **[3/5] Anyone who can reach a host can join.** `PRIVATE_KEY` (`src/config.rs`) is all zeros
      and joiners mint their own connect tokens, so the key isn't a secret (it can't be while it
      ships inside an open-source client). Fine on a LAN, but a port-forwarded or public host
      accepts anyone who finds the address. A crafted token gets no further than a normal join
      (`name_from_user_data` cleans the name). Add a session password checked after connecting, or
      tokens handed out by a relay server.
- [ ] **[3/5] Racing over long distances.** Over a round trip of ~150 ms or more *with* packet loss,
      a joiner's car can stay out of line with the host's. Seen with `--lag=poor` (about 200 ms,
      10% lost): a joiner's car stopped 20 units from where the host had it, and stayed there.
      Steady round trips up to 170 ms with no loss were fine, as was `--lag=average` (about 110 ms,
      2% lost), so it doesn't affect players in one country (typically 10–50 ms).

      It takes both: lost or late inputs make the joiner's prediction wrong, and Lightyear refuses
      to correct it, because a correction arrives about a round trip after its tick and it won't
      roll back more than `RollbackPolicy::max_rollback_ticks` (default 20, which at 128 Hz is
      156 ms; it logs "Trying to do a rollback of N ticks. The max is 20! Aborting"). Raising
      that to 64 on the joiner's `PredictionManager` (`JoinSession`, in `network/transport.rs`)
      fixed it in a test, at the cost of replaying up to 64 ticks in a frame. A lower
      `TICK_RATE` covers more time with the same 20 ticks. Check a fix with
      `a_race_holds_up_over_an_average_connection` (`tests/integration/racing.rs`) set to
      `LagPreset::Poor`.
- [ ] **[3/5] One generic input setup for every minigame.** The five `*_input.rs` files repeat the
      same wiring: a context component, a `#[derive(InputAction)]` struct per action, a system
      that (re)spawns the actions when the phase starts or `Controls` change, and a
      `mark_controlled_*` observer. Now that each minigame lists its controls in
      `MinigameInfo::controls`, `controls.rs` could have one `InputAction` type per `Verb` (one
      match from `Verb` to `spawn_action`), a `MinigameControlsPlugin::<Ctx>::new(game, PHASE)`
      that spawns them from `game.info().controls`, and a generic
      `mark_controlled::<Marker, Input>` observer. Each file would keep only its input struct,
      its buffer system and its Lightyear `InputPlugin`. *(Note: changes replicated registration
      order; safe since `PROTOCOL_ID` comes from the version, but host and joiners must match.)*
- [ ] **[3/5] Tournament matches at the same time.** Today matches run one after another, with
      everyone else watching (`"Watching: …"` and the bracket on the next-match screen). That's
      slow with many players: 8 players is 7 matches. Running them at once needs a match id on
      every entity, because Pong assumes one of everything (`Single<&mut PongScore>`, one ball,
      and `abandon_without_both_players` counts every paddle). Lightyear's rooms (`RoomPlugin` /
      `RoomId`, in `lightyear_replication`'s visibility module) can limit which matches each
      client receives. Spectators then pick which match to watch (a key to cycle through them),
      so they need to receive every match.

## Priority 2 — Low

- [ ] **[2/5] Reconsider `TICK_RATE` (128 Hz) and `SEND_INTERVAL` (64 Hz)** now that movement is
      smoothed between ticks (`minigames/smoothing.rs`). 64 Hz ticks and a 20–32 Hz send rate
      would roughly halve CPU and bandwidth and double rollback time coverage. Measure first. A
      lower tick rate also tightens tunnelling limits written in terms of it: `BALL_MAX_SPEED`
      (`minigames/two_player_pong/config.rs`), racing checkpoint thickness, and max car/dash
      collision speeds (compile-time checked in `racing/bumps.rs` and `sumo/bumps.rs`). A lower
      send rate makes other players' paddles and spectated cars show slightly later, and smoothing
      draws things a tick late (15.6 ms at 64 Hz instead of 7.8 ms).
- [ ] **[2/5] Pong's ball sinks into a paddle on fast hits.** `step_ball` turns the ball around on
      a hit but leaves it where the step ended: up to `BALL_MAX_SPEED / TICK_RATE` ≈ 4.7 units
      inside the paddle (the ball is 8 wide), for one tick. When it bounces, put it back in
      front of the face (or mirror the overshoot). Cosmetic.
- [ ] **[2/5] Spectators don't hear bumps** in racing (and sumo). Only the host and drivers work
      bumps out (`CarsBumped` / `SumoCarsBumped`); a spectator's cars are interpolated. Spectators
      could check `contact` between the cars as they're drawn instead.
- [ ] **[2/5] Blend out rollback snaps on drivers' screens**, if playtests show they look bad.
      Every driver predicts every car from inputs the host rebroadcasts, which arrive late, so a
      rollback snaps other players' cars to the corrected spot in one frame. On a LAN that's a
      few degrees of heading when a driver's steering arrives late, and more when a bump came
      out differently. Over the internet (~100 ms) a late steer would be ~20°.
      `.add_linear_correction::<D>()` on `CarState` eases snaps out over a few frames. It needs
      `CarState: Diffable<D>` (`lightyear_replication`'s `diffable.rs`), with a heading
      difference that goes the short way round (`add_correction()` would also need `Default`).
      Correction adds Lightyear's `FrameInterpolationPlugin` and needs `FrameInterpolate` on the
      corrected cars, which then takes over from `PreviousTick` smoothing
      (`minigames/smoothing.rs`): drop `PreviousTick` for those cars, or they're blended twice.
      Only give it to predicted cars, never the host's: it writes the blend into `CarState`,
      marking it changed every frame, so the host would re-send idle cars. Pong paddles don't
      need it: only the owner predicts one, and nobody else's input moves it.
- [ ] **[2/5] Party rounds as a setting.** Minigame settings are generic
      (`minigames/settings.rs`), but `PartyRounds` / `ChangeRounds` (`party.rs`) still repeat
      the pattern on their own: a replicated number, a command that changes it within limits, an
      observer spawning it on `Started`, a system keeping it up to date, and a lobby picker.
      Letting `SettingId` name the party's setting too would remove the copy and
      `MenuButton::ChangeRounds`. *(Changes replicated registration order; keep host/joiner
      versions in sync.)*

## Priority 1 — Not important

- [ ] **[1/5] Small duplications.** `spawn_cars` (racing/sumo) and `spawn_paddles` repeat a
      "participants still here" lookup that could be a `Participants` method.
