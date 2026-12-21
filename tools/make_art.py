"""Draw the placeholder art for every minigame, in the game's flat style, for a 1080p screen, plus
each minigame's thumbnail for its tile in the lobby, and the menus' icons.

Everything is laid out in world units (the 640x360 virtual screen, y up, (0, 0) in the middle) and
drawn at ART_SCALE texture pixels per unit. Shapes are drawn SUPERSAMPLE times bigger still and
then shrunk, for smooth edges.

Shapes that gameplay depends on (the racing track, Pong's walls) use the same constants as each
minigame's config.rs (src/minigames/<minigame>/config.rs), and the racing track the same pieces as
src/minigames/racing/track.rs: keep them in step. Run from the repository root:

    python3 tools/make_art.py

Then press F3 in a race to check that the road edges line up with the art. Needs Pillow.
"""

import math
from collections.abc import Iterator
from dataclasses import dataclass
from itertools import starmap
from pathlib import Path
from typing import Final, TypeAlias

from PIL import Image, ImageChops, ImageDraw

RGBA: TypeAlias = tuple[int, int, int, int]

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

# Keep in step with minigames::racing::checkpoint_guide::CHEVRON_SIZE.
CHEVRON_SIZE: Final[tuple[float, float]] = (10.0, 12.0)
# Keep in step with minigames::racing::config::BOOST_PAD_LENGTH and BOOST_PAD_WIDTH.
BOOST_PAD_SIZE: Final[tuple[float, float]] = (28.0, 18.0)
# Keep in step with minigames::racing::boost_visuals::FLAME_SIZE and SLIPSTREAM_SIZE.
FLAME_SIZE: Final[tuple[float, float]] = (10.0, 7.0)
SLIPSTREAM_SIZE: Final[tuple[float, float]] = (24.0, 16.0)

# Keep in step with minigames::pong_royale::config.
ROYALE_ARENA_HALF: Final[float] = 172.0  # ARENA_HALF
ROYALE_CORNER: Final[float] = 40.0  # CORNER_SIZE
ROYALE_PADDLE_DISTANCE: Final[float] = ROYALE_ARENA_HALF - 14.0  # PADDLE_DISTANCE

# Keep in step with minigames::two_player_pong::config.
WALL_THICKNESS: Final[float] = 4.0  # WALL_THICKNESS
PADDLE_WIDTH: Final[float] = 8.0  # PADDLE_WIDTH
PADDLE_HEIGHT: Final[float] = 48.0  # PADDLE_HEIGHT
BALL_SIZE: Final[float] = 8.0  # BALL_SIZE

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
GLASS: Final[RGBA] = (62, 72, 96, 255)
TYRE: Final[RGBA] = (30, 30, 36, 255)
GRASS_A: Final[RGBA] = (92, 176, 84, 255)
GRASS_B: Final[RGBA] = (102, 188, 92, 255)
GRASS_EDGE: Final[RGBA] = (52, 104, 56, 255)
ROAD: Final[RGBA] = (78, 80, 92, 255)
KERB_RED: Final[RGBA] = (226, 70, 70, 255)
KERB_WHITE: Final[RGBA] = (245, 245, 245, 255)
LINE_DARK: Final[RGBA] = (30, 30, 36, 255)
ARENA: Final[RGBA] = (24, 24, 32, 255)
ARENA_WALL: Final[RGBA] = (96, 100, 124, 255)
ARENA_MARK: Final[RGBA] = (52, 54, 70, 255)
ARENA_OUTSIDE: Final[RGBA] = (16, 16, 22, 255)
FLOOR_A: Final[RGBA] = (62, 58, 54, 255)
FLOOR_B: Final[RGBA] = (66, 62, 57, 255)
FLOOR_LINE: Final[RGBA] = (54, 50, 47, 255)
WALL: Final[RGBA] = (112, 104, 96, 255)
WALL_TOP: Final[RGBA] = (138, 129, 119, 255)
BARREL: Final[RGBA] = (44, 44, 50, 255)
BOX_JUNCTION: Final[RGBA] = (240, 196, 64, 255)
BOOST_PAD: Final[RGBA] = (48, 40, 38, 255)
BOOST_RIM: Final[RGBA] = (255, 176, 48, 255)
# The boost pad's chevrons, back to front: brighter towards the way it pushes.
BOOST_CHEVRONS: Final[list[RGBA]] = [(196, 104, 36, 255), (232, 144, 44, 255), (255, 196, 64, 255)]
FLAME_OUTER: Final[RGBA] = (255, 128, 32, 255)
FLAME_INNER: Final[RGBA] = (255, 228, 112, 255)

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
PADDLE_X_OFFSET: Final[float] = 296.0  # minigames::two_player_pong::config::PADDLE_X_OFFSET
# Players' things are drawn this much bigger in thumbnails, which the lobby shows small, so they
# still read: true to size, a car would be 4 pixels long on its tile.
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

    def ellipse(self, x0: float, y0: float, x1: float, y1: float, fill: RGBA, outline: RGBA, width: float) -> None:
        self.draw.ellipse(
            self.box(x0, y0, x1, y1),
            fill=fill,
            outline=outline,
            width=round(width * self.scale),
        )

    def save(self, path: Path) -> None:
        size = (round(self.width * ART_SCALE), round(self.height * ART_SCALE))
        self.image.resize(size, Image.Resampling.LANCZOS).save(path)
        print(f"Wrote {path} ({size[0]}x{size[1]})")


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
TrackPoint: TypeAlias = tuple[float, float, float]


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
    for a, b in zip(points, points[1:]):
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
        for a, b in zip(points, points[1:]):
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
    assert track.start_heading == 0.0, "the start line and grid are only drawn facing right"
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


def draw_chevron() -> None:
    """Pointing right. White, tinted per player in the game, with a dark outline so it shows on
    the road and the grass."""
    length, width = CHEVRON_SIZE
    canvas = Canvas(length, width)
    x, y = length / 2 - 0.6, width / 2 - 0.6
    arm = 4.0
    canvas.polygon(
        [(-x, y), (-x + arm, y), (x, 0.0), (-x + arm, -y), (-x, -y), (x - arm, 0.0)],
        WHITE,
        outline=OUTLINE,
        width=0.8,
    )
    canvas.save(ASSETS / "racing/chevron.png")


def draw_boost_pad() -> None:
    """Pointing right, the way it pushes cars: three chevrons on a dark pad with a glowing rim."""
    length, width = BOOST_PAD_SIZE
    canvas = Canvas(length, width)
    half_l, half_w = length / 2, width / 2
    canvas.rect(
        -half_l + 0.5,
        -half_w + 0.5,
        half_l - 0.5,
        half_w - 0.5,
        BOOST_PAD,
        radius=3.0,
        outline=BOOST_RIM,
        width=1.0,
    )
    arm, span, y = 3.0, 7.0, half_w - 3.0
    for colour, x in zip(BOOST_CHEVRONS, (-10.5, -3.5, 3.5)):
        canvas.polygon(
            [(x, y), (x + arm, y), (x + span, 0.0), (x + arm, -y), (x, -y), (x + span - arm, 0.0)],
            colour,
        )
    canvas.save(ASSETS / "racing/boost_pad.png")


def draw_flame() -> None:
    """Pointing left: drawn behind the tail of a boosted car pointing right. A teardrop, round
    at the car's end."""
    length, width = FLAME_SIZE
    canvas = Canvas(length, width)
    half_l, half_w = length / 2, width / 2
    for colour, tip, radius in ((FLAME_OUTER, -half_l + 0.3, half_w - 0.3), (FLAME_INNER, -1.5, 1.8)):
        centre = half_l - half_w
        canvas.polygon([(tip, 0.0), (centre, radius), (centre, -radius)], colour)
        canvas.ellipse(centre - radius, -radius, centre + radius, radius, colour, colour, 0.0)
    canvas.save(ASSETS / "racing/flame.png")


def draw_slipstream() -> None:
    """Streaks of wind beside and behind a car pointing right, fading away behind it. Drawn
    under the car, centred 8 units behind its middle."""
    length, width = SLIPSTREAM_SIZE
    canvas = Canvas(length, width)
    half_l = length / 2
    # (y, from x, to x): two along the car's sides, two shorter ones behind it.
    streaks = [
        (6.5, -half_l + 1.0, half_l - 1.0),
        (-6.5, -half_l + 1.0, half_l - 1.0),
        (2.5, -half_l + 1.0, -1.0),
        (-2.5, -half_l + 3.0, -3.0),
    ]
    pieces = 8
    for y, start, end in streaks:
        step = (end - start) / pieces
        for i in range(pieces):
            alpha = round(190 * (i + 1) / pieces)
            x0 = start + i * step
            canvas.line(x0, y, x0 + step, y, (255, 255, 255, alpha), 0.8)
    canvas.save(ASSETS / "racing/slipstream.png")


def draw_car() -> None:
    """Pointing right. White and light grey parts are tinted per player."""
    canvas = Canvas(CAR_LENGTH, CAR_WIDTH)
    half_l, half_w = CAR_LENGTH / 2, CAR_WIDTH / 2
    for x0, x1 in ((-5.6, -2.6), (2.4, 5.4)):
        for y0, y1 in ((half_w - 1.6, half_w), (-half_w, -half_w + 1.6)):
            canvas.rect(x0, y0, x1, y1, TYRE, radius=0.6)
    canvas.rect(
        -half_l + 0.4,
        -half_w + 0.8,
        half_l - 0.4,
        half_w - 0.8,
        WHITE,
        radius=2.6,
        outline=OUTLINE,
        width=0.7,
    )
    canvas.rect(-3.6, -0.8, 1.6, 0.8, LIGHT)  # roof stripe
    canvas.rect(1.6, -2.9, 3.9, 2.9, GLASS, radius=0.8)  # windscreen
    canvas.rect(-5.0, -2.5, -3.7, 2.5, GLASS, radius=0.5)  # rear window
    canvas.save(ASSETS / "racing/car.png")


# Pong


def draw_arena() -> None:
    canvas = Canvas(VIEW_W, VIEW_H, ARENA)
    for sign in (1, -1):
        canvas.rect(-VIEW_W / 2, sign * VIEW_H / 2, VIEW_W / 2, sign * (VIEW_H / 2 - WALL_THICKNESS), ARENA_WALL)
    # Centre line and circle.
    dash, gap = 12.0, 10.0
    y = VIEW_H / 2 - WALL_THICKNESS - gap / 2
    while y - dash > -VIEW_H / 2 + WALL_THICKNESS:
        canvas.rect(-1.5, y - dash, 1.5, y, ARENA_MARK, radius=1.5)
        y -= dash + gap
    canvas.ellipse(-40, -40, 40, 40, None, ARENA_MARK, 3.0)
    canvas.save(ASSETS / "two_player_pong/arena.png")


def draw_royale_arena() -> None:
    """A square arena in the middle, a goal on each side and a block in each corner. The walls
    that close goals are drawn by the game, in ARENA_WALL like the corner blocks."""
    half, corner = ROYALE_ARENA_HALF, ROYALE_CORNER
    canvas = Canvas(VIEW_W, VIEW_H, ARENA_OUTSIDE)
    canvas.rect(-half, -half, half, half, ARENA)
    # A dashed line along each goal, between the corner blocks.
    dash, gap = 10.0, 8.0
    goal = half - corner
    for sign in (1, -1):
        along = -goal + gap / 2
        while along + dash < goal:
            line = half - 1.0
            canvas.rect(sign * line - 1.0, along, sign * line + 1.0, along + dash, ARENA_MARK)
            canvas.rect(along, sign * line - 1.0, along + dash, sign * line + 1.0, ARENA_MARK)
            along += dash + gap
    for x in (-1, 1):
        for y in (-1, 1):
            canvas.rect(x * half, y * half, x * (half - corner), y * (half - corner), ARENA_WALL, radius=3.0)
    canvas.ellipse(-36, -36, 36, 36, None, ARENA_MARK, 3.0)
    canvas.save(ASSETS / "pong_royale/arena.png")


def draw_paddle() -> None:
    """Tinted per side in the game."""
    canvas = Canvas(PADDLE_WIDTH, PADDLE_HEIGHT)
    half_w, half_h = PADDLE_WIDTH / 2, PADDLE_HEIGHT / 2
    canvas.rect(
        -half_w + 0.3,
        -half_h + 0.3,
        half_w - 0.3,
        half_h - 0.3,
        WHITE,
        radius=3.0,
        outline=OUTLINE,
        width=0.9,
    )
    canvas.rect(-1.0, -half_h + 5, 1.0, half_h - 5, LIGHT, radius=1.0)
    canvas.save(ASSETS / "two_player_pong/paddle.png")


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


def draw_ball() -> None:
    canvas = Canvas(BALL_SIZE, BALL_SIZE)
    half = BALL_SIZE / 2 - 0.3
    canvas.ellipse(-half, -half, half, half, WHITE, OUTLINE, 0.9)
    canvas.save(ASSETS / "two_player_pong/ball.png")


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
    colour = Image.new("RGBA", sprite.size, tuple(round(c * 255) for c in tint) + (255,))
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


def draw_pong_thumbnail() -> None:
    """Needs arena.png, paddle.png and ball.png."""
    folder = ASSETS / "two_player_pong"
    base = Image.open(folder / "arena.png").convert("RGBA")
    paddle = Image.open(folder / "paddle.png").convert("RGBA")
    ball = Image.open(folder / "ball.png").convert("RGBA")
    place(base, tinted(paddle, PLAYER_TINTS[0]), -PADDLE_X_OFFSET, 40.0)
    place(base, tinted(paddle, PLAYER_TINTS[1]), PADDLE_X_OFFSET, -70.0)
    place(base, ball, 150.0, -20.0)
    save_thumbnail(base, folder / "thumbnail.png")


def draw_royale_thumbnail() -> None:
    """Needs pong_royale/arena.png and Pong's paddle.png and ball.png. A paddle on every side."""
    folder = ASSETS / "pong_royale"
    base = Image.open(folder / "arena.png").convert("RGBA")
    pong = ASSETS / "two_player_pong"
    paddle = Image.open(pong / "paddle.png").convert("RGBA")
    ball = Image.open(pong / "ball.png").convert("RGBA")
    d = ROYALE_PADDLE_DISTANCE
    # (x, y, degrees) for the left, right, bottom and top paddles, each part way along its side.
    paddles = [(-d, 50.0, 0.0), (d, -60.0, 0.0), (40.0, -d, 90.0), (-70.0, d, 90.0)]
    for tint, (x, y, degrees) in zip(PLAYER_TINTS, paddles):
        place(base, tinted(paddle, tint), x, y, degrees)
    place(base, ball, 60.0, 30.0)
    save_thumbnail(base, folder / "thumbnail.png")


def draw_racing_thumbnails() -> None:
    """Needs each track's art and car.png. Racing's lobby tile shows the picked track's:
    <track>_thumbnail.png (see Layout::thumbnail in track.rs)."""
    folder = ASSETS / "racing"
    car = Image.open(folder / "car.png").convert("RGBA")
    for track in TRACKS:
        base = Image.open(folder / f"{track.name}.png").convert("RGBA")
        scale = THUMBNAIL_SPRITE_SCALE * (track.size[0] / VIEW_W)
        sx, sy = track.start_line
        lanes = (sy + GRID_LANE, sy - GRID_LANE)
        if track.crossing:
            # Three cars on the start straight, heading into the crossing, and a fourth coming
            # down at them.
            cx, cy = track.crossing
            cars = [(10.0, lanes[0], 0.0), (-90.0, lanes[1], 0.0), (-190.0, lanes[0], 0.0), (cx, cy + 124.0, -90.0)]
        else:
            # Four cars racing along the start straight, past the line.
            cars = [(sx + x, lanes[i % 2], 0.0) for i, x in enumerate((220.0, 120.0, 10.0, -100.0))]
        for tint, (x, y, degrees) in zip(PLAYER_TINTS, cars):
            place(base, tinted(car, tint), x, y, degrees, scale=scale)
        save_thumbnail(base, folder / f"{track.name}_thumbnail.png")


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


# Sumo

SUMO_INITIAL_RADIUS: Final[float] = 172.0  # minigames::sumo::config::INITIAL_RADIUS
SUMO_SPAWN_RADIUS: Final[float] = 108.0  # minigames::sumo::config::SPAWN_RADIUS
SUMO_RAMMER_LENGTH: Final[float] = 16.0  # minigames::sumo::config::CAR_LENGTH
SUMO_RAMMER_WIDTH: Final[float] = 10.0  # minigames::sumo::config::CAR_WIDTH
SUMO_PIT: Final[RGBA] = (16, 18, 28, 255)
SUMO_PIT_LEDGE_A: Final[RGBA] = (22, 26, 40, 255)
SUMO_PIT_LEDGE_B: Final[RGBA] = (19, 22, 34, 255)
SUMO_PIT_RING: Final[RGBA] = (34, 40, 58, 255)
SUMO_PIT_SPOKE: Final[RGBA] = (27, 31, 46, 255)
SUMO_LANTERN_GLOW: Final[RGBA] = (196, 86, 56, 38)
SUMO_LANTERN_CORE: Final[RGBA] = (232, 146, 78, 255)
SUMO_LANTERN_RIM: Final[RGBA] = (146, 54, 46, 255)
SUMO_CLAY_OUTER: Final[RGBA] = (86, 62, 52, 255)
SUMO_CLAY_MAIN: Final[RGBA] = (98, 78, 64, 255)
SUMO_CLAY_INNER: Final[RGBA] = (110, 88, 72, 255)
SUMO_CLAY_GROOVE: Final[RGBA] = (74, 58, 48, 255)
SUMO_TAWARA_LIGHT: Final[RGBA] = (226, 186, 108, 255)
SUMO_TAWARA_DARK: Final[RGBA] = (188, 146, 76, 255)
SUMO_CRIMSON: Final[RGBA] = (192, 58, 50, 255)
SUMO_CRIMSON_DARK: Final[RGBA] = (134, 36, 34, 255)
SUMO_IVORY: Final[RGBA] = (238, 228, 206, 255)
SUMO_STEEL_DARK: Final[RGBA] = (92, 98, 114, 255)
SUMO_STEEL_MID: Final[RGBA] = (168, 176, 192, 255)
SUMO_STEEL_BRIGHT: Final[RGBA] = (224, 230, 240, 255)
SUMO_STEEL_SPEC: Final[RGBA] = (250, 252, 255, 255)
SUMO_HEADLIGHT: Final[RGBA] = (255, 234, 146, 255)
SUMO_TREAD_RIB: Final[RGBA] = (54, 56, 66, 255)
SUMO_SPARK_OUTER: Final[RGBA] = (255, 168, 52, 255)
SUMO_SPARK_INNER: Final[RGBA] = (255, 246, 192, 255)
SUMO_DUST_FILL: Final[RGBA] = (188, 162, 134, 215)
SUMO_DUST_LIGHT: Final[RGBA] = (218, 196, 168, 195)


def draw_sumo_backdrop() -> None:
    """Deep sunken dojo pit beneath the floating Sumo dohyō, with stepped stone tiers, radial
    support beams, and warm corner lantern accents."""
    (ASSETS / "sumo").mkdir(parents=True, exist_ok=True)
    canvas = Canvas(VIEW_W, VIEW_H, SUMO_PIT, supersample=2)

    # Stepped concentric pit terraces getting deeper toward the centre.
    terraces = [
        (300.0, SUMO_PIT_LEDGE_A),
        (246.0, SUMO_PIT_LEDGE_B),
        (196.0, SUMO_PIT_LEDGE_A),
        (148.0, SUMO_PIT_LEDGE_B),
        (102.0, SUMO_PIT),
        (58.0, (13, 15, 24, 255)),
    ]
    for r, fill in terraces:
        canvas.ellipse(-r, -r, r, r, fill, SUMO_PIT_RING, 1.4)

    # 8 subtle structural ribs radiating across the pit floor.
    for i in range(8):
        angle = i * math.pi / 4.0 + math.pi / 8.0
        x0, y0 = math.cos(angle) * 58.0, math.sin(angle) * 58.0
        x1, y1 = math.cos(angle) * 340.0, math.sin(angle) * 340.0
        canvas.line(x0, y0, x1, y1, SUMO_PIT_SPOKE, 2.4)

    # Corner stone lantern pillars outside the ring, adding warm dojo framing to the 16:9 pit.
    glow_layer = Canvas(VIEW_W, VIEW_H, (0, 0, 0, 0), supersample=2)
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            lx, ly = sx * 256.0, sy * 132.0
            # Soft warm glow halo drawn on a separate layer and alpha-composited.
            for gr, alpha in ((44.0, 16), (28.0, 26), (16.0, 42)):
                glow = (SUMO_LANTERN_GLOW[0], SUMO_LANTERN_GLOW[1], SUMO_LANTERN_GLOW[2], alpha)
                glow_layer.ellipse(lx - gr, ly - gr, lx + gr, ly + gr, glow, glow, 0.0)
    canvas.image.alpha_composite(glow_layer.image)

    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            lx, ly = sx * 256.0, sy * 132.0
            # Stone base & lantern housing.
            canvas.rect(
                lx - 9.0,
                ly - 9.0,
                lx + 9.0,
                ly + 9.0,
                (36, 40, 54, 255),
                radius=2.5,
                outline=OUTLINE,
                width=1.2,
            )
            canvas.ellipse(lx - 5.2, ly - 5.2, lx + 5.2, ly + 5.2, SUMO_LANTERN_RIM, OUTLINE, 0.9)
            canvas.ellipse(lx - 2.6, ly - 2.6, lx + 2.6, ly + 2.6, SUMO_LANTERN_CORE, SUMO_LANTERN_CORE, 0.0)

    canvas.save(ASSETS / "sumo/backdrop.png")


def draw_sumo_platform() -> None:
    """The round Sumo dohyō platform with a woven straw tawara border, packed earthen clay floor,
    cardinal markers, and twin ivory shikiri-sen starting lines."""
    r = SUMO_INITIAL_RADIUS
    canvas = Canvas(2.0 * r, 2.0 * r, supersample=2)

    # Outer crimson rim and crisp dark border.
    outer = r - 0.8
    canvas.ellipse(-outer, -outer, outer, outer, SUMO_CRIMSON, OUTLINE, 2.2)

    # Woven tawara straw-rope ring built from 36 alternating braided bales.
    rope_outer = r - 4.2
    rope_inner = r - 13.0
    bales = 36
    for i in range(bales):
        a0 = 2.0 * math.pi * i / bales
        a1 = 2.0 * math.pi * (i + 1) / bales
        am = 0.5 * (a0 + a1)
        fill = SUMO_TAWARA_LIGHT if i % 2 == 0 else SUMO_TAWARA_DARK
        pts = [
            (math.cos(a0) * rope_inner, math.sin(a0) * rope_inner),
            (math.cos(a0) * rope_outer, math.sin(a0) * rope_outer),
            (math.cos(am) * (rope_outer + 0.6), math.sin(am) * (rope_outer + 0.6)),
            (math.cos(a1) * rope_outer, math.sin(a1) * rope_outer),
            (math.cos(a1) * rope_inner, math.sin(a1) * rope_inner),
            (math.cos(am) * (rope_inner - 0.4), math.sin(am) * (rope_inner - 0.4)),
        ]
        canvas.polygon(pts, fill, outline=SUMO_CRIMSON_DARK, width=0.9)

    # Inner rope edge ring.
    canvas.ellipse(-rope_outer, -rope_outer, rope_outer, rope_outer, None, OUTLINE, 1.3)
    canvas.ellipse(-rope_inner, -rope_inner, rope_inner, rope_inner, SUMO_CLAY_OUTER, OUTLINE, 1.6)

    # Main packed earthen clay arena floor inside the danger apron.
    main_r = r - 28.0
    canvas.ellipse(-main_r, -main_r, main_r, main_r, SUMO_CLAY_MAIN, SUMO_CLAY_GROOVE, 1.6)

    # Subtle radial dojo floor seams across the clay.
    for i in range(8):
        angle = i * math.pi / 4.0
        canvas.line(
            math.cos(angle) * 34.0,
            math.sin(angle) * 34.0,
            math.cos(angle) * (rope_inner - 1.5),
            math.sin(angle) * (rope_inner - 1.5),
            SUMO_CLAY_GROOVE,
            0.9,
        )

    # Concentric swept-clay texture ring and inner battle zone.
    swept_r = r * 0.68
    canvas.ellipse(-swept_r, -swept_r, swept_r, swept_r, None, SUMO_CLAY_GROOVE, 1.0)
    inner_r = r * 0.50
    canvas.ellipse(-inner_r, -inner_r, inner_r, inner_r, SUMO_CLAY_INNER, SUMO_IVORY, 1.8)
    medallion_r = 34.0
    canvas.ellipse(-medallion_r, -medallion_r, medallion_r, medallion_r, None, SUMO_CLAY_GROOVE, 1.2)

    # Four cardinal crimson diamond markers in the outer danger apron.
    marker_r = r - 20.5
    for angle in (0.0, math.pi / 2.0, math.pi, 3.0 * math.pi / 2.0):
        cx, cy = math.cos(angle) * marker_r, math.sin(angle) * marker_r
        rx, ry = math.cos(angle), math.sin(angle)
        tx, ty = -ry, rx
        diamond = [
            (cx + rx * 4.5, cy + ry * 4.5),
            (cx + tx * 3.5, cy + ty * 3.5),
            (cx - rx * 4.5, cy - ry * 4.5),
            (cx - tx * 3.5, cy - ty * 3.5),
        ]
        canvas.polygon(diamond, SUMO_CRIMSON, outline=SUMO_IVORY, width=0.8)

    # Twin ivory shikiri-sen (starting bars) flanking the centre with dark bevel outlines.
    for sx in (-13.5, 13.5):
        canvas.rect(
            sx - 1.7,
            -23.0,
            sx + 1.7,
            23.0,
            SUMO_IVORY,
            radius=1.0,
            outline=SUMO_CLAY_GROOVE,
            width=0.9,
        )

    canvas.save(ASSETS / "sumo/platform.png")


def draw_sumo_rammer() -> None:
    """Heavy armored Sumo rammer rig, pointing right (+x), in two layers:
    - `sumo/rammer.png`: white/light-grey armored body + chunky treads, tinted per player in-game.
    - `sumo/rammer_trim.png`: untinted steel bull-bar ramming plow, headlights, roll-bars and
      rear exhaust stubs, layered over the tinted body."""
    half_l, half_w = SUMO_RAMMER_LENGTH / 2.0, SUMO_RAMMER_WIDTH / 2.0

    # Layer 1: Tinted armored chassis + wide knobby treads.
    body = Canvas(SUMO_RAMMER_LENGTH, SUMO_RAMMER_WIDTH)
    # Chunky treads peeking out along both flanks (rear slightly wider/longer than front).
    treads = [
        (-6.4, -2.0, half_w - 1.9, half_w - 0.1),
        (-6.4, -2.0, -half_w + 0.1, -half_w + 1.9),
        (1.0, 4.8, half_w - 1.8, half_w - 0.1),
        (1.0, 4.8, -half_w + 0.1, -half_w + 1.8),
    ]
    for x0, x1, y0, y1 in treads:
        body.rect(x0, y0, x1, y1, TYRE, radius=0.65, outline=OUTLINE, width=0.35)
        # Subtle tread notches.
        step = 1.15
        x = x0 + 0.8
        while x < x1 - 0.4:
            body.line(x, y0 + 0.25, x, y1 - 0.25, SUMO_TREAD_RIB, 0.35)
            x += step

    # Beveled armored hull — stocky, broad-shouldered demolition silhouette.
    hull = [
        (-6.9, 2.5),
        (-5.7, 3.65),
        (4.0, 3.85),
        (5.8, 2.95),
        (5.8, -2.95),
        (4.0, -3.85),
        (-5.7, -3.65),
        (-6.9, -2.5),
    ]
    body.polygon(hull, WHITE, outline=OUTLINE, width=0.75)

    # Shaded front armor hood plate.
    hood = [
        (2.1, 2.75),
        (5.1, 2.35),
        (5.1, -2.35),
        (2.1, -2.75),
    ]
    body.polygon(hood, LIGHT, outline=OUTLINE, width=0.4)
    # Twin hood intake vents.
    for vy in (-1.2, 1.2):
        body.line(2.8, vy, 4.5, vy, OUTLINE, 0.42)

    # Armored narrow slit windshield with central steel divider.
    body.rect(0.4, -2.6, 2.0, 2.6, GLASS, radius=0.45, outline=OUTLINE, width=0.4)
    body.rect(0.4, -0.28, 2.0, 0.28, WHITE)

    # Raised armored cab roof.
    body.rect(-4.1, -2.55, 0.3, 2.55, LIGHT, radius=0.65, outline=OUTLINE, width=0.45)
    body.rect(-3.4, -1.75, -0.4, 1.75, WHITE, radius=0.4)

    # Rear engine deck louvers.
    for vy in (-1.7, 0.0, 1.7):
        body.line(-6.0, vy, -4.7, vy, TYRE, 0.5)

    body.save(ASSETS / "sumo/rammer.png")

    # Layer 2: Untinted brushed steel bull-bar plow, warm headlights, roll-cage & exhausts.
    trim = Canvas(SUMO_RAMMER_LENGTH, SUMO_RAMMER_WIDTH)

    # Twin rear chrome exhaust stubs.
    for ey in (-1.65, 1.65):
        trim.rect(-7.75, ey - 0.5, -6.55, ey + 0.5, SUMO_STEEL_MID, radius=0.25, outline=OUTLINE, width=0.35)

    # Twin warm headlights tucked just behind the bull-bar.
    for hy in (-2.25, 2.25):
        trim.rect(4.95, hy - 0.65, 6.1, hy + 0.65, SUMO_HEADLIGHT, radius=0.3, outline=OUTLINE, width=0.35)

    # Steel push struts bracing the front plow.
    for sy in (-1.55, 1.55):
        trim.line(5.2, sy, 6.65, sy * 1.15, SUMO_STEEL_DARK, 0.9)

    # Curved steel ramming bull-bar / dozer bumper wrapping the nose.
    plow = [
        (5.75, 4.25),
        (6.95, 3.25),
        (7.75, 1.35),
        (7.85, 0.0),
        (7.75, -1.35),
        (6.95, -3.25),
        (5.75, -4.25),
        (5.25, -3.55),
        (6.15, -2.45),
        (6.65, -0.95),
        (6.7, 0.0),
        (6.65, 0.95),
        (6.15, 2.45),
        (5.25, 3.55),
    ]
    trim.polygon(plow, SUMO_STEEL_BRIGHT, outline=OUTLINE, width=0.55)
    # Leading-edge metallic specular glint on the plow.
    trim.line(7.2, 2.1, 7.55, 0.0, SUMO_STEEL_SPEC, 0.45)
    trim.line(7.55, 0.0, 7.2, -2.1, SUMO_STEEL_SPEC, 0.45)

    # Metallic roll-cage crossbars across the roof.
    for rx in (-3.35, -0.45):
        trim.rect(rx - 0.32, -2.3, rx + 0.32, 2.3, SUMO_STEEL_MID, radius=0.2, outline=OUTLINE, width=0.28)

    trim.save(ASSETS / "sumo/rammer_trim.png")


def draw_sumo_danger_ring() -> None:
    """Glowing crimson warning halo drawn around the platform rim while it is shrinking."""
    size = 2.0 * (SUMO_INITIAL_RADIUS + 14.0)
    canvas = Canvas(size, size, supersample=2)
    r = SUMO_INITIAL_RADIUS + 3.5
    for width, alpha in ((11.0, 46), (6.5, 92), (3.0, 175)):
        canvas.ellipse(
            -r,
            -r,
            r,
            r,
            None,
            (255, 78, 52, alpha),
            width,
        )
    canvas.save(ASSETS / "sumo/danger_ring.png")


def draw_sumo_fx() -> None:
    """Local visual effect sprites for Sumo: golden bump impact starburst and clay dust puff."""
    # Impact starburst: crisp bright comic burst with warm orange rim and white-gold core.
    spark = Canvas(14.0, 14.0)
    spikes = 6
    pts_rim: list[tuple[float, float]] = []
    pts_outer: list[tuple[float, float]] = []
    pts_inner: list[tuple[float, float]] = []
    for i in range(spikes * 2):
        angle = math.pi * i / spikes
        pts_rim.append(
            (math.cos(angle) * (6.4 if i % 2 == 0 else 3.1), math.sin(angle) * (6.4 if i % 2 == 0 else 3.1)),
        )
        pts_outer.append(
            (math.cos(angle) * (5.6 if i % 2 == 0 else 2.6), math.sin(angle) * (5.6 if i % 2 == 0 else 2.6)),
        )
        pts_inner.append(
            (math.cos(angle) * (3.6 if i % 2 == 0 else 1.7), math.sin(angle) * (3.6 if i % 2 == 0 else 1.7)),
        )
    spark.polygon(pts_rim, (214, 74, 34, 255))
    spark.polygon(pts_outer, SUMO_SPARK_OUTER)
    spark.polygon(pts_inner, SUMO_SPARK_INNER)
    spark.save(ASSETS / "sumo/spark.png")

    # Clay dust puff for hard shoves and slides.
    dust = Canvas(12.0, 12.0)
    for cx, cy, cr in ((0.0, 0.0, 3.1), (2.2, 0.9, 2.0), (-2.1, 0.7, 1.9), (-0.7, -1.9, 1.8), (1.7, -1.5, 1.5)):
        dust.ellipse(cx - cr, cy - cr, cx + cr, cy + cr, SUMO_DUST_FILL, SUMO_DUST_FILL, 0.0)
    for cx, cy, cr in ((-0.3, 0.4, 1.7), (1.2, 0.5, 1.1)):
        dust.ellipse(cx - cr, cy - cr, cx + cr, cy + cr, SUMO_DUST_LIGHT, SUMO_DUST_LIGHT, 0.0)
    dust.save(ASSETS / "sumo/dust.png")

    # Twin rear exhaust flames for Ram Dash, pointing left behind the twin exhaust stubs (y = ±1.65).
    burst = Canvas(12.0, 10.0)
    for ey in (-1.65, 1.65):
        # Outer orange flame plume.
        burst.polygon([(5.4, ey + 1.15), (-5.4, ey), (5.4, ey - 1.15)], FLAME_OUTER)
        burst.ellipse(4.1, ey - 1.15, 5.7, ey + 1.15, FLAME_OUTER, FLAME_OUTER, 0.0)
        # Inner bright white-gold jet core.
        burst.polygon([(5.2, ey + 0.55), (-1.4, ey), (5.2, ey - 0.55)], SUMO_SPARK_INNER)
    burst.save(ASSETS / "sumo/dash_burst.png")

    # Glowing charged energy arc hugging the front bull-bar plow during a Ram Dash.
    glow = Canvas(SUMO_RAMMER_LENGTH, SUMO_RAMMER_WIDTH)
    outer_arc = [
        (5.9, 4.7),
        (7.4, 3.5),
        (8.0, 1.5),
        (8.0, -1.5),
        (7.4, -3.5),
        (5.9, -4.7),
        (5.3, -3.7),
        (6.4, -2.5),
        (6.9, 0.0),
        (6.4, 2.5),
        (5.3, 3.7),
    ]
    inner_arc = [
        (6.1, 4.1),
        (7.2, 3.0),
        (7.7, 1.1),
        (7.7, -1.1),
        (7.2, -3.0),
        (6.1, -4.1),
        (5.75, -3.5),
        (6.65, -2.2),
        (7.05, 0.0),
        (6.65, 2.2),
        (5.75, 3.5),
    ]
    glow.polygon(outer_arc, (255, 168, 52, 165))
    glow.polygon(inner_arc, (255, 246, 192, 235))
    glow.save(ASSETS / "sumo/plow_glow.png")


def draw_sumo_thumbnail() -> None:
    """Needs sumo/backdrop.png, sumo/platform.png, sumo/rammer.png, sumo/rammer_trim.png and
    sumo/spark.png. Four Sumo rammers clashing on the dohyō."""
    folder = ASSETS / "sumo"
    base = Image.open(folder / "backdrop.png").convert("RGBA")
    platform = Image.open(folder / "platform.png").convert("RGBA")
    rammer = Image.open(folder / "rammer.png").convert("RGBA")
    trim = Image.open(folder / "rammer_trim.png").convert("RGBA")
    spark = Image.open(folder / "spark.png").convert("RGBA")
    place(base, platform, 0.0, 0.0, 0.0, scale=1.0)
    rammers = [
        (-46.0, 6.0, -8.0),
        (16.0, -6.0, 172.0),
        (-16.0, 86.0, -96.0),
        (36.0, -82.0, 108.0),
    ]
    rammer_scale = THUMBNAIL_SPRITE_SCALE * 1.15
    for tint, (x, y, degrees) in zip(PLAYER_TINTS, rammers):
        composite = tinted(rammer, tint)
        composite.alpha_composite(trim)
        place(base, composite, x, y, degrees, scale=rammer_scale)
    # Clashing bump starburst between blue and red near centre.
    place(base, spark, -15.0, 0.0, 18.0, scale=1.9)
    save_thumbnail(base, folder / "thumbnail.png")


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


# 3D Shooter

SHOOTER3D_HALF_X: Final[float] = 16.0  # minigames::shooter3d::config::ARENA_HALF_X
SHOOTER3D_HALF_Z: Final[float] = 12.0  # ARENA_HALF_Z
SHOOTER3D_WALL_HEIGHT: Final[float] = 4.0  # WALL_HEIGHT
SHOOTER3D_PLAYER_RADIUS: Final[float] = 0.4  # PLAYER_RADIUS
SHOOTER3D_PLAYER_HEIGHT: Final[float] = 1.8  # PLAYER_HEIGHT

Vec3: TypeAlias = tuple[float, float, float]


@dataclass(frozen=True)
class Shooter3dSolid:
    """A box, or a ramp filling it. Keep in step with minigames::shooter3d::arena's Block and Ramp."""

    kind: str  # "cover", "platform", or a ramp's RampDirection: "PosX", "NegX", "PosZ", "NegZ"
    low: Vec3
    high: Vec3

    def faces(self) -> list[tuple[Vec3, list[Vec3]]]:
        """Which way each side looks (roughly, for the slope), and its corners in order."""
        (x0, y0, z0), (x1, y1, z1) = self.low, self.high
        # The top's height over each corner of the floor plan.
        tops = {(x, z): y1 for x in (x0, x1) for z in (z0, z1)}
        for x, z in tops:
            if (self.kind, x) in (("PosX", x0), ("NegX", x1)) or (self.kind, z) in (("PosZ", z0), ("NegZ", z1)):
                tops[x, z] = y0
        faces = [((0.0, 1.0, 0.0), [(x, tops[x, z], z) for x, z in ((x0, z0), (x1, z0), (x1, z1), (x0, z1))])]
        for normal, a, b in (
            ((-1.0, 0.0, 0.0), (x0, z0), (x0, z1)),
            ((1.0, 0.0, 0.0), (x1, z0), (x1, z1)),
            ((0.0, 0.0, -1.0), (x0, z0), (x1, z0)),
            ((0.0, 0.0, 1.0), (x0, z1), (x1, z1)),
        ):
            corners = [(a[0], y0, a[1]), (b[0], y0, b[1])]
            corners += [(x, tops[x, z], z) for x, z in (b, a) if tops[x, z] > y0]
            if len(corners) > 2:
                faces.append((normal, corners))
        return faces


def shooter3d_block(
    kind: str, x: float, z: float, width: float, depth: float, bottom: float, top: float
) -> Shooter3dSolid:
    return Shooter3dSolid(kind, (x - width / 2, bottom, z - depth / 2), (x + width / 2, top, z + depth / 2))


def shooter3d_cover(x: float, z: float, width: float, depth: float, height: float) -> Shooter3dSolid:
    return shooter3d_block("cover", x, z, width, depth, 0.0, height)


def shooter3d_platform(x: float, z: float, width: float, depth: float, height: float) -> Shooter3dSolid:
    return shooter3d_block("platform", x, z, width, depth, 0.0, height)


@dataclass(frozen=True)
class Shooter3dPalette:
    """An arena's colours in its thumbnail: about how its ArenaLook comes out in the game (see
    minigames::shooter3d::visuals::scenery). Tops are drawn in these, sides darker."""

    sky: RGBA
    floor: RGBA
    wall: RGBA
    cover: RGBA
    platform: RGBA
    ramp: RGBA


@dataclass(frozen=True)
class Shooter3dArena:
    """Keep in step with minigames::shooter3d::arena::ArenaLayout."""

    name: str  # its thumbnail is assets/minigames/shooter3d/<name>_thumbnail.png
    palette: Shooter3dPalette
    solids: list[Shooter3dSolid]
    spawns: list[Vec3]  # the first four


# OUTER_SPAWNS, the first four.
SHOOTER3D_OUTER_SPAWNS: Final[list[Vec3]] = [
    (-14.0, 0.0, -10.0),
    (14.0, 0.0, 10.0),
    (14.0, 0.0, -10.0),
    (-14.0, 0.0, 10.0),
]

SHOOTER3D_ARENAS: Final[list[Shooter3dArena]] = [
    Shooter3dArena(
        name="courtyard",
        palette=Shooter3dPalette(
            sky=(130, 172, 224, 255),
            floor=(206, 207, 202, 255),
            wall=(125, 140, 156, 255),
            cover=(206, 138, 82, 255),
            platform=(96, 160, 132, 255),
            ramp=(126, 188, 156, 255),
        ),
        solids=[
            shooter3d_platform(-12.0, 0.0, 4.0, 8.0, 2.0),
            shooter3d_platform(12.0, 0.0, 4.0, 8.0, 2.0),
            shooter3d_cover(0.0, 0.0, 3.0, 5.0, 2.2),
            shooter3d_cover(-5.5, -7.5, 3.0, 2.0, 1.8),
            shooter3d_cover(5.5, -7.5, 3.0, 2.0, 1.8),
            shooter3d_cover(-5.5, 7.5, 3.0, 2.0, 1.8),
            shooter3d_cover(5.5, 7.5, 3.0, 2.0, 1.8),
            Shooter3dSolid("NegX", (-10.0, 0.0, -2.0), (-5.5, 2.0, 2.0)),
            Shooter3dSolid("PosX", (5.5, 0.0, -2.0), (10.0, 2.0, 2.0)),
        ],
        spawns=[(-13.0, 0.0, -9.0), (13.0, 0.0, 9.0), (13.0, 0.0, -9.0), (-13.0, 0.0, 9.0)],
    ),
    Shooter3dArena(
        name="bridge",
        palette=Shooter3dPalette(
            sky=(226, 146, 122, 255),
            floor=(204, 152, 130, 255),
            wall=(130, 88, 104, 255),
            cover=(150, 88, 86, 255),
            platform=(112, 98, 140, 255),
            ramp=(142, 124, 166, 255),
        ),
        solids=[
            shooter3d_block("platform", 0.0, 0.0, 12.0, 3.0, 2.1, 2.4),
            shooter3d_cover(0.0, 0.0, 1.6, 3.0, 2.1),
            shooter3d_cover(0.0, -6.0, 5.0, 1.0, 1.2),
            shooter3d_cover(0.0, 6.0, 5.0, 1.0, 1.2),
            shooter3d_cover(-9.5, -5.5, 4.0, 1.0, 2.2),
            shooter3d_cover(9.5, -5.5, 4.0, 1.0, 2.2),
            shooter3d_cover(-9.5, 5.5, 4.0, 1.0, 2.2),
            shooter3d_cover(9.5, 5.5, 4.0, 1.0, 2.2),
            shooter3d_cover(-5.0, -9.0, 1.0, 3.0, 2.2),
            shooter3d_cover(5.0, -9.0, 1.0, 3.0, 2.2),
            shooter3d_cover(-5.0, 9.0, 1.0, 3.0, 2.2),
            shooter3d_cover(5.0, 9.0, 1.0, 3.0, 2.2),
            Shooter3dSolid("PosX", (-12.0, 0.0, -1.5), (-6.0, 2.4, 1.5)),
            Shooter3dSolid("NegX", (6.0, 0.0, -1.5), (12.0, 2.4, 1.5)),
        ],
        spawns=SHOOTER3D_OUTER_SPAWNS,
    ),
    Shooter3dArena(
        name="pillars",
        palette=Shooter3dPalette(
            sky=(56, 54, 124, 255),
            floor=(104, 116, 160, 255),
            wall=(68, 70, 118, 255),
            cover=(80, 95, 128, 255),
            platform=(104, 92, 160, 255),
            ramp=(128, 116, 182, 255),
        ),
        solids=[
            shooter3d_platform(0.0, 0.0, 4.0, 4.0, 1.2),
            *(
                shooter3d_cover(x, z, 1.6, 1.6, SHOOTER3D_WALL_HEIGHT)
                for z, row in (
                    (-8.0, (-8.0, 0.0, 8.0)),
                    (-4.0, (-12.0, -4.0, 4.0, 12.0)),
                    (0.0, (-8.0, 8.0)),
                    (4.0, (-12.0, -4.0, 4.0, 12.0)),
                    (8.0, (-8.0, 0.0, 8.0)),
                )
                for x in row
            ),
        ],
        spawns=SHOOTER3D_OUTER_SPAWNS,
    ),
    Shooter3dArena(
        name="pyramid",
        palette=Shooter3dPalette(
            sky=(212, 196, 186, 255),
            floor=(226, 188, 126, 255),
            wall=(182, 128, 82, 255),
            cover=(104, 140, 114, 255),
            platform=(212, 160, 100, 255),
            ramp=(228, 184, 124, 255),
        ),
        solids=[
            shooter3d_platform(0.0, 0.0, 14.0, 10.0, 1.2),
            shooter3d_block("platform", 0.0, 0.0, 6.0, 4.0, 1.2, 2.4),
            shooter3d_block("cover", -5.5, 3.5, 2.0, 1.0, 1.2, 2.4),
            shooter3d_block("cover", 5.5, -3.5, 2.0, 1.0, 1.2, 2.4),
            shooter3d_cover(-11.0, -7.0, 2.5, 2.5, 1.9),
            shooter3d_cover(11.0, -7.0, 2.5, 2.5, 1.9),
            shooter3d_cover(-11.0, 7.0, 2.5, 2.5, 1.9),
            shooter3d_cover(11.0, 7.0, 2.5, 2.5, 1.9),
            shooter3d_cover(-11.5, 0.0, 1.0, 4.0, 2.2),
            shooter3d_cover(11.5, 0.0, 1.0, 4.0, 2.2),
            Shooter3dSolid("PosZ", (-6.0, 0.0, -9.0), (-3.0, 1.2, -5.0)),
            Shooter3dSolid("NegZ", (3.0, 0.0, 5.0), (6.0, 1.2, 9.0)),
            Shooter3dSolid("PosX", (-6.0, 1.2, -1.0), (-3.0, 2.4, 1.0)),
            Shooter3dSolid("NegX", (3.0, 1.2, -1.0), (6.0, 2.4, 1.0)),
        ],
        spawns=SHOOTER3D_OUTER_SPAWNS,
    ),
]

SHOOTER3D_VISOR: Final[RGBA] = (36, 42, 54, 255)

# Where the thumbnails are seen from, and the point in the middle of the picture (metres).
SHOOTER3D_EYE: Final[Vec3] = (-13.0, 40.0, 42.0)
SHOOTER3D_LOOK_AT: Final[Vec3] = (0.2, 0.0, 0.4)
SHOOTER3D_ZOOM: Final[float] = 1010.0


def project(point: Vec3, eye: Vec3, look_at: Vec3, zoom: float) -> tuple[float, float, float]:
    """Where `point` is in a picture of a 3D arena (in world units), and how big a metre is there,
    seen from `eye` with `look_at` in the middle."""

    def dot(a: Vec3, b: Vec3) -> float:
        return sum(p * q for p, q in zip(a, b))

    forward = tuple(at - start for at, start in zip(look_at, eye))
    forward = tuple(part / math.hypot(*forward) for part in forward)
    right = (-forward[2], 0.0, forward[0])
    right = tuple(part / math.hypot(*right) for part in right)
    up = (
        right[1] * forward[2] - right[2] * forward[1],
        right[2] * forward[0] - right[0] * forward[2],
        right[0] * forward[1] - right[1] * forward[0],
    )
    away = tuple(at - start for at, start in zip(point, eye))
    scale = zoom / dot(away, forward)
    return dot(away, right) * scale, dot(away, up) * scale, scale


def shooter3d_project(point: Vec3) -> tuple[float, float, float]:
    return project(point, SHOOTER3D_EYE, SHOOTER3D_LOOK_AT, SHOOTER3D_ZOOM)


def shooter3d_back_to_front(solids: list[Shooter3dSolid]) -> list[Shooter3dSolid]:
    """The order to draw `solids` in, so that nearer ones cover those behind them. None overlap, so
    for any two there's a flat plane between them: the one on the eye's side of it is in front."""

    def hides(front: Shooter3dSolid, back: Shooter3dSolid) -> bool:
        return any(
            (front.low[axis] >= back.high[axis] and eye > back.high[axis])
            or (front.high[axis] <= back.low[axis] and eye < back.low[axis])
            for axis, eye in enumerate(SHOOTER3D_EYE)
        )

    left, ordered = list(solids), []
    while left:
        # Next, one that hides none of the rest, or that is hidden by the same ones it hides (then
        # they're beside each other).
        furthest = next(
            solid
            for solid in left
            if all(other is solid or not hides(solid, other) or hides(other, solid) for other in left)
        )
        left.remove(furthest)
        ordered.append(furthest)
    return ordered


def shaded(color: RGBA, shade: float) -> RGBA:
    red, green, blue, alpha = color
    return round(red * shade), round(green * shade), round(blue * shade), alpha


def draw_shooter3d_solid(canvas: Canvas, solid: Shooter3dSolid, palette: Shooter3dPalette) -> None:
    top = {"cover": palette.cover, "platform": palette.platform}.get(solid.kind, palette.ramp)
    for normal, corners in solid.faces():
        # Skip the sides that look away. The top always shows from up there.
        seen = sum(n * (eye - at) for n, eye, at in zip(normal, SHOOTER3D_EYE, corners[0])) > 0
        if not seen and normal[1] == 0.0:
            continue
        shade = 1.0 if normal[1] else (0.84 if normal[2] else 0.7)
        canvas.polygon([shooter3d_project(corner)[:2] for corner in corners], shaded(top, shade), OUTLINE, 1.4)


def draw_shooter3d_player(canvas: Canvas, feet: Vec3, tint: tuple[float, float, float]) -> None:
    """A capsule with a visor, twice life size so it shows in a thumbnail."""
    x, y, scale = shooter3d_project(feet)
    half, height = SHOOTER3D_PLAYER_RADIUS * 2.0 * scale, SHOOTER3D_PLAYER_HEIGHT * 1.6 * scale
    fill = (*(round(255 * part) for part in tint), 255)
    canvas.rect(x - half, y, x + half, y + height, fill, radius=half * 0.98, outline=OUTLINE, width=1.6)
    # Everyone looks in, so the ones at the back face us.
    if feet[2] < 0.0:
        canvas.rect(
            x - half * 0.62, y + height * 0.62, x + half * 0.62, y + height * 0.8, SHOOTER3D_VISOR, radius=half * 0.25
        )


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


def draw_shooter3d_thumbnails() -> None:
    """Each arena from up in the air, over its near wall. Four players, at their spawns."""
    folder = ASSETS / "shooter3d"
    folder.mkdir(parents=True, exist_ok=True)
    hx, hz, wall = SHOOTER3D_HALF_X, SHOOTER3D_HALF_Z, SHOOTER3D_WALL_HEIGHT
    for arena in SHOOTER3D_ARENAS:
        palette = arena.palette
        canvas = Canvas(VIEW_W, VIEW_H, palette.sky, supersample=2)

        def flat(points: list[Vec3], fill: RGBA) -> None:
            canvas.polygon([shooter3d_project(point)[:2] for point in points], fill, OUTLINE, 1.8)

        flat([(-hx, 0.0, -hz), (hx, 0.0, -hz), (hx, 0.0, hz), (-hx, 0.0, hz)], palette.floor)
        lines = [((x, 0.0, -hz), (x, 0.0, hz)) for x in range(-12, 16, 4)]
        lines += [((-hx, 0.0, z), (hx, 0.0, z)) for z in range(-8, 12, 4)]
        for start, end in lines:
            line = shaded(palette.floor, 0.9)
            canvas.line(*shooter3d_project(start)[:2], *shooter3d_project(end)[:2], line, 1.2)
        # The walls at the back. The near ones would be in the way.
        flat([(-hx, 0.0, -hz), (hx, 0.0, -hz), (hx, wall, -hz), (-hx, wall, -hz)], palette.wall)
        flat([(hx, 0.0, -hz), (hx, 0.0, hz), (hx, wall, hz), (hx, wall, -hz)], shaded(palette.wall, 0.82))

        # Players take their turn among the solids, as boxes just big enough to stand in.
        players = {}
        for feet, tint in zip(arena.spawns, PLAYER_TINTS):
            room = shooter3d_block("player", feet[0], feet[2], 0.8, 0.8, feet[1], feet[1] + 1.8)
            players[room] = (feet, tint)
        for solid in shooter3d_back_to_front([*arena.solids, *players]):
            if solid in players:
                draw_shooter3d_player(canvas, *players[solid])
            else:
                draw_shooter3d_solid(canvas, solid, palette)
        save_thumbnail(canvas.image, folder / f"{arena.name}_thumbnail.png")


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


def draw_avatar(name: str, body: "Callable[[Canvas], None]", face: "Callable[[Canvas], None]") -> None:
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


def draw_leaf() -> None:
    """A stylized flat-vector leaf drawn white so the menu tints it in twilight foliage shades."""
    size = 16.0
    canvas = Canvas(size, size)
    # Tapered leaf silhouette made from a smooth polygon, pointing right (+x).
    outline: list[tuple[float, float]] = []
    steps = 24
    for i in range(steps + 1):
        t = i / steps
        x = -6.5 + 13.0 * t
        width = 3.8 * math.sin(math.pi * t) * (1.0 - 0.15 * t)
        outline.append((x, width))
    for i in range(steps, -1, -1):
        t = i / steps
        x = -6.5 + 13.0 * t
        width = 3.8 * math.sin(math.pi * t) * (1.0 - 0.15 * t)
        outline.append((x, -width))
    canvas.draw.polygon(list(starmap(canvas.point, outline)), fill=WHITE)
    # Subtle centre vein.
    canvas.line(-6.0, 0.0, 5.2, 0.0, LIGHT, 0.55)
    MENU_ASSETS.mkdir(parents=True, exist_ok=True)
    canvas.save(MENU_ASSETS / "leaf.png")


def draw_frond() -> None:
    """A stylized leafy branch silhouette for the menu corners, drawn white so the game tints
    and sways it gently in the breeze."""
    canvas = Canvas(64.0, 36.0)
    # Curved stem entering from the left edge (-32, 6) arching down-right.
    stem = [(-32.0, 6.0), (-18.0, 4.0), (-4.0, 0.5), (12.0, -4.5), (26.0, -9.5)]
    for (x0, y0), (x1, y1) in zip(stem, stem[1:]):
        canvas.line(x0, y0, x1, y1, WHITE, 1.8)
    # Paired leaves along the branch, getting smaller toward the tip.
    leaves = [
        (-24.0, 5.0, 0.55, 8.5),
        (-22.0, 4.5, -0.75, 7.8),
        (-13.0, 3.0, 0.42, 8.2),
        (-12.0, 2.5, -0.82, 7.6),
        (-2.0, 0.0, 0.32, 7.5),
        (-1.0, -0.5, -0.88, 7.0),
        (9.0, -3.5, 0.22, 6.6),
        (10.0, -4.0, -0.92, 6.2),
        (19.0, -7.0, 0.12, 5.4),
        (20.0, -7.5, -0.95, 5.0),
        (26.5, -9.8, -0.35, 5.2),
    ]
    for lx, ly, angle, length in leaves:
        cos_a, sin_a = math.cos(angle), math.sin(angle)
        pts: list[tuple[float, float]] = []
        steps = 12
        for side in (1.0, -1.0):
            rng = range(steps + 1) if side > 0 else range(steps, -1, -1)
            for i in rng:
                t = i / steps
                local_x = t * length
                local_y = side * (length * 0.34) * math.sin(math.pi * t)
                px = lx + local_x * cos_a - local_y * sin_a
                py = ly + local_x * sin_a + local_y * cos_a
                pts.append(canvas.point(px, py))
        canvas.draw.polygon(pts, fill=WHITE)
    MENU_ASSETS.mkdir(parents=True, exist_ok=True)
    canvas.save(MENU_ASSETS / "frond.png")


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
CURVE_LEFT: Final[float] = -304.0
CURVE_RIGHT: Final[float] = 304.0
CURVE_BOTTOM: Final[float] = -168.0
CURVE_TOP: Final[float] = 148.0
CURVE_POWERUP_RADIUS: Final[float] = 9.0

CURVE_OUTER_BG: Final[RGBA] = (14, 16, 26, 255)
CURVE_HEADER_BG: Final[RGBA] = (18, 22, 36, 255)
CURVE_ARENA_BG: Final[RGBA] = (20, 23, 36, 255)
CURVE_GRID_MINOR: Final[RGBA] = (28, 33, 52, 255)
CURVE_GRID_MAJOR: Final[RGBA] = (35, 42, 66, 255)
CURVE_BORDER_GLOW: Final[RGBA] = (84, 152, 224, 96)
CURVE_BORDER: Final[RGBA] = (138, 204, 248, 255)


def draw_curvefever_backdrop() -> None:
    """Dark synth-arcade arena with subtle grid, glowing playfield frame, and clean top HUD strip."""
    canvas = Canvas(VIEW_W, VIEW_H, CURVE_OUTER_BG, supersample=2)
    half_w, half_h = VIEW_W / 2.0, VIEW_H / 2.0

    # Dedicated top header strip for round & score pills (above CURVE_TOP).
    canvas.rect(-half_w, CURVE_TOP + 3.0, half_w, half_h, CURVE_HEADER_BG)
    canvas.line(-half_w, CURVE_TOP + 3.0, half_w, CURVE_TOP + 3.0, CURVE_GRID_MAJOR, 1.0)

    # Playfield interior + subtle geometric grid.
    canvas.rect(CURVE_LEFT, CURVE_BOTTOM, CURVE_RIGHT, CURVE_TOP, CURVE_ARENA_BG)
    cx = (CURVE_LEFT + CURVE_RIGHT) * 0.5
    cy = (CURVE_BOTTOM + CURVE_TOP) * 0.5
    step = 24.0
    x = cx
    idx = 0
    while x <= CURVE_RIGHT - 1.0:
        color = CURVE_GRID_MAJOR if idx % 2 == 0 else CURVE_GRID_MINOR
        canvas.line(x, CURVE_BOTTOM, x, CURVE_TOP, color, 0.7)
        if idx > 0:
            canvas.line(2.0 * cx - x, CURVE_BOTTOM, 2.0 * cx - x, CURVE_TOP, color, 0.7)
        x += step
        idx += 1
    y = cy
    idx = 0
    while y <= CURVE_TOP - 1.0:
        color = CURVE_GRID_MAJOR if idx % 2 == 0 else CURVE_GRID_MINOR
        canvas.line(CURVE_LEFT, y, CURVE_RIGHT, y, color, 0.7)
        if idx > 0:
            canvas.line(CURVE_LEFT, 2.0 * cy - y, CURVE_RIGHT, 2.0 * cy - y, color, 0.7)
        y += step
        idx += 1

    # Subtle centre reticle ring.
    canvas.ellipse(cx - 28.0, cy - 28.0, cx + 28.0, cy + 28.0, None, CURVE_GRID_MAJOR, 1.0)

    # Crisp neon wall border (outer soft glow + bright solid wall line).
    canvas.rect(
        CURVE_LEFT - 1.5,
        CURVE_BOTTOM - 1.5,
        CURVE_RIGHT + 1.5,
        CURVE_TOP + 1.5,
        None,
        radius=3.5,
        outline=CURVE_BORDER_GLOW,
        width=4.5,
    )
    canvas.rect(
        CURVE_LEFT,
        CURVE_BOTTOM,
        CURVE_RIGHT,
        CURVE_TOP,
        None,
        radius=2.5,
        outline=CURVE_BORDER,
        width=1.8,
    )

    (ASSETS / "curvefever").mkdir(parents=True, exist_ok=True)
    canvas.save(ASSETS / "curvefever/backdrop.png")


def draw_curvefever_sprites() -> None:
    """Curve head, directional aim chevron, crash starburst, and 7 color-coded power-up orbs."""
    folder = ASSETS / "curvefever"
    folder.mkdir(parents=True, exist_ok=True)

    # Curve head (white for player tinting, with subtle highlight core).
    head = Canvas(8.0, 8.0)
    head.ellipse(-3.3, -3.3, 3.3, 3.3, WHITE, OUTLINE, 0.65)
    head.ellipse(-1.4, -0.6, 1.4, 2.2, (255, 255, 255, 255), None, 0.0)
    head.save(folder / "head.png")

    # Directional aim chevron pointing right (+x).
    arrow = Canvas(12.0, 10.0)
    arrow.polygon(
        [(5.0, 0.0), (-3.8, 4.0), (-1.4, 0.0), (-3.8, -4.0)],
        WHITE,
        OUTLINE,
        0.8,
    )
    arrow.save(folder / "aim_arrow.png")

    # Crash starburst (white for player tinting).
    burst = Canvas(22.0, 22.0)
    burst.ellipse(-9.4, -9.4, 9.4, 9.4, None, (255, 255, 255, 210), 1.4)
    pts: list[tuple[float, float]] = []
    for i in range(16):
        ang = math.pi * i / 8.0
        r = 8.4 if i % 2 == 0 else 3.6
        pts.append((math.cos(ang) * r, math.sin(ang) * r))
    burst.polygon(pts, WHITE)
    burst.save(folder / "crash_burst.png")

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


def draw_curvefever_thumbnail() -> None:
    """Needs curvefever/backdrop.png, powerup_speed.png, powerup_ghost.png and powerup_clear.png.
    Four glowing player curves weaving across the neon arena with crisp gaps and power-ups."""
    folder = ASSETS / "curvefever"
    canvas = Canvas(VIEW_W, VIEW_H, CURVE_OUTER_BG, supersample=2)
    base_img = Image.open(folder / "backdrop.png").convert("RGBA")
    canvas.image.alpha_composite(
        base_img.resize(canvas.image.size, Image.Resampling.LANCZOS),
    )

    # Four vibrant player curves with realistic smooth arcs and classic gaps.
    curves: list[tuple[RGBA, list[list[tuple[float, float]]]]] = [
        # Blue sweeping left-to-centre spiral
        (
            (89, 166, 255, 255),
            [
                [(-245.0, -70.0), (-195.0, -30.0), (-150.0, 35.0), (-110.0, 82.0), (-45.0, 96.0)],
                [(15.0, 92.0), (65.0, 68.0), (88.0, 18.0), (62.0, -32.0), (8.0, -45.0)],
            ],
        ),
        # Red sweeping top-right to bottom-centre
        (
            (255, 102, 102, 255),
            [
                [(235.0, 95.0), (185.0, 105.0), (138.0, 74.0), (125.0, 22.0), (156.0, -28.0)],
                [(192.0, -70.0), (170.0, -116.0), (108.0, -124.0), (54.0, -96.0)],
            ],
        ),
        # Green curving bottom-left
        (
            (115, 230, 115, 255),
            [
                [(-185.0, -135.0), (-120.0, -122.0), (-78.0, -82.0), (-92.0, -24.0), (-145.0, -6.0)],
                [(-195.0, 20.0), (-215.0, 72.0), (-180.0, 112.0)],
            ],
        ),
        # Yellow weaving across the right side
        (
            (255, 217, 77, 255),
            [
                [(250.0, -110.0), (255.0, -42.0), (225.0, 18.0), (242.0, 72.0)],
            ],
        ),
    ]

    for color, strokes in curves:
        glow = (color[0], color[1], color[2], 78)
        for stroke in strokes:
            # Smoothly subdivide polylines via Chaikin smoothing for silky curves.
            pts = stroke
            for _ in range(3):
                refined = [pts[0]]
                for a, b in zip(pts, pts[1:]):
                    refined.append((0.75 * a[0] + 0.25 * b[0], 0.75 * a[1] + 0.25 * b[1]))
                    refined.append((0.25 * a[0] + 0.75 * b[0], 0.25 * a[1] + 0.75 * b[1]))
                refined.append(pts[-1])
                pts = refined
            for a, b in zip(pts, pts[1:]):
                canvas.line(a[0], a[1], b[0], b[1], glow, 11.5)
            for a, b in zip(pts, pts[1:]):
                canvas.line(a[0], a[1], b[0], b[1], color, 6.2)
            # Round end caps
            for x, y in (pts[0], pts[-1]):
                canvas.ellipse(x - 3.1, y - 3.1, x + 3.1, y + 3.1, color, None, 0.0)
        # Bright glowing head at the tip of the final stroke.
        hx, hy = strokes[-1][-1]
        canvas.ellipse(hx - 6.0, hy - 6.0, hx + 6.0, hy + 6.0, color, WHITE, 1.4)

    img = supersampled(canvas)
    for name, px, py in (
        ("powerup_speed.png", -26.0, 22.0),
        ("powerup_ghost.png", 174.0, 12.0),
        ("powerup_clear.png", -124.0, -68.0),
    ):
        icon = Image.open(folder / name).convert("RGBA")
        place(img, icon, px, py, 0.0, scale=1.9)
    save_thumbnail(img, folder / "thumbnail.png")


# Dodge

DODGE_ARENA_RADIUS: Final[float] = 8.0  # minigames::dodge::config::ARENA_RADIUS
DODGE_HUB_RADIUS: Final[float] = 1.2  # HUB_RADIUS
DODGE_HUB_HEIGHT: Final[float] = 2.0  # HUB_HEIGHT
DODGE_LASER_HEIGHT: Final[float] = 0.45  # LASER_HEIGHT
DODGE_CANNON_RING: Final[float] = 9.6  # CANNON_RING
DODGE_BLAST_RADIUS: Final[float] = 1.7  # BLAST_RADIUS

# Keep the colours in step with minigames::dodge::visuals.
DODGE_BACKDROP: Final[RGBA] = (30, 30, 54, 255)
DODGE_FLOOR: Final[RGBA] = (108, 122, 164, 255)
DODGE_FLOOR_LINE: Final[RGBA] = (130, 146, 190, 255)
DODGE_SIDE: Final[RGBA] = (58, 64, 98, 255)
DODGE_RIM: Final[RGBA] = (242, 199, 97, 255)
DODGE_HUB: Final[RGBA] = (74, 80, 116, 255)
DODGE_IRON: Final[RGBA] = (84, 90, 116, 255)
DODGE_LASER: Final[RGBA] = (255, 48, 84, 255)
DODGE_LASER_CORE: Final[RGBA] = (255, 226, 230, 255)
DODGE_LANE: Final[RGBA] = (170, 136, 116, 255)
DODGE_BALL: Final[RGBA] = (250, 136, 44, 255)
DODGE_BLAST_MARK: Final[RGBA] = (255, 84, 46, 255)
DODGE_BLAST_FILL: Final[RGBA] = (164, 108, 128, 255)
DODGE_BOMB: Final[RGBA] = (44, 44, 60, 255)
DODGE_FUSE: Final[RGBA] = (255, 208, 80, 255)

# Lower and closer than the game's own camera, so the thumbnail shows who's in the air.
DODGE_EYE: Final[Vec3] = (0.0, 12.5, 17.0)
DODGE_LOOK_AT: Final[Vec3] = (0.0, 0.0, 0.7)
DODGE_ZOOM: Final[float] = 625.0


def dodge_project(point: Vec3) -> tuple[float, float, float]:
    return project(point, DODGE_EYE, DODGE_LOOK_AT, DODGE_ZOOM)


def dodge_circle(x: float, z: float, radius: float, height: float = 0.0) -> list[tuple[float, float]]:
    """The outline of a circle lying at `height` over the floor, in the picture."""
    turns = (2.0 * math.pi * step / 72 for step in range(72))
    return [dodge_project((x + radius * math.cos(a), height, z + radius * math.sin(a)))[:2] for a in turns]


def draw_dodge_player(canvas: Canvas, feet: Vec3, tint: tuple[float, float, float], visor: float) -> None:
    """A capsule, bigger than life so it shows, over its shadow. Its visor is `visor` of its half
    width off its middle."""
    canvas.polygon(dodge_circle(feet[0], feet[2], 0.62), (*(round(part * 0.6) for part in DODGE_FLOOR[:3]), 255))
    x, y, scale = dodge_project(feet)
    half, height = 0.62 * scale, 1.95 * scale
    fill = (*(round(255 * part) for part in tint), 255)
    canvas.rect(x - half, y, x + half, y + height, fill, radius=half * 0.98, outline=OUTLINE, width=1.8)
    at, wide = x + visor * half, half * 0.55
    canvas.rect(at - wide, y + height * 0.60, at + wide, y + height * 0.77, SHOOTER3D_VISOR, radius=half * 0.2)


def draw_dodge_thumbnail() -> None:
    """Four players among a laser, a cannonball and a falling bomb, one of them in mid-jump."""
    canvas = Canvas(VIEW_W, VIEW_H, DODGE_BACKDROP, supersample=2)

    def on_floor(angle: float, distance: float, height: float = 0.0) -> Vec3:
        return distance * math.cos(angle), height, distance * math.sin(angle)

    def ball(at: Vec3, radius: float, fill: RGBA) -> None:
        x, y, scale = dodge_project(at)
        half = radius * scale
        canvas.ellipse(x - half, y - half, x + half, y + half, fill, OUTLINE, 1.8)

    # Cannons round the back and the sides.
    for index in (4, 5, 6, 7):
        angle = 2.0 * math.pi * (index + 0.5) / 8
        ball(on_floor(angle, DODGE_CANNON_RING, 0.4), 0.95, DODGE_IRON)
        ball(on_floor(angle, DODGE_CANNON_RING - 0.7, 0.5), 0.6, DODGE_BALL)
        ball(on_floor(angle, DODGE_CANNON_RING - 0.75, 0.5), 0.42, DODGE_BOMB)

    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_ARENA_RADIUS + 0.25, -0.9), DODGE_SIDE, OUTLINE, 1.8)
    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_ARENA_RADIUS + 0.25), DODGE_RIM, OUTLINE, 1.8)
    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_ARENA_RADIUS), DODGE_FLOOR)
    for radius in (5.6, 3.2):
        canvas.polygon(dodge_circle(0.0, 0.0, radius + 0.05), DODGE_FLOOR_LINE)
        canvas.polygon(dodge_circle(0.0, 0.0, radius - 0.05), DODGE_FLOOR)

    # A cannonball halfway along its lane, across the back.
    lane = (-7.2, -3.3), (7.2, -3.3)
    corners = [(lane[0][0], -3.8), (lane[1][0], -3.8), (lane[1][0], -2.8), (lane[0][0], -2.8)]
    canvas.polygon([dodge_project((x, 0.0, z))[:2] for x, z in corners], DODGE_LANE)

    # Where the bomb will land.
    canvas.polygon(dodge_circle(-4.2, 2.6, DODGE_BLAST_RADIUS), DODGE_BLAST_MARK)
    canvas.polygon(dodge_circle(-4.2, 2.6, DODGE_BLAST_RADIUS - 0.14), DODGE_BLAST_FILL)

    ball((-1.4, 0.5, -3.3), 0.62, DODGE_BALL)
    draw_dodge_player(canvas, (3.0, 0.0, -5.2), PLAYER_TINTS[3], -0.5)

    # The hub, and the laser reaching out from it.
    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_HUB_RADIUS), DODGE_HUB, OUTLINE, 1.8)
    left, bottom = dodge_project((-DODGE_HUB_RADIUS, 0.0, 0.0))[:2]
    right, top = dodge_project((DODGE_HUB_RADIUS, DODGE_HUB_HEIGHT, 0.0))[:2]
    canvas.rect(left, bottom, right, top, DODGE_HUB, outline=OUTLINE, width=1.8)
    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_HUB_RADIUS), DODGE_HUB)
    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_HUB_RADIUS, DODGE_HUB_HEIGHT), DODGE_RIM, OUTLINE, 1.8)
    canvas.polygon(dodge_circle(0.0, 0.0, DODGE_HUB_RADIUS * 0.8, DODGE_HUB_HEIGHT), DODGE_HUB)

    draw_dodge_player(canvas, (-6.3, 0.0, 0.9), PLAYER_TINTS[1], -0.4)
    beam = [on_floor(0.55, distance, DODGE_LASER_HEIGHT) for distance in (DODGE_HUB_RADIUS, DODGE_ARENA_RADIUS)]
    ends = [part for point in beam for part in dodge_project(point)[:2]]
    canvas.line(*ends, DODGE_LASER, 9.0)
    canvas.line(*ends, DODGE_LASER_CORE, 3.4)
    draw_dodge_player(canvas, (3.9, 1.25, 2.9), PLAYER_TINTS[0], 0.3)
    draw_dodge_player(canvas, (-0.6, 0.0, 5.3), PLAYER_TINTS[2], -0.3)

    ball((-4.2, 3.2, 2.6), 0.72, DODGE_BOMB)
    ball((-4.2, 4.05, 2.6), 0.2, DODGE_FUSE)
    save_thumbnail(canvas.image, ASSETS / "dodge" / "thumbnail.png")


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


def main() -> None:
    for track in TRACKS:
        draw_track(track)
    draw_car()
    draw_chevron()
    draw_boost_pad()
    draw_flame()
    draw_slipstream()
    draw_arena()
    draw_royale_arena()
    draw_paddle()
    draw_paddle_shapes()
    draw_wood_skin()
    draw_ball()
    draw_shootout_arenas()
    draw_gunner()
    draw_paint_ball()
    draw_paint_splat()
    draw_pickups()
    draw_buff_ring()
    draw_sumo_backdrop()
    draw_sumo_platform()
    draw_sumo_rammer()
    draw_sumo_danger_ring()
    draw_sumo_fx()
    draw_mimic_backdrop()
    draw_curvefever_backdrop()
    draw_curvefever_sprites()
    draw_heart()
    draw_shooter3d_tiles()
    draw_avatars()
    # After the art they're made from.
    draw_pong_thumbnail()
    draw_royale_thumbnail()
    draw_racing_thumbnails()
    draw_shootout_thumbnails()
    draw_sumo_thumbnail()
    draw_mimic_thumbnail()
    draw_curvefever_thumbnail()
    draw_shooter3d_thumbnails()
    draw_dodge_thumbnail()
    draw_gear()
    draw_leaf()
    draw_frond()
    draw_emotes()


if __name__ == "__main__":
    main()
