"""Draw the placeholder art for every minigame, in the game's flat style, for a 1080p screen, plus
the 2D minigames' lobby thumbnails (Shootout and Mimic), the menus' icons, and the app's own icon.
The 3D minigames' lobby thumbnails are captured from the real game by `thumbnails.py`.

Everything is laid out in world units (the 640x360 virtual screen, y up, (0, 0) in the middle) and
drawn at ART_SCALE texture pixels per unit. Shapes are drawn SUPERSAMPLE times bigger still and
then shrunk, for smooth edges.

Shapes that gameplay depends on (the racing track, Pong's paddles) use the same constants as each
minigame's config.rs (crates/minigames/<minigame>/src/config.rs), and the racing track the same
pieces as crates/minigames/racing/src/track.rs: keep them in step. Run from the repository root:

    uv run --project tools make-art

Then press F3 in a race to check that the road edges line up with the art.
"""

import math
import random
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from itertools import pairwise, starmap
from pathlib import Path
from typing import Final

from PIL import Image, ImageChops, ImageDraw, ImageFilter

type RGBA = tuple[int, int, int, int]

ART_SCALE: Final[int] = 3  # config::display::ART_SCALE
SUPERSAMPLE: Final[int] = 4
VIEW_W: Final[float] = 640.0  # config::display::VIEW_WIDTH
VIEW_H: Final[float] = 360.0  # config::display::VIEW_HEIGHT
TRACK_W: Final[float] = 2.0 * VIEW_W  # minigames::racing::config::TRACK_WIDTH
TRACK_H: Final[float] = 2.0 * VIEW_H  # minigames::racing::config::TRACK_HEIGHT

# Keep in step with minigames::racing::config.
GRID_ROW: Final[float] = 24.0  # GRID_ROW_SPACING
GRID_LANE: Final[float] = 14.0  # GRID_LANE_OFFSET
CAR_LENGTH: Final[float] = 16.0  # CAR_LENGTH
CAR_WIDTH: Final[float] = 10.0  # CAR_WIDTH


@dataclass(frozen=True)
class TrackLayout:
    """Keep in step with minigames::racing::track::Layout."""

    name: str  # the art's file name, in assets/minigames/racing/
    size: tuple[float, float]
    start_line: tuple[float, float]
    road_half_width: float
    # Its pieces, leaving out the checkpoints and boost pads (the game draws those): ("straight",
    # length) or ("turn", radius, degrees), with positive degrees turning left.
    pieces: list[tuple]
    crossing: tuple[float, float] | None = None
    # Which way cars face on the grid. Only 0 (right) is drawn.
    start_heading: float = 0.0


# Keep in step with minigames::racing::track: FIGURE_EIGHT and OVAL.
FIGURE_EIGHT: Final[TrackLayout] = TrackLayout(
    name="figure_eight",
    size=(TRACK_W, TRACK_H),
    start_line=(-120.0, -80.0),
    road_half_width=32.0,
    crossing=(100.0, -80.0),
    pieces=[
        ("straight", 320.0),
        ("straight", 240.0),
        ("turn", 90.0, 90.0),
        ("straight", 170.0),
        ("turn", 90.0, 90.0),
        ("straight", 40.0),
        ("turn", 50.0, 90.0),
        ("straight", 40.0),
        ("turn", 64.0, -90.0),
        ("turn", 64.0, -90.0),
        ("straight", 40.0),
        ("turn", 50.0, 90.0),
        ("straight", 120.0),
        ("straight", 492.0),
        ("turn", 64.0, 90.0),
        ("turn", 64.0, 90.0),
        ("straight", 120.0),
        ("straight", 340.0),
        ("turn", 80.0, -90.0),
        ("straight", 212.0),
        ("straight", 30.0),
        ("turn", 100.0, -90.0),
        ("straight", 210.0),
        ("straight", 60.0),
        ("straight", 150.0),
        ("turn", 100.0, -90.0),
        ("turn", 100.0, -90.0),
        ("straight", 300.0),
    ],
)
OVAL: Final[TrackLayout] = TrackLayout(
    name="oval",
    size=(TRACK_W, TRACK_H),
    start_line=(0.0, -260.0),
    road_half_width=40.0,
    pieces=[
        ("straight", 100.0),
        ("straight", 180.0),
        ("turn", 260.0, 90.0),
        ("turn", 260.0, 90.0),
        ("straight", 100.0),
        ("straight", 180.0),
        ("straight", 280.0),
        ("turn", 260.0, 90.0),
        ("turn", 260.0, 90.0),
        ("straight", 280.0),
    ],
)
TRACKS: Final[list[TrackLayout]] = [FIGURE_EIGHT, OVAL]

# Keep in step with minigames::two_player_pong::config.
PADDLE_WIDTH: Final[float] = 8.0  # PADDLE_WIDTH
PADDLE_HEIGHT: Final[float] = 48.0  # PADDLE_HEIGHT

# Keep in step with minigames::shootout::config and minigames::shootout::arena.
SHOOTOUT_W: Final[float] = 1.5 * VIEW_W  # ARENA_WIDTH
SHOOTOUT_H: Final[float] = 1.5 * VIEW_H  # ARENA_HEIGHT
SHOOTOUT_BORDER: Final[float] = 8.0  # BORDER
GUNNER_RADIUS: Final[float] = 8.0  # GUNNER_RADIUS
PAINT_BALL_RADIUS: Final[float] = 3.0  # PAINT_BALL_RADIUS
PICKUP_RADIUS: Final[float] = 8.0  # PICKUP_RADIUS


@dataclass(frozen=True)
class ShootoutArena:
    """Keep in step with minigames::shootout::arena::ArenaLayout."""

    name: str  # the art's file name, in assets/minigames/shootout/
    cover: list[tuple[float, float, float, float]]
    floor_a: RGBA
    floor_b: RGBA
    floor_line: RGBA
    wall: RGBA
    wall_top: RGBA
    accent: RGBA


# SPAWNS, the first four.
SHOOTOUT_SPAWNS: Final[list[tuple[float, float]]] = [
    (-420.0, 215.0),
    (420.0, -215.0),
    (420.0, 215.0),
    (-420.0, -215.0),
]

KERB: Final[float] = 4.0  # kerb width, inside the road on the bends
KERB_SEGMENT: Final[float] = 10.0  # length of each red/white piece
EDGE: Final[float] = 2.0  # dark outline just outside the road

# Colours. Anything drawn white or light grey is tinted per player in the game.
OUTLINE: Final[RGBA] = (28, 30, 40, 255)
WHITE: Final[RGBA] = (255, 255, 255, 255)
LIGHT: Final[RGBA] = (214, 216, 224, 255)
GRASS_A: Final[RGBA] = (92, 176, 84, 255)
GRASS_B: Final[RGBA] = (102, 188, 92, 255)
GRASS_EDGE: Final[RGBA] = (52, 104, 56, 255)
ROAD: Final[RGBA] = (78, 80, 92, 255)
KERB_RED: Final[RGBA] = (226, 70, 70, 255)
KERB_WHITE: Final[RGBA] = (245, 245, 245, 255)
LINE_DARK: Final[RGBA] = (30, 30, 36, 255)
FLOOR_A: Final[RGBA] = (62, 58, 54, 255)
FLOOR_B: Final[RGBA] = (66, 62, 57, 255)
FLOOR_LINE: Final[RGBA] = (54, 50, 47, 255)
WALL: Final[RGBA] = (112, 104, 96, 255)
WALL_TOP: Final[RGBA] = (138, 129, 119, 255)
BARREL: Final[RGBA] = (44, 44, 50, 255)
BOX_JUNCTION: Final[RGBA] = (240, 196, 64, 255)
ASSETS: Final[Path] = Path("assets/minigames")
MENU_ASSETS: Final[Path] = Path("assets/menu")
EMOTE_ASSETS: Final[Path] = Path("assets/emotes")

# A minigame's tile in the lobby shows a 16:9 thumbnail, made from its art at a quarter of 1080p.
THUMBNAIL_SIZE: Final[tuple[int, int]] = (480, 270)
# Keep in step with players::PLAYER_COLORS: the first four, to tint players' things in thumbnails.
PLAYER_TINTS: Final[list[tuple[float, float, float]]] = [
    (0.35, 0.65, 1.0),  # blue
    (1.0, 0.4, 0.4),  # red
    (0.45, 0.9, 0.45),  # green
    (1.0, 0.85, 0.3),  # yellow
]
# Players' things are drawn this much bigger in thumbnails, which the lobby shows small, so they
# still read.
THUMBNAIL_SPRITE_SCALE: Final[float] = 2.5


class Canvas:
    """A `width` x `height` drawing area in world units, y up, with (0, 0) in the middle."""

    def __init__(
        self,
        width: float,
        height: float,
        background: RGBA = (0, 0, 0, 0),
        supersample: int = SUPERSAMPLE,
    ) -> None:
        self.width = width
        self.height = height
        self.supersample = supersample
        self.scale = ART_SCALE * supersample
        size = (round(width * self.scale), round(height * self.scale))
        self.image = Image.new("RGBA", size, background)
        self.draw = ImageDraw.Draw(self.image)

    def point(self, x: float, y: float) -> tuple[float, float]:
        return ((x + self.width / 2) * self.scale, (self.height / 2 - y) * self.scale)

    def box(self, x0: float, y0: float, x1: float, y1: float) -> list[float]:
        left, top = self.point(min(x0, x1), max(y0, y1))
        right, bottom = self.point(max(x0, x1), min(y0, y1))
        return [left, top, right, bottom]

    def rect(
        self,
        x0: float,
        y0: float,
        x1: float,
        y1: float,
        fill: RGBA | None,
        radius: float = 0.0,
        outline: RGBA | None = None,
        width: float = 0.0,
    ) -> None:
        self.draw.rounded_rectangle(
            self.box(x0, y0, x1, y1),
            radius=radius * self.scale,
            fill=fill,
            outline=outline,
            width=round(width * self.scale),
        )

    def polygon(
        self,
        points: list[tuple[float, float]],
        fill: RGBA,
        outline: RGBA | None = None,
        width: float = 0.0,
    ) -> None:
        self.draw.polygon(
            list(starmap(self.point, points)),
            fill=fill,
            outline=outline,
            width=round(width * self.scale),
        )

    def line(self, x0: float, y0: float, x1: float, y1: float, fill: RGBA, width: float) -> None:
        self.draw.line(
            [self.point(x0, y0), self.point(x1, y1)],
            fill=fill,
            width=round(width * self.scale),
        )

    def ellipse(
        self,
        x0: float,
        y0: float,
        x1: float,
        y1: float,
        fill: RGBA | None,
        outline: RGBA | None,
        width: float,
    ) -> None:
        self.draw.ellipse(
            self.box(x0, y0, x1, y1),
            fill=fill,
            outline=outline,
            width=round(width * self.scale),
        )

    def finished(self) -> Image.Image:
        """The drawing at the size it's used at: ART_SCALE pixels per world unit."""
        size = (round(self.width * ART_SCALE), round(self.height * ART_SCALE))
        return self.image.resize(size, Image.Resampling.LANCZOS)

    def save(self, path: Path) -> None:
        image = self.finished()
        image.save(path)
        print(f"Wrote {path} ({image.width}x{image.height})")


# Racing


def grid_slots(track: TrackLayout) -> Iterator[tuple[float, float]]:
    """The same positions as Track::grid_position, for 8 cars."""
    fx, fy = math.cos(track.start_heading), math.sin(track.start_heading)
    sx, sy = track.start_line
    for slot in range(8):
        row, outside = slot // 2, slot % 2 == 1
        back = GRID_ROW * (row + 1) + (GRID_ROW / 2 if outside else 0)
        lane = -GRID_LANE if outside else GRID_LANE
        yield sx - fx * back - fy * lane, sy - fy * back + fx * lane


# A point on the track's centre line: x, y, and which way the track runs there (radians).
type TrackPoint = tuple[float, float, float]


def track_pieces(track: TrackLayout) -> list[tuple[tuple, list[TrackPoint]]]:
    """Each of the track's pieces, with points along it at most 1 unit apart, both ends included,
    followed on from the start line as track.rs does."""
    x, y = track.start_line
    heading = track.start_heading
    pieces = []
    for piece in track.pieces:
        kind, *size = piece
        if kind == "straight":
            (length,) = size
            count = max(1, math.ceil(length))
            points = [
                (x + math.cos(heading) * length * i / count, y + math.sin(heading) * length * i / count, heading)
                for i in range(count + 1)
            ]
        else:
            radius, degrees = size
            sweep = math.radians(degrees)
            side = 1.0 if sweep > 0 else -1.0
            # The circle's centre is off to the side the car turns towards.
            cx = x - math.sin(heading) * radius * side
            cy = y + math.cos(heading) * radius * side
            start = math.atan2(y - cy, x - cx)
            count = max(2, math.ceil(abs(sweep) * radius))
            points = []
            for i in range(count + 1):
                angle = start + sweep * i / count
                points.append(
                    (cx + math.cos(angle) * radius, cy + math.sin(angle) * radius, heading + sweep * i / count),
                )
        pieces.append((piece, points))
        x, y, heading = points[-1]
    return pieces


def offset(point: TrackPoint, distance: float) -> tuple[float, float]:
    """The point `distance` to the left of `point` on the centre line (to the right if negative)."""
    x, y, heading = point
    return x - math.sin(heading) * distance, y + math.cos(heading) * distance


def band(canvas: Canvas, points: list[TrackPoint], near: float, far: float, fill: RGBA) -> None:
    """The strip between `near` and `far` to the left of the line through `points` (to the right
    if negative)."""
    for a, b in pairwise(points):
        canvas.polygon([offset(a, near), offset(b, near), offset(b, far), offset(a, far)], fill)


def kerbs(
    canvas: Canvas,
    half_width: float,
    radius: float,
    degrees: float,
    points: list[TrackPoint],
) -> None:
    """Red and white kerbs along the edges of a bend, inside the road, in pieces about
    KERB_SEGMENT long along the edge. A bend so tight that its inside edge nearly meets the
    circle's centre gets none on the inside, where they'd only be a dot."""
    inside = 1.0 if degrees > 0 else -1.0
    for sign in (1.0, -1.0):
        if sign == inside and radius - half_width < 2 * KERB:
            continue
        near, far = sign * (half_width - KERB), sign * half_width
        piece: list[TrackPoint] = [points[0]]
        colour = 0
        travelled = 0.0
        for a, b in pairwise(points):
            piece.append(b)
            travelled += math.dist(offset(a, far), offset(b, far))
            if travelled >= KERB_SEGMENT:
                band(canvas, piece, near, far, (KERB_RED, KERB_WHITE)[colour])
                piece, colour, travelled = [b], 1 - colour, 0.0
        if len(piece) > 1:
            band(canvas, piece, near, far, (KERB_RED, KERB_WHITE)[colour])


def box_junction(canvas: Canvas, crossing: tuple[float, float], half: float) -> None:
    """Yellow criss-cross lines over the square where the road crosses itself, so it reads as a
    crossing at a glance. The square is `half` either side of `crossing`."""
    cx, cy = crossing
    inset = 3.0
    inner = half - inset
    hatch = Canvas(2 * inner, 2 * inner, supersample=canvas.supersample)
    spacing = 8.0
    reach = 2 * inner
    steps = math.ceil(reach / spacing)
    for i in range(-steps, steps + 1):
        d = i * spacing
        hatch.line(d - reach, -reach, d + reach, reach, BOX_JUNCTION, 1.0)
        hatch.line(d - reach, reach, d + reach, -reach, BOX_JUNCTION, 1.0)
    left, top = canvas.point(cx - inner, cy + inner)
    canvas.image.alpha_composite(hatch.image, (round(left), round(top)))
    canvas.rect(cx - inner, cy - inner, cx + inner, cy + inner, None, outline=BOX_JUNCTION, width=1.2)


def draw_track(track: TrackLayout) -> None:
    assert not track.start_heading, "the start line and grid are only drawn facing right"
    half_width = track.road_half_width
    track_w, track_h = track.size
    canvas = Canvas(track_w, track_h, supersample=2)

    # Grass with mowing stripes.
    stripe = 20.0
    for i in range(math.ceil(track_w / stripe)):
        x0 = -track_w / 2 + i * stripe
        canvas.rect(x0, -track_h / 2, x0 + stripe, track_h / 2, (GRASS_A, GRASS_B)[i % 2])

    # Dark edges all round, then the bends' kerbs, then the road over everything, so where the
    # road crosses itself it runs straight over the other stretch's edges.
    pieces = track_pieces(track)
    for _, points in pieces:
        band(canvas, points, -(half_width + EDGE), half_width + EDGE, GRASS_EDGE)
    for (kind, *size), points in pieces:
        if kind == "turn":
            kerbs(canvas, half_width, *size, points)
    for (kind, *_), points in pieces:
        half = half_width - (KERB if kind == "turn" else 0.0)
        band(canvas, points, -half, half, ROAD)
    if track.crossing:
        box_junction(canvas, track.crossing, half_width)

    # Start line: a chequered strip across the road, two squares deep.
    square = 4.0
    sx, sy = track.start_line
    y = sy - half_width
    row = 0
    while y < sy + half_width:
        top = min(y + square, sy + half_width)
        for column in range(2):
            x0 = sx - square + column * square
            colour = KERB_WHITE if (row + column) % 2 else LINE_DARK
            canvas.rect(x0, y, x0 + square, top, colour)
        y = top
        row += 1

    # Grid boxes: a white bracket in front of each starting slot.
    for gx, gy in grid_slots(track):
        nose = gx + CAR_LENGTH / 2 + 2
        half = CAR_WIDTH / 2 + 2
        canvas.line(nose, gy - half, nose, gy + half, KERB_WHITE, 1.2)
        for edge in (gy - half, gy + half):
            canvas.line(nose - 6, edge, nose, edge, KERB_WHITE, 1.2)

    canvas.save(ASSETS / f"racing/{track.name}.png")


# Pong


PADDLE_SHAPES: Final[tuple[str, ...]] = ("classic", "bumper", "wedge", "split")  # PaddleShape
# Every paddle shape's sprite canvas, in world units: pong_paddle::PADDLE_SPRITE_WIDTH / _HEIGHT.
PADDLE_SPRITE_W: Final[float] = 16.0
PADDLE_SPRITE_H: Final[float] = 56.0


def paddle_silhouette(
    canvas: Canvas,
    shape: str,
    fill: RGBA | None,
    outline: RGBA | None = None,
    width: float = 0.0,
) -> None:
    """The outline of a paddle shape (see draw_paddle_shapes), upright and facing +x."""
    half_w, half_h = PADDLE_WIDTH / 2, PADDLE_HEIGHT / 2
    if shape == "classic":
        # Flat rectangle centred at (0, 0).
        canvas.rect(
            -half_w + 0.3,
            -half_h + 0.3,
            half_w - 0.3,
            half_h - 0.3,
            fill,
            radius=3.0,
            outline=outline,
            width=width,
        )
    elif shape == "bumper":
        # Convex curved front bulging +3 units toward +x at the centre.
        steps = 28
        pts: list[tuple[float, float]] = [canvas.point(-half_w + 0.4, -half_h + 0.4)]
        for i in range(steps + 1):
            u = -1.0 + 2.0 * (i / steps)
            y = u * (half_h - 0.4)
            x = (half_w - 0.3) + 3.0 * (1.0 - u * u)
            pts.append(canvas.point(x, y))
        pts.append(canvas.point(-half_w + 0.4, half_h - 0.4))
        canvas.draw.polygon(pts, fill=fill, outline=outline, width=round(width * canvas.scale))
    elif shape == "wedge":
        # Angled chevron V-nose pointing +4 units into +x at the centre.
        poly = [
            canvas.point(-half_w + 0.4, -half_h + 0.4),
            canvas.point(half_w - 0.3, -half_h + 0.4),
            canvas.point(half_w + 3.7, 0.0),
            canvas.point(half_w - 0.3, half_h - 0.4),
            canvas.point(-half_w + 0.4, half_h - 0.4),
        ]
        canvas.draw.polygon(poly, fill=fill, outline=outline, width=round(width * canvas.scale))
    elif shape == "split":
        # Twin pads spanning [-28, -10] and [10, 28] with a 20-unit open centre gap.
        for y0, y1 in SPLIT_PADS:
            canvas.rect(-half_w + 0.3, y0, half_w - 0.3, y1, fill, radius=2.6, outline=outline, width=width)
    else:
        raise ValueError(f"unknown paddle shape {shape}")


SPLIT_PADS: Final[tuple[tuple[float, float], ...]] = ((-27.7, -10.3), (10.3, 27.7))


def draw_paddle_shapes() -> None:
    """Four upright, right-facing (+x) paddle silhouettes on a shared 16x56 world-unit canvas
    (matching minigames::pong_paddle), tinted per player in the game. They're also the Plain
    paddle skin's colour layers (minigames::paddle_skin)."""
    half_w, half_h = PADDLE_WIDTH / 2, PADDLE_HEIGHT / 2

    classic = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
    paddle_silhouette(classic, "classic", WHITE, OUTLINE, 0.9)
    classic.rect(-1.0, -half_h + 5, 1.0, half_h - 5, LIGHT, radius=1.0)
    classic.save(ASSETS / "two_player_pong/paddle_classic.png")

    bumper = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
    paddle_silhouette(bumper, "bumper", WHITE, OUTLINE, 0.9)
    # Inner curved highlight strip.
    highlight: list[tuple[float, float]] = []
    for i in range(17):
        u = -0.82 + 1.64 * (i / 16)
        y = u * (half_h - 2.0)
        x = 0.2 + 2.0 * (1.0 - u * u)
        highlight.append(bumper.point(x, y))
    bumper.draw.line(highlight, fill=LIGHT, width=round(1.6 * bumper.scale))
    bumper.save(ASSETS / "two_player_pong/paddle_bumper.png")

    wedge = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
    paddle_silhouette(wedge, "wedge", WHITE, OUTLINE, 0.9)
    wedge.line(half_w - 1.8, -half_h + 5.0, half_w + 1.4, 0.0, LIGHT, 1.5)
    wedge.line(half_w + 1.4, 0.0, half_w - 1.8, half_h - 5.0, LIGHT, 1.5)
    wedge.save(ASSETS / "two_player_pong/paddle_wedge.png")

    split = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
    paddle_silhouette(split, "split", WHITE, OUTLINE, 0.9)
    for y0, y1 in SPLIT_PADS:
        split.rect(-1.0, y0 + 3.5, 1.0, y1 - 3.5, LIGHT, radius=0.9)
    split.save(ASSETS / "two_player_pong/paddle_split.png")


WOOD: Final[RGBA] = (184, 128, 78, 255)
WOOD_GRAIN: Final[RGBA] = (146, 96, 56, 255)
WOOD_LIGHT: Final[RGBA] = (212, 160, 104, 255)
# How far the Wood skin's caps, in the player's colour, reach in from each end of the paddle.
WOOD_CAP: Final[float] = 7.0


def draw_wood_skin() -> None:
    """The Wood paddle skin (minigames::paddle_skin::PaddleSkin::Wood), the example for artists:
    for each shape, `<shape>_color.png` (white, tinted with the player's colour in the game) and
    `<shape>.png` (wood, drawn as it is on top, open at the ends so the colour shows there)."""
    folder = ASSETS / "two_player_pong/skins/wood"
    folder.mkdir(parents=True, exist_ok=True)
    half_h = PADDLE_SPRITE_H / 2
    for shape in PADDLE_SHAPES:
        color = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
        paddle_silhouette(color, shape, WHITE, OUTLINE, 0.9)
        color.save(folder / f"{shape}_color.png")

        # Wood across the whole canvas, cut to the paddle's outline below.
        art = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
        art.rect(-PADDLE_SPRITE_W / 2, -half_h, PADDLE_SPRITE_W / 2, half_h, WOOD)
        for x, phase in ((-2.2, 0.0), (0.6, 1.7), (3.0, 3.1), (5.6, 0.9)):
            grain = [art.point(x + 0.5 * math.sin(y / 4.0 + phase), y) for y in range(-28, 29)]
            art.draw.line(grain, fill=WOOD_GRAIN, width=round(0.5 * art.scale))
        art.line(-1.0, -half_h, -1.0, half_h, WOOD_LIGHT, 0.6)
        for x, y in ((1.8, 9.0), (-0.8, -6.0)):
            art.ellipse(x - 0.9, y - 1.6, x + 0.9, y + 1.6, WOOD_GRAIN, WOOD_GRAIN, 0.0)
        # Dark seams where the wood meets the caps.
        cap_at = PADDLE_HEIGHT / 2 + (4.0 if shape == "split" else 0.0) - WOOD_CAP
        for y in (-cap_at, cap_at):
            art.line(-PADDLE_SPRITE_W / 2, y, PADDLE_SPRITE_W / 2, y, OUTLINE, 0.7)

        inside = Canvas(PADDLE_SPRITE_W, PADDLE_SPRITE_H)
        paddle_silhouette(inside, shape, WHITE)
        inside.rect(-PADDLE_SPRITE_W / 2, cap_at + 0.35, PADDLE_SPRITE_W / 2, half_h, (0, 0, 0, 0))
        inside.rect(-PADDLE_SPRITE_W / 2, -half_h, PADDLE_SPRITE_W / 2, -cap_at - 0.35, (0, 0, 0, 0))
        art.image.putalpha(ImageChops.multiply(art.image.getchannel("A"), inside.image.getchannel("A")))
        art.draw = ImageDraw.Draw(art.image)
        paddle_silhouette(art, shape, None, OUTLINE, 0.9)
        art.save(folder / f"{shape}.png")


# Shootout

# Keep in step with minigames::shootout::arena: CLASSIC, PILLARS, BUNKERS, CROSSROADS.
SHOOTOUT_ARENAS: Final[list[ShootoutArena]] = [
    ShootoutArena(
        name="classic",
        cover=[
            (0.0, 0.0, 52.0, 52.0),
            (-170.0, 95.0, 92.0, 16.0),
            (170.0, 95.0, 92.0, 16.0),
            (-170.0, -95.0, 92.0, 16.0),
            (170.0, -95.0, 92.0, 16.0),
            (-270.0, 0.0, 16.0, 84.0),
            (270.0, 0.0, 16.0, 84.0),
            (-350.0, 155.0, 84.0, 16.0),
            (350.0, 155.0, 84.0, 16.0),
            (-350.0, -155.0, 84.0, 16.0),
            (350.0, -155.0, 84.0, 16.0),
        ],
        floor_a=FLOOR_A,
        floor_b=FLOOR_B,
        floor_line=FLOOR_LINE,
        wall=WALL,
        wall_top=WALL_TOP,
        accent=(78, 73, 68, 255),
    ),
    ShootoutArena(
        name="pillars",
        cover=[
            (-92.0, 64.0, 34.0, 34.0),
            (92.0, 64.0, 34.0, 34.0),
            (-92.0, -64.0, 34.0, 34.0),
            (92.0, -64.0, 34.0, 34.0),
            (-240.0, 0.0, 38.0, 38.0),
            (240.0, 0.0, 38.0, 38.0),
            (0.0, 150.0, 38.0, 38.0),
            (0.0, -150.0, 38.0, 38.0),
            (-295.0, 135.0, 40.0, 40.0),
            (295.0, 135.0, 40.0, 40.0),
            (-295.0, -135.0, 40.0, 40.0),
            (295.0, -135.0, 40.0, 40.0),
        ],
        floor_a=(46, 62, 66, 255),
        floor_b=(50, 67, 71, 255),
        floor_line=(38, 52, 56, 255),
        wall=(92, 116, 120, 255),
        wall_top=(120, 146, 150, 255),
        accent=(64, 86, 91, 255),
    ),
    ShootoutArena(
        name="bunkers",
        cover=[
            (-52.0, 0.0, 16.0, 76.0),
            (52.0, 0.0, 16.0, 76.0),
            (-245.0, 130.0, 110.0, 16.0),
            (245.0, 130.0, 110.0, 16.0),
            (-245.0, -130.0, 110.0, 16.0),
            (245.0, -130.0, 110.0, 16.0),
            (-198.0, 90.0, 16.0, 80.0),
            (198.0, 90.0, 16.0, 80.0),
            (-198.0, -90.0, 16.0, 80.0),
            (198.0, -90.0, 16.0, 80.0),
            (-330.0, 0.0, 16.0, 72.0),
            (330.0, 0.0, 16.0, 72.0),
        ],
        floor_a=(68, 56, 46, 255),
        floor_b=(73, 60, 49, 255),
        floor_line=(58, 47, 38, 255),
        wall=(96, 108, 86, 255),
        wall_top=(122, 136, 110, 255),
        accent=(86, 72, 58, 255),
    ),
    ShootoutArena(
        name="crossroads",
        cover=[
            (-195.0, 0.0, 170.0, 18.0),
            (195.0, 0.0, 170.0, 18.0),
            (0.0, 125.0, 18.0, 90.0),
            (0.0, -125.0, 18.0, 90.0),
            (-245.0, 135.0, 68.0, 22.0),
            (245.0, 135.0, 68.0, 22.0),
            (-245.0, -135.0, 68.0, 22.0),
            (245.0, -135.0, 68.0, 22.0),
            (-375.0, 110.0, 22.0, 64.0),
            (375.0, 110.0, 22.0, 64.0),
            (-375.0, -110.0, 22.0, 64.0),
            (375.0, -110.0, 22.0, 64.0),
        ],
        floor_a=(48, 52, 68, 255),
        floor_b=(53, 57, 74, 255),
        floor_line=(40, 44, 58, 255),
        wall=(96, 106, 132, 255),
        wall_top=(124, 136, 164, 255),
        accent=(68, 74, 96, 255),
    ),
]


def draw_shootout_arena(arena: ShootoutArena) -> None:
    """A tiled floor, subtle court markings, the border wall, and cover blocks seen from above."""
    canvas = Canvas(SHOOTOUT_W, SHOOTOUT_H, arena.wall)
    half_w, half_h = SHOOTOUT_W / 2 - SHOOTOUT_BORDER, SHOOTOUT_H / 2 - SHOOTOUT_BORDER
    tile = 32.0
    columns, rows = math.ceil(2 * half_w / tile), math.ceil(2 * half_h / tile)
    for column in range(columns):
        for row in range(rows):
            x0, y0 = -half_w + column * tile, -half_h + row * tile
            x1, y1 = min(x0 + tile, half_w), min(y0 + tile, half_h)
            canvas.rect(x0, y0, x1, y1, (arena.floor_a, arena.floor_b)[(column + row) % 2])
    for column in range(1, columns):
        x = -half_w + column * tile
        canvas.line(x, -half_h, x, half_h, arena.floor_line, 0.6)
    for row in range(1, rows):
        y = -half_h + row * tile
        canvas.line(-half_w, y, half_w, y, arena.floor_line, 0.6)

    # Subtle centre court markings tailored to each layout.
    if arena.name == "pillars":
        canvas.ellipse(-56.0, -56.0, 56.0, 56.0, None, arena.accent, 1.4)
        canvas.ellipse(-10.0, -10.0, 10.0, 10.0, arena.accent, arena.accent, 0.5)
    elif arena.name == "bunkers":
        canvas.rect(-44.0, -52.0, 44.0, 52.0, None, outline=arena.accent, width=1.4)
    elif arena.name == "crossroads":
        canvas.rect(-92.0, -72.0, 92.0, 72.0, None, outline=arena.accent, width=1.4)
        canvas.line(-72.0, 0.0, 72.0, 0.0, arena.accent, 1.2)
        canvas.line(0.0, -52.0, 0.0, 52.0, arena.accent, 1.2)

    # The border wall's inner edge, lit from above.
    canvas.rect(-half_w, -half_h, half_w, half_h, None, outline=arena.wall_top, width=1.5)
    # Draw outlines first, then wall bodies and raised tops, so adjoining L-bunkers fuse cleanly.
    for x, y, width, height in arena.cover:
        canvas.rect(
            x - width / 2,
            y - height / 2,
            x + width / 2,
            y + height / 2,
            arena.wall,
            radius=2.0,
            outline=OUTLINE,
            width=1.0,
        )
    for x, y, width, height in arena.cover:
        canvas.rect(
            x - width / 2 + 0.8,
            y - height / 2 + 0.8,
            x + width / 2 - 0.8,
            y + height / 2 - 0.8,
            arena.wall,
            radius=1.8,
        )
    for x, y, width, height in arena.cover:
        canvas.rect(
            x - width / 2 + 2.5,
            y - height / 2 + 2.5,
            x + width / 2 - 2.5,
            y + height / 2 - 2.5,
            arena.wall_top,
            radius=1.5,
        )
    canvas.save(ASSETS / f"shootout/{arena.name}.png")


def draw_shootout_arenas() -> None:
    """Draw every Shootout arena layout."""
    for arena in SHOOTOUT_ARENAS:
        draw_shootout_arena(arena)


def draw_gunner() -> None:
    """Seen from above, aiming right, centred on the body. White and light grey parts are tinted
    per player; the barrel isn't."""
    size = 2 * GUNNER_RADIUS + 12.0  # visuals::GUNNER_IMAGE_SIZE
    canvas = Canvas(size, size)
    canvas.rect(3.0, -2.0, 13.0, 2.0, BARREL, radius=1.0, outline=OUTLINE, width=0.6)
    r = GUNNER_RADIUS - 0.4
    canvas.ellipse(-r, -r, r, r, WHITE, OUTLINE, 0.9)
    canvas.ellipse(-3.5, -3.5, 3.5, 3.5, LIGHT, LIGHT, 0.1)
    canvas.save(ASSETS / "shootout/gunner.png")


def draw_paint_ball() -> None:
    """A small round paint ball, drawn white with a dark outline so the game tints it per player."""
    size = 2 * PAINT_BALL_RADIUS
    canvas = Canvas(size, size)
    r = PAINT_BALL_RADIUS - 0.3
    canvas.ellipse(-r, -r, r, r, WHITE, OUTLINE, 0.8)
    canvas.save(ASSETS / "shootout/paint_ball.png")


def draw_paint_splat() -> None:
    """A flat paint splat with a few droplets around it, drawn white so the game tints it per
    player."""
    size = 20.0
    canvas = Canvas(size, size)
    # Main irregular splat from overlapping circles, plus small outer droplets.
    blobs = [
        (0.0, 0.0, 4.6),
        (2.8, 1.2, 2.7),
        (-2.6, 1.6, 2.5),
        (-1.8, -2.4, 2.8),
        (2.0, -2.2, 2.3),
        (5.6, 2.8, 1.3),
        (-5.8, -0.8, 1.2),
        (0.8, 6.0, 1.1),
        (-3.2, -5.6, 1.0),
        (4.8, -4.6, 0.9),
    ]
    for cx, cy, r in blobs:
        canvas.ellipse(cx - r, cy - r, cx + r, cy + r, WHITE, WHITE, 0.0)
    canvas.save(ASSETS / "shootout/paint_splat.png")


def draw_pickups() -> None:
    """Three circular centre-arena power-up badges: Spread (amber), Rapid Fire (cyan) and
    Shield (teal)."""
    size = 2 * PICKUP_RADIUS
    r = PICKUP_RADIUS - 0.6

    # Triple Spread: warm amber badge with three fanned paint dots.
    spread = Canvas(size, size)
    spread.ellipse(-r, -r, r, r, (245, 165, 45, 255), OUTLINE, 0.9)
    for dx, dy in ((3.0, 3.0), (3.8, 0.0), (3.0, -3.0)):
        spread.line(-3.5, 0.0, dx, dy, WHITE, 1.2)
        spread.ellipse(dx - 1.2, dy - 1.2, dx + 1.2, dy + 1.2, WHITE, WHITE, 0.0)
    spread.save(ASSETS / "shootout/pickup_spread.png")

    # Rapid Fire: electric cyan badge with a lightning bolt.
    rapid = Canvas(size, size)
    rapid.ellipse(-r, -r, r, r, (55, 205, 240, 255), OUTLINE, 0.9)
    bolt = [
        (0.8, 4.4),
        (-2.6, 0.2),
        (0.2, 0.2),
        (-1.0, -4.4),
        (2.8, -0.2),
        (0.0, -0.2),
    ]
    rapid.draw.polygon(list(starmap(rapid.point, bolt)), fill=WHITE)
    rapid.save(ASSETS / "shootout/pickup_rapid.png")

    # Shield: crisp mint/emerald badge with a bold plus sign.
    shield = Canvas(size, size)
    shield.ellipse(-r, -r, r, r, (70, 210, 145, 255), OUTLINE, 0.9)
    shield.rect(-1.4, -4.2, 1.4, 4.2, WHITE, radius=0.5)
    shield.rect(-4.2, -1.4, 4.2, 1.4, WHITE, radius=0.5)
    shield.save(ASSETS / "shootout/pickup_shield.png")


def draw_buff_ring() -> None:
    """A crisp white halo drawn behind a buffed gunner and tinted per buff in the game."""
    size = 2 * GUNNER_RADIUS + 10.0
    canvas = Canvas(size, size)
    r = GUNNER_RADIUS + 3.0
    canvas.ellipse(-r, -r, r, r, None, WHITE, 1.8)
    canvas.save(ASSETS / "shootout/buff_ring.png")


# Thumbnails: a minigame's art with a few players' things on it, as if mid-game.


def tinted(sprite: Image.Image, tint: tuple[float, float, float]) -> Image.Image:
    """`sprite` multiplied by `tint`, as the game tints a sprite with its player's colour."""
    colour = Image.new("RGBA", sprite.size, opaque(tint))
    return ImageChops.multiply(sprite, colour)


def place(
    base: Image.Image,
    sprite: Image.Image,
    x: float,
    y: float,
    degrees: float = 0.0,
    scale: float = THUMBNAIL_SPRITE_SCALE,
) -> None:
    """Draw `sprite` on `base` centred on world point (`x`, `y`), turned `degrees` anticlockwise,
    and `scale` times its size."""
    size = (round(sprite.width * scale), round(sprite.height * scale))
    sprite = sprite.resize(size, Image.Resampling.LANCZOS)
    if degrees:
        sprite = sprite.rotate(degrees, resample=Image.Resampling.BICUBIC, expand=True)
    left = base.width / 2 + x * ART_SCALE - sprite.width / 2
    top = base.height / 2 - y * ART_SCALE - sprite.height / 2
    base.alpha_composite(sprite, (round(left), round(top)))


def save_thumbnail(base: Image.Image, path: Path) -> None:
    base.resize(THUMBNAIL_SIZE, Image.Resampling.LANCZOS).save(path)
    print(f"Wrote {path} ({THUMBNAIL_SIZE[0]}x{THUMBNAIL_SIZE[1]})")


def draw_shootout_thumbnails() -> None:
    """Needs each shootout/<arena>.png and gunner.png. Four gunners, at their spawns, aiming in."""
    folder = ASSETS / "shootout"
    gunner = Image.open(folder / "gunner.png").convert("RGBA")
    scale = THUMBNAIL_SPRITE_SCALE * (SHOOTOUT_W / VIEW_W)
    for arena in SHOOTOUT_ARENAS:
        base = Image.open(folder / f"{arena.name}.png").convert("RGBA")
        for (x, y), tint in zip(SHOOTOUT_SPAWNS, PLAYER_TINTS):
            place(base, tinted(gunner, tint), x, y, math.degrees(math.atan2(-y, -x)), scale=scale)
        save_thumbnail(base, folder / f"{arena.name}_thumbnail.png")


# Mimic

MIMIC_WALL: Final[RGBA] = (40, 30, 66, 255)
MIMIC_WALL_STRIPE: Final[RGBA] = (46, 35, 74, 255)
MIMIC_SPOT: Final[RGBA] = (66, 54, 100, 255)
MIMIC_CURTAIN: Final[RGBA] = (156, 38, 60, 255)
MIMIC_CURTAIN_FOLD: Final[RGBA] = (118, 26, 46, 255)
MIMIC_GOLD: Final[RGBA] = (232, 184, 72, 255)
MIMIC_FLOOR: Final[RGBA] = (104, 68, 48, 255)
MIMIC_FLOOR_LINE: Final[RGBA] = (84, 54, 38, 255)
MIMIC_FLOOR_SPOT: Final[RGBA] = (150, 106, 74, 255)


def draw_mimic_backdrop() -> None:
    """A small stage: a striped back wall, red curtains drawn to the sides under a scalloped
    valance, a wooden floor, and a spotlight in the middle, where the game writes what's going
    on. Flat and dark enough for white text over it."""
    canvas = Canvas(VIEW_W, VIEW_H, MIMIC_WALL)
    half_w, half_h = VIEW_W / 2, VIEW_H / 2
    for x in range(-320, 320, 24):
        canvas.rect(x, -half_h, x + 12, half_h, MIMIC_WALL_STRIPE)
    floor_top = -half_h + 84.0
    # The spotlight's beam, from above the valance down to a pool on the floor.
    canvas.polygon([(-40.0, half_h), (40.0, half_h), (150.0, floor_top), (-150.0, floor_top)], MIMIC_SPOT)
    canvas.rect(-half_w, -half_h, half_w, floor_top, MIMIC_FLOOR)
    for y in (floor_top - 22.0, floor_top - 48.0, floor_top - 72.0):
        canvas.line(-half_w, y, half_w, y, MIMIC_FLOOR_LINE, 1.2)
    canvas.ellipse(-150.0, floor_top - 34.0, 150.0, floor_top + 10.0, MIMIC_FLOOR_SPOT, MIMIC_FLOOR_SPOT, 0.0)
    canvas.line(-half_w, floor_top, half_w, floor_top, OUTLINE, 2.0)
    # Curtains, gathered towards the sides, with folds.
    for side in (-1.0, 1.0):
        outer = side * half_w
        inner = side * (half_w - 92.0)
        waist = side * (half_w - 52.0)
        canvas.polygon(
            [(outer, half_h), (inner, half_h), (waist, 10.0), (side * (half_w - 70.0), -half_h), (outer, -half_h)],
            MIMIC_CURTAIN,
            OUTLINE,
            1.5,
        )
        for step in (18.0, 38.0, 58.0, 76.0):
            top_x = side * (half_w - step)
            canvas.line(top_x, half_h, side * (half_w - step * 0.55), 10.0, MIMIC_CURTAIN_FOLD, 2.4)
            canvas.line(
                side * (half_w - step * 0.55),
                10.0,
                side * (half_w - step * 0.75),
                -half_h,
                MIMIC_CURTAIN_FOLD,
                2.4,
            )
        # The tie-back.
        canvas.ellipse(waist - 7.0, 4.0, waist + 7.0, 16.0, MIMIC_GOLD, OUTLINE, 1.2)
    # The valance along the top.
    canvas.rect(-half_w, half_h - 26.0, half_w, half_h, MIMIC_CURTAIN, outline=OUTLINE, width=1.5)
    for x in range(-320, 320, 40):
        canvas.ellipse(x, half_h - 38.0, x + 40.0, half_h - 14.0, MIMIC_CURTAIN, OUTLINE, 1.5)
    canvas.rect(-half_w, half_h - 28.0, half_w, half_h - 24.0, MIMIC_GOLD)
    (ASSETS / "mimic").mkdir(parents=True, exist_ok=True)
    canvas.save(ASSETS / "mimic/backdrop.png")


def mimic_microphone() -> Image.Image:
    """A stage microphone on a short stand, for the thumbnail."""
    canvas = Canvas(40.0, 100.0)
    canvas.rect(-3.0, -46.0, 3.0, 0.0, (70, 72, 86, 255), outline=OUTLINE, width=1.0)
    canvas.rect(-14.0, -50.0, 14.0, -44.0, (70, 72, 86, 255), radius=2.0, outline=OUTLINE, width=1.0)
    canvas.rect(-6.0, -4.0, 6.0, 22.0, (52, 54, 66, 255), radius=3.0, outline=OUTLINE, width=1.2)
    canvas.rect(-8.0, 20.0, 8.0, 25.0, MIMIC_GOLD, radius=1.0, outline=OUTLINE, width=1.0)
    canvas.ellipse(-13.0, 22.0, 13.0, 48.0, LIGHT, OUTLINE, 1.5)
    for offset in (-6.0, 0.0, 6.0):
        canvas.line(-10.0, 35.0 + offset, 10.0, 35.0 + offset, (150, 152, 164, 255), 1.0)
    return supersampled(canvas)


def mimic_bubble(bars: list[float]) -> Image.Image:
    """A white speech bubble holding a sound wave of `bars` (heights from 0 to 1), for tinting."""
    canvas = Canvas(72.0, 46.0)
    canvas.polygon([(-18.0, -12.0), (-26.0, -22.0), (-8.0, -12.0)], WHITE, OUTLINE, 1.5)
    canvas.rect(-34.0, -13.0, 34.0, 21.0, WHITE, radius=9.0, outline=OUTLINE, width=1.5)
    canvas.polygon([(-17.0, -11.0), (-23.0, -18.0), (-9.0, -11.0)], WHITE)
    spacing = 52.0 / max(1, len(bars) - 1)
    for i, height in enumerate(bars):
        x = -26.0 + i * spacing
        canvas.line(x, 4.0 - 12.0 * height, x, 4.0 + 12.0 * height, OUTLINE, 2.6)
    return supersampled(canvas)


def supersampled(canvas: Canvas) -> Image.Image:
    """`canvas` shrunk to ART_SCALE pixels per unit, as `Canvas.save` would save it."""
    size = (round(canvas.width * ART_SCALE), round(canvas.height * ART_SCALE))
    return canvas.image.resize(size, Image.Resampling.LANCZOS)


def draw_mimic_thumbnail() -> None:
    """Needs mimic/backdrop.png. A microphone in the spotlight, with players' speech bubbles of
    sound waves around it."""
    folder = ASSETS / "mimic"
    base = Image.open(folder / "backdrop.png").convert("RGBA")
    place(base, mimic_microphone(), 0.0, -40.0, scale=2.2)
    bubbles = [
        (-150.0, 70.0, -6.0, [0.3, 0.7, 1.0, 0.6, 0.9, 0.4, 0.2]),
        (150.0, 80.0, 6.0, [0.5, 0.9, 0.4, 0.8, 0.3, 0.6, 0.4]),
        (-160.0, -60.0, 4.0, [0.2, 0.4, 0.8, 1.0, 0.7, 0.3, 0.1]),
        (165.0, -50.0, -4.0, [0.6, 0.3, 0.9, 0.5, 1.0, 0.4, 0.7]),
    ]
    for tint, (x, y, degrees, bars) in zip(PLAYER_TINTS, bubbles):
        place(base, tinted(mimic_bubble(bars), tint), x, y, degrees, scale=1.7)
    save_thumbnail(base, folder / "thumbnail.png")


def opaque(tint: tuple[float, float, float], brightest: int = 255) -> RGBA:
    """`tint` as a colour to draw in, with `brightest` for its parts that are 1."""
    red, green, blue = (round(brightest * part) for part in tint)
    return red, green, blue, 255


# 3D Shooter


def grey(level: int) -> RGBA:
    return level, level, level, 255


def draw_shooter3d_tiles() -> None:
    """The textures of 3D Shooter's arenas (see minigames::shooter3d::visuals::tiles). In white and
    grey: the game tints them with each arena's colours. Each repeats without a seam (the wall only
    sideways: it's as tall as the walls are), so what touches an edge has to go on at the opposite
    one."""
    folder = ASSETS / "shooter3d"
    folder.mkdir(parents=True, exist_ok=True)

    def plate(canvas: Canvas, x: float, y: float, gap: float, seam: RGBA, face: RGBA) -> None:
        """A square plate 128 across with a lit edge, and half of the seam to the next one."""
        canvas.rect(x - 64.0, y - 64.0, x + 64.0, y + 64.0, seam)
        near = 64.0 - gap
        canvas.rect(x - near, y - near, x + near, y + near, grey(250), radius=gap * 1.5)
        near -= gap * 1.2
        canvas.rect(x - near, y - near, x + near, y + near, face, radius=gap)

    # The floor: four slabs, each a slightly different shade. 4 m across.
    canvas = Canvas(256.0, 256.0)
    for x, y, level in ((-64.0, 64.0, 236), (64.0, 64.0, 226), (-64.0, -64.0, 228), (64.0, -64.0, 240)):
        plate(canvas, x, y, 1.4, grey(172), grey(level))
        for dx, dy in ((-54.0, -54.0), (-54.0, 54.0), (54.0, -54.0), (54.0, 54.0)):
            cx, cy = x + dx, y + dy
            canvas.ellipse(cx - 2.0, cy - 2.0, cx + 2.0, cy + 2.0, grey(190), grey(190), 0.0)
    canvas.save(folder / "floor.png")

    # The outer walls, floor to top: a skirting, tall panels, and a rail over them. 4 m across.
    canvas = Canvas(256.0, 256.0, grey(206))
    canvas.rect(-128.0, -128.0, 128.0, -100.0, grey(150))
    canvas.rect(-128.0, -100.0, 128.0, -96.0, grey(236))
    for x in (-64.0, 64.0):
        canvas.rect(x - 57.0, -86.0, x + 57.0, 80.0, grey(168), radius=9.0)
        canvas.rect(x - 54.0, -83.0, x + 54.0, 76.0, grey(228), radius=7.0)
        for level in (-52.0, -40.0, -28.0):
            canvas.rect(x - 36.0, level - 2.2, x + 36.0, level + 2.2, grey(178), radius=2.0)
    canvas.rect(-128.0, 90.0, 128.0, 94.0, grey(170))
    canvas.rect(-128.0, 94.0, 128.0, 128.0, grey(218))
    canvas.save(folder / "wall.png")

    # Cover: a crate's side, with a brace across it. 1 m across.
    canvas = Canvas(128.0, 128.0)
    plate(canvas, 0.0, 0.0, 2.0, grey(120), grey(222))
    canvas.rect(-46.0, -46.0, 46.0, 46.0, grey(176), radius=5.0)
    canvas.rect(-43.0, -46.0, 46.0, 43.0, grey(206), radius=4.0)
    canvas.line(-41.0, -41.0, 41.0, 41.0, grey(176), 17.0)
    canvas.line(-41.0, -41.0, 41.0, 41.0, grey(232), 12.0)
    for x in (-52.0, 52.0):
        for y in (-52.0, 52.0):
            canvas.ellipse(x - 3.2, y - 3.2, x + 3.2, y + 3.2, grey(156), grey(156), 0.0)
    canvas.save(folder / "crate.png")

    # Platforms: a metal plate with a raised grip. 1 m across.
    canvas = Canvas(128.0, 128.0)
    plate(canvas, 0.0, 0.0, 1.4, grey(160), grey(228))
    for column in range(4):
        for row in range(4):
            x, y = (column - 1.5) * 28.0, (row - 1.5) * 28.0
            lean = 6.0 if (column + row) % 2 else -6.0
            canvas.line(x - 6.0, y - lean, x + 6.0, y + lean, grey(200), 3.6)
    canvas.save(folder / "plate.png")

    # Ramps: chevrons pointing up. 1 m across.
    canvas = Canvas(128.0, 128.0)
    plate(canvas, 0.0, 0.0, 1.4, grey(170), grey(214))
    arrow = [(-44.0, 0.0), (0.0, 26.0), (44.0, 0.0), (44.0, 16.0), (0.0, 42.0), (-44.0, 16.0)]
    for bottom in (-50.0, 6.0):
        canvas.polygon([(x, bottom + y) for x, y in arrow], grey(252))
    canvas.save(folder / "chevrons.png")

    # The warning stripes along the top of cover, two to a tile.
    canvas = Canvas(64.0, 32.0, WHITE)
    for x in (-64.0, -32.0, 0.0, 32.0):
        canvas.polygon([(x, -16.0), (x + 16.0, -16.0), (x + 48.0, 16.0), (x + 32.0, 16.0)], grey(48))
    canvas.save(folder / "stripes.png")


# Avatars

AVATAR_ASSETS: Final[Path] = Path("assets/avatars")
# Keep in step with avatars::AVATAR_WIDTH, AVATAR_HEIGHT, MOUTH_OFFSET and MOUTH_WIDTH/HEIGHT.
AVATAR_W: Final[float] = 56.0
AVATAR_H: Final[float] = 72.0
MOUTH_W: Final[float] = 16.0
MOUTH_H: Final[float] = 10.0
EYE_WHITE: Final[RGBA] = (250, 250, 252, 255)
PUPIL: Final[RGBA] = (24, 24, 32, 255)
CHEEK: Final[RGBA] = (255, 150, 170, 255)
BEAK: Final[RGBA] = (255, 170, 50, 255)
ROBOT_LIGHT: Final[RGBA] = (255, 80, 80, 255)
MOUTH_INSIDE: Final[RGBA] = (70, 22, 34, 255)
TONGUE: Final[RGBA] = (230, 96, 110, 255)


def draw_screen_splat() -> None:
    """The wet splat that covers the edges of the screen when knocked out in 3D Shooter (see
    minigames::shooter3d::visuals::knockout). In white and grey: the game tints it with the paint of
    whoever did it. It's drawn big, so it has its own instead of Shootout's."""
    size = 1024
    middle = size / 2.0
    rng = random.Random(21)
    shape = Image.new("L", (size, size), 0)
    draw = ImageDraw.Draw(shape)

    def disc(x: float, y: float, radius: float) -> None:
        draw.ellipse((x - radius, y - radius, x + radius, y + radius), fill=255)

    for _ in range(9):
        turn, out = rng.uniform(0.0, math.tau), rng.uniform(40.0, 95.0)
        disc(middle + math.cos(turn) * out, middle + math.sin(turn) * out, rng.uniform(105.0, 150.0))
    arms = 15
    for arm in range(arms):
        turn = (arm + rng.uniform(-0.3, 0.3)) / arms * math.tau
        reach, drop = rng.uniform(255.0, 430.0), rng.uniform(13.0, 34.0)
        # Thinnest just before the drop at its end, as paint is when it's about to let go.
        for step in range(60):
            along = step / 59.0
            thickness = drop * (0.50 + 1.7 * (1.0 - along) ** 2)
            disc(middle + math.cos(turn) * reach * along, middle + math.sin(turn) * reach * along, thickness)
        disc(middle + math.cos(turn) * reach, middle + math.sin(turn) * reach, drop)
        if arm % 2 == 0:
            past = reach + drop * rng.uniform(2.2, 3.2)
            if past < 470.0:
                disc(middle + math.cos(turn) * past, middle + math.sin(turn) * past, drop * rng.uniform(0.4, 0.7))
    # Blurring and sharpening it again rounds off where the discs meet.
    shape = shape.filter(ImageFilter.GaussianBlur(9.0)).point(
        [0 if v < 112 else min(255, (v - 112) * 8) for v in range(256)]
    )

    # Lit from the top left, and darker round its edge, as if it were thick.
    def moved(image: Image.Image, by: int) -> Image.Image:
        return ImageChops.offset(image, by, by)

    thick = shape.filter(ImageFilter.GaussianBlur(20.0))
    shade = ImageChops.subtract(moved(thick, 9), moved(thick, -9), scale=-1.0, offset=224)
    splat = Image.merge("RGBA", (shade, shade, shade, shape)).resize((512, 512), Image.Resampling.LANCZOS)
    splat.save(ASSETS / "shooter3d/screen_splat.png", optimize=True)


def avatar_eyes(canvas: Canvas, square: bool = False) -> None:
    """Two big eyes, looking slightly up, above where the game puts the mouth."""
    for side in (-1.0, 1.0):
        x = side * 9.0
        if square:
            canvas.rect(x - 5.0, 0.0, x + 5.0, 10.0, EYE_WHITE, radius=1.5, outline=OUTLINE, width=1.2)
        else:
            canvas.ellipse(x - 5.0, -1.0, x + 5.0, 11.0, EYE_WHITE, OUTLINE, 1.2)
        canvas.ellipse(x - 2.4, 3.6, x + 2.6, 8.8, PUPIL, PUPIL, 0.0)
        canvas.ellipse(x - 0.4, 6.4, x + 1.4, 8.2, EYE_WHITE, EYE_WHITE, 0.0)


def avatar_cheeks(canvas: Canvas) -> None:
    for side in (-1.0, 1.0):
        canvas.ellipse(side * 15.0 - 3.0, -9.0, side * 15.0 + 3.0, -5.0, CHEEK, CHEEK, 0.0)


def draw_avatar(name: str, body: Callable[[Canvas], None], face: Callable[[Canvas], None]) -> None:
    """One avatar in two layers: `{name}.png`, the body in white and light grey for the game to
    tint in its player's colour, and `{name}_face.png`, the eyes and trimmings, drawn as they
    are. The game draws the mouth (`mouth.png`) over both."""
    AVATAR_ASSETS.mkdir(parents=True, exist_ok=True)
    canvas = Canvas(AVATAR_W, AVATAR_H)
    body(canvas)
    canvas.save(AVATAR_ASSETS / f"{name}.png")
    canvas = Canvas(AVATAR_W, AVATAR_H)
    face(canvas)
    canvas.save(AVATAR_ASSETS / f"{name}_face.png")


def feet(canvas: Canvas) -> None:
    for side in (-1.0, 1.0):
        canvas.ellipse(side * 8.0 - 6.0, -36.0, side * 8.0 + 6.0, -28.0, WHITE, OUTLINE, 1.5)


def belly(canvas: Canvas, top: float = -6.0) -> None:
    canvas.ellipse(-12.0, -28.0, 12.0, top, LIGHT, LIGHT, 0.0)


def blob_body(canvas: Canvas) -> None:
    feet(canvas)
    canvas.rect(-21.0, -32.0, 21.0, 22.0, WHITE, radius=18.0, outline=OUTLINE, width=1.5)
    belly(canvas)


def bear_body(canvas: Canvas) -> None:
    feet(canvas)
    for side in (-1.0, 1.0):
        canvas.ellipse(side * 16.0 - 8.0, 10.0, side * 16.0 + 8.0, 26.0, WHITE, OUTLINE, 1.5)
        canvas.ellipse(side * 16.0 - 4.0, 14.0, side * 16.0 + 4.0, 22.0, LIGHT, LIGHT, 0.0)
    canvas.ellipse(-23.0, -33.0, 23.0, 21.0, WHITE, OUTLINE, 1.5)
    belly(canvas)


def bunny_body(canvas: Canvas) -> None:
    feet(canvas)
    for side in (-1.0, 1.0):
        canvas.ellipse(side * 9.5 - 5.5, 8.0, side * 9.5 + 5.5, 36.0, WHITE, OUTLINE, 1.5)
        canvas.ellipse(side * 9.5 - 2.5, 14.0, side * 9.5 + 2.5, 32.0, LIGHT, LIGHT, 0.0)
    canvas.rect(-20.0, -32.0, 20.0, 18.0, WHITE, radius=16.0, outline=OUTLINE, width=1.5)
    belly(canvas)


def robot_body(canvas: Canvas) -> None:
    for side in (-1.0, 1.0):
        canvas.rect(side * 9.0 - 6.0, -36.0, side * 9.0 + 6.0, -28.0, LIGHT, radius=1.5, outline=OUTLINE, width=1.5)
    canvas.line(0.0, 18.0, 0.0, 30.0, OUTLINE, 1.6)
    canvas.rect(-22.0, -30.0, 22.0, 20.0, WHITE, radius=5.0, outline=OUTLINE, width=1.5)
    canvas.rect(-12.0, -26.0, 12.0, -14.0, LIGHT, radius=2.0)
    for side in (-1.0, 1.0):
        canvas.ellipse(side * 18.0 - 2.0, 14.0, side * 18.0 + 2.0, 18.0, LIGHT, OUTLINE, 0.8)


def robot_face(canvas: Canvas) -> None:
    canvas.ellipse(-3.5, 28.0, 3.5, 35.0, ROBOT_LIGHT, OUTLINE, 1.2)
    avatar_eyes(canvas, square=True)


def cat_body(canvas: Canvas) -> None:
    feet(canvas)
    for side in (-1.0, 1.0):
        canvas.polygon([(side * 21.0, 8.0), (side * 17.0, 32.0), (side * 4.0, 16.0)], WHITE, OUTLINE, 1.5)
        canvas.polygon([(side * 17.0, 13.0), (side * 15.5, 25.0), (side * 9.0, 17.0)], LIGHT)
    canvas.rect(-21.0, -32.0, 21.0, 20.0, WHITE, radius=15.0, outline=OUTLINE, width=1.5)
    belly(canvas)


def cat_face(canvas: Canvas) -> None:
    avatar_eyes(canvas)
    for side in (-1.0, 1.0):
        for dy in (-1.5, 1.5):
            canvas.line(side * 12.0, -6.0 + dy, side * 25.0, -5.0 + dy * 2.2, OUTLINE, 0.8)


def ghost_body(canvas: Canvas) -> None:
    points = [(-21.0, 4.0)]
    for i in range(13):
        angle = math.pi - math.pi * i / 12
        points.append((21.0 * math.cos(angle), 4.0 + 26.0 * math.sin(angle)))
    for i in range(7):
        x = 21.0 - 7.0 * i
        points.append((x, -34.0 if i % 2 == 0 else -27.0))
    canvas.polygon(points, WHITE, OUTLINE, 1.5)
    canvas.ellipse(-12.0, -24.0, 12.0, -6.0, LIGHT, LIGHT, 0.0)


def alien_body(canvas: Canvas) -> None:
    feet(canvas)
    for side in (-1.0, 1.0):
        canvas.line(side * 7.0, 20.0, side * 13.0, 31.0, OUTLINE, 1.4)
        canvas.ellipse(side * 13.0 - 3.5, 28.0, side * 13.0 + 3.5, 35.0, WHITE, OUTLINE, 1.2)
    canvas.ellipse(-19.0, -33.0, 19.0, 25.0, WHITE, OUTLINE, 1.5)
    belly(canvas)


def bird_body(canvas: Canvas) -> None:
    feet(canvas)
    for dx, height in ((-5.0, 30.0), (0.0, 33.0), (5.0, 29.0)):
        canvas.polygon([(dx - 3.0, 18.0), (dx, height), (dx + 3.0, 18.0)], WHITE, OUTLINE, 1.2)
    for side in (-1.0, 1.0):
        canvas.ellipse(side * 22.0 - 6.0, -22.0, side * 22.0 + 6.0, -2.0, LIGHT, OUTLINE, 1.5)
    canvas.ellipse(-22.0, -33.0, 22.0, 21.0, WHITE, OUTLINE, 1.5)
    belly(canvas)


def bird_face(canvas: Canvas) -> None:
    avatar_eyes(canvas)
    canvas.polygon([(-4.0, -1.0), (4.0, -1.0), (0.0, -4.5)], BEAK, OUTLINE, 1.0)


def plain_face(canvas: Canvas) -> None:
    avatar_eyes(canvas)
    avatar_cheeks(canvas)


def draw_mouth() -> None:
    """The open mouth the game puts on every avatar, stretching it taller the louder they are."""
    canvas = Canvas(MOUTH_W, MOUTH_H)
    canvas.ellipse(-7.0, -4.0, 7.0, 4.0, MOUTH_INSIDE, OUTLINE, 1.2)
    canvas.ellipse(-4.0, -3.4, 4.0, 0.0, TONGUE, TONGUE, 0.0)
    AVATAR_ASSETS.mkdir(parents=True, exist_ok=True)
    canvas.save(AVATAR_ASSETS / "mouth.png")


def draw_avatars() -> None:
    """Keep in step with avatars::AVATARS: one per player colour, in the same order."""
    draw_avatar("blob", blob_body, plain_face)
    draw_avatar("bear", bear_body, plain_face)
    draw_avatar("bunny", bunny_body, plain_face)
    draw_avatar("robot", robot_body, robot_face)
    draw_avatar("cat", cat_body, cat_face)
    draw_avatar("ghost", ghost_body, plain_face)
    draw_avatar("alien", alien_body, plain_face)
    draw_avatar("bird", bird_body, bird_face)
    draw_mouth()


# Menu icons


def draw_gear() -> None:
    """The settings icon on a minigame's tile in the lobby. White, on nothing."""
    size = 256
    image = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    centre = size / 2
    outer, body, hole = size * 0.47, size * 0.35, size * 0.14
    teeth = 8
    half_tooth = math.pi / teeth * 0.5
    for i in range(teeth):
        angle = 2 * math.pi * i / teeth
        corners = [
            (body, angle - half_tooth * 1.4),
            (outer, angle - half_tooth),
            (outer, angle + half_tooth),
            (body, angle + half_tooth * 1.4),
        ]
        draw.polygon(
            [(centre + r * math.cos(a), centre + r * math.sin(a)) for r, a in corners],
            fill=WHITE,
        )
    draw.ellipse([centre - body, centre - body, centre + body, centre + body], fill=WHITE)
    draw.ellipse([centre - hole, centre - hole, centre + hole, centre + hole], fill=(0, 0, 0, 0))
    MENU_ASSETS.mkdir(parents=True, exist_ok=True)
    path = MENU_ASSETS / "gear.png"
    image.resize((64, 64), Image.Resampling.LANCZOS).save(path)
    print(f"Wrote {path} (64x64)")


def draw_emotes() -> None:
    """Flat-stylized quick-emote icons (haha, nice, whoa, salt) and a world speech bubble."""
    EMOTE_ASSETS.mkdir(parents=True, exist_ok=True)
    size = 24.0

    # Speech bubble (white body with tail so any emote reads clearly over arenas).
    bubble = Canvas(34.0, 34.0)
    tail = [(-4.2, -9.5), (0.0, -15.5), (4.2, -9.5)]
    bubble.polygon(tail, WHITE, OUTLINE, 1.3)
    bubble.rect(-14.5, -10.5, 14.5, 15.0, WHITE, radius=6.5, outline=OUTLINE, width=1.3)
    # Paint over the inner seam where the tail meets the bubble.
    bubble.polygon([(-3.2, -9.0), (0.0, -13.8), (3.2, -9.0)], WHITE)
    bubble.rect(-13.2, -9.2, 13.2, 13.7, WHITE, radius=5.4)
    bubble.save(EMOTE_ASSETS / "bubble.png")

    # 1. Haha: warm yellow laughing face with squinted > < eyes, rosy cheeks and big grin.
    haha = Canvas(size, size)
    haha_yellow: RGBA = (255, 212, 68, 255)
    haha_hi: RGBA = (255, 232, 132, 255)
    cheek: RGBA = (255, 132, 128, 175)
    mouth_dark: RGBA = (82, 34, 38, 255)
    tongue: RGBA = (242, 102, 114, 255)
    haha.ellipse(-10.2, -10.2, 10.2, 10.2, haha_yellow, OUTLINE, 1.2)
    haha.ellipse(-7.4, 3.2, 1.2, 8.2, haha_hi, haha_hi, 0.1)
    # Cheeks
    haha.ellipse(-8.0, -2.5, -4.6, 0.2, cheek, cheek, 0.0)
    haha.ellipse(4.6, -2.5, 8.0, 0.2, cheek, cheek, 0.0)
    # > < laughing eyes
    haha.line(-6.2, 3.8, -2.8, 2.0, OUTLINE, 1.3)
    haha.line(-6.2, 0.2, -2.8, 2.0, OUTLINE, 1.3)
    haha.line(6.2, 3.8, 2.8, 2.0, OUTLINE, 1.3)
    haha.line(6.2, 0.2, 2.8, 2.0, OUTLINE, 1.3)
    # Big D-shaped open laugh mouth
    haha.draw.chord(
        haha.box(-6.0, -7.2, 6.0, 1.2),
        start=0,
        end=180,
        fill=mouth_dark,
        outline=OUTLINE,
        width=round(0.9 * haha.scale),
    )
    haha.draw.chord(
        haha.box(-3.6, -7.0, 3.6, -2.2),
        start=0,
        end=180,
        fill=tongue,
    )
    haha.save(EMOTE_ASSETS / "haha.png")

    # 2. Nice: bold golden thumbs-up with mint cuff and sparkle.
    nice = Canvas(size, size)
    hand_gold: RGBA = (255, 214, 86, 255)
    hand_shade: RGBA = (228, 172, 46, 255)
    cuff_mint: RGBA = (74, 198, 168, 255)
    sparkle: RGBA = (255, 244, 152, 255)
    # Outlined silhouette first: fist + rounded raised thumb
    nice.rect(-3.6, -8.2, 8.8, 2.0, hand_gold, radius=3.0, outline=OUTLINE, width=1.15)
    nice.rect(-1.8, 0.2, 3.2, 9.6, hand_gold, radius=2.4, outline=OUTLINE, width=1.15)
    # Fill seamlessly over the thumb-to-fist seam
    nice.rect(-2.4, -7.0, 7.6, 0.9, hand_gold, radius=2.2)
    nice.rect(-0.8, -0.8, 2.2, 8.5, hand_gold, radius=1.6)
    # Subtle finger ridges on right side
    for y in (-1.2, -4.4):
        nice.line(3.6, y, 7.5, y, hand_shade, 0.9)
    # Teal wrist cuff
    nice.rect(-10.2, -8.4, -3.2, 2.2, cuff_mint, radius=1.8, outline=OUTLINE, width=1.15)
    nice.ellipse(-8.0, -6.4, -5.6, -4.0, WHITE, OUTLINE, 0.65)
    # Little sparkle star top-right
    nice.line(7.4, 5.2, 7.4, 9.6, sparkle, 1.15)
    nice.line(5.2, 7.4, 9.6, 7.4, sparkle, 1.15)
    nice.save(EMOTE_ASSETS / "nice.png")

    # 3. Whoa: wide-eyed shocked O-face with cyan sweat drop.
    whoa = Canvas(size, size)
    whoa_yellow: RGBA = (255, 220, 96, 255)
    sweat: RGBA = (92, 206, 255, 255)
    whoa.ellipse(-10.0, -10.0, 10.0, 10.0, whoa_yellow, OUTLINE, 1.2)
    # Big wide eyes
    whoa.ellipse(-6.8, 0.0, -1.6, 5.4, WHITE, OUTLINE, 0.9)
    whoa.ellipse(1.6, 0.0, 6.8, 5.4, WHITE, OUTLINE, 0.9)
    whoa.ellipse(-5.0, 1.8, -3.2, 3.6, OUTLINE, OUTLINE, 0.1)
    whoa.ellipse(3.2, 1.8, 5.0, 3.6, OUTLINE, OUTLINE, 0.1)
    # Raised brows
    whoa.line(-6.6, 6.8, -2.4, 7.5, OUTLINE, 1.0)
    whoa.line(2.4, 7.5, 6.6, 6.8, OUTLINE, 1.0)
    # Surprised O mouth
    whoa.ellipse(-2.8, -7.2, 2.8, -1.4, mouth_dark, OUTLINE, 1.0)
    # Cyan sweat drop on right temple
    whoa.polygon([(8.4, 8.8), (6.4, 4.4), (10.4, 4.4)], sweat, OUTLINE, 0.75)
    whoa.ellipse(6.4, 2.4, 10.4, 6.0, sweat, OUTLINE, 0.75)
    whoa.polygon([(8.4, 7.6), (7.1, 4.5), (9.7, 4.5)], sweat)
    whoa.save(EMOTE_ASSETS / "whoa.png")

    # 4. Salt: spicy coral-red grumpy face with furrowed brows and steam puff.
    salt = Canvas(size, size)
    salt_red: RGBA = (244, 96, 84, 255)
    salt_hi: RGBA = (255, 138, 122, 255)
    steam: RGBA = (242, 246, 252, 255)
    salt.ellipse(-10.0, -10.0, 10.0, 10.0, salt_red, OUTLINE, 1.2)
    salt.ellipse(-7.2, 2.8, 0.6, 7.6, salt_hi, salt_hi, 0.1)
    # Slanted angry eyes + heavy brows
    salt.ellipse(-5.8, -0.4, -2.4, 2.8, WHITE, OUTLINE, 0.85)
    salt.ellipse(2.4, -0.4, 5.8, 2.8, WHITE, OUTLINE, 0.85)
    salt.ellipse(-4.6, 0.4, -3.0, 2.0, OUTLINE, OUTLINE, 0.1)
    salt.ellipse(3.0, 0.4, 4.6, 2.0, OUTLINE, OUTLINE, 0.1)
    salt.line(-7.2, 4.8, -1.6, 2.0, OUTLINE, 1.5)
    salt.line(7.2, 4.8, 1.6, 2.0, OUTLINE, 1.5)
    # Grumpy frown
    salt.draw.arc(
        salt.box(-5.2, -8.8, 5.2, -2.6),
        start=200,
        end=340,
        fill=OUTLINE,
        width=round(1.35 * salt.scale),
    )
    # Little white steam puff top-right
    salt.ellipse(5.8, 5.8, 10.4, 10.4, steam, OUTLINE, 0.8)
    salt.ellipse(3.8, 7.2, 7.6, 11.0, steam, OUTLINE, 0.8)
    salt.ellipse(6.2, 6.4, 9.8, 9.8, steam, steam, 0.0)
    salt.save(EMOTE_ASSETS / "salt.png")


# Curve Fever (keep in step with minigames::curvefever::config)
CURVE_POWERUP_RADIUS: Final[float] = 9.0


def draw_curvefever_powerups() -> None:
    """7 color-coded power-up orbs."""
    folder = ASSETS / "curvefever"
    folder.mkdir(parents=True, exist_ok=True)

    # Helper to draw a crisp circular power-up badge.
    def orb(fill: RGBA, rim: RGBA) -> Canvas:
        size = 2.0 * CURVE_POWERUP_RADIUS
        c = Canvas(size, size)
        r = CURVE_POWERUP_RADIUS - 1.0
        c.ellipse(-r, -r, r, r, fill, OUTLINE, 1.1)
        c.ellipse(-(r - 1.2), -(r - 1.2), r - 1.2, r - 1.2, None, rim, 0.9)
        return c

    green_fill: RGBA = (38, 178, 96, 255)
    green_rim: RGBA = (140, 245, 178, 255)
    teal_fill: RGBA = (36, 162, 184, 255)
    teal_rim: RGBA = (146, 236, 248, 255)
    red_fill: RGBA = (206, 56, 74, 255)
    red_rim: RGBA = (255, 152, 166, 255)
    blue_fill: RGBA = (46, 136, 224, 255)
    blue_rim: RGBA = (158, 216, 255, 255)

    # 1. Speed Up (green + lightning bolt)
    c = orb(green_fill, green_rim)
    c.polygon(
        [(1.2, 5.2), (-3.2, 0.2), (-0.2, 0.2), (-1.4, -5.2), (3.4, -0.2), (0.4, -0.2)],
        WHITE,
        OUTLINE,
        0.55,
    )
    c.save(folder / "powerup_speed.png")

    # 2. Slow Down (green + hourglass)
    c = orb((42, 166, 128, 255), green_rim)
    c.polygon([(-3.6, 4.4), (3.6, 4.4), (0.0, 0.2)], WHITE, OUTLINE, 0.5)
    c.polygon([(-3.6, -4.4), (3.6, -4.4), (0.0, -0.2)], WHITE, OUTLINE, 0.5)
    c.line(-4.0, 4.4, 4.0, 4.4, WHITE, 1.1)
    c.line(-4.0, -4.4, 4.0, -4.4, WHITE, 1.1)
    c.save(folder / "powerup_slow.png")

    # 3. Ghost (teal + friendly ghost silhouette)
    c = orb(teal_fill, teal_rim)
    c.ellipse(-3.6, -0.4, 3.6, 4.8, WHITE, None, 0.0)
    c.rect(-3.6, -3.6, 3.6, 2.2, WHITE)
    for gx in (-2.4, 0.0, 2.4):
        c.ellipse(gx - 1.2, -4.8, gx + 1.2, -2.4, WHITE, None, 0.0)
    c.ellipse(-2.0, 1.0, -0.6, 2.4, OUTLINE, None, 0.0)
    c.ellipse(0.6, 1.0, 2.0, 2.4, OUTLINE, None, 0.0)
    c.save(folder / "powerup_ghost.png")

    # 4. Wall Wrap (blue-teal + dashed wall with arrow piercing through)
    c = orb((42, 146, 206, 255), teal_rim)
    for dy in (-3.6, 0.0, 3.6):
        c.rect(-0.6, dy - 1.1, 0.6, dy + 1.1, (190, 236, 255, 255))
    c.line(-4.8, 0.0, 3.8, 0.0, WHITE, 1.6)
    c.polygon([(5.2, 0.0), (2.2, 2.4), (2.2, -2.4)], WHITE)
    c.save(folder / "powerup_wrap.png")

    # 5. Thick Trail (red + wide horizontal bar with outward arrows)
    c = orb(red_fill, red_rim)
    c.rect(-4.6, -1.6, 4.6, 1.6, WHITE, radius=0.8)
    c.polygon([(0.0, 5.2), (-2.2, 2.6), (2.2, 2.6)], WHITE)
    c.polygon([(0.0, -5.2), (-2.2, -2.6), (2.2, -2.6)], WHITE)
    c.save(folder / "powerup_thick.png")

    # 6. Invert / Swap Controls (magenta-red + opposite left/right arrows)
    c = orb((194, 52, 114, 255), red_rim)
    c.line(-4.2, 2.1, 2.4, 2.1, WHITE, 1.4)
    c.polygon([(4.6, 2.1), (1.8, 4.1), (1.8, 0.1)], WHITE)
    c.line(4.2, -2.1, -2.4, -2.1, WHITE, 1.4)
    c.polygon([(-4.6, -2.1), (-1.8, -0.1), (-1.8, -4.1)], WHITE)
    c.save(folder / "powerup_invert.png")

    # 7. Clear Trails (sky-blue + 4-point sparkle star)
    c = orb(blue_fill, blue_rim)
    c.polygon(
        [
            (0.0, 5.6),
            (1.5, 1.5),
            (5.6, 0.0),
            (1.5, -1.5),
            (0.0, -5.6),
            (-1.5, -1.5),
            (-5.6, 0.0),
            (-1.5, 1.5),
        ],
        WHITE,
        OUTLINE,
        0.55,
    )
    c.save(folder / "powerup_clear.png")


# Dodge


def draw_heart() -> None:
    """A white heart, which the HUD tints."""
    canvas = Canvas(32.0, 32.0)
    points = []
    for step in range(120):
        t = 2.0 * math.pi * step / 120
        y = 13.0 * math.cos(t) - 5.0 * math.cos(2.0 * t) - 2.0 * math.cos(3.0 * t) - math.cos(4.0 * t)
        points.append((0.92 * 16.0 * math.sin(t) ** 3, 0.92 * (y + 2.5)))
    canvas.polygon(points, WHITE)
    folder = ASSETS / "dodge"
    folder.mkdir(parents=True, exist_ok=True)
    canvas.save(folder / "heart.png")


# The app's icon


ICON_FOLDER: Final[Path] = Path("icon")
ICON_SIZE: Final[int] = 256
# What Windows picks from, for everything from a title bar to large desktop icons.
ICO_SIZES: Final[tuple[int, ...]] = (16, 24, 32, 48, 64, 128, 256)
# An evening sky, from the top down.
ICON_SKY: Final[tuple[RGBA, RGBA]] = ((24, 32, 72, 255), (214, 118, 96, 255))
ICON_BURST: Final[RGBA] = (255, 214, 92, 255)
ICON_BURST_CORE: Final[RGBA] = (255, 244, 200, 255)
GLOVE: Final[RGBA] = (232, 62, 66, 255)
GLOVE_SHADE: Final[RGBA] = (186, 38, 54, 255)
GLOVE_SHINE: Final[RGBA] = (255, 146, 138, 255)
ICON_LINE: Final[RGBA] = (30, 22, 44, 255)


def burst(points: int, outer: float, inner: float) -> list[tuple[float, float]]:
    """A comic book impact: a star with `points` spikes, every other one shorter."""
    corners = []
    for i in range(points * 2):
        reach = inner if i % 2 else outer * (1.0 if i % 4 == 0 else 0.84)
        angle = math.pi * i / points + 0.12
        corners.append((reach * math.cos(angle), reach * math.sin(angle)))
    return corners


def boxing_glove(size: float) -> Image.Image:
    """A boxing glove punching up, on nothing, in a `size` x `size` drawing."""
    canvas = Canvas(size, size, supersample=8)
    line = 2.6
    # Each part twice: a bigger dark one for the outline, so the parts join without lines between.
    for grow, main, thumb in ((line, ICON_LINE, ICON_LINE), (0.0, GLOVE, GLOVE)):
        canvas.rect(-13.0 - grow, -14.0 - grow, 13.0 + grow, 4.0 + grow, main, radius=4.0 + grow)
        canvas.rect(-17.0 - grow, -8.0 - grow, 17.0 + grow, 24.0 + grow, main, radius=14.0 + grow)
        canvas.rect(-22.0 - grow, -7.0 - grow, -10.0 + grow, 13.0 + grow, thumb, radius=6.0 + grow)
    # The fold between the thumb and the fist, and the shine on the knuckles.
    canvas.rect(-11.4, -5.0, -9.4, 11.0, GLOVE_SHADE, radius=1.0)
    canvas.rect(-11.0, 9.4, 4.0, 11.4, GLOVE_SHADE, radius=1.0)
    canvas.rect(-7.0, 16.0, 7.0, 20.0, GLOVE_SHINE, radius=2.0)
    # The cuff.
    canvas.rect(-15.0 - line, -25.0 - line, 15.0 + line, -13.0 + line, ICON_LINE, radius=3.0 + line)
    canvas.rect(-15.0, -25.0, 15.0, -13.0, WHITE, radius=3.0)
    canvas.rect(-15.0, -20.6, 15.0, -17.4, GLOVE)
    return canvas.image


def draw_icon() -> None:
    """The app's icon: a boxing glove landing a punch ("smocka" is Swedish slang for one). As a PNG
    for the game's window, and as an .ico that build.rs puts in the Windows executable."""
    size = 64.0
    canvas = Canvas(size, size, supersample=8)
    pixels = canvas.image.width
    top, bottom = ICON_SKY
    sky = Image.new("RGBA", (1, 64))
    for y in range(64):
        share = (y / 63) ** 1.4
        sky.putpixel((0, y), tuple(round(a + (b - a) * share) for a, b in zip(top, bottom)))
    canvas.image.paste(sky.resize((pixels, pixels), Image.Resampling.BICUBIC))

    def placed(corners: list[tuple[float, float]]) -> list[tuple[float, float]]:
        return [(x + 5.0, y + 5.0) for x, y in corners]

    canvas.polygon(placed(burst(10, 31.0, 18.5)), ICON_BURST, ICON_LINE, 1.6)
    canvas.polygon(placed(burst(10, 22.0, 14.0)), ICON_BURST_CORE)
    glove = boxing_glove(size).rotate(-38.0, Image.Resampling.BICUBIC)
    offset = round(-3.0 * canvas.scale), round(3.0 * canvas.scale)
    layer = Image.new("RGBA", canvas.image.size, (0, 0, 0, 0))
    layer.paste(glove, offset)
    canvas.image.alpha_composite(layer)

    # Rounded corners, as app icons have.
    corners = Canvas(size, size, supersample=8)
    corners.rect(-size / 2, -size / 2, size / 2, size / 2, WHITE, radius=13.0)
    canvas.image.putalpha(corners.image.getchannel("A"))

    ICON_FOLDER.mkdir(exist_ok=True)
    icon = canvas.image.resize((ICON_SIZE, ICON_SIZE), Image.Resampling.LANCZOS)
    icon.save(ICON_FOLDER / "smocka.png")
    print(f"Wrote {ICON_FOLDER / 'smocka.png'} ({ICON_SIZE}x{ICON_SIZE})")
    # Uncompressed: not every tool that reads .ico files takes small sizes stored as PNGs.
    sizes = [(side, side) for side in ICO_SIZES]
    icon.save(ICON_FOLDER / "smocka.ico", sizes=sizes, bitmap_format="bmp")
    print(f"Wrote {ICON_FOLDER / 'smocka.ico'} ({', '.join(map(str, ICO_SIZES))})")


def main() -> None:
    for track in TRACKS:
        draw_track(track)
    draw_paddle_shapes()
    draw_wood_skin()
    draw_shootout_arenas()
    draw_gunner()
    draw_paint_ball()
    draw_paint_splat()
    draw_pickups()
    draw_buff_ring()
    draw_mimic_backdrop()
    draw_curvefever_powerups()
    draw_heart()
    draw_shooter3d_tiles()
    draw_screen_splat()
    draw_avatars()
    # 2D thumbnails, after the art they're made from (3D ones come from `thumbnails.py`).
    draw_shootout_thumbnails()
    draw_mimic_thumbnail()
    draw_gear()
    draw_emotes()
    draw_icon()


if __name__ == "__main__":
    main()
