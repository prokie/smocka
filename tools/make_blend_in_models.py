#!/usr/bin/env python3
"""Blender `.glb` builders for Blend In's town square (`assets/minigames/blend_in/`):
  - `figure_body.glb`, `figure_arm.glb`, `figure_leg.glb`, `figure_hat.glb`: everyone on it, in parts
  - `fountain.glb`, `fountain_water.glb`, `bakery_stall.glb`, `flower_stall.glb`, `notice_board.glb`,
    `statue.glb`, `postbox.glb`: where errands are run
  - `bench.glb`, `cafe_table.glb`, `fruit_cart.glb`, `street_lamp.glb`, `street_tree.glb`: in the way
  - `archway.glb`, `house_timber.glb`, `house_shutters.glb`, `house_shop.glb`, `town_hall.glb`,
    `hedge.glb`: round the square
  - `barrel.glb`, `apple_crate.glb`, `planter.glb`, `flower_pots.glb`, `milk_churns.glb`,
    `flour_sacks.glb`, `bicycle.glb`, `menu_board.glb`, `signpost.glb`, `water_pump.glb`,
    `news_stand.glb`, `bunting.glb`, `cat.glb`, `pigeon.glb`, `pigeon_flying.glb`: to look at
  - `bell.glb`: what rings where an errand was run

Called from `tools/make_models.py` (`--game blend_in|all --blend-in-preview <folder>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `-Y` = Bevy `+Z`: the front of every model, towards the camera if it isn't turned
  - Blender `+Z` = Bevy `+Y` (up)

Every model stands on `z = 0`, except for the parts of a figure, which hang from their joints. People
walk round what's on the square, but the game doesn't look at these models for that: see
`crates/minigames/blend_in/src/square.rs`. So their footprints have to stay the size they are there.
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
from make_tier2_models import _place, _render_studio, srgb
from make_wizard_models import join, lerp
from shade_models import shade_model

BLEND_IN_DIR = REPO_ROOT / "assets" / "minigames" / "blend_in"
TAU = 2.0 * math.pi

Palette = dict[str, bpy.types.Material]
Objects = list[bpy.types.Object]
Point = tuple[float, float, float]

# As in `square.rs` and `config.rs`.
FOUNTAIN_RADIUS = 1.4
STALL = (3.0, 1.2)
BOARD_WIDTH = 2.1
PLINTH_RADIUS = 0.8
POSTBOX_RADIUS = 0.32
BENCH = (1.8, 0.6)
CAFE = (1.6, 1.1)
CART = (1.9, 1.0)
TRUNK_RADIUS = 0.22
CROWN = (1.5, 1.5, 0.95)
CROWN_HEIGHT = 3.0
GATE_HALF_WIDTH = 0.95
GATE_DEPTH = 1.9
# As in `visuals/figures.rs`.
HIP = 0.82
SHOULDER = 1.34
HAT = 1.665


def build_palette() -> Palette:
    colors: dict[str, tuple[Point, float]] = {
        # Everyone's clothes.
        "Coat": ((0.36, 0.40, 0.49), 0.86),
        "CoatDark": ((0.27, 0.30, 0.38), 0.86),
        "Trousers": ((0.17, 0.18, 0.24), 0.86),
        "Shoe": ((0.09, 0.08, 0.09), 0.45),
        "Shirt": ((0.95, 0.94, 0.90), 0.80),
        "Tie": ((0.80, 0.14, 0.16), 0.70),
        "Skin": ((0.95, 0.75, 0.60), 0.70),
        "Cheek": ((0.93, 0.60, 0.50), 0.75),
        "Hair": ((0.23, 0.15, 0.10), 0.80),
        "Eye": ((0.07, 0.06, 0.07), 0.35),
        "Hat": ((0.13, 0.13, 0.17), 0.72),
        "HatBand": ((0.50, 0.12, 0.14), 0.70),
        # Building materials.
        "Stone": ((0.72, 0.68, 0.60), 0.92),
        "StoneLight": ((0.84, 0.80, 0.71), 0.92),
        "StoneDark": ((0.50, 0.47, 0.42), 0.94),
        "Brick": ((0.70, 0.36, 0.27), 0.92),
        "Plaster": ((0.95, 0.90, 0.79), 0.92),
        "Timber": ((0.42, 0.27, 0.17), 0.86),
        "TimberDark": ((0.28, 0.18, 0.12), 0.86),
        "TimberLight": ((0.68, 0.48, 0.30), 0.86),
        "Tile": ((0.80, 0.38, 0.24), 0.84),
        "TileDark": ((0.66, 0.29, 0.20), 0.86),
        "Slate": ((0.33, 0.41, 0.52), 0.78),
        "SlateDark": ((0.25, 0.32, 0.43), 0.80),
        "Dark": ((0.07, 0.06, 0.08), 0.96),
        "Paper": ((0.97, 0.95, 0.88), 0.90),
        "PaperYellow": ((0.98, 0.85, 0.42), 0.90),
        "PaperBlue": ((0.56, 0.76, 0.92), 0.90),
        "PaperPink": ((0.97, 0.62, 0.66), 0.90),
        "Ink": ((0.24, 0.24, 0.29), 0.90),
        "Slab": ((0.13, 0.17, 0.16), 0.92),
        # Paint and cloth.
        "Red": ((0.84, 0.16, 0.14), 0.58),
        "RedDark": ((0.62, 0.10, 0.10), 0.60),
        "White": ((0.96, 0.95, 0.92), 0.70),
        "Green": ((0.20, 0.52, 0.34), 0.66),
        "GreenDark": ((0.13, 0.36, 0.24), 0.70),
        "Blue": ((0.22, 0.42, 0.68), 0.62),
        "Mustard": ((0.93, 0.68, 0.22), 0.70),
        "Teal": ((0.16, 0.54, 0.56), 0.64),
        # Food.
        "Crust": ((0.82, 0.53, 0.24), 0.76),
        "CrustDark": ((0.62, 0.36, 0.15), 0.78),
        "Dough": ((0.96, 0.82, 0.56), 0.82),
        "Icing": ((0.99, 0.80, 0.86), 0.55),
        "Wicker": ((0.74, 0.56, 0.33), 0.92),
        "Apple": ((0.84, 0.17, 0.15), 0.42),
        "Orange": ((0.97, 0.56, 0.14), 0.55),
        "Lemon": ((0.99, 0.86, 0.26), 0.50),
        "Melon": ((0.35, 0.60, 0.27), 0.55),
        "Coffee": ((0.29, 0.17, 0.10), 0.35),
        "Sack": ((0.80, 0.71, 0.54), 0.95),
        # What grows.
        "Bark": ((0.43, 0.31, 0.22), 0.94),
        "Leaf": ((0.30, 0.56, 0.22), 0.90),
        "LeafLight": ((0.45, 0.69, 0.28), 0.90),
        "LeafDark": ((0.20, 0.42, 0.19), 0.92),
        "Soil": ((0.29, 0.20, 0.14), 0.96),
        "PetalRed": ((0.93, 0.22, 0.26), 0.72),
        "PetalYellow": ((0.99, 0.80, 0.18), 0.72),
        "PetalPink": ((0.96, 0.52, 0.76), 0.72),
        "PetalWhite": ((0.98, 0.97, 0.94), 0.72),
        "PetalViolet": ((0.58, 0.40, 0.84), 0.72),
        "Terracotta": ((0.80, 0.45, 0.30), 0.88),
        # What lives here.
        "Feather": ((0.56, 0.59, 0.67), 0.80),
        "FeatherDark": ((0.34, 0.36, 0.44), 0.80),
        "Neck": ((0.24, 0.50, 0.46), 0.45),
        "Beak": ((0.95, 0.62, 0.30), 0.60),
        "Fur": ((0.93, 0.58, 0.24), 0.88),
        "FurLight": ((0.98, 0.90, 0.78), 0.88),
        # Tinted by the game.
        "TeamColor": ((0.95, 0.90, 0.79), 0.92),
    }
    pal = {name: make_material(name, srgb(*rgb), 0.0, rough) for name, (rgb, rough) in colors.items()}
    metals: dict[str, tuple[Point, float, float]] = {
        "Iron": ((0.17, 0.19, 0.22), 0.45, 0.52),
        "IronGreen": ((0.15, 0.32, 0.27), 0.35, 0.50),
        "Steel": ((0.74, 0.77, 0.81), 0.80, 0.34),
        "Brass": ((0.92, 0.72, 0.30), 0.80, 0.30),
        "Bronze": ((0.45, 0.58, 0.48), 0.45, 0.58),
        "BronzeDark": ((0.34, 0.43, 0.36), 0.45, 0.62),
    }
    for name, (rgb, metallic, rough) in metals.items():
        pal[name] = make_material(name, srgb(*rgb), metallic, rough)
    glows: dict[str, tuple[Point, float]] = {
        "Window": ((1.0, 0.80, 0.46), 0.55),
        "Lamplight": ((1.0, 0.88, 0.56), 3.2),
    }
    for name, (rgb, strength) in glows.items():
        pal[name] = make_material(name, srgb(*rgb), 0.0, 0.3, emission=srgb(*rgb), emission_strength=strength)
    pal["Glass"] = make_material("Glass", srgb(0.36, 0.52, 0.62), 0.25, 0.14)
    pal["Water"] = make_material("Water", srgb(0.34, 0.68, 0.84), 0.05, 0.10)
    pal["Spray"] = make_material("Spray", srgb(0.80, 0.93, 0.98), 0.0, 0.18, emission=srgb(0.7, 0.9, 1.0), emission_strength=0.25)
    return pal


class Kit:
    """Collects the parts of a model. `at` is the middle of each part."""

    def __init__(self, pal: Palette) -> None:
        self.pal = pal
        self.parts: Objects = []

    def _add(self, obj: bpy.types.Object) -> bpy.types.Object:
        self.parts.append(obj)
        return obj

    def box(self, size: Point, at: Point, color: str, bevel: float = 0.012, rot: Point = (0.0, 0.0, 0.0)) -> bpy.types.Object:
        return self._add(make_box("Box", size, at, self.pal[color], bevel, rot))

    def tube(
        self,
        radius: float | tuple[float, float],
        length: float,
        at: Point,
        color: str,
        segs: int = 10,
        rot: Point = (0.0, 0.0, 0.0),
        smooth: bool = False,
    ) -> bpy.types.Object:
        """Upright, unless it's turned. `radius` is the lower and the upper one, if they differ."""
        low, high = radius if isinstance(radius, tuple) else (radius, radius)
        return self._add(make_cylinder("Tube", low, high, length, segs, at, self.pal[color], rot, smooth))

    def ball(self, radius: float | Point, at: Point, color: str, detail: int = 2, smooth: bool = True) -> bpy.types.Object:
        size = radius if isinstance(radius, tuple) else (radius, radius, radius)
        return self._add(make_sphere("Ball", size, at, self.pal[color], detail, smooth))

    def ring(
        self,
        major: float,
        minor: float,
        at: Point,
        color: str,
        segs: tuple[int, int] = (18, 6),
        rot: Point = (0.0, 0.0, 0.0),
        scale: Point = (1.0, 1.0, 1.0),
    ) -> bpy.types.Object:
        return self._add(make_ring_torus("Ring", major, minor, segs[0], segs[1], at, self.pal[color], rot, scale))

    def rod(self, a: Point, b: Point, radius: float | tuple[float, float], color: str, segs: int = 6) -> bpy.types.Object:
        """A round rod from `a` to `b`."""
        along = Vector(b) - Vector(a)
        low, high = radius if isinstance(radius, tuple) else (radius, radius)
        rod = make_cylinder("Rod", low, high, along.length, segs, (0.0, 0.0, along.length / 2), self.pal[color])
        rod.data.transform(Matrix.Translation(Vector(a)) @ along.to_track_quat("Z", "Y").to_matrix().to_4x4())
        return self._add(rod)

    def wire(self, points: list[Point], radius: float, color: str, segs: int = 6) -> None:
        for a, b in zip(points, points[1:]):
            self.rod(a, b, radius, color, segs)

    def lathe(self, profile: list[tuple[float, float]], at: Point, color: str, segs: int = 16, smooth: bool = False) -> bpy.types.Object:
        """A solid turned round the upright axis. `profile` is `(radius, height)`, from the bottom."""
        rings = [
            [(at[0] + math.cos(TAU * i / segs) * r, at[1] + math.sin(TAU * i / segs) * r, at[2] + z) for i in range(segs)]
            for r, z in profile
        ]
        return self._add(make_mesh_object("Lathe", loft_profiles(rings), self.pal[color], smooth))

    def prism(self, outline: list[tuple[float, float]], y: tuple[float, float], color: str) -> bpy.types.Object:
        """`outline` is `(x, z)`, and it reaches from one `y` to the other."""
        rings = [[(x, depth, z) for x, z in outline] for depth in y]
        return self._add(make_mesh_object("Prism", loft_profiles(rings), self.pal[color]))

    def sheet(self, corners: list[Point], thickness: Point, color: str) -> bpy.types.Object:
        """A flat piece with those corners, as thick as `thickness` reaches."""
        other = [tuple(Vector(corner) + Vector(thickness)) for corner in corners]
        return self._add(make_mesh_object("Sheet", loft_profiles([corners, other]), self.pal[color]))

    def bush(self, radius: Point, at: Point, color: str, seed: int, rough: float = 0.16, detail: int = 2) -> bpy.types.Object:
        """A lumpy ball of leaves."""
        rng = random.Random(seed)
        bm = bmesh.new()
        bmesh.ops.create_icosphere(bm, subdivisions=detail, radius=1.0)
        for vert in bm.verts:
            vert.co *= 1.0 + rng.uniform(-rough, rough * 0.6)
            vert.co = Vector((vert.co.x * radius[0], vert.co.y * radius[1], vert.co.z * radius[2])) + Vector(at)
        return self._add(make_mesh_object("Bush", bm, self.pal[color]))

    def flower(self, at: Point, size: float, petal: str, turn: float = 0.0, stem: float = 0.0) -> None:
        """Five petals round a middle, seen from above, on a stem of that length."""
        head = Vector(at)
        bm = bmesh.new()
        for i in range(5):
            a = turn + TAU * i / 5
            out, across = Vector((math.cos(a), math.sin(a), 0.0)), Vector((-math.sin(a), math.cos(a), 0.0))
            outline = ((0.10, 0.0, 0.0), (0.62, 0.40, 0.16), (1.05, 0.20, 0.06), (1.05, -0.20, 0.06), (0.62, -0.40, 0.16))
            points = [head + (out * r + across * w + Vector((0.0, 0.0, up))) * size for r, w, up in outline]
            face = bm.faces.new([bm.verts.new(point) for point in points])
            # Its other side as well, as it's seen from below where it droops.
            bm.faces.new([bm.verts.new(vert.co - Vector((0.0, 0.0, size * 0.04))) for vert in reversed(face.verts)])
        petals = make_mesh_object("Petals", bm, self.pal[petal])
        # Recalculating normals can't tell which way a loose face looks.
        for k, poly in enumerate(petals.data.polygons):
            if (poly.normal.z < 0.0) == (k % 2 == 0):
                poly.flip()
        self.parts.append(petals)
        middle = "PetalYellow" if petal != "PetalYellow" else "Soil"
        self.tube((size * 0.30, size * 0.16), size * 0.22, (at[0], at[1], at[2] + size * 0.12), middle, 5)
        if stem > 0.0:
            self.rod((at[0], at[1], at[2] - stem), at, size * 0.10, "Leaf", 4)

    def stripes(self, half: float, corners: list[Point], colors: tuple[str, str], count: int, thickness: Point) -> None:
        """A sloping cloth from `(y, z)` to `(y, z)` in stripes across `x`, from `-half` to `half`."""
        for i in range(count):
            x0, x1 = lerp(-half, half, i / count), lerp(-half, half, (i + 1) / count)
            strip: list[Point] = [(x0, *corners[0][1:]), (x1, *corners[0][1:]), (x1, *corners[1][1:]), (x0, *corners[1][1:])]
            self.sheet(strip, thickness, colors[i % 2])

    def turned(self, start: int, matrix: Matrix) -> None:
        """Move every part from the `start`th on."""
        for part in self.parts[start:]:
            part.data.transform(matrix)

    def include(self, builder, matrix: Matrix) -> None:  # noqa: ANN001
        """Put another model in this one."""
        start = len(self.parts)
        self.parts += builder(self.pal)
        self.turned(start, matrix)


def about_z(angle: float) -> Matrix:
    return Matrix.Rotation(angle, 4, "Z")


def moved(x: float, y: float, z: float, turn: float = 0.0, scale: float = 1.0) -> Matrix:
    return Matrix.Translation((x, y, z)) @ about_z(turn) @ Matrix.Scale(scale, 4)


# ---------------------------------------------------------------------------
# Everyone: 1.8 m tall, facing -Y
# ---------------------------------------------------------------------------


def _oval(rx: float, ry: float, z: float, y: float = 0.0, segs: int = 12) -> list[Point]:
    return [(math.cos(TAU * i / segs) * rx, y + math.sin(TAU * i / segs) * ry, z) for i in range(segs)]


def build_figure_body(pal: Palette) -> Objects:
    """Coat, collar, tie and head, from the hem of the coat up. The legs, arms and hat are apart."""
    kit = Kit(pal)
    coat = [
        _oval(0.270, 0.205, 0.60, 0.005),
        _oval(0.255, 0.195, 0.74),
        _oval(0.225, 0.170, 0.96),
        _oval(0.250, 0.180, 1.16),
        _oval(0.262, 0.172, 1.30),
        _oval(0.205, 0.140, 1.395),
        _oval(0.090, 0.085, 1.43),
    ]
    kit.parts.append(make_mesh_object("Coat", loft_profiles(coat), pal["Coat"], smooth=True))
    kit.parts.append(make_mesh_object("Hem", loft_profiles([_oval(0.276, 0.211, 0.585, 0.005), _oval(0.274, 0.209, 0.635, 0.005)]), pal["CoatDark"]))
    # A belt at the back, the opening down the front, pockets and buttons.
    kit.ring(0.232, 0.018, (0.0, 0.0, 0.965), "CoatDark", (16, 5), scale=(1.0, 0.76, 1.6))
    kit.box((0.016, 0.02, 0.40), (0.035, -0.196, 0.80), "CoatDark", 0.0, (0.06, 0.0, 0.0))
    for z in (0.74, 0.86, 1.03):
        kit.tube(0.017, 0.02, (-0.012, -0.186 if z > 1.0 else -0.196, z), "Shoe", 8, (math.pi / 2, 0.0, 0.0))
    for side in (-1.0, 1.0):
        kit.box((0.105, 0.03, 0.035), (side * 0.155, -0.155, 0.80), "CoatDark", 0.006, (0.0, 0.0, side * 0.50))
        # Lapels, meeting at the top button.
        kit.sheet(
            [(side * 0.010, -0.192, 1.08), (side * 0.120, -0.166, 1.26), (side * 0.095, -0.145, 1.385), (side * 0.045, -0.150, 1.36)],
            (0.0, -0.016, 0.0),
            "CoatDark",
        )
    # Shirt and tie in the opening.
    kit.sheet([(0.0, -0.176, 1.09), (0.060, -0.150, 1.38), (-0.060, -0.150, 1.38)], (0.0, -0.012, 0.0), "Shirt")
    kit.sheet([(0.0, -0.190, 1.12), (0.026, -0.182, 1.18), (0.014, -0.164, 1.36), (-0.014, -0.164, 1.36), (-0.026, -0.182, 1.18)], (0.0, -0.014, 0.0), "Tie")
    kit.ball((0.024, 0.018, 0.022), (0.0, -0.168, 1.375), "Tie", 1)
    kit.box((0.055, 0.02, 0.028), (0.135, -0.162, 1.20), "Shirt", 0.0, (0.12, 0.0, 0.35))
    kit.lathe([(0.098, 1.405), (0.094, 1.455)], (0.0, 0.0, 0.0), "Shirt", 12)
    # Head, looking a little down at its shoes.
    kit.tube(0.066, 0.10, (0.0, 0.0, 1.455), "Skin", 10)
    kit.ball((0.150, 0.150, 0.170), (0.0, -0.005, 1.600), "Skin", 3)
    kit.ball((0.152, 0.120, 0.120), (0.0, 0.045, 1.625), "Hair", 2)
    kit.ball((0.034, 0.045, 0.036), (0.0, -0.158, 1.592), "Cheek", 2)
    for side in (-1.0, 1.0):
        kit.ball((0.026, 0.040, 0.044), (side * 0.150, 0.010, 1.595), "Skin", 1)
        kit.ball((0.017, 0.012, 0.023), (side * 0.056, -0.139, 1.632), "Eye", 1)
        kit.box((0.058, 0.018, 0.013), (side * 0.058, -0.139, 1.670), "Hair", 0.0, (0.0, side * -0.12, side * 0.18))
        kit.ball((0.032, 0.014, 0.022), (side * 0.088, -0.118, 1.570), "Cheek", 1)
        # Half of a proud moustache, curling up at the end.
        kit.wire(
            [(side * 0.004, -0.160, 1.552), (side * 0.045, -0.157, 1.540), (side * 0.085, -0.140, 1.546), (side * 0.108, -0.126, 1.572)],
            0.017,
            "Hair",
        )
    kit.box((0.042, 0.012, 0.010), (0.0, -0.140, 1.520), "RedDark", 0.0)
    return kit.parts


def build_figure_hat(pal: Palette) -> Objects:
    """A bowler. The bottom of its brim is at `z = 0`."""
    kit = Kit(pal)
    kit.lathe([(0.150, 0.000), (0.232, 0.018), (0.244, 0.038), (0.232, 0.036), (0.158, 0.020)], (0.0, 0.0, 0.0), "Hat", 20, smooth=True)
    kit.lathe(
        [(0.160, 0.012), (0.166, 0.060), (0.162, 0.105), (0.142, 0.150), (0.100, 0.180), (0.040, 0.193)],
        (0.0, 0.0, 0.0),
        "Hat",
        18,
        smooth=True,
    )
    kit.lathe([(0.168, 0.018), (0.171, 0.062)], (0.0, 0.0, 0.0), "HatBand", 18)
    kit.box((0.022, 0.050, 0.046), (0.172, 0.0, 0.040), "HatBand", 0.006)
    return kit.parts


def build_figure_arm(pal: Palette) -> Objects:
    """Hangs from the shoulder at the origin. Fits both sides."""
    kit = Kit(pal)
    sleeve = [
        _oval(0.050, 0.055, 0.030),
        _oval(0.078, 0.082, -0.030),
        _oval(0.068, 0.072, -0.260),
        _oval(0.062, 0.066, -0.480),
    ]
    kit.parts.append(make_mesh_object("Sleeve", loft_profiles(sleeve), pal["Coat"], smooth=True))
    kit.lathe([(0.071, -0.500), (0.071, -0.435)], (0.0, 0.0, 0.0), "CoatDark", 12)
    kit.lathe([(0.052, -0.520), (0.052, -0.490)], (0.0, 0.0, 0.0), "Shirt", 10)
    kit.ball((0.048, 0.056, 0.062), (0.0, -0.004, -0.560), "Skin", 2)
    kit.ball((0.018, 0.022, 0.032), (0.0, -0.050, -0.548), "Skin", 1)
    return kit.parts


def build_figure_leg(pal: Palette) -> Objects:
    """Hangs from the hip at the origin to the ground. Fits both sides."""
    kit = Kit(pal)
    trouser = [
        _oval(0.095, 0.105, 0.020),
        _oval(0.092, 0.100, -0.200),
        _oval(0.074, 0.080, -0.480),
        _oval(0.082, 0.092, -0.735),
    ]
    kit.parts.append(make_mesh_object("Trouser", loft_profiles(trouser), pal["Trousers"], smooth=True))
    kit.box((0.130, 0.250, 0.075), (0.0, -0.040, -HIP + 0.050), "Shoe", 0.028)
    kit.ball((0.067, 0.085, 0.052), (0.0, -0.115, -HIP + 0.060), "Shoe", 2)
    kit.box((0.112, 0.235, 0.022), (0.0, -0.050, -HIP + 0.011), "Dark", 0.006)
    return kit.parts


# ---------------------------------------------------------------------------
# Where errands are run
# ---------------------------------------------------------------------------


def _fish(kit: Kit, at: Point, turn: float, color: str) -> None:
    """A round fish standing on its tail, spouting."""
    start = len(kit.parts)
    kit.ball((0.13, 0.20, 0.20), (0.0, 0.0, 0.22), color, 2)
    kit.ball((0.10, 0.10, 0.09), (0.0, -0.14, 0.30), color, 2)
    kit.ring(0.045, 0.018, (0.0, -0.235, 0.325), color, (10, 5), (math.radians(65), 0.0, 0.0))
    for side in (-1.0, 1.0):
        kit.ball(0.028, (side * 0.085, -0.17, 0.36), "Dark", 1)
        kit.sheet([(side * 0.10, 0.0, 0.22), (side * 0.24, 0.06, 0.30), (side * 0.22, 0.09, 0.14)], (0.0, 0.02, 0.0), color)
        kit.sheet([(0.0, 0.14, 0.12), (side * 0.15, 0.24, 0.34), (0.0, 0.20, 0.24)], (0.0, 0.03, 0.0), color)
    kit.sheet([(0.0, 0.0, 0.40), (0.0, 0.12, 0.52), (0.0, 0.18, 0.32)], (0.02, 0.0, 0.0), color)
    kit.turned(start, moved(*at, turn))


def build_fountain(pal: Palette) -> Objects:
    """An eight-sided basin of 1.4 m radius with a bowl in the middle. What spouts is apart."""
    kit = Kit(pal)
    sides = 8
    corner = FOUNTAIN_RADIUS / math.cos(math.pi / sides) * 0.965
    step = [(corner, 0.0), (corner, 0.10), (corner * 0.955, 0.12)]
    wall = [(corner * 0.90, 0.10), (corner * 0.90, 0.44)]
    lip = [(corner * 0.935, 0.44), (corner * 0.965, 0.48), (corner * 0.965, 0.54), (corner * 0.935, 0.57)]
    spin = about_z(math.pi / sides)
    for profile, color in ((step, "StoneDark"), (wall, "Stone")):
        kit.lathe(profile, (0.0, 0.0, 0.0), color, sides).data.transform(spin)
    # The lip is a frame, with the water inside it.
    outer, inner = [], []
    for i in range(sides):
        a0, a1 = TAU * (i - 0.488) / sides, TAU * (i + 0.488) / sides
        ring = []
        for r, z in ((lip[0][0], lip[0][1]), (lip[2][0], lip[2][1]), (lip[3][0], lip[3][1]), (corner * 0.78, 0.57), (corner * 0.78, 0.40)):
            ring.append((r, z))
        rings = [[(math.cos(a) * r, math.sin(a) * r, z) for r, z in ring] for a in (a0, a1)]
        color = "StoneLight" if i % 2 == 0 else "Stone"
        kit.parts.append(make_mesh_object("Lip", loft_profiles(rings), pal[color]))
        # A carved panel on each side of the wall.
        a = TAU * i / sides
        out = corner * 0.90 * math.cos(math.pi / sides)
        kit.box((0.03, 0.62, 0.20), (math.cos(a) * out, math.sin(a) * out, 0.275), "StoneLight", 0.012, (0.0, 0.0, a))
        kit.tube(0.07, 0.03, (math.cos(a) * (out + 0.02), math.sin(a) * (out + 0.02), 0.275), "Stone", 8, (0.0, math.pi / 2, a))
        outer.append(a0)
        inner.append(a1)
    kit.lathe([(corner * 0.80, 0.40), (corner * 0.80, 0.46)], (0.0, 0.0, 0.0), "Water", 24)
    # The column, its bowl, and a fish on top.
    kit.lathe(
        [(0.40, 0.40), (0.40, 0.54), (0.30, 0.60), (0.17, 0.72), (0.14, 0.92), (0.20, 1.04), (0.24, 1.08)],
        (0.0, 0.0, 0.0),
        "Stone",
        12,
        smooth=False,
    )
    kit.lathe([(0.22, 1.06), (0.46, 1.16), (0.62, 1.28), (0.65, 1.34), (0.60, 1.35), (0.56, 1.30)], (0.0, 0.0, 0.0), "StoneLight", 16)
    kit.lathe([(0.57, 1.28), (0.57, 1.325)], (0.0, 0.0, 0.0), "Water", 16)
    kit.lathe([(0.17, 1.28), (0.15, 1.42), (0.11, 1.50)], (0.0, 0.0, 0.0), "Stone", 10)
    _fish(kit, (0.0, 0.0, 1.44), 0.0, "Bronze")
    # Wishes.
    rng = random.Random(3)
    for _ in range(26):
        a, r = rng.uniform(0.0, TAU), rng.uniform(0.50, 1.0)
        kit.tube(0.026, 0.006, (math.cos(a) * r, math.sin(a) * r, 0.465), "Brass", 7, (rng.uniform(-0.2, 0.2), 0.1, 0.0))
    return kit.parts


def build_fountain_water(pal: Palette) -> Objects:
    """What spouts out of the fountain: from the bowl into the basin all round, and out of the fish."""
    kit = Kit(pal)
    jets = 8
    for i in range(jets):
        a = TAU * i / jets
        points: list[Point] = []
        for j in range(7):
            t = j / 6
            r = 0.60 + 0.36 * t
            points.append((math.cos(a) * r, math.sin(a) * r, 1.34 + 0.16 * t - 1.04 * t * t))
        for j, (p, q) in enumerate(zip(points, points[1:])):
            kit.rod(p, q, (0.030 - j * 0.002, 0.028 - j * 0.002), "Spray", 5)
        kit.ball((0.10, 0.10, 0.030), (points[-1][0], points[-1][1], 0.475), "Spray", 1, smooth=False)
        kit.ring(0.15, 0.010, (points[-1][0], points[-1][1], 0.466), "Spray", (12, 4))
    for i in range(5):
        a = TAU * i / 5
        spout: list[Point] = []
        for j in range(6):
            t = j / 5
            spout.append((math.cos(a) * 0.34 * t, math.sin(a) * 0.34 * t, 1.80 + 0.86 * t - 1.34 * t * t))
        kit.wire(spout, 0.018, "Spray", 5)
    kit.ball((0.055, 0.055, 0.09), (0.0, 0.0, 1.90), "Spray", 1, smooth=False)
    return kit.parts


def _stall_frame(kit: Kit, cloth: tuple[str, str], wood: str) -> None:
    """A counter of 3 by 1.2 m under a striped awning, open at the front."""
    w, d = STALL
    kit.box((w - 0.10, d - 0.34, 0.80), (0.0, 0.05, 0.40), "TimberDark", 0.015)
    for i in range(10):
        x = lerp(-w / 2 + 0.17, w / 2 - 0.17, i / 9)
        kit.box((0.27, 0.05, 0.74), (x, -0.40, 0.41), wood if i % 2 == 0 else "TimberLight", 0.010)
    kit.box((w - 0.04, d - 0.16, 0.07), (0.0, -0.02, 0.84), "TimberLight", 0.014)
    kit.box((w - 0.02, 0.05, 0.10), (0.0, -0.545, 0.83), cloth[0], 0.010)
    for x in (-w / 2 + 0.07, w / 2 - 0.07):
        kit.box((0.09, 0.09, 1.96), (x, -0.50, 0.98), "Timber", 0.012)
        kit.box((0.09, 0.09, 2.44), (x, 0.52, 1.22), "Timber", 0.012)
        kit.box((0.06, 1.10, 0.07), (x, 0.01, 2.17), "Timber", 0.008, (math.radians(24.5), 0.0, 0.0))
    kit.box((w - 0.1, 0.06, 0.09), (0.0, 0.52, 2.40), "Timber", 0.008)
    # The awning slopes to the front, with a scalloped edge hanging off it.
    low, high = (0.0, -0.66, 1.98), (0.0, 0.62, 2.54)
    count = 12
    half = w / 2 + 0.04
    kit.stripes(half, [low, high], cloth, count, (0.0, 0.0, 0.035))
    for i in range(count):
        x = lerp(-half, half, (i + 0.5) / count)
        flap = half / count
        outline = [(x - flap, 1.99), (x - flap, 1.86), (x - flap * 0.6, 1.80), (x + flap * 0.6, 1.80), (x + flap, 1.86), (x + flap, 1.99)]
        kit.prism(outline, (-0.675, -0.650), cloth[i % 2])
    # Its back wall.
    kit.box((w - 0.2, 0.04, 1.50), (0.0, 0.56, 1.60), wood, 0.0)


def _basket(kit: Kit, at: Point, radius: float, tall: float) -> None:
    x, y, z = at
    kit.lathe([(radius * 0.78, 0.0), (radius, tall), (radius * 0.86, tall), (radius * 0.80, tall * 0.55)], at, "Wicker", 12)
    for k in range(2):
        kit.ring(radius * (0.86 + 0.09 * k), 0.012, (x, y, z + tall * (0.35 + 0.35 * k)), "CrustDark", (12, 4))
    kit.ring(radius * 0.96, 0.020, (x, y, z + tall), "Wicker", (12, 5))


def build_bakery_stall(pal: Palette) -> Objects:
    kit = Kit(pal)
    _stall_frame(kit, ("Red", "White"), "Timber")
    top = 0.875
    # Loaves, on a cloth.
    kit.box((0.92, 0.74, 0.012), (-0.92, -0.05, top + 0.004), "White", 0.0)
    for i in range(6):
        x, y = -1.20 + 0.28 * (i % 3), -0.24 + 0.32 * (i // 3)
        kit.ball((0.125, 0.095, 0.080), (x, y, top + 0.065), "Crust" if i % 2 == 0 else "CrustDark", 2)
        for k in range(3):
            kit.box((0.016, 0.11, 0.012), (x - 0.055 + 0.055 * k, y, top + 0.139 - abs(k - 1) * 0.008), "Dough", 0.0, (0.0, 0.0, 0.5))
    # A basket of baguettes.
    _basket(kit, (-0.18, 0.12, top), 0.17, 0.26)
    rng = random.Random(4)
    for i in range(7):
        a = TAU * i / 7
        r = 0.075 if i else 0.0
        foot = (-0.18 + math.cos(a) * r, 0.12 + math.sin(a) * r, top + 0.05)
        head = (-0.18 + math.cos(a) * (r + 0.10), 0.12 + math.sin(a) * (r + 0.07), top + 0.62 + rng.uniform(-0.05, 0.05))
        kit.rod(foot, head, (0.036, 0.030), "Crust" if i % 2 == 0 else "CrustDark", 7)
        kit.ball(0.031, head, "Crust", 1)
    # Buns in a basket, in front of it.
    _basket(kit, (-0.16, -0.31, top), 0.17, 0.09)
    for i in range(6):
        a = TAU * i / 5
        r = 0.092 if i < 5 else 0.0
        at = (-0.16 + math.cos(a) * r, -0.31 + math.sin(a) * r, top + (0.10 if i < 5 else 0.155))
        kit.ball((0.062, 0.062, 0.046), at, "Dough" if i % 2 == 0 else "Crust", 2)
    # A cake on a stand, and pretzels on a rack.
    kit.lathe([(0.11, 0.0), (0.03, 0.03), (0.03, 0.12), (0.20, 0.14), (0.20, 0.155)], (0.38, -0.10, top), "White", 16)
    kit.lathe([(0.165, 0.155), (0.165, 0.27)], (0.38, -0.10, top), "Dough", 16)
    kit.lathe([(0.176, 0.235), (0.176, 0.285), (0.150, 0.300)], (0.38, -0.10, top), "Icing", 16)
    for i in range(8):
        a = TAU * i / 8
        kit.ball(0.022, (0.38 + math.cos(a) * 0.13, -0.10 + math.sin(a) * 0.13, top + 0.315), "Apple", 1)
    for x in (0.80, 1.28):
        kit.rod((x, 0.02, top), (x, 0.02, top + 0.52), 0.015, "Timber")
    kit.rod((0.76, 0.02, top + 0.50), (1.32, 0.02, top + 0.50), 0.014, "Timber")
    for i in range(3):
        x = 0.88 + 0.16 * i
        for side in (-1.0, 1.0):
            kit.ring(0.050, 0.017, (x + side * 0.042, -0.005, top + 0.415), "CrustDark", (10, 5), (math.pi / 2, 0.0, 0.0))
        kit.ring(0.070, 0.017, (x, 0.0, top + 0.345), "CrustDark", (12, 5), (math.pi / 2, 0.0, 0.0), (1.1, 1.0, 1.0))
    for i in range(4):
        kit.ball((0.070, 0.095, 0.045), (0.80 + 0.16 * i, -0.33, top + 0.040), "Icing" if i % 2 else "Coffee", 2)
    # Shelves on the back wall, with more.
    for z in (1.28, 1.66):
        kit.box((2.5, 0.20, 0.035), (0.0, 0.44, z), "TimberLight", 0.0)
        for i in range(8):
            kit.ball((0.115, 0.080, 0.072), (-1.05 + 0.30 * i, 0.42, z + 0.08), ("Crust", "CrustDark", "Dough")[(i + int(z * 3)) % 3], 1)
    # A golden pretzel over the awning.
    kit.rod((0.0, 0.50, 2.40), (0.0, 0.50, 2.72), 0.02, "Iron")
    for side in (-1.0, 1.0):
        kit.ring(0.115, 0.040, (side * 0.095, 0.48, 2.93), "Brass", (14, 6), (math.pi / 2, 0.0, 0.0))
    kit.ring(0.150, 0.040, (0.0, 0.48, 2.79), "Brass", (16, 6), (math.pi / 2, 0.0, 0.0), (1.15, 0.85, 1.0))
    return kit.parts


def _bouquet(kit: Kit, at: Point, spread: float, petals: tuple[str, ...], seed: int, count: int = 9, size: float = 0.062) -> None:
    rng = random.Random(seed)
    kit.bush((spread * 0.95, spread * 0.95, spread * 0.60), (at[0], at[1], at[2] + spread * 0.25), "Leaf", seed, 0.22, 1)
    for i in range(count):
        a = i * 2.4
        r = spread * math.sqrt((i + 0.4) / count)
        z = at[2] + spread * 0.95 - r * 0.42 + rng.uniform(-0.015, 0.015)
        kit.flower((at[0] + math.cos(a) * r, at[1] + math.sin(a) * r, z), size, petals[i % len(petals)], rng.uniform(0.0, 1.0))


def _bucket(kit: Kit, at: Point, radius: float, tall: float, color: str) -> None:
    kit.lathe([(radius * 0.76, 0.0), (radius, tall), (radius * 1.06, tall), (radius * 1.06, tall + 0.02), (radius * 0.9, tall + 0.02)], at, color, 12)
    kit.ring(radius * 0.90, 0.008, (at[0], at[1], at[2] + tall * 0.55), "Iron", (12, 4))


def build_flower_stall(pal: Palette) -> Objects:
    kit = Kit(pal)
    _stall_frame(kit, ("Green", "White"), "GreenDark")
    top = 0.875
    # Buckets in two rows, the ones behind on a step.
    kit.box((2.7, 0.36, 0.16), (0.0, 0.24, top + 0.08), "TimberLight", 0.010)
    front = ("PetalRed", "PetalYellow", "PetalViolet", "PetalPink", "PetalWhite")
    for i in range(5):
        x = -1.14 + 0.57 * i
        _bucket(kit, (x, -0.24, top), 0.135, 0.17, "Steel")
        _bouquet(kit, (x, -0.24, top + 0.17), 0.205, (front[i],), 40 + i, 9, 0.060)
    behind = ("PetalPink", "PetalWhite", "PetalRed", "PetalYellow")
    for i in range(4):
        x = -0.90 + 0.60 * i
        _bucket(kit, (x, 0.24, top + 0.16), 0.135, 0.19, ("Teal", "Mustard")[i % 2])
        _bouquet(kit, (x, 0.24, top + 0.35), 0.215, (behind[i], "PetalViolet" if i % 2 else "PetalWhite"), 50 + i, 10, 0.060)
    # Hanging baskets either side, and a watering can.
    for x in (-1.10, 1.10):
        for dx in (-0.09, 0.09):
            kit.rod((x, -0.42, 2.04), (x + dx, -0.42, 1.66), 0.005, "Iron", 4)
        kit.lathe([(0.04, 1.52), (0.12, 1.58), (0.14, 1.66)], (x, -0.42, 0.0), "Wicker", 10)
        _bouquet(kit, (x, -0.42, 1.64), 0.15, ("PetalPink", "PetalRed", "PetalWhite"), 60 + int(x * 10), 8, 0.050)
    # A big gilded flower over the awning.
    kit.rod((0.0, 0.50, 2.40), (0.0, 0.50, 2.72), 0.02, "Iron")
    for i in range(6):
        a = TAU * i / 6
        kit.ball((0.115, 0.045, 0.115), (math.cos(a) * 0.16, 0.48, 2.86 + math.sin(a) * 0.16), "PetalPink", 1)
    kit.ball((0.095, 0.065, 0.095), (0.0, 0.46, 2.86), "Brass", 2)
    return kit.parts


def build_notice_board(pal: Palette) -> Objects:
    """2.1 m wide and 0.24 m deep, under a little roof. Read from the front."""
    kit = Kit(pal)
    half = BOARD_WIDTH / 2
    for x in (-half + 0.08, half - 0.08):
        kit.box((0.13, 0.13, 2.05), (x, 0.03, 1.025), "Timber", 0.014)
        kit.box((0.20, 0.20, 0.14), (x, 0.03, 0.07), "StoneDark", 0.02)
    kit.box((BOARD_WIDTH - 0.24, 0.06, 1.12), (0.0, 0.03, 1.36), "TimberLight", 0.0)
    for z in (0.80, 1.92):
        kit.box((BOARD_WIDTH - 0.16, 0.10, 0.09), (0.0, 0.02, z), "Timber", 0.010)
    for side in (-1.0, 1.0):
        kit.sheet(
            [(-half - 0.06, 0.03, 2.34), (half + 0.06, 0.03, 2.34), (half + 0.06, 0.03 + side * 0.26, 2.08), (-half - 0.06, 0.03 + side * 0.26, 2.08)],
            (0.0, side * 0.02, 0.045),
            "Tile" if side < 0.0 else "TileDark",
        )
    kit.box((BOARD_WIDTH + 0.14, 0.07, 0.06), (0.0, 0.03, 2.385), "TileDark", 0.010)
    # Notices, some crooked, with lines of writing on them and a pin through each.
    rng = random.Random(6)
    papers = [
        (-0.72, 1.55, 0.30, 0.38, "Paper"),
        (-0.36, 1.62, 0.28, 0.22, "PaperYellow"),
        (-0.34, 1.29, 0.30, 0.34, "PaperPink"),
        (0.02, 1.47, 0.32, 0.44, "Paper"),
        (0.38, 1.61, 0.26, 0.28, "PaperBlue"),
        (0.40, 1.25, 0.30, 0.30, "Paper"),
        (0.73, 1.46, 0.27, 0.40, "PaperYellow"),
        (-0.73, 1.13, 0.27, 0.24, "PaperBlue"),
        (0.05, 1.04, 0.28, 0.20, "PaperPink"),
        (0.72, 1.07, 0.26, 0.20, "Paper"),
    ]
    for x, z, w, h, color in papers:
        start = len(kit.parts)
        kit.box((w, 0.010, h), (0.0, 0.0, 0.0), color, 0.0)
        for line in range(int(h / 0.065) - 1):
            wide = w * rng.uniform(0.5, 0.8)
            kit.box((wide, 0.006, 0.014), ((wide - w * 0.8) / 2, -0.007, h / 2 - 0.075 - line * 0.055), "Ink", 0.0)
        kit.ball(0.018, (0.0, -0.012, h / 2 - 0.025), "Red", 1)
        kit.turned(start, Matrix.Translation((x, -0.012, z)) @ Matrix.Rotation(rng.uniform(-0.09, 0.09), 4, "Y"))
    return kit.parts


def build_statue(pal: Palette) -> Objects:
    """To the unknown citizen, who looks like everyone here and tips his hat. 0.8 m radius."""
    kit = Kit(pal)
    r = PLINTH_RADIUS
    kit.lathe([(r, 0.0), (r, 0.12), (r * 0.94, 0.14)], (0.0, 0.0, 0.0), "StoneDark", 8).data.transform(about_z(math.pi / 8))
    kit.lathe([(r * 0.86, 0.14), (r * 0.86, 0.26), (r * 0.80, 0.29)], (0.0, 0.0, 0.0), "Stone", 8).data.transform(about_z(math.pi / 8))
    kit.box((0.94, 0.94, 0.74), (0.0, 0.0, 0.64), "StoneLight", 0.03)
    kit.box((1.08, 1.08, 0.10), (0.0, 0.0, 1.04), "Stone", 0.03)
    kit.box((0.96, 0.96, 0.05), (0.0, 0.0, 1.11), "StoneLight", 0.02)
    kit.box((0.60, 0.03, 0.34), (0.0, -0.475, 0.66), "Bronze", 0.012)
    for i, wide in enumerate((0.40, 0.30, 0.44)):
        kit.box((wide, 0.012, 0.030), (0.0, -0.494, 0.75 - i * 0.085), "BronzeDark", 0.0)
    # The citizen: the same model as everyone, cast in bronze.
    cast = Palette()
    for name in pal:
        cast[name] = pal["Bronze"]
    for name in ("Hair", "Eye", "Hat", "HatBand", "Shoe", "TimberDark", "Tie", "CoatDark"):
        cast[name] = pal["BronzeDark"]
    base, scale = 1.135, 1.0
    start = len(kit.parts)
    kit.parts += build_figure_body(cast)
    for side, step in ((-1.0, 0.10), (1.0, -0.16)):
        leg = len(kit.parts)
        kit.parts += build_figure_leg(cast)
        kit.turned(leg, Matrix.Translation((side * 0.105, 0.0, HIP)) @ Matrix.Rotation(step, 4, "X"))
    arm = len(kit.parts)
    kit.parts += build_figure_arm(cast)
    kit.turned(arm, Matrix.Translation((0.285, 0.0, SHOULDER)) @ Matrix.Rotation(math.radians(-150), 4, "Y"))
    arm = len(kit.parts)
    kit.parts += build_figure_arm(cast)
    kit.turned(arm, Matrix.Translation((-0.285, 0.0, SHOULDER)) @ Matrix.Rotation(math.radians(12), 4, "Y"))
    hat = len(kit.parts)
    kit.parts += build_figure_hat(cast)
    kit.turned(hat, Matrix.Translation((0.60, -0.02, 1.90)) @ Matrix.Rotation(math.radians(24), 4, "Y"))
    kit.turned(start, moved(0.0, 0.0, base, 0.0, scale))
    # Somebody has got used to him.
    kit.include(build_pigeon, moved(0.0, 0.02, base + 1.755, 0.7, 0.9))
    return kit.parts


def build_postbox(pal: Palette) -> Objects:
    """A red pillar box, 0.32 m in radius and 1.55 m tall."""
    kit = Kit(pal)
    r = POSTBOX_RADIUS
    kit.lathe([(r, 0.0), (r, 0.14), (r * 0.94, 0.17)], (0.0, 0.0, 0.0), "Dark", 20)
    kit.lathe([(r * 0.86, 0.16), (r * 0.86, 1.22)], (0.0, 0.0, 0.0), "Red", 20, smooth=False)
    kit.lathe([(r * 0.93, 1.20), (r * 1.0, 1.24), (r * 1.0, 1.31), (r * 0.94, 1.34)], (0.0, 0.0, 0.0), "RedDark", 20)
    kit.lathe([(r * 0.96, 1.33), (r * 0.88, 1.42), (r * 0.60, 1.50), (r * 0.22, 1.545)], (0.0, 0.0, 0.0), "Red", 20)
    kit.ball(0.045, (0.0, 0.0, 1.56), "RedDark", 1)
    front = -r * 0.86
    kit.box((0.32, 0.07, 0.085), (0.0, front + 0.005, 1.10), "RedDark", 0.012)
    kit.box((0.25, 0.03, 0.032), (0.0, front - 0.028, 1.098), "Dark", 0.0)
    kit.box((0.34, 0.09, 0.03), (0.0, front - 0.006, 1.155), "Red", 0.006, (0.25, 0.0, 0.0))
    kit.box((0.23, 0.04, 0.21), (0.0, front + 0.012, 0.88), "White", 0.008)
    for i in range(4):
        kit.box((0.165, 0.008, 0.018), (0.0, front - 0.012, 0.945 - i * 0.043), "Ink", 0.0)
    kit.box((0.38, 0.045, 0.44), (0.0, front + 0.025, 0.47), "RedDark", 0.012)
    kit.ball(0.024, (0.13, front - 0.008, 0.47), "Brass", 1)
    # A golden horn, and a letter that wouldn't quite go in.
    kit.ring(0.045, 0.012, (0.0, front - 0.012, 0.735), "Brass", (12, 5), (math.pi / 2, 0.0, 0.0))
    kit.box((0.15, 0.10, 0.008), (0.03, front - 0.055, 1.102), "Paper", 0.0, (0.18, 0.0, 0.10))
    return kit.parts


# ---------------------------------------------------------------------------
# In the way
# ---------------------------------------------------------------------------


def build_bench(pal: Palette) -> Objects:
    kit = Kit(pal)
    w, d = BENCH
    for x in (-w / 2 + 0.16, 0.0, w / 2 - 0.16):
        kit.wire([(x, -d / 2 + 0.05, 0.0), (x, -d / 2 + 0.09, 0.22), (x, -d / 2 + 0.05, 0.44)], 0.022, "IronGreen")
        kit.wire([(x, d / 2 - 0.02, 0.0), (x, d / 2 - 0.10, 0.24), (x, d / 2 - 0.09, 0.44), (x, d / 2 - 0.01, 0.92)], 0.022, "IronGreen")
        kit.rod((x, -d / 2 + 0.05, 0.43), (x, d / 2 - 0.09, 0.43), 0.020, "IronGreen")
    for x in (-w / 2 + 0.16, w / 2 - 0.16):
        kit.wire([(x, -d / 2 + 0.05, 0.44), (x, -d / 2 + 0.04, 0.62), (x, -d / 2 + 0.12, 0.68), (x, d / 2 - 0.06, 0.66)], 0.020, "IronGreen")
        kit.ring(0.055, 0.013, (x, -d / 2 + 0.07, 0.30), "IronGreen", (10, 4), (0.0, math.pi / 2, 0.0))
    for i in range(4):
        kit.box((w, 0.095, 0.036), (0.0, -d / 2 + 0.09 + i * 0.112, 0.462), "TimberLight" if i % 2 else "Timber", 0.010)
    for i in range(3):
        kit.box((w, 0.034, 0.095), (0.0, d / 2 - 0.095 + i * 0.026, 0.60 + i * 0.125), "Timber" if i % 2 else "TimberLight", 0.010, (math.radians(-11), 0.0, 0.0))
    # Someone forgot their newspaper.
    kit.box((0.26, 0.19, 0.020), (-0.48, -0.05, 0.492), "Paper", 0.0, (0.0, 0.0, 0.35))
    for i in range(3):
        kit.box((0.18, 0.018, 0.004), (-0.48 + 0.018 * (1 - i), -0.05 + 0.05 * (i - 1), 0.503), "Ink", 0.0, (0.0, 0.0, 0.35))
    return kit.parts


def _bistro_chair(kit: Kit, x: float, turn: float, color: str) -> None:
    """Facing +X before it's turned."""
    start = len(kit.parts)
    for sx, sy in ((-1, -1), (-1, 1), (1, -1), (1, 1)):
        kit.rod((sx * 0.165, sy * 0.165, 0.0), (sx * 0.13, sy * 0.13, 0.45), 0.013, "Iron", 5)
    kit.lathe([(0.185, 0.435), (0.195, 0.46), (0.180, 0.475)], (0.0, 0.0, 0.0), color, 14)
    kit.wire([(-0.13, -0.13, 0.45), (-0.185, -0.14, 0.72), (-0.20, -0.08, 0.86), (-0.205, 0.0, 0.89), (-0.20, 0.08, 0.86), (-0.185, 0.14, 0.72), (-0.13, 0.13, 0.45)], 0.014, "Iron", 5)
    for y in (-0.055, 0.055):
        kit.rod((-0.145, y, 0.46), (-0.200, y, 0.865), 0.010, "Iron", 5)
    kit.turned(start, moved(x, 0.0, 0.0, turn))


def build_cafe_table(pal: Palette) -> Objects:
    """A round table laid for two, with a chair on either side: 1.6 by 1.1 m."""
    kit = Kit(pal)
    kit.lathe([(0.21, 0.0), (0.19, 0.03), (0.04, 0.07), (0.032, 0.68)], (0.0, 0.0, 0.0), "Iron", 12)
    kit.lathe([(0.415, 0.70), (0.415, 0.735)], (0.0, 0.0, 0.0), "TimberLight", 24)
    # A checked cloth, hanging over the edge.
    kit.lathe([(0.442, 0.575), (0.430, 0.735), (0.418, 0.750)], (0.0, 0.0, 0.0), "White", 24)
    for i in range(12):
        a = TAU * i / 12
        kit.box((0.012, 0.110, 0.045), (math.cos(a) * 0.434, math.sin(a) * 0.434, 0.655), "Red", 0.0, (0.0, 0.0, a))
    side = 0.112
    for i in range(-3, 4):
        for j in range(-3, 4):
            if (i + j) % 2 == 0 and math.hypot(i, j) * side + side * 0.6 < 0.42:
                kit.box((side, side, 0.004), (i * side, j * side, 0.7525), "Red", 0.0)
    for x, y, turn in ((-0.20, -0.10, 0.4), (0.21, 0.07, 2.6)):
        kit.lathe([(0.050, 0.755), (0.080, 0.768), (0.076, 0.770)], (x, y, 0.0), "White", 14)
        kit.lathe([(0.026, 0.768), (0.046, 0.800), (0.047, 0.830), (0.040, 0.830), (0.038, 0.818)], (x, y, 0.0), "White", 12)
        kit.lathe([(0.038, 0.812), (0.038, 0.821)], (x, y, 0.0), "Coffee", 12)
        kit.ring(0.017, 0.006, (x + math.cos(turn) * 0.056, y + math.sin(turn) * 0.056, 0.803), "White", (8, 4), (math.pi / 2, 0.0, turn))
    kit.lathe([(0.030, 0.755), (0.042, 0.80), (0.020, 0.85), (0.026, 0.875)], (0.02, 0.17, 0.0), "Teal", 10)
    _bouquet(kit, (0.02, 0.17, 0.90), 0.070, ("PetalYellow", "PetalWhite"), 71, 5, 0.036)
    kit.ball((0.060, 0.036, 0.026), (0.03, -0.20, 0.778), "Crust", 1)
    _bistro_chair(kit, -CAFE[0] / 2 + 0.215, 0.12, "Teal")
    _bistro_chair(kit, CAFE[0] / 2 - 0.215, math.pi - 0.15, "Mustard")
    return kit.parts


def _pile(kit: Kit, at: Point, size: tuple[float, float], radius: float, color: str, seed: int) -> None:
    """Fruit in two layers, filling a rectangle."""
    rng = random.Random(seed)
    for layer in range(2):
        w, d = size[0] - layer * radius * 2, size[1] - layer * radius * 2
        nx, ny = max(1, int(w / (radius * 2.05))), max(1, int(d / (radius * 2.05)))
        for i in range(nx):
            for j in range(ny):
                x = at[0] + (i - (nx - 1) / 2) * radius * 2.05 + rng.uniform(-0.006, 0.006)
                y = at[1] + (j - (ny - 1) / 2) * radius * 2.05 + rng.uniform(-0.006, 0.006)
                kit.ball(radius, (x, y, at[2] + radius * (0.8 + layer * 1.35)), color, 1)


def _crate(kit: Kit, at: Point, size: Point, wood: str = "TimberLight") -> None:
    """An open slatted crate standing on `at`."""
    x, y, z = at
    w, d, h = size
    kit.box((w - 0.02, d - 0.02, 0.02), (x, y, z + 0.02), "TimberDark", 0.0)
    for side in (-1.0, 1.0):
        for k in range(2):
            level = z + h * (0.27 + 0.48 * k)
            kit.box((w, 0.018, h * 0.40), (x, y + side * (d / 2 - 0.009), level), wood, 0.004)
            kit.box((0.018, d, h * 0.40), (x + side * (w / 2 - 0.009), y, level), wood, 0.004)
        for other in (-1.0, 1.0):
            kit.box((0.035, 0.035, h), (x + side * (w / 2 - 0.028), y + other * (d / 2 - 0.028), z + h / 2), "Timber", 0.0)


def _wheel(kit: Kit, at: Point, radius: float, spokes: int, color: str, rim: float = 0.026) -> None:
    """A wheel that rolls along X."""
    x, y, z = at
    kit.ring(radius, rim, at, color, (20, 5), (math.pi / 2, 0.0, 0.0))
    kit.tube(rim * 1.9, 0.10, at, "TimberDark", 8, (math.pi / 2, 0.0, 0.0))
    for i in range(spokes):
        a = TAU * i / spokes
        kit.rod(at, (x + math.cos(a) * radius, y, z + math.sin(a) * radius), rim * 0.55, color, 4)


def build_fruit_cart(pal: Palette) -> Objects:
    """1.9 by 1 m, its handles at the left."""
    kit = Kit(pal)
    w, d = CART
    kit.box((w - 0.42, d - 0.22, 0.09), (0.14, 0.0, 0.56), "Green", 0.012)
    for side in (-1.0, 1.0):
        kit.box((w - 0.40, 0.04, 0.20), (0.14, side * (d / 2 - 0.12), 0.68), "Green", 0.008)
        kit.box((w - 0.42, 0.012, 0.035), (0.14, side * (d / 2 - 0.096), 0.70), "Mustard", 0.0)
        kit.wire([(-0.56, side * 0.30, 0.58), (-0.78, side * 0.29, 0.66), (-0.94, side * 0.28, 0.74)], 0.024, "Timber")
        _wheel(kit, (0.30, side * (d / 2 - 0.045), 0.36), 0.335, 10, "Red")
    kit.rod((0.30, -d / 2 + 0.03, 0.36), (0.30, d / 2 - 0.03, 0.36), 0.026, "Iron")
    kit.rod((-0.94, -0.28, 0.74), (-0.94, 0.28, 0.74), 0.020, "Timber")
    kit.rod((-0.44, 0.0, 0.52), (-0.50, 0.0, 0.0), 0.030, "Timber")
    for x, fruit, seed in ((-0.36, "Apple", 1), (0.14, "Orange", 2), (0.64, "Lemon", 3)):
        _crate(kit, (x, -0.15, 0.62), (0.46, 0.42, 0.17))
        _pile(kit, (x, -0.15, 0.67), (0.40, 0.36), 0.050, fruit, seed)
    for i in range(5):
        kit.ball((0.13, 0.115, 0.112), (-0.42 + i * 0.27, 0.23, 0.74), "Melon", 2)
        kit.ring(0.118, 0.008, (-0.42 + i * 0.27, 0.23, 0.74), "LeafLight", (14, 4), (math.pi / 2, 0.0, 0.3))
    # A price on a stick.
    kit.rod((0.88, -0.20, 0.62), (0.88, -0.20, 1.16), 0.012, "Timber", 5)
    kit.box((0.24, 0.018, 0.17), (0.84, -0.215, 1.16), "Slab", 0.0)
    kit.box((0.13, 0.008, 0.022), (0.84, -0.227, 1.19), "Paper", 0.0)
    kit.box((0.09, 0.008, 0.022), (0.84, -0.227, 1.135), "PaperYellow", 0.0)
    return kit.parts


def build_street_lamp(pal: Palette) -> Objects:
    """3.2 m tall and thin enough to walk past, with a basket of flowers."""
    kit = Kit(pal)
    kit.lathe([(0.12, 0.0), (0.12, 0.10), (0.095, 0.13), (0.085, 0.42), (0.060, 0.50), (0.045, 0.54)], (0.0, 0.0, 0.0), "IronGreen", 10)
    kit.lathe([(0.042, 0.52), (0.030, 2.52)], (0.0, 0.0, 0.0), "IronGreen", 8)
    for z, r in ((0.90, 0.052), (1.95, 0.046), (2.50, 0.055)):
        kit.lathe([(r * 0.8, z - 0.02), (r, z), (r * 0.8, z + 0.02)], (0.0, 0.0, 0.0), "Brass", 10)
    kit.rod((-0.24, 0.0, 2.18), (0.24, 0.0, 2.18), 0.014, "IronGreen")
    for side in (-1.0, 1.0):
        kit.ball(0.028, (side * 0.25, 0.0, 2.18), "Brass", 1)
        kit.wire([(side * 0.03, 0.0, 2.02), (side * 0.12, 0.0, 2.05), (side * 0.17, 0.0, 2.17)], 0.010, "IronGreen", 5)
    # The lantern: a glass cage under a hat.
    kit.lathe([(0.05, 2.52), (0.105, 2.60)], (0.0, 0.0, 0.0), "IronGreen", 6)
    kit.lathe([(0.095, 2.60), (0.150, 2.92)], (0.0, 0.0, 0.0), "Lamplight", 6)
    for i in range(6):
        a = TAU * i / 6
        kit.rod((math.cos(a) * 0.104, math.sin(a) * 0.104, 2.59), (math.cos(a) * 0.162, math.sin(a) * 0.162, 2.93), 0.011, "IronGreen", 4)
    kit.lathe([(0.205, 2.92), (0.200, 2.95), (0.110, 3.05), (0.050, 3.09), (0.040, 3.13)], (0.0, 0.0, 0.0), "IronGreen", 6)
    kit.ball(0.035, (0.0, 0.0, 3.155), "Brass", 1)
    # Flowers hanging from one arm.
    kit.rod((-0.20, 0.0, 2.18), (-0.20, 0.0, 1.98), 0.006, "Iron", 4)
    kit.lathe([(0.03, 1.80), (0.10, 1.85), (0.12, 1.92)], (-0.20, 0.0, 0.0), "Wicker", 10)
    _bouquet(kit, (-0.20, 0.0, 1.90), 0.13, ("PetalPink", "PetalViolet", "PetalWhite"), 80, 7, 0.046)
    return kit.parts


def build_street_tree(pal: Palette) -> Objects:
    """Its crown is as big as `CROWN` in `square.rs`, as that decides who it hides."""
    kit = Kit(pal)
    # A square of soil with an iron grate round it.
    kit.box((1.10, 1.10, 0.03), (0.0, 0.0, 0.010), "Soil", 0.0)
    for side in (-1.0, 1.0):
        kit.box((1.20, 0.07, 0.05), (0.0, side * 0.565, 0.018), "StoneDark", 0.008)
        kit.box((0.07, 1.20, 0.05), (side * 0.565, 0.0, 0.018), "StoneDark", 0.008)
    trunk = [(0.27, 0.0, 0.0, 0.0), (0.20, 0.35, 0.01, 0.0), (0.165, 1.0, 0.04, 0.02), (0.150, 1.7, 0.02, 0.05), (0.135, 2.3, 0.0, 0.02), (0.09, 2.8, 0.0, 0.0)]
    rings = [[(dx + math.cos(TAU * i / 9) * r, dy + math.sin(TAU * i / 9) * r, z) for i in range(9)] for r, z, dx, dy in trunk]
    kit.parts.append(make_mesh_object("Trunk", loft_profiles(rings), pal["Bark"]))
    for a, up in ((0.4, 2.75), (2.3, 2.85), (4.2, 2.70), (5.4, 2.9)):
        kit.rod((0.02, 0.04, 1.85), (math.cos(a) * 0.78, math.sin(a) * 0.78, up), (0.085, 0.040), "Bark", 6)
    rx, ry, rz = CROWN
    middle = Vector((0.0, 0.0, CROWN_HEIGHT))
    rng = random.Random(12)
    kit.bush((rx * 0.72, ry * 0.72, rz * 0.80), tuple(middle), "Leaf", 13, 0.14)
    # Clumps round it, lighter on top.
    for count, tilt, size, colors in (
        (8, -0.22, 0.50, ("LeafDark", "Leaf")),
        (7, 0.22, 0.52, ("Leaf", "LeafLight")),
        (4, 0.72, 0.50, ("LeafLight", "Leaf")),
    ):
        for i in range(count):
            a = TAU * (i + rng.uniform(-0.18, 0.18)) / count + tilt * 3.0
            out = math.cos(tilt)
            at = middle + Vector((math.cos(a) * rx * 0.66 * out, math.sin(a) * ry * 0.66 * out, rz * 0.92 * math.sin(tilt)))
            swell = size * rng.uniform(0.90, 1.08)
            kit.bush((swell, swell, swell * 0.74), tuple(at), colors[i % 2], 100 + count * 10 + i, 0.17)
    # Blossom.
    for i in range(46):
        a, tilt = rng.uniform(0.0, TAU), rng.uniform(-0.15, 1.25)
        out = Vector((math.cos(a) * math.cos(tilt) * rx, math.sin(a) * math.cos(tilt) * ry, math.sin(tilt) * rz))
        size = rng.uniform(0.045, 0.075)
        kit.ball((size, size, size * 0.8), tuple(middle + out * 0.985), "PetalWhite" if i % 3 else "PetalPink", 1, smooth=False)
    return kit.parts


# ---------------------------------------------------------------------------
# Round the square
# ---------------------------------------------------------------------------


def _arch_stones(kit: Kit, half: float, spring: float, size: float, y: tuple[float, float], count: int) -> None:
    for i in range(count):
        a0, a1 = math.pi * (i + 0.05) / count, math.pi * (i + 0.95) / count
        key = i == count // 2
        out = size * (1.35 if key else 1.0)
        rim = [(-math.cos(a) * (half + r), spring + math.sin(a) * (half + r)) for a, r in ((a0, 0.0), (a1, 0.0), (a1, out), (a0, out))]
        front = y[0] - (0.03 if key else 0.0)
        kit.prism(rim, (front, y[1]), "StoneLight" if i % 2 == 0 else "Stone")


def build_archway(pal: Palette) -> Objects:
    """A gatehouse with a way through it, 1.9 m wide and 1.9 m deep. Its front is at `y = 0`, and the
    end of it is dark, so nobody sees where newcomers come from."""
    kit = Kit(pal)
    half, deep = GATE_HALF_WIDTH, GATE_DEPTH + 0.25
    spring, wall = 1.55, 0.50
    top = 3.15
    rng = random.Random(21)
    for side in (-1.0, 1.0):
        middle = side * (half + wall / 2)
        kit.box((wall - 0.03, deep - 0.03, spring + 0.05), (middle, deep / 2, (spring + 0.05) / 2), "StoneDark", 0.0)
        rows = 5
        for row in range(rows):
            tall = spring / rows
            split = 0.6 if row % 2 else 0.4
            x0, x1 = side * half, side * (half + wall)
            for a, b in ((x0, lerp(x0, x1, split)), (lerp(x0, x1, split), x1)):
                color = rng.choice(("Stone", "Stone", "StoneLight"))
                kit.box((abs(b - a) - 0.018, 0.40, tall - 0.018), ((a + b) / 2, 0.19, tall * (row + 0.5)), color, 0.020)
        kit.box((wall + 0.08, 0.50, 0.09), (middle, 0.20, spring + 0.03), "StoneLight", 0.018)
    # The wall over the arch, as a row of blocks from it to the top.
    steps = 14
    for i in range(steps):
        a0, a1 = math.pi * i / steps, math.pi * (i + 1) / steps
        x0, x1 = -math.cos(a0) * half, -math.cos(a1) * half
        z0, z1 = spring + math.sin(a0) * half, spring + math.sin(a1) * half
        kit.prism([(x0, z0), (x1, z1), (x1, top), (x0, top)], (0.06, deep), "StoneDark")
        kit.prism([(x0, max(z0, spring) + 0.05), (x1, max(z1, spring) + 0.05), (x1, top - 0.02), (x0, top - 0.02)], (0.03, 0.07), "Stone")
    for side in (-1.0, 1.0):
        kit.box((wall, deep - 0.05, top - spring - 0.08), (side * (half + wall / 2), deep / 2 + 0.02, (top + spring + 0.08) / 2), "Stone", 0.0)
        for row in range(4):
            tall = (top - spring - 0.08) / 4
            wide = wall * (0.80 if row % 2 else 0.98)
            kit.box((wide, 0.05, tall - 0.03), (side * (half + wall - wide / 2), 0.03, spring + 0.08 + tall * (row + 0.5)), "StoneLight" if row % 2 else "Stone", 0.012)
    _arch_stones(kit, half, spring + 0.02, 0.24, (-0.02, 0.30), 11)
    # Darkness at the end of it.
    kit.box((half * 2 + 0.1, 0.03, spring + half + 0.1), (0.0, deep - 0.02, (spring + half + 0.1) / 2), "Dark", 0.0)
    # A tiled roof on it.
    total = half + wall
    kit.box((total * 2 + 0.14, deep + 0.10, 0.10), (0.0, deep / 2, top + 0.04), "StoneLight", 0.015)
    _gable_roof(kit, total + 0.10, (-0.10, deep + 0.10), top + 0.09, 0.62, ("Tile", "TileDark"), 5, 31)
    # A lantern hanging in the arch.
    kit.rod((0.0, 0.42, spring + half - 0.02), (0.0, 0.42, spring + half - 0.30), 0.010, "Iron", 4)
    kit.lathe([(0.055, 0.0), (0.085, 0.17)], (0.0, 0.42, spring + half - 0.52), "Lamplight", 6)
    kit.lathe([(0.115, 0.17), (0.030, 0.25)], (0.0, 0.42, spring + half - 0.52), "Iron", 6)
    kit.lathe([(0.065, -0.02), (0.065, 0.01)], (0.0, 0.42, spring + half - 0.52), "Iron", 6)
    # Ivy up one side.
    for i in range(9):
        z = 0.15 + i * 0.27
        x = half + wall * (0.62 + 0.25 * math.sin(i * 1.7))
        kit.bush((0.15, 0.06, 0.15), (x, -0.03, z), "Leaf" if i % 3 else "LeafLight", 90 + i, 0.30, 1)
    return kit.parts


def _gable_roof(
    kit: Kit,
    half: float,
    y: tuple[float, float],
    base: float,
    rise: float,
    colors: tuple[str, str],
    rows: int,
    seed: int,
) -> None:
    """Rows of tiles on both slopes, to a ridge along X."""
    rng = random.Random(seed)
    middle = (y[0] + y[1]) / 2
    kit.prism([(-half + 0.04, base), (half - 0.04, base), (half - 0.04, base + 0.02), (-half + 0.04, base + 0.02)], y, colors[1])
    for side in (-1.0, 1.0):
        edge = y[0] if side < 0.0 else y[1]
        core: list[Point] = [(-half + 0.03, edge, base), (half - 0.03, edge, base), (half - 0.03, middle, base + rise), (-half + 0.03, middle, base + rise)]
        kit.sheet(core, (0.0, 0.0, 0.02), colors[1])
        count = max(3, round(half * 2 / 0.30))
        for row in range(rows):
            t0, t1 = row / rows, (row + 1) / rows
            y0, y1 = lerp(edge, middle, t0), lerp(edge, middle, t1)
            z0, z1 = base + rise * t0, base + rise * t1
            shift = 0.5 if row % 2 else 0.0
            for i in range(count + (1 if shift else 0)):
                x0 = max(-half, -half + (i - shift) * half * 2 / count)
                x1 = min(half, -half + (i + 1 - shift) * half * 2 / count)
                if x1 - x0 < 0.02:
                    continue
                lift = 0.045 + rng.uniform(0.0, 0.012)
                tile: list[Point] = [(x0 + 0.008, y0 + side * 0.03, z0 + lift - 0.02), (x1 - 0.008, y0 + side * 0.03, z0 + lift - 0.02), (x1 - 0.008, y1, z1 + 0.025), (x0 + 0.008, y1, z1 + 0.025)]
                kit.sheet(tile, (0.0, 0.0, 0.028), colors[1] if rng.random() < 0.30 else colors[0])
    kit.box((half * 2 + 0.04, 0.16, 0.09), (0.0, middle, base + rise + 0.05), colors[1], 0.02)
    # The gables at both ends.
    for x in (-half + 0.10, half - 0.10):
        start = len(kit.parts)
        kit.prism([(y[0] + 0.10, base), (y[1] - 0.10, base), (middle, base + rise - 0.05)], (-0.02, 0.02), "TeamColor" if half > 1.5 else "Stone")
        kit.turned(start, Matrix.Translation((x, 0.0, 0.0)) @ Matrix(((0, 1, 0, 0), (1, 0, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))))


HOUSE_HALF = 1.5
HOUSE_DEPTH = 2.6


def _window(kit: Kit, x: float, z: float, w: float, h: float, frame: str = "White", shutters: str | None = None, box: bool = False, seed: int = 0) -> None:
    """In a wall whose front is at `y = 0`."""
    kit.box((w, 0.05, h), (x, 0.005, z), "Window" if seed % 3 == 0 else "Glass", 0.0)
    kit.box((0.035, 0.08, h), (x, -0.005, z), frame, 0.0)
    for level in (-0.16, 0.18):
        kit.box((w, 0.08, 0.030), (x, -0.005, z + h * level), frame, 0.0)
    for side in (-1.0, 1.0):
        kit.box((0.055, 0.10, h + 0.08), (x + side * w / 2, -0.010, z), frame, 0.006)
        if shutters:
            at = x + side * (w / 2 + 0.150)
            kit.box((0.215, 0.040, h + 0.02), (at, -0.025, z), shutters, 0.008)
            for i in range(5):
                kit.box((0.150, 0.014, 0.030), (at, -0.050, z - h * 0.36 + i * h * 0.18), "White", 0.0)
    kit.box((w + 0.12, 0.10, 0.055), (x, -0.012, z + h / 2 + 0.02), frame, 0.006)
    kit.box((w + 0.16, 0.17, 0.05), (x, -0.045, z - h / 2 - 0.02), "StoneLight", 0.008)
    if box:
        kit.box((w + 0.06, 0.16, 0.13), (x, -0.13, z - h / 2 - 0.03), "Terracotta", 0.010)
        rng = random.Random(seed)
        petals = ("PetalRed", "PetalPink", "PetalWhite", "PetalYellow", "PetalViolet")
        first = rng.randrange(5)
        for i in range(5):
            at_x = x - w / 2 + w * (i + 0.5) / 5
            kit.bush((0.085, 0.080, 0.075), (at_x, -0.14, z - h / 2 + 0.07), "Leaf", seed * 10 + i, 0.25, 1)
            kit.flower((at_x, -0.17, z - h / 2 + 0.135), 0.048, petals[(first + i % 2) % 5], i * 0.7)


def _door(kit: Kit, x: float, color: str, w: float = 0.72, h: float = 1.62) -> None:
    kit.box((w + 0.30, 0.40, 0.09), (x, -0.16, 0.045), "StoneDark", 0.012)
    kit.box((w + 0.16, 0.24, 0.09), (x, -0.10, 0.13), "Stone", 0.012)
    kit.box((w + 0.16, 0.09, h + 0.10), (x, -0.005, 0.17 + h / 2), "StoneLight", 0.010)
    kit.box((w, 0.06, h), (x, -0.035, 0.17 + h / 2), color, 0.008)
    for level, tall in ((0.27, 0.40), (0.72, 0.34)):
        for side in (-1.0, 1.0):
            kit.box((w * 0.34, 0.022, h * tall), (x + side * w * 0.21, -0.068, 0.17 + h * level), color, 0.008)
    kit.box((w * 0.80, 0.03, 0.17), (x, -0.052, 0.17 + h - 0.13), "Window", 0.0)
    kit.ball(0.032, (x + w * 0.36, -0.09, 0.17 + h * 0.46), "Brass", 1)


def _chimney(kit: Kit, x: float, y: float, z: float) -> None:
    kit.box((0.34, 0.34, 0.95), (x, y, z), "Brick", 0.012)
    kit.box((0.42, 0.42, 0.10), (x, y, z + 0.48), "StoneDark", 0.012)
    for side in (-1.0, 1.0):
        kit.tube((0.060, 0.050), 0.18, (x + side * 0.085, y, z + 0.61), "Terracotta", 8)


def build_house_timber(pal: Palette) -> Objects:
    """Half-timbered, its upper floor leaning out over the street. 3 m wide; its front is at `y = 0`."""
    kit = Kit(pal)
    half, deep = HOUSE_HALF, HOUSE_DEPTH
    kit.box((half * 2, deep, 0.30), (0.0, deep / 2, 0.15), "StoneDark", 0.012)
    kit.box((half * 2 - 0.04, deep, 1.66), (0.0, deep / 2, 1.12), "StoneLight", 0.0)
    rng = random.Random(33)
    for i in range(16):
        kit.box((rng.uniform(0.20, 0.32), 0.03, 0.12), (rng.uniform(-1.3, 1.3), 0.0, rng.uniform(0.42, 1.75)), "Stone", 0.008)
    low, high, out = 1.95, 3.66, -0.16
    kit.box((half * 2 + 0.02, deep + 0.12, high - low), (0.0, deep / 2 - 0.08, (low + high) / 2), "TeamColor", 0.0)
    kit.box((half * 2 + 0.08, 0.20, 0.15), (0.0, out + 0.06, low), "Timber", 0.012)
    for i in range(9):
        kit.box((0.10, 0.26, 0.10), (lerp(-half + 0.10, half - 0.10, i / 8), out + 0.10, low - 0.11), "TimberDark", 0.010)
    front = out + 0.005
    kit.box((half * 2 + 0.06, 0.09, 0.12), (0.0, front, high - 0.05), "Timber", 0.010)
    kit.box((half * 2 + 0.04, 0.07, 0.10), (0.0, front, low + 0.62), "Timber", 0.010)
    for x in (-half + 0.05, -0.52, 0.52, half - 0.05):
        kit.box((0.11, 0.08, high - low), (x, front, (low + high) / 2), "Timber", 0.010)
    for side in (-1.0, 1.0):
        for a, b in (((0.60, low + 0.66), (1.38, high - 0.10)), ((1.38, low + 0.08), (0.60, low + 0.58))):
            along = Vector((b[0] - a[0], 0.0, b[1] - a[1]))
            at = (side * (a[0] + b[0]) / 2, front + 0.005, (a[1] + b[1]) / 2)
            kit.box((0.085, 0.060, along.length), at, "Timber", 0.008, (0.0, side * math.atan2(along.x, along.z), 0.0))
    start = len(kit.parts)
    _window(kit, 0.0, 3.08, 0.72, 0.78, "White", None, True, 3)
    kit.turned(start, Matrix.Translation((0.0, out - 0.01, 0.0)))
    _door(kit, -0.72, "Green")
    _window(kit, 0.60, 1.18, 0.86, 0.76, "TimberDark", None, True, 6)
    _gable_roof(kit, half + 0.14, (-0.42, deep + 0.10), high + 0.02, 1.32, ("Tile", "TileDark"), 8, 34)
    _chimney(kit, 0.85, deep * 0.72, high + 1.10)
    # A hanging sign, with a boot on it.
    kit.rod((-0.16, 0.0, 1.78), (-0.16, -0.52, 1.78), 0.014, "Iron", 5)
    for y in (-0.16, -0.44):
        kit.rod((-0.16, y, 1.78), (-0.16, y, 1.68), 0.006, "Iron", 4)
    kit.box((0.035, 0.38, 0.30), (-0.16, -0.30, 1.53), "Mustard", 0.008)
    kit.box((0.050, 0.09, 0.17), (-0.16, -0.27, 1.55), "TimberDark", 0.010)
    kit.box((0.050, 0.19, 0.07), (-0.16, -0.32, 1.47), "TimberDark", 0.010)
    return kit.parts


def build_house_shutters(pal: Palette) -> Objects:
    """Tall and plastered, with shutters and flowers at its windows."""
    kit = Kit(pal)
    half, deep, high = HOUSE_HALF, HOUSE_DEPTH, 4.05
    kit.box((half * 2, deep, 0.34), (0.0, deep / 2 - 0.02, 0.17), "Stone", 0.012)
    kit.box((half * 2 - 0.04, deep, high - 0.3), (0.0, deep / 2, (high + 0.3) / 2), "TeamColor", 0.0)
    for side in (-1.0, 1.0):
        for i in range(11):
            wide = 0.28 if i % 2 else 0.19
            kit.box((wide, 0.05, 0.30), (side * (half - wide / 2), 0.0, 0.52 + i * 0.335), "StoneLight", 0.008)
    kit.box((half * 2 + 0.04, 0.12, 0.10), (0.0, -0.01, 2.10), "StoneLight", 0.012)
    kit.box((half * 2 + 0.10, 0.20, 0.13), (0.0, -0.03, high - 0.02), "StoneLight", 0.016)
    _door(kit, 0.70, "Blue")
    _window(kit, -0.52, 1.20, 0.58, 0.88, "White", "Teal", True, 12)
    for i, x in enumerate((-0.68, 0.68)):
        _window(kit, x, 2.98, 0.52, 0.96, "White", "Teal", True, 14 + i)
    _gable_roof(kit, half + 0.10, (-0.24, deep + 0.10), high + 0.04, 1.12, ("Slate", "SlateDark"), 7, 41)
    _chimney(kit, -0.80, deep * 0.70, high + 0.95)
    # A dormer in the roof.
    kit.box((0.62, 0.70, 0.60), (0.0, 0.42, high + 0.42), "TeamColor", 0.0)
    start = len(kit.parts)
    _window(kit, 0.0, 0.0, 0.34, 0.36, "White", None, False, 3)
    kit.turned(start, Matrix.Translation((0.0, 0.07, high + 0.46)))
    kit.prism([(-0.42, high + 0.70), (0.42, high + 0.70), (0.0, high + 1.02)], (-0.02, 0.95), "SlateDark")
    # A lamp by the door.
    kit.rod((0.18, -0.02, 1.72), (0.18, -0.20, 1.78), 0.012, "Iron", 5)
    kit.lathe([(0.035, 0.0), (0.055, 0.14)], (0.18, -0.21, 1.58), "Lamplight", 6)
    kit.lathe([(0.075, 0.14), (0.02, 0.20)], (0.18, -0.21, 1.58), "Iron", 6)
    return kit.parts


def build_house_shop(pal: Palette) -> Objects:
    """A hat shop, with an awning over its window and hats in it."""
    kit = Kit(pal)
    half, deep, high = HOUSE_HALF, HOUSE_DEPTH, 3.78
    kit.box((half * 2 - 0.02, deep, high), (0.0, deep / 2, high / 2), "Brick", 0.0)
    rng = random.Random(51)
    for i in range(34):
        kit.box((0.20, 0.02, 0.075), (rng.uniform(-1.36, 1.36), 0.0, rng.uniform(2.3, 3.6)), "TileDark" if i % 2 else "Terracotta", 0.0)
    # The shop front, in painted wood.
    kit.box((half * 2, 0.10, 2.02), (0.0, -0.02, 1.01), "TeamColor", 0.010)
    kit.box((half * 2 + 0.04, 0.16, 0.12), (0.0, -0.04, 0.06), "StoneDark", 0.012)
    for x in (-half + 0.08, 0.42, half - 0.08):
        kit.box((0.13, 0.08, 1.92), (x, -0.08, 0.98), "White", 0.010)
    kit.box((1.62, 0.06, 1.02), (-0.50, -0.05, 1.20), "Window", 0.0)
    kit.box((1.70, 0.24, 0.07), (-0.50, -0.14, 0.67), "TimberLight", 0.010)
    for x in (-1.04, -0.50, 0.04):
        kit.rod((x, -0.17, 0.70), (x, -0.17, 0.96), 0.014, "Brass", 6)
        kit.tube(0.075, 0.02, (x, -0.17, 0.965), "Brass", 10)
        hat = len(kit.parts)
        kit.parts += build_figure_hat(pal)
        kit.turned(hat, moved(x, -0.17, 0.975, 0.4, 0.80))
    kit.box((1.62, 0.05, 0.030), (-0.50, -0.085, 1.44), "White", 0.0)
    door = len(kit.parts)
    _door(kit, 0.94, "RedDark", 0.66, 1.58)
    kit.turned(door, Matrix.Translation((0.0, -0.065, 0.0)))
    # The sign over it, and the awning.
    kit.box((half * 2 + 0.06, 0.16, 0.34), (0.0, -0.06, 2.18), "GreenDark", 0.014)
    for i in range(7):
        kit.box((0.16, 0.02, 0.16 if i % 2 else 0.12), (-0.90 + i * 0.30, -0.15, 2.18), "Brass", 0.006)
    awning = len(kit.parts)
    kit.stripes(0.90, [(0.0, -0.66, 1.62), (0.0, -0.09, 1.96)], ("Mustard", "White"), 8, (0.0, 0.0, 0.028))
    for i in range(8):
        x = lerp(-0.90, 0.90, (i + 0.5) / 8)
        kit.box((0.215, 0.022, 0.13), (x, -0.665, 1.575), ("Mustard", "White")[i % 2], 0.006)
    kit.turned(awning, Matrix.Translation((-0.50, 0.0, 0.0)))
    for i, x in enumerate((-0.74, 0.74)):
        _window(kit, x, 2.98, 0.60, 0.82, "White", None, i == 0, 21 + i)
    kit.box((half * 2 + 0.10, 0.20, 0.13), (0.0, -0.03, high - 0.02), "StoneLight", 0.016)
    _gable_roof(kit, half + 0.10, (-0.24, deep + 0.10), high + 0.04, 1.22, ("Tile", "TileDark"), 7, 52)
    _chimney(kit, -0.85, deep * 0.72, high + 1.0)
    # A giant bowler on a bracket.
    kit.rod((1.10, 0.0, 2.62), (1.10, -0.50, 2.62), 0.016, "Iron", 5)
    hat = len(kit.parts)
    kit.parts += build_figure_hat(pal)
    kit.turned(hat, moved(1.10, -0.42, 2.64, 0.0, 1.35))
    return kit.parts


def build_town_hall(pal: Palette) -> Objects:
    """Between the two gates at the back: 3 m wide, with a clock over a big door."""
    kit = Kit(pal)
    half, deep, high = 1.5, 2.6, 3.0
    kit.box((half * 2, deep, high), (0.0, deep / 2, high / 2), "Plaster", 0.0)
    kit.box((half * 2 + 0.06, deep, 0.40), (0.0, deep / 2 - 0.03, 0.20), "Stone", 0.012)
    for x in (-half + 0.13, -0.68, 0.68, half - 0.13):
        kit.box((0.24, 0.16, 0.16), (x, -0.06, 0.48), "StoneLight", 0.012)
        kit.box((0.18, 0.12, 2.10), (x, -0.05, 1.58), "StoneLight", 0.010)
        kit.box((0.26, 0.18, 0.14), (x, -0.06, 2.68), "StoneLight", 0.012)
    kit.box((half * 2 + 0.16, 0.30, 0.18), (0.0, -0.05, 2.84), "StoneLight", 0.018)
    kit.box((half * 2 + 0.24, 0.36, 0.08), (0.0, -0.06, 2.97), "Stone", 0.012)
    # A double door under an arch, up two steps.
    kit.box((1.30, 0.60, 0.10), (0.0, -0.20, 0.05), "Stone", 0.012)
    kit.box((1.12, 0.40, 0.10), (0.0, -0.14, 0.15), "StoneLight", 0.012)
    for side in (-1.0, 1.0):
        kit.box((0.42, 0.07, 1.42), (side * 0.215, -0.03, 0.91), "Timber", 0.010)
        for z in (0.55, 1.05):
            kit.box((0.28, 0.03, 0.36), (side * 0.215, -0.070, z), "TimberLight", 0.010)
        kit.ring(0.045, 0.010, (side * 0.075, -0.085, 0.92), "Brass", (10, 4), (math.pi / 2, 0.0, 0.0))
    _arch_stones(kit, 0.45, 1.62, 0.14, (-0.08, 0.05), 9)
    kit.prism([(-math.cos(math.pi * i / 10) * 0.45, 1.62 + math.sin(math.pi * i / 10) * 0.45) for i in range(11)], (-0.04, 0.03), "Window")
    for x in (-1.03, 1.03):
        _window(kit, x, 1.62, 0.36, 1.10, "White", None, True, 24 + int(x * 3))
    # The clock's gable.
    base = 3.01
    kit.box((1.70, deep * 0.6, 1.10), (0.0, deep * 0.30, base + 0.55), "Plaster", 0.0)
    for side in (-1.0, 1.0):
        kit.box((0.16, 0.12, 1.10), (side * 0.80, -0.02, base + 0.55), "StoneLight", 0.010)
        kit.prism([(side * 0.86, base), (side * 1.38, base), (side * 1.10, base + 0.18), (side * 0.92, base + 0.62), (side * 0.86, base + 0.70)], (0.02, 0.20), "StoneLight")
        kit.ball(0.12, (side * 1.36, 0.10, base + 0.16), "StoneLight", 2)
    kit.tube(0.47, 0.08, (0.0, -0.03, base + 0.56), "StoneLight", 24, (math.pi / 2, 0.0, 0.0))
    kit.tube(0.40, 0.04, (0.0, -0.07, base + 0.56), "Paper", 24, (math.pi / 2, 0.0, 0.0))
    kit.ring(0.41, 0.025, (0.0, -0.085, base + 0.56), "Brass", (24, 5), (math.pi / 2, 0.0, 0.0))
    for i in range(12):
        a = TAU * i / 12
        long = 0.10 if i % 3 == 0 else 0.055
        r = 0.36 - long / 2
        kit.box((0.026, 0.02, long), (math.sin(a) * r, -0.095, base + 0.56 + math.cos(a) * r), "Ink", 0.0, (0.0, a, 0.0))
    # Ten past ten, as in every shop window.
    for angle, long, wide in ((math.radians(305), 0.19, 0.036), (math.radians(60), 0.28, 0.026)):
        at = (math.sin(angle) * long / 2, -0.105, base + 0.56 + math.cos(angle) * long / 2)
        kit.box((wide, 0.018, long), at, "Dark", 0.0, (0.0, angle, 0.0))
    kit.ball(0.034, (0.0, -0.110, base + 0.56), "Brass", 1)
    kit.box((1.90, deep * 0.64, 0.12), (0.0, deep * 0.30, base + 1.15), "StoneLight", 0.014)
    kit.prism([(-0.95, base + 1.21), (0.95, base + 1.21), (0.0, base + 1.80)], (-0.08, deep * 0.6), "Slate")
    return kit.parts


def build_hedge(pal: Palette) -> Objects:
    """A clipped hedge in a stone trough, 3 m long and 0.5 m deep."""
    kit = Kit(pal)
    kit.box((3.0, 0.52, 0.26), (0.0, 0.0, 0.13), "Stone", 0.018)
    kit.box((3.04, 0.58, 0.06), (0.0, 0.0, 0.27), "StoneLight", 0.014)
    rng = random.Random(61)
    count = 9
    for i in range(count):
        x = lerp(-1.34, 1.34, i / (count - 1))
        kit.bush((0.27, 0.24, 0.25), (x, rng.uniform(-0.02, 0.02), 0.45), ("Leaf", "LeafDark", "LeafLight")[i % 3], 610 + i, 0.18)
    petals = ("PetalPink", "PetalWhite", "PetalRed")
    for i in range(24):
        x = rng.uniform(-1.45, 1.45)
        y = rng.uniform(-0.20, 0.20)
        kit.flower((x, y, 0.715 - abs(y) * 0.55), 0.060, petals[i % 3], i * 0.5)
    for x in (-1.5, 1.5):
        kit.box((0.20, 0.62, 0.46), (x, 0.0, 0.23), "StoneLight", 0.02)
        kit.ball(0.13, (x, 0.0, 0.55), "Stone", 2)
    return kit.parts


# ---------------------------------------------------------------------------
# To look at
# ---------------------------------------------------------------------------


def build_barrel(pal: Palette) -> Objects:
    kit = Kit(pal)
    staves = 14
    for i in range(staves):
        a0, a1 = TAU * (i + 0.04) / staves, TAU * (i + 0.96) / staves
        rings = []
        for r, z in ((0.205, 0.0), (0.250, 0.17), (0.262, 0.33), (0.250, 0.49), (0.205, 0.66)):
            rings.append([(math.cos(a) * q, math.sin(a) * q, z) for a, q in ((a0, r), (a1, r), (a1, r - 0.03), (a0, r - 0.03))])
        color = ("Timber", "TimberLight", "Timber")[i % 3]
        kit.parts.append(make_mesh_object("Stave", loft_profiles(rings), pal[color]))
    for z, r in ((0.09, 0.232), (0.21, 0.258), (0.45, 0.258), (0.57, 0.232)):
        kit.lathe([(r, z - 0.02), (r + 0.004, z + 0.02)], (0.0, 0.0, 0.0), "Iron", staves)
    kit.tube(0.195, 0.03, (0.0, 0.0, 0.62), "TimberDark", staves)
    return kit.parts


def build_apple_crate(pal: Palette) -> Objects:
    """Two crates, the one on top full of apples."""
    kit = Kit(pal)
    _crate(kit, (0.0, 0.0, 0.0), (0.62, 0.44, 0.30), "Timber")
    start = len(kit.parts)
    _crate(kit, (0.0, 0.0, 0.0), (0.56, 0.42, 0.26))
    _pile(kit, (0.0, 0.0, 0.13), (0.48, 0.34), 0.052, "Apple", 7)
    kit.turned(start, moved(0.03, -0.01, 0.30, 0.16))
    kit.ball(0.052, (0.36, -0.16, 0.05), "Apple", 1)
    return kit.parts


def build_planter(pal: Palette) -> Objects:
    """A round clipped bush in a pot, 1.3 m tall."""
    kit = Kit(pal)
    kit.lathe([(0.17, 0.0), (0.25, 0.34), (0.28, 0.35), (0.28, 0.42), (0.24, 0.42)], (0.0, 0.0, 0.0), "Terracotta", 14)
    kit.tube(0.235, 0.02, (0.0, 0.0, 0.395), "Soil", 14)
    kit.rod((0.0, 0.0, 0.38), (0.01, 0.0, 0.86), 0.030, "Bark")
    kit.bush((0.30, 0.30, 0.30), (0.0, 0.0, 1.02), "Leaf", 72, 0.10)
    for i in range(7):
        a = TAU * i / 7
        kit.flower((math.cos(a) * 0.17, math.sin(a) * 0.17, 0.45), 0.046, ("PetalYellow", "PetalViolet")[i % 2], i * 0.9)
    return kit.parts


def build_flower_pots(pal: Palette) -> Objects:
    kit = Kit(pal)
    for i, (x, y, r, petals) in enumerate((
        (-0.24, 0.05, 0.13, ("PetalRed",)),
        (0.04, -0.07, 0.11, ("PetalYellow", "PetalWhite")),
        (0.27, 0.08, 0.14, ("PetalViolet", "PetalPink")),
    )):
        kit.lathe([(r * 0.68, 0.0), (r * 0.94, r * 1.45), (r * 1.08, r * 1.5), (r * 1.08, r * 1.85), (r * 0.9, r * 1.85)], (x, y, 0.0), "Terracotta", 12)
        _bouquet(kit, (x, y, r * 1.85), r * 1.25, petals, 730 + i, 7, 0.048)
    return kit.parts


def build_milk_churns(pal: Palette) -> Objects:
    kit = Kit(pal)
    for x, y in ((-0.19, 0.04), (0.19, -0.02)):
        kit.lathe(
            [(0.150, 0.0), (0.165, 0.03), (0.165, 0.40), (0.150, 0.46), (0.090, 0.55), (0.090, 0.62), (0.120, 0.63), (0.120, 0.68), (0.030, 0.70)],
            (x, y, 0.0),
            "Steel",
            16,
            smooth=False,
        )
        for side in (-1.0, 1.0):
            kit.ring(0.045, 0.010, (x + side * 0.155, y, 0.45), "Iron", (10, 4), (math.pi / 2, 0.0, 0.0))
        kit.lathe([(0.168, 0.11), (0.168, 0.14)], (x, y, 0.0), "Blue", 16)
    return kit.parts


def build_flour_sacks(pal: Palette) -> Objects:
    kit = Kit(pal)
    for i, (x, y, z, lean) in enumerate(((-0.24, 0.0, 0.0, 0.06), (0.22, 0.03, 0.0, -0.08), (0.0, 0.0, 0.40, 0.03))):
        start = len(kit.parts)
        kit.bush((0.23, 0.17, 0.25), (0.0, 0.0, 0.23), "Sack", 740 + i, 0.07)
        kit.tube((0.05, 0.10), 0.10, (0.0, 0.0, 0.50), "Sack", 8)
        kit.ring(0.055, 0.014, (0.0, 0.0, 0.465), "Timber", (10, 4))
        kit.box((0.16, 0.015, 0.10), (0.0, -0.165, 0.24), "Blue", 0.0, (0.1, 0.0, 0.0))
        kit.turned(start, Matrix.Translation((x, y, z)) @ Matrix.Rotation(lean, 4, "Y") @ Matrix.Scale(0.95 if i < 2 else 0.86, 4))
    return kit.parts


def build_bicycle(pal: Palette) -> Objects:
    """Leaning a little to the back, with a basket. 1.6 m long."""
    kit = Kit(pal)
    for x in (-0.50, 0.50):
        kit.ring(0.31, 0.020, (x, 0.0, 0.33), "Dark", (24, 5), (math.pi / 2, 0.0, 0.0))
        kit.ring(0.285, 0.010, (x, 0.0, 0.33), "Steel", (24, 4), (math.pi / 2, 0.0, 0.0))
        for i in range(8):
            a = TAU * i / 8
            kit.rod((x, 0.0, 0.33), (x + math.cos(a) * 0.29, 0.0, 0.33 + math.sin(a) * 0.29), 0.004, "Steel", 3)
        kit.tube(0.028, 0.09, (x, 0.0, 0.33), "Steel", 8, (math.pi / 2, 0.0, 0.0))
        fender = [(x + math.cos(a) * 0.345, 0.0, 0.33 + math.sin(a) * 0.345) for a in [math.radians(20 + 20 * k) for k in range(8)]]
        kit.wire(fender, 0.016, "Teal", 5)
    crank, seat, neck = (-0.06, 0.0, 0.31), (-0.20, 0.0, 0.78), (0.34, 0.0, 0.80)
    for a, b in ((crank, seat), (crank, neck), (seat, neck), ((-0.50, 0.0, 0.33), crank), ((-0.50, 0.0, 0.33), seat), (neck, (0.50, 0.0, 0.33))):
        kit.rod(a, b, 0.020, "Teal")
    kit.rod(seat, (-0.225, 0.0, 0.88), 0.014, "Steel")
    kit.ball((0.135, 0.075, 0.038), (-0.235, 0.0, 0.90), "TimberDark", 2)
    kit.rod(neck, (0.31, 0.0, 0.98), 0.016, "Steel")
    for side in (-1.0, 1.0):
        kit.wire([(0.31, 0.0, 0.98), (0.30, side * 0.16, 1.02), (0.19, side * 0.23, 1.0)], 0.013, "Steel")
        kit.rod((0.21, side * 0.222, 1.003), (0.12, side * 0.240, 0.985), 0.020, "TimberDark")
    kit.ring(0.085, 0.012, (-0.06, -0.035, 0.31), "Steel", (14, 4), (math.pi / 2, 0.0, 0.0))
    kit.rod((-0.06, -0.05, 0.31), (0.05, -0.05, 0.19), 0.011, "Steel")
    kit.box((0.09, 0.09, 0.022), (0.05, -0.09, 0.18), "Dark", 0.0)
    kit.box((0.25, 0.32, 0.20), (0.52, 0.0, 0.86), "Wicker", 0.030)
    for z in (0.80, 0.88):
        kit.box((0.262, 0.332, 0.018), (0.52, 0.0, z), "CrustDark", 0.0)
    for i in range(3):
        kit.rod((0.46 + i * 0.05, 0.04 - i * 0.05, 0.88), (0.42 + i * 0.09, 0.10 - i * 0.08, 1.22), (0.028, 0.024), "Crust", 6)
    kit.turned(0, Matrix.Rotation(math.radians(-9), 4, "X"))
    return kit.parts


def build_menu_board(pal: Palette) -> Objects:
    """A chalkboard on the pavement, 0.95 m tall."""
    kit = Kit(pal)
    for side in (-1.0, 1.0):
        start = len(kit.parts)
        kit.box((0.52, 0.030, 0.80), (0.0, 0.0, 0.50), "Slab", 0.0)
        for x in (-0.27, 0.27):
            kit.box((0.05, 0.045, 0.95), (x, 0.0, 0.475), "Timber", 0.008)
        for z in (0.12, 0.92):
            kit.box((0.54, 0.045, 0.05), (0.0, 0.0, z), "Timber", 0.008)
        if side < 0.0:
            for i, (wide, color) in enumerate(((0.30, "PaperYellow"), (0.36, "Paper"), (0.28, "Paper"), (0.34, "Paper"), (0.18, "PaperPink"))):
                kit.box((wide, 0.010, 0.028), (0.0, -0.019, 0.80 - i * 0.105), color, 0.0)
            kit.ring(0.055, 0.010, (0.0, -0.019, 0.26), "Paper", (12, 4), (math.pi / 2, 0.0, 0.0))
        kit.turned(start, Matrix.Translation((0.0, side * 0.17, 0.0)) @ Matrix.Rotation(math.radians(-side * 11), 4, "X"))
    return kit.parts


def build_signpost(pal: Palette) -> Objects:
    """Arms pointing every which way, 2.4 m tall."""
    kit = Kit(pal)
    kit.lathe([(0.16, 0.0), (0.15, 0.12), (0.09, 0.16)], (0.0, 0.0, 0.0), "StoneDark", 8)
    kit.tube((0.050, 0.042), 2.2, (0.0, 0.0, 1.20), "White", 10)
    for z in (0.45, 0.95):
        kit.tube(0.053, 0.16, (0.0, 0.0, z), "Ink", 10)
    kit.ball(0.075, (0.0, 0.0, 2.34), "Brass", 2)
    for z, turn, color, long in ((2.12, 0.25, "Green", 0.62), (1.90, 2.75, "Blue", 0.54), (1.68, -0.70, "Mustard", 0.58)):
        start = len(kit.parts)
        kit.prism([(0.03, z - 0.075), (long, z - 0.075), (long + 0.11, z), (long, z + 0.075), (0.03, z + 0.075)], (-0.016, 0.016), color)
        for y in (-0.021, 0.021):
            kit.box((long * 0.62, 0.008, 0.034), (long * 0.52, y, z), "White", 0.0)
        kit.turned(start, about_z(turn))
    return kit.parts


def build_water_pump(pal: Palette) -> Objects:
    """An iron pump over a stone trough."""
    kit = Kit(pal)
    kit.box((0.66, 0.44, 0.26), (0.0, -0.10, 0.13), "Stone", 0.018)
    kit.box((0.54, 0.32, 0.03), (0.0, -0.10, 0.255), "Water", 0.0)
    for side in (-1.0, 1.0):
        kit.box((0.70, 0.07, 0.07), (0.0, -0.10 + side * 0.195, 0.285), "StoneLight", 0.012)
        kit.box((0.07, 0.46, 0.07), (side * 0.315, -0.10, 0.285), "StoneLight", 0.012)
    kit.lathe([(0.115, 0.0), (0.110, 0.10), (0.075, 0.14), (0.070, 0.92), (0.100, 0.95), (0.100, 1.02), (0.050, 1.12), (0.025, 1.20)], (0.0, 0.22, 0.0), "Green", 12)
    kit.ball(0.034, (0.0, 0.22, 1.22), "Brass", 1)
    kit.wire([(0.0, 0.18, 0.80), (0.0, 0.02, 0.82), (0.0, -0.05, 0.76), (0.0, -0.05, 0.68)], 0.034, "Green")
    kit.wire([(0.0, 0.24, 0.98), (0.10, 0.30, 1.04), (0.30, 0.36, 0.86), (0.40, 0.38, 0.60)], 0.018, "Iron")
    kit.ball(0.034, (0.40, 0.38, 0.59), "Iron", 1)
    _bucket(kit, (0.44, -0.16, 0.0), 0.13, 0.24, "Steel")
    return kit.parts


def build_news_stand(pal: Palette) -> Objects:
    """A rack of papers and a pile of them, 1 m wide."""
    kit = Kit(pal)
    for x in (-0.45, 0.45):
        kit.box((0.05, 0.36, 0.05), (x, 0.0, 0.03), "Timber", 0.008)
        kit.box((0.05, 0.05, 1.12), (x, 0.13, 0.57), "Timber", 0.008)
    for row in range(3):
        z = 0.34 + row * 0.30
        kit.box((0.92, 0.09, 0.03), (0.0, 0.05 + row * 0.02, z - 0.13), "TimberLight", 0.0)
        for i in range(4):
            x = -0.33 + i * 0.22
            color = ("Paper", "PaperPink", "Paper", "PaperYellow")[(i + row) % 4]
            start = len(kit.parts)
            kit.box((0.185, 0.018, 0.23), (0.0, 0.0, 0.0), color, 0.0)
            kit.box((0.140, 0.006, 0.030), (0.0, -0.012, 0.075), "Ink", 0.0)
            kit.box((0.065, 0.006, 0.070), (-0.035, -0.012, 0.0), "Ink", 0.0)
            for line in range(3):
                kit.box((0.060, 0.006, 0.010), (0.042, -0.012, 0.025 - line * 0.025), "Ink", 0.0)
            kit.turned(start, Matrix.Translation((x, 0.07 + row * 0.02, z)) @ Matrix.Rotation(-0.20, 4, "X"))
    kit.box((1.02, 0.05, 0.19), (0.0, 0.13, 1.21), "Red", 0.012)
    kit.box((0.62, 0.012, 0.055), (0.0, 0.10, 1.21), "White", 0.0)
    for i in range(6):
        kit.box((0.30, 0.22, 0.026), (0.02 * math.sin(i * 2.0), -0.24, 0.016 + i * 0.027), "Paper", 0.0, (0.0, 0.0, 0.10 * math.sin(i * 3.1)))
    kit.box((0.20, 0.03, 0.004), (0.0, -0.20, 0.167), "Ink", 0.0)
    kit.ball((0.05, 0.05, 0.035), (0.03, -0.27, 0.18), "StoneDark", 1)
    return kit.parts


BUNTING = 4.0


def build_bunting(pal: Palette) -> Objects:
    """Flags on a line of 4 m along X, sagging. Its ends are at `z = 0`."""
    kit = Kit(pal)

    def line(t: float) -> Point:
        return ((t - 0.5) * BUNTING, 0.0, -0.42 * (1.0 - (2.0 * t - 1.0) ** 2))

    kit.wire([line(i / 14) for i in range(15)], 0.010, "White", 4)
    colors = ("Red", "Mustard", "Teal", "White", "PetalPink", "Blue")
    count = 13
    for i in range(count):
        a, b = Vector(line((i + 0.12) / count)), Vector(line((i + 0.88) / count))
        tip = (a + b) / 2 + Vector((0.0, 0.05 * math.sin(i * 2.2), -0.30))
        kit.sheet([tuple(a), tuple(b), tuple(tip)], (0.0, 0.012, 0.0), colors[i % len(colors)])
    return kit.parts


def build_cat(pal: Palette) -> Objects:
    """Sitting, looking at everyone. 0.45 m tall."""
    kit = Kit(pal)
    kit.ball((0.105, 0.125, 0.150), (0.0, 0.045, 0.145), "Fur", 2)
    kit.ball((0.075, 0.080, 0.125), (0.0, -0.030, 0.205), "FurLight", 2)
    kit.ball((0.095, 0.085, 0.080), (0.0, -0.045, 0.355), "Fur", 2)
    kit.ball((0.045, 0.035, 0.030), (0.0, -0.118, 0.332), "FurLight", 1)
    kit.ball(0.012, (0.0, -0.150, 0.345), "Icing", 1)
    for side in (-1.0, 1.0):
        kit.tube((0.034, 0.004), 0.075, (side * 0.056, -0.035, 0.440), "Fur", 4, (0.0, side * 0.20, 0.0))
        kit.ball((0.014, 0.010, 0.019), (side * 0.040, -0.122, 0.370), "Eye", 1)
        kit.rod((side * 0.045, -0.065, 0.19), (side * 0.045, -0.085, 0.02), (0.028, 0.026), "Fur", 7)
        kit.ball((0.034, 0.045, 0.022), (side * 0.045, -0.100, 0.020), "FurLight", 1)
        kit.ball((0.050, 0.075, 0.050), (side * 0.085, 0.045, 0.050), "Fur", 1)
    for i in range(3):
        kit.ring(0.108 - i * 0.008, 0.012, (0.0, 0.05 + i * 0.012, 0.17 + i * 0.045), "CrustDark", (12, 4), (0.35, 0.0, 0.0))
    kit.wire([(0.0, 0.15, 0.05), (0.10, 0.20, 0.03), (0.19, 0.13, 0.03), (0.20, 0.02, 0.04), (0.15, -0.05, 0.05)], 0.024, "Fur")
    kit.ball(0.027, (0.15, -0.05, 0.05), "FurLight", 1)
    return kit.parts


def _pigeon_body(kit: Kit) -> None:
    kit.ball((0.068, 0.120, 0.072), (0.0, 0.015, 0.125), "Feather", 2)
    kit.ball((0.046, 0.050, 0.060), (0.0, -0.085, 0.185), "Neck", 2)
    kit.ball((0.038, 0.042, 0.038), (0.0, -0.105, 0.240), "FeatherDark", 2)
    kit.tube((0.013, 0.003), 0.045, (0.0, -0.158, 0.236), "Beak", 5, (math.radians(95), 0.0, 0.0))
    kit.sheet([(-0.030, 0.10, 0.130), (0.030, 0.10, 0.130), (0.046, 0.23, 0.105), (-0.046, 0.23, 0.105)], (0.0, 0.0, 0.014), "FeatherDark")
    for side in (-1.0, 1.0):
        kit.ball(0.009, (side * 0.033, -0.124, 0.248), "Orange", 1)
        kit.rod((side * 0.028, 0.0, 0.07), (side * 0.030, -0.005, 0.008), 0.007, "Beak", 4)
        kit.box((0.032, 0.050, 0.008), (side * 0.030, -0.016, 0.005), "Beak", 0.0)


def build_pigeon(pal: Palette) -> Objects:
    """Standing, 0.28 m tall."""
    kit = Kit(pal)
    _pigeon_body(kit)
    for side in (-1.0, 1.0):
        kit.ball((0.020, 0.108, 0.048), (side * 0.062, 0.035, 0.138), "Feather", 2)
        for y in (0.045, 0.085):
            kit.box((0.010, 0.022, 0.060), (side * 0.080, y, 0.132), "FeatherDark", 0.0, (0.35, 0.0, 0.0))
    return kit.parts


def build_pigeon_flying(pal: Palette) -> Objects:
    """The same one with its wings out."""
    kit = Kit(pal)
    _pigeon_body(kit)
    for side in (-1.0, 1.0):
        inner: list[Point] = [(side * 0.04, -0.06, 0.17), (side * 0.04, 0.08, 0.16), (side * 0.19, 0.09, 0.225), (side * 0.19, -0.05, 0.235)]
        outer: list[Point] = [(side * 0.19, -0.05, 0.235), (side * 0.19, 0.09, 0.225), (side * 0.37, 0.11, 0.215), (side * 0.33, 0.0, 0.232)]
        kit.sheet(inner, (0.0, 0.0, 0.016), "Feather")
        kit.sheet(outer, (0.0, 0.0, 0.012), "FeatherDark")
    return kit.parts


def build_bell(pal: Palette) -> Objects:
    """Hangs from the origin, 0.6 m tall."""
    kit = Kit(pal)
    kit.ring(0.055, 0.018, (0.0, 0.0, -0.050), "Brass", (12, 6), (math.pi / 2, 0.0, 0.0))
    kit.lathe(
        [(0.250, -0.540), (0.262, -0.500), (0.205, -0.420), (0.165, -0.300), (0.145, -0.190), (0.105, -0.120), (0.040, -0.095)],
        (0.0, 0.0, 0.0),
        "Brass",
        20,
        smooth=True,
    )
    kit.ring(0.212, 0.012, (0.0, 0.0, -0.420), "Red", (20, 5))
    kit.ball(0.062, (0.0, 0.0, -0.560), "Iron", 2)
    for side in (-1.0, 1.0):
        kit.ball((0.085, 0.035, 0.055), (side * 0.080, -0.030, -0.075), "Red", 2)
    kit.ball(0.038, (0.0, -0.040, -0.080), "RedDark", 1)
    return kit.parts


# ---------------------------------------------------------------------------
# Export & preview
# ---------------------------------------------------------------------------

BUILDERS = [
    ("figure_body", build_figure_body),
    ("figure_arm", build_figure_arm),
    ("figure_leg", build_figure_leg),
    ("figure_hat", build_figure_hat),
    ("fountain", build_fountain),
    ("fountain_water", build_fountain_water),
    ("bakery_stall", build_bakery_stall),
    ("flower_stall", build_flower_stall),
    ("notice_board", build_notice_board),
    ("statue", build_statue),
    ("postbox", build_postbox),
    ("bench", build_bench),
    ("cafe_table", build_cafe_table),
    ("fruit_cart", build_fruit_cart),
    ("street_lamp", build_street_lamp),
    ("street_tree", build_street_tree),
    ("archway", build_archway),
    ("house_timber", build_house_timber),
    ("house_shutters", build_house_shutters),
    ("house_shop", build_house_shop),
    ("town_hall", build_town_hall),
    ("hedge", build_hedge),
    ("barrel", build_barrel),
    ("apple_crate", build_apple_crate),
    ("planter", build_planter),
    ("flower_pots", build_flower_pots),
    ("milk_churns", build_milk_churns),
    ("flour_sacks", build_flour_sacks),
    ("bicycle", build_bicycle),
    ("menu_board", build_menu_board),
    ("signpost", build_signpost),
    ("water_pump", build_water_pump),
    ("news_stand", build_news_stand),
    ("bunting", build_bunting),
    ("cat", build_cat),
    ("pigeon", build_pigeon),
    ("pigeon_flying", build_pigeon_flying),
    ("bell", build_bell),
]


# There are dozens of these at once, so each is one mesh with its colours at its corners.
PAINTED = {"figure_body", "figure_arm", "figure_leg", "figure_hat", "cat", "pigeon", "pigeon_flying"}


def _paint(whole: bpy.types.Object) -> None:
    """Move the colours of its materials to its corners, and leave it with one white material."""
    mesh = whole.data
    colors = [tuple(slot.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value) for slot in mesh.materials]
    paint = mesh.color_attributes.new(name="Color", type="FLOAT_COLOR", domain="CORNER")
    for poly in mesh.polygons:
        for corner in poly.loop_indices:
            paint.data[corner].color = colors[poly.material_index]
    for poly in mesh.polygons:
        poly.material_index = 0
    mesh.materials.clear()
    mesh.materials.append(make_material("Painted", (1.0, 1.0, 1.0, 1.0), 0.0, 0.82))
    mesh.color_attributes.active_color = paint


def _export_painted(filepath: Path, whole: bpy.types.Object) -> None:
    bpy.ops.object.select_all(action="DESELECT")
    whole.select_set(True)
    bpy.context.view_layer.objects.active = whole
    bpy.ops.export_scene.gltf(
        filepath=str(filepath),
        export_format="GLB",
        export_yup=True,
        use_selection=True,
        export_apply=True,
        export_materials="EXPORT",
        export_vertex_color="ACTIVE",
    )
    shade_model(filepath)


def export_blend_in(out_dir: Path = BLEND_IN_DIR) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, builder in BUILDERS:
        clear_scene()
        whole = join(builder(build_palette()))
        whole.name = name
        whole.data.name = name
        out = out_dir / f"{name}.glb"
        if name in PAINTED:
            _paint(whole)
            _export_painted(out, whole)
        else:
            export_selected(out, [whole])
        whole.data.calc_loop_triangles()
        size = " x ".join(f"{side:.2f}" for side in whole.dimensions)
        print(f"Exported {out} ({out.stat().st_size} bytes, {len(whole.data.loop_triangles)} triangles, {size} m)")


def _whole_figure(pal: Palette) -> Objects:
    kit = Kit(pal)
    kit.parts += build_figure_body(pal)
    for side in (-1.0, 1.0):
        for builder, at in ((build_figure_leg, (side * 0.105, 0.0, HIP)), (build_figure_arm, (side * 0.285, 0.0, SHOULDER))):
            kit.include(builder, moved(*at))
    kit.include(build_figure_hat, moved(0.0, 0.0, HAT))
    return kit.parts


# What each preview shows, and where each stands and how it's turned.
PREVIEWS: dict[str, tuple[list[tuple], Point, Point]] = {
    "people": (
        [
            (_whole_figure, -1.6, 0.0, 0.3),
            (_whole_figure, -0.7, 0.2, -0.6),
            (build_statue, 0.7, -0.3, 0.2),
            (build_postbox, 1.9, 0.2, 0.1),
            (build_cat, 0.0, 1.3, 0.4),
            (build_pigeon, -0.45, 1.3, 1.0),
            (build_pigeon_flying, -1.1, 1.5, 0.6),
        ],
        (0.0, 5.0, 2.2),
        (0.1, 0.0, 1.2),
    ),
    "stops": (
        [
            (build_fountain, 0.0, 0.6, 0.0),
            (build_fountain_water, 0.0, 0.6, 0.0),
            (build_bakery_stall, -3.0, -1.6, 0.15),
            (build_flower_stall, 3.0, -1.6, -0.15),
            (build_notice_board, -3.4, 1.6, 0.4),
            (build_fruit_cart, 3.4, 1.6, -0.4),
        ],
        (0.0, 9.5, 5.2),
        (0.0, 0.0, 0.9),
    ),
    "furniture": (
        [
            (build_street_tree, -3.2, -0.8, 0.0),
            (build_street_lamp, -1.3, 0.2, 0.0),
            (build_bench, 0.2, -0.4, 0.1),
            (build_cafe_table, 2.0, 0.2, 0.2),
            (build_bicycle, 3.6, -0.6, 0.2),
            (build_barrel, -0.6, 1.6, 0.0),
            (build_apple_crate, 0.3, 1.8, 0.0),
            (build_planter, 1.2, 1.8, 0.0),
            (build_flower_pots, 2.1, 1.9, 0.0),
            (build_milk_churns, 3.0, 1.7, 0.0),
            (build_flour_sacks, 3.9, 1.5, 0.0),
            (build_menu_board, -1.6, 1.9, 0.2),
            (build_water_pump, -2.7, 1.9, 0.1),
            (build_news_stand, 4.4, 0.2, -0.3),
            (build_signpost, -4.6, 1.2, 0.2),
        ],
        (0.0, 8.2, 3.6),
        (0.0, 0.0, 1.0),
    ),
    "houses": (
        [
            (build_house_timber, -6.0, 0.0, 0.0),
            (build_house_shutters, -2.9, 0.0, 0.0),
            (build_town_hall, 0.3, 0.0, 0.0),
            (build_archway, 3.35, 0.0, 0.0),
            (build_house_shop, 6.4, 0.0, 0.0),
            (build_hedge, -2.0, 2.6, 0.0),
            (build_hedge, 2.0, 2.6, 0.0),
            (build_bell, 0.0, 2.6, 0.0, 1.9),
            (build_bunting, 0.0, 1.2, 0.0, 2.9),
        ],
        (0.0, 13.0, 5.6),
        (0.0, 0.0, 1.9),
    ),
}


def render_blend_in_previews(folder: Path) -> None:
    """Render them in four pictures in `folder`, as seen from the front."""
    folder.mkdir(parents=True, exist_ok=True)
    for name, (models, eye, target) in PREVIEWS.items():
        clear_scene()
        pal = build_palette()
        for builder, x, y, turn, *up in models:
            # The studio's lights are on the other side, so everything is turned round to face them.
            _place(builder(pal), (x, y, up[0] if up else 0.0), (0.0, 0.0, math.pi + turn))
        _render_studio(folder / f"blend_in_{name}.png", eye, target)
