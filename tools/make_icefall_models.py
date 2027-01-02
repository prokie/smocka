#!/usr/bin/env python3
"""Blender `.glb` builders for Icefall Keep (`assets/minigames/icefall/`): the four heroes, the
frostborn, and the pieces of the keep that aren't plain blocks.

Called from `tools/make_models.py` (`--game icefall|all --icefall-preview <folder>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z` (forward)
  - Blender `+Z` = Bevy `+Y` (up)
Any material named `TeamColor` is tinted by `GltfModelsPlugin` at runtime.

Characters are made of parts named `Body`, `Head`, `ArmL`, `ArmR`, `LegL` and `LegR`, each with its
origin where it turns: `visuals/figures.rs` finds them by name and moves them. The archer has more
of them. Heroes have their origin in the middle of their body, 0.9 m up; frostborn at their feet.
"""

from __future__ import annotations

import math
import random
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
    REPO_ROOT,
    clear_scene,
    export_selected,
    make_box,
    make_cylinder,
    make_material,
    make_mesh_object,
    make_ring_torus,
    make_sphere,
)
from make_tier2_models import _place, _render_studio, srgb

OUT_DIR = REPO_ROOT / "assets" / "minigames" / "icefall"
TAU = 2.0 * math.pi

Obj = bpy.types.Object
Mat = bpy.types.Material
Palette = dict[str, Mat]
Point = tuple[float, float, float]


def build_palette() -> Palette:
    def glow(name: str, color: Point, strength: float) -> Mat:
        return make_material(name, srgb(*color), 0.0, 0.35, emission=srgb(*color), emission_strength=strength)

    return {
        "TeamColor": make_material("TeamColor", (0.10, 0.42, 0.55, 1.0), 0.0, 0.70),
        "Cream": make_material("Cream", srgb(0.88, 0.82, 0.70), 0.0, 0.72),
        "Leather": make_material("Leather", srgb(0.38, 0.25, 0.17), 0.0, 0.80),
        "DarkCloth": make_material("DarkCloth", srgb(0.17, 0.18, 0.25), 0.0, 0.88),
        "Skin": make_material("Skin", srgb(0.80, 0.58, 0.44), 0.0, 0.62),
        "SkinDark": make_material("SkinDark", srgb(0.45, 0.29, 0.21), 0.0, 0.62),
        "Hair": make_material("Hair", srgb(0.52, 0.34, 0.86), 0.0, 0.60),
        "Moustache": make_material("Moustache", srgb(0.80, 0.42, 0.18), 0.0, 0.80),
        "Cloud": make_material("Cloud", srgb(0.86, 0.89, 0.96), 0.0, 0.95),
        "Fur": make_material("Fur", srgb(0.72, 0.66, 0.58), 0.0, 0.96),
        "Brass": make_material("Brass", srgb(0.90, 0.68, 0.30), 0.85, 0.30),
        "Copper": make_material("Copper", srgb(0.86, 0.47, 0.29), 0.85, 0.34),
        "Verdigris": make_material("Verdigris", srgb(0.36, 0.68, 0.60), 0.25, 0.62),
        "Steel": make_material("Steel", srgb(0.74, 0.78, 0.84), 0.80, 0.28),
        "Enamel": make_material("Enamel", srgb(0.93, 0.92, 0.88), 0.10, 0.34),
        "Horn": make_material("Horn", srgb(0.93, 0.88, 0.76), 0.0, 0.46),
        "Dark": make_material("Dark", srgb(0.07, 0.08, 0.12), 0.0, 0.75),
        "Ice": make_material("Ice", srgb(0.55, 0.80, 0.95), 0.05, 0.16, emission=srgb(0.10, 0.34, 0.60), emission_strength=0.35),
        "IceDeep": make_material("IceDeep", srgb(0.22, 0.45, 0.72), 0.05, 0.22, emission=srgb(0.04, 0.16, 0.42), emission_strength=0.35),
        "Snow": make_material("Snow", srgb(0.92, 0.95, 1.0), 0.0, 0.92),
        "Slate": make_material("Slate", srgb(0.27, 0.31, 0.39), 0.0, 0.90),
        "Stone": make_material("Stone", srgb(0.68, 0.68, 0.70), 0.0, 0.90),
        "StoneDark": make_material("StoneDark", srgb(0.43, 0.45, 0.51), 0.0, 0.92),
        "Timber": make_material("Timber", srgb(0.40, 0.26, 0.17), 0.0, 0.84),
        "TimberDark": make_material("TimberDark", srgb(0.27, 0.17, 0.12), 0.0, 0.88),
        "Pine": make_material("Pine", srgb(0.14, 0.31, 0.27), 0.0, 0.92),
        "StormGlow": glow("StormGlow", (0.45, 0.80, 1.0), 6.0),
        "SunGlow": glow("SunGlow", (1.0, 0.72, 0.26), 3.0),
        "StringGlow": glow("StringGlow", (0.55, 1.0, 0.90), 5.0),
        "EmberGlow": glow("EmberGlow", (1.0, 0.45, 0.12), 6.0),
        "WindowGlow": glow("WindowGlow", (1.0, 0.70, 0.32), 4.5),
        "FrostGlow": glow("FrostGlow", (0.25, 0.92, 1.0), 6.0),
        "SongGlow": glow("SongGlow", (0.70, 0.38, 1.0), 6.0),
        "Shroud": make_material("Shroud", srgb(0.23, 0.20, 0.38), 0.0, 0.86),
        "ShroudPale": make_material("ShroudPale", srgb(0.44, 0.42, 0.64), 0.0, 0.82),
    }


# ---------------------------------------------------------------------------
# Shapes
# ---------------------------------------------------------------------------


def limb(a: Point, b: Point, ra: float, rb: float, material: Mat, segs: int = 8) -> Obj:
    """A tapered rod from `a` to `b`."""
    start, end = Vector(a), Vector(b)
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=segs, radius1=ra, radius2=rb, depth=(end - start).length)
    turn = (end - start).to_track_quat("Z", "Y").to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=Matrix.Translation((start + end) / 2) @ turn, verts=bm.verts)
    return make_mesh_object("limb", bm, material)


def chain(points: list[tuple[Point, float]], material: Mat, segs: int = 8) -> list[Obj]:
    """Rods through all of `points`, each with its radius, and balls where they bend."""
    objs = [limb(a, b, ra, rb, material, segs) for (a, ra), (b, rb) in zip(points, points[1:])]
    objs += [blob(p, (r * 1.02,) * 3, material, 1) for p, r in points[1:-1]]
    return objs


def blob(at: Point, radius: Point, material: Mat, detail: int = 2) -> Obj:
    return make_sphere("blob", radius, at, material, subdivisions=detail)


def lump(at: Point, radius: Point, material: Mat, rng: random.Random, rough: float = 0.16, detail: int = 2) -> Obj:
    """A ball knocked out of shape: rock, ice or snow."""
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=detail, radius=1.0)
    for v in bm.verts:
        v.co *= 1.0 + rng.uniform(-rough, rough)
        v.co = Vector(c * r for c, r in zip(v.co, radius)) + Vector(at)
    return make_mesh_object("lump", bm, material)


def shard(foot: Point, tip: Point, radius: float, material: Mat, sides: int = 5, twist: float = 0.0) -> Obj:
    """A crystal, widest a third of the way up."""
    a, b = Vector(foot), Vector(tip)
    along = (b - a).normalized()
    side = along.orthogonal().normalized()
    other = along.cross(side)
    bm = bmesh.new()

    def ring(t: float, r: float) -> list[bmesh.types.BMVert]:
        return [
            bm.verts.new(a.lerp(b, t) + (side * math.cos(TAU * i / sides + twist) + other * math.sin(TAU * i / sides + twist)) * r)
            for i in range(sides)
        ]

    low, mid = ring(0.0, radius * 0.72), ring(0.34, radius)
    top = bm.verts.new(b)
    bm.faces.new(low)
    for i in range(sides):
        j = (i + 1) % sides
        bm.faces.new((low[i], low[j], mid[j], mid[i]))
        bm.faces.new((mid[i], mid[j], top))
    return make_mesh_object("shard", bm, material)


def lathe(profile: list[tuple[float, float]], segs: int, material: Mat, at: Point = (0.0, 0.0, 0.0), squash: float = 1.0) -> Obj:
    """`profile`'s `(radius, z)` turned round the Z axis. `squash` narrows it front to back."""
    bm = bmesh.new()
    rings = [
        [
            bm.verts.new((at[0] + r * math.sin(TAU * i / segs), at[1] + r * squash * math.cos(TAU * i / segs), at[2] + z))
            for i in range(segs)
        ]
        for r, z in profile
    ]
    for low, high in zip(rings, rings[1:]):
        for i in range(segs):
            j = (i + 1) % segs
            bm.faces.new((low[i], low[j], high[j], high[i]))
    bm.faces.new(rings[0])
    bm.faces.new(rings[-1])
    return make_mesh_object("lathe", bm, material)


def slab(outline: list[tuple[float, float]], depth: tuple[float, float], material: Mat, axis: str = "y") -> Obj:
    """A flat shape with thickness. `outline` is `(x, z)` for axis `y`, or `(y, z)` for axis `x`."""
    bm = bmesh.new()

    def at(p: tuple[float, float], d: float) -> Point:
        return (p[0], d, p[1]) if axis == "y" else (d, p[0], p[1])

    front, back = ([bm.verts.new(at(p, d)) for p in outline] for d in depth)
    bm.faces.new(front)
    bm.faces.new(back)
    n = len(outline)
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((front[i], front[j], back[j], back[i]))
    return make_mesh_object("slab", bm, material)


def feather(root: Point, tip: Point, width: float, face: Point, material: Mat) -> Obj:
    """A leaf-shaped plate from `root` to `tip`, looking towards `face`."""
    a, b = Vector(root), Vector(tip)
    along = b - a
    out = Vector(face)
    out = (out - along * out.dot(along) / along.length_squared).normalized()
    side = along.normalized().cross(out)
    bm = bmesh.new()
    rim = [a - side * width * 0.3, a.lerp(b, 0.55) - side * width * 0.5, b, a.lerp(b, 0.55) + side * width * 0.5, a + side * width * 0.3]
    front = [bm.verts.new(p + out * 0.010) for p in rim]
    back = [bm.verts.new(p - out * 0.010) for p in rim]
    # A raised quill down the middle catches the light.
    ridge = bm.verts.new(a.lerp(b, 0.45) + out * 0.032)
    for i in range(5):
        j = (i + 1) % 5
        bm.faces.new((front[i], front[j], ridge))
        bm.faces.new((front[i], front[j], back[j], back[i]))
    bm.faces.new(back)
    return make_mesh_object("feather", bm, material)


def sail(spars: list[tuple[Point, Point]], bite: float, material: Mat) -> Obj:
    """A torn skin between `spars`, each from its root to its tip. Its edge is cut in towards the
    roots between two tips, by `bite` of the way."""
    bm = bmesh.new()
    for lift in (0.009, -0.009):
        up = Vector((0.0, 0.0, lift))
        for (root_a, tip_a), (root_b, tip_b) in zip(spars, spars[1:]):
            roots, tips = (Vector(root_a), Vector(root_b)), (Vector(tip_a), Vector(tip_b))
            # It hangs a little between them.
            sag = Vector((0.0, 0.0, -0.05))
            notch = ((tips[0] + tips[1]) / 2).lerp((roots[0] + roots[1]) / 2, bite) + sag
            corners = [bm.verts.new(p + up) for p in (roots[0], tips[0], notch, tips[1], roots[1])]
            for i in (1, 2, 3):
                face = (corners[0], corners[i], corners[i + 1])
                bm.faces.new(face if lift > 0.0 else face[::-1])
    return make_mesh_object("sail", bm, material)


def move(objs: list[Obj], turn: Matrix) -> list[Obj]:
    for obj in objs:
        obj.data.transform(turn)
    return objs


def part(name: str, pivot: Point, objs: list[Obj]) -> Obj:
    """`objs` as one object called `name` that turns around `pivot`."""
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    if len(objs) > 1:
        bpy.ops.object.join()
    joined = bpy.context.view_layer.objects.active
    joined.name = name
    joined.data.transform(Matrix.Translation(-Vector(pivot)))
    joined.location = pivot
    return joined


# ---------------------------------------------------------------------------
# Heroes (origin 0.9 m above their feet, facing +Y)
# ---------------------------------------------------------------------------

HIP = 0.14
HIP_Z = -0.14
SHOULDER_Z = 0.36


def boot_leg(side: float, cloth: Mat, boot: Mat, trim: Mat, thick: float = 1.0) -> list[Obj]:
    x = side * HIP * thick
    return [
        *chain([((x, 0, HIP_Z), 0.115 * thick), ((x, 0.03, -0.50), 0.085 * thick), ((x, 0, -0.80), 0.07 * thick)], cloth),
        lathe([(r * thick, z) for r, z in ((0.090, -0.80), (0.104, -0.62), (0.122, -0.50), (0.10, -0.49))], 8, boot, (x, 0.012, 0.0), 1.0),
        make_ring_torus("cuff", 0.116 * thick, 0.020, 10, 5, (x, 0.012, -0.51), trim),
        make_box("sole", (0.16 * thick, 0.31, 0.12), (x, 0.055, -0.84), boot, 0.035),
    ]


def build_kestrel(pal: Palette) -> list[Obj]:
    """A ranger under a mantle of feathers, with a brass bird's mask pushed down over the eyes."""
    team, cream = pal["TeamColor"], pal["Cream"]
    body = [
        lathe([(0.17, -0.20), (0.195, -0.06), (0.175, 0.08), (0.215, 0.28), (0.17, 0.41), (0.09, 0.45)], 10, cream, squash=0.74),
        lathe([(0.20, -0.30), (0.215, -0.12), (0.19, -0.04)], 10, pal["DarkCloth"], squash=0.78),
        lathe([(0.205, -0.10), (0.21, -0.03)], 10, pal["Leather"], squash=0.80),
        make_box("buckle", (0.07, 0.03, 0.07), (0, 0.17, -0.065), pal["Brass"], 0.012, (0, math.radians(45), 0)),
        limb((-0.17, 0.12, 0.36), (0.17, 0.15, -0.06), 0.022, 0.022, pal["Leather"], 6),
    ]
    # A scarf, wound twice.
    body.append(lathe([(0.115, 0.395), (0.150, 0.43), (0.138, 0.475), (0.146, 0.505), (0.118, 0.555), (0.07, 0.56)], 11, team, (0, 0.012, 0), 0.94))
    # Three rows of feathers over the shoulders and down the back, and two long tails.
    for row, (count, r, top, length, width) in enumerate([(9, 0.24, 0.24, 0.40, 0.17), (9, 0.215, 0.36, 0.30, 0.16), (8, 0.165, 0.455, 0.24, 0.14)]):
        for i in range(count):
            across = (i + (0.5 if row % 2 else 0.0)) / (count - 1) * 2 - 1
            theta = math.pi + across * 2.15
            out = Vector((math.sin(theta), math.cos(theta), 0.0))
            back = max(0.0, -out.y)
            root = out * r * Vector((1.12, 0.82, 0)).length * 0.72
            tip = out * (r + 0.13 + 0.05 * back)
            drop = length * (0.62 + 0.75 * back)
            body.append(feather((root.x, root.y, top), (tip.x, tip.y, top - drop), width, out[:], team if row != 1 else pal["Horn"] if i % 4 == 0 else team))
    for side in (-1.0, 1.0):
        body.append(feather((side * 0.07, -0.24, -0.05), (side * 0.15, -0.38, -0.62), 0.17, (0, -1, 0), team))
    # Quiver, with the ends of the arrows over the right shoulder.
    body.append(limb((-0.04, -0.27, 0.02), (0.17, -0.25, 0.46), 0.062, 0.078, pal["Leather"], 8))
    for i in range(4):
        x, y = 0.18 + 0.032 * math.cos(i * 1.7), -0.25 + 0.032 * math.sin(i * 1.7)
        body.append(limb((x, y, 0.42), (x + 0.055, y, 0.56), 0.008, 0.008, pal["Horn"], 5))
        body.append(feather((x + 0.035, y, 0.51), (x + 0.07, y, 0.60), 0.055, (0, 1, 0), pal["StringGlow"] if i == 0 else team))

    head = [
        limb((0, 0, 0.42), (0, 0.01, 0.52), 0.062, 0.058, pal["SkinDark"], 8),
        blob((0, 0.01, 0.635), (0.135, 0.145, 0.165), pal["SkinDark"]),
        # The hood, pinched into a crest.
        lathe([(0.165, 0.50), (0.178, 0.62), (0.155, 0.75), (0.085, 0.83), (0.02, 0.85)], 10, team, (0, -0.035, 0), 1.02),
        blob((0, 0.075, 0.615), (0.118, 0.085, 0.135), pal["SkinDark"]),
        # The mask: a brow, a beak and two dark eyes.
        make_box("brow", (0.27, 0.07, 0.075), (0, 0.135, 0.675), pal["Brass"], 0.022, (math.radians(-10), 0, 0)),
        shard((0, 0.14, 0.655), (0, 0.285, 0.565), 0.052, pal["Brass"], 4),
    ]
    for side in (-1.0, 1.0):
        head.append(blob((side * 0.070, 0.168, 0.668), (0.036, 0.020, 0.028), pal["StringGlow"], 1))
        for i in range(3):
            lift = 0.10 + 0.045 * i
            head.append(feather((side * 0.13, 0.03 - 0.03 * i, 0.70 + 0.01 * i), (side * (0.20 + 0.01 * i), -0.13 - 0.04 * i, 0.70 + lift), 0.065, (side, 0.2, 0), pal["Horn"] if i == 1 else team))

    # Both arms bend at the elbow, and the bow with its string, so that it can be drawn.
    # `visuals/figures/archer.rs` has the same joints, and moves them.
    left, right = (-0.245, 0.0, SHOULDER_Z), (0.245, 0.0, SHOULDER_Z)
    elbow_l, elbow_r = (-0.27, 0.24, 0.26), (0.33, -0.03, 0.10)
    grip, hand = (-0.15, 0.50, 0.30), (0.19, 0.25, 0.145)

    def along(a: Point, b: Point, t: float) -> Point:
        return Vector(a).lerp(Vector(b), t)[:]

    def upper_arm(shoulder: Point, elbow: Point) -> list[Obj]:
        return [limb(shoulder, elbow, 0.075, 0.058, cream), blob(elbow, (0.060,) * 3, cream, 1)]

    def forearm(elbow: Point, palm: Point) -> list[Obj]:
        return [
            limb(elbow, palm, 0.058, 0.045, cream),
            limb(along(elbow, palm, 0.12), along(elbow, palm, 0.82), 0.066, 0.055, pal["Leather"]),
            blob(palm, (0.054, 0.056, 0.056), pal["Leather"], 1),
        ]

    # The bow stands upright around `grip`, and its string hangs between the tips of its limbs.
    bend, tip, nock = (0.0, 0.03, 0.17), (0.0, -0.13, 0.69), (0.0, -0.13, 0.05)

    def on_bow(p: Point, side: float = 1.0) -> Point:
        return (grip[0] + p[0], grip[1] + p[1], grip[2] + p[2] * side)

    bow = [
        *chain([(on_bow(bend, -1.0), 0.034), (grip, 0.036), (on_bow(bend), 0.034)], pal["Horn"], 6),
        *(make_ring_torus("wrap", 0.036, 0.012, 8, 4, on_bow((0.0, 0.018, 0.10), side), pal["Brass"]) for side in (-1.0, 1.0)),
    ]
    limbs, strings = [], []
    for name, side in (("T", 1.0), ("B", -1.0)):
        curve: list[tuple[Point, float]] = [(bend, 0.034), ((0.0, 0.065, 0.35), 0.030), ((0.0, 0.015, 0.54), 0.023), (tip, 0.014), ((0.0, -0.105, 0.755), 0.010)]
        objs = chain([(on_bow(p, side), r) for p, r in curve], pal["Horn"], 6)
        objs.append(make_ring_torus("band", 0.030, 0.009, 8, 4, on_bow((0.0, 0.050, 0.41), side), pal["Brass"]))
        limbs.append(part(f"Limb{name}", on_bow(bend, side), objs))
        # Half a string, 1 m long from where the arrow sits. It's stretched to where it has to reach.
        x, y, z = on_bow(nock)
        half = part(f"String{name}", (x, y, z), [limb((x, y, z), (x, y, z + 1.0), 0.008, 0.008, pal["StringGlow"], 5)])
        half.scale.z = tip[2] - side * nock[2]
        half.rotation_euler.x = 0.0 if side > 0.0 else math.pi
        strings.append(half)
    arms = [
        part("ArmL", left, upper_arm(left, elbow_l)),
        part("ArmR", right, upper_arm(right, elbow_r)),
        part("ForeL", elbow_l, forearm(elbow_l, grip)),
        part("ForeR", elbow_r, forearm(elbow_r, hand)),
        part("Bow", grip, bow),
        *limbs,
        *strings,
    ]
    legs = [part(f"Leg{n}", (s * HIP, 0, HIP_Z), boot_leg(s, pal["DarkCloth"], pal["Leather"], pal["Horn"])) for n, s in (("L", -1.0), ("R", 1.0))]
    return [part("Body", (0, 0, 0), body), part("Head", (0, 0, 0.45), head), *arms, *legs]


def build_tempest(pal: Palette) -> list[Obj]:
    """A storm mage: goggles, hair standing on end, a collar of cloud and a copper lightning rod."""
    team = pal["TeamColor"]
    rng = random.Random(4)
    # A long coat, cut away at the front, over dark clothes.
    body = [
        lathe([(0.15, -0.20), (0.18, -0.05), (0.155, 0.10), (0.20, 0.30), (0.09, 0.44)], 10, pal["DarkCloth"], squash=0.76),
    ]
    bm = bmesh.new()
    steps, rows = 18, 7
    grid = []
    for j in range(rows + 1):
        v = j / rows
        gap = 0.34 + 0.50 * v
        row = []
        for i in range(steps + 1):
            theta = gap + (TAU - 2 * gap) * i / steps
            r = 0.215 - 0.045 * math.sin(math.pi * min(v * 1.9, 1.0)) + 0.20 * v**1.6
            fold = 1.0 + 0.07 * v * math.cos(theta * 8)
            z = 0.38 - 0.98 * v - 0.09 * v * max(0.0, -math.cos(theta))
            row.append(bm.verts.new((math.sin(theta) * r * fold, math.cos(theta) * r * fold * 0.88, z)))
        grid.append(row)
    for a, b in zip(grid, grid[1:]):
        for i in range(steps):
            bm.faces.new((a[i], a[i + 1], b[i + 1], b[i]))
    bmesh.ops.solidify(bm, geom=list(bm.faces), thickness=0.022)
    body.append(make_mesh_object("coat", bm, team))
    for side in (-1.0, 1.0):
        for i in range(3):
            body.append(blob((side * (0.082 + 0.006 * i), 0.165, 0.22 - 0.12 * i), (0.022, 0.016, 0.022), pal["Copper"], 1))
    # Lightning down the back of the coat.
    bolt = [(0.03, 0.22), (-0.08, -0.06), (-0.005, -0.05), (-0.05, -0.30), (0.09, 0.03), (0.02, 0.02), (0.09, 0.22)]
    body.append(slab(bolt, (-0.245, -0.285), pal["StormGlow"]))
    body.append(lathe([(0.180, -0.05), (0.184, 0.01)], 10, pal["Copper"], squash=0.80))
    # The cloud round its neck, with some light in it.
    for i in range(13):
        a = TAU * i / 13
        r = 0.205 + rng.uniform(-0.02, 0.02)
        size = rng.uniform(0.082, 0.112)
        body.append(blob((math.sin(a) * r, math.cos(a) * r * 0.85 - 0.01, 0.415 + rng.uniform(-0.02, 0.03)), (size, size, size * 0.86), pal["Cloud"], 2))
    for a in (0.7, 2.6, 4.3, 5.6):
        body.append(blob((math.sin(a) * 0.285, math.cos(a) * 0.245, 0.40), (0.030, 0.030, 0.030), pal["StormGlow"], 1))

    head = [
        blob((0, 0.01, 0.645), (0.135, 0.140, 0.160), pal["Skin"]),
        blob((0, 0.155, 0.625), (0.022, 0.028, 0.026), pal["Skin"], 1),
        slab([(-0.045, 0.572), (0.045, 0.572), (0.028, 0.555), (-0.028, 0.555)], (0.128, 0.142), pal["Dark"]),
        make_ring_torus("strap", 0.142, 0.020, 14, 5, (0, 0.005, 0.690), pal["Leather"], scale=(1.0, 1.03, 1.3)),
    ]
    for side in (-1.0, 1.0):
        head.append(limb((side * 0.066, 0.118, 0.690), (side * 0.074, 0.180, 0.692), 0.058, 0.052, pal["Copper"], 10))
        head.append(limb((side * 0.073, 0.172, 0.692), (side * 0.075, 0.186, 0.692), 0.042, 0.042, pal["StormGlow"], 10))
    for i in range(17):
        # Swept up and back, as if it had just been struck.
        a = math.pi + (i / 16 - 0.5) * 4.6
        lift = 0.5 + 0.5 * math.cos(a - math.pi)
        foot = (math.sin(a) * 0.105, math.cos(a) * 0.105 - 0.01, 0.735)
        tip = (math.sin(a) * (0.20 + rng.uniform(0, 0.05)), math.cos(a) * 0.20 - 0.05 * lift, 0.93 + 0.15 * lift + rng.uniform(-0.03, 0.05))
        head.append(shard(foot, tip, 0.062, pal["Hair"], 4, rng.uniform(0, 1)))
    head.append(blob((0, -0.02, 0.765), (0.132, 0.135, 0.085), pal["Hair"], 2))
    head.append(shard((0, 0.02, 0.80), (0.02, 0.05, 1.14), 0.070, pal["StormGlow"], 4))

    left, right = (-0.225, 0.0, SHOULDER_Z), (0.225, 0.0, SHOULDER_Z)
    hand = (0.34, 0.31, 0.06)
    rod = [((0.34, 0.31, -0.86), 0.020), ((0.34, 0.31, 0.62), 0.026)]
    arm_r = [
        *chain([(right, 0.078), ((0.36, 0.02, 0.13), 0.064), (hand, 0.050)], team),
        limb((0.355, 0.17, 0.10), (0.345, 0.26, 0.072), 0.082, 0.092, team),
        blob(hand, (0.056, 0.056, 0.060), pal["Leather"], 1),
        *chain(rod, pal["Copper"], 7),
        # A zigzag tip through three rings that get smaller.
        *chain([((0.34, 0.31, 0.60), 0.030), ((0.40, 0.31, 0.72), 0.026), ((0.28, 0.31, 0.80), 0.024), ((0.37, 0.31, 0.92), 0.018), ((0.34, 0.31, 1.06), 0.004)], pal["Copper"], 5),
        *(make_ring_torus("ring", r, 0.013, 16, 5, (0.34, 0.31, z), pal["Brass"], (0.35 * s, 0.25 * s, 0)) for r, z, s in ((0.150, 0.68, 1.0), (0.118, 0.81, -1.0), (0.084, 0.93, 1.0))),
        blob((0.34, 0.31, 0.785), (0.058, 0.058, 0.058), pal["StormGlow"], 2),
        lathe([(0.012, -0.90), (0.036, -0.82), (0.024, -0.78)], 7, pal["Brass"], (0.34, 0.31, 0.0)),
    ]
    arm_l = [
        *chain([(left, 0.078), ((-0.35, 0.03, 0.12), 0.064), ((-0.29, 0.26, 0.10), 0.050)], team),
        limb((-0.325, 0.12, 0.11), (-0.297, 0.22, 0.10), 0.082, 0.092, team),
        blob((-0.285, 0.29, 0.10), (0.052, 0.058, 0.046), pal["Leather"], 1),
        *(limb((-0.285 + dx, 0.32, 0.11), (-0.285 + dx * 2.2, 0.39, 0.155), 0.015, 0.010, pal["Leather"], 5) for dx in (-0.03, 0.0, 0.03)),
        blob((-0.285, 0.41, 0.23), (0.042, 0.042, 0.042), pal["StormGlow"], 1),
    ]
    legs = [part(f"Leg{n}", (s * HIP, 0, HIP_Z), boot_leg(s, pal["DarkCloth"], pal["Leather"], pal["Copper"], 0.95)) for n, s in (("L", -1.0), ("R", 1.0))]
    return [part("Body", (0, 0, 0), body), part("Head", (0, 0, 0.45), head), part("ArmL", left, arm_l), part("ArmR", right, arm_r), *legs]


def sun_rays(at: Point, inner: float, outer: float, count: int, depth: float, material: Mat, span: tuple[float, float] = (0.0, TAU)) -> list[Obj]:
    """Rays round `at`, in the plane that faces forward, long and short in turn."""
    rays = []
    for i in range(count):
        whole = span[1] - span[0] >= TAU
        a = span[0] + (span[1] - span[0]) * i / (count if whole else count - 1)
        tip = outer if i % 2 == 0 else (inner + outer) * 0.52
        half = 0.42 * TAU * inner / max(count, 1) * (TAU / (span[1] - span[0]) if not whole else 1.0) * 0.5 if whole else 0.026
        way, side = (math.sin(a), math.cos(a)), (math.cos(a), -math.sin(a))
        outline = [
            (at[0] + way[0] * inner - side[0] * half, at[2] + way[1] * inner - side[1] * half),
            (at[0] + way[0] * tip, at[2] + way[1] * tip),
            (at[0] + way[0] * inner + side[0] * half, at[2] + way[1] * inner + side[1] * half),
        ]
        rays.append(slab(outline, (at[1] - depth, at[1] + depth), material))
    return rays


def build_warden(pal: Palette) -> list[Obj]:
    """The captain of the watch: white enamel, a rising sun for a crest, and another for a shield."""
    team, white = pal["TeamColor"], pal["Enamel"]
    body = [
        lathe([(0.19, -0.16), (0.215, 0.0), (0.265, 0.24), (0.225, 0.38), (0.10, 0.45)], 12, white, squash=0.80),
        lathe([(0.262, 0.215), (0.272, 0.245), (0.258, 0.275)], 12, pal["Brass"], squash=0.81),
        lathe([(0.225, -0.10), (0.232, -0.02)], 12, pal["Leather"], squash=0.82),
        *sun_rays((0, 0.222, 0.10), 0.040, 0.095, 12, 0.012, pal["SunGlow"]),
        limb((0, 0.20, 0.10), (0, 0.242, 0.10), 0.046, 0.042, pal["Brass"], 12),
    ]
    # A skirt of plates and cloth, front to back.
    for i in range(10):
        a = TAU * i / 10
        out = Vector((math.sin(a), math.cos(a), 0))
        cloth = i % 5 == 0
        length = 0.46 if cloth else 0.27
        top, low = out * 0.20, out * (0.30 if cloth else 0.27)
        body.append(feather((top.x, top.y * 0.85, -0.05), (low.x, low.y * 0.9, -0.05 - length), 0.20 if cloth else 0.17, out[:], team if cloth else white))
    # Half a cape, off the left shoulder.
    for i in range(5):
        x = -0.24 + 0.10 * i
        body.append(feather((x, -0.19, 0.34), (x * 1.25 - 0.02, -0.34 - 0.02 * (i % 2), -0.52 - 0.05 * (i % 2)), 0.185, (0, -1, 0.1), team))
    body.append(lathe([(0.17, 0.36), (0.19, 0.41), (0.142, 0.455)], 12, pal["Brass"], squash=0.86))
    body.append(lathe([(0.150, 0.43), (0.132, 0.50), (0.142, 0.565), (0.10, 0.57)], 12, white, squash=0.92))

    head = [
        blob((0, 0.02, 0.625), (0.125, 0.130, 0.150), pal["Skin"]),
        lathe([(0.145, 0.545), (0.158, 0.63), (0.150, 0.74), (0.100, 0.82), (0.02, 0.845)], 12, white, (0, -0.012, 0), 1.04),
        # The face opening, with a bar down the nose.
        slab([(-0.105, 0.695), (0.105, 0.695), (0.085, 0.545), (0.030, 0.520), (-0.030, 0.520), (-0.085, 0.545)], (0.100, 0.150), pal["Dark"]),
        slab([(-0.017, 0.715), (0.017, 0.715), (0.011, 0.590), (-0.011, 0.590)], (0.12, 0.178), pal["Brass"]),
        make_ring_torus("brow", 0.156, 0.017, 14, 5, (0, -0.012, 0.712), pal["Brass"], scale=(1.0, 1.05, 1.0)),
        *sun_rays((0, -0.02, 0.79), 0.105, 0.305, 9, 0.014, pal["Brass"], (math.radians(-84), math.radians(84))),
        limb((0, -0.045, 0.79), (0, 0.005, 0.79), 0.118, 0.118, pal["SunGlow"], 14),
    ]
    for side in (-1.0, 1.0):
        head.append(blob((side * 0.050, 0.150, 0.642), (0.020, 0.012, 0.015), pal["Horn"], 1))

    left, right = (-0.285, 0.0, SHOULDER_Z), (0.285, 0.0, SHOULDER_Z)

    def pauldron(at: Point, side: float) -> list[Obj]:
        return [
            blob((at[0] + side * 0.01, at[1], at[2] + 0.01), (0.128, 0.135, 0.110), white, 2),
            make_ring_torus("rim", 0.122, 0.016, 14, 5, (at[0] + side * 0.015, at[1], at[2] - 0.02), pal["Brass"], (0, side * 0.25, 0)),
        ]

    hand = (0.33, 0.30, 0.04)
    arm_r = [
        *pauldron(right, 1.0),
        *chain([(right, 0.078), ((0.37, 0.02, 0.10), 0.066), (hand, 0.054)], pal["DarkCloth"]),
        limb((0.365, 0.06, 0.092), (0.338, 0.25, 0.052), 0.080, 0.068, white),
        blob(hand, (0.062, 0.062, 0.062), pal["Leather"], 1),
        # A short, broad sword, pointing up and ahead.
        *move(
            [
                limb((0, 0, -0.09), (0, 0, 0.07), 0.021, 0.021, pal["Leather"], 6),
                blob((0, 0, -0.115), (0.036, 0.036, 0.036), pal["SunGlow"], 1),
                make_box("guard", (0.055, 0.24, 0.042), (0, 0, 0.085), pal["Brass"], 0.016),
                slab([(-0.062, 0.10), (-0.075, 0.42), (-0.055, 0.60), (0.0, 0.74), (0.055, 0.60), (0.075, 0.42), (0.062, 0.10)], (-0.013, 0.013), pal["Steel"], "x"),
                slab([(-0.014, 0.10), (-0.012, 0.56), (0.012, 0.56), (0.014, 0.10)], (-0.018, 0.018), pal["Brass"], "x"),
            ],
            Matrix.Translation(hand) @ Matrix.Rotation(math.radians(-48), 4, "X"),
        ),
    ]
    boss = (-0.30, 0.37, 0.08)
    arm_l = [
        *pauldron(left, -1.0),
        *chain([(left, 0.078), ((-0.38, 0.05, 0.10), 0.066), ((-0.30, 0.28, 0.08), 0.054)], pal["DarkCloth"]),
        limb((-0.375, 0.08, 0.098), (-0.315, 0.25, 0.084), 0.080, 0.068, white),
        limb((boss[0], 0.325, boss[2]), (boss[0], 0.365, boss[2]), 0.305, 0.292, team, 20),
        make_ring_torus("rim", 0.300, 0.024, 22, 6, (boss[0], 0.345, boss[2]), pal["Brass"], (math.radians(90), 0, 0)),
        *sun_rays((boss[0], 0.372, boss[2]), 0.090, 0.262, 16, 0.012, pal["Brass"]),
        blob((boss[0], 0.372, boss[2]), (0.102, 0.050, 0.102), pal["SunGlow"], 2),
    ]
    legs = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        objs = boot_leg(s, pal["DarkCloth"], pal["Leather"], pal["Brass"], 1.06)
        x = s * HIP * 1.06
        objs += [limb((x, 0.028, -0.76), (x, 0.040, -0.50), 0.092, 0.108, white, 8), blob((x, 0.075, -0.46), (0.082, 0.070, 0.082), white, 1)]
        legs.append(part(f"Leg{n}", (s * HIP, 0, HIP_Z), objs))
    return [part("Body", (0, 0, 0), body), part("Head", (0, 0, 0.45), head), part("ArmL", left, arm_l), part("ArmR", right, arm_r), *legs]


def bell(at: Point, scale: float, bronze: Mat, trim: Mat, dark: Mat, segs: int = 16) -> list[Obj]:
    """A bell hanging from `at`."""
    outside = [(0.05, 0.0), (0.17, -0.03), (0.235, -0.12), (0.255, -0.30), (0.295, -0.44), (0.375, -0.55), (0.385, -0.60)]
    inside = [(0.335, -0.60), (0.25, -0.44), (0.21, -0.28), (0.12, -0.12), (0.03, -0.10)]
    profile = [(r * scale, z * scale) for r, z in outside + inside]
    objs = [lathe(profile, segs, bronze, at)]
    for r, z in ((0.262, -0.33), (0.330, -0.495)):
        objs.append(make_ring_torus("band", r * scale, 0.016 * scale, segs, 5, (at[0], at[1], at[2] + z * scale), trim))
    objs.append(limb((at[0], at[1], at[2] - 0.1 * scale), (at[0], at[1], at[2] - 0.62 * scale), 0.022 * scale, 0.030 * scale, dark, 6))
    objs.append(blob((at[0], at[1], at[2] - 0.64 * scale), (0.078 * scale,) * 3, trim, 1))
    return objs


def build_bellringer(pal: Palette) -> list[Obj]:
    """Broad as a door: a quilted coat, copper ear protectors, and the bell itself on a pole."""
    team = pal["TeamColor"]
    rng = random.Random(9)
    body = [
        lathe([(0.27, -0.26), (0.325, -0.08), (0.335, 0.10), (0.33, 0.27), (0.25, 0.41), (0.13, 0.47)], 14, team, squash=0.86),
        lathe([(0.352, -0.10), (0.358, -0.05), (0.345, 0.0)], 14, pal["Leather"], squash=0.88),
        make_box("buckle", (0.15, 0.04, 0.12), (0, 0.312, -0.05), pal["Brass"], 0.020),
        make_box("buckle_in", (0.085, 0.05, 0.06), (0, 0.312, -0.05), pal["Dark"], 0.008),
        lathe([(0.405, -0.44), (0.396, -0.26), (0.352, -0.07)], 14, team, squash=0.88),
        lathe([(0.402, -0.49), (0.416, -0.44), (0.392, -0.39)], 14, pal["Fur"], squash=0.87),
    ]
    # Quilting: seams down the coat, with a stud where they'd cross.
    for i in range(9):
        a = TAU * (i + 0.5) / 9
        pts = [(math.sin(a) * r * 1.012, math.cos(a) * r * 0.872, z) for r, z in ((0.330, 0.02), (0.336, 0.12), (0.330, 0.27), (0.262, 0.39))]
        body += [limb(p, q, 0.011, 0.011, pal["DarkCloth"], 4) for p, q in zip(pts, pts[1:])]
        body.append(blob(pts[1], (0.024, 0.024, 0.024), pal["Brass"], 1))
    # Fur over the shoulders.
    for i in range(16):
        a = TAU * i / 16
        size = rng.uniform(0.085, 0.115)
        body.append(lump((math.sin(a) * 0.245, math.cos(a) * 0.20, 0.42 + rng.uniform(-0.02, 0.02)), (size, size, size * 0.85), pal["Fur"], rng, 0.22, 1))

    head = [
        blob((0, 0.045, 0.615), (0.160, 0.160, 0.165), pal["Skin"]),
        blob((0, 0.205, 0.610), (0.042, 0.046, 0.040), pal["Skin"], 1),
        # A knitted cap with a bobble.
        lathe([(0.168, 0.665), (0.172, 0.715), (0.150, 0.80), (0.080, 0.86), (0.015, 0.875)], 12, team, (0, 0.035, 0), 1.0),
        lathe([(0.176, 0.655), (0.186, 0.685), (0.176, 0.720)], 12, pal["Cream"], (0, 0.035, 0), 1.0),
        lump((0, 0.03, 0.905), (0.058, 0.058, 0.055), pal["Cream"], rng, 0.2, 1),
        # The band of the ear protectors goes over the cap.
        *chain([((math.sin(a) * 0.196, 0.035, 0.625 + math.cos(a) * 0.275), 0.018) for a in (-1.45, -0.95, -0.45, 0.0, 0.45, 0.95, 1.45)], pal["Leather"], 5),
    ]
    for side in (-1.0, 1.0):
        head.append(limb((side * 0.135, 0.035, 0.625), (side * 0.215, 0.035, 0.625), 0.088, 0.096, pal["Leather"], 12))
        head.append(limb((side * 0.205, 0.035, 0.625), (side * 0.262, 0.035, 0.625), 0.100, 0.066, pal["Copper"], 12))
        head.append(blob((side * 0.062, 0.182, 0.655), (0.019, 0.012, 0.022), pal["Dark"], 1))
        head.append(limb((side * 0.030, 0.196, 0.700), (side * 0.100, 0.178, 0.708), 0.017, 0.012, pal["Moustache"], 5))
        # Half a moustache, curled up at the end.
        head += chain([((side * 0.012, 0.215, 0.558), 0.034), ((side * 0.085, 0.205, 0.535), 0.036), ((side * 0.155, 0.165, 0.548), 0.022), ((side * 0.180, 0.150, 0.592), 0.006)], pal["Moustache"], 6)

    left, right = (-0.335, 0.0, SHOULDER_Z - 0.02), (0.335, 0.0, SHOULDER_Z - 0.02)

    def sleeve(shoulder: Point, elbow: Point, hand: Point) -> list[Obj]:
        cuff = tuple(e + (h - e) * 0.80 for e, h in zip(elbow, hand))
        return [
            *chain([(shoulder, 0.125), (elbow, 0.100), (cuff, 0.085)], team, 9),
            blob(shoulder, (0.130, 0.130, 0.125), team, 2),
            lump(cuff, (0.098, 0.098, 0.092), pal["Fur"], rng, 0.18, 1),
            blob(hand, (0.080, 0.080, 0.080), pal["Leather"], 1),
        ]

    # The pole reaches forward out of the right hand, low enough to see over, and the bell hangs on
    # its far end like the head of a hammer.
    hand = (0.36, 0.33, 0.03)
    foot, tip = Vector((0.37, -0.42, -0.20)), Vector((0.35, 0.98, 0.21))
    along = (tip - foot).normalized()
    hung = Matrix.Translation(foot + along * 1.32) @ Matrix.Rotation(math.radians(16), 4, "X")
    arm_r = [
        *sleeve(right, (0.46, 0.04, 0.10), hand),
        limb(foot[:], tip[:], 0.032, 0.032, pal["Timber"], 8),
        *(limb((foot + along * t)[:], (foot + along * (t + 0.05))[:], 0.043, 0.043, pal["Brass"], 8) for t in (0.0, 0.62, 1.04, 1.40)),
        *move([*bell((0, 0, 0.02), 0.80, pal["Brass"], pal["Copper"], pal["Dark"]), make_ring_torus("rune", 0.205, 0.012, 16, 5, (0, 0, -0.17), pal["SunGlow"])], hung),
    ]
    arm_l = sleeve(left, (-0.46, 0.06, 0.08), (-0.33, 0.32, 0.03))
    legs = [part(f"Leg{n}", (s * HIP, 0, HIP_Z), boot_leg(s, pal["DarkCloth"], pal["Leather"], pal["Fur"], 1.35)) for n, s in (("L", -1.0), ("R", 1.0))]
    return [part("Body", (0, 0, 0), body), part("Head", (0, 0, 0.47), head), part("ArmL", left, arm_l), part("ArmR", right, arm_r), *legs]


# ---------------------------------------------------------------------------
# The frostborn (origin at their feet, facing +Y)
# ---------------------------------------------------------------------------


def build_nibbler(pal: Palette) -> list[Obj]:
    """A scuttling clump of ice with a lantern for a belly and far too much mouth."""
    rng = random.Random(1)
    body = [
        lump((0, -0.04, 0.44), (0.30, 0.34, 0.22), pal["IceDeep"], rng, 0.10),
        blob((0, 0.02, 0.33), (0.215, 0.235, 0.175), pal["EmberGlow"], 2),
        # Ribs over the glow.
        *(make_ring_torus("rib", 0.225, 0.022, 12, 4, (0, y, 0.36), pal["Slate"], (math.radians(90), 0, 0)) for y in (-0.13, 0.0, 0.13)),
    ]
    for i in range(11):
        a, r = rng.uniform(-1.1, 1.1), rng.uniform(-0.26, 0.12)
        foot = (math.sin(a) * 0.20, r, 0.52 + 0.08 * math.cos(a))
        tip = (math.sin(a) * 0.40, r - 0.16, 0.56 + 0.34 * math.cos(a) + rng.uniform(-0.04, 0.10))
        body.append(shard(foot, tip, 0.075, pal["Ice"], 5, rng.uniform(0, 1)))
    head = [
        lump((0, 0.33, 0.47), (0.205, 0.17, 0.135), pal["IceDeep"], rng, 0.08),
        slab([(-0.17, 0.445), (0.17, 0.445), (0.13, 0.355), (-0.13, 0.355)], (0.30, 0.468), pal["Dark"]),
        lump((0, 0.36, 0.335), (0.165, 0.135, 0.048), pal["IceDeep"], rng, 0.08),
    ]
    for i in range(6):
        x = -0.135 + 0.054 * i
        head.append(shard((x, 0.475 - abs(x) * 0.35, 0.455), (x, 0.490 - abs(x) * 0.35, 0.375), 0.022, pal["Snow"], 4))
        if i < 5:
            head.append(shard((x + 0.027, 0.470 - abs(x) * 0.35, 0.345), (x + 0.027, 0.485 - abs(x) * 0.35, 0.425), 0.020, pal["Snow"], 4))
    for side in (-1.0, 1.0):
        head.append(blob((side * 0.105, 0.435, 0.555), (0.052, 0.045, 0.052), pal["FrostGlow"], 2))
        head.append(blob((side * 0.105, 0.475, 0.560), (0.016, 0.012, 0.028), pal["Dark"], 1))
        head.append(shard((side * 0.10, 0.36, 0.58), (side * 0.20, 0.27, 0.83), 0.045, pal["Ice"], 4))

    # Six legs: they step three at a time, as two groups.
    def leg(side: float, y: float) -> list[Obj]:
        return [
            *chain([((side * 0.18, y * 0.7, 0.40), 0.052), ((side * 0.44, y, 0.58), 0.040), ((side * 0.56, y * 1.25, 0.02), 0.012)], pal["Slate"], 5),
            shard((side * 0.44, y, 0.57), (side * 0.52, y, 0.76), 0.038, pal["Ice"], 4),
        ]

    group_l = [*leg(-1.0, 0.24), *leg(1.0, 0.0), *leg(-1.0, -0.26)]
    group_r = [*leg(1.0, 0.24), *leg(-1.0, 0.0), *leg(1.0, -0.26)]
    return [part("Body", (0, 0, 0.40), body), part("Head", (0, 0.22, 0.44), head), part("LegL", (0, 0, 0.42), group_l), part("LegR", (0, 0, 0.42), group_r)]


def build_spitter(pal: Palette) -> list[Obj]:
    """A toad made of packed snow, with a throat full of glowing slush and frozen reeds on its back."""
    rng = random.Random(2)
    body = [
        lump((0, -0.12, 0.60), (0.52, 0.56, 0.46), pal["Snow"], rng, 0.09),
        lump((0, -0.18, 0.34), (0.56, 0.54, 0.28), pal["Ice"], rng, 0.10),
    ]
    for i in range(9):
        a, y = rng.uniform(-1.0, 1.0), rng.uniform(-0.50, 0.05)
        foot = (math.sin(a) * 0.36, y, 0.88 + 0.10 * math.cos(a))
        body.append(shard(foot, (foot[0] * 1.5, y - 0.20, foot[2] + rng.uniform(0.22, 0.46)), 0.075, pal["IceDeep"], 5))
    for x, y, h in ((-0.10, -0.32, 0.62), (0.05, -0.38, 0.80), (0.16, -0.26, 0.54)):
        body.append(limb((x, y, 0.95), (x * 1.5, y - 0.08, 0.95 + h), 0.016, 0.011, pal["Timber"], 5))
        body.append(limb((x * 1.42, y - 0.066, 0.95 + h * 0.76), (x * 1.5, y - 0.08, 0.95 + h), 0.036, 0.034, pal["TimberDark"], 6))
    head = [
        lump((0, 0.36, 0.86), (0.42, 0.32, 0.20), pal["Snow"], rng, 0.07),
        lump((0, 0.40, 0.70), (0.44, 0.33, 0.085), pal["Ice"], rng, 0.05),
        blob((0, 0.385, 0.768), (0.392, 0.292, 0.042), pal["Dark"], 2),
        # The throat, which swells before it spits.
        blob((0, 0.42, 0.50), (0.30, 0.25, 0.20), pal["FrostGlow"], 2),
        *(make_ring_torus("fold", 0.292, 0.024, 16, 4, (0, 0.42, z), pal["Ice"], scale=(1.0, 0.86, 1.0)) for z in (0.44, 0.56)),
    ]
    for side in (-1.0, 1.0):
        head.append(lump((side * 0.27, 0.36, 1.05), (0.135, 0.130, 0.130), pal["Snow"], rng, 0.05))
        head.append(blob((side * 0.285, 0.440, 1.075), (0.088, 0.070, 0.088), pal["FrostGlow"], 2))
        head.append(slab([(side * 0.285 - 0.062, 1.088), (side * 0.285 + 0.062, 1.088), (side * 0.285 + 0.050, 1.066), (side * 0.285 - 0.050, 1.066)], (0.46, 0.522), pal["Dark"]))
    legs = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        objs = [
            lump((s * 0.52, -0.26, 0.34), (0.20, 0.32, 0.26), pal["Snow"], rng, 0.10),
            *chain([((s * 0.56, -0.40, 0.30), 0.12), ((s * 0.62, 0.02, 0.10), 0.075)], pal["Ice"], 6),
            lump((s * 0.62, 0.10, 0.055), (0.17, 0.24, 0.055), pal["IceDeep"], rng, 0.10, 1),
            *chain([((s * 0.36, 0.28, 0.44), 0.095), ((s * 0.47, 0.38, 0.22), 0.068), ((s * 0.44, 0.48, 0.05), 0.060)], pal["Ice"], 6),
            lump((s * 0.45, 0.54, 0.045), (0.13, 0.15, 0.045), pal["IceDeep"], rng, 0.10, 1),
        ]
        legs.append(part(f"Leg{n}", (s * 0.46, -0.1, 0.36), objs))
    return [part("Body", (0, -0.12, 0.40), body), part("Head", (0, 0.20, 0.74), head), *legs]


def build_brute(pal: Palette) -> list[Obj]:
    """A boulder that got up: all shoulders, with blocks of ice for fists and no neck at all."""
    rng = random.Random(3)
    body = [
        lump((0, -0.10, 1.60), (0.86, 0.60, 0.62), pal["Slate"], rng, 0.13),
        lump((0, 0.02, 1.02), (0.58, 0.46, 0.44), pal["StoneDark"], rng, 0.12),
        lump((0, -0.22, 2.06), (0.74, 0.48, 0.20), pal["Snow"], rng, 0.12),
        # Cracks with the cold shining through.
        slab([(-0.05, 1.50), (0.10, 1.34), (0.02, 1.30), (0.16, 1.02), (-0.06, 1.22), (0.01, 1.28), (-0.13, 1.44)], (0.40, 0.535), pal["FrostGlow"]),
        make_ring_torus("belt", 0.56, 0.055, 14, 5, (0, 0.02, 0.86), pal["Leather"], scale=(1.0, 0.84, 1.0)),
    ]
    for i in range(12):
        a = rng.uniform(-1.25, 1.25)
        foot = (math.sin(a) * 0.62, -0.36, 1.72 + 0.34 * math.cos(a))
        tip = (math.sin(a) * 0.98, -0.72 - rng.uniform(0, 0.18), 1.92 + 0.62 * math.cos(a) + rng.uniform(0, 0.18))
        body.append(shard(foot, tip, 0.15, pal["Ice"], 5, rng.uniform(0, 1)))
    head = [
        lump((0, 0.44, 1.78), (0.30, 0.27, 0.25), pal["StoneDark"], rng, 0.10),
        lump((0, 0.50, 1.90), (0.33, 0.24, 0.10), pal["Slate"], rng, 0.10),
        slab([(-0.21, 1.835), (0.21, 1.835), (0.16, 1.775), (-0.16, 1.775)], (0.60, 0.735), pal["FrostGlow"]),
        lump((0, 0.56, 1.60), (0.27, 0.20, 0.105), pal["Slate"], rng, 0.10),
    ]
    for side in (-1.0, 1.0):
        head.append(shard((side * 0.17, 0.68, 1.60), (side * 0.22, 0.80, 1.86), 0.055, pal["Snow"], 4))
        head.append(shard((side * 0.22, 0.44, 1.92), (side * 0.50, 0.40, 2.22), 0.085, pal["Ice"], 5))
    arms = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        shoulder = (s * 0.84, 0.0, 1.78)
        objs = [
            lump(shoulder, (0.33, 0.34, 0.33), pal["Slate"], rng, 0.13),
            *chain([(shoulder, 0.22), ((s * 1.10, 0.10, 1.12), 0.19), ((s * 1.02, 0.36, 0.66), 0.21)], pal["StoneDark"], 7),
            lump((s * 1.03, 0.36, 0.56), (0.33, 0.36, 0.33), pal["Ice"], rng, 0.17, 1),
            make_ring_torus("strap", 0.235, 0.045, 10, 5, (s * 1.045, 0.29, 0.86), pal["Leather"], (0.5, 0, 0)),
        ]
        for i in range(4):
            objs.append(shard((s * 1.03 + (i - 1.5) * 0.14, 0.58, 0.52), (s * 1.03 + (i - 1.5) * 0.19, 0.86, 0.44), 0.078, pal["IceDeep"], 4))
        arms.append(part(f"Arm{n}", shoulder, objs))
    legs = [
        part(
            f"Leg{n}",
            (s * 0.32, 0, 0.86),
            [
                *chain([((s * 0.32, 0, 0.88), 0.24), ((s * 0.38, 0.06, 0.44), 0.19), ((s * 0.38, 0, 0.14), 0.19)], pal["StoneDark"], 7),
                lump((s * 0.39, 0.09, 0.13), (0.27, 0.35, 0.15), pal["Slate"], rng, 0.10, 1),
                lump((s * 0.39, 0.17, 0.50), (0.17, 0.14, 0.17), pal["Ice"], rng, 0.14, 1),
            ],
        )
        for n, s in (("L", -1.0), ("R", 1.0))
    ]
    return [part("Body", (0, 0, 0.95), body), part("Head", (0, 0.24, 1.76), head), *arms, *legs]


def build_colossus(pal: Palette) -> list[Obj]:
    """A piece of the glacier that walks, with what it dragged along on its shoulders: a watchtower
    on one and a stand of pines on the other."""
    rng = random.Random(5)
    ice, deep, snow = pal["Ice"], pal["IceDeep"], pal["Snow"]

    def slabs(at: Point, size: Point, count: int, spread: float, material: Mat) -> list[Obj]:
        """Crystals standing close together, as in a broken-off block."""
        objs = []
        for _ in range(count):
            x, y = (at[k] + rng.uniform(-spread, spread) * size[k] for k in (0, 1))
            h = size[2] * rng.uniform(0.75, 1.15)
            lean = (rng.uniform(-0.14, 0.14) * h, rng.uniform(-0.14, 0.14) * h)
            objs.append(shard((x, y, at[2] - h * 0.5), (x + lean[0], y + lean[1], at[2] + h * 0.72), min(size[0], size[1]) * rng.uniform(0.42, 0.62), material, 6, rng.uniform(0, 1)))
        return objs

    body = [
        lump((0, -0.12, 3.62), (1.42, 0.98, 1.02), deep, rng, 0.13),
        lump((0, 0.0, 2.45), (0.90, 0.72, 0.74), ice, rng, 0.12),
        lump((0, -0.30, 4.42), (1.36, 0.86, 0.34), snow, rng, 0.12),
        *slabs((-0.55, -0.55, 3.70), (0.80, 0.60, 1.9), 5, 0.6, ice),
        *slabs((0.55, -0.55, 3.60), (0.80, 0.60, 1.9), 5, 0.6, ice),
        # Its heart: a cave of cold light behind ribs of ice.
        lump((0, 0.66, 3.30), (0.52, 0.40, 0.56), pal["Dark"], rng, 0.08),
        blob((0, 0.80, 3.30), (0.36, 0.34, 0.40), pal["FrostGlow"], 2),
        *(limb((s * 0.60, 0.72, 3.30 + dz), (s * 0.06, 1.18, 3.24 + dz), 0.105, 0.045, deep, 5) for s in (-1.0, 1.0) for dz in (-0.34, 0.02, 0.38)),
    ]
    # The watchtower, leaning.
    tower = [
        lathe([(0.46, 0.0), (0.40, 0.95), (0.40, 1.0)], 9, pal["Stone"]),
        lathe([(0.50, 0.98), (0.50, 1.20)], 9, pal["StoneDark"]),
        lathe([(0.60, 1.18), (0.30, 1.62), (0.02, 1.98)], 9, pal["Verdigris"]),
        *(make_box("window", (0.13, 0.10, 0.24), (math.sin(a) * 0.40, math.cos(a) * 0.40, 0.58), pal["WindowGlow"], 0.0, (0, 0, -a)) for a in (0.0, 2.2, 4.3)),
    ]
    body += move(tower, Matrix.Translation((-1.12, -0.18, 4.22)) @ Matrix.Rotation(math.radians(-17), 4, "Y"))
    for x, y, h in ((0.86, -0.10, 1.35), (1.26, -0.34, 1.05), (1.18, 0.16, 0.85)):
        body.append(limb((x, y, 4.20), (x + 0.10, y, 4.62), 0.065, 0.055, pal["TimberDark"], 6))
        for k in range(3):
            z = 4.48 + h * 0.27 * k
            body.append(lathe([(0.36 - 0.09 * k, 0.0), (0.02, h * 0.46)], 8, pal["Pine"] if k < 2 else snow, (x + 0.05 + 0.05 * k, y, z)))

    head = [
        lump((0, 0.78, 4.32), (0.46, 0.44, 0.40), deep, rng, 0.11),
        lump((0, 0.84, 4.58), (0.52, 0.40, 0.17), snow, rng, 0.12),
        lump((0, 0.98, 4.02), (0.43, 0.33, 0.15), ice, rng, 0.10),
        slab([(-0.33, 4.14), (0.33, 4.14), (0.26, 4.06), (-0.26, 4.06)], (0.90, 1.255), pal["Dark"]),
    ]
    for side in (-1.0, 1.0):
        head.append(slab([(side * 0.08, 4.35), (side * 0.31, 4.45), (side * 0.27, 4.30)], (1.0, 1.215), pal["FrostGlow"]))
        # A beard of icicles, and horns that grow sideways.
        for i in range(3):
            x = side * (0.07 + 0.13 * i)
            head.append(shard((x, 1.18 - 0.05 * i, 3.98), (x * 1.05, 1.22 - 0.05 * i, 3.52 + 0.10 * i), 0.070, ice, 5))
        head.append(shard((side * 0.36, 0.76, 4.52), (side * 1.02, 0.86, 4.86), 0.15, ice, 5))
    arms = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        shoulder = (s * 1.42, 0.0, 3.95)
        fist = (s * 1.74, 0.62, 1.42)
        objs = [
            lump(shoulder, (0.58, 0.58, 0.54), deep, rng, 0.14),
            *chain([(shoulder, 0.38), ((s * 1.90, 0.14, 2.62), 0.32), (fist, 0.36)], ice, 7),
            lump((s * 1.90, 0.10, 2.66), (0.44, 0.44, 0.42), deep, rng, 0.14, 1),
            lump(fist, (0.60, 0.62, 0.60), deep, rng, 0.15, 1),
            lump((shoulder[0], shoulder[1], 4.36), (0.46, 0.46, 0.17), snow, rng, 0.14, 1),
        ]
        for i in range(5):
            a = TAU * i / 5
            objs.append(shard((fist[0] + math.sin(a) * 0.40, fist[1] + 0.26, fist[2] + math.cos(a) * 0.36), (fist[0] + math.sin(a) * 0.62, fist[1] + 0.92, fist[2] + math.cos(a) * 0.50), 0.16, ice, 5))
        arms.append(part(f"Arm{n}", shoulder, objs))
    legs = [
        part(
            f"Leg{n}",
            (s * 0.62, 0, 2.05),
            [
                *chain([((s * 0.62, 0, 2.10), 0.46), ((s * 0.74, 0.12, 1.12), 0.36), ((s * 0.74, 0.0, 0.34), 0.42)], ice, 7),
                lump((s * 0.68, 0.0, 2.08), (0.60, 0.60, 0.50), deep, rng, 0.13, 1),
                lump((s * 0.76, 0.14, 0.30), (0.56, 0.68, 0.32), deep, rng, 0.13, 1),
                lump((s * 0.74, 0.34, 1.20), (0.34, 0.26, 0.34), deep, rng, 0.13, 1),
                *(shard((s * 0.76 + dx, 0.62, 0.20), (s * 0.76 + dx * 1.3, 1.02, 0.08), 0.14, ice, 5) for dx in (-0.30, 0.0, 0.30)),
            ],
        )
        for n, s in (("L", -1.0), ("R", 1.0))
    ]
    return [part("Body", (0, 0, 2.2), body), part("Head", (0, 0.45, 4.25), head), *arms, *legs]


def build_rimewing(pal: Palette) -> list[Obj]:
    """Something the wind put together out of torn sails, driftwood and ice: more wing than body, with
    a long jaw and a tail like a broken oar."""
    rng = random.Random(7)
    ice, deep, dark = pal["Ice"], pal["IceDeep"], pal["Slate"]
    body = [
        lump((0, 0.02, 0.48), (0.22, 0.40, 0.19), deep, rng, 0.10),
        blob((0, 0.12, 0.40), (0.145, 0.22, 0.125), pal["FrostGlow"], 2),
        *(make_ring_torus("rib", 0.205 - 0.03 * abs(i - 1), 0.024, 12, 4, (0, -0.12 + 0.16 * i, 0.46), dark, (math.radians(90), 0, 0)) for i in range(3)),
        *chain([((0, -0.30, 0.48), 0.10), ((0, -0.62, 0.52), 0.055), ((0, -0.92, 0.46), 0.030)], dark, 6),
        # The tail's blade.
        slab([(-0.03, 0.40), (-0.20, 0.52), (-0.17, 0.80), (0.0, 0.70), (0.17, 0.80), (0.20, 0.52), (0.03, 0.40)], (-0.015, 0.015), ice),
    ]
    move(body[-1:], Matrix.Translation((0, -0.44, 0.46)) @ Matrix.Rotation(math.radians(90), 4, "X"))
    for i in range(6):
        y = 0.26 - 0.13 * i
        body.append(shard((0, y, 0.60), (rng.uniform(-0.05, 0.05), y - 0.16, 0.80 + 0.07 * math.sin(i)), 0.055, ice, 4))
    head = [
        lump((0, 0.52, 0.56), (0.155, 0.20, 0.125), deep, rng, 0.08),
        # A long jaw, half open.
        shard((0, 0.56, 0.57), (0, 1.10, 0.50), 0.105, ice, 5),
        shard((0, 0.54, 0.47), (0, 0.96, 0.33), 0.075, dark, 5),
        blob((0, 0.66, 0.485), (0.050, 0.16, 0.030), pal["FrostGlow"], 1),
    ]
    for side in (-1.0, 1.0):
        head.append(blob((side * 0.115, 0.60, 0.615), (0.046, 0.050, 0.040), pal["FrostGlow"], 2))
        head.append(shard((side * 0.09, 0.46, 0.64), (side * 0.20, 0.16, 0.86), 0.050, ice, 4))
        for i in range(3):
            y = 0.72 + 0.10 * i
            head.append(shard((side * (0.058 - 0.014 * i), y, 0.535), (side * (0.058 - 0.014 * i), y + 0.01, 0.455), 0.016, pal["Snow"], 4))
    wings = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        shoulder = (s * 0.17, 0.12, 0.56)
        elbow, wrist = (s * 0.66, 0.34, 0.68), (s * 1.02, 0.30, 0.64)
        tips = [(s * 1.72, 0.02, 0.58), (s * 1.42, -0.42, 0.52), (s * 0.94, -0.62, 0.50), (s * 0.42, -0.58, 0.48)]
        spars: list[tuple[Point, Point]] = [
            (wrist, tips[0]),
            (wrist, tips[1]),
            (elbow, tips[2]),
            (shoulder, tips[3]),
            (shoulder, (s * 0.14, -0.40, 0.50)),
        ]
        objs = [
            *chain([(shoulder, 0.060), (elbow, 0.046), (wrist, 0.036), (tips[0], 0.012)], dark, 6),
            limb(wrist, tips[1], 0.026, 0.009, dark, 5),
            limb(elbow, tips[2], 0.028, 0.009, dark, 5),
            limb(shoulder, tips[3], 0.028, 0.010, dark, 5),
            sail(spars, 0.30, pal["ShroudPale"]),
            # The skin in front of the arm.
            sail([(shoulder, shoulder), (elbow, (s * 0.44, 0.42, 0.63)), (wrist, wrist)], 0.0, pal["ShroudPale"]),
            shard(wrist, (s * 1.13, 0.52, 0.72), 0.040, ice, 4),
            shard(elbow, (s * 0.72, 0.42, 0.92), 0.048, ice, 4),
        ]
        # Icicles along the edge.
        for tip in tips[1:]:
            objs.append(shard(tip, (tip[0] * 1.03, tip[1] - 0.13, tip[2] - 0.10), 0.026, ice, 4))
        wings.append(part(f"Arm{n}", shoulder, objs))
    claws = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        hip = (s * 0.12, -0.10, 0.36)
        objs = [*chain([(hip, 0.045), ((s * 0.17, -0.18, 0.20), 0.034), ((s * 0.17, -0.06, 0.09), 0.030)], dark, 5)]
        for dx in (-0.07, 0.0, 0.07):
            objs.append(shard((s * 0.17 + dx * 0.4, -0.05, 0.09), (s * 0.17 + dx, 0.09, -0.02), 0.022, ice, 4))
        claws.append(part(f"Leg{n}", hip, objs))
    return [part("Body", (0, 0, 0.46), body), part("Head", (0, 0.36, 0.54), head), *wings, *claws]


def build_chanter(pal: Palette) -> list[Obj]:
    """A tall singer in a frozen shroud, with a smooth mask, a round open mouth, and a staff hung with
    icicles that ring."""
    rng = random.Random(8)
    ice, shroud, pale, glow = pal["Ice"], pal["Shroud"], pal["ShroudPale"], pal["SongGlow"]
    body = [
        lathe([(0.40, 0.16), (0.34, 0.55), (0.23, 1.02), (0.27, 1.36), (0.30, 1.54), (0.13, 1.70)], 12, shroud, squash=0.84),
        # A cape over the shoulders, open in front.
        lathe([(0.44, 1.18), (0.41, 1.40), (0.31, 1.62), (0.14, 1.74)], 12, pale, (0, -0.045, 0.0), 0.80),
        make_ring_torus("cord", 0.245, 0.026, 14, 5, (0, 0, 1.03), pal["Copper"], scale=(1.0, 0.86, 1.0)),
        # What it sings with.
        blob((0, 0.215, 1.28), (0.070, 0.050, 0.105), glow, 2),
    ]
    for i in range(14):
        a = TAU * i / 14
        x, y = math.sin(a) * 0.385, math.cos(a) * 0.385 * 0.84
        body.append(shard((x, y, 0.24), (x * 1.06, y * 1.06, 0.02 + rng.uniform(0.0, 0.09)), 0.062, ice if i % 3 else pale, 4))
    for i in range(9):
        a = math.pi * (0.25 + 1.5 * i / 8)
        x, y = math.sin(a) * 0.42, math.cos(a) * 0.42 * 0.80 - 0.045
        body.append(shard((x, y, 1.21), (x * 1.04, y * 1.04, 0.98 - rng.uniform(0.0, 0.10)), 0.040, ice, 4))
    head = [
        # The hood, with ice standing up from it.
        lump((0, -0.03, 1.90), (0.215, 0.225, 0.255), shroud, rng, 0.04),
        shard((0, -0.10, 2.04), (0, -0.30, 2.34), 0.120, shroud, 6),
        blob((0, 0.105, 1.875), (0.150, 0.115, 0.205), pal["Dark"], 2),
        blob((0, 0.135, 1.890), (0.128, 0.110, 0.185), pal["Enamel"], 2),
        blob((0, 0.232, 1.800), (0.044, 0.026, 0.058), pal["Dark"], 2),
        blob((0, 0.246, 1.800), (0.026, 0.016, 0.038), glow, 1),
        shard((0, 0.225, 1.975), (0, 0.232, 2.055), 0.022, glow, 4),
    ]
    for side in (-1.0, 1.0):
        # Eyes shut in song: two slanted slits.
        head.append(slab([(side * 0.030, 1.905), (side * 0.092, 1.935), (side * 0.090, 1.915), (side * 0.030, 1.888)], (0.20, 0.250), glow))
        for i in range(3):
            foot = (side * (0.11 + 0.035 * i), -0.02 - 0.05 * i, 2.02 - 0.06 * i)
            tip = (side * (0.20 + 0.13 * i), -0.08 - 0.07 * i, 2.36 - 0.11 * i)
            head.append(shard(foot, tip, 0.042, ice, 4))
    arms = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        shoulder = (s * 0.29, 0.0, 1.56)
        hand = (s * 0.40, 0.36, 1.12)
        objs = [
            limb(shoulder, (s * 0.41, 0.12, 1.30), 0.085, 0.110, shroud, 8),
            # A sleeve that hangs wide.
            limb((s * 0.41, 0.10, 1.32), (s * 0.405, 0.31, 1.13), 0.095, 0.150, pale, 8),
            blob((s * 0.41, 0.12, 1.31), (0.112, 0.112, 0.112), shroud, 1),
            lump(hand, (0.055, 0.070, 0.055), pal["IceDeep"], rng, 0.08, 1),
        ]
        for i in range(3):
            objs.append(shard((hand[0] + 0.032 * (i - 1), hand[1] + 0.03, hand[2]), (hand[0] + 0.055 * (i - 1), hand[1] + 0.17, hand[2] + 0.02), 0.020, pal["IceDeep"], 4))
        if s > 0:
            x, y = hand[0], hand[1] + 0.05
            objs.append(limb((x, y, 0.06), (x, y, 2.22), 0.026, 0.022, pal["TimberDark"], 6))
            # A hoop on top, with a light in it and chimes under it.
            objs.append(make_ring_torus("hoop", 0.185, 0.022, 18, 5, (x, y, 2.40), pal["Copper"], (math.radians(90), 0, 0)))
            objs.append(shard((x, y, 2.28), (x, y, 2.55), 0.070, glow, 6))
            for i in range(5):
                dx = 0.085 * (i - 2)
                top = 2.40 - math.sqrt(max(0.185**2 - dx**2, 0.0))
                objs.append(shard((x + dx, y, top), (x + dx, y, top - 0.20 - 0.05 * (i % 2)), 0.022, ice, 4))
        arms.append(part(f"Arm{n}", shoulder, objs))
    legs = [
        part(f"Leg{n}", (s * 0.13, 0, 0.50), [limb((s * 0.13, 0, 0.50), (s * 0.14, 0.02, 0.10), 0.09, 0.07, pal["Slate"], 6), lump((s * 0.14, 0.08, 0.055), (0.085, 0.16, 0.055), pal["IceDeep"], rng, 0.08, 1)])
        for n, s in (("L", -1.0), ("R", 1.0))
    ]
    return [part("Body", (0, 0, 0.9), body), part("Head", (0, 0.0, 1.72), head), *arms, *legs]


def build_rumbler(pal: Palette) -> list[Obj]:
    """A beetle of a boulder in bands of ice, packed so full of cold that it shines through every
    seam. Rolled up it's nearly a ball."""
    rng = random.Random(9)
    middle, radius = 0.75, 0.70
    body = [blob((0, 0, middle), (radius * 0.90,) * 3, pal["FrostGlow"], 3)]
    side_on = (0.0, math.radians(90), 0.0)
    bands = 5
    for i in range(bands):
        x = (i - (bands - 1) / 2) * 0.27
        r = math.sqrt(max(radius**2 - x**2, 0.05))
        # Plates all the way around, with gaps between them where it shines.
        plates = 9 if abs(x) < 0.4 else 7
        for k in range(plates):
            a = TAU * (k + 0.5 * (i % 2)) / plates
            at = (x, math.cos(a) * r * 0.95, middle + math.sin(a) * r * 0.95)
            wide = TAU * r / plates * 0.60
            plate = lump((0, 0, 0), (0.158, wide, 0.115), pal["Slate"] if (k + i) % 3 else pal["StoneDark"], rng, 0.10, 1)
            turn = Matrix.Rotation(a - math.radians(90), 4, "X")
            body += move([plate], Matrix.Translation(at) @ turn)
            if (k + i) % 3 == 0:
                out = Vector((x * 0.5, math.cos(a), math.sin(a))).normalized()
                foot = Vector(at) + out * 0.03
                body.append(shard(tuple(foot), tuple(foot + out * 0.17), 0.075, pal["Ice"], 5, rng.uniform(0, 1)))
    for side in (-1.0, 1.0):
        body.append(lump((side * 0.62, 0, middle), (0.13, 0.36, 0.36), pal["IceDeep"], rng, 0.12))
        body.append(make_ring_torus("hub", 0.21, 0.035, 14, 5, (side * 0.735, 0, middle), pal["FrostGlow"], side_on))
        body.append(lump((side * 0.72, 0, middle), (0.07, 0.15, 0.15), pal["Ice"], rng, 0.10, 1))
    head = [
        lump((0, 0.66, 0.60), (0.26, 0.22, 0.20), pal["IceDeep"], rng, 0.10),
        lump((0, 0.80, 0.50), (0.18, 0.14, 0.10), pal["Slate"], rng, 0.10, 1),
    ]
    for side in (-1.0, 1.0):
        head.append(blob((side * 0.125, 0.835, 0.665), (0.056, 0.040, 0.056), pal["FrostGlow"], 2))
        head.append(blob((side * 0.120, 0.868, 0.665), (0.018, 0.014, 0.030), pal["Dark"], 1))
        head.append(slab([(side * 0.050, 0.760), (side * 0.205, 0.735), (side * 0.200, 0.705), (side * 0.050, 0.722)], (0.80, 0.880), pal["Slate"]))
        head.append(shard((side * 0.13, 0.62, 0.76), (side * 0.24, 0.72, 1.00), 0.050, pal["Ice"], 4))
        head.append(shard((side * 0.10, 0.90, 0.46), (side * 0.12, 1.00, 0.60), 0.030, pal["Snow"], 4))
    legs = []
    for n, s in (("L", -1.0), ("R", 1.0)):
        objs = []
        for y in (0.34, -0.34):
            objs += chain([((s * 0.34, y * 0.8, 0.36), 0.115), ((s * 0.44, y * 1.1, 0.16), 0.090)], pal["StoneDark"], 6)
            objs.append(lump((s * 0.45, y * 1.1 + 0.05, 0.07), (0.13, 0.17, 0.07), pal["IceDeep"], rng, 0.10, 1))
        legs.append(part(f"Leg{n}", (s * 0.36, 0, 0.42), objs))
    return [part("Body", (0, 0, middle), body), part("Head", (0, 0.48, 0.62), head), *legs]


CHARACTERS: list[tuple[str, Callable[[Palette], list[Obj]]]] = [
    ("kestrel", build_kestrel),
    ("tempest", build_tempest),
    ("warden", build_warden),
    ("bellringer", build_bellringer),
    ("nibbler", build_nibbler),
    ("spitter", build_spitter),
    ("brute", build_brute),
    ("colossus", build_colossus),
    ("rimewing", build_rimewing),
    ("chanter", build_chanter),
    ("rumbler", build_rumbler),
]


# ---------------------------------------------------------------------------
# Pieces of the keep (origin on the ground they stand on, front = +Y, towards the lake)
# ---------------------------------------------------------------------------


def brick_ring(radius: float, z: float, height: float, count: int, material: Mat, rng: random.Random, turn: float = 0.0, skip: float = 0.0) -> list[Obj]:
    """Stones standing a little proud of a round wall, here and there."""
    stones = []
    for i in range(count):
        if rng.random() < skip:
            continue
        a = TAU * (i + turn) / count
        width = TAU * radius / count * 0.86
        stones.append(make_box("stone", (width, 0.16, height * 0.84), (math.sin(a) * radius, math.cos(a) * radius, z), material, 0.035, (0, 0, -a)))
    return stones


def snow_cap(size: tuple[float, float], at: Point, material: Mat, rng: random.Random, height: float = 0.16) -> Obj:
    """Snow lying on something `size` wide and deep, sagging over its edges."""
    bm = bmesh.new()
    n = 5
    top = [
        [
            bm.verts.new((
                at[0] + (i / n - 0.5) * size[0] * 1.10,
                at[1] + (j / n - 0.5) * size[1] * 1.10,
                at[2] + height * (1.0 - 0.85 * max(abs(i / n - 0.5), abs(j / n - 0.5)) ** 2 * 4) * rng.uniform(0.75, 1.15),
            ))
            for i in range(n + 1)
        ]
        for j in range(n + 1)
    ]
    rim = [top[0][i] for i in range(n)] + [top[j][n] for j in range(n)] + [top[n][n - i] for i in range(n)] + [top[n - j][0] for j in range(n)]
    low = [bm.verts.new((v.co.x, v.co.y, at[2] - rng.uniform(0.02, 0.10))) for v in rim]
    for j in range(n):
        for i in range(n):
            bm.faces.new((top[j][i], top[j][i + 1], top[j + 1][i + 1], top[j + 1][i]))
    for i in range(len(rim)):
        k = (i + 1) % len(rim)
        bm.faces.new((rim[i], rim[k], low[k], low[i]))
    bm.faces.new(low)
    return make_mesh_object("snow", bm, material)


def icicles(a: Point, b: Point, count: int, length: float, material: Mat, rng: random.Random) -> list[Obj]:
    """A row of icicles hanging between `a` and `b`."""
    row = []
    for i in range(count):
        p = Vector(a).lerp(Vector(b), (i + rng.uniform(0.2, 0.8)) / count)
        row.append(shard(p[:], (p.x, p.y, p.z - length * rng.uniform(0.35, 1.0)), rng.uniform(0.035, 0.075), material, 4))
    return row


def build_gate_door(pal: Palette) -> list[Obj]:
    """The left half of the gate, 3 m wide and 4 m high, with its hinge at the origin. The game turns
    it round for the right half."""
    objs = []
    for i in range(6):
        objs.append(make_box("plank", (0.478, 0.20, 3.94), (0.255 + 0.497 * i, 0, 1.98), pal["Timber"] if i % 2 else pal["TimberDark"], 0.025))
    for z in (0.55, 2.0, 3.45):
        objs.append(make_box("band", (2.92, 0.30, 0.26), (1.49, 0, z), pal["Verdigris"], 0.03))
        for i in range(6):
            for y in (-0.165, 0.165):
                objs.append(blob((0.255 + 0.497 * i, y, z), (0.062, 0.045, 0.062), pal["Copper"], 1))
    objs.append(limb((0.20, 0.0, 0.70), (2.80, 0.0, 3.30), 0.145, 0.145, pal["TimberDark"], 6))
    # Half of a copper sun where the doors meet, on both sides.
    for i in range(7):
        a = math.pi + math.pi * (i + 0.5) / 7
        tip = 1.02 if i % 2 else 0.74
        w, s = (math.sin(a), math.cos(a)), (math.cos(a), -math.sin(a))
        outline = [(2.98 + w[0] * 0.42 - s[0] * 0.09, 2.0 + w[1] * 0.42 - s[1] * 0.09), (2.98 + w[0] * tip, 2.0 + w[1] * tip), (2.98 + w[0] * 0.42 + s[0] * 0.09, 2.0 + w[1] * 0.42 + s[1] * 0.09)]
        objs += [slab(outline, depths, pal["Copper"]) for depths in ((0.10, 0.215), (-0.215, -0.10))]
    disc = [(2.98, 1.60), *((2.98 + math.sin(math.pi + math.pi * i / 10) * 0.40, 2.0 + math.cos(math.pi + math.pi * i / 10) * 0.40) for i in range(1, 10)), (2.98, 2.40)]
    objs += [slab(disc, depths, pal["Brass"]) for depths in ((0.10, 0.24), (-0.24, -0.10))]
    return [part("Door", (0, 0, 0), objs)]


def build_heartfire(pal: Palette) -> list[Obj]:
    """The great bronze bowl the keep keeps burning, on a carved foot. The game adds the flames."""
    rng = random.Random(6)
    objs = [
        lathe([(1.55, 0.0), (1.55, 0.16), (1.34, 0.20), (1.34, 0.36), (0.72, 0.44)], 16, pal["Stone"]),
        lathe([(0.60, 0.40), (0.44, 0.66), (0.52, 0.80)], 12, pal["StoneDark"]),
        lathe([(0.40, 0.74), (0.86, 0.84), (1.20, 1.06), (1.34, 1.32), (1.42, 1.36), (1.40, 1.44), (1.24, 1.42), (1.06, 1.18), (0.30, 1.04)], 20, pal["Brass"]),
        make_ring_torus("band", 1.23, 0.045, 20, 6, (0, 0, 1.12), pal["Copper"]),
        lathe([(1.12, 1.16), (0.90, 1.32), (0.45, 1.42), (0.05, 1.46)], 12, pal["EmberGlow"]),
    ]
    for i in range(8):
        a = TAU * i / 8
        out = (math.sin(a), math.cos(a))
        # Wings of flame holding up the bowl.
        objs.append(feather((out[0] * 0.52, out[1] * 0.52, 0.50), (out[0] * 1.42, out[1] * 1.42, 1.22), 0.34, (out[0], out[1], -0.6), pal["Copper"]))
        objs.append(blob((out[0] * 1.30, out[1] * 1.30, 1.20), (0.085, 0.085, 0.085), pal["SunGlow"], 1))
    for i in range(9):
        a, r = rng.uniform(0, TAU), rng.uniform(0.2, 0.75)
        objs.append(limb((math.sin(a) * r, math.cos(a) * r, 1.28), (math.sin(a) * r * 0.3 + rng.uniform(-0.2, 0.2), math.cos(a) * r * 0.3, 1.86), 0.105, 0.075, pal["TimberDark"], 6))
    return [part("Bowl", (0, 0, 0), objs)]


def build_great_bell(pal: Palette) -> list[Obj]:
    """The Great Bell under its own little roof. `Bell` swings on its beam."""
    rng = random.Random(7)
    frame = [make_box("step", (3.4, 2.6, 0.22), (0, 0, 0.11), pal["Stone"], 0.05)]
    for x in (-1.36, 1.36):
        for y in (-0.92, 0.92):
            frame.append(limb((x, y, 0.2), (x * 0.90, y * 0.80, 4.30), 0.165, 0.135, pal["Timber"], 6))
            frame.append(lathe([(0.27, 0.18), (0.25, 0.46), (0.19, 0.52)], 8, pal["StoneDark"], (x, y, 0)))
        frame.append(limb((x * 0.97, -0.86, 1.10), (x * 0.92, 0.80, 3.40), 0.072, 0.072, pal["TimberDark"], 5))
        frame.append(limb((x * 0.97, 0.86, 1.10), (x * 0.92, -0.80, 3.40), 0.072, 0.072, pal["TimberDark"], 5))
        frame.append(make_box("beam", (0.24, 2.30, 0.26), (x * 0.90, 0, 4.36), pal["TimberDark"], 0.03))
    frame.append(limb((-1.62, 0, 4.42), (1.62, 0, 4.42), 0.130, 0.130, pal["TimberDark"], 8))
    # A steep copper roof gone green, in two pitches.
    for side in (-1.0, 1.0):
        outline = [(side * 0.0, 6.12), (side * 0.70, 5.18), (side * 1.62, 4.48), (side * 1.70, 4.60), (side * 0.78, 5.34), (side * 0.0, 6.30)]
        frame.append(slab(outline, (-1.78, 1.78), pal["Verdigris"], "x"))
        for i in range(7):
            x = -1.62 + 0.54 * i
            frame.append(limb((x, side * 1.67, 4.57), (x, side * 0.76, 5.31), 0.036, 0.036, pal["Copper"], 5))
            frame.append(limb((x, side * 0.76, 5.31), (x, 0, 6.26), 0.036, 0.036, pal["Copper"], 5))
        frame += icicles((-1.7, side * 1.62, 4.50), (1.7, side * 1.62, 4.50), 13, 0.42, pal["Ice"], rng)
        frame.append(slab([(side * 0.0, 6.33), (side * 0.52, 5.63), (side * 0.50, 5.76), (side * 0.0, 6.46)], (-1.74, 1.74), pal["Snow"], "x"))
    for x in (-1.80, 1.80):
        frame += chain([((x, 0, 6.24), 0.05), ((x * 1.10, 0, 6.62), 0.04), ((x * 1.02, 0, 6.90), 0.008)], pal["Copper"], 5)
    swings = [
        *bell((0, 0, 4.16), 2.62, pal["Brass"], pal["Copper"], pal["Dark"], 22),
        make_box("yoke", (0.90, 0.24, 0.30), (0, 0, 4.24), pal["Timber"], 0.04),
        *(limb((x, 0, 4.34), (x * 0.6, 0, 3.98), 0.05, 0.05, pal["StoneDark"], 6) for x in (-0.34, 0.34)),
        make_ring_torus("rune", 0.665, 0.030, 22, 5, (0, 0, 3.50), pal["SunGlow"]),
        limb((0, 0.0, 2.40), (0, 0.10, 1.36), 0.022, 0.030, pal["Cream"], 6),
        lump((0, 0.11, 1.30), (0.075, 0.075, 0.095), pal["Cream"], rng, 0.15, 1),
    ]
    return [part("Frame", (0, 0, 0), frame), part("Bell", (0, 0, 4.42), swings)]


def build_tower(pal: Palette) -> list[Obj]:
    """A round watchtower, 11 m to the eaves, with lit windows and a gallery under a tall roof."""
    rng = random.Random(8)
    objs = [
        lathe([(3.05, 0.0), (2.72, 1.6), (2.50, 6.6), (2.46, 8.4)], 18, pal["Stone"]),
        lathe([(2.46, 8.3), (3.02, 8.95), (3.02, 9.25)], 18, pal["StoneDark"]),
        lathe([(2.16, 9.2), (2.16, 11.0)], 16, pal["DarkCloth"]),
        lathe([(3.02, 9.2), (3.02, 9.9), (2.78, 9.9), (2.78, 9.24)], 18, pal["Stone"]),
        lathe([(3.55, 11.0), (3.42, 11.35), (2.02, 13.3), (1.02, 15.9), (0.05, 18.4)], 14, pal["Verdigris"]),
        lathe([(3.56, 10.86), (3.62, 11.02), (3.40, 11.12)], 14, pal["Copper"]),
        make_ring_torus("course", 2.60, 0.10, 18, 5, (0, 0, 4.1), pal["StoneDark"]),
        blob((0, 0, 18.5), (0.20, 0.20, 0.20), pal["SunGlow"], 1),
        limb((0, 0, 18.3), (0, 0, 19.7), 0.05, 0.02, pal["Copper"], 6),
    ]
    for k, (z, r) in enumerate(((0.5, 2.94), (1.35, 2.78), (2.5, 2.68), (3.3, 2.64), (5.1, 2.57), (6.2, 2.52), (7.4, 2.49))):
        objs += brick_ring(r, z, 0.62, 13, pal["StoneDark"] if k % 3 else pal["Stone"], rng, k * 0.5, 0.52)
    for i in range(14):
        a = TAU * i / 14
        at = (math.sin(a), math.cos(a))
        objs.append(limb((at[0] * 3.46, at[1] * 3.46, 11.32), (at[0] * 2.04, at[1] * 2.04, 13.32), 0.055, 0.05, pal["Copper"], 5))
        objs.append(limb((at[0] * 2.04, at[1] * 2.04, 13.32), (at[0] * 0.10, at[1] * 0.10, 18.3), 0.05, 0.02, pal["Copper"], 5))
        if i % 2 == 0:
            objs.append(limb((at[0] * 2.88, at[1] * 2.88, 9.8), (at[0] * 2.88, at[1] * 2.88, 11.1), 0.11, 0.11, pal["Timber"], 6))
            objs.append(make_box("light", (0.72, 0.12, 1.05), (at[0] * 2.12, at[1] * 2.12, 10.2), pal["WindowGlow"], 0.0, (0, 0, -a)))
    for a, z in ((0.0, 5.4), (0.9, 7.2), (-0.9, 3.2), (2.4, 5.9), (3.6, 3.6), (-2.2, 7.0)):
        r = 2.58
        at = (math.sin(a), math.cos(a))
        objs.append(make_box("frame", (0.86, 0.26, 1.50), (at[0] * r, at[1] * r, z), pal["StoneDark"], 0.06, (0, 0, -a)))
        objs.append(make_box("window", (0.46, 0.30, 1.06), (at[0] * (r + 0.02), at[1] * (r + 0.02), z), pal["WindowGlow"], 0.0, (0, 0, -a)))
        objs.append(snow_cap((0.90, 0.36), (at[0] * (r + 0.10), at[1] * (r + 0.10), z + 0.74), pal["Snow"], rng, 0.12))
    # Snow along the eaves, and ice under them.
    bm = bmesh.new()
    count = 42
    rows = []
    for i in range(count):
        a = TAU * i / count
        climb = 0.16 + 0.30 * abs(math.sin(a * 1.5 + 0.6)) + rng.uniform(-0.05, 0.14)
        ring = ((3.60, 11.06), (3.60, 11.28), (3.44 - 1.4 * climb, 11.52 + 1.95 * climb), (3.24 - 1.4 * climb, 11.44 + 1.95 * climb))
        rows.append([bm.verts.new((math.sin(a) * r, math.cos(a) * r, z)) for r, z in ring])
    for i in range(count):
        this, after = rows[i], rows[(i + 1) % count]
        for k in range(3):
            bm.faces.new((this[k], after[k], after[k + 1], this[k + 1]))
    objs.append(make_mesh_object("snow", bm, pal["Snow"]))
    for i in range(30):
        a = TAU * i / 30 + rng.uniform(-0.05, 0.05)
        objs.append(shard((math.sin(a) * 3.50, math.cos(a) * 3.50, 10.95), (math.sin(a) * 3.50, math.cos(a) * 3.50, 10.95 - rng.uniform(0.25, 1.0)), 0.07, pal["Ice"], 4))
    return [part("Tower", (0, 0, 0), objs)]


def build_hall(pal: Palette) -> list[Obj]:
    """The hall built into the falls behind the terrace: a stepped front 20 m wide, three tall arches of
    light, and a round window over them. Its back is flat, against the ice."""
    rng = random.Random(10)
    objs = []

    def tier(half: float, low: float, high: float, y: float, material: Mat) -> None:
        objs.append(make_box("tier", (half * 2, 3.0, high - low), (0, y, (low + high) / 2), material, 0.12))
        objs.append(make_box("ledge", (half * 2 + 0.5, 3.4, 0.34), (0, y, high), pal["StoneDark"], 0.08))
        objs.append(snow_cap((half * 2 + 0.5, 3.4), (0, y, high + 0.17), pal["Snow"], rng, 0.26))
        objs.extend(icicles((-half - 0.2, y + 1.72, high - 0.14), (half + 0.2, y + 1.72, high - 0.14), int(half * 3.2), 1.1, pal["Ice"], rng))

    tier(10.0, 0.0, 6.4, 0.0, pal["Stone"])
    tier(6.8, 6.4, 11.2, -0.8, pal["Stone"])
    tier(3.7, 11.2, 14.6, -1.5, pal["Stone"])

    def arch(x: float, width: float, low: float, height: float, y: float) -> None:
        def outline(w: float, h: float) -> list[tuple[float, float]]:
            spring = low + h - w * 0.5
            top = [(x + math.cos(math.pi * i / 10) * w / 2, spring + math.sin(math.pi * i / 10) * w * 0.62) for i in range(11)]
            return [(x - w / 2, low), (x + w / 2, low), *top]

        objs.append(slab(outline(width + 0.7, height + 0.35), (y - 0.1, y + 0.22), pal["StoneDark"]))
        objs.append(slab(outline(width, height), (y - 0.1, y + 0.27), pal["WindowGlow"]))
        for k in range(1, 3):
            objs.append(make_box("bar", (0.10, 0.10, height), (x - width / 2 + width * k / 3, y + 0.30, low + height / 2), pal["Dark"]))
        for k in range(1, 4):
            objs.append(make_box("bar", (width, 0.10, 0.09), (x, y + 0.30, low + height * k / 4), pal["Dark"]))

    for x, w, h in ((0.0, 2.7, 5.2), (-4.4, 1.8, 4.1), (4.4, 1.8, 4.1)):
        arch(x, w, 0.35, h, 1.5)
    for x in (-3.9, 3.9):
        arch(x, 1.15, 7.2, 2.7, 0.7)
    objs.append(limb((0, 0.60, 9.0), (0, 0.98, 9.0), 1.72, 1.72, pal["StoneDark"], 20))
    objs.append(limb((0, 0.62, 9.0), (0, 1.06, 9.0), 1.42, 1.42, pal["WindowGlow"], 20))
    objs += sun_rays((0, 1.06, 9.0), 0.42, 1.42, 16, 0.05, pal["Copper"])
    objs.append(limb((0, 1.0, 9.0), (0, 1.16, 9.0), 0.42, 0.42, pal["Copper"], 14))
    # Buttresses with little lamps, and the steep copper roof on top.
    for x in (-8.9, -6.6, -2.45, 2.45, 6.6, 8.9):
        objs.append(slab([(1.4, 0.0), (2.35, 0.0), (2.15, 3.9), (1.4, 5.6)], (x - 0.38, x + 0.38), pal["StoneDark"], "x"))
        objs.append(blob((x, 2.42, 2.9), (0.15, 0.15, 0.19), pal["SunGlow"], 1))
    for half, low, high, y in ((4.2, 14.8, 19.6, -1.5),):
        ridge = [(-half, low), (half, low), (half * 0.52, low + (high - low) * 0.38), (0.0, high), (-half * 0.52, low + (high - low) * 0.38)]
        objs.append(slab(ridge, (y - 1.8, y + 1.8), pal["Verdigris"]))
        objs.append(blob((0, y + 1.86, low + 1.15), (0.52, 0.10, 0.52), pal["WindowGlow"], 2))
        objs += chain([((-half, y + 1.82, low), 0.10), ((-half * 0.52, y + 1.82, low + (high - low) * 0.38), 0.10), ((0, y + 1.82, high), 0.10), ((half * 0.52, y + 1.82, low + (high - low) * 0.38), 0.10), ((half, y + 1.82, low), 0.10)], pal["Copper"], 6)
        objs.append(limb((0, y, high - 0.1), (0, y, high + 2.2), 0.09, 0.02, pal["Copper"], 6))
    for x in (-8.4, 8.4):
        objs.append(make_box("turret", (2.1, 2.1, 3.6), (x, -0.6, 8.2), pal["Stone"], 0.10))
        objs.append(lathe([(1.62, 10.0), (1.50, 10.25), (0.72, 11.7), (0.03, 13.9)], 8, pal["Verdigris"], (x, -0.6, 0)))
        objs.append(make_box("window", (0.52, 0.2, 1.25), (x, 0.42, 8.4), pal["WindowGlow"]))
        objs += icicles((x - 1.2, 0.72, 10.0), (x + 1.2, 0.72, 10.0), 7, 0.8, pal["Ice"], rng)
    return [part("Hall", (0, 0, 0), objs)]


def build_ice_curtain(pal: Palette) -> list[Obj]:
    """Part of the frozen falls: columns of ice 24 m high and about 7 m across."""
    rng = random.Random(11)
    objs = []
    for i in range(15):
        x = -3.3 + 0.47 * i + rng.uniform(-0.12, 0.12)
        y = rng.uniform(-0.5, 0.5) + 0.45 * math.cos(i * 1.7)
        r = rng.uniform(0.42, 0.78)
        points = []
        for k in range(7):
            z = 24.0 * k / 6
            swell = 1.0 + 0.55 * (1 - k / 6) ** 3 + 0.16 * math.sin(k * 2.3 + i)
            points.append((r * swell, z))
        objs.append(lathe(points, 7, (pal["Ice"], pal["IceDeep"], pal["Ice"])[i % 3], (x, y, 0), 0.9))
    # Tongues that stopped halfway down, and mounds where the spray froze.
    for _ in range(16):
        x, z = rng.uniform(-3.4, 3.4), rng.uniform(5.0, 22.0)
        objs.append(shard((x, rng.uniform(0.7, 1.2), z), (x, rng.uniform(0.9, 1.3), z - rng.uniform(2.0, 5.0)), rng.uniform(0.20, 0.42), pal["Ice"], 5))
    for i in range(8):
        objs.append(lump((-3.2 + 0.92 * i, rng.uniform(0.6, 1.3), 0.3), (0.95, 0.85, rng.uniform(0.7, 1.5)), pal["Snow"] if i % 2 else pal["Ice"], rng, 0.2, 1))
    return [part("Ice", (0, 0, 0), objs)]


def build_merlon(pal: Palette) -> list[Obj]:
    """One tooth of the parapet, 1.3 m wide, for on top of it."""
    rng = random.Random(12)
    return [
        part(
            "Merlon",
            (0, 0, 0),
            [
                make_box("stone", (1.30, 0.62, 0.42), (0, 0, 0.21), pal["Stone"], 0.05),
                make_box("stone", (0.62, 0.58, 0.40), (-0.33, 0, 0.60), pal["StoneDark"], 0.05),
                make_box("stone", (0.64, 0.60, 0.40), (0.33, 0, 0.60), pal["Stone"], 0.05),
                snow_cap((1.30, 0.62), (0, 0, 0.80), pal["Snow"], rng, 0.17),
                *icicles((-0.6, 0.33, 0.80), (0.6, 0.33, 0.80), 5, 0.30, pal["Ice"], rng),
            ],
        )
    ]


def build_beacon(pal: Palette) -> list[Obj]:
    """A fire basket on a twisted copper stand, 1.9 m high. The game adds the flame."""
    objs = [
        lathe([(0.34, 0.0), (0.30, 0.10), (0.10, 0.16)], 8, pal["StoneDark"]),
        limb((0, 0, 0.1), (0, 0, 1.36), 0.055, 0.050, pal["Copper"], 6),
        lathe([(0.10, 1.32), (0.30, 1.46), (0.36, 1.72), (0.30, 1.72), (0.22, 1.50)], 10, pal["Verdigris"]),
        lathe([(0.27, 1.58), (0.16, 1.74), (0.02, 1.80)], 8, pal["EmberGlow"]),
    ]
    for i in range(3):
        a = TAU * i / 3
        turns = [((math.sin(a + t * 2.4) * (0.20 - 0.10 * t), math.cos(a + t * 2.4) * (0.20 - 0.10 * t), 0.12 + 1.22 * t), 0.024) for t in (0.0, 0.25, 0.5, 0.75, 1.0)]
        objs += chain(turns, pal["Copper"], 5)
        objs.append(shard((math.sin(a) * 0.33, math.cos(a) * 0.33, 1.66), (math.sin(a) * 0.43, math.cos(a) * 0.43, 1.96), 0.045, pal["Copper"], 4))
    return [part("Beacon", (0, 0, 0), objs)]


def build_snow_pine(pal: Palette) -> list[Obj]:
    """A pine bent down by snow, 6 m high."""
    rng = random.Random(13)
    objs = [limb((0, 0, 0), (0.05, 0, 2.0), 0.20, 0.14, pal["TimberDark"], 7)]
    for k in range(5):
        z, r = 0.95 + 0.98 * k, 1.55 - 0.29 * k
        bm = bmesh.new()
        rings = []
        for radius, dz in ((r, 0.0), (r * 0.52, 0.52), (0.03, 1.42)):
            rings.append([
                bm.verts.new((
                    math.sin(TAU * i / 14) * radius * (1.0 if i % 2 else 0.74),
                    math.cos(TAU * i / 14) * radius * (1.0 if i % 2 else 0.74),
                    z + dz - (0.20 if i % 2 and dz == 0.0 else 0.0),
                ))
                for i in range(14)
            ])
        for low, high in zip(rings, rings[1:]):
            for i in range(14):
                j = (i + 1) % 14
                bm.faces.new((low[i], low[j], high[j], high[i]))
        bm.faces.new(rings[0])
        objs.append(make_mesh_object("tier", bm, pal["Pine"]))
        for i in range(5):
            a = rng.uniform(0, TAU)
            objs.append(lump((math.sin(a) * r * 0.55, math.cos(a) * r * 0.55, z + 0.48), (r * 0.36, r * 0.36, 0.15), pal["Snow"], rng, 0.22, 1))
    objs.append(lump((0, 0, 6.05), (0.17, 0.17, 0.36), pal["Snow"], rng, 0.15, 1))
    return [part("Pine", (0, 0, 0), objs)]


def build_banner(pal: Palette) -> list[Obj]:
    """A long banner with a sun on it, 1.2 m wide, hanging down from the origin in front of a wall."""
    objs = [limb((-0.78, 0.10, 0.0), (0.78, 0.10, 0.0), 0.045, 0.045, pal["TimberDark"], 6)]
    for x in (-0.80, 0.80):
        objs.append(blob((x, 0.10, 0.0), (0.075, 0.075, 0.075), pal["Brass"], 1))
    # Cut into rows, for the wind to bend.
    rows = 9
    for i in range(rows):
        top, low = -0.04 - 2.9 * i / rows, -0.04 - 2.9 * (i + 1) / rows
        objs.append(slab([(-0.60, top), (0.60, top), (0.60, low), (-0.60, low)], (0.085, 0.115), pal["TeamColor"]))
    foot = -0.04 - 2.9
    objs.append(slab([(-0.60, foot), (0.60, foot), (0.60, foot - 0.62), (0.0, foot - 0.18), (-0.60, foot - 0.62)], (0.085, 0.115), pal["TeamColor"]))
    for x in (-0.54, 0.54):
        objs.append(slab([(x - 0.035, -0.06), (x + 0.035, -0.06), (x + 0.035, foot - 0.40), (x - 0.035, foot - 0.40)], (0.112, 0.124), pal["Brass"]))
    objs += sun_rays((0, 0.122, -1.35), 0.21, 0.46, 12, 0.014, pal["Brass"])
    objs.append(limb((0, 0.105, -1.35), (0, 0.138, -1.35), 0.185, 0.185, pal["Brass"], 16))
    return [part("Banner", (0, 0, 0), objs)]


PIECES: list[tuple[str, Callable[[Palette], list[Obj]]]] = [
    ("gate_door", build_gate_door),
    ("heartfire", build_heartfire),
    ("great_bell", build_great_bell),
    ("tower", build_tower),
    ("hall", build_hall),
    ("ice_curtain", build_ice_curtain),
    ("merlon", build_merlon),
    ("beacon", build_beacon),
    ("snow_pine", build_snow_pine),
    ("banner", build_banner),
]


def export_icefall() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for name, builder in CHARACTERS + PIECES:
        clear_scene()
        out = OUT_DIR / f"{name}.glb"
        export_selected(out, builder(build_palette()))
        print(f"Exported {out} ({out.stat().st_size} bytes)")


def render_icefall_previews(folder: Path) -> None:
    folder.mkdir(parents=True, exist_ok=True)

    def group(names: list[str], gap: float, lift: float, turn: float) -> None:
        for i, name in enumerate(names):
            x = (i - (len(names) - 1) / 2) * -gap
            _place(dict(CHARACTERS)[name](pal), (x, 0.0, lift), (0.0, 0.0, turn))

    heroes = ["kestrel", "tempest", "warden", "bellringer"]
    for name, turn in (("heroes_front", 0.35), ("heroes_back", math.pi + 0.35)):
        clear_scene()
        pal = build_palette()
        group(heroes, 1.35, 0.9, turn)
        _render_studio(folder / f"{name}.png", (0.0, 6.4, 1.8), (0.0, 0.0, 0.98))
    clear_scene()
    pal = build_palette()
    group(["nibbler", "spitter", "brute"], 2.2, 0.0, 0.4)
    _render_studio(folder / "frostborn.png", (-0.6, 8.2, 2.2), (-0.6, 0.0, 1.2))
    for name, turn in (("frostborn_more", 0.45), ("frostborn_more_back", math.pi + 0.5)):
        clear_scene()
        pal = build_palette()
        group(["rimewing", "chanter", "rumbler"], 2.9, 0.0, turn)
        _render_studio(folder / f"{name}.png", (0.0, 8.4, 2.3), (0.0, 0.0, 1.1))
    clear_scene()
    pal = build_palette()
    group(["colossus"], 1.0, 0.0, 0.45)
    _place(build_warden(pal), (-2.9, 1.2, 0.9), (0.0, 0.0, 1.2))
    _render_studio(folder / "colossus.png", (0.0, 13.0, 3.4), (0.0, 0.0, 2.9))
    clear_scene()
    pal = build_palette()
    for x, y, name, turn in ((5.6, 0, "great_bell", 0.4), (1.5, 0.5, "heartfire", 0.0), (-1.2, 1.6, "beacon", 0.0), (-3.0, 1.6, "merlon", 0.4), (-2.6, -1.5, "gate_door", 0.35), (-7.4, -1.0, "snow_pine", 0.0)):
        _place(dict(PIECES)[name](pal), (x, y, 0.0), (0.0, 0.0, turn))
    _render_studio(folder / "pieces.png", (0.0, 15.5, 4.6), (0.0, 0.0, 2.9))
    clear_scene()
    pal = build_palette()
    for x, y, name in ((0, -3, "hall"), (14, 0, "tower"), (-13, -4, "ice_curtain"), (-19.5, -4, "ice_curtain"), (0, 7, "heartfire")):
        _place(dict(PIECES)[name](pal), (x * 0.3, y * 0.3, 0.0), scale=0.3)
    _render_studio(folder / "keep.png", (0.0, 12.5, 3.2), (0.0, 0.0, 2.7))
