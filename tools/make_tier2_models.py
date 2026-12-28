#!/usr/bin/env python3
"""Stylized low-poly PBR Blender `.glb` builders for Tier 2 Smocka minigames:
  - Skiing (`assets/minigames/skiing/`): `ski.glb`, `skier_legs.glb`, `skier_upper.glb`,
    `skier_arm_left.glb`, `skier_arm_right.glb`, and slope props `pine.glb`, `rock.glb`,
    `gate_flag.glb`, `cabin.glb`
  - Dodge (`assets/minigames/dodge/`): `cannon_barrel.glb`, `cannon_stand.glb`, `bomb.glb`,
    `laser_hub.glb`, `runner.glb`
  - Medieval Melee Phase 2 (`assets/minigames/melee/`): `brazier.glb`, `weapon_rack.glb`,
    `banner.glb`, `pillar.glb`

Called from `tools/make_models.py` (`--game skiing|dodge|melee|all --tier2-preview <path>
--tier2-props-preview <path>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z` (forward for Skiing)
  - Blender `+Z` = Bevy `+Y` (up)
Any material named `TeamColor` is automatically tinted by `GltfModelsPlugin` at runtime.

The slope props are baked into the mountain's meshes
(`crates/minigames/skiing/src/visuals/props.rs`), which only keep each material's name and base
colour. `Foliage`, `TeamColor` and `Lamplight` are recoloured there, so keep those names.
"""

from __future__ import annotations

import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Vector

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from make_tier1_models import (
    REPO_ROOT,
    _oct_ring,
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

SKIING_DIR = REPO_ROOT / "assets" / "minigames" / "skiing"
DODGE_DIR = REPO_ROOT / "assets" / "minigames" / "dodge"
MELEE_DIR = REPO_ROOT / "assets" / "minigames" / "melee"


def srgb(r: float, g: float, b: float) -> tuple[float, float, float, float]:
    """A colour as the game's Rust code writes it (`Color::srgb`): Blender's own are linear."""

    def linear(c: float) -> float:
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

    return (linear(r), linear(g), linear(b), 1.0)


def build_palette() -> dict[str, bpy.types.Material]:
    return {
        "TeamColor": make_material("TeamColor", (0.20, 0.54, 0.94, 1.0), 0.14, 0.38),
        "White": make_material("White", (0.95, 0.96, 0.98, 1.0), 0.05, 0.34),
        "Steel": make_material("Steel", (0.72, 0.76, 0.82, 1.0), 0.86, 0.28),
        "DarkSteel": make_material("DarkSteel", (0.16, 0.18, 0.24, 1.0), 0.70, 0.44),
        "Iron": make_material("Iron", (0.28, 0.30, 0.38, 1.0), 0.78, 0.42),
        "Bore": make_material("Bore", (0.04, 0.04, 0.06, 1.0), 0.2, 0.85),
        "Gold": make_material("Gold", (0.90, 0.68, 0.22, 1.0), 0.88, 0.24),
        "Stone": make_material("Stone", srgb(0.52, 0.49, 0.46), 0.0, 0.90),
        "DarkStone": make_material("DarkStone", srgb(0.41, 0.39, 0.37), 0.0, 0.92),
        "Wood": make_material("Wood", srgb(0.50, 0.32, 0.18), 0.0, 0.80),
        "Crimson": make_material("Crimson", srgb(0.68, 0.15, 0.15), 0.04, 0.72),
        "Trousers": make_material("Trousers", srgb(0.13, 0.15, 0.24), 0.05, 0.62),
        "Boots": make_material("Boots", srgb(0.10, 0.10, 0.13), 0.08, 0.48),
        "Skin": make_material("Skin", srgb(0.94, 0.74, 0.60), 0.0, 0.62),
        "Visor": make_material("Visor", (0.07, 0.10, 0.16, 1.0), 0.65, 0.12),
        "Goggles": make_material(
            "Goggles",
            srgb(1.0, 0.62, 0.16),
            0.35,
            0.14,
            emission=srgb(1.0, 0.62, 0.16),
            emission_strength=0.65,
        ),
        "CannonRing": make_material(
            "CannonRing",
            srgb(0.98, 0.52, 0.16),
            0.10,
            0.45,
            emission=srgb(0.98, 0.52, 0.16),
            emission_strength=0.35,
        ),
        "LaserGlow": make_material(
            "LaserGlow",
            (1.0, 0.12, 0.24, 1.0),
            0.0,
            0.20,
            emission=(1.0, 0.10, 0.20, 1.0),
            emission_strength=4.2,
        ),
        "FuseGlow": make_material(
            "FuseGlow",
            (1.0, 0.82, 0.28, 1.0),
            0.0,
            0.20,
            emission=(1.0, 0.74, 0.20, 1.0),
            emission_strength=5.0,
        ),
        "Embers": make_material(
            "Embers",
            (1.0, 0.44, 0.10, 1.0),
            0.0,
            0.60,
            emission=(1.0, 0.36, 0.06, 1.0),
            emission_strength=3.6,
        ),
        "PaleStone": make_material("PaleStone", srgb(0.58, 0.54, 0.49), 0.0, 0.90),
        # The slope's own colours: see `crates/minigames/skiing/src/visuals/scenery.rs`.
        "Snow": make_material("Snow", srgb(0.94, 0.96, 1.0), 0.0, 0.85),
        "Foliage": make_material("Foliage", srgb(0.13, 0.33, 0.24), 0.0, 0.85),
        "Bark": make_material("Bark", srgb(0.34, 0.22, 0.14), 0.0, 0.85),
        "Rock": make_material("Rock", srgb(0.40, 0.42, 0.47), 0.0, 0.85),
        "Log": make_material("Log", srgb(0.47, 0.29, 0.16), 0.0, 0.85),
        "LogDark": make_material("LogDark", srgb(0.36, 0.22, 0.13), 0.0, 0.85),
        "CutWood": make_material("CutWood", srgb(0.82, 0.62, 0.38), 0.0, 0.85),
        "DoorRed": make_material("DoorRed", srgb(0.62, 0.16, 0.15), 0.0, 0.75),
        "Ice": make_material("Ice", srgb(0.72, 0.88, 1.0), 0.0, 0.25),
        "Lamplight": make_material(
            "Lamplight",
            srgb(1.0, 0.72, 0.30),
            0.0,
            0.5,
            emission=srgb(1.0, 0.72, 0.30),
            emission_strength=4.0,
        ),
    }


def _arc_band(
    name: str,
    radius: tuple[float, float],
    arc: tuple[float, float],
    width: tuple[float, float],
    thickness: float,
    loc: tuple[float, float, float],
    material: bpy.types.Material,
    upright: bool = False,
    segs: int = 10,
) -> bpy.types.Object:
    """A band curving round an ellipse from one angle (degrees) to another, `width` its two edges.
    Lying down it goes round +Z from +X towards +Y; `upright` it goes over the top, from +Y."""
    rings = []
    for i in range(segs + 1):
        a = math.radians(arc[0] + (arc[1] - arc[0]) * i / segs)
        ring = []
        for out, side in ((0.0, width[0]), (thickness, width[0]), (thickness, width[1]), (0.0, width[1])):
            u, v = math.cos(a) * (radius[0] + out), math.sin(a) * (radius[1] + out)
            p = (side, u, v) if upright else (u, v, side)
            ring.append((p[0] + loc[0], p[1] + loc[1], p[2] + loc[2]))
        rings.append(ring)
    return make_mesh_object(name, loft_profiles(rings), material)


# ---------------------------------------------------------------------------
# SKIING models (forward = Blender +Y = Bevy -Z, up = Blender +Z)
# ---------------------------------------------------------------------------


def build_ski(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Sculpted carving ski with upturned tip (+Y) and hardshell ski boot."""
    parts: list[bpy.types.Object] = []

    # Curved carving deck lofted from tail (-0.68) to upturned tip (+1.02).
    sections = [
        # (y, half_w, z_bot)
        (-0.68, 0.056, 0.016),
        (-0.30, 0.050, 0.016),
        (0.18, 0.048, 0.016),
        (0.62, 0.056, 0.018),
        (0.84, 0.060, 0.046),
        (0.98, 0.046, 0.115),
        (1.04, 0.020, 0.165),
    ]
    rings = []
    for y, hw, zb in sections:
        th = 0.026
        rings.append([
            (-hw, y, zb),
            (hw, y, zb),
            (hw, y, zb + th),
            (-hw, y, zb + th),
        ])
    parts.append(make_mesh_object("SkiDeck", loft_profiles(rings), pal["TeamColor"]))
    # Crisp white racing stripe down the deck.
    parts.append(make_box("SkiStripe", (0.046, 0.72, 0.010), (0.0, 0.22, 0.045), pal["White"]))
    # Bindings + hardshell ski boot centred at y = 0.
    parts.append(make_box("BindingToe", (0.095, 0.10, 0.036), (0.0, 0.16, 0.056), pal["DarkSteel"], bevel=0.006))
    parts.append(make_box("BindingHeel", (0.092, 0.12, 0.044), (0.0, -0.14, 0.058), pal["DarkSteel"], bevel=0.006))
    parts.append(make_box("BootFoot", (0.145, 0.30, 0.10), (0.0, 0.02, 0.105), pal["Boots"], bevel=0.02))
    parts.append(make_box("BootCuff", (0.142, 0.16, 0.19), (0.0, -0.04, 0.185), pal["Boots"], bevel=0.018, rot=(-0.14, 0.0, 0.0)))
    parts.append(make_box("BootBuckle", (0.156, 0.04, 0.022), (0.0, 0.02, 0.19), pal["Steel"]))
    return parts


def build_skier_legs(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Ski trousers & knee pads from z = 0.20 up to HIPS = 0.84."""
    parts: list[bpy.types.Object] = []
    for side in (-1.0, 1.0):
        x = side * 0.17
        # Lower shin angled slightly forward toward knee.
        lower = [
            _oct_ring(0.088, 0.088, 0.20, cx=x, cy=-0.04),
            _oct_ring(0.098, 0.098, 0.52, cx=x, cy=0.12),
        ]
        parts.append(make_mesh_object(f"Shin_{side}", loft_profiles(lower), pal["Trousers"]))
        parts.append(make_sphere(f"KneePad_{side}", (0.102, 0.108, 0.088), (x, 0.145, 0.52), pal["Boots"], subdivisions=2))
        # Upper thigh sweeping back to hip.
        upper = [
            _oct_ring(0.098, 0.098, 0.52, cx=x, cy=0.12),
            _oct_ring(0.114, 0.114, 0.84, cx=side * 0.11, cy=-0.06),
        ]
        parts.append(make_mesh_object(f"Thigh_{side}", loft_profiles(upper), pal["Trousers"]))
    # Hip pelvis block.
    parts.append(make_box("Pelvis", (0.40, 0.28, 0.18), (0.0, -0.05, 0.82), pal["Trousers"], bevel=0.045))
    return parts


def build_skier_upper(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Insulated racing jacket, trailing scarf, helmet & orange goggles from hip origin (0, 0, 0)."""
    parts: list[bpy.types.Object] = []

    # Tapered athletic ski jacket.
    torso = [
        _oct_ring(0.22, 0.165, 0.02, cy=0.0),
        _oct_ring(0.255, 0.185, 0.28, cy=0.0),
        _oct_ring(0.245, 0.175, 0.52, cy=0.0),
        _oct_ring(0.175, 0.145, 0.59, cy=0.0),
    ]
    parts.append(make_mesh_object("Jacket", loft_profiles(torso), pal["TeamColor"]))
    # Crisp white chest racing band + dark jacket hem + front zipper.
    band = [
        _oct_ring(0.260, 0.190, 0.28, cy=0.0),
        _oct_ring(0.260, 0.190, 0.37, cy=0.0),
    ]
    parts.append(make_mesh_object("ChestBand", loft_profiles(band), pal["White"]))
    hem = [
        _oct_ring(0.228, 0.172, 0.01, cy=0.0),
        _oct_ring(0.232, 0.176, 0.09, cy=0.0),
    ]
    parts.append(make_mesh_object("JacketHem", loft_profiles(hem), pal["Trousers"]))
    parts.append(make_box("Zipper", (0.024, 0.024, 0.50), (0.0, 0.185, 0.29), pal["DarkSteel"]))

    # TeamColor scarf, its two tails trailing back (-Y). They hang down somewhat, so they stream
    # out level behind once the skier bends forwards.
    parts.append(make_ring_torus("ScarfCollar", 0.150, 0.052, 16, 8, (0.0, 0.0, 0.595), pal["White"]))
    parts.append(make_box("ScarfKnot", (0.13, 0.10, 0.11), (0.0, -0.185, 0.575), pal["White"], bevel=0.025))
    for side, reach in ((-1.0, 1.0), (1.0, 0.80)):
        spine = [(0.03, -0.17, 0.580), (0.060, -0.30, 0.500), (0.085, -0.43, 0.445), (0.100, -0.56, 0.350), (0.120, -0.66, 0.300)]
        points = [Vector((side * x, -0.17 + (y + 0.17) * reach, 0.58 + (z - 0.58) * reach)) for x, y, z in spine]
        for i, (a, b) in enumerate(zip(points, points[1:])):
            rings = [[(p.x - 0.052, p.y, p.z - 0.016), (p.x + 0.052, p.y, p.z - 0.016), (p.x + 0.052, p.y, p.z + 0.016), (p.x - 0.052, p.y, p.z + 0.016)] for p in (a, b)]
            parts.append(make_mesh_object(f"ScarfTail_{side}_{i}", loft_profiles(rings), pal["TeamColor"]))

    # Head, aerodynamic ski helmet with white centre stripe, and orange wrap-around goggles (+Y).
    head_y, head_z = 0.06, 0.76
    parts.append(make_sphere("Head", (0.135, 0.142, 0.145), (0.0, head_y, head_z), pal["Skin"], subdivisions=2))
    parts.append(make_sphere("Helmet", (0.175, 0.190, 0.168), (0.0, head_y - 0.025, head_z + 0.055), pal["TeamColor"], subdivisions=2))
    parts.append(_arc_band("HelmetStripe", (0.186, 0.164), (18.0, 172.0), (-0.030, 0.030), 0.012, (0.0, head_y - 0.025, head_z + 0.055), pal["White"], upright=True))
    parts.append(make_box("GoggleFrame", (0.245, 0.095, 0.105), (0.0, head_y + 0.115, head_z + 0.005), pal["Boots"], bevel=0.018))
    parts.append(make_box("GoggleLens", (0.215, 0.050, 0.076), (0.0, head_y + 0.145, head_z + 0.005), pal["Goggles"], bevel=0.012))
    return parts


def _build_skier_arm(side: float, pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Bent ski arm + glove + trailing racing pole, pivoted at shoulder (0, 0, 0)."""
    parts: list[bpy.types.Object] = []
    elbow = Vector((side * 0.13, 0.05, -0.24))
    hand = Vector((side * 0.13, 0.34, -0.27))

    def limb(name: str, a: Vector, b: Vector, r: float, mat: bpy.types.Material) -> bpy.types.Object:
        mid = (a + b) * 0.5
        delta = b - a
        rot = delta.normalized().to_track_quat("Z", "Y").to_euler("XYZ")
        return make_cylinder(name, r, r, delta.length, 10, tuple(mid), mat, rot=tuple(rot))

    parts.append(make_sphere("Shoulder", (0.088, 0.088, 0.088), (0.0, 0.0, 0.0), pal["TeamColor"], subdivisions=2))
    parts.append(limb("UpperArm", Vector((0.0, 0.0, 0.0)), elbow, 0.062, pal["TeamColor"]))
    parts.append(make_sphere("Elbow", (0.065, 0.065, 0.065), tuple(elbow), pal["TeamColor"], subdivisions=1))
    parts.append(limb("Forearm", elbow, hand, 0.058, pal["TeamColor"]))
    parts.append(make_sphere("Glove", (0.074, 0.078, 0.072), tuple(hand), pal["Boots"], subdivisions=2))

    # Racing ski pole trailing backward (-Y) and down.
    p_top = hand + Vector((0.0, 0.06, 0.10))
    p_tip = hand + Vector((side * 0.12, -0.82, -0.42))
    parts.append(limb("Pole", p_top, p_tip, 0.014, pal["Steel"]))
    parts.append(make_cylinder("PoleGrip", 0.022, 0.022, 0.13, 8, tuple(hand + Vector((0.0, 0.01, 0.02))), pal["Boots"], rot=(0.45, 0.0, 0.0)))
    basket = hand.lerp(p_tip, 0.92)
    parts.append(make_cylinder("Basket", 0.052, 0.052, 0.016, 10, tuple(basket), pal["White"]))
    return parts


def build_skier_arm_left(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    return _build_skier_arm(-1.0, pal)


def build_skier_arm_right(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    return _build_skier_arm(1.0, pal)


# ---------------------------------------------------------------------------
# SKIING slope props (up = Blender +Z). Baked thousands of times over: keep triangle counts low.
# ---------------------------------------------------------------------------


def _star_cone(
    name: str,
    tips: int,
    radius: float,
    notch: float,
    bottom: float,
    top: float,
    droop: float,
    turn: float,
    material: bpy.types.Material,
    underside: bool,
) -> bpy.types.Object:
    """A cone whose rim zigzags between `tips` drooping branch tips and the notches between them."""
    bm = bmesh.new()
    rim = []
    for i in range(tips * 2):
        a = turn + math.pi * i / tips
        out = i % 2 == 0
        # Every other tip a little shorter, so the outline isn't a perfect star.
        r = radius * ((0.90 if i % 4 == 0 else 1.0) if out else notch)
        z = bottom if out else bottom + droop
        rim.append(bm.verts.new((math.cos(a) * r, math.sin(a) * r, z)))
    apex = bm.verts.new((0.0, 0.0, top))
    hollow = bm.verts.new((0.0, 0.0, bottom + droop * 1.6)) if underside else None
    for i, v in enumerate(rim):
        w = rim[(i + 1) % len(rim)]
        bm.faces.new((v, w, apex))
        if hollow is not None:
            bm.faces.new((w, v, hollow))
    obj = make_mesh_object(name, bm, material)
    if not underside:
        # Recalculating normals can't tell which way an open cone faces.
        for poly in obj.data.polygons:
            if poly.normal.z < 0.0:
                poly.flip()
    return obj


PINE_HEIGHT = 6.2
PINE_RADIUS = 1.25


def build_pine(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Snow-laden pine (height 6.2 m, radius 1.25 m, foot at the origin): 3 layers of branches."""
    parts = [
        make_cylinder("Trunk", 0.19, 0.12, 2.6, 6, (0.0, 0.0, 1.0), pal["Bark"]),
    ]
    layers = [
        # (bottom, height, width) as shares of the whole, then how far it's turned.
        (0.13, 0.46, 1.00, 0.0),
        (0.37, 0.40, 0.78, 0.55),
        (0.61, 0.39, 0.53, 1.10),
    ]
    for i, (low, tall, wide, turn) in enumerate(layers):
        bottom, height, radius = low * PINE_HEIGHT, tall * PINE_HEIGHT, wide * PINE_RADIUS
        top = bottom + height
        droop = height * 0.13
        parts.append(_star_cone(f"Branches_{i}", 7, radius, 0.70, bottom, top, droop, turn, pal["Foliage"], True))
        # Snow over the upper part, just outside it, reaching furthest down the branches.
        share = 0.66
        parts.append(
            _star_cone(
                f"Snow_{i}",
                7,
                radius * share + 0.045,
                0.62,
                top - height * share + 0.05,
                top + 0.06,
                droop * 1.5,
                turn,
                pal["Snow"],
                False,
            )
        )
    return parts


def _boulder(
    name: str,
    radius: tuple[float, float, float],
    loc: tuple[float, float, float],
    seed: float,
    pal: dict[str, bpy.types.Material],
) -> bpy.types.Object:
    """A faceted boulder with snow on every facet that looks up."""
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=2, radius=1.0)
    for v in bm.verts:
        p = v.co.normalized()
        rough = 0.5 * math.sin(p.x * 5.1 + seed) + 0.3 * math.sin(p.y * 6.3 + seed * 2.0) + 0.2 * math.sin(p.z * 7.7 + seed * 3.0)
        v.co = Vector((p.x * radius[0], p.y * radius[1], p.z * radius[2])) * (0.92 + 0.10 * rough)
        # A flat-topped crag rather than a ball.
        v.co.z = min(v.co.z, radius[2] * 0.86 + 0.05 * p.x)
    bmesh.ops.translate(bm, vec=Vector(loc), verts=bm.verts)
    obj = make_mesh_object(name, bm, pal["Rock"])
    obj.data.materials.append(pal["Snow"])
    for poly in obj.data.polygons:
        if poly.normal.z > 0.52:
            poly.material_index = 1
    return obj


def build_rock(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Snow-capped boulders within a radius of 1 and about 1 high, to stretch to any obstacle's size."""
    bm = bmesh.new()
    foot = [bm.verts.new((math.cos(a) * r, math.sin(a) * r, -0.10)) for a, r in ((math.tau * i / 11, 1.12 + 0.10 * math.sin(i * 2.4)) for i in range(11))]
    peak = bm.verts.new((0.0, 0.0, 0.34))
    for i, v in enumerate(foot):
        bm.faces.new((v, foot[(i + 1) % len(foot)], peak))
    drift = make_mesh_object("Drift", bm, pal["Snow"])
    for poly in drift.data.polygons:
        if poly.normal.z < 0.0:
            poly.flip()
    return [
        drift,
        _boulder("Boulder", (0.84, 0.80, 1.02), (-0.10, 0.04, 0.14), 0.7, pal),
        _boulder("Shoulder", (0.42, 0.46, 0.55), (0.56, -0.30, 0.10), 2.9, pal),
    ]


GATE_FLAG_WIDTH = 1.15


def build_gate_flag(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """One side of a slalom gate: a banner billowing between two poles (1.15 m apart along X), the
    snow at z = 0 halfway between them. The poles go on below it, for slopes."""
    parts: list[bpy.types.Object] = []
    half = GATE_FLAG_WIDTH * 0.5
    for side in (-1.0, 1.0):
        x = side * half
        parts.append(make_cylinder(f"Pole_{side}", 0.050, 0.042, 2.55, 7, (x, 0.0, 0.825), pal["TeamColor"]))
        parts.append(make_sphere(f"Knob_{side}", (0.070, 0.070, 0.070), (x, 0.0, 2.12), pal["White"], subdivisions=1))
        for z in (1.08, 1.92):
            parts.append(make_cylinder(f"Tie_{side}_{z}", 0.066, 0.066, 0.06, 7, (x, 0.0, z), pal["Boots"]))
    columns = 7
    for name, low, high, material, thick in (
        ("ClothLow", 1.02, 1.38, "TeamColor", 0.030),
        ("ClothStripe", 1.38, 1.62, "White", 0.036),
        ("ClothHigh", 1.62, 1.98, "TeamColor", 0.030),
    ):
        rings = []
        for i in range(columns):
            t = i / (columns - 1)
            x = -half + t * GATE_FLAG_WIDTH
            # Blown down the slope, with a ripple.
            y = 0.13 * math.sin(math.pi * t) + 0.025 * math.sin(math.tau * 1.5 * t)
            rings.append([
                (x, y - thick * 0.5, low),
                (x, y + thick * 0.5, low),
                (x, y + thick * 0.5, high),
                (x, y - thick * 0.5, high),
            ])
        parts.append(make_mesh_object(name, loft_profiles(rings), pal[material]))
    return parts


def _roof_slab(
    name: str,
    eave: float,
    eave_z: float,
    ridge_z: float,
    thicknesses: list[tuple[float, float]],
    material: bpy.types.Material,
) -> bpy.types.Object:
    """An upside-down V along Y: `thicknesses` gives how thick it is at each y."""
    rings = []
    for y, thick in thicknesses:
        rings.append([
            (-eave, y, eave_z),
            (0.0, y, ridge_z),
            (eave, y, eave_z),
            (eave + thick * 0.25, y, eave_z + thick * 0.8),
            (eave * 0.5, y, (eave_z + ridge_z) * 0.5 + thick * 1.25),
            (0.0, y, ridge_z + thick * 1.05),
            (-eave * 0.5, y, (eave_z + ridge_z) * 0.5 + thick * 1.25),
            (-eave - thick * 0.25, y, eave_z + thick * 0.8),
        ])
    return make_mesh_object(name, loft_profiles(rings), material)


def build_cabin(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Log cabin (5 x 6.6 m, ridge along Y, snow at z = 0) with its door and lit windows on +X."""
    parts = [
        make_box("Foundation", (5.30, 6.90, 2.30), (0.0, 0.0, -0.75), pal["Rock"], bevel=0.08),
        make_box("Core", (4.90, 6.50, 3.30), (0.0, 0.0, 1.95), pal["LogDark"]),
    ]
    # Stacked logs that cross at the corners.
    radius, step = 0.215, 0.40
    for row in range(8):
        z = 0.60 + row * step
        for side in (-1.0, 1.0):
            parts.append(make_cylinder(f"LogY_{row}_{side}", radius, radius, 7.3, 8, (side * 2.46, 0.0, z), pal["Log"], rot=(math.pi * 0.5, 0.0, 0.0)))
            if row < 7:
                parts.append(make_cylinder(f"LogX_{row}_{side}", radius, radius, 5.7, 8, (0.0, side * 3.26, z + step * 0.5), pal["Log"], rot=(0.0, math.pi * 0.5, 0.0)))
    # Plank gables up to the roof.
    gable = [[(-2.75, y, 3.50), (2.75, y, 3.50), (0.0, y, 5.55)] for y in (-3.30, 3.30)]
    parts.append(make_mesh_object("Gables", loft_profiles(gable), pal["LogDark"]))
    for side in (-1.0, 1.0):
        parts.append(make_box(f"GableWindow_{side}", (0.80, 0.10, 0.70), (0.0, side * 3.32, 4.15), pal["CutWood"], bevel=0.02))
        parts.append(make_box(f"GableLight_{side}", (0.60, 0.10, 0.50), (0.0, side * 3.35, 4.15), pal["Lamplight"]))

    # Roof boards, then a thick, uneven blanket of snow.
    parts.append(_roof_slab("Roof", 3.45, 3.12, 5.62, [(-4.05, 0.16), (4.05, 0.16)], pal["Bark"]))
    snow = [(-4.12, 0.30), (-2.9, 0.44), (-1.2, 0.38), (0.6, 0.47), (2.4, 0.40), (3.4, 0.45), (4.12, 0.28)]
    parts.append(_roof_slab("RoofSnow", 3.50, 3.27, 5.78, snow, pal["Snow"]))
    for side in (-1.0, 1.0):
        for i, y in enumerate((-3.6, -2.7, -2.1, -0.9, 0.3, 1.2, 2.5, 3.3)):
            long = 0.26 + 0.20 * abs(math.sin(i * 2.1 + side))
            parts.append(make_cylinder(f"Icicle_{side}_{i}", 0.004, 0.055, long, 5, (side * 3.50, y, 3.16 - long * 0.5), pal["Ice"]))

    # Chimney.
    parts.append(make_box("Chimney", (0.82, 0.82, 2.50), (-1.0, 1.8, 5.45), pal["Rock"], bevel=0.05))
    parts.append(make_box("ChimneyCap", (1.02, 1.02, 0.18), (-1.0, 1.8, 6.68), pal["Rock"], bevel=0.04))
    parts.append(make_box("ChimneySnow", (0.94, 0.94, 0.20), (-1.0, 1.8, 6.85), pal["Snow"], bevel=0.07))

    # Door, porch and step.
    front = 2.68
    parts.append(make_box("DoorFrame", (0.18, 1.42, 2.36), (front, 0.0, 1.55), pal["CutWood"], bevel=0.03))
    parts.append(make_box("Door", (0.20, 1.10, 2.10), (front + 0.03, 0.0, 1.45), pal["DoorRed"], bevel=0.02))
    parts.append(make_box("DoorLight", (0.20, 0.44, 0.44), (front + 0.05, 0.0, 2.00), pal["Lamplight"]))
    parts.append(make_sphere("DoorKnob", (0.06, 0.06, 0.06), (front + 0.17, 0.40, 1.40), pal["Gold"], subdivisions=1))
    parts.append(make_box("Porch", (1.50, 4.30, 1.60), (3.25, 0.80, -0.42), pal["CutWood"], bevel=0.04))
    parts.append(make_box("Step", (0.60, 1.90, 1.40), (4.20, 0.0, -0.55), pal["CutWood"], bevel=0.04))
    parts.append(make_box("StepSnow", (0.44, 1.60, 0.08), (4.24, 0.0, 0.17), pal["Snow"], bevel=0.03))

    # Lit windows with frames, bars, snowy sills and shutters.
    for y in (-2.05, 2.05):
        parts.append(make_box(f"WindowFrame_{y}", (0.16, 1.26, 1.16), (front, y, 1.95), pal["CutWood"], bevel=0.03))
        parts.append(make_box(f"WindowLight_{y}", (0.18, 1.02, 0.92), (front + 0.02, y, 1.95), pal["Lamplight"]))
        parts.append(make_box(f"WindowBarH_{y}", (0.20, 1.04, 0.07), (front + 0.03, y, 1.95), pal["CutWood"]))
        parts.append(make_box(f"WindowBarV_{y}", (0.20, 0.07, 0.94), (front + 0.03, y, 1.95), pal["CutWood"]))
        parts.append(make_box(f"Sill_{y}", (0.34, 1.36, 0.12), (front + 0.08, y, 1.36), pal["Snow"], bevel=0.04))
        for side in (-1.0, 1.0):
            parts.append(make_box(f"Shutter_{y}_{side}", (0.10, 0.34, 1.16), (front + 0.02, y + side * 0.82, 1.95), pal["DoorRed"], bevel=0.02))

    # Firewood under the window.
    for i, (dy, dz) in enumerate(((-0.36, 0.0), (0.0, 0.0), (0.36, 0.0), (-0.18, 0.30), (0.18, 0.30))):
        at = (3.02, 2.05 + dy, 0.55 + dz)
        parts.append(make_cylinder(f"Firewood_{i}", 0.17, 0.17, 0.62, 7, at, pal["Bark"], rot=(0.0, math.pi * 0.5, 0.0)))
        parts.append(make_cylinder(f"FirewoodEnd_{i}", 0.135, 0.135, 0.64, 7, at, pal["CutWood"], rot=(0.0, math.pi * 0.5, 0.0)))
    return parts


# ---------------------------------------------------------------------------
# DODGE models (forward = Blender +X = Bevy +X, up = Blender +Z)
# ---------------------------------------------------------------------------


def build_cannon_barrel(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Heavy arena cannon barrel pivoted at the breech (0, 0, 0), pointing along +X (length 1.25)."""
    parts = [
        make_sphere("Breech", (0.58, 0.58, 0.58), (0.0, 0.0, 0.0), pal["Iron"], subdivisions=2),
        make_sphere("BreechKnob", (0.20, 0.20, 0.20), (-0.64, 0.0, 0.0), pal["Gold"], subdivisions=1),
        make_cylinder("Barrel", 0.52, 0.48, 1.24, 16, (0.62, 0.0, 0.0), pal["Iron"], rot=(0.0, math.pi * 0.5, 0.0)),
        make_cylinder("ReinforceBand", 0.57, 0.57, 0.15, 16, (0.38, 0.0, 0.0), pal["DarkSteel"], rot=(0.0, math.pi * 0.5, 0.0)),
        make_cylinder("MuzzleCollar", 0.58, 0.58, 0.17, 16, (1.20, 0.0, 0.0), pal["CannonRing"], rot=(0.0, math.pi * 0.5, 0.0)),
        make_cylinder("Bore", 0.42, 0.42, 0.18, 14, (1.21, 0.0, 0.0), pal["Bore"], rot=(0.0, math.pi * 0.5, 0.0)),
    ]
    for side in (-1.0, 1.0):
        parts.append(make_cylinder(f"Trunnion_{side}", 0.14, 0.14, 0.24, 10, (0.05, side * 0.56, 0.0), pal["Gold"], rot=(math.pi * 0.5, 0.0, 0.0)))
    return parts


def build_cannon_stand(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Bolted steel & timber carriage matching Transform::from_xyz(0, -1, 0): the barrel's axis is at
    z = 1.0 here, and its trunnions slide along the cheeks as it recoils."""
    parts = [
        make_cylinder("BasePlate", 0.88, 0.78, 0.24, 12, (0.0, 0.0, -0.48), pal["DarkSteel"]),
        make_cylinder("Pedestal", 0.66, 0.56, 0.72, 12, (0.0, 0.0, -0.01), pal["Iron"]),
        make_cylinder("Collar", 0.62, 0.62, 0.10, 12, (0.0, 0.0, 0.30), pal["Gold"]),
        make_box("Bed", (1.10, 1.50, 0.14), (-0.02, 0.0, 0.36), pal["Wood"], bevel=0.025),
    ]
    for side in (-1.0, 1.0):
        y = side * 0.69
        parts.append(make_box(f"Cheek_{side}", (1.10, 0.16, 0.66), (-0.02, y, 0.72), pal["Wood"], bevel=0.03))
        parts.append(make_box(f"CheekStrap_{side}", (1.14, 0.18, 0.07), (-0.02, y, 1.06), pal["DarkSteel"], bevel=0.01))
        for x in (-0.44, 0.40):
            parts.append(make_cylinder(f"Bolt_{side}_{x}", 0.055, 0.055, 0.20, 8, (x, y, 0.62), pal["Gold"], rot=(math.pi * 0.5, 0.0, 0.0)))
    return parts


def build_bomb(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Faceted iron cartoon bomb (radius 0.40 m, glowing fuse spark at z ~ 0.52)."""
    parts = [
        make_sphere("Shell", (0.40, 0.40, 0.40), (0.0, 0.0, 0.0), pal["Iron"], subdivisions=2),
        make_ring_torus("Band", 0.40, 0.032, 16, 8, (0.0, 0.0, 0.0), pal["Gold"]),
        make_cylinder("Neck", 0.14, 0.11, 0.16, 10, (0.0, 0.0, 0.36), pal["DarkSteel"]),
        make_cylinder("CapRing", 0.15, 0.15, 0.05, 10, (0.0, 0.0, 0.39), pal["Gold"]),
        make_cylinder("Fuse", 0.030, 0.024, 0.16, 8, (0.04, 0.0, 0.48), pal["Wood"], rot=(0.0, 0.45, 0.0)),
        make_sphere("Spark", (0.125, 0.125, 0.125), (0.08, 0.0, 0.55), pal["FuseGlow"], subdivisions=1),
    ]
    return parts


def build_laser_hub(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Central octagonal laser emitter hub (radius 1.2 m, height 2.0 m + dome)."""
    parts = [
        make_cylinder("BasePlinth", 1.24, 1.18, 0.28, 16, (0.0, 0.0, 0.14), pal["DarkSteel"]),
        make_cylinder("CoreBody", 1.12, 1.08, 1.72, 16, (0.0, 0.0, 1.14), pal["Iron"]),
        make_cylinder("EmitterBand", 1.16, 1.16, 0.22, 16, (0.0, 0.0, 0.45), pal["LaserGlow"]),
        make_cylinder("CollarLow", 1.20, 1.20, 0.10, 16, (0.0, 0.0, 0.60), pal["Gold"]),
        make_cylinder("CollarTop", 1.18, 1.18, 0.12, 16, (0.0, 0.0, 1.98), pal["Gold"]),
        make_sphere("Dome", (0.98, 0.98, 0.44), (0.0, 0.0, 2.02), pal["DarkSteel"], subdivisions=2),
        make_sphere("Beacon", (0.28, 0.28, 0.18), (0.0, 0.0, 2.40), pal["LaserGlow"], subdivisions=1),
    ]
    for i in range(8):
        a = i * math.pi * 0.25
        fx, fy = math.cos(a) * 1.12, math.sin(a) * 1.12
        parts.append(make_box(f"Fin_{i}", (0.14, 0.24, 1.20), (fx, fy, 1.28), pal["DarkSteel"], bevel=0.02, rot=(0.0, 0.0, a)))
    return parts


def build_runner(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Athletic visor-bot jumper (height 1.5 m, radius ~0.45 m, facing +X)."""
    parts = [
        # Chunky boots touching z = -0.75.
        make_box("BootL", (0.34, 0.19, 0.22), (0.05, -0.17, -0.64), pal["DarkSteel"], bevel=0.03),
        make_box("BootR", (0.34, 0.19, 0.22), (0.05, 0.17, -0.64), pal["DarkSteel"], bevel=0.03),
        # Lower legs, and a torso that narrows to the waist.
        make_cylinder("LegL", 0.115, 0.13, 0.36, 10, (0.0, -0.17, -0.38), pal["Trousers"]),
        make_cylinder("LegR", 0.115, 0.13, 0.36, 10, (0.0, 0.17, -0.38), pal["Trousers"]),
        make_mesh_object(
            "Torso",
            loft_profiles([
                _oct_ring(0.21, 0.27, -0.26),
                _oct_ring(0.25, 0.29, -0.12),
                _oct_ring(0.30, 0.37, 0.12),
                _oct_ring(0.27, 0.35, 0.24),
                _oct_ring(0.15, 0.17, 0.31),
            ]),
            pal["TeamColor"],
        ),
        make_mesh_object("ChestBand", loft_profiles([_oct_ring(0.297, 0.352, 0.045), _oct_ring(0.310, 0.380, 0.115)]), pal["White"]),
        make_mesh_object("Belt", loft_profiles([_oct_ring(0.245, 0.300, -0.20), _oct_ring(0.262, 0.310, -0.11)]), pal["DarkSteel"]),
        # Helmet with a glossy visor wrapped round its front, and a crest over the top.
        make_sphere("Head", (0.29, 0.30, 0.28), (0.0, 0.0, 0.47), pal["TeamColor"], subdivisions=2),
        _arc_band("VisorTrim", (0.265, 0.275), (-76.0, 76.0), (0.36, 0.57), 0.035, (0.0, 0.0, 0.0), pal["White"]),
        _arc_band("Visor", (0.265, 0.275), (-70.0, 70.0), (0.385, 0.545), 0.050, (0.0, 0.0, 0.0), pal["Visor"]),
        # Compact jump-jet pack on back (-X).
        make_box("Jetpack", (0.18, 0.34, 0.36), (-0.33, 0.0, 0.08), pal["DarkSteel"], bevel=0.025),
        make_cylinder("ThrusterL", 0.068, 0.09, 0.18, 10, (-0.35, -0.11, -0.14), pal["Steel"]),
        make_cylinder("ThrusterR", 0.068, 0.09, 0.18, 10, (-0.35, 0.11, -0.14), pal["Steel"]),
    ]

    def limb(name: str, a: Vector, b: Vector, r: float, mat: bpy.types.Material) -> bpy.types.Object:
        rot = (b - a).normalized().to_track_quat("Z", "Y").to_euler("XYZ")
        return make_cylinder(name, r, r, (b - a).length, 8, tuple((a + b) * 0.5), mat, rot=tuple(rot))

    # Arms bent as a sprinter's: one forward, one back.
    for side, swing in ((-1.0, 1.0), (1.0, -1.0)):
        shoulder = Vector((0.0, side * 0.36, 0.17))
        elbow = Vector((-0.06 + swing * 0.10, side * 0.45, -0.04))
        hand = elbow + Vector((0.20, -side * 0.03, 0.04 + swing * 0.07))
        parts.append(make_sphere(f"Shoulder_{side}", (0.125, 0.115, 0.120), tuple(shoulder), pal["White"], subdivisions=2))
        parts.append(limb(f"UpperArm_{side}", shoulder, elbow, 0.066, pal["TeamColor"]))
        parts.append(make_sphere(f"Elbow_{side}", (0.072, 0.072, 0.072), tuple(elbow), pal["TeamColor"], subdivisions=1))
        parts.append(limb(f"Forearm_{side}", elbow, hand, 0.062, pal["TeamColor"]))
        parts.append(make_sphere(f"Glove_{side}", (0.088, 0.084, 0.084), tuple(hand), pal["DarkSteel"], subdivisions=2))
    return parts


# ---------------------------------------------------------------------------
# MEDIEVAL MELEE Phase 2 props (up = Blender +Z)
# ---------------------------------------------------------------------------


def build_brazier(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Gothic stone & wrought-iron fire brazier (base z = 0.0, coals z ~ 1.62)."""
    parts = [
        make_cylinder("BaseLow", 0.46, 0.40, 0.20, 8, (0.0, 0.0, 0.10), pal["DarkStone"]),
        make_cylinder("BaseTop", 0.34, 0.24, 0.22, 8, (0.0, 0.0, 0.30), pal["Stone"]),
        make_cylinder("Pillar", 0.15, 0.13, 0.96, 8, (0.0, 0.0, 0.88), pal["DarkSteel"]),
        make_ring_torus("BandLow", 0.16, 0.032, 12, 8, (0.0, 0.0, 0.62), pal["Gold"]),
        make_ring_torus("BandHigh", 0.15, 0.032, 12, 8, (0.0, 0.0, 1.18), pal["Gold"]),
        make_cylinder("BowlBase", 0.26, 0.50, 0.36, 10, (0.0, 0.0, 1.48), pal["DarkSteel"]),
        make_ring_torus("BowlRim", 0.50, 0.045, 16, 8, (0.0, 0.0, 1.66), pal["Iron"]),
        make_sphere("Embers", (0.40, 0.40, 0.18), (0.0, 0.0, 1.62), pal["Embers"], subdivisions=2),
    ]
    for i in range(6):
        a = i * math.pi / 3.0
        rx, ry = math.cos(a) * 0.44, math.sin(a) * 0.44
        parts.append(make_box(f"Rib_{i}", (0.06, 0.06, 0.36), (rx, ry, 1.50), pal["Iron"], bevel=0.01, rot=(0.0, 0.0, a)))
    return parts


def build_weapon_rack(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Oak-and-iron armoury pedestal centred at (0, 0, 0) matching Cuboid(0.75, 0.45, 0.75)."""
    parts = [
        make_box("Plinth", (0.82, 0.82, 0.12), (0.0, 0.0, -0.165), pal["DarkStone"], bevel=0.02),
        make_box("Body", (0.72, 0.72, 0.30), (0.0, 0.0, 0.045), pal["Wood"], bevel=0.02),
        make_box("TopCap", (0.78, 0.78, 0.06), (0.0, 0.0, 0.215), pal["Stone"], bevel=0.015),
        make_box("Cushion", (0.56, 0.56, 0.04), (0.0, 0.0, 0.255), pal["Crimson"], bevel=0.012),
    ]
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            parts.append(make_box(f"Corner_{sx}_{sy}", (0.08, 0.08, 0.32), (sx * 0.34, sy * 0.34, 0.045), pal["DarkSteel"], bevel=0.01))
            parts.append(make_sphere(f"Stud_{sx}_{sy}", (0.024, 0.024, 0.024), (sx * 0.36, sy * 0.36, 0.22), pal["Gold"], subdivisions=1))
    return parts


BANNER_WIDTH = 1.4


def build_banner(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Swallow-tailed heraldic wall banner. Its rod is at the origin, the wall behind it at y = 0 and
    the cloth (1.4 x 2.7 m) hanging down in front, facing -Y (Bevy +Z)."""
    half = BANNER_WIDTH * 0.5
    parts = [
        make_cylinder("Rod", 0.045, 0.045, BANNER_WIDTH + 0.36, 8, (0.0, -0.16, 0.0), pal["DarkSteel"], rot=(0.0, math.pi * 0.5, 0.0)),
    ]
    for side in (-1.0, 1.0):
        parts.append(make_sphere(f"Finial_{side}", (0.085, 0.085, 0.085), (side * (half + 0.20), -0.16, 0.0), pal["Gold"], subdivisions=1))
        parts.append(make_box(f"Bracket_{side}", (0.07, 0.20, 0.07), (side * (half - 0.10), -0.08, 0.02), pal["DarkSteel"], bevel=0.01))

    def fold(x: float) -> float:
        return -0.16 + 0.035 * math.cos(x / half * math.pi * 2.0)

    def tail(x: float) -> float:
        return -2.70 + 0.55 * (1.0 - abs(x) / half)

    def strip(name: str, xs: list[float], top, bottom, thick: float, material: bpy.types.Material) -> bpy.types.Object:
        rings = []
        for x in xs:
            y = fold(x)
            rings.append([(x, y - thick, bottom(x)), (x, y + thick, bottom(x)), (x, y + thick, top(x)), (x, y - thick, top(x))])
        return make_mesh_object(name, loft_profiles(rings), material)

    across = [half * (i / 6.0 - 1.0) for i in range(13)]
    parts.append(strip("Cloth", across, lambda x: 0.05, tail, 0.020, pal["TeamColor"]))
    # Gold hems along the top, the sides and the tails.
    parts.append(strip("HemTop", across, lambda x: -0.10, lambda x: -0.20, 0.030, pal["Gold"]))
    parts.append(strip("HemTail", across, lambda x: tail(x) + 0.12, lambda x: tail(x) - 0.02, 0.030, pal["Gold"]))
    for side in (-1.0, 1.0):
        edge = sorted((side * half, side * (half - 0.07)))
        parts.append(strip(f"HemSide_{side}", edge, lambda x: -0.10, tail, 0.028, pal["Gold"]))
    # A white shield with a sword across it.
    shield = [(-0.40, -0.52), (0.40, -0.52), (0.40, -1.05), (0.24, -1.42), (0.0, -1.64), (-0.24, -1.42), (-0.40, -1.05)]
    front, back = -0.235, -0.15
    parts.append(make_mesh_object("Shield", loft_profiles([[(x, y, z) for x, z in shield] for y in (back, front)]), pal["White"]))
    parts.append(make_box("SwordBlade", (0.10, 0.03, 0.74), (0.0, front - 0.012, -1.13), pal["DarkSteel"], bevel=0.008))
    parts.append(make_box("SwordGuard", (0.40, 0.04, 0.08), (0.0, front - 0.014, -0.78), pal["Gold"], bevel=0.008))
    parts.append(make_box("SwordGrip", (0.08, 0.04, 0.16), (0.0, front - 0.012, -0.67), pal["DarkSteel"], bevel=0.008))
    return parts


def build_pillar(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Castle pillar filling a 2 x 2 x 4.2 m block (foot at the origin), to stretch to any cover
    block. It nearly fills it: the block is what fighters bump into."""
    parts = [
        make_box("Plinth", (2.00, 2.00, 0.42), (0.0, 0.0, 0.21), pal["DarkStone"], bevel=0.05),
        make_box("Footing", (1.90, 1.90, 0.18), (0.0, 0.0, 0.50), pal["Stone"], bevel=0.05),
        make_box("Neck", (1.88, 1.88, 0.14), (0.0, 0.0, 3.49), pal["DarkStone"], bevel=0.04),
        make_box("Capital", (1.94, 1.94, 0.22), (0.0, 0.0, 3.67), pal["Stone"], bevel=0.05),
        make_box("Abacus", (2.00, 2.00, 0.42), (0.0, 0.0, 3.99), pal["DarkStone"], bevel=0.06),
    ]
    # Four courses of masonry, each split where the one below isn't.
    low, course = 0.59, 0.71
    for i in range(4):
        z = low + course * (i + 0.5)
        size = 1.84 if i % 2 == 0 else 1.80
        split = 0.28 if i % 2 == 0 else -0.24
        for j, (a, b) in enumerate(((-size * 0.5, split), (split, size * 0.5))):
            dims = (b - a, size, course) if i % 2 == 0 else (size, b - a, course)
            mid = (a + b) * 0.5
            at = (mid, 0.0, z) if i % 2 == 0 else (0.0, mid, z)
            tone = pal["Stone"] if (i + j) % 3 else pal["PaleStone"]
            parts.append(make_box(f"Course_{i}_{j}", dims, at, tone, bevel=0.035))
    # An iron band with a ring on every side.
    parts.append(make_box("Band", (1.90, 1.90, 0.13), (0.0, 0.0, 2.36), pal["Iron"], bevel=0.02))
    for i in range(4):
        a = i * math.pi * 0.5
        out = Vector((math.cos(a), math.sin(a), 0.0))
        parts.append(make_box(f"Boss_{i}", (0.06, 0.26, 0.26), tuple(out * 0.955 + Vector((0.0, 0.0, 2.36))), pal["DarkSteel"], bevel=0.02, rot=(0.0, 0.0, a)))
        parts.append(make_ring_torus(f"Ring_{i}", 0.13, 0.024, 10, 6, tuple(out * 0.985 + Vector((0.0, 0.0, 2.24))), pal["Iron"], rot=(math.pi * 0.5, 0.0, a + math.pi * 0.5)))
    return parts


# ---------------------------------------------------------------------------
# Export groups & studio preview
# ---------------------------------------------------------------------------


GAME_EXPORTS = {
    "skiing": (
        SKIING_DIR,
        [
            ("ski", build_ski),
            ("skier_legs", build_skier_legs),
            ("skier_upper", build_skier_upper),
            ("skier_arm_left", build_skier_arm_left),
            ("skier_arm_right", build_skier_arm_right),
            ("pine", build_pine),
            ("rock", build_rock),
            ("gate_flag", build_gate_flag),
            ("cabin", build_cabin),
        ],
    ),
    "dodge": (
        DODGE_DIR,
        [
            ("cannon_barrel", build_cannon_barrel),
            ("cannon_stand", build_cannon_stand),
            ("bomb", build_bomb),
            ("laser_hub", build_laser_hub),
            ("runner", build_runner),
        ],
    ),
    "melee_props": (
        MELEE_DIR,
        [
            ("brazier", build_brazier),
            ("weapon_rack", build_weapon_rack),
            ("banner", build_banner),
            ("pillar", build_pillar),
        ],
    ),
}


def export_games(games: list[str]) -> None:
    for game in games:
        out_dir, builders = GAME_EXPORTS[game]
        out_dir.mkdir(parents=True, exist_ok=True)
        for name, builder in builders:
            clear_scene()
            pal = build_palette()
            objs = builder(pal)
            out = out_dir / f"{name}.glb"
            export_selected(out, objs)
            print(f"Exported {out} ({out.stat().st_size} bytes)")


def _place(objs: list[bpy.types.Object], loc: tuple[float, float, float], rot: tuple[float, float, float] = (0.0, 0.0, 0.0), scale: float = 1.0) -> None:
    root = bpy.data.objects.new("Group", None)
    bpy.context.collection.objects.link(root)
    root.location = loc
    root.rotation_euler = rot
    root.scale = (scale, scale, scale)
    for o in objs:
        o.parent = root


def render_tier2_preview(preview_path: Path) -> None:
    """Render a clean studio lineup of Skiing, Dodge, and Melee Phase 2 models."""
    clear_scene()
    pal = build_palette()

    # Left: Assembled Skier angled 3/4 toward camera (facing +Y -> camera) so goggles, skis & poles show.
    skier_root = bpy.data.objects.new("SkierRoot", None)
    bpy.context.collection.objects.link(skier_root)
    skier_root.location = (-2.65, 0.35, 0.0)
    skier_root.rotation_euler = (0.0, 0.0, math.radians(-35))
    for side in (-1.0, 1.0):
        for o in build_ski(pal):
            o.parent = skier_root
            o.location = (o.location.x + side * 0.17, o.location.y, o.location.z)
    for o in build_skier_legs(pal):
        o.parent = skier_root
    upper = build_skier_upper(pal)
    for o in upper:
        o.parent = skier_root
        o.location = (o.location.x, o.location.y, o.location.z + 0.84)
    for side, fn in ((-1.0, build_skier_arm_left), (1.0, build_skier_arm_right)):
        for o in fn(pal):
            o.parent = skier_root
            o.location = (o.location.x + side * 0.25, o.location.y, o.location.z + 0.84 + 0.47)

    # Center-back: Dodge laser hub + cannon assembly turned 3/4 toward camera.
    _place(build_laser_hub(pal), (-0.10, -2.05, 0.0), scale=0.82)
    cannon_root = bpy.data.objects.new("CannonRoot", None)
    bpy.context.collection.objects.link(cannon_root)
    cannon_root.location = (-1.15, 0.30, 0.88)
    cannon_root.rotation_euler = (0.0, 0.0, math.radians(52))
    cannon_root.scale = (0.72, 0.72, 0.72)
    for o in build_cannon_barrel(pal):
        o.parent = cannon_root
    for o in build_cannon_stand(pal):
        o.parent = cannon_root
        o.location = (o.location.x, o.location.y, o.location.z - 0.60)

    # Center-front: Dodge runner facing camera 3/4 + bomb.
    _place(build_runner(pal), (0.20, 0.80, 0.75), (0.0, 0.0, math.radians(55)), scale=0.95)
    _place(build_bomb(pal), (1.25, 0.90, 0.40), scale=1.05)

    # Right: Melee brazier + weapon rack.
    _place(build_brazier(pal), (2.25, -0.55, 0.0), scale=1.0)
    _place(build_weapon_rack(pal), (2.45, 0.85, 0.225), (0.0, 0.0, math.radians(24)), scale=1.1)

    _render_studio(preview_path, (0.0, 8.6, 2.75), (0.0, -0.25, 0.90))


def render_tier2_props_preview(preview_path: Path) -> None:
    """Render the slope props and the castle's banner and pillar next to each other."""
    clear_scene()
    pal = build_palette()
    _place(build_pine(pal), (-4.9, -1.6, 0.0), scale=0.72)
    _place(build_pine(pal), (-3.5, -3.0, 0.0), (0.0, 0.0, 1.3), scale=0.62)
    _place(build_cabin(pal), (-0.2, -3.4, 0.0), (0.0, 0.0, math.radians(62)), scale=0.62)
    _place(build_rock(pal), (-2.9, 1.6, 0.0), (0.0, 0.0, 0.4), scale=0.95)
    _place(build_gate_flag(pal), (-0.6, 2.0, 0.0), (0.0, 0.0, math.radians(160)))
    _place(build_pillar(pal), (4.9, -1.2, 0.0), (0.0, 0.0, math.radians(28)), scale=0.85)
    _place(build_banner(pal), (2.8, 0.2, 3.1), (0.0, 0.0, math.radians(172)))
    _place(build_cannon_stand(pal), (1.55, 2.2, 0.36), (0.0, 0.0, math.radians(50)), scale=0.6)
    _place(build_cannon_barrel(pal), (1.55, 2.2, 0.96), (0.0, 0.0, math.radians(50)), scale=0.6)
    _render_studio(preview_path, (0.0, 12.0, 3.6), (0.0, -0.6, 1.75))


def _render_studio(preview_path: Path, eye: tuple[float, float, float], target: tuple[float, float, float]) -> None:
    """Light what's in the scene and render it, seen from `eye`."""
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=16.0)
    make_mesh_object("Floor", bm, make_material("Floor", (0.14, 0.15, 0.18, 1.0), 0.1, 0.78))

    world = bpy.data.worlds.new("Studio")
    bpy.context.scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Color"].default_value = (0.20, 0.22, 0.27, 1.0)
        bg.inputs["Strength"].default_value = 0.95

    for lname, loc, rot, energy, color, size in (
        ("Key", (4.5, 5.8, 5.2), (math.radians(52), 0.0, math.radians(142)), 880.0, (1.0, 0.95, 0.86), 4.0),
        ("Fill", (-5.2, 4.0, 3.0), (math.radians(65), 0.0, math.radians(-135)), 380.0, (0.72, 0.84, 1.0), 4.8),
        ("Rim", (0.0, -5.0, 4.0), (math.radians(58), 0.0, 0.0), 460.0, (1.0, 0.92, 0.78), 4.8),
    ):
        ldata = bpy.data.lights.new(lname, type="AREA")
        ldata.energy = energy
        ldata.color = color
        ldata.size = size
        lobj = bpy.data.objects.new(lname, ldata)
        lobj.location = loc
        lobj.rotation_euler = rot
        bpy.context.collection.objects.link(lobj)

    cdata = bpy.data.cameras.new("Cam")
    cdata.lens = 38.0
    cobj = bpy.data.objects.new("Cam", cdata)
    cobj.location = eye
    direction = Vector(target) - cobj.location
    cobj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    bpy.context.collection.objects.link(cobj)

    scene = bpy.context.scene
    scene.camera = cobj
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 24
    scene.render.resolution_x = 1280
    scene.render.resolution_y = 720
    scene.render.filepath = str(preview_path)
    bpy.ops.render.render(write_still=True)
