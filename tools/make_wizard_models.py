#!/usr/bin/env python3
"""Blender `.glb` builders for Medieval Melee's Fallen Wizards (`assets/minigames/melee/`):
  - `wizard.glb`: robe, starry cape, mantle, belt, beard, pointed hat and dangling curled boots
  - `wizard_upper_arm.glb`, `wizard_forearm.glb`: sleeves (and a hand), posed by the game for both arms
  - `wizard_staff.glb`: gnarled staff; the game adds the glowing crystal between its claws
  - `wizard_tome.glb`: open spellbook, floating over the left hand
  - `wizard_halo.glb`: rune circle turning beneath the feet

Called from `tools/make_models.py` (`--game melee_wizard|melee|all --wizard-preview <path>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z` (forward)
  - Blender `+Z` = Bevy `+Y` (up)
Any material named `TeamColor` is automatically tinted by `GltfModelsPlugin` at runtime.

Most of it is cloth, so it's made of parametric surfaces: a function from `(u, v)` to a point. Trims,
stars and runes are pieces of the same surface, pushed out a little, so they follow its folds.
"""

from __future__ import annotations

import math
import sys
from collections.abc import Callable
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix, Vector

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from make_tier1_models import (
    clear_scene,
    export_selected,
    make_box,
    make_material,
    make_mesh_object,
    make_sphere,
)
from make_tier2_models import MELEE_DIR, _place, _render_studio, srgb

TAU = 2.0 * math.pi
# These match `wizard_visuals.rs` and the arm lengths in `knights.rs`.
UPPER_ARM_LEN = 0.26
FOREARM_LEN = 0.28
SHOULDER = (0.25, 0.02, 0.24)
ORB_Z = 0.90

Palette = dict[str, bpy.types.Material]
Objects = list[bpy.types.Object]
Surface = Callable[[float, float], Vector]


def build_palette() -> Palette:
    def glow(name: str, color: tuple[float, float, float], strength: float) -> bpy.types.Material:
        return make_material(name, srgb(*color), 0.0, 0.3, emission=srgb(*color), emission_strength=strength)

    return {
        "TeamColor": make_material("TeamColor", (0.20, 0.52, 0.92, 1.0), 0.0, 0.66),
        # Glows a little: the arena's warm light would turn it brown.
        "Midnight": make_material(
            "Midnight",
            srgb(0.11, 0.10, 0.40),
            0.0,
            0.92,
            emission=srgb(0.16, 0.12, 0.52),
            emission_strength=0.35,
        ),
        "Beard": make_material("Beard", srgb(0.90, 0.90, 0.94), 0.0, 0.80),
        "BeardShade": make_material("BeardShade", srgb(0.72, 0.73, 0.82), 0.0, 0.84),
        "Skin": make_material("Skin", srgb(0.90, 0.70, 0.58), 0.0, 0.62),
        "Socket": make_material("Socket", srgb(0.14, 0.10, 0.18), 0.0, 0.90),
        "Gold": make_material("Gold", (0.88, 0.67, 0.22, 1.0), 0.90, 0.26),
        "Leather": make_material("Leather", srgb(0.36, 0.22, 0.14), 0.0, 0.78),
        "Wood": make_material("Wood", srgb(0.45, 0.30, 0.19), 0.0, 0.80),
        "WoodDark": make_material("WoodDark", srgb(0.31, 0.20, 0.13), 0.0, 0.84),
        "Parchment": make_material("Parchment", srgb(0.93, 0.86, 0.69), 0.0, 0.82),
        "Cork": make_material("Cork", srgb(0.66, 0.48, 0.31), 0.0, 0.88),
        "StarGlow": glow("StarGlow", (1.0, 0.84, 0.42), 2.4),
        "EyeGlow": glow("EyeGlow", (0.62, 0.92, 1.0), 6.0),
        "RuneGlow": glow("RuneGlow", (1.0, 0.76, 0.30), 4.0),
        "ArcaneGlow": glow("ArcaneGlow", (0.70, 0.40, 1.0), 3.2),
        "PotionCyan": glow("PotionCyan", (0.25, 0.86, 0.95), 1.6),
        "PotionPink": glow("PotionPink", (1.0, 0.35, 0.62), 1.6),
    }


# ---------------------------------------------------------------------------
# Parametric surfaces
# ---------------------------------------------------------------------------


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def curve(points: list[tuple[float, ...]], t: float) -> list[float]:
    """A smooth (Catmull-Rom) curve through `points`, which can have any number of dimensions."""
    last = len(points) - 1
    x = min(max(t, 0.0), 1.0) * last
    i = min(int(x), last - 1)
    f = x - i
    p1, p2 = points[i], points[i + 1]
    p0 = points[i - 1] if i > 0 else tuple(2 * a - b for a, b in zip(p1, p2))
    p3 = points[i + 2] if i + 2 <= last else tuple(2 * b - a for a, b in zip(p1, p2))
    return [
        0.5 * (2 * b + (c - a) * f + (2 * a - 5 * b + 4 * c - d) * f * f + (3 * b - a - 3 * c + d) * f**3)
        for a, b, c, d in zip(p0, p1, p2, p3)
    ]


def spine(
    controls: list[tuple[float, float, float, float, float]],
    shape: Callable[[float, float], float] = lambda _theta, _v: 1.0,
    ref: tuple[float, float, float] = (1.0, 0.0, 0.0),
) -> Surface:
    """A tube along a curve. `controls` are `(x, y, z, radius along ref, radius across it)`, and
    `shape(theta, v)` scales the radius. `u` goes round once; where the curve goes up, `u = 0` is
    the front and `u = 0.25` the right."""

    def surface(u: float, v: float) -> Vector:
        x, y, z, ra, rb = curve(controls, v)
        ahead, behind = curve(controls, min(v + 0.01, 1.0)), curve(controls, max(v - 0.01, 0.0))
        along = (Vector(ahead[:3]) - Vector(behind[:3])).normalized()
        side = Vector(ref)
        side = (side - along * side.dot(along)).normalized()
        front = along.cross(side)
        theta = u * TAU
        scale = shape(theta, v)
        return Vector((x, y, z)) + (side * math.sin(theta) * ra + front * math.cos(theta) * rb) * scale

    return surface


def outward(surface: Surface, u: float, v: float) -> Vector:
    """The way `make_patch` pushes out: from the front, `u` goes right and `v` down."""
    e = 1e-3
    du = surface(u + e, v) - surface(u - e, v)
    dv = surface(u, min(v + e, 1.0)) - surface(u, max(v - e, 0.0))
    return du.cross(dv).normalized()


def make_patch(
    name: str,
    surface: Surface,
    u: tuple[float, float],
    v: tuple[float, float],
    steps: tuple[int, int],
    material: bpy.types.Material,
    outset: float = 0.0,
    thickness: float = 0.012,
    closed: bool = False,
    inward: bool = False,
) -> bpy.types.Object:
    """A piece of `surface` as a sheet. Its outside is `outset` from the surface. `closed` if it goes
    all the way round; `inward` for surfaces whose `v` goes up. Without a `thickness` it's a single
    layer, seen from both sides: for cloth whose edges have a trim round them, or can't be seen."""
    bm = bmesh.new()
    nu, nv = steps
    columns = nu if closed else nu + 1
    sign = -1.0 if inward else 1.0
    layers = []
    for depth in (outset, outset - thickness) if thickness else (outset,):
        grid = []
        for j in range(nv + 1):
            b = lerp(*v, j / nv)
            row = []
            for i in range(columns):
                a = lerp(*u, i / nu)
                row.append(bm.verts.new(surface(a, b) + outward(surface, a, b) * depth * sign))
            grid.append(row)
        layers.append(grid)
    for grid in layers:
        for j in range(nv):
            for i in range(nu):
                k = (i + 1) % columns
                bm.faces.new((grid[j][i], grid[j][k], grid[j + 1][k], grid[j + 1][i]))
    if not thickness:
        return make_mesh_object(name, bm, material)
    outer, inner = layers
    for j in (0, nv):
        for i in range(nu):
            k = (i + 1) % columns
            bm.faces.new((outer[j][i], inner[j][i], inner[j][k], outer[j][k]))
    if not closed:
        for i in (0, nu):
            for j in range(nv):
                bm.faces.new((outer[j][i], outer[j + 1][i], inner[j + 1][i], inner[j][i]))
    return make_mesh_object(name, bm, material)


def make_solid(
    name: str, surface: Surface, steps: tuple[int, int], material: bpy.types.Material
) -> bpy.types.Object:
    """A whole tube with closed ends."""
    nu, nv = steps
    bm = bmesh.new()
    rows = [[bm.verts.new(surface(i / nu, j / nv)) for i in range(nu)] for j in range(nv + 1)]
    for a, b in zip(rows, rows[1:]):
        for i in range(nu):
            k = (i + 1) % nu
            bm.faces.new((a[i], a[k], b[k], b[i]))
    bm.faces.new(rows[0])
    bm.faces.new(rows[-1])
    return make_mesh_object(name, bm, material)


def make_loop(
    name: str, points: list[Vector], radius: float, material: bpy.types.Material, segs: int = 5
) -> bpy.types.Object:
    """A thin tube through `points`, back to the first."""
    bm = bmesh.new()
    n = len(points)
    rings = []
    for i, p in enumerate(points):
        along = (points[(i + 1) % n] - points[i - 1]).normalized()
        side = along.cross(Vector((0.0, 0.0, 1.0))).normalized()
        up = side.cross(along)
        rings.append([
            bm.verts.new(p + (side * math.cos(TAU * s / segs) + up * math.sin(TAU * s / segs)) * radius)
            for s in range(segs)
        ])
    for i in range(n):
        a, b = rings[i], rings[(i + 1) % n]
        for s in range(segs):
            t = (s + 1) % segs
            bm.faces.new((a[s], a[t], b[t], b[s]))
    return make_mesh_object(name, bm, material)


def star_strips(radius: float, points: int = 5, inner: float = 0.45) -> list[list[tuple[float, float]]]:
    """A star, as triangles round its middle."""
    rim = []
    for i in range(points * 2):
        a = TAU * i / (points * 2)
        r = radius if i % 2 == 0 else radius * inner
        rim.append((math.sin(a) * r, math.cos(a) * r))
    return [[(0.0, 0.0), rim[i], rim[(i + 1) % len(rim)]] for i in range(len(rim))]


def moon_strips(radius: float, segs: int = 12) -> list[list[tuple[float, float]]]:
    """A crescent, open to the upper right: what's left of a disc when a smaller one covers part of it."""
    horn, shift = math.radians(48), 0.42 * radius
    tip = (math.cos(horn) * radius, math.sin(horn) * radius)
    cover = math.dist(tip, (shift, 0.0))
    cover_horn = math.atan2(tip[1], tip[0] - shift)
    turn = math.radians(28)

    def turned(x: float, y: float) -> tuple[float, float]:
        return (x * math.cos(turn) - y * math.sin(turn), x * math.sin(turn) + y * math.cos(turn))

    outer, inner = [], []
    for i in range(segs + 1):
        a, b = lerp(horn, TAU - horn, i / segs), lerp(cover_horn, TAU - cover_horn, i / segs)
        outer.append(turned(math.cos(a) * radius, math.sin(a) * radius))
        inner.append(turned(shift + math.cos(b) * cover, math.sin(b) * cover))
    strips = [[outer[i], outer[i + 1], inner[i + 1], inner[i]] for i in range(1, segs - 1)]
    return [[outer[0], outer[1], inner[1]], *strips, [outer[-2], outer[-1], inner[-2]]]


def make_decal(
    name: str,
    surface: Surface,
    at: tuple[float, float],
    strips: list[list[tuple[float, float]]],
    material: bpy.types.Material,
    outset: float = 0.007,
    inward: bool = False,
    root: float = -0.004,
) -> bpy.types.Object:
    """A flat shape, in metres right and up of `at`, laid on `surface` with raised edges. They start
    from `root`: below the surface, unless it's a single sheet that's seen from behind too."""
    e = 1e-3
    u, v = at
    per_u = (surface(u + e, v) - surface(u - e, v)).length / (2 * e)
    per_v = (surface(u, v + e) - surface(u, v - e)).length / (2 * e)
    sign = -1.0 if inward else 1.0
    bm = bmesh.new()
    seen: dict[tuple[float, float, float], bmesh.types.BMVert] = {}

    def vert(p: tuple[float, float], depth: float) -> bmesh.types.BMVert:
        key = (round(p[0], 6), round(p[1], 6), depth)
        if key not in seen:
            a, b = u + p[0] / per_u, v - sign * p[1] / per_v
            seen[key] = bm.verts.new(surface(a, b) + outward(surface, a, b) * depth * sign)
        return seen[key]

    edges: dict[frozenset[tuple[float, float]], int] = {}
    for strip in strips:
        bm.faces.new([vert(p, outset) for p in strip])
        for p, q in zip(strip, [*strip[1:], strip[0]]):
            edge = frozenset((tuple(round(c, 6) for c in p), tuple(round(c, 6) for c in q)))
            edges[edge] = edges.get(edge, 0) + 1
    for edge, count in edges.items():
        if count == 1:
            p, q = edge
            bm.faces.new((vert(p, outset), vert(q, outset), vert(q, root), vert(p, root)))
    return make_mesh_object(name, bm, material)


def make_bead(name: str, at: tuple[float, float, float], r: float, material: bpy.types.Material) -> bpy.types.Object:
    return make_sphere(name, (r, r, r), at, material, subdivisions=1)


def make_star(name: str, at: tuple[float, float, float], r: float, material: bpy.types.Material) -> bpy.types.Object:
    """A chunky star, puffed up in the middle, facing front and back."""
    bm = bmesh.new()
    rim = [
        bm.verts.new((
            at[0] + math.sin(TAU * i / 10) * r * (1.0 if i % 2 == 0 else 0.48),
            at[1],
            at[2] + math.cos(TAU * i / 10) * r * (1.0 if i % 2 == 0 else 0.48),
        ))
        for i in range(10)
    ]
    for side in (-1.0, 1.0):
        middle = bm.verts.new((at[0], at[1] + side * r * 0.36, at[2]))
        for i in range(10):
            bm.faces.new((rim[i], rim[(i + 1) % 10], middle))
    return make_mesh_object(name, bm, material)


# ---------------------------------------------------------------------------
# Body (origin at the wizard's position, front = +Y)
# ---------------------------------------------------------------------------


def _robe(u: float, v: float) -> Vector:
    """The team-coloured outer robe, open down the front."""
    gap = 0.24 + 0.34 * v
    theta = lerp(gap, TAU - gap, u)
    flare = v**1.25
    fold = 1.0 + 0.085 * v * math.cos(theta * 11)
    return Vector((
        math.sin(theta) * (0.212 + 0.205 * flare) * fold,
        math.cos(theta) * (0.172 + 0.205 * flare) * fold,
        lerp(-0.02, -0.69, v) - 0.03 * v**3 * math.cos(theta * 11),
    ))


def _under_robe(u: float, v: float) -> Vector:
    """The dark one below it, with a ragged hem."""
    theta = u * TAU
    fold = 1.0 + 0.07 * v * math.cos(theta * 9 + 0.6)
    tatter = abs((u * 14.0) % 1.0 - 0.5) * 2.0
    return Vector((
        math.sin(theta) * (0.19 + 0.17 * v**1.2) * fold,
        math.cos(theta) * (0.155 + 0.18 * v**1.2) * fold,
        lerp(-0.04, -0.72, v) - 0.075 * v**4 * tatter,
    ))


def _cape(u: float, v: float) -> Vector:
    """Down the back, wider and further out towards its pointed hem."""
    across = u * 2.0 - 1.0
    theta = math.pi + across * lerp(1.12, 1.02, v)
    fold = 1.0 + 0.055 * v * math.cos(across * 13.0)
    hem = -0.60 - 0.18 * (1.0 - across * across) - 0.045 * abs(((u * 6.0) % 1.0) - 0.5)
    return Vector((
        math.sin(theta) * lerp(0.28, 0.50, v**0.9) * fold,
        math.cos(theta) * (0.215 + 0.30 * v**1.3) * fold,
        lerp(0.30, hem, v),
    ))


def _mantle(u: float, v: float) -> Vector:
    """Over the shoulders, with a scalloped edge."""
    theta = u * TAU
    rx, ry, z = curve([(0.115, 0.11, 0.425), (0.205, 0.165, 0.385), (0.325, 0.215, 0.305), (0.375, 0.245, 0.185)], v)
    scallop = abs(math.sin(theta * 7.0)) * v**4
    return Vector((math.sin(theta) * rx, math.cos(theta) * ry, z - 0.045 * scallop))


def _brim(u: float, v: float) -> Vector:
    theta = u * TAU
    sag = v * v
    r = lerp(0.150, 0.445, v) * (1.0 + 0.03 * sag * math.cos(theta * 3.0 + 0.8))
    wave = 0.036 * math.cos(theta * 2.0) + 0.018 * math.cos(theta * 3.0 + 1.1) - 0.028
    return Vector((math.sin(theta) * r, math.cos(theta) * r, 0.672 + sag * wave))


# The crown flops over backwards, to the wizard's right.
_crown = spine(
    [
        (0.000, 0.000, 0.655, 0.190, 0.194),
        (0.000, -0.004, 0.760, 0.172, 0.176),
        (0.000, -0.012, 0.880, 0.150, 0.152),
        (0.008, -0.034, 1.010, 0.122, 0.122),
        (0.026, -0.082, 1.135, 0.094, 0.094),
        (0.056, -0.165, 1.240, 0.070, 0.070),
        (0.092, -0.272, 1.290, 0.047, 0.047),
        (0.122, -0.372, 1.262, 0.028, 0.028),
        (0.138, -0.440, 1.180, 0.010, 0.010),
    ],
    # Creases where it bends.
    shape=lambda theta, v: (
        1.0
        - 0.13 * math.exp(-(((v - 0.40) / 0.035) ** 2))
        - 0.15 * math.exp(-(((v - 0.60) / 0.035) ** 2))
        + 0.03 * math.cos(theta * 5.0 + v * 9.0)
    ),
)


def _hair(u: float, v: float) -> Vector:
    """From ear to ear round the back, over the mantle."""
    across = u * 2.0 - 1.0
    theta = math.pi + across * 1.75
    strand = 1.0 + 0.05 * math.cos(across * 25.0)
    tip = 0.07 * abs(((u * 7.0) % 1.0) - 0.5) + 0.06 * across * across
    return Vector((
        math.sin(theta) * lerp(0.150, 0.215, v) * strand,
        math.cos(theta) * lerp(0.158, 0.240, v) * strand,
        lerp(0.690, 0.285 + tip, v),
    ))


def _wizard_robes(pal: Palette) -> Objects:
    torso = spine([
        (0.0, 0.0, -0.08, 0.205, 0.165),
        (0.0, 0.0, 0.08, 0.215, 0.172),
        (0.0, 0.0, 0.24, 0.240, 0.180),
        (0.0, 0.0, 0.38, 0.150, 0.130),
    ])
    parts = [
        make_solid("Torso", torso, (16, 6), pal["TeamColor"]),
        make_patch("Robe", _robe, (0.004, 0.996), (0.0, 0.99), (44, 6), pal["TeamColor"], thickness=0.0),
        make_patch("RobeHem", _robe, (0.0, 1.0), (0.93, 1.0), (44, 1), pal["Gold"], outset=0.007, thickness=0.020),
        make_patch("UnderRobe", _under_robe, (0.0, 1.0), (0.0, 1.0), (28, 4), pal["Midnight"], thickness=0.0, closed=True),
        make_patch("Mantle", _mantle, (0.0, 1.0), (0.0, 0.985), (42, 4), pal["TeamColor"], closed=True, thickness=0.0),
        make_patch(
            "MantleHem", _mantle, (0.0, 1.0), (0.89, 1.0), (42, 1), pal["Gold"],
            outset=0.007, thickness=0.020, closed=True,
        ),
        make_patch("Collar", _mantle, (0.0, 1.0), (0.0, 0.16), (16, 1), pal["Midnight"], outset=0.012, closed=True),
        # An eerie light from under the robe, for those looking up from the ground.
        make_solid(
            "Underglow",
            spine([(0.0, 0.0, -0.60, 0.27, 0.26), (0.0, 0.0, -0.58, 0.27, 0.26)]),
            (16, 1),
            pal["ArcaneGlow"],
        ),
    ]
    for side, edge in ((-1.0, (0.965, 1.0)), (1.0, (0.0, 0.035))):
        parts.append(make_patch(f"RobeEdge_{side}", _robe, edge, (0.0, 1.0), (2, 6), pal["Gold"], 0.007, 0.020))

    # A stole hangs in the opening, with glowing runes down it.
    stole = lambda u, v: _under_robe((u - 0.5) * 0.15, v)  # noqa: E731
    parts.append(make_patch("Stole", stole, (0.0, 1.0), (0.05, 0.90), (4, 6), pal["Leather"], 0.024, 0.016))
    parts.append(make_patch("StoleHem", stole, (0.0, 1.0), (0.84, 0.91), (4, 1), pal["Gold"], 0.030, 0.026))
    for i, v in enumerate((0.34, 0.53, 0.72)):
        parts.extend(_rune(f"StoleRune{i}", stole, (0.5, v), 0.032, i, pal["StarGlow"], outset=0.032))
    return parts


def _wizard_cape(pal: Palette) -> Objects:
    parts = [
        make_patch("Cape", _cape, (0.004, 0.996), (0.0, 0.99), (30, 8), pal["Midnight"], thickness=0.0),
        make_patch("CapeHem", _cape, (0.0, 1.0), (0.945, 1.0), (30, 1), pal["Gold"], 0.007, 0.020),
        # A night sky: a crescent moon among stars.
        make_decal("Moon", _cape, (0.5, 0.40), moon_strips(0.105), pal["StarGlow"], outset=0.012, root=0.002),
    ]
    for side, edge in ((-1.0, (0.0, 0.03)), (1.0, (0.97, 1.0))):
        parts.append(make_patch(f"CapeEdge_{side}", _cape, edge, (0.0, 1.0), (1, 8), pal["Gold"], 0.007, 0.020))
    stars = [
        (0.56, 0.355, 0.030), (0.27, 0.33, 0.022), (0.76, 0.38, 0.026), (0.16, 0.52, 0.020),
        (0.36, 0.60, 0.030), (0.66, 0.62, 0.036), (0.86, 0.58, 0.018), (0.22, 0.74, 0.034),
        (0.50, 0.76, 0.024), (0.80, 0.78, 0.030), (0.38, 0.86, 0.018), (0.64, 0.87, 0.020),
    ]
    for i, (u, v, r) in enumerate(stars):
        points = 4 if i % 3 == 1 else 5
        strips = star_strips(r, points, 0.32 if points == 4 else 0.45)
        parts.append(make_decal(f"CapeStar{i}", _cape, (u, v), strips, pal["StarGlow"], outset=0.011, root=0.002))
    # Clasps at the front of the shoulders, with a chain between them under the beard.
    for side in (-1.0, 1.0):
        parts.append(make_sphere(f"Clasp_{side}", (0.036, 0.022, 0.036), (side * 0.155, 0.218, 0.265), pal["Gold"], 2))
        parts.append(make_bead(f"ClaspGem_{side}", (side * 0.155, 0.238, 0.265), 0.016, pal["ArcaneGlow"]))
    for i in range(9):
        t = i / 8 * 2.0 - 1.0
        parts.append(make_bead(f"Chain{i}", (t * 0.12, 0.252, 0.215 + 0.04 * t * t), 0.011, pal["Gold"]))
    return parts


def _wizard_belt(pal: Palette) -> Objects:
    belt = spine([(0.0, 0.0, -0.075, 0.232, 0.190), (0.0, 0.0, 0.005, 0.226, 0.184)])
    parts = [
        make_solid("Belt", belt, (20, 1), pal["Leather"]),
        make_box("Buckle", (0.100, 0.026, 0.092), (0.0, 0.196, -0.035), pal["Gold"], bevel=0.010),
        make_box("BuckleInset", (0.058, 0.030, 0.050), (0.0, 0.198, -0.035), pal["Midnight"], bevel=0.006),
        make_bead("BuckleGem", (0.0, 0.214, -0.035), 0.017, pal["ArcaneGlow"]),
    ]
    # A pouch on the left hip, and a rolled-up scroll tucked in beside it.
    parts += [
        make_box("Pouch", (0.075, 0.115, 0.105), (-0.262, 0.045, -0.105), pal["Leather"], bevel=0.020),
        make_box("PouchFlap", (0.084, 0.122, 0.044), (-0.264, 0.045, -0.066), pal["WoodDark"], bevel=0.014),
        make_bead("PouchStud", (-0.308, 0.045, -0.082), 0.013, pal["Gold"]),
    ]
    scroll = spine([(-0.165, 0.200, -0.170, 0.024, 0.024), (-0.195, 0.190, 0.060, 0.024, 0.024)])
    parts.append(make_solid("Scroll", scroll, (9, 1), pal["Parchment"]))
    parts.append(make_patch("ScrollTie", scroll, (0.0, 1.0), (0.24, 0.34), (9, 1), pal["TeamColor"], 0.005, 0.01, True, True))
    # Potions on the right one.
    for i, (x, y, liquid) in enumerate(((0.215, 0.150, "PotionCyan"), (0.268, 0.045, "PotionPink"))):
        parts += [
            make_sphere(f"Potion{i}", (0.040, 0.040, 0.042), (x, y, -0.135), pal[liquid], 2),
            make_solid(f"PotionNeck{i}", spine([(x, y, -0.105, 0.017, 0.017), (x, y, -0.060, 0.015, 0.015)]), (8, 1), pal["Parchment"]),
            make_solid(f"PotionCork{i}", spine([(x, y, -0.064, 0.019, 0.019), (x, y, -0.036, 0.021, 0.021)]), (8, 1), pal["Cork"]),
            make_solid(f"PotionRing{i}", spine([(x, y, -0.096, 0.023, 0.023), (x, y, -0.084, 0.023, 0.023)]), (8, 1), pal["Gold"]),
        ]
    return parts


def _wizard_head(pal: Palette) -> Objects:
    beard = spine(
        [
            (0.0, 0.075, 0.520, 0.128, 0.080),
            (0.0, 0.135, 0.430, 0.138, 0.078),
            (0.0, 0.195, 0.315, 0.124, 0.066),
            (0.0, 0.252, 0.190, 0.092, 0.054),
            (0.0, 0.282, 0.075, 0.052, 0.042),
            (0.0, 0.272, -0.030, 0.034, 0.030),
            (0.0, 0.240, -0.110, 0.004, 0.004),
        ],
        shape=lambda theta, v: 1.0 + 0.085 * math.cos(theta * 9.0 + v * 5.0),
    )
    parts = [
        make_sphere("Head", (0.140, 0.146, 0.170), (0.0, 0.008, 0.555), pal["Skin"], 2),
        make_sphere("Nose", (0.036, 0.062, 0.044), (0.0, 0.170, 0.540), pal["Skin"], 2),
        make_patch("Hair", _hair, (0.0, 1.0), (0.0, 1.0), (28, 3), pal["Beard"], thickness=0.030),
        make_solid("Beard", beard, (18, 11), pal["Beard"]),
        make_patch("BeardRing", beard, (0.0, 1.0), (0.735, 0.785), (12, 1), pal["Gold"], 0.010, 0.020, True, False),
    ]
    for side in (-1.0, 1.0):
        parts += [
            make_sphere(f"Cheek_{side}", (0.044, 0.034, 0.034), (side * 0.070, 0.118, 0.525), pal["Skin"], 2),
            make_sphere(f"Ear_{side}", (0.022, 0.034, 0.046), (side * 0.146, 0.020, 0.555), pal["Skin"], 1),
            make_sphere(f"Socket_{side}", (0.040, 0.024, 0.030), (side * 0.058, 0.124, 0.583), pal["Socket"], 2),
            make_sphere(f"Eye_{side}", (0.024, 0.016, 0.019), (side * 0.058, 0.144, 0.582), pal["EyeGlow"], 1),
            # Bushy eyebrows, moustache and a lock either side of the beard.
            make_solid(
                f"Brow_{side}",
                spine(
                    [
                        (side * 0.012, 0.160, 0.612, 0.010, 0.012),
                        (side * 0.055, 0.166, 0.632, 0.020, 0.019),
                        (side * 0.100, 0.146, 0.634, 0.017, 0.016),
                        (side * 0.150, 0.112, 0.606, 0.003, 0.003),
                    ],
                    ref=(0.0, 1.0, 0.0),
                ),
                (6, 5),
                pal["Beard"],
            ),
            make_solid(
                f"Moustache_{side}",
                spine(
                    [
                        (side * 0.002, 0.186, 0.502, 0.016, 0.018),
                        (side * 0.052, 0.204, 0.486, 0.028, 0.026),
                        (side * 0.108, 0.196, 0.438, 0.024, 0.022),
                        (side * 0.148, 0.186, 0.372, 0.014, 0.014),
                        (side * 0.176, 0.200, 0.318, 0.003, 0.003),
                    ],
                    ref=(0.0, 1.0, 0.0),
                ),
                (6, 7),
                pal["Beard"],
            ),
            make_solid(
                f"Lock_{side}",
                spine([
                    (side * 0.118, 0.075, 0.520, 0.034, 0.040),
                    (side * 0.128, 0.140, 0.400, 0.036, 0.036),
                    (side * 0.106, 0.215, 0.270, 0.028, 0.026),
                    (side * 0.090, 0.268, 0.150, 0.003, 0.003),
                ]),
                (6, 6),
                pal["BeardShade"],
            ),
        ]
    return parts


def _wizard_hat(pal: Palette) -> Objects:
    parts = [
        make_patch("Brim", _brim, (0.0, 1.0), (0.0, 1.0), (32, 3), pal["TeamColor"], 0.012, 0.0, closed=True),
        make_patch("BrimLining", _brim, (0.0, 1.0), (0.0, 0.98), (32, 3), pal["Midnight"], -0.007, 0.0, closed=True),
        make_loop("BrimEdge", [_brim(i / 32, 1.0) + Vector((0.0, 0.0, 0.002)) for i in range(32)], 0.014, pal["Gold"]),
        make_solid("Crown", _crown, (16, 24), pal["TeamColor"]),
        make_patch("Band", _crown, (0.0, 1.0), (0.035, 0.150), (16, 1), pal["Midnight"], 0.013, 0.020, True, True),
        make_patch("BandLow", _crown, (0.0, 1.0), (0.030, 0.050), (16, 1), pal["Gold"], 0.019, 0.026, True, True),
        make_patch("BandHigh", _crown, (0.0, 1.0), (0.140, 0.160), (16, 1), pal["Gold"], 0.019, 0.026, True, True),
        make_box("HatBuckle", (0.092, 0.026, 0.096), (0.0, 0.205, 0.735), pal["Gold"], bevel=0.010, rot=(0.16, 0.0, 0.0)),
        make_box("HatBuckleInset", (0.052, 0.030, 0.054), (0.0, 0.207, 0.735), pal["Midnight"], bevel=0.006, rot=(0.16, 0.0, 0.0)),
        # Seen from behind most of the time, by whoever plays this wizard.
        make_decal("HatMoon", _crown, (0.5, 0.265), moon_strips(0.056), pal["StarGlow"], 0.009, inward=True),
    ]
    stars = [
        (0.36, 0.235, 0.024), (0.64, 0.225, 0.020), (0.43, 0.345, 0.017), (0.60, 0.335, 0.026),
        (0.22, 0.300, 0.026), (0.80, 0.290, 0.024), (0.06, 0.255, 0.028), (0.93, 0.335, 0.020),
        (0.50, 0.480, 0.020), (0.30, 0.490, 0.018), (0.72, 0.500, 0.018), (0.02, 0.490, 0.018),
    ]
    for i, (u, v, r) in enumerate(stars):
        parts.append(make_decal(f"HatStar{i}", _crown, (u, v), star_strips(r), pal["StarGlow"], 0.008, inward=True))
    # A little star dangles from the tip.
    parts += [
        make_bead("CharmLink1", (0.139, -0.446, 1.168), 0.012, pal["Gold"]),
        make_bead("CharmLink2", (0.140, -0.450, 1.146), 0.010, pal["Gold"]),
        make_star("Charm", (0.140, -0.452, 1.092), 0.052, pal["StarGlow"]),
    ]
    return parts


def _wizard_boots(pal: Palette) -> Objects:
    parts = []
    for side in (-1.0, 1.0):
        x = side * 0.105
        shaft = spine([(x, -0.035, -0.600, 0.056, 0.060), (x, -0.010, -0.815, 0.046, 0.052)])
        foot = spine([
            (x, -0.066, -0.836, 0.030, 0.026),
            (x, -0.020, -0.838, 0.052, 0.044),
            (x + side * 0.006, 0.070, -0.852, 0.050, 0.036),
            (x + side * 0.014, 0.150, -0.862, 0.034, 0.026),
            (x + side * 0.020, 0.212, -0.838, 0.022, 0.018),
            (x + side * 0.022, 0.226, -0.784, 0.014, 0.012),
            (x + side * 0.022, 0.190, -0.758, 0.008, 0.008),
        ])
        parts += [
            make_solid(f"BootShaft_{side}", shaft, (8, 1), pal["Leather"]),
            make_solid(f"Boot_{side}", foot, (8, 10), pal["Leather"]),
            make_solid(
                f"BootCuff_{side}",
                spine([(x, -0.018, -0.765, 0.060, 0.066), (x, -0.022, -0.735, 0.064, 0.070)]),
                (10, 1),
                pal["Gold"],
            ),
            make_bead(f"BootBell_{side}", (x + side * 0.022, 0.184, -0.756), 0.019, pal["Gold"]),
        ]
    return parts


def build_wizard(pal: Palette) -> Objects:
    return [
        *_wizard_robes(pal),
        *_wizard_cape(pal),
        *_wizard_belt(pal),
        *_wizard_head(pal),
        *_wizard_hat(pal),
        *_wizard_boots(pal),
    ]


# ---------------------------------------------------------------------------
# Arms (pivot at the origin, reaching along +Y, like the knight's)
# ---------------------------------------------------------------------------


def build_wizard_upper_arm(pal: Palette) -> Objects:
    sleeve = spine(
        [
            (0.0, -0.035, 0.0, 0.070, 0.074),
            (0.0, 0.040, 0.0, 0.092, 0.096),
            (0.0, 0.130, 0.0, 0.086, 0.088),
            (0.0, UPPER_ARM_LEN + 0.02, 0.0, 0.074, 0.076),
        ],
        shape=lambda theta, _v: 1.0 + 0.035 * math.cos(theta * 6.0),
    )
    return [
        make_solid("UpperSleeve", sleeve, (12, 5), pal["TeamColor"]),
        make_patch("Armband", sleeve, (0.0, 1.0), (0.66, 0.76), (12, 1), pal["Gold"], 0.007, 0.014, True, True),
        make_sphere("Elbow", (0.074, 0.074, 0.076), (0.0, UPPER_ARM_LEN, 0.0), pal["TeamColor"], 2),
    ]


def build_wizard_forearm(pal: Palette) -> Objects:
    def bell(u: float, v: float) -> Vector:
        """A wide sleeve whose cuff hangs down."""
        theta = u * TAU
        flare = v**1.7
        fold = 1.0 + 0.07 * v * math.cos(theta * 7.0)
        down = max(0.0, -math.cos(theta))
        return Vector((
            math.sin(theta) * lerp(0.076, 0.122, flare) * fold,
            lerp(-0.010, 0.215, v) - 0.035 * flare * down,
            math.cos(theta) * lerp(0.076, 0.118, flare) * fold - 0.115 * flare * down,
        ))

    parts = [
        make_patch("Bell", bell, (0.0, 1.0), (0.0, 0.985), (28, 5), pal["TeamColor"], 0.0, 0.0, True),
        make_patch("BellLining", bell, (0.0, 1.0), (0.30, 0.985), (28, 2), pal["Midnight"], -0.009, 0.0, True),
        make_patch("BellCuff", bell, (0.0, 1.0), (0.87, 1.0), (28, 1), pal["Gold"], 0.007, 0.020, True),
        make_solid(
            "Wrist",
            spine([(0.0, 0.03, 0.0, 0.052, 0.052), (0.0, 0.218, 0.0, 0.040, 0.042)]),
            (10, 1),
            pal["Midnight"],
        ),
        make_solid(
            "Bracelet",
            spine([(0.0, 0.196, 0.0, 0.047, 0.049), (0.0, 0.218, 0.0, 0.047, 0.049)]),
            (10, 1),
            pal["Gold"],
        ),
        # A fist round something upright at the end of the arm.
        make_box("Palm", (0.066, 0.052, 0.082), (0.0, FOREARM_LEN - 0.040, 0.0), pal["Skin"], bevel=0.014),
        make_box("Thumb", (0.024, 0.066, 0.024), (-0.012, FOREARM_LEN + 0.006, 0.050), pal["Skin"], bevel=0.008, rot=(0.0, 0.0, -0.3)),
    ]
    for i in range(4):
        z = -0.032 + i * 0.0205
        parts.append(make_box(f"FingerFront{i}", (0.068, 0.022, 0.018), (0.0, FOREARM_LEN + 0.033, z), pal["Skin"], bevel=0.006))
        for side in (-1.0, 1.0):
            parts.append(make_box(f"FingerSide{i}_{side}", (0.020, 0.064, 0.018), (side * 0.031, FOREARM_LEN + 0.006, z), pal["Skin"]))
    parts.append(make_box("Ring", (0.074, 0.028, 0.010), (0.0, FOREARM_LEN + 0.033, 0.0085), pal["Gold"], bevel=0.003))
    parts.append(make_bead("RingGem", (0.0, FOREARM_LEN + 0.050, 0.0085), 0.011, pal["ArcaneGlow"]))
    return parts


# ---------------------------------------------------------------------------
# What it carries
# ---------------------------------------------------------------------------


def _rune(
    name: str,
    surface: Surface,
    at: tuple[float, float],
    size: float,
    kind: int,
    material: bpy.types.Material,
    outset: float = 0.007,
    inward: bool = False,
) -> Objects:
    """One of six angular letters, `size` from its middle to its top."""
    letters = [
        [((-0.5, -1), (-0.5, 1)), ((-0.5, 1), (0.5, 0.3)), ((-0.5, 0.3), (0.5, -0.4))],
        [((0, -1), (0, 1)), ((0, 0.1), (0.6, 0.9)), ((0, 0.1), (-0.6, 0.9))],
        [((-0.5, -1), (-0.5, 1)), ((0.5, -1), (0.5, 1)), ((-0.5, 0.5), (0.5, -0.5))],
        [((0, -1), (0, 1)), ((0, 1), (0.6, 0.4)), ((0, 1), (-0.6, 0.4))],
        [((-0.5, -1), (0.5, 0)), ((0.5, 0), (-0.5, 1))],
        [((0, -1), (0.6, 0)), ((0.6, 0), (0, 1)), ((0, 1), (-0.6, 0)), ((-0.6, 0), (0, -1))],
    ]
    parts = []
    for i, (a, b) in enumerate(letters[kind % len(letters)]):
        p, q = Vector(a) * size, Vector(b) * size
        across = (q - p).normalized().orthogonal() * size * 0.17
        strip = [tuple(p - across), tuple(q - across), tuple(q + across), tuple(p + across)]
        parts.append(make_decal(f"{name}_{i}", surface, at, [strip], material, outset, inward))
    return parts


def build_wizard_staff(pal: Palette) -> Objects:
    """Held at the origin, along +Z. The crystal goes at `ORB_Z`, between the claws."""
    shaft = spine(
        [
            (0.004, 0.000, -0.780, 0.017, 0.017),
            (-0.008, 0.006, -0.560, 0.021, 0.021),
            (0.010, -0.004, -0.320, 0.023, 0.023),
            (0.000, 0.000, -0.080, 0.022, 0.022),
            (0.000, 0.000, 0.120, 0.022, 0.022),
            (0.012, 0.006, 0.340, 0.025, 0.025),
            (-0.008, -0.004, 0.540, 0.028, 0.028),
            (0.000, 0.000, 0.720, 0.040, 0.040),
        ],
        # Twisted, with a few knots.
        shape=lambda theta, v: (
            1.0
            + 0.13 * math.cos(theta * 3.0 + v * 26.0)
            + 0.30 * math.exp(-(((v - 0.30) / 0.02) ** 2))
            + 0.26 * math.exp(-(((v - 0.78) / 0.02) ** 2))
        ),
    )
    parts = [
        make_solid("Shaft", shaft, (9, 30), pal["Wood"]),
        make_solid("Ferrule", spine([(0.004, 0.0, -0.830, 0.006, 0.006), (0.004, 0.0, -0.765, 0.026, 0.026), (0.003, 0.0, -0.720, 0.027, 0.027)]), (10, 4), pal["Gold"]),
        make_patch("Grip", shaft, (0.0, 1.0), (0.445, 0.605), (9, 5), pal["Leather"], 0.006, 0.010, True, True),
        make_patch("GripLow", shaft, (0.0, 1.0), (0.432, 0.448), (9, 1), pal["Gold"], 0.010, 0.014, True, True),
        make_patch("GripHigh", shaft, (0.0, 1.0), (0.602, 0.618), (9, 1), pal["Gold"], 0.010, 0.014, True, True),
        make_solid("Collar", spine([(0.0, 0.0, 0.668, 0.048, 0.048), (0.0, 0.0, 0.690, 0.056, 0.056), (0.0, 0.0, 0.712, 0.050, 0.050)]), (12, 2), pal["Gold"]),
        make_solid("Cradle", spine([(0.0, 0.0, 0.700, 0.044, 0.044), (0.0, 0.0, 0.752, 0.070, 0.070), (0.0, 0.0, 0.778, 0.050, 0.050)]), (12, 4), pal["WoodDark"]),
    ]
    # Roots grown into claws, tipped with gold.
    for i in range(4):
        a = TAU * (i + 0.5) / 4
        c, s = math.cos(a), math.sin(a)
        claw = [(0.040, 0.735, 0.026), (0.118, 0.775, 0.025), (0.172, 0.875, 0.021), (0.158, 0.990, 0.016), (0.098, 1.070, 0.010)]
        side = (-s, c, 0.0)
        parts.append(make_solid(f"Claw{i}", spine([(r * c, r * s, z, w, w) for r, z, w in claw], ref=side), (6, 8), pal["Wood"]))
        tip = [(0.128, 1.040, 0.015), (0.098, 1.070, 0.013), (0.058, 1.092, 0.002)]
        parts.append(make_solid(f"ClawTip{i}", spine([(r * c, r * s, z, w, w) for r, z, w in tip], ref=side), (6, 3), pal["Gold"]))
    # Runes burnt into the wood, a ribbon and two charms on strings.
    for i, v in enumerate((0.670, 0.725, 0.850)):
        for u in (0.0, 0.5):
            parts.extend(_rune(f"StaffRune{i}_{u}", shaft, (u, v), 0.022, i + 1, pal["ArcaneGlow"], 0.007, inward=True))
    parts.append(make_patch("Ribbon", shaft, (0.0, 1.0), (0.905, 0.935), (9, 1), pal["TeamColor"], 0.010, 0.014, True, True))
    for side, length in ((-1.0, 0.20), (1.0, 0.15)):
        tail = spine(
            [
                (side * 0.034, -0.030, 0.605, 0.020, 0.005),
                (side * 0.062, -0.050, 0.605 - length * 0.5, 0.024, 0.005),
                (side * 0.058, -0.075, 0.605 - length, 0.016, 0.004),
            ],
        )
        parts.append(make_solid(f"RibbonTail_{side}", tail, (6, 5), pal["TeamColor"]))
        x, y, z = side * 0.066, 0.036, 0.560 - length * 0.35
        parts.append(make_solid(f"String_{side}", spine([(side * 0.044, 0.026, 0.680, 0.004, 0.004), (x, y, z + 0.02, 0.004, 0.004)]), (5, 1), pal["Leather"]))
        parts.append(
            make_solid(
                f"CharmCrystal_{side}",
                spine([(x, y, z + 0.030, 0.003, 0.003), (x, y, z, 0.017, 0.017), (x, y, z - 0.048, 0.002, 0.002)]),
                (6, 2),
                pal["ArcaneGlow"],
            )
        )
    return parts


def build_wizard_tome(pal: Palette) -> Objects:
    """An open book with its pages up (+Z) and its spine along Y."""

    def leaf(side: float, lift: float) -> Surface:
        """One half, bulging next to the spine. `u` from left to right, `v` towards the reader."""

        def surface(u: float, v: float) -> Vector:
            out = u if side > 0 else 1.0 - u
            return Vector((
                side * (0.006 + 0.156 * out),
                lerp(0.112, -0.112, v),
                lift + 0.036 * math.sin(math.pi * min(1.0, out * 1.15)) * (1.0 - out * 0.45) + 0.018 * out,
            ))

        return surface

    parts = [make_solid("Spine", spine([(0.0, -0.126, -0.012, 0.024, 0.014), (0.0, 0.126, -0.012, 0.024, 0.014)]), (8, 1), pal["Leather"])]
    for side in (-1.0, 1.0):
        tilt = -side * 0.14
        parts += [
            make_box(f"Cover_{side}", (0.186, 0.256, 0.014), (side * 0.098, 0.0, -0.002), pal["Leather"], bevel=0.004, rot=(0.0, tilt, 0.0)),
            make_box(f"PageBlock_{side}", (0.158, 0.226, 0.026), (side * 0.084, 0.0, 0.014), pal["Parchment"], bevel=0.004, rot=(0.0, tilt, 0.0)),
            make_patch(f"Page_{side}", leaf(side, 0.020), (0.0, 1.0), (0.0, 1.0), (8, 1), pal["Parchment"], inward=True, thickness=0.018),
        ]
        for y in (-1.0, 1.0):
            parts.append(make_box(f"Corner_{side}_{y}", (0.040, 0.040, 0.020), (side * 0.174, y * 0.112, 0.010), pal["Gold"], bevel=0.005, rot=(0.0, tilt, 0.0)))
        # Glowing writing: a big sign on the right page, lines and a small one on the left.
        page = leaf(side, 0.020)
        if side > 0:
            parts.append(make_decal("Sign", page, (0.52, 0.36), star_strips(0.050, 6, 0.55), pal["ArcaneGlow"], 0.005, inward=True))
            rows = ((0.72, 0.62), (0.84, 0.44))
        else:
            parts.extend(_rune("PageRune", page, (0.48, 0.22), 0.026, 5, pal["ArcaneGlow"], 0.005, inward=True))
            rows = ((0.46, 0.64), (0.59, 0.56), (0.72, 0.64), (0.85, 0.40))
        for v, width in rows:
            parts.append(
                make_patch(
                    f"Line_{side}_{v}", page, (0.5 - width / 2, 0.5 + width / 2), (v - 0.018, v + 0.018),
                    (5, 1), pal["ArcaneGlow"], outset=0.004, thickness=0.006, inward=True,
                )
            )
    ribbon = spine([(0.0, 0.110, 0.030, 0.011, 0.003), (0.0, -0.110, 0.034, 0.011, 0.003), (0.0, -0.150, -0.020, 0.011, 0.003), (0.004, -0.146, -0.085, 0.009, 0.003)])
    parts.append(make_solid("Bookmark", ribbon, (6, 7), pal["TeamColor"]))
    return parts


def build_wizard_halo(pal: Palette) -> Objects:
    """A magic circle lying in the XY plane."""
    glow = pal["RuneGlow"]

    def flat(u: float, v: float) -> Vector:
        """`u` goes round and `v` from the middle to a metre out."""
        return Vector((math.sin(u * TAU) * v, math.cos(u * TAU) * v, 0.0))

    def circle(r: float) -> list[Vector]:
        return [flat(i / 40, r) for i in range(40)]

    parts = [
        make_loop("Outer", circle(0.74), 0.014, glow, 4),
        make_loop("Inner", circle(0.57), 0.009, glow, 3),
    ]
    for i in range(12):
        u = i / 12
        if i % 2 == 0:
            parts.extend(_rune(f"HaloRune{i}", flat, (u, 0.655), 0.050, i // 2, glow, 0.006, inward=True))
        else:
            at = flat(u, 0.655)
            parts.append(make_bead(f"HaloDot{i}", (at.x, at.y, at.z), 0.020, glow))
    # Two triangles make a six-pointed star inside.
    for turn in (0.0, 0.5):
        corners = [flat((i + turn) / 3, 0.57) for i in range(3)]
        for i in range(3):
            a, b = corners[i], corners[(i + 1) % 3]
            line = spine([(*a, 0.007, 0.007), (*b, 0.007, 0.007)], ref=(0.0, 0.0, 1.0))
            parts.append(make_solid(f"HaloLine{turn}_{i}", line, (4, 1), glow))
    return parts


# ---------------------------------------------------------------------------
# Export & preview
# ---------------------------------------------------------------------------


BUILDERS = [
    ("wizard", build_wizard),
    ("wizard_upper_arm", build_wizard_upper_arm),
    ("wizard_forearm", build_wizard_forearm),
    ("wizard_staff", build_wizard_staff),
    ("wizard_tome", build_wizard_tome),
    ("wizard_halo", build_wizard_halo),
]


def join(objs: Objects) -> bpy.types.Object:
    """Make it one object, so that the game draws one mesh for each material instead of each part."""
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    return objs[0]


def export_wizard() -> None:
    MELEE_DIR.mkdir(parents=True, exist_ok=True)
    for name, builder in BUILDERS:
        clear_scene()
        whole = join(builder(build_palette()))
        whole.name = name
        whole.data.name = name
        out = MELEE_DIR / f"{name}.glb"
        export_selected(out, [whole])
        whole.data.calc_loop_triangles()
        print(f"Exported {out} ({out.stat().st_size} bytes, {len(whole.data.loop_triangles)} triangles)")


def _assembled(pal: Palette) -> Objects:
    """The whole wizard, posed the way `wizard_visuals.rs` does at rest."""

    def moved(objs: Objects, matrix: Matrix) -> Objects:
        for obj in objs:
            obj.data.transform(matrix)
        return objs

    def limb(objs: Objects, start: Vector, end: Vector) -> Objects:
        along = (end - start).normalized()
        side = along.cross(Vector((0.0, 0.0, 1.0))).normalized()
        turn = Matrix((side, along, side.cross(along))).transposed().to_4x4()
        return moved(objs, Matrix.Translation(start) @ turn)

    staff = Matrix.Translation((0.46, 0.26, 0.10)) @ Matrix.Rotation(-0.35, 4, "X")
    tome = Matrix.Translation((-0.34, 0.36, 0.07)) @ Matrix.Rotation(0.50, 4, "X")
    parts = [*build_wizard(pal), *moved(build_wizard_staff(pal), staff), *moved(build_wizard_tome(pal), tome)]
    parts += moved(build_wizard_halo(pal), Matrix.Translation((0.0, 0.0, -0.95)))
    parts += moved([make_sphere("Orb", (0.105, 0.105, 0.135), (0.0, 0.0, ORB_Z), pal["ArcaneGlow"], 1)], staff)
    for side, hand in ((1.0, staff @ Vector((0.0, 0.0, 0.04))), (-1.0, tome @ Vector((0.0, 0.0, -0.06)))):
        shoulder = Vector((side * SHOULDER[0], SHOULDER[1], SHOULDER[2]))
        reach = hand - shoulder
        length = min(reach.length, UPPER_ARM_LEN + FOREARM_LEN - 0.005)
        along = reach.normalized()
        a = (UPPER_ARM_LEN**2 + length**2 - FOREARM_LEN**2) / (2 * length)
        pole = Vector((side * 0.85, -0.35, -0.45))
        bend = (pole - along * pole.dot(along)).normalized()
        elbow = shoulder + along * a + bend * math.sqrt(max(0.0, UPPER_ARM_LEN**2 - a * a))
        parts += limb(build_wizard_upper_arm(pal), shoulder, elbow)
        parts += limb(build_wizard_forearm(pal), elbow, shoulder + along * length)
    return parts


def render_wizard_preview(preview_path: Path) -> None:
    """Render an assembled wizard from the front (left) and as its player sees it (right)."""
    clear_scene()
    pal = build_palette()
    _place(_assembled(pal), (-0.95, 0.0, 1.05), (0.0, 0.0, math.radians(-22)))
    _place(_assembled(pal), (0.95, 0.0, 1.05), (0.0, 0.0, math.radians(158)))
    _render_studio(preview_path, (0.0, 4.4, 2.35), (0.0, 0.0, 1.22))
