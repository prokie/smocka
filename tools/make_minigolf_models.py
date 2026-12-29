#!/usr/bin/env python3
"""Blender `.glb` builders for what stands on and around the Minigolf course
(`assets/minigames/minigolf/`):
  - `windmill.glb`, `windmill_sails.glb`: the mill straddling hole 3, and what turns in front of it
  - `castle_arch.glb`, `timber_arch.glb`: gates to putt through
  - `pine.glb`, `boulder.glb`, `lantern.glb`, `flower_bed.glb`: beside the course
  - `flagstick.glb`: lifted out of the cup when a ball comes close

Called from `tools/make_models.py` (`--game minigolf|all --minigolf-preview <path>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z` (away from the tee, for a prop that isn't turned)
  - Blender `+Z` = Bevy `+Y` (up)

Every model stands on `z = 0`. Balls roll through the arches and hit the sails, but the game doesn't
look at these models for that: see `crates/minigames/minigolf/src/course.rs`. So the openings and the
sails have to stay the size they are there.
"""

from __future__ import annotations

import math
import random
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix, Vector

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from make_tier1_models import (
    REPO_ROOT,
    clear_scene,
    export_selected,
    loft_profiles,
    make_box,
    make_cylinder,
    make_material,
    make_mesh_object,
    make_ring_torus,
    make_sphere,
)
from make_tier2_models import _place, _render_studio, _star_cone, srgb
from make_wizard_models import join, lerp, make_patch

MINIGOLF_DIR = REPO_ROOT / "assets" / "minigames" / "minigolf"
TAU = 2.0 * math.pi

Palette = dict[str, bpy.types.Material]
Objects = list[bpy.types.Object]
Point = tuple[float, float, float]


def build_palette() -> Palette:
    def matt(name: str, color: Point, roughness: float = 0.82) -> bpy.types.Material:
        return make_material(name, srgb(*color), 0.0, roughness)

    return {
        "Plaster": matt("Plaster", (0.93, 0.88, 0.77), 0.88),
        "Timber": matt("Timber", (0.45, 0.29, 0.17)),
        "TimberLight": matt("TimberLight", (0.64, 0.44, 0.26)),
        "TimberDark": matt("TimberDark", (0.29, 0.18, 0.11)),
        "Stone": matt("Stone", (0.60, 0.58, 0.54), 0.90),
        "StoneLight": matt("StoneLight", (0.72, 0.70, 0.65), 0.90),
        "StoneDark": matt("StoneDark", (0.42, 0.41, 0.40), 0.92),
        "Shingle": matt("Shingle", (0.76, 0.22, 0.17), 0.74),
        "ShingleDark": matt("ShingleDark", (0.60, 0.15, 0.13), 0.78),
        "Slate": matt("Slate", (0.25, 0.38, 0.70), 0.66),
        "SlateDark": matt("SlateDark", (0.18, 0.28, 0.56), 0.70),
        "Canvas": matt("Canvas", (0.98, 0.72, 0.28), 0.86),
        "Dark": matt("Dark", (0.10, 0.08, 0.08), 0.95),
        "Iron": make_material("Iron", srgb(0.20, 0.20, 0.23), 0.55, 0.48),
        "Gold": make_material("Gold", (0.88, 0.62, 0.16, 1.0), 0.85, 0.28),
        "Red": matt("Red", (0.86, 0.17, 0.15), 0.70),
        "White": matt("White", (0.94, 0.94, 0.95), 0.45),
        "Bark": matt("Bark", (0.40, 0.26, 0.16), 0.92),
        "Needles": matt("Needles", (0.07, 0.34, 0.14), 0.95),
        "NeedlesLight": matt("NeedlesLight", (0.17, 0.52, 0.15), 0.95),
        "Moss": matt("Moss", (0.34, 0.55, 0.24), 0.95),
        "Leaf": matt("Leaf", (0.20, 0.50, 0.20), 0.85),
        "Soil": matt("Soil", (0.27, 0.18, 0.12), 0.96),
        "PetalRed": matt("PetalRed", (0.93, 0.22, 0.26), 0.70),
        "PetalYellow": matt("PetalYellow", (0.99, 0.80, 0.18), 0.70),
        "PetalPink": matt("PetalPink", (0.95, 0.48, 0.76), 0.70),
        "PetalWhite": matt("PetalWhite", (0.97, 0.96, 0.93), 0.70),
        "Lamplight": make_material(
            "Lamplight",
            srgb(1.0, 0.86, 0.50),
            0.0,
            0.3,
            emission=srgb(1.0, 0.80, 0.42),
            emission_strength=5.0,
        ),
        "Window": make_material(
            "Window",
            srgb(0.96, 0.76, 0.40),
            0.0,
            0.3,
            emission=srgb(1.0, 0.72, 0.32),
            emission_strength=0.9,
        ),
    }


def _between(name: str, a: Point, b: Point, width: float, depth: float, material: bpy.types.Material) -> bpy.types.Object:
    """A beam in the XZ plane from `a` to `b`, `width` across it and `depth` along Y."""
    along = Vector(b) - Vector(a)
    middle = (Vector(a) + Vector(b)) * 0.5
    turn = math.atan2(along.x, along.z)
    return make_box(name, (width, depth, along.length), tuple(middle), material, 0.012, (0.0, turn, 0.0))


def _arched_wall(
    name: str,
    half_width: float,
    spring: float,
    rise: float,
    top: float,
    y: tuple[float, float],
    material: bpy.types.Material,
    segs: int = 12,
) -> bpy.types.Object:
    """The wall over an arched opening, up to `top`. The arch starts `spring` up, and is `rise` high."""
    bm = bmesh.new()
    columns = []
    for i in range(segs + 1):
        a = math.pi * i / segs
        x, z = -math.cos(a) * half_width, spring + math.sin(a) * rise
        columns.append([bm.verts.new(p) for p in ((x, y[0], z), (x, y[1], z), (x, y[1], top), (x, y[0], top))])
    for a, b in zip(columns, columns[1:]):
        for i in range(4):
            k = (i + 1) % 4
            bm.faces.new((a[i], a[k], b[k], b[i]))
    bm.faces.new(columns[0])
    bm.faces.new(columns[-1])
    return make_mesh_object(name, bm, material)


def _voussoirs(
    half_width: float,
    spring: float,
    rise: float,
    size: float,
    y: tuple[float, float],
    count: int,
    materials: tuple[bpy.types.Material, bpy.types.Material],
) -> Objects:
    """The ring of stones round an arch, the one at the top bigger. They stand out by themselves, as
    they're wedges with gaps between them."""
    parts = []
    for i in range(count):
        a0, a1 = (math.pi * (i + 0.06) / count, math.pi * (i + 0.94) / count)
        key = i == count // 2
        out = size * (1.35 if key else 1.0)
        rim = []
        for a, r in ((a0, 0.0), (a1, 0.0), (a1, out), (a0, out)):
            rim.append((-math.cos(a) * (half_width + r), spring + math.sin(a) * (rise + r)))
        front, back = y
        if key:
            front, back = front - 0.015, back + 0.015
        bm = loft_profiles([[(x, front, z) for x, z in rim], [(x, back, z) for x, z in rim]])
        parts.append(make_mesh_object(f"Voussoir_{i}", bm, materials[0 if i % 2 == 0 else 1]))
    return parts


def _masonry(
    name: str,
    x: tuple[float, float],
    y: tuple[float, float],
    z: tuple[float, float],
    rows: int,
    pal: Palette,
    seed: int,
) -> Objects:
    """A pier of big rough stones round a darker core, so that the joints are dark."""
    rng = random.Random(seed)
    parts: Objects = [
        make_box(
            f"{name}Core",
            (x[1] - x[0] - 0.05, y[1] - y[0] - 0.05, z[1] - z[0]),
            ((x[0] + x[1]) / 2, (y[0] + y[1]) / 2, (z[0] + z[1]) / 2),
            pal["StoneDark"],
        )
    ]
    tall = (z[1] - z[0]) / rows
    for row in range(rows):
        split = lerp(*x, 0.62 if row % 2 == 0 else 0.38)
        for side, (a, b) in enumerate(((x[0], split), (split, x[1]))):
            swell = rng.uniform(-0.012, 0.010)
            material = pal["StoneLight"] if rng.random() < 0.35 else pal["Stone"]
            parts.append(
                make_box(
                    f"{name}Stone_{row}_{side}",
                    (b - a - 0.018, y[1] - y[0] + swell, tall - 0.018),
                    ((a + b) / 2, (y[0] + y[1]) / 2, z[0] + tall * (row + 0.5)),
                    material,
                    0.022,
                )
            )
    return parts


# ---------------------------------------------------------------------------
# Windmill (hole 3)
# ---------------------------------------------------------------------------

# The sails turn 0.23 to 0.37 in front of the middle of the mill (`HOLE_3_OBSTACLES`), so nothing may
# reach further forward than this.
MILL_FRONT = -0.205
MILL_BACK = 0.36
MILL_OPENING = 0.69
MILL_HALF_WIDTH = 1.375
SAIL_LENGTH = 1.02
SAIL_HALF_WIDTH = 0.14
SAIL_HALF_THICKNESS = 0.07


def _hip_roof(pal: Palette, base: float, height: float, half_x: float, half_y: float, middle: float) -> Objects:
    """Rows of shingles, each a little wider than the one above it, to a ridge along X."""
    parts: Objects = []
    rows, rng = 7, random.Random(5)

    def half(t: float) -> tuple[float, float]:
        # Flares out at the eaves.
        flare = 0.10 * (1.0 - t) ** 3
        return (lerp(half_x, half_x * 0.30, t) + flare, lerp(half_y, 0.05, t) + flare)

    for row in range(rows):
        low, high = row / rows, (row + 1) / rows
        (x0, y0), (x1, y1) = half(low), half(high)
        z0, z1 = base + height * low, base + height * high + 0.02
        for side in range(4):
            # The corners of this side of the row, going up it.
            a0, b0 = [(-x0, -y0), (x0, -y0), (x0, y0), (-x0, y0)][side], [(x0, -y0), (x0, y0), (-x0, y0), (-x0, -y0)][side]
            a1, b1 = [(-x1, -y1), (x1, -y1), (x1, y1), (-x1, y1)][side], [(x1, -y1), (x1, y1), (-x1, y1), (-x1, -y1)][side]
            out = Vector(((0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0))[side])
            wide = (Vector(b0) - Vector(a0)).length
            count = max(2, round(wide / 0.24))
            for i in range(count):
                s0, s1 = (i + 0.03) / count, (i + 0.97) / count
                drop = rng.uniform(0.0, 0.025)
                low_out = out * 0.028
                corners = []
                for depth in (0.0, 0.030):
                    push = out * depth
                    ring = []
                    for a, b, s, z, extra in (
                        (a0, b0, s0, z0 - drop, low_out),
                        (a0, b0, s1, z0 - drop, low_out),
                        (a1, b1, s1, z1, out * 0.0),
                        (a1, b1, s0, z1, out * 0.0),
                    ):
                        p = Vector(a).lerp(Vector(b), s) + push + extra
                        ring.append((p.x, p.y + middle, z))
                    corners.append(ring)
                material = pal["ShingleDark"] if rng.random() < 0.28 else pal["Shingle"]
                parts.append(make_mesh_object(f"Shingle_{row}_{side}_{i}", loft_profiles(corners), material))
    # What's behind the gaps, and the ceiling under the eaves.
    (x0, y0), (x1, y1) = half(0.0), half(1.0)
    under = [
        [(sx * x, sy * y + middle, z) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        for x, y, z in ((x0, y0, base), (x1, y1, base + height))
    ]
    parts.append(make_mesh_object("RoofCore", loft_profiles(under), pal["ShingleDark"]))
    parts.append(make_box("Ridge", (x1 * 2 + 0.10, 0.17, 0.09), (0.0, middle, base + height + 0.03), pal["TimberDark"], 0.02))
    return parts


def build_windmill(pal: Palette) -> Objects:
    """The mill: 2.75 m wide, with a 1.38 m opening through it. Its sails are a model of their own."""
    parts: Objects = []
    middle = (MILL_FRONT + MILL_BACK) / 2
    for side in (-1.0, 1.0):
        xs = sorted((side * MILL_OPENING, side * MILL_HALF_WIDTH))
        parts += _masonry(f"Pier_{side}", (xs[0], xs[1]), (MILL_FRONT + 0.012, MILL_BACK), (0.0, 0.64), 3, pal, 11 + int(side))
        parts += _masonry(f"Upper_{side}", (xs[0], xs[1]), (MILL_FRONT + 0.012, MILL_BACK), (0.64, 1.10), 2, pal, 21 + int(side))
    parts.append(_arched_wall("Arch", MILL_OPENING + 0.01, 0.62, 0.28, 1.10, (MILL_FRONT + 0.035, MILL_BACK - 0.02), pal["StoneDark"]))
    parts += _voussoirs(MILL_OPENING, 0.62, 0.28, 0.13, (MILL_FRONT + 0.015, MILL_BACK), 11, (pal["StoneLight"], pal["Stone"]))

    # The floor of the mill, on the stones.
    parts.append(make_box("Sill", (2.86, MILL_BACK - MILL_FRONT + 0.06, 0.11), (0.0, middle + 0.03, 1.155), pal["Timber"], 0.018))
    for i in range(9):
        parts.append(make_box(f"Joist_{i}", (0.085, 0.10, 0.085), (lerp(-1.28, 1.28, i / 8), MILL_BACK + 0.08, 1.06), pal["TimberDark"], 0.01))

    # Plastered walls leaning in, with a timber frame.
    bottom, top = 1.21, 2.62
    low, high = 1.30, 1.02
    front, back = MILL_FRONT + 0.045, MILL_BACK + 0.06
    walls = [
        [(-x, front, z), (x, front, z), (x, back - lean, z), (-x, back - lean, z)]
        for x, z, lean in ((low, bottom, 0.0), (high, top, 0.05))
    ]
    parts.append(make_mesh_object("Walls", loft_profiles(walls), pal["Plaster"]))

    def edge(z: float) -> float:
        return lerp(low, high, (z - bottom) / (top - bottom))

    for face, y in (("Front", front - 0.005), ("Back", back - 0.02)):
        for side in (-1.0, 1.0):
            parts.append(_between(f"{face}Post_{side}", (side * (low - 0.045), y, bottom), (side * (high - 0.045), y, top), 0.11, 0.065, pal["Timber"]))
            parts.append(_between(f"{face}Stud_{side}", (side * 0.36, y, bottom), (side * 0.36, y, top), 0.085, 0.055, pal["Timber"]))
            # Braces, up towards the middle and then back out.
            parts.append(_between(f"{face}Brace_{side}", (side * (edge(1.25) - 0.08), y, 1.25), (side * 0.40, y, 1.84), 0.075, 0.050, pal["Timber"]))
            parts.append(_between(f"{face}Strut_{side}", (side * 0.40, y, 1.98), (side * (edge(2.55) - 0.10), y, 2.55), 0.075, 0.050, pal["Timber"]))
        parts.append(make_box(f"{face}Rail", (edge(1.91) * 2 - 0.03, 0.060, 0.10), (0.0, y, 1.91), pal["Timber"], 0.012))
        parts.append(make_box(f"{face}Plate", (edge(2.57) * 2 + 0.03, 0.065, 0.11), (0.0, y, 2.565), pal["Timber"], 0.012))
        # A window high up, lit from inside.
        out = -1.0 if face == "Front" else 1.0
        parts.append(make_box(f"{face}Glass", (0.42, 0.045, 0.42), (0.0, y, 2.24), pal["Window"]))
        parts.append(make_box(f"{face}Mullion", (0.035, 0.070, 0.44), (0.0, y, 2.24), pal["TimberDark"]))
        parts.append(make_box(f"{face}Transom", (0.44, 0.070, 0.035), (0.0, y, 2.24), pal["TimberDark"]))
        for name, size, at in (
            ("SillBoard", (0.60, 0.085, 0.05), (0.0, y, 2.01)),
            ("Head", (0.56, 0.075, 0.055), (0.0, y, 2.47)),
            ("JambLeft", (0.05, 0.070, 0.46), (-0.235, y, 2.24)),
            ("JambRight", (0.05, 0.070, 0.46), (0.235, y, 2.24)),
        ):
            parts.append(make_box(f"{face}{name}", size, at, pal["TimberLight"], 0.008))
        if out > 0.0:
            # A flower box, on the side the sails don't sweep.
            parts.append(make_box("FlowerBox", (0.56, 0.13, 0.11), (0.0, y + 0.10, 1.965), pal["TimberDark"], 0.012))
            for i in range(7):
                x = lerp(-0.23, 0.23, i / 6)
                parts.append(make_sphere(f"BoxLeaf_{i}", (0.055, 0.055, 0.045), (x, y + 0.10, 2.03), pal["Leaf"], 1))
                petal = pal[("PetalRed", "PetalYellow", "PetalPink")[i % 3]]
                parts.append(make_sphere(f"BoxFlower_{i}", (0.036, 0.036, 0.032), (x, y + 0.115, 2.085), petal, 1))
    for side in (-1.0, 1.0):
        # Little round windows in the gable ends.
        x = side * (edge(2.05) + 0.004)
        parts.append(make_cylinder(f"Porthole_{side}", 0.155, 0.155, 0.05, 14, (x, middle + 0.03, 2.05), pal["TimberLight"], (0.0, math.radians(90 - side * 11), 0.0)))
        parts.append(make_cylinder(f"PortholeGlass_{side}", 0.115, 0.115, 0.07, 14, (x, middle + 0.03, 2.05), pal["Window"], (0.0, math.radians(90 - side * 11), 0.0)))

    # The shaft of the sails goes in here.
    parts.append(make_box("Bearing", (0.46, 0.30, 0.34), (0.0, MILL_FRONT + 0.165, 1.05), pal["TimberDark"], 0.03))
    parts.append(make_cylinder("BearingRing", 0.185, 0.185, 0.04, 16, (0.0, MILL_FRONT + 0.012, 1.05), pal["Iron"], (math.radians(90), 0.0, 0.0)))

    parts += _hip_roof(pal, 2.62, 1.18, 1.20, 0.44, middle + 0.02)
    parts.append(make_cylinder("Spike", 0.022, 0.014, 0.34, 8, (0.0, middle + 0.02, 4.00), pal["Iron"]))
    parts.append(make_sphere("Finial", (0.060, 0.060, 0.060), (0.0, middle + 0.02, 3.96), pal["Gold"], 2, smooth=True))
    # A weathervane: an arrow over the finial.
    parts.append(make_box("Vane", (0.40, 0.014, 0.022), (0.0, middle + 0.02, 4.12), pal["Gold"]))
    parts.append(make_cylinder("VaneTip", 0.050, 0.0, 0.10, 4, (0.24, middle + 0.02, 4.12), pal["Gold"], (0.0, math.radians(90), 0.0)))
    parts.append(make_box("VaneTail", (0.10, 0.014, 0.11), (-0.20, middle + 0.02, 4.12), pal["Gold"]))
    return parts


def build_windmill_sails(pal: Palette) -> Objects:
    """Two sails turning about Y, one up and one down. What balls hit is a plank as long, wide and
    thick as the frame round each, so that has to reach the edges."""
    parts: Objects = []
    front = -SAIL_HALF_THICKNESS
    turn = (math.radians(90), 0.0, 0.0)
    for side in (-1.0, 1.0):
        def at(x: float, y: float, z: float) -> Point:
            return (x, y, z * side)

        inner, length = 0.17, SAIL_LENGTH - 0.17
        middle = inner + length / 2
        parts.append(make_box(f"Stock_{side}", (0.070, SAIL_HALF_THICKNESS * 2, SAIL_LENGTH - 0.02), at(0.0, 0.0, (SAIL_LENGTH + 0.02) / 2), pal["Timber"], 0.012))
        for x in (-1.0, 1.0):
            parts.append(make_box(f"Edge_{side}_{x}", (0.034, 0.086, length), at(x * (SAIL_HALF_WIDTH - 0.017), 0.0, middle), pal["TimberLight"], 0.008))
        for i in range(7):
            z = lerp(inner + 0.017, SAIL_LENGTH - 0.017, i / 6)
            parts.append(make_box(f"Bar_{side}_{i}", (SAIL_HALF_WIDTH * 2 - 0.004, 0.050, 0.030), at(0.0, 0.012, z), pal["TimberLight"], 0.006))
        # Canvas on the outer part, in front of the bars and billowing between them.
        for x in (-1.0, 1.0):
            def cloth(u: float, v: float, x: float = x, side: float = side) -> Vector:
                billow = 0.016 * abs(math.sin(v * math.pi * 4)) * math.sin(u * math.pi)
                return Vector((x * lerp(0.030, SAIL_HALF_WIDTH - 0.024, u), -0.018 - billow, side * lerp(0.46, SAIL_LENGTH - 0.03, v)))

            parts.append(make_patch(f"Canvas_{side}_{x}", cloth, (0.0, 1.0), (0.0, 1.0), (3, 12), pal["Canvas"], 0.0, 0.0))
            parts.append(make_box(f"Hem_{side}_{x}", (0.092, 0.024, 0.050), at(x * 0.078, -0.020, 0.462), pal["Red"], 0.004))
    parts.append(make_cylinder("Hub", 0.150, 0.150, 0.17, 14, (0.0, 0.0, 0.0), pal["TimberDark"], turn))
    parts.append(make_cylinder("Shaft", 0.075, 0.075, 0.20, 12, (0.0, 0.12, 0.0), pal["Iron"], turn))
    parts.append(make_cylinder("HubRing", 0.158, 0.158, 0.045, 14, (0.0, front + 0.030, 0.0), pal["Iron"], turn))
    parts.append(make_sphere("HubCap", (0.085, 0.045, 0.085), (0.0, front - 0.012, 0.0), pal["Gold"], 2, smooth=True))
    return parts


# ---------------------------------------------------------------------------
# Gates
# ---------------------------------------------------------------------------


def _ring(radius: float, z: float, segs: int, turn: float = 0.0) -> list[Point]:
    return [(math.cos(turn + TAU * i / segs) * radius, math.sin(turn + TAU * i / segs) * radius, z) for i in range(segs)]


def _shift(objs: Objects, by: Point) -> Objects:
    for obj in objs:
        obj.data.transform(Matrix.Translation(by))
    return objs


def _castle_tower(name: str, pal: Palette, seed: int) -> Objects:
    """A round tower of 0.48 m radius with battlements and a pointed roof."""
    rng = random.Random(seed)
    segs = 14
    core = loft_profiles([_ring(r, z, segs) for r, z in ((0.435, 0.0), (0.395, 0.40), (0.390, 1.95), (0.46, 2.08))])
    parts: Objects = [make_mesh_object(f"{name}Core", core, pal["StoneDark"])]
    # Courses of stones standing out of the core.
    courses = 9
    for row in range(courses):
        z0 = lerp(0.0, 1.95, row / courses)
        z1 = lerp(0.0, 1.95, (row + 1) / courses)
        count = 9
        for i in range(count):
            if rng.random() < 0.12:
                continue
            r = lerp(0.470, 0.415, min(1.0, z0 / 0.5)) + rng.uniform(-0.008, 0.008)
            a0 = TAU * (i + 0.5 * (row % 2)) / count + 0.03
            a1 = a0 + TAU / count - 0.06
            block = []
            for z in (z0 + 0.010, z1 - 0.010):
                ring = [(math.cos(a) * r, math.sin(a) * r, z) for a in (a0, (a0 + a1) / 2, a1)]
                ring += [(math.cos(a) * 0.33, math.sin(a) * 0.33, z) for a in (a1, a0)]
                block.append(ring)
            material = pal["StoneLight"] if rng.random() < 0.28 else pal["Stone"]
            parts.append(make_mesh_object(f"{name}Stone_{row}_{i}", loft_profiles(block), material))
    # A walk round the top on corbels, with battlements.
    for i in range(12):
        a = TAU * i / 12
        parts.append(make_box(f"{name}Corbel_{i}", (0.10, 0.065, 0.11), (math.cos(a) * 0.43, math.sin(a) * 0.43, 2.05), pal["StoneLight"], 0.012, (0.0, 0.0, a)))
    walk = loft_profiles([_ring(r, z, segs) for r, z in ((0.480, 2.10), (0.480, 2.28))])
    parts.append(make_mesh_object(f"{name}Walk", walk, pal["Stone"]))
    for i in range(8):
        a = TAU * (i + 0.5) / 8
        parts.append(make_box(f"{name}Merlon_{i}", (0.09, 0.20, 0.19), (math.cos(a) * 0.432, math.sin(a) * 0.432, 2.36), pal["StoneLight"], 0.016, (0.0, 0.0, a)))
    drum = loft_profiles([_ring(r, z, segs) for r, z in ((0.33, 2.25), (0.33, 2.62))])
    parts.append(make_mesh_object(f"{name}Drum", drum, pal["StoneDark"]))
    # Rows of slates.
    rows = 6
    for row in range(rows):
        t0, t1 = row / rows, (row + 1) / rows
        r0 = lerp(0.47, 0.03, t0**0.86) + 0.022
        r1 = lerp(0.47, 0.03, t1**0.86)
        z0, z1 = 2.56 + 0.92 * t0 - 0.02, 2.56 + 0.92 * t1 + 0.01
        cone = loft_profiles([_ring(r, z, 12, 0.26 * row) for r, z in ((r0 - 0.03, z0 - 0.012), (r0, z0), (r1, z1))])
        parts.append(make_mesh_object(f"{name}Slates_{row}", cone, pal["Slate"] if row % 2 == 0 else pal["SlateDark"]))
    parts.append(make_cylinder(f"{name}Pole", 0.014, 0.010, 0.36, 6, (0.0, 0.0, 3.60), pal["Iron"]))
    parts.append(make_sphere(f"{name}Ball", (0.040, 0.040, 0.040), (0.0, 0.0, 3.50), pal["Gold"], 1))

    def pennant(u: float, v: float) -> Vector:
        half = 0.085 * (1.0 - u * 0.94)
        return Vector((0.012 + 0.36 * u, 0.045 * math.sin(u * 5.0) * u, 3.69 + lerp(half, -half, v)))

    parts.append(make_patch(f"{name}Pennant", pennant, (0.0, 1.0), (0.0, 1.0), (7, 2), pal["Red"], 0.0, 0.0))
    # Arrow slits, front and back.
    for y in (-1.0, 1.0):
        parts.append(make_box(f"{name}Slit_{y}", (0.055, 0.10, 0.36), (0.0, y * 0.382, 0.95), pal["Dark"]))
        parts.append(make_box(f"{name}SlitWide_{y}", (0.16, 0.10, 0.055), (0.0, y * 0.382, 0.98), pal["Dark"]))
        for x in (-1.0, 1.0):
            parts.append(make_box(f"{name}SlitFrame_{y}_{x}", (0.055, 0.10, 0.50), (x * 0.115, y * 0.412, 0.95), pal["StoneLight"], 0.010))
        parts.append(make_box(f"{name}SlitHead_{y}", (0.32, 0.10, 0.07), (0.0, y * 0.416, 1.23), pal["StoneLight"], 0.010))
    return parts


def build_castle_arch(pal: Palette) -> Objects:
    """A gatehouse: two round towers 3.9 m apart, and a wall with a raised portcullis over the way
    through."""
    parts: Objects = []
    for side in (-1.0, 1.0):
        parts += _shift(_castle_tower(f"Tower_{side}", pal, 31 + int(side)), (side * 1.95, 0.0, 0.0))
    half, spring, rise = 1.52, 1.18, 0.62
    parts.append(_arched_wall("Gate", half + 0.02, spring, rise, 2.34, (-0.20, 0.20), pal["Stone"], 18))
    parts += _voussoirs(half, spring, rise, 0.17, (-0.245, 0.245), 15, (pal["StoneLight"], pal["Stone"]))
    for y in (-1.0, 1.0):
        parts.append(make_box(f"String_{y}", (3.10, 0.07, 0.07), (0.0, y * 0.225, 2.14), pal["StoneLight"], 0.012))
    parts.append(make_box("Coping", (3.10, 0.52, 0.08), (0.0, 0.0, 2.38), pal["StoneLight"], 0.014))
    for i in range(6):
        x = lerp(-1.22, 1.22, i / 5)
        for y in (-1.0, 1.0):
            parts.append(make_box(f"Merlon_{i}_{y}", (0.27, 0.12, 0.22), (x, y * 0.195, 2.52), pal["Stone"], 0.018))
    # The portcullis, pulled up so far that only its teeth show.
    for i in range(11):
        x = lerp(-1.20, 1.20, i / 10)
        end = spring + rise * math.sqrt(1.0 - (x / half) ** 2)
        parts.append(make_box(f"Bar_{i}", (0.045, 0.045, 0.40), (x, 0.0, end + 0.02), pal["Iron"]))
        parts.append(make_cylinder(f"Tooth_{i}", 0.0, 0.040, 0.10, 4, (x, 0.0, end - 0.23), pal["Iron"], (0.0, 0.0, math.radians(45))))
    # A shield over the way through, and a banner on each tower, on both sides.
    for y in (-1.0, 1.0):
        shield = [(-0.19, 0.20), (0.19, 0.20), (0.19, 0.0), (0.11, -0.16), (0.0, -0.25), (-0.11, -0.16), (-0.19, 0.0)]
        for name, grow, near, far, material in (("Rim", 1.18, 0.20, 0.275, "Gold"), ("Field", 0.98, 0.20, 0.295, "Slate")):
            rings = [[(x * grow, y * d, 2.02 + z * grow) for x, z in shield] for d in (near, far)]
            parts.append(make_mesh_object(f"Shield{name}_{y}", loft_profiles(rings), pal[material]))
        parts.append(make_box(f"ShieldBar_{y}", (0.34, 0.03, 0.075), (0.0, y * 0.297, 2.06), pal["Gold"]))
        for side in (-1.0, 1.0):
            def banner(u: float, v: float, side: float = side, y: float = y) -> Vector:
                # Bent round the tower, with a swallowtail.
                a = lerp(-0.42, 0.42, u)
                length = 0.66 - 0.15 * (1.0 - abs(2.0 * u - 1.0))
                r = 0.52 + 0.012 * math.sin(v * 7.0)
                return Vector((side * 1.95 + math.sin(a) * r, y * math.cos(a) * r, 2.02 - length * v))

            parts.append(make_patch(f"Banner_{side}_{y}", banner, (0.0, 1.0), (0.0, 1.0), (6, 5), pal["Red"], 0.0, 0.0))
            parts.append(make_patch(f"BannerStripe_{side}_{y}", banner, (0.40, 0.60), (0.0, 0.985), (2, 5), pal["Gold"], 0.006 * -y, 0.0))
            parts.append(make_box(f"BannerRod_{side}_{y}", (0.52, 0.035, 0.035), (side * 1.95, y * 0.535, 2.03), pal["TimberDark"], 0.008))
    return parts


def build_timber_arch(pal: Palette) -> Objects:
    """A gate of three beams: posts 1.5 m apart, braced, with a little shingled roof."""
    parts: Objects = []
    for side in (-1.0, 1.0):
        x = side * 0.75
        parts.append(make_box(f"Post_{side}", (0.15, 0.15, 1.56), (x, 0.0, 0.78), pal["Timber"], 0.022))
        parts.append(make_box(f"Foot_{side}", (0.20, 0.20, 0.13), (x, 0.0, 0.065), pal["StoneDark"], 0.022))
        for z in (0.24, 1.36):
            parts.append(make_box(f"Band_{side}_{z}", (0.168, 0.168, 0.035), (x, 0.0, z), pal["Iron"]))
        parts.append(_between(f"Brace_{side}", (x - side * 0.02, 0.0, 1.16), (x - side * 0.36, 0.0, 1.52), 0.075, 0.085, pal["TimberLight"]))
    parts.append(make_box("Beam", (1.90, 0.17, 0.17), (0.0, 0.0, 1.585), pal["Timber"], 0.022))
    for side in (-1.0, 1.0):
        parts.append(make_box(f"BeamEnd_{side}", (0.035, 0.185, 0.185), (side * 0.90, 0.0, 1.585), pal["TimberDark"], 0.010))
    rng = random.Random(3)
    slope = math.radians(34)
    for y in (-1.0, 1.0):
        for row in range(2):
            down = 0.055 + row * 0.115
            count = 10
            for i in range(count):
                x = lerp(-0.93, 0.93, i / (count - 1))
                at = (x, y * (down * math.cos(slope) + 0.012), 1.835 - down * math.sin(slope) + (0.012 if row == 0 else 0.0))
                material = pal["ShingleDark"] if rng.random() < 0.3 else pal["Shingle"]
                parts.append(make_box(f"Shingle_{y}_{row}_{i}", (0.198, 0.145, 0.026), at, material, 0.0, (-y * slope, 0.0, 0.0)))
    parts.append(make_box("Ridge", (2.12, 0.075, 0.050), (0.0, 0.0, 1.860), pal["TimberDark"], 0.010))
    for x in (-0.62, 0.0, 0.62):
        parts.append(make_box(f"Truss_{x}", (0.055, 0.075, 0.18), (x, 0.0, 1.75), pal["TimberDark"]))
    # A sign on two chains.
    parts.append(make_box("Sign", (0.50, 0.040, 0.17), (0.0, 0.0, 1.355), pal["TimberLight"], 0.014))
    parts.append(make_box("SignLine", (0.36, 0.052, 0.030), (0.0, 0.0, 1.355), pal["TimberDark"]))
    for x in (-0.19, 0.19):
        parts.append(make_cylinder(f"Chain_{x}", 0.008, 0.008, 0.10, 5, (x, 0.0, 1.475), pal["Iron"]))
    return parts


# ---------------------------------------------------------------------------
# Beside the course
# ---------------------------------------------------------------------------


def build_pine(pal: Palette) -> Objects:
    """A pine 3.6 m tall and 0.95 m in radius: five layers of drooping branches, light on top."""
    height, radius = 3.6, 0.95
    parts: Objects = [make_cylinder("Trunk", 0.15, 0.07, 1.7, 8, (0.0, 0.0, 0.85), pal["Bark"])]
    for i in range(5):
        a = TAU * i / 5 + 0.3
        root = [
            [(math.cos(a + w) * r, math.sin(a + w) * r, z) for w, z in ((-spread, -0.05), (spread, -0.05), (0.0, top))]
            for r, spread, top in ((0.07, 0.75, 0.34), (0.25, 0.14, 0.04))
        ]
        parts.append(make_mesh_object(f"Root_{i}", loft_profiles(root), pal["Bark"]))
    layers = [
        # (bottom, height, width) as shares of the whole, then how far it's turned.
        (0.150, 0.36, 1.00, 0.00),
        (0.300, 0.33, 0.84, 0.35),
        (0.445, 0.30, 0.67, 0.72),
        (0.585, 0.27, 0.49, 1.10),
        (0.725, 0.275, 0.31, 1.52),
    ]
    for i, (low, tall, wide, turn) in enumerate(layers):
        bottom, rise, reach = low * height, tall * height, wide * radius
        top, droop = bottom + rise, rise * 0.17
        parts.append(_star_cone(f"Needles_{i}", 9, reach, 0.72, bottom, top, droop, turn, pal["Needles"], True))
        share = 0.70
        parts.append(
            _star_cone(
                f"Light_{i}",
                9,
                reach * share + 0.022,
                0.60,
                top - rise * share + 0.022,
                top + 0.030,
                droop * 1.5,
                turn,
                pal["NeedlesLight"],
                False,
            )
        )
    return parts


def _rock(name: str, radius: Point, at: Point, seed: float, subdivisions: int, pal: Palette) -> bpy.types.Object:
    """A chipped stone, with moss where it looks up."""
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=subdivisions, radius=1.0)
    rng = random.Random(int(seed * 100))
    planes = []
    for _ in range(14):
        normal = Vector((rng.uniform(-1, 1), rng.uniform(-1, 1), rng.uniform(-0.3, 1))).normalized()
        planes.append((normal, rng.uniform(0.62, 0.86)))
    for v in bm.verts:
        p = v.co.normalized()
        for normal, cut in planes:
            over = p.dot(normal) - cut
            if over > 0.0:
                p -= normal * over
        v.co = Vector((p.x * radius[0], p.y * radius[1], p.z * radius[2])) + Vector(at)
    obj = make_mesh_object(name, bm, pal["Stone"])
    for key in ("StoneLight", "Moss"):
        obj.data.materials.append(pal[key])
    for poly in obj.data.polygons:
        x, y = poly.center.x, poly.center.y
        if poly.normal.z > 0.80 + 0.12 * math.sin(x * 9.0 + seed) * math.sin(y * 8.0 + seed):
            poly.material_index = 2
        elif math.sin(x * 7.0 + seed * 3.0) + math.sin(poly.center.z * 9.0 + y * 5.0) > 0.75:
            poly.material_index = 1
    return obj


def _tuft(name: str, at: tuple[float, float], size: float, turn: float, material: bpy.types.Material, blades: int = 6, z: float = -0.02) -> bpy.types.Object:
    """Blades of grass leaning out from one spot."""
    bm = bmesh.new()
    for i in range(blades):
        a = turn + TAU * i / blades
        out = Vector((math.cos(a), math.sin(a), 0.0))
        side = Vector((-out.y, out.x, 0.0)) * size * 0.11
        foot = Vector((at[0], at[1], z)) + out * size * 0.12
        middle = foot + out * size * 0.22 + Vector((0.0, 0.0, size * 0.62))
        tip = foot + out * size * 0.62 + Vector((0.0, 0.0, size * (0.95 if i % 2 == 0 else 0.75)))
        a0, a1 = bm.verts.new(foot - side), bm.verts.new(foot + side)
        b0, b1 = bm.verts.new(middle - side * 0.7), bm.verts.new(middle + side * 0.7)
        c = bm.verts.new(tip)
        bm.faces.new((a0, a1, b1, b0))
        bm.faces.new((b0, b1, c))
    return make_mesh_object(name, bm, material)


def build_boulder(pal: Palette) -> Objects:
    """A mossy boulder 1.55 m across and 0.9 m high, with smaller stones at its foot."""
    parts = [
        _rock("Boulder", (0.74, 0.62, 0.66), (0.0, 0.0, 0.24), 0.7, 3, pal),
        _rock("Shoulder", (0.34, 0.30, 0.30), (0.50, -0.28, 0.08), 2.9, 2, pal),
        _rock("Pebble", (0.17, 0.15, 0.13), (-0.58, -0.36, 0.05), 5.3, 2, pal),
        _rock("Chip", (0.11, 0.12, 0.09), (-0.30, 0.62, 0.03), 7.1, 1, pal),
    ]
    for i, (x, y, size) in enumerate(((0.16, -0.66, 0.24), (-0.70, 0.02, 0.21), (0.66, 0.22, 0.26), (-0.50, -0.52, 0.18))):
        parts.append(_tuft(f"Tuft_{i}", (x, y), size, i * 0.7, pal["Moss"]))
    return parts


def build_lantern(pal: Palette) -> Objects:
    """A lamp post 2 m tall. It stands on the ground, and the course is half a metre above that."""
    parts: Objects = [
        make_cylinder("Plinth", 0.135, 0.120, 0.12, 8, (0.0, 0.0, 0.04), pal["Stone"]),
        make_cylinder("Base", 0.085, 0.060, 0.12, 8, (0.0, 0.0, 0.16), pal["Iron"]),
        make_cylinder("Pole", 0.036, 0.028, 1.34, 8, (0.0, 0.0, 0.88), pal["Iron"]),
    ]
    for z, r in ((0.27, 0.052), (0.95, 0.044), (1.42, 0.046)):
        parts.append(make_cylinder(f"Collar_{z}", r, r, 0.035, 8, (0.0, 0.0, z), pal["Gold"]))
    for i in range(4):
        a = TAU * (i + 0.5) / 4
        c, s = math.cos(a), math.sin(a)
        # Scrolls holding up the lamp, and the corners of its cage.
        parts.append(make_box(f"Bracket_{i}", (0.11, 0.014, 0.016), (c * 0.055, s * 0.055, 1.515), pal["Iron"], 0.0, (0.0, math.radians(-32), a)))
        lean = math.radians(9)
        parts.append(make_box(f"Corner_{i}", (0.018, 0.018, 0.27), (c * 0.128, s * 0.128, 1.695), pal["Iron"], 0.0, (0.0, lean, a)))
    square = math.radians(45)
    parts.append(make_cylinder("Tray", 0.105, 0.125, 0.035, 4, (0.0, 0.0, 1.555), pal["Iron"], (0.0, 0.0, square)))
    parts.append(make_cylinder("Glass", 0.092, 0.132, 0.24, 4, (0.0, 0.0, 1.695), pal["Lamplight"], (0.0, 0.0, square)))
    parts.append(make_cylinder("Eaves", 0.195, 0.180, 0.028, 4, (0.0, 0.0, 1.835), pal["Iron"], (0.0, 0.0, square)))
    parts.append(make_cylinder("Roof", 0.175, 0.045, 0.12, 4, (0.0, 0.0, 1.905), pal["Iron"], (0.0, 0.0, square)))
    parts.append(make_cylinder("Vent", 0.050, 0.030, 0.045, 8, (0.0, 0.0, 1.985), pal["Iron"]))
    parts.append(make_sphere("Knob", (0.026, 0.026, 0.030), (0.0, 0.0, 2.025), pal["Gold"], 1))
    return parts


def _flower(name: str, at: Point, size: float, turn: float, petal: bpy.types.Material, pal: Palette, lean: Point) -> Objects:
    """Five petals round a middle, on a stem, looking up along `lean`."""
    parts: Objects = []
    head = Vector(at)
    up = Vector(lean).normalized()
    side = up.cross(Vector((0.0, 1.0, 0.0))).normalized()
    front = up.cross(side)
    bm = bmesh.new()
    for i in range(5):
        a = turn + TAU * i / 5
        out = side * math.cos(a) + front * math.sin(a)
        across = up.cross(out)
        points = [
            head + out * size * 0.20 - across * size * 0.12,
            head + out * size * 0.66 - across * size * 0.36 + up * size * 0.16,
            head + out * size * 1.02 + up * size * 0.10,
            head + out * size * 0.66 + across * size * 0.36 + up * size * 0.16,
            head + out * size * 0.20 + across * size * 0.12,
        ]
        bm.faces.new([bm.verts.new(p) for p in points])
    parts.append(make_mesh_object(f"{name}Petals", bm, petal))
    middle = pal["PetalYellow"] if petal is not pal["PetalYellow"] else pal["Bark"]
    parts.append(make_sphere(f"{name}Middle", (size * 0.27,) * 3, tuple(head + up * size * 0.09), middle, 1))
    foot = Vector((at[0] * 0.86, at[1] * 0.86, 0.10))
    along = head - foot
    stem = make_cylinder(f"{name}Stem", 0.010, 0.007, along.length, 4, (0.0, 0.0, along.length / 2), pal["Leaf"])
    stem.data.transform(Matrix.Translation(foot) @ along.to_track_quat("Z", "Y").to_matrix().to_4x4())
    parts.append(stem)
    return parts


def build_flower_bed(pal: Palette) -> Objects:
    """A round bed of 0.52 m radius: a ring of stones, leaves, and flowers in four colours."""
    rng = random.Random(8)
    parts: Objects = [make_sphere("Soil", (0.44, 0.44, 0.13), (0.0, 0.0, 0.04), pal["Soil"], 2)]
    count = 13
    for i in range(count):
        a = TAU * i / count
        size = (rng.uniform(0.085, 0.105), 0.105, rng.uniform(0.085, 0.115))
        stone = make_sphere(f"Edge_{i}", size, (0.0, 0.0, 0.0), pal["StoneLight" if i % 3 == 0 else "Stone"], 1)
        stone.data.transform(Matrix.Translation((math.cos(a) * 0.43, math.sin(a) * 0.43, 0.045)) @ Matrix.Rotation(a, 4, "Z"))
        parts.append(stone)
    for i in range(9):
        a, r = TAU * i / 9 + 0.2, 0.27 if i % 2 == 0 else 0.13
        parts.append(_tuft(f"Leaves_{i}", (math.cos(a) * r, math.sin(a) * r), 0.22, i * 0.9, pal["Leaf"], 5, 0.13 - r * 0.2))
    petals = [pal[key] for key in ("PetalRed", "PetalYellow", "PetalPink", "PetalWhite")]
    spots = [(0.0, 0.0, 0.42)]
    spots += [(TAU * i / 5 + 0.4, 0.17, 0.36) for i in range(5)]
    spots += [(TAU * i / 8, 0.31, 0.27) for i in range(8)]
    for i, (a, r, z) in enumerate(spots):
        x, y = math.cos(a) * r, math.sin(a) * r
        tall = z + rng.uniform(-0.03, 0.03)
        parts += _flower(f"Flower_{i}", (x, y, tall), rng.uniform(0.078, 0.098), i * 0.8, petals[i % 4], pal, (x * 1.7, y * 1.7, 0.6))
    return parts


def build_flagstick(pal: Palette) -> Objects:
    """The pin: 1.85 m, striped at the foot, with a waving flag."""
    parts: Objects = [make_cylinder("Pole", 0.021, 0.017, 1.85, 10, (0.0, 0.0, 0.925), pal["White"])]
    for z in (0.22, 0.50, 0.78):
        parts.append(make_cylinder(f"Stripe_{z}", 0.0235, 0.0235, 0.13, 10, (0.0, 0.0, z), pal["Red"]))
    parts.append(make_sphere("Ball", (0.044, 0.044, 0.044), (0.0, 0.0, 1.875), pal["Gold"], 2, smooth=True))
    for z in (1.49, 1.79):
        parts.append(make_ring_torus(f"Eyelet_{z}", 0.022, 0.007, 10, 5, (0.0, 0.0, z), pal["Gold"]))

    def flag(u: float, v: float) -> Vector:
        half = lerp(0.165, 0.045, u)
        wave = 0.062 * math.sin(u * 6.4 + v * 0.6) * max(u, 0.0) ** 0.7
        return Vector((0.018 + 0.55 * u, wave, 1.64 - 0.035 * u + lerp(half, -half, v)))

    parts.append(make_patch("Flag", flag, (0.0, 1.0), (0.0, 1.0), (14, 4), pal["Red"], 0.0, 0.012))
    parts.append(make_patch("FlagStripe", flag, (0.0, 0.985), (0.37, 0.63), (14, 1), pal["White"], 0.004, 0.020))
    return parts


# ---------------------------------------------------------------------------
# Export & preview
# ---------------------------------------------------------------------------

BUILDERS = [
    ("windmill", build_windmill),
    ("windmill_sails", build_windmill_sails),
    ("castle_arch", build_castle_arch),
    ("timber_arch", build_timber_arch),
    ("pine", build_pine),
    ("boulder", build_boulder),
    ("lantern", build_lantern),
    ("flower_bed", build_flower_bed),
    ("flagstick", build_flagstick),
]


def export_minigolf(out_dir: Path = MINIGOLF_DIR) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, builder in BUILDERS:
        clear_scene()
        whole = join(builder(build_palette()))
        whole.name = name
        whole.data.name = name
        out = out_dir / f"{name}.glb"
        export_selected(out, [whole])
        whole.data.calc_loop_triangles()
        size = " x ".join(f"{side:.2f}" for side in whole.dimensions)
        print(f"Exported {out} ({out.stat().st_size} bytes, {len(whole.data.loop_triangles)} triangles, {size} m)")


def render_minigolf_preview(preview_path: Path) -> None:
    """Render all of them, the gates behind and the rest in front, as seen from the tee."""
    clear_scene()
    pal = build_palette()
    # The studio's lights are on the other side, so everything is turned round to face them.
    back = math.pi
    for builder, x, y, turn in (
        (build_windmill, 2.5, -1.6, 0.12),
        (build_castle_arch, -2.4, -1.9, -0.10),
        (build_pine, 4.9, -0.8, 0.0),
        (build_timber_arch, 1.0, 0.9, 0.35),
        (build_boulder, -0.7, 1.1, 0.0),
        (build_lantern, -1.75, 1.0, 0.0),
        (build_flower_bed, -2.55, 1.6, 0.0),
        (build_flagstick, 2.75, 1.3, 0.2),
    ):
        _place(builder(pal), (x, y, 0.0), (0.0, 0.0, back + turn))
    turn = back + 0.12
    ahead = Vector((0.0, -0.30, 1.05))
    ahead.rotate(Matrix.Rotation(turn, 3, "Z"))
    _place(build_windmill_sails(pal), (2.5 + ahead.x, -1.6 + ahead.y, ahead.z), (0.0, 0.5, turn))
    _render_studio(preview_path, (0.6, 8.6, 3.2), (0.6, 0.0, 1.45))
