# Ideas

Ways to make the minigames and the party more fun. Not planned work: pick from here, then move
what you pick into `TODO.md` or just build it.

**Cheap** marks ideas that fit the netcode as it is: the host already decides that part alone, or
every peer can work it out the same way from what it already has.

## Top picks

- [x] **Spectators bet on Pong matches.** Pong is played as a knockout tournament, so most
      players spend it watching. Let them pick a winner before each match on the next-match
      screen, and give a point for a correct call. Watching becomes playing. (Done: see
      `tournament/bets.rs` and `menu/next_match.rs`.)
- [x] **Impact feedback.** Only 3D Shooter and Dodge have screen shake so far. A small shake
      on knockouts, hard bumps and fast Pong hits, a 2–3 frame freeze on a knockout, and sparks
      when cars collide. All local to each peer, nothing sent. **Cheap.** (Done: see
      `minigames/impact.rs` and `minigames/racing/bump_visuals.rs`.)
- [x] **Dodge roll in Shootout.** A short dash with a cooldown turns "trade shots" into "read and
      dodge". Paint balls are already slow enough to dodge. (Done: see
      `minigames/shootout/roll.rs`.)

## Pong

- [ ] **Spin**: a paddle that's moving when it hits the ball curves the ball's path. Rewards skill
      and varies rallies. **Cheap**: only the host simulates the ball.
- [x] **Rally heat**: the ball changes colour or leaves a trail as it speeds up
      (`BALL_HIT_SPEEDUP`), so a long rally visibly gets tense. (Done: the faster it goes, the
      longer the streak behind it. See `minigames/paddle_model.rs`.)
- [ ] **Serve control**: the player who conceded (or scored) holds the ball briefly and picks the
      angle, instead of a random serve.
- [ ] **Chaos events** as a lobby setting: multi-ball after a long rally, a paddle that shrinks
      after each goal it scores (a built-in comeback), or a moving obstacle in the middle.
- [x] **Match point**: a "MATCH POINT" banner and a zoomed-in camera for the deciding goal. (Done: see `minigames/two_player_pong/match_point.rs`.)

## Racing

- [ ] **Drift boost**: a long drift charges a short burst of speed. The skid-mark code already
      works out how much a car is sliding.
- [ ] **Hazards**: oil slicks dropped from the car, or cones you can knock into others.
- [ ] **Placement drama**: "FINAL LAP!" and a camera pan across the cars at the finish.

## Shootout

- [ ] **More pickups**: bouncing shots that ricochet off cover once, a big slow paint ball that
      pushes players back, speed boots, or a short invisibility.
- [ ] **Knockback** on hit, so shots push players into the closing sudden-death border. Ties two
      existing systems together.
- [ ] **Destructible cover** that wears down as paint hits it, so the arena changes during a
      round.
- [ ] **Knocked-out players stay involved**: they float as ghosts and can drop a slow paint ball,
      or pick where the next pickup appears. Being knocked out first is the least fun part of a
      free-for-all.

## 3D Shooter

- [ ] **Weapon pickups**, reusing Shootout's buffs, on the spots worth fighting over: the bridge,
      the top of the pyramid.
- [ ] **Teams**, reusing Shootout's team mode.
- [ ] **Headshots**: a second, smaller box that takes more health. **Cheap**: only the host decides
      hits.
- [ ] **Cover that breaks** as paint hits it.
- [ ] **Third-person camera** as a display option.
- [x] **Models** in place of the capsules. (Done: see `minigames/shooter3d/visuals/characters.rs`.)

## Dodge

- [ ] **High lasers** in another colour that only hit players in the air, so jumping isn't always
      right. **Cheap**: another height in `Lasers`.
- [ ] **Knocked-out players fire the cannons**: each takes over one and picks when and where. Going
      out first is the least fun part of a last-one-standing game.
- [ ] **A shove**, to push someone into a laser.
- [ ] **Floor that breaks** where bombs land, so there's less and less of it to stand on.
- [ ] **Heart pickups** in the spots hardest to reach.

## Across the party

- [ ] **Final round worth double points**, announced on the next-round screen, so the party isn't
      decided before the end.
- [ ] **Comeback help**: last place starts at the front of the racing grid, or gets an extra hit
      point in Shootout.
- [x] **Reactions**: keys 1–4 show a small emoji over your player and on spectators' screens.
      (Done: see `emotes.rs` and `menu/emotes.rs`.)
- [x] **Awards on the party-over screen**: "Most bumps", "Sharpshooter", "Opera Star", etc.
      (Done: see `party/awards.rs` and `menu/party.rs`.)

## New minigames that reuse what's built

- [x] **Sumo**: racing's car bump physics on a round platform that shrinks. Last car on it wins. (Done: see `minigames/sumo.rs`.)
- [x] **Dodge**: lasers to jump over, cannonballs and bombs to run from, in 3D. Last one standing
      wins. (Done: see `minigames/dodge.rs`.)
- [x] **Skiing**: a 3D race down a new slope every time, around trees and over ramps, ahead of an
      avalanche. (Done: see `minigames/skiing.rs`.)
- [ ] **Pong Royale: a second ball** once three or four are playing, if one feels slow.
- [ ] **King of the Hill**: Shootout's movement with no guns, just shoving. Points for time spent
      in a zone that moves.
- [ ] **Hot Potato**: tag games are cheap to network, and the "who has it" moments are a lot of
      fun.
