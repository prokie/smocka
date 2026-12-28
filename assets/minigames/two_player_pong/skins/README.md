# Paddle skins

A skin changes how a paddle looks in Pong and Pong Royale. It doesn't change how it plays:
the shape (Classic, Bumper, Wedge, Split) does that. Players pick both on the setup screen.

In the game a skin lies on top of the 3D paddle, whose sides are in the player's colour.

`wood/` is the example skin. Copy its layout.

## Files

Each skin is one folder with **8 images**, two for each shape:

| File | What it is |
|---|---|
| `classic.png`, `bumper.png`, `wedge.png`, `split.png` | **Art.** Drawn exactly as you paint it, on top. |
| `classic_color.png`, `bumper_color.png`, … | **Colour layer.** Drawn underneath, in the player's colour. |

The colour layer is how players tell paddles apart. Paint it in white and greys: white becomes
the player's full colour (blue, red, green…), grey a darker shade, and black stays black.
Wherever the art is see-through, the colour layer shows. In `wood/` the art leaves both ends
open, so the caps come out in the player's colour.

## Rules

- **Size:** every image is **48 × 168 pixels** with a transparent background. A different size
  gets stretched, and `cargo test` will fail. Only Split fills the full height. Classic, Bumper
  and Wedge are shorter, with about 10 pixels left empty above and below. That's on purpose:
  the ball doesn't bounce there.
- **Direction:** the paddle stands upright, with the side that hits the ball facing **right**.
  The game turns it for each side of the arena.
- **Outline:** keep inside the shape's outline. Trace `../paddle_classic.png`,
  `../paddle_bumper.png`, `../paddle_wedge.png` and `../paddle_split.png`. The ball bounces off
  that outline, not off what you paint, so art sticking out looks like the ball goes through it.
  Split's middle gap has to stay empty, since the ball can pass through there.
- **Player colour:** leave some of the colour layer showing (ends, stripes, a rim…) so everyone
  can see whose paddle it is.

## Adding a skin

1. Make a new folder here, named in lowercase (e.g. `planet/`), with the 8 images.
2. Ask for it to be added to `PaddleSkin` in `crates/smocka-shared/src/minigames/paddle_skin.rs`,
   with a name and a one-line description for the setup screen.
3. Run `cargo test` to check every image is there and the right size.
