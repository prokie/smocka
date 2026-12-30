#!/usr/bin/env python3
"""Blender `.glb` builders for 3D Shooter (`assets/minigames/shooter3d/`):
  - `paint_gun.glb`: in everyone's hands, and in front of the camera
  - `weapon_pad.glb`: what weapons float over
  - `corner_steel.glb`, `corner_neon.glb`, `corner_gold.glb`: on the corners of cover
  - `pillar_frame.glb`: round each of the pillars of the arena named after them
  - `floodlight.glb`: on every arena's corner towers
  - `park_tree.glb`, `pergola.glb`, `planter.glb`: round Courtyard
  - `harbour_crane.glb`, `container_stack.glb`, `harbour_lamp.glb`: round Bridge
  - `neon_sign.glb`, `water_tower.glb`: round Pillars
  - `jackal_statue.glb`, `obelisk.glb`, `palm.glb`, `fire_bowl.glb`: round Pyramid

Called from `tools/make_models.py` (`--game shooter3d|all --shooter3d-preview <folder>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z`: the front of every model, and where the gun points
  - Blender `+Z` = Bevy `+Y` (up)

Everything but the gun and the corners stands on `z = 0`. Players shoot at an arena's blocks, not at
these models, so whatever is inside the walls may only stick out of a block by a few centimetres: see
`crates/minigames/shooter3d/src/visuals/props.rs`, whose tests check how big these are.
Any material named `TeamColor` is automatically tinted by `GltfModelsPlugin` at runtime.
"""

from __future__ import annotations

import math
import random
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from make_blend_in_models import Kit, moved
from make_tier1_models import REPO_ROOT, clear_scene, export_selected, loft_profiles, make_material, make_mesh_object
from make_tier2_models import _place, _render_studio, srgb
from make_wizard_models import join, lerp

SHOOTER3D_DIR = REPO_ROOT / "assets" / "minigames" / "shooter3d"
TAU = 2.0 * math.pi
# Lying down, along Y.
ALONG = (math.pi / 2.0, 0.0, 0.0)
# Edges flatter than this are drawn round.
SMOOTH_BELOW = math.radians(38.0)

# Keep in step with `arena.rs`: how wide a pillar is, and how tall (the outer walls' height).
PILLAR = 1.8
WALL_HEIGHT = 5.2
# Keep in step with `config.rs`: `WEAPON_PAD_RADIUS`.
PAD_RADIUS = 0.7

Palette = dict[str, bpy.types.Material]
Objects = list[bpy.types.Object]
Point = tuple[float, float, float]


def build_palette() -> Palette:
    def matt(name: str, color: Point, roughness: float = 0.78) -> bpy.types.Material:
        return make_material(name, srgb(*color), 0.0, roughness)

    def metal(name: str, color: Point, metallic: float = 0.7, roughness: float = 0.38) -> bpy.types.Material:
        return make_material(name, srgb(*color), metallic, roughness)

    def glow(name: str, color: Point, strength: float = 3.0) -> bpy.types.Material:
        return make_material(name, srgb(*color), 0.0, 0.3, emission=srgb(*color), emission_strength=strength)

    return {
        # The gun
        "TeamColor": make_material("TeamColor", (0.20, 0.52, 0.92, 1.0), 0.12, 0.32),
        "Gunmetal": metal("Gunmetal", (0.40, 0.43, 0.49), 0.55, 0.36),
        "DarkMetal": metal("DarkMetal", (0.21, 0.23, 0.28), 0.55, 0.42),
        "Chrome": metal("Chrome", (0.86, 0.89, 0.94), 0.88, 0.20),
        "Rubber": matt("Rubber", (0.15, 0.16, 0.19), 0.86),
        "White": matt("White", (0.94, 0.95, 0.97), 0.34),
        "Bore": matt("Bore", (0.04, 0.04, 0.06), 0.9),
        "Sight": glow("Sight", (0.45, 1.0, 0.55), 2.6),
        # Round every arena
        "Steel": metal("Steel", (0.62, 0.66, 0.73), 0.62, 0.42),
        "DarkSteel": metal("DarkSteel", (0.27, 0.30, 0.37), 0.55, 0.48),
        "Lamp": glow("Lamp", (1.0, 0.96, 0.86), 4.2),
        "Accent": glow("Accent", (0.55, 0.92, 1.0), 2.8),
        "Gold": metal("Gold", (0.96, 0.76, 0.32), 0.72, 0.30),
        # Courtyard
        "Timber": matt("Timber", (0.60, 0.41, 0.26)),
        "TimberDark": matt("TimberDark", (0.45, 0.29, 0.18)),
        "Terracotta": matt("Terracotta", (0.80, 0.47, 0.32)),
        "Soil": matt("Soil", (0.30, 0.21, 0.15), 0.95),
        "Bark": matt("Bark", (0.47, 0.34, 0.24), 0.92),
        "Leaf": matt("Leaf", (0.36, 0.64, 0.30), 0.85),
        "LeafDark": matt("LeafDark", (0.24, 0.52, 0.27), 0.88),
        "LeafLight": matt("LeafLight", (0.52, 0.76, 0.34), 0.82),
        "PetalYellow": matt("PetalYellow", (1.0, 0.84, 0.30), 0.6),
        "PetalPink": matt("PetalPink", (0.98, 0.56, 0.72), 0.6),
        "PetalWhite": matt("PetalWhite", (0.98, 0.97, 0.94), 0.6),
        # Bridge
        "CraneRed": matt("CraneRed", (0.84, 0.27, 0.22), 0.5),
        "CraneWhite": matt("CraneWhite", (0.94, 0.90, 0.86), 0.5),
        "BoxTeal": matt("BoxTeal", (0.20, 0.52, 0.54), 0.55),
        "BoxOrange": matt("BoxOrange", (0.92, 0.50, 0.22), 0.55),
        "BoxPlum": matt("BoxPlum", (0.50, 0.28, 0.42), 0.55),
        "Amber": glow("Amber", (1.0, 0.70, 0.30), 4.0),
        "RedLight": glow("RedLight", (1.0, 0.22, 0.18), 4.0),
        # Pillars
        "Night": metal("Night", (0.22, 0.25, 0.37), 0.4, 0.46),
        "NightLight": metal("NightLight", (0.38, 0.42, 0.56), 0.4, 0.42),
        "NeonPink": glow("NeonPink", (1.0, 0.30, 0.86), 4.4),
        "NeonCyan": glow("NeonCyan", (0.30, 0.94, 1.0), 4.0),
        "NeonYellow": glow("NeonYellow", (1.0, 0.86, 0.30), 4.0),
        # Pyramid
        "Sandstone": matt("Sandstone", (0.86, 0.69, 0.46), 0.9),
        "SandstoneDark": matt("SandstoneDark", (0.68, 0.51, 0.33), 0.92),
        "Onyx": make_material("Onyx", srgb(0.16, 0.17, 0.22), 0.25, 0.34),
        "Lapis": make_material("Lapis", srgb(0.14, 0.38, 0.72), 0.1, 0.4),
        "Frond": matt("Frond", (0.42, 0.62, 0.28), 0.82),
        "FrondDark": matt("FrondDark", (0.30, 0.50, 0.25), 0.85),
        "Flame": glow("Flame", (1.0, 0.56, 0.16), 5.0),
        "FlameCore": glow("FlameCore", (1.0, 0.88, 0.42), 5.0),
    }


class Rig(Kit):
    """A [`Kit`] that also makes rounded boxes and swept bodies."""

    def soft(self, size: Point, at: Point, color: str, round_by: float = 0.01, rot: Point = (0.0, 0.0, 0.0), steps: int = 3) -> bpy.types.Object:
        """A box with rounded edges."""
        bm = bmesh.new()
        bmesh.ops.create_cube(bm, size=1.0)
        bmesh.ops.scale(bm, vec=Vector(size), verts=bm.verts)
        bmesh.ops.bevel(bm, geom=list(bm.edges), offset=min(round_by, min(size) * 0.49), segments=steps, profile=0.5, affect="EDGES", clamp_overlap=True)
        bmesh.ops.transform(bm, matrix=Matrix.Translation(Vector(at)) @ Euler(rot, "XYZ").to_matrix().to_4x4(), verts=bm.verts)
        return self._add(make_mesh_object("Soft", bm, self.pal[color]))

    def body(self, sections: list[tuple[float, float, float, float]], color: str, square: float = 3.6, segs: int = 24, x: float = 0.0) -> bpy.types.Object:
        """A solid along Y. Each section is `(y, half its width, its bottom, its top)`. The higher
        `square` is, the more its corners stick out; 2 is round."""
        rings = []
        for y, half, low, high in sections:
            ring = []
            for i in range(segs):
                c, s = math.cos(TAU * i / segs), math.sin(TAU * i / segs)
                out = (abs(c) ** square + abs(s) ** square) ** (-1.0 / square)
                ring.append((x + c * out * half, y, (low + high) / 2 + s * out * (high - low) / 2))
            rings.append(ring)
        return self._add(make_mesh_object("Body", loft_profiles(rings), self.pal[color]))

    def pipe(self, radius: float | tuple[float, float], y: tuple[float, float], z: float, color: str, segs: int = 20, x: float = 0.0) -> bpy.types.Object:
        """A tube lying along Y, from one `y` to the other. `radius` is at each end, if they differ."""
        start, end = radius if isinstance(radius, tuple) else (radius, radius)
        rings = [[(x + math.cos(TAU * i / segs) * r, at, z + math.sin(TAU * i / segs) * r) for i in range(segs)] for r, at in ((start, y[0]), (end, y[1]))]
        return self._add(make_mesh_object("Pipe", loft_profiles(rings), self.pal[color]))

    def finger(self, points: list[Point], radius: float, color: str) -> None:
        """A bent rod that's round where it bends and at both ends."""
        self.wire(points, radius, color, 8)
        for at in points:
            self.ball(radius, at, color, 2)

    def bolts(self, places: list[Point], radius: float, depth: float, color: str, rot: Point = (0.0, 0.0, 0.0)) -> None:
        for at in places:
            self.tube(radius, depth, at, color, 6, rot)


# ---------------------------------------------------------------------------
# In the arena
# ---------------------------------------------------------------------------


def build_paint_gun(pal: Palette) -> Objects:
    """The end of the barrel is at `(0, 0.47, 0.02)`, and hands hold it where `gun.rs` has them. What
    weapons add goes round the barrel and either side of it, so nothing else can be there."""
    kit = Rig(pal)
    barrel = 0.02

    # The body: metal, in a shell of the player's colour with a white stripe under it.
    kit.body(
        [
            (-0.178, 0.022, -0.030, 0.026),
            (-0.170, 0.032, -0.042, 0.036),
            (-0.120, 0.036, -0.050, 0.040),
            (0.020, 0.036, -0.050, 0.040),
            (0.120, 0.034, -0.042, 0.040),
            (0.168, 0.028, -0.026, 0.038),
            (0.176, 0.020, -0.016, 0.034),
        ],
        "Gunmetal",
    )
    kit.body(
        [
            (-0.186, 0.018, 0.008, 0.036),
            (-0.172, 0.032, -0.002, 0.050),
            (-0.090, 0.040, -0.006, 0.060),
            (0.010, 0.040, -0.004, 0.060),
            (0.090, 0.037, 0.000, 0.054),
            (0.150, 0.031, 0.006, 0.047),
            (0.166, 0.021, 0.012, 0.040),
        ],
        "TeamColor",
        4.2,
    )
    for side in (-1.0, 1.0):
        kit.soft((0.004, 0.225, 0.007), (side * 0.0375, -0.020, -0.012), "White", 0.0018)
        # Vents behind the barrel, and the screws that hold the body together.
        for i in range(4):
            kit.soft((0.005, 0.010, 0.024), (side * 0.0382, 0.048 + i * 0.020, 0.024), "DarkMetal", 0.002, (-0.45, 0.0, 0.0), 1)
        for y, z in ((-0.142, -0.026), (-0.060, -0.034), (0.092, -0.028)):
            kit.tube(0.0052, 0.006, (side * 0.0355, y, z), "Chrome", 10, (0.0, math.pi / 2.0, 0.0))
        # A panel at the back, towards whoever holds it.
        kit.soft((0.005, 0.066, 0.026), (side * 0.0392, -0.112, 0.026), "DarkMetal", 0.0024)
        kit.soft((0.004, 0.046, 0.006), (side * 0.0415, -0.112, 0.031), "Sight", 0.0016)

    # The rail on top, with a sight at each end of it.
    kit.soft((0.020, 0.150, 0.012), (0.0, 0.110, 0.057), "DarkMetal", 0.003)
    for i in range(9):
        kit.soft((0.026, 0.0075, 0.007), (0.0, 0.046 + i * 0.016, 0.0655), "DarkMetal", 0.0016, steps=1)
    kit.soft((0.007, 0.018, 0.020), (0.0, 0.172, 0.076), "DarkMetal", 0.002)
    kit.ball(0.0042, (0.0, 0.163, 0.082), "Sight", 2)

    # The barrel: stepped, with rings of ports, and a band of paint round its end.
    kit.pipe((0.031, 0.029), (0.150, 0.205), barrel, "DarkMetal")
    kit.pipe(0.0325, (0.196, 0.210), barrel, "Chrome")
    kit.pipe((0.0235, 0.0215), (0.200, 0.420), barrel, "Gunmetal")
    for ring in range(4):
        for i in range(6):
            a = TAU * (i + 0.5 * (ring % 2)) / 6
            at = (math.cos(a) * 0.0222, 0.246 + ring * 0.032, barrel + math.sin(a) * 0.0222)
            kit.ball((0.0046, 0.0062, 0.0046), at, "Bore", 1)
    kit.pipe((0.0225, 0.0300), (0.392, 0.426), barrel, "TeamColor")
    kit.pipe(0.0318, (0.426, 0.434), barrel, "White")
    kit.pipe(0.0300, (0.434, 0.453), barrel, "TeamColor")
    kit.pipe(0.0325, (0.453, 0.465), barrel, "Chrome")
    kit.pipe((0.0325, 0.0245), (0.465, 0.470), barrel, "Chrome")
    kit.pipe(0.0190, (0.4640, 0.4704), barrel, "Bore")

    # A spine of bare metal along the top of the shell, up to where the paint comes in.
    kit.body(
        [(-0.180, 0.012, 0.020, 0.044), (-0.168, 0.019, 0.030, 0.059), (-0.090, 0.022, 0.040, 0.067), (0.030, 0.022, 0.040, 0.067), (0.044, 0.016, 0.040, 0.062)],
        "Gunmetal",
        5.0,
    )
    for i in range(5):
        kit.soft((0.026, 0.0055, 0.004), (0.0, -0.140 + i * 0.014, 0.0655), "DarkMetal", 0.0012, (0.10, 0.0, 0.0), 1)

    # The paint: a tray on a clamped neck, with ribs and a level to read, and a dome over it. The
    # dome has a hatch on top, held shut by a clip at the back.
    kit.tube((0.027, 0.023), 0.040, (0.0, 0.004, 0.072), "DarkMetal", 20)
    kit.tube(0.0275, 0.011, (0.0, 0.004, 0.078), "Chrome", 20)
    kit.rod((-0.040, 0.004, 0.078), (-0.022, 0.004, 0.078), 0.0052, "DarkMetal", 8)
    outline = [(-0.094, 0.018), (-0.090, 0.030), (-0.076, 0.040), (-0.046, 0.0465), (-0.004, 0.0480), (0.040, 0.0450), (0.070, 0.0360), (0.086, 0.0240), (0.090, 0.014)]
    low = (0.104, 0.098, 0.092, 0.087, 0.085, 0.087, 0.093, 0.100, 0.106)
    high = (0.128, 0.137, 0.148, 0.159, 0.163, 0.159, 0.149, 0.137, 0.127)
    middle = 0.116
    kit.body([(y, half, z, middle + 0.001) for (y, half), z in zip(outline, low)], "DarkMetal", 3.2, 32)
    kit.body([(y, half * 0.985, middle - 0.001, z) for (y, half), z in zip(outline, high)], "TeamColor", 3.0, 32)
    kit.body([(y * 1.012, half + 0.0030, middle - 0.0030, middle + 0.0030) for y, half in outline], "Chrome", 6.0, 32)
    for side in (-1.0, 1.0):
        for i in range(6):
            kit.soft((0.005, 0.006, 0.017), (side * 0.0452, -0.052 + i * 0.018, 0.1035), "Gunmetal", 0.0016, steps=1)
    kit.body([(-0.060, 0.016, 0.150, 0.163), (-0.053, 0.026, 0.150, 0.1690), (-0.012, 0.030, 0.150, 0.1735), (0.034, 0.027, 0.150, 0.1690), (0.042, 0.015, 0.150, 0.1610)], "DarkMetal", 4.5)
    for i in range(3):
        kit.soft((0.034, 0.005, 0.004), (0.0, -0.030 + i * 0.016, 0.1725), "Gunmetal", 0.0012, steps=1)
    kit.soft((0.014, 0.010, 0.022), (0.0, -0.075, 0.1500), "Chrome", 0.003, (-0.75, 0.0, 0.0))
    kit.soft((0.030, 0.006, 0.011), (0.0, -0.0935, 0.1130), "Bore", 0.002, steps=1)
    kit.soft((0.022, 0.006, 0.0050), (0.0, -0.0950, 0.1130), "Sight", 0.0015, steps=1)

    # What's held: a handle with a trigger in front of it, and a grip under the barrel.
    lean = (-0.28, 0.0, 0.0)
    kit.soft((0.038, 0.050, 0.120), (0.0, -0.096, -0.092), "Rubber", 0.014, lean)
    kit.soft((0.044, 0.058, 0.014), (0.0, -0.114, -0.152), "DarkMetal", 0.005, lean)
    guard = [(0.0, -0.066, -0.050), (0.0, -0.062, -0.082), (0.0, -0.046, -0.093), (0.0, -0.014, -0.092), (0.0, 0.004, -0.078), (0.0, 0.008, -0.048)]
    kit.wire(guard, 0.0048, "DarkMetal", 8)
    for at in guard[1:-1]:
        kit.ball(0.0048, at, "DarkMetal", 1)
    kit.wire([(0.0, -0.030, -0.046), (0.0, -0.024, -0.064), (0.0, -0.032, -0.080)], 0.0052, "Chrome", 8)
    kit.soft((0.034, 0.044, 0.090), (0.0, 0.116, -0.078), "Rubber", 0.013)
    kit.soft((0.040, 0.050, 0.012), (0.0, 0.116, -0.040), "DarkMetal", 0.004)

    # The air: a valve with its gauge, and the tank.
    kit.pipe(0.0225, (-0.206, -0.172), -0.012, "Chrome")
    kit.pipe(0.0270, (-0.200, -0.190), -0.012, "DarkMetal", 12)
    kit.rod((0.018, -0.196, -0.012), (0.040, -0.196, -0.002), 0.006, "Chrome", 10)
    kit.tube(0.0135, 0.012, (0.044, -0.198, 0.002), "DarkMetal", 14, ALONG)
    kit.tube(0.0105, 0.004, (0.044, -0.205, 0.002), "White", 14, ALONG)
    kit.soft((0.0020, 0.0020, 0.0080), (0.046, -0.2075, 0.004), "CraneRed", 0.0005, (0.0, 0.6, 0.0), 1)
    tank = [(-0.342, 0.004), (-0.340, 0.017), (-0.331, 0.029), (-0.316, 0.037), (-0.298, 0.0405), (-0.232, 0.0405), (-0.216, 0.036), (-0.205, 0.024), (-0.201, 0.014)]
    kit.body([(y, r, -0.012 - r, -0.012 + r) for y, r in tank], "Chrome", 2.0, 28)
    kit.pipe(0.0416, (-0.290, -0.248), -0.012, "TeamColor", 28)
    kit.pipe(0.0421, (-0.273, -0.265), -0.012, "White", 28)

    # Gloved hands. The thumb is on the side the camera sees.
    for y, z, tilt in ((-0.098, -0.095, 0.28), (0.116, -0.082, 0.0)):
        kit.ball((0.034, 0.034, 0.041), (0.0, y - 0.014, z), "TeamColor", 3)
        for i in range(4):
            down = 0.030 - i * 0.0195
            front = y + 0.026 + down * math.tan(tilt)
            back = y - 0.006 + down * tilt
            at = z + down
            kit.finger([(-0.027, back, at), (-0.021, front, at), (0.021, front, at), (0.027, back, at)], 0.0108, "TeamColor")
        kit.finger([(-0.030, y - 0.026, z + 0.028), (-0.027, y + 0.012, z + 0.047)], 0.0115, "TeamColor")
        kit.soft((0.013, 0.036, 0.040), (-0.033, y - 0.020, z - 0.002), "White", 0.005)
        # The cuff, on its way out of view.
        kit.rod((0.0, y - 0.030, z - 0.012), (0.0, y - 0.066, z - 0.034), (0.030, 0.034), "DarkMetal", 18)
        kit.rod((0.0, y - 0.060, z - 0.030), (0.0, y - 0.070, z - 0.036), (0.036, 0.036), "White", 18)
    return kit.parts


def build_weapon_pad(pal: Palette) -> Objects:
    """Flat enough to walk over. `weapons.rs` lights up a ring and a disc 5.5 cm up, over all of it
    but its edge."""
    kit = Rig(pal)
    segs = 48
    kit.lathe([(PAD_RADIUS - 0.02, 0.0), (PAD_RADIUS, 0.012), (PAD_RADIUS - 0.035, 0.044), (PAD_RADIUS - 0.050, 0.046)], (0.0, 0.0, 0.0), "Steel", segs)
    kit.lathe([(0.630, 0.0), (0.630, 0.0395), (0.620, 0.0400)], (0.0, 0.0, 0.0), "DarkSteel", segs)
    kit.lathe([(0.300, 0.0), (0.300, 0.0445), (0.288, 0.0465)], (0.0, 0.0, 0.0), "Steel", segs)
    kit.lathe([(0.230, 0.0), (0.230, 0.0475), (0.218, 0.0490)], (0.0, 0.0, 0.0), "DarkSteel", segs)
    for i in range(8):
        a = TAU * i / 8
        c, s = math.cos(a), math.sin(a)
        # Clamps round the edge, each with a light and a bolt.
        kit.soft((0.120, 0.150, 0.040), (c * 0.660, s * 0.660, 0.030), "DarkSteel", 0.010, (0.0, 0.0, a))
        kit.soft((0.014, 0.080, 0.010), (c * 0.704, s * 0.704, 0.040), "Accent", 0.003, (0.0, 0.0, a))
        b = a + TAU / 16
        kit.tube(0.018, 0.010, (math.cos(b) * 0.660, math.sin(b) * 0.660, 0.045), "DarkSteel", 6)
        kit.soft((0.190, 0.012, 0.008), (math.cos(b) * 0.400, math.sin(b) * 0.400, 0.0405), "Steel", 0.003, (0.0, 0.0, b))
    return kit.parts


# How far a corner reaches along each edge of its block, and how far it sticks out of it.
CORNER_REACH = 0.34
CORNER_OUT = 0.022


def _corner(kit: Rig, plate: str, reach: float = CORNER_REACH, width: float = 0.13) -> None:
    """Three arms along the edges that meet at the origin, over a block in the octant below it: its
    corner is at `(0, 0, 0)` and it goes on towards `-X`, `-Y` and `-Z`."""
    lines = (-reach, -width, 0.0, CORNER_OUT)
    # Of the 3 x 3 x 3 boxes between those lines, the ones that are bracket: each arm is thin in two
    # directions, and none of it is inside the block.
    cells = {(i, j, k) for i in range(3) for j in range(3) for k in range(3) if (i, j, k).count(0) <= 1 and 2 in (i, j, k)}
    bm = bmesh.new()
    verts: dict[tuple[int, int, int], bmesh.types.BMVert] = {}

    def vert(at: tuple[int, int, int]) -> bmesh.types.BMVert:
        if at not in verts:
            verts[at] = bm.verts.new([lines[i] for i in at])
        return verts[at]

    for cell in cells:
        for axis in range(3):
            for step in (0, 1):
                beside = list(cell)
                beside[axis] += 1 if step else -1
                inside_block = max(beside) < 2 and min(beside) >= 0
                if tuple(beside) in cells or (inside_block and beside.count(0) <= 1):
                    continue
                around = [(0, 0), (1, 0), (1, 1), (0, 1)] if step else [(0, 0), (0, 1), (1, 1), (1, 0)]
                corners = []
                for u, v in around:
                    corner = list(cell)
                    corner[axis] += step
                    corner[(axis + 1) % 3] += u
                    corner[(axis + 2) % 3] += v
                    corners.append(vert(tuple(corner)))
                bm.faces.new(corners)
    bmesh.ops.dissolve_limit(bm, angle_limit=0.01, verts=list(bm.verts), edges=list(bm.edges))
    outer = [edge for edge in bm.edges if len(edge.link_faces) == 2 and edge.calc_face_angle_signed() > 1.0]
    bmesh.ops.bevel(bm, geom=outer, offset=0.007, segments=2, profile=0.5, affect="EDGES", clamp_overlap=True)
    kit._add(make_mesh_object("Corner", bm, kit.pal[plate]))


def _on_sides(place) -> None:  # noqa: ANN001
    """Call `place(point, turn, along)` for something lying on each of a corner's three sides.
    `point(a, b, out)` is `a` and `b` in from the edges and `out` from the block."""
    place(lambda a, b, out: (-a, -b, out), (0.0, 0.0, 0.0))
    place(lambda a, b, out: (out, -a, -b), (0.0, math.pi / 2.0, 0.0))
    place(lambda a, b, out: (-a, out, -b), (math.pi / 2.0, 0.0, 0.0))


def build_corner_steel(pal: Palette) -> Objects:
    """Bolted brackets, for crates and shipping containers."""
    kit = Rig(pal)
    _corner(kit, "Steel")

    def bolts(point, turn) -> None:  # noqa: ANN001
        for a, b in ((0.055, 0.055), (0.250, 0.062), (0.062, 0.250)):
            kit.tube(0.021, 0.010, point(a, b, CORNER_OUT + 0.003), "Steel", 6, turn)

    _on_sides(bolts)
    return kit.parts


def build_corner_neon(pal: Palette) -> Objects:
    """Dark clasps with a light along each edge."""
    kit = Rig(pal)
    _corner(kit, "Night", 0.30, 0.10)

    def light(point, _turn) -> None:  # noqa: ANN001
        for a0, a1 in ((0.055, 0.265),):
            for flip in (False, True):
                ends = [(a0, 0.050), (a1, 0.050)]
                if flip:
                    ends = [(b, a) for a, b in ends]
                kit.rod(point(*ends[0], CORNER_OUT), point(*ends[1], CORNER_OUT), 0.0075, "Accent", 8)

    _on_sides(light)
    return kit.parts


def build_corner_gold(pal: Palette) -> Objects:
    """Gilded corners with a round boss on each side."""
    kit = Rig(pal)
    _corner(kit, "Gold", 0.32, 0.095)

    def boss(point, turn) -> None:  # noqa: ANN001
        kit.tube(0.082, CORNER_OUT + 0.004, point(0.078, 0.078, CORNER_OUT / 2 + 0.001), "Gold", 20, turn)
        kit.tube((0.052, 0.040), 0.010, point(0.078, 0.078, CORNER_OUT + 0.003), "Gold", 20, turn)

    _on_sides(boss)
    return kit.parts


def build_pillar_frame(pal: Palette) -> Objects:
    """A foot, a head and four lit edges for a pillar. Between them the pillar itself shows, and the
    paint on it. Nothing sticks out more than 5 cm."""
    kit = Rig(pal)
    half = PILLAR / 2.0

    def band(low: float, high: float, out: float, color: str, slope: float = 0.0) -> None:
        """All the way round, `out` from the pillar at the bottom and `slope` less at the top."""
        rings = [[(sx * (half + o), sy * (half + o), z) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for z, o in ((low, out), (high, out - slope))]
        kit._add(make_mesh_object("Band", loft_profiles(rings), pal[color]))

    band(0.0, 0.30, 0.050, "NightLight")
    band(0.30, 0.36, 0.050, "NightLight", 0.026)
    band(0.40, 0.44, 0.014, "Accent")
    band(WALL_HEIGHT - 0.52, WALL_HEIGHT - 0.48, 0.014, "Accent")
    band(WALL_HEIGHT - 0.42, WALL_HEIGHT - 0.36, 0.024, "NightLight", -0.026)
    band(WALL_HEIGHT - 0.36, WALL_HEIGHT + 0.03, 0.050, "NightLight")
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            x, y = sx * half, sy * half
            low, high = 0.34, WALL_HEIGHT - 0.40
            tall, middle = high - low, (high + low) / 2
            kit.soft((0.175, 0.030, tall), (x - sx * 0.0635, y + sy * 0.009, middle), "Night", 0.008, steps=2)
            kit.soft((0.030, 0.175, tall), (x + sx * 0.009, y - sy * 0.0635, middle), "Night", 0.008, steps=2)
            # The light stands back from the very edge, in two lengths.
            for z0, z1 in ((0.62, 2.42), (2.78, WALL_HEIGHT - 0.68)):
                kit.soft((0.022, 0.014, z1 - z0), (x - sx * 0.070, y + sy * 0.024, (z0 + z1) / 2), "Accent", 0.004, steps=1)
                kit.soft((0.014, 0.022, z1 - z0), (x + sx * 0.024, y - sy * 0.070, (z0 + z1) / 2), "Accent", 0.004, steps=1)
            for z in (0.48, 2.60, WALL_HEIGHT - 0.56):
                kit.soft((0.210, 0.046, 0.13), (x - sx * 0.074, y + sy * 0.012, z), "NightLight", 0.008, steps=1)
                kit.soft((0.046, 0.210, 0.13), (x + sx * 0.012, y - sy * 0.074, z), "NightLight", 0.008, steps=1)
    for turn in range(4):
        a = TAU * turn / 4
        spin = Matrix.Rotation(a, 4, "Z")
        start = len(kit.parts)
        for x in (-0.55, 0.0, 0.55):
            kit.soft((0.30, 0.020, 0.10), (x, half + 0.048, 0.15), "Night", 0.006, steps=1)
            kit.tube(0.024, 0.014, (x, half + 0.050, WALL_HEIGHT - 0.17), "Night", 10, ALONG)
        kit.turned(start, spin)
    return kit.parts


# ---------------------------------------------------------------------------
# On every arena's corner towers
# ---------------------------------------------------------------------------


def build_floodlight(pal: Palette) -> Objects:
    """A lattice mast with eight lamps that look down to the front."""
    kit = Rig(pal)
    top = 3.6

    def leg(sx: float, sy: float, z: float) -> Point:
        out = lerp(0.42, 0.20, z / top)
        return (sx * out, sy * out, z)

    corners = ((-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0))
    kit.soft((1.10, 1.10, 0.16), (0.0, 0.0, 0.08), "DarkSteel", 0.03)
    for sx, sy in corners:
        kit.rod(leg(sx, sy, 0.1), leg(sx, sy, top), 0.045, "Steel", 8)
        kit.tube(0.085, 0.05, (sx * 0.42, sy * 0.42, 0.18), "DarkSteel", 8)
    levels = [0.16, 1.05, 1.90, 2.72, top]
    for k, (low, high) in enumerate(zip(levels, levels[1:])):
        for i in range(4):
            a, b = corners[i], corners[(i + 1) % 4]
            if (i + k) % 2:
                a, b = b, a
            kit.rod(leg(*a, low), leg(*b, high), 0.022, "DarkSteel", 6)
            kit.rod(leg(*a, high), leg(*b, high), 0.026, "Steel", 6)

    # The head, tipped forward.
    start = len(kit.parts)
    wide, tall = 2.90, 1.44
    for z in (-tall / 2, 0.0, tall / 2):
        kit.soft((wide, 0.10, 0.09), (0.0, 0.0, z), "Steel", 0.02, steps=2)
    for x in (-wide / 2, 0.0, wide / 2):
        kit.soft((0.09, 0.10, tall + 0.09), (x, 0.0, 0.0), "Steel", 0.02, steps=2)
    for row in (-1.0, 1.0):
        for col in range(4):
            x, z = (col - 1.5) * 0.70, row * 0.36
            lying = (-math.pi / 2.0, 0.0, 0.0)
            kit.tube((0.17, 0.29), 0.26, (x, 0.13, z), "DarkSteel", 20, lying)
            kit.tube(0.31, 0.06, (x, 0.27, z), "Steel", 20, lying)
            kit.tube(0.26, 0.03, (x, 0.295, z), "Lamp", 20, lying)
            for fin in range(3):
                kit.tube(0.20 - fin * 0.02, 0.018, (x, -0.03 - fin * 0.045, z), "DarkSteel", 14, lying)
    kit.turned(start, Matrix.Translation((0.0, 0.16, top + 0.72)) @ Matrix.Rotation(-0.42, 4, "X"))
    kit.rod((-0.20, 0.0, top), (-0.55, 0.05, top + 0.78), 0.05, "DarkSteel", 8)
    kit.rod((0.20, 0.0, top), (0.55, 0.05, top + 0.78), 0.05, "DarkSteel", 8)
    kit.soft((0.52, 0.52, 0.10), (0.0, 0.0, top + 0.02), "DarkSteel", 0.02)
    return kit.parts


# ---------------------------------------------------------------------------
# Courtyard
# ---------------------------------------------------------------------------


def build_park_tree(pal: Palette) -> Objects:
    """An old tree with a wide crown, 9 m tall."""
    kit = Rig(pal)
    rng = random.Random(7)
    trunk = [(0.62, 0.0), (0.44, 0.35), (0.36, 1.2), (0.32, 2.4), (0.27, 3.7), (0.20, 5.0)]
    rings = []
    for r, z in trunk:
        lean = 0.05 * z
        rings.append([(lean + math.cos(TAU * i / 12) * r * (1.0 + (0.16 if z < 0.5 else 0.05) * math.cos(4 * TAU * i / 12)), math.sin(TAU * i / 12) * r, z) for i in range(12)])
    kit._add(make_mesh_object("Trunk", loft_profiles(rings), pal["Bark"]))
    crowns: list[tuple[Point, float, str]] = [
        ((0.2, 0.0, 6.9), 2.15, "Leaf"),
        ((-1.75, 0.5, 5.7), 1.55, "LeafDark"),
        ((2.05, 0.3, 5.9), 1.60, "Leaf"),
        ((0.3, -1.6, 5.6), 1.50, "LeafDark"),
        ((0.5, 1.7, 5.7), 1.55, "Leaf"),
        ((-0.9, 0.6, 7.7), 1.25, "LeafLight"),
        ((1.2, 0.5, 7.9), 1.15, "LeafLight"),
        ((-2.2, -0.6, 6.5), 1.05, "Leaf"),
        ((1.7, -1.1, 6.9), 1.15, "Leaf"),
    ]
    for (x, y, z), r, color in crowns:
        kit.rod((0.05 * 3.0 + x * 0.10, y * 0.10, 3.3), (x * 0.8, y * 0.8, z - r * 0.4), (0.13, 0.05), "Bark", 7)
        # A round heart with smaller puffs of leaves all over it.
        kit.bush((r * 0.92, r * 0.92, r * 0.80), (x, y, z), color, rng.randrange(1 << 30), 0.06, 3)
        for i in range(11):
            up = lerp(0.95, -0.45, i / 10)
            a = i * 2.4 + z
            out = math.sqrt(max(0.0, 1.0 - up * up))
            puff = r * rng.uniform(0.30, 0.42)
            at = (x + math.cos(a) * out * r * 0.80, y + math.sin(a) * out * r * 0.80, z + up * r * 0.68)
            tone = color if i % 3 else ("LeafLight" if up > 0.2 else "LeafDark")
            kit.bush((puff, puff, puff * 0.85), at, tone, rng.randrange(1 << 30), 0.10, 2)
    return kit.parts


def build_pergola(pal: Palette) -> Objects:
    """Beams on posts, 13.2 m wide, with climbing leaves and a string of lights. It stands on a wall,
    and its rafters reach out to the front."""
    kit = Rig(pal)
    rng = random.Random(3)
    posts = (-6.0, -2.0, 2.0, 6.0)
    for x in posts:
        kit.soft((0.46, 0.46, 0.20), (x, 0.0, 0.10), "SandstoneDark", 0.04)
        kit.soft((0.28, 0.28, 1.75), (x, 0.0, 0.95), "Timber", 0.03)
        kit.soft((0.40, 0.40, 0.09), (x, 0.0, 1.70), "TimberDark", 0.02)
        for side in (-1.0, 1.0):
            kit.rod((x, 0.0, 1.10), (x + side * 0.62, 0.0, 1.72), 0.055, "TimberDark", 6)
    for y in (-0.17, 0.17):
        kit.soft((13.2, 0.10, 0.26), (0.0, y, 1.88), "Timber", 0.02)
    for i in range(-10, 11):
        x = i * 0.62
        kit.soft((0.09, 1.90, 0.15), (x, 0.30, 2.08), "TimberDark" if i % 2 else "Timber", 0.015)
    for y in (-0.35, 0.35, 0.95):
        kit.soft((12.9, 0.06, 0.05), (0.0, y, 2.18), "Timber", 0.01)
    # Leaves up two of the posts and along the top.
    for x, reach in ((-6.0, 3.4), (2.0, 2.6), (6.0, -2.6)):
        for i in range(6):
            a = i * 2.1
            kit.bush((0.17, 0.17, 0.20), (x + math.cos(a) * 0.17, math.sin(a) * 0.17, 0.35 + i * 0.27), "LeafDark" if i % 2 else "Leaf", rng.randrange(1 << 30), 0.2, 1)
        for i in range(11):
            along = x + reach * i / 10 + rng.uniform(-0.12, 0.12)
            size = lerp(0.34, 0.16, i / 10)
            at = (along, rng.uniform(-0.15, 0.55), 2.24 + rng.uniform(-0.05, 0.06))
            kit.bush((size, size, size * 0.6), at, ("Leaf", "LeafDark", "LeafLight")[i % 3], rng.randrange(1 << 30), 0.2, 1)
            if i % 2 == 0:
                kit.flower((at[0], at[1] + size * 0.5, at[2] + size * 0.45), 0.10, "PetalWhite" if i % 4 else "PetalPink", a)
    # A string of lights between the ends of the rafters.
    for start, end in zip(posts, posts[1:]):
        points = [(lerp(start, end, k / 8), 1.18, 1.98 - 0.34 * (1.0 - (k / 4 - 1.0) ** 2)) for k in range(9)]
        kit.wire(points, 0.012, "Rubber", 4)
        for x, y, z in points[1:-1:2]:
            kit.ball((0.055, 0.055, 0.072), (x, y, z - 0.09), "Lamp", 2)
    return kit.parts


def build_planter(pal: Palette) -> Objects:
    """A trough of flowers, 2.4 m wide."""
    kit = Rig(pal)
    rng = random.Random(11)
    kit.soft((2.40, 0.80, 0.50), (0.0, 0.0, 0.27), "Terracotta", 0.05)
    kit.soft((2.52, 0.92, 0.13), (0.0, 0.0, 0.50), "Terracotta", 0.04)
    for x in (-0.95, 0.95):
        kit.soft((0.22, 0.86, 0.08), (x, 0.0, 0.04), "SandstoneDark", 0.02)
    for x in (-0.78, 0.0, 0.78):
        kit.soft((0.62, 0.04, 0.22), (x, 0.40, 0.26), "SandstoneDark", 0.02)
        kit.soft((0.52, 0.04, 0.14), (x, 0.415, 0.26), "Terracotta", 0.02)
    kit.soft((2.30, 0.72, 0.06), (0.0, 0.0, 0.56), "Soil", 0.01)
    for i in range(17):
        x = lerp(-1.02, 1.02, i / 16) + rng.uniform(-0.05, 0.05)
        y = rng.uniform(-0.22, 0.22)
        size = rng.uniform(0.17, 0.30)
        kit.bush((size, size, size * 1.15), (x, y, 0.60 + size * 0.55), ("Leaf", "LeafDark", "LeafLight")[i % 3], rng.randrange(1 << 30), 0.18, 2)
    for i in range(15):
        x = lerp(-1.05, 1.05, i / 14)
        petal = ("PetalPink", "PetalYellow", "PetalWhite")[i % 3]
        kit.flower((x, 0.18 + rng.uniform(-0.10, 0.14), 0.94 + rng.uniform(-0.06, 0.12)), 0.115, petal, i * 1.3, 0.24)
    return kit.parts


# ---------------------------------------------------------------------------
# Bridge
# ---------------------------------------------------------------------------


def build_harbour_crane(pal: Palette) -> Objects:
    """A crane for loading ships, 17 m tall. Its arm reaches out to the front."""
    kit = Rig(pal)
    deck = 9.0

    def beam(a: Point, b: Point, width: float, color: str) -> None:
        along = Vector(b) - Vector(a)
        part = kit.soft((width, width, along.length), (0.0, 0.0, along.length / 2), color, width * 0.14, steps=1)
        part.data.transform(Matrix.Translation(Vector(a)) @ along.to_track_quat("Z", "Y").to_matrix().to_4x4())

    for sx in (-1.0, 1.0):
        for y in (-2.4, 2.4):
            beam((sx * 3.2, y, 0.0), (sx * 2.7, y * 0.9, deck), 0.55, "CraneRed")
            kit.soft((1.3, 0.8, 0.7), (sx * 3.2, y, 0.35), "DarkSteel", 0.10)
            for wheel in (-0.4, 0.4):
                kit.tube(0.26, 0.9, (sx * 3.2 + wheel, y, 0.26), "Rubber", 14, ALONG)
        beam((sx * 3.05, -2.3, 3.0), (sx * 3.05, 2.3, 3.0), 0.40, "CraneWhite")
        beam((sx * 3.05, -2.3, 3.0), (sx * 2.75, 2.15, deck), 0.24, "CraneRed")
    for y in (-2.2, 2.2):
        beam((-2.7, y, deck), (2.7, y, deck), 0.60, "CraneRed")
        beam((-3.0, y, 3.4), (2.7, y, deck - 0.4), 0.22, "CraneWhite")
    # The arm: two rails with rungs between them, striped towards its end.
    back, front = -7.0, 13.0
    pieces = 10
    for sx in (-0.85, 0.85):
        for i in range(pieces):
            y0, y1 = lerp(back, front, i / pieces), lerp(back, front, (i + 1) / pieces)
            color = "CraneRed" if i < 6 or i % 2 else "CraneWhite"
            beam((sx, y0, deck + 0.7), (sx, y1, deck + 0.7), 0.42, color)
            beam((sx, y0, deck + 0.7), (sx, (y0 + y1) / 2, deck + 1.75), 0.14, "CraneRed")
            beam((sx, (y0 + y1) / 2, deck + 1.75), (sx, y1, deck + 0.7), 0.14, "CraneRed")
        beam((sx, back + 1.0, deck + 1.75), (sx, front - 1.0, deck + 1.75), 0.20, "CraneRed")
        # The mast over it, and the stays from its top.
        beam((sx, 0.6, deck + 0.7), (sx * 0.4, 0.2, deck + 7.4), 0.36, "CraneRed")
        kit.rod((sx * 0.4, 0.2, deck + 7.3), (sx, front - 1.4, deck + 1.8), 0.07, "DarkSteel", 6)
        kit.rod((sx * 0.4, 0.2, deck + 7.3), (sx, front - 6.6, deck + 1.8), 0.07, "DarkSteel", 6)
        kit.rod((sx * 0.4, 0.2, deck + 7.3), (sx, back + 0.6, deck + 1.0), 0.07, "DarkSteel", 6)
    for i in range(pieces + 1):
        y = lerp(back, front, i / pieces)
        beam((-0.85, y, deck + 0.7), (0.85, y, deck + 0.7), 0.20, "CraneWhite")
    kit.soft((1.3, 0.5, 0.5), (0.0, 0.2, deck + 7.5), "CraneWhite", 0.08)
    # The machine house, and the driver's cab hanging from the arm.
    kit.soft((3.2, 3.4, 2.1), (0.0, -4.6, deck + 1.9), "CraneWhite", 0.16)
    kit.soft((3.3, 3.5, 0.24), (0.0, -4.6, deck + 3.0), "CraneRed", 0.08)
    for y in (-5.4, -4.6, -3.8):
        kit.soft((3.26, 0.5, 0.5), (0.0, y, deck + 2.2), "Amber", 0.05)
    kit.soft((1.5, 1.5, 1.5), (0.0, 5.0, deck - 0.5), "CraneWhite", 0.12)
    kit.soft((1.56, 1.1, 0.66), (0.0, 5.3, deck - 0.45), "Amber", 0.08)
    # What it's lifting.
    for sx in (-0.5, 0.5):
        kit.rod((sx, 8.6, deck + 0.6), (sx, 8.6, deck - 2.6), 0.035, "DarkSteel", 5)
    kit.soft((2.3, 0.5, 0.22), (0.0, 8.6, deck - 2.6), "PetalYellow", 0.05)
    kit.include(lambda p: _container(p, "BoxOrange", 4.6), moved(0.0, 8.6, deck - 5.1))
    for at in ((0.0, 0.2, deck + 7.9), (0.0, front, deck + 1.1), (0.0, back, deck + 1.1)):
        kit.ball(0.20, at, "RedLight", 2)
    return kit.parts


def _container(pal: Palette, color: str, length: float = 6.0) -> Objects:
    """A shipping container lying along X, 2.4 m wide and high."""
    kit = Rig(pal)
    half, wide, tall = length / 2, 1.2, 2.4
    kit.box((length - 0.08, 2 * wide - 0.12, tall - 0.10), (0.0, 0.0, tall / 2), color, 0.0)
    ribs = round(length / 0.32)
    for i in range(ribs):
        x = lerp(-half + 0.28, half - 0.28, i / (ribs - 1))
        for side in (-1.0, 1.0):
            kit.box((0.15, 0.09, tall - 0.40), (x, side * (wide - 0.055), tall / 2), color, 0.0)
        kit.box((0.15, 2 * wide - 0.3, 0.06), (x, 0.0, tall - 0.045), color, 0.0)
    for x in (-half, half):
        for side in (-1.0, 1.0):
            kit.soft((0.14, 0.14, tall), (x - math.copysign(0.07, x), side * (wide - 0.07), tall / 2), color, 0.02, steps=1)
            for z in (0.09, tall - 0.09):
                kit.soft((0.22, 0.20, 0.18), (x - math.copysign(0.09, x), side * (wide - 0.08), z), "Steel", 0.03, steps=1)
    for side in (-1.0, 1.0):
        for z in (0.09, tall - 0.09):
            kit.soft((length, 0.12, 0.16), (0.0, side * (wide - 0.06), z), color, 0.02, steps=1)
    return kit.parts


def build_container_stack(pal: Palette) -> Objects:
    """Shipping containers, three high at one end."""
    kit = Rig(pal)
    for color, x, y, z, turn in (
        ("BoxTeal", -3.1, 0.0, 0.0, 0.0),
        ("BoxPlum", 3.1, 0.05, 0.0, 0.0),
        ("BoxOrange", -3.0, 0.05, 2.4, 0.015),
        ("BoxTeal", 3.2, -0.05, 2.4, -0.02),
        ("BoxPlum", -2.6, 0.0, 4.8, -0.03),
        ("BoxOrange", 3.5, 0.02, 4.8, 0.05),
        ("BoxTeal", -2.9, 0.0, 7.2, 0.04),
    ):
        kit.include(lambda p, c=color: _container(p, c), moved(x, y, z, turn))
    return kit.parts


def build_harbour_lamp(pal: Palette) -> Objects:
    """A lamp post with two arms, 2.9 m tall."""
    kit = Rig(pal)
    kit.lathe([(0.20, 0.0), (0.20, 0.10), (0.13, 0.18), (0.10, 0.42), (0.075, 0.48), (0.060, 0.60), (0.050, 2.40), (0.075, 2.44), (0.075, 2.52), (0.020, 2.62)], (0.0, 0.0, 0.0), "DarkSteel", 14)
    for side in (-1.0, 1.0):
        arm = [(side * lerp(0.0, 0.62, k / 6), 0.0, 2.36 + 0.36 * math.sin(math.pi * 0.62 * k / 6)) for k in range(7)]
        kit.wire(arm, 0.028, "DarkSteel", 8)
        x, _, z = arm[-1]
        kit.lathe([(0.030, 0.0), (0.05, -0.05), (0.21, -0.15), (0.22, -0.18)], (x, 0.0, z), "DarkSteel", 16)
        kit.ball((0.145, 0.145, 0.13), (x, 0.0, z - 0.19), "Amber", 3)
    kit.ball(0.05, (0.0, 0.0, 2.66), "Gold", 2)
    return kit.parts


# ---------------------------------------------------------------------------
# Pillars
# ---------------------------------------------------------------------------


def _splash(kit: Rig, at: tuple[float, float], radius: float, y: float, color: str) -> None:
    """A flat splash of paint that faces the front: a blot with drops flying off it."""
    rng = random.Random(12)
    x, z = at
    kit.tube(radius * 0.62, 0.05, (x, y, z), color, 30, ALONG)
    arms = 9
    for i in range(arms):
        a = TAU * (i + rng.uniform(-0.22, 0.22)) / arms
        c, s = math.cos(a), math.sin(a)
        reach, drop = radius * rng.uniform(0.74, 1.0), radius * rng.uniform(0.09, 0.17)
        # Narrow in the middle, as paint is when it's about to let go.
        root, neck = radius * 0.24, drop * 0.55
        sides = [(0.40, root), (0.62, root * 0.62), (0.80, neck), (1.0, drop * 0.8)]
        outline = [(t, w) for t, w in sides] + [(t, -w) for t, w in reversed(sides)]
        points = [(x + c * reach * t - s * w, z + s * reach * t + c * w) for t, w in outline]
        kit.prism(points, (y - 0.025, y + 0.025), color)
        kit.tube(drop, 0.05, (x + c * reach, y, z + s * reach), color, 16, ALONG)
        if i % 3 == 0:
            kit.tube(drop * 0.5, 0.05, (x + c * (reach + drop * 2.4), y, z + s * (reach + drop * 2.4)), color, 12, ALONG)


def build_neon_sign(pal: Palette) -> Objects:
    """A lit billboard on a frame, 7 m wide: a splash of paint and the game's name."""
    kit = Rig(pal)
    low, high = 1.1, 3.9
    middle = (low + high) / 2
    for x in (-2.9, 0.0, 2.9):
        kit.soft((0.20, 0.20, high - 0.1), (x, -0.22, (high - 0.1) / 2), "Night", 0.03)
        kit.rod((x, -0.22, 2.4), (x, -0.95, 0.05), 0.06, "Night", 8)
    for x0, x1 in ((-2.9, 0.0), (0.0, 2.9)):
        kit.rod((x0, -0.22, 0.1), (x1, -0.22, low), 0.045, "Night", 6)
        kit.rod((x1, -0.22, 0.1), (x0, -0.22, low), 0.045, "Night", 6)
    kit.soft((7.0, 0.24, high - low), (0.0, 0.0, middle), "Night", 0.06)
    kit.soft((6.6, 0.06, high - low - 0.4), (0.0, 0.12, middle), "Bore", 0.02)

    def tube(points: list[tuple[float, float]], radius: float, color: str, closed: bool = True) -> None:
        loop = [*points, points[0]] if closed else points
        kit.wire([(x, 0.22, z) for x, z in loop], radius, color, 6)

    x1, z0, z1 = 3.28, low + 0.12, high - 0.12
    tube([(-x1, z0), (x1, z0), (x1, z1), (-x1, z1)], 0.045, "NeonCyan")
    # Seen from the front, which is `+Y`, `+X` is on the left.
    _splash(kit, (2.18, middle), 0.92, 0.18, "NeonYellow")

    text = bpy.data.curves.new("Name", type="FONT")
    text.body = "SMOCKA"
    text.align_x, text.align_y = "CENTER", "CENTER"
    text.size = 1.02
    text.extrude = 0.03
    text.offset = 0.016
    text.space_character = 1.05
    text.resolution_u = 3
    obj = bpy.data.objects.new("Name", text)
    bpy.context.collection.objects.link(obj)
    bpy.context.view_layer.update()
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(obj)
    name = bpy.data.objects.new("Name", mesh)
    mesh.materials.clear()
    mesh.materials.append(pal["NeonPink"])
    bpy.context.collection.objects.link(name)
    # Upright, and turned to look towards `+Y`.
    mesh.transform(Matrix.Translation((-0.98, 0.20, middle + 0.12)) @ Matrix.Rotation(math.pi, 4, "Z") @ Matrix.Rotation(math.pi / 2, 4, "X"))
    kit.parts.append(name)
    tube([(0.85, middle - 0.62), (-2.8, middle - 0.62)], 0.040, "NeonCyan", False)
    for x in (-2.0, 0.0, 2.0):
        kit.rod((x, 0.0, high), (x, 0.55, high + 0.22), 0.025, "Night", 6)
        kit.soft((0.40, 0.16, 0.10), (x, 0.60, high + 0.20), "NightLight", 0.03, (0.5, 0.0, 0.0))
    return kit.parts


def build_water_tower(pal: Palette) -> Objects:
    """A wooden tank on legs, as on old city roofs, 11 m tall."""
    kit = Rig(pal)
    deck, radius, tall = 5.4, 1.9, 3.3
    for i in range(6):
        a = TAU * i / 6
        c, s = math.cos(a), math.sin(a)
        b = a + TAU / 6
        kit.rod((c * 1.95, s * 1.95, 0.0), (c * 1.6, s * 1.6, deck), 0.10, "Night", 8)
        for z0, z1 in ((0.4, 2.8), (2.8, 5.2)):
            r0, r1 = lerp(1.95, 1.6, z0 / deck), lerp(1.95, 1.6, z1 / deck)
            kit.rod((c * r0, s * r0, z0), (math.cos(b) * r1, math.sin(b) * r1, z1), 0.04, "NightLight", 6)
            kit.rod((c * r1, s * r1, z1), (math.cos(b) * r1, math.sin(b) * r1, z1), 0.05, "Night", 6)
    kit.tube(2.15, 0.18, (0.0, 0.0, deck + 0.05), "NightLight", 24)
    # Staves, with hoops round them.
    staves = 26
    for i in range(staves):
        a = TAU * i / staves
        color = "BoxPlum" if i % 2 else "Night"
        kit.soft((0.10, TAU * radius / staves * 0.96, tall), (math.cos(a) * radius, math.sin(a) * radius, deck + 0.14 + tall / 2), color, 0.02, (0.0, 0.0, a), 1)
    kit.tube(radius - 0.02, tall, (0.0, 0.0, deck + 0.14 + tall / 2), "Night", 24)
    for z in (0.45, 1.25, 2.05, 2.85):
        kit.ring(radius + 0.06, 0.035, (0.0, 0.0, deck + 0.14 + z), "NightLight", (32, 6))
    kit.lathe([(radius + 0.28, 0.0), (radius + 0.26, 0.10), (1.0, 0.95), (0.10, 1.65), (0.02, 1.70)], (0.0, 0.0, deck + 0.14 + tall), "NightLight", 13)
    kit.ball(0.15, (0.0, 0.0, deck + tall + 1.98), "RedLight", 2)
    for x in (-0.20, 0.20):
        kit.rod((x, radius + 0.24, 0.3), (x, radius + 0.24, deck + tall), 0.03, "NightLight", 6)
    for i in range(22):
        z = 0.5 + i * 0.38
        kit.rod((-0.20, radius + 0.24, z), (0.20, radius + 0.24, z), 0.02, "NightLight", 5)
    kit.ring(radius + 0.09, 0.05, (0.0, 0.0, deck + 0.34), "NeonCyan", (32, 6))
    return kit.parts


# ---------------------------------------------------------------------------
# Pyramid
# ---------------------------------------------------------------------------


def build_jackal_statue(pal: Palette) -> Objects:
    """A guardian lying on its plinth and looking to the front, 3.3 m tall."""
    kit = Rig(pal)
    kit.soft((1.70, 3.60, 0.50), (0.0, 0.0, 0.25), "Sandstone", 0.05)
    kit.soft((1.50, 3.40, 0.44), (0.0, 0.0, 0.68), "SandstoneDark", 0.03)
    kit.soft((1.66, 3.56, 0.16), (0.0, 0.0, 0.96), "Sandstone", 0.05)
    for i in range(9):
        y = lerp(-1.45, 1.45, i / 8)
        for side in (-1.0, 1.0):
            kit.soft((0.05, 0.16, 0.28), (side * 0.75, y, 0.68), "Lapis" if i % 2 else "Gold", 0.015, steps=1)
    for i in range(4):
        kit.soft((0.20, 0.05, 0.28), (lerp(-0.5, 0.5, i / 3), 1.70, 0.68), "Lapis" if i % 2 else "Gold", 0.015, steps=1)
    base = 1.04
    # The body, from the tail to the chest.
    kit.body(
        [
            (-1.50, 0.18, base + 0.10, base + 0.52),
            (-1.38, 0.38, base + 0.02, base + 0.78),
            (-1.00, 0.47, base, base + 0.90),
            (-0.40, 0.38, base, base + 0.82),
            (0.30, 0.36, base, base + 0.86),
            (0.72, 0.36, base + 0.02, base + 1.02),
            (0.95, 0.28, base + 0.16, base + 0.98),
            (1.04, 0.14, base + 0.34, base + 0.82),
        ],
        "Onyx",
        2.4,
        24,
    )
    for side in (-1.0, 1.0):
        # Legs stretched out in front, and folded ones behind.
        kit.body([(0.30, 0.13, base, base + 0.34), (0.90, 0.13, base, base + 0.30), (1.45, 0.12, base, base + 0.24), (1.62, 0.14, base, base + 0.22), (1.72, 0.10, base, base + 0.14)], "Onyx", 3.0, 16, side * 0.27)
        kit.ball((0.20, 0.52, 0.42), (side * 0.38, -0.92, base + 0.40), "Onyx", 3)
        kit.body([(-1.05, 0.11, base, base + 0.22), (-0.40, 0.11, base, base + 0.20), (-0.22, 0.08, base, base + 0.14)], "Onyx", 3.0, 14, side * 0.50)
        for claw in (-0.06, 0.0, 0.06):
            kit.soft((0.035, 0.10, 0.05), (side * 0.27 + claw, 1.70, base + 0.04), "Gold", 0.012, steps=1)
        kit.pipe(0.155, (1.02, 1.12), base + 0.145, "Gold", 16, side * 0.27)
    # The neck with its collar, and the head.
    neck = [(0.78, base + 0.66), (0.86, base + 1.00), (0.86, base + 1.34), (0.90, base + 1.58)]
    rings = []
    for (y, z), (w, d) in zip(neck, ((0.32, 0.30), (0.24, 0.24), (0.19, 0.21), (0.19, 0.22))):
        rings.append([(math.cos(TAU * i / 18) * w, y + math.sin(TAU * i / 18) * d, z) for i in range(18)])
    kit._add(make_mesh_object("Neck", loft_profiles(rings), pal["Onyx"]))
    for k, color in enumerate(("Gold", "Lapis", "Gold")):
        kit.ring(0.285 - k * 0.028, 0.055, (0.0, 0.85, base + 0.90 + k * 0.105), color, (24, 8), (0.10, 0.0, 0.0), (1.0, 1.0, 1.1))
    kit.body(
        [
            (0.66, 0.08, base + 1.52, base + 1.76),
            (0.74, 0.19, base + 1.44, base + 1.86),
            (0.94, 0.215, base + 1.42, base + 1.88),
            (1.12, 0.17, base + 1.44, base + 1.80),
            (1.26, 0.105, base + 1.45, base + 1.68),
            (1.52, 0.080, base + 1.45, base + 1.61),
            (1.60, 0.055, base + 1.48, base + 1.58),
        ],
        "Onyx",
        2.3,
        20,
    )
    kit.ball((0.058, 0.045, 0.040), (0.0, 1.60, base + 1.57), "Gold", 2)
    for side in (-1.0, 1.0):
        # Tall ears with gold inside, and painted eyes.
        for size, y, color in (((0.115, 0.055), 0.84, "Onyx"), ((0.070, 0.030), 0.88, "Gold")):
            tall = 0.62 if color == "Onyx" else 0.48
            ear = [[(side * 0.125 + side * 0.10 * t + math.cos(TAU * i / 12) * size[0] * w, y + math.sin(TAU * i / 12) * size[1] * w, base + 1.78 + tall * t) for i in range(12)] for t, w in ((0.0, 0.8), (0.25, 1.0), (0.6, 0.72), (0.88, 0.30), (1.0, 0.04))]
            kit._add(make_mesh_object("Ear", loft_profiles(ear), pal[color]))
        kit.ball((0.030, 0.072, 0.040), (side * 0.168, 1.09, base + 1.69), "Gold", 2)
        kit.ball((0.022, 0.034, 0.028), (side * 0.182, 1.10, base + 1.69), "Accent", 2)
        kit.soft((0.02, 0.18, 0.026), (side * 0.196, 0.97, base + 1.68), "Gold", 0.008, (-0.15, 0.0, 0.0), 1)
    return kit.parts


def build_obelisk(pal: Palette) -> Objects:
    """A carved needle with a gilded tip, 4.6 m tall."""
    kit = Rig(pal)
    kit.soft((1.35, 1.35, 0.34), (0.0, 0.0, 0.17), "SandstoneDark", 0.05)
    kit.soft((1.12, 1.12, 0.26), (0.0, 0.0, 0.45), "Sandstone", 0.04)
    low, high, wide, narrow = 0.56, 3.90, 0.44, 0.30

    def square(half: float, z: float) -> list[Point]:
        return [(sx * half, sy * half, z) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]

    kit._add(make_mesh_object("Shaft", loft_profiles([square(wide, low), square(narrow, high)]), pal["Sandstone"]))
    for z, h in ((0.62, 0.16), (2.05, 0.10), (3.74, 0.18)):
        out = lerp(wide, narrow, (z - low) / (high - low)) + 0.025
        kit.soft((out * 2, out * 2, h), (0.0, 0.0, z), "Gold", 0.02)
    kit._add(make_mesh_object("Tip", loft_profiles([square(narrow + 0.03, high), square(0.02, high + 0.70)]), pal["Gold"]))
    kit._add(make_mesh_object("Glint", loft_profiles([square(0.115, high + 0.475), square(0.012, high + 0.72)]), pal["Accent"]))
    # Signs down each side: an eye, a bird, the sun, water and a reed, roughly.
    for turn in range(4):
        start = len(kit.parts)

        def at(x: float, z: float) -> Point:
            return (x, lerp(wide, narrow, (z - low) / (high - low)) + 0.004, z)

        kit.ring(0.105, 0.018, at(0.0, 3.36), "Lapis", (18, 6), ALONG)
        kit.tube(0.045, 0.02, at(0.0, 3.36), "Lapis", 12, ALONG)
        for k in range(3):
            points = [at(lerp(-0.17, 0.17, i / 6), 3.06 - k * 0.075 + (0.022 if i % 2 else -0.022)) for i in range(7)]
            kit.wire(points, 0.012, "Lapis", 5)
        kit.soft((0.05, 0.03, 0.34), at(-0.11, 2.58), "Lapis", 0.01, steps=1)
        kit.ball((0.075, 0.02, 0.10), at(-0.11, 2.72), "Lapis", 2)
        kit.ball((0.055, 0.02, 0.055), at(0.10, 2.70), "Lapis", 2)
        kit.ball((0.09, 0.02, 0.06), at(0.07, 2.58), "Lapis", 2)
        kit.soft((0.02, 0.03, 0.14), at(0.09, 2.48), "Lapis", 0.006, steps=1)
        kit.ball((0.18, 0.02, 0.075), at(0.0, 1.72), "Lapis", 2)
        kit.ball((0.055, 0.025, 0.055), at(0.0, 1.72), "Gold", 2)
        kit.rod(at(0.05, 1.66), at(0.13, 1.46), 0.014, "Lapis", 6)
        for x in (-0.16, -0.05, 0.06, 0.17):
            kit.soft((0.045, 0.03, 0.30), at(x, 1.12), "Lapis", 0.01, steps=1)
        kit.turned(start, Matrix.Rotation(TAU * turn / 4, 4, "Z"))
    return kit.parts


def build_palm(pal: Palette) -> Objects:
    """A leaning palm, 8 m tall."""
    kit = Rig(pal)
    pieces = 17

    def trunk(t: float) -> Vector:
        return Vector((1.25 * t * t, 0.18 * math.sin(t * 3.0), 7.0 * t))

    for i in range(pieces):
        a, b = trunk(i / pieces), trunk((i + 1) / pieces + 0.012)
        r = lerp(0.27, 0.14, i / pieces) + (0.12 if i == 0 else 0.0)
        kit.rod(tuple(a), tuple(b), (r * 0.80, r * 1.08), "Bark" if i % 2 else "TimberDark", 11)
    top = trunk(1.0)
    kit.ball((0.24, 0.24, 0.30), tuple(top), "Bark", 2)
    for i in range(5):
        a = TAU * i / 5
        kit.ball(0.14, (top.x + math.cos(a) * 0.24, top.y + math.sin(a) * 0.24, top.z - 0.18), "TimberDark", 2)
    fronds = 13
    for f in range(fronds):
        a = f * 2.39996
        lift = lerp(0.95, -0.10, f / (fronds - 1))
        length = lerp(2.5, 3.2, f / (fronds - 1))
        out = Vector((math.cos(a), math.sin(a), 0.0))
        across = Vector((-math.sin(a), math.cos(a), 0.0))

        def spine(t: float, lift: float = lift, length: float = length, out: Vector = out) -> Vector:
            return top + out * (length * t * (1.0 - 0.16 * t)) + Vector((0.0, 0.0, 0.18 + length * (lift * t - (0.62 + 0.25 * lift) * t * t)))

        color = "Frond" if f % 2 else "FrondDark"
        bm = bmesh.new()
        leaves = 15
        for side in (-1.0, 1.0):
            for k in range(leaves):
                t = lerp(0.10, 0.98, k / (leaves - 1))
                root, ahead = spine(t), spine(min(1.0, t + 0.08))
                size = 0.78 * math.sin(math.pi * min(1.0, 0.16 + 0.80 * t)) ** 0.7 + 0.08
                tip = root + (ahead - root) * 2.4 + across * side * size - Vector((0.0, 0.0, size * 0.42))
                wide = (ahead - root).normalized() * 0.075
                middle = root.lerp(tip, 0.45) + Vector((0.0, 0.0, 0.05))
                corners = [root - wide, middle - wide * 1.1, tip, middle + wide * 1.1, root + wide]
                top_face = [bm.verts.new(c) for c in corners]
                under = [bm.verts.new(c - Vector((0.0, 0.0, 0.014))) for c in corners]
                bm.faces.new(top_face)
                bm.faces.new(list(reversed(under)))
                for j in range(5):
                    n = (j + 1) % 5
                    bm.faces.new((top_face[j], under[j], under[n], top_face[n]))
        kit._add(make_mesh_object("Frond", bm, pal[color]))
        kit.wire([tuple(spine(t / 7)) for t in range(8)], 0.030, "FrondDark", 5)
    return kit.parts


def build_fire_bowl(pal: Palette) -> Objects:
    """A bronze bowl of fire on a carved foot, 1.7 m tall with its flames."""
    kit = Rig(pal)
    kit.soft((0.86, 0.86, 0.16), (0.0, 0.0, 0.08), "SandstoneDark", 0.03)
    kit.lathe([(0.34, 0.14), (0.26, 0.24), (0.20, 0.42), (0.24, 0.50), (0.30, 0.54)], (0.0, 0.0, 0.0), "Sandstone", 16)
    kit.lathe([(0.18, 0.50), (0.34, 0.56), (0.50, 0.70), (0.58, 0.86), (0.60, 0.92), (0.54, 0.92), (0.46, 0.80)], (0.0, 0.0, 0.0), "Gold", 24)
    for i in range(12):
        a = TAU * i / 12
        kit.ball(0.040, (math.cos(a) * 0.565, math.sin(a) * 0.565, 0.78), "Lapis", 2)
    kit.tube(0.50, 0.04, (0.0, 0.0, 0.85), "Bore", 18)
    rng = random.Random(4)
    for i in range(9):
        a = TAU * i / 9
        out = 0.0 if i == 0 else 0.27
        tall = 0.84 if i == 0 else rng.uniform(0.40, 0.66)
        x, y = math.cos(a) * out, math.sin(a) * out
        for color, scale in (("Flame", 1.0), ("FlameCore", 0.60)):
            r, h = 0.21 * scale, tall * scale
            sway = 0.05 * math.sin(i * 1.7)
            front = 0.10 if color == "FlameCore" else 0.0
            profile = [(0.45, 0.0), (1.0, 0.20), (0.86, 0.42), (0.46, 0.70), (0.04, 1.0)]
            rings = [[(x * (1 + front) + sway * v + math.cos(TAU * k / 10) * r * w, y * (1 + front) + math.sin(TAU * k / 10) * r * w, 0.84 + h * v) for k in range(10)] for w, v in profile]
            kit._add(make_mesh_object("Flame", loft_profiles(rings), pal[color]))
    return kit.parts


# ---------------------------------------------------------------------------
# Export & studio preview
# ---------------------------------------------------------------------------

BUILDERS = [
    ("paint_gun", build_paint_gun),
    ("weapon_pad", build_weapon_pad),
    ("corner_steel", build_corner_steel),
    ("corner_neon", build_corner_neon),
    ("corner_gold", build_corner_gold),
    ("pillar_frame", build_pillar_frame),
    ("floodlight", build_floodlight),
    ("park_tree", build_park_tree),
    ("pergola", build_pergola),
    ("planter", build_planter),
    ("harbour_crane", build_harbour_crane),
    ("container_stack", build_container_stack),
    ("harbour_lamp", build_harbour_lamp),
    ("neon_sign", build_neon_sign),
    ("water_tower", build_water_tower),
    ("jackal_statue", build_jackal_statue),
    ("obelisk", build_obelisk),
    ("palm", build_palm),
    ("fire_bowl", build_fire_bowl),
]


def _whole(builder, pal: Palette) -> bpy.types.Object:  # noqa: ANN001
    """A model as one object, round where it's nearly flat and sharp where it isn't."""
    whole = join(builder(pal))
    mesh = whole.data
    mesh.shade_smooth()
    mesh.set_sharp_from_angle(angle=SMOOTH_BELOW)
    return whole


def export_shooter3d(out_dir: Path = SHOOTER3D_DIR) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, builder in BUILDERS:
        clear_scene()
        whole = _whole(builder, build_palette())
        whole.name = name
        whole.data.name = name
        out = out_dir / f"{name}.glb"
        export_selected(out, [whole])
        whole.data.calc_loop_triangles()
        size = " x ".join(f"{side:.2f}" for side in whole.dimensions)
        print(f"Exported {out} ({out.stat().st_size} bytes, {len(whole.data.loop_triangles)} triangles, {size} m)")


# What each preview shows: where each stands, how it's turned and how big. Then the camera.
PREVIEWS: dict[str, tuple[list[tuple], Point, Point]] = {
    "gun": (
        [(build_paint_gun, (-0.75, 0.0, 1.0), (0.0, 0.0, 1.9), 3.0), (build_paint_gun, (1.0, 0.4, 0.95), (0.30, 0.0, -2.45), 3.0)],
        (0.0, 4.6, 2.2),
        (0.1, 0.0, 0.95),
    ),
    "arena": (
        [
            (build_pillar_frame, (-3.6, -2.0, 0.0), (0.0, 0.0, 0.5), 0.62),
            (build_weapon_pad, (-1.2, 1.6, 0.0), (0.0, 0.0, 0.2), 1.0),
            (build_corner_steel, (0.4, 1.4, 1.0), (0.0, 0.0, 0.5), 2.2),
            (build_corner_neon, (1.7, 1.4, 1.0), (0.0, 0.0, 0.5), 2.2),
            (build_corner_gold, (3.0, 1.4, 1.0), (0.0, 0.0, 0.5), 2.2),
            (build_floodlight, (2.6, -2.5, 0.0), (0.0, 0.0, -0.3), 0.75),
        ],
        (0.0, 9.6, 3.4),
        (0.0, 0.0, 1.75),
    ),
    "courtyard_bridge": (
        [
            (build_park_tree, (-6.2, -2.0, 0.0), (0.0, 0.0, 0.0), 0.55),
            (build_pergola, (-1.2, 1.2, 0.0), (0.0, 0.0, 0.1), 0.48),
            (build_planter, (-4.6, 3.6, 0.0), (0.0, 0.0, 0.3), 0.8),
            (build_harbour_crane, (4.6, -4.0, 0.0), (0.0, 0.0, -0.7), 0.40),
            (build_container_stack, (0.2, -2.6, 0.0), (0.0, 0.0, 0.2), 0.36),
            (build_harbour_lamp, (3.4, 3.2, 0.0), (0.0, 0.0, 0.0), 0.9),
        ],
        (0.0, 18.0, 6.0),
        (0.0, 0.0, 2.8),
    ),
    "pillars_pyramid": (
        [
            (build_neon_sign, (-2.8, -0.6, 0.0), (0.0, 0.0, 0.12), 0.62),
            (build_water_tower, (-6.4, -2.6, 0.0), (0.0, 0.0, 0.4), 0.46),
            (build_jackal_statue, (1.4, 1.2, 0.0), (0.0, 0.0, -0.7), 0.95),
            (build_obelisk, (3.7, -0.4, 0.0), (0.0, 0.0, 0.3), 0.85),
            (build_palm, (6.2, -2.0, 0.0), (0.0, 0.0, 2.6), 0.62),
            (build_fire_bowl, (4.2, 3.0, 0.0), (0.0, 0.0, 0.0), 0.95),
        ],
        (0.0, 13.0, 4.6),
        (0.0, 0.0, 1.9),
    ),
}


def render_shooter3d_previews(folder: Path) -> None:
    """Render them in four pictures in `folder`, as seen from the front."""
    folder.mkdir(parents=True, exist_ok=True)
    for name, (models, eye, target) in PREVIEWS.items():
        clear_scene()
        for builder, at, turn, scale in models:
            _place([_whole(builder, build_palette())], at, turn, scale)
        _render_studio(folder / f"shooter3d_{name}.png", eye, target)
