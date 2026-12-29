#!/usr/bin/env python3
"""Blender `.glb` builders for Obstacle Course (`assets/minigames/obstacle_course/`):
  - `sweeper_beam.glb`: padded striped sweeper bar on a central motor post
  - `piston_ram.glb`, `piston_housing.glb`: cushioned boxing-bumper ram and side launcher housing
  - `pendulum_hammer.glb`, `pendulum_frame.glb`: carnival mallet pendulum and steel truss gantry
  - `bumper.glb`: plump inflatable vinyl bumper pillar (scaled to match both course widths)
  - `checkpoint_arch.glb`, `finish_arch.glb`: inflatable checkpoint gate and grand golden finish arch
  - `floating_island.glb`, `hot_air_balloon.glb`, `crowd_blimp.glb`: sky-parkour backdrop scenery

Called from `tools/make_models.py` (`--game obstacle_course|all --obstacle-course-preview <path>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z` (forward down the course)
  - Blender `+Z` = Bevy `+Y` (up)

Hitboxes and motion live in `crates/minigames/obstacle_course/src/course.rs` and `movement.rs`, so
every hazard model matches those exact dimensions (checked by tests in `visuals/props.rs`).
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
from make_wizard_models import join, lerp, make_patch

OBSTACLE_DIR = REPO_ROOT / "assets" / "minigames" / "obstacle_course"
TAU = 2.0 * math.pi

# Exact hazard dimensions matching `crates/minigames/obstacle_course/src/course.rs`
# and verified by `crates/minigames/obstacle_course/src/visuals/props.rs`.
SWEEPER_HALF_LENGTH = 4.30
SWEEPER_HALF_WIDTH = 0.28
SWEEPER_HALF_HEIGHT = 0.24
SWEEPER_PIVOT_HEIGHT = 0.55

PISTON_HALF_SIZE = (1.15, 0.65, 0.72)  # (half_x, half_y_up, half_z_depth) in Bevy coords

PENDULUM_ARM_LENGTH = 4.15
PENDULUM_BOB_RADIUS = 0.72
PENDULUM_ANCHOR_HEIGHT = 5.20
PENDULUM_BRIDGE_HALF_W = 3.10

BUMPER_BASE_RADIUS = 0.60
BUMPER_BASE_HEIGHT = 1.40

Palette = dict[str, bpy.types.Material]
Objects = list[bpy.types.Object]
Point = tuple[float, float, float]


def build_palette() -> Palette:
    def matte(name: str, color: Point, roughness: float = 0.62, metallic: float = 0.0) -> bpy.types.Material:
        return make_material(name, srgb(*color), metallic, roughness)

    def vinyl(name: str, color: Point, roughness: float = 0.34) -> bpy.types.Material:
        return make_material(name, srgb(*color), 0.04, roughness)

    def glow(name: str, color: Point, strength: float = 3.2) -> bpy.types.Material:
        return make_material(name, srgb(*color), 0.0, 0.25, emission=srgb(*color), emission_strength=strength)

    return {
        "TeamColor": vinyl("TeamColor", (0.96, 0.34, 0.28), 0.36),
        "White": vinyl("White", (0.95, 0.96, 0.98), 0.34),
        "Cream": matte("Cream", (0.96, 0.92, 0.82), 0.58),
        "Navy": vinyl("Navy", (0.14, 0.20, 0.34), 0.42),
        "RoyalBlue": vinyl("RoyalBlue", (0.16, 0.40, 0.86), 0.34),
        "DarkRubber": matte("DarkRubber", (0.12, 0.13, 0.16), 0.86),
        "Steel": make_material("Steel", srgb(0.76, 0.80, 0.86), 0.82, 0.26),
        "DarkSteel": make_material("DarkSteel", srgb(0.24, 0.27, 0.33), 0.72, 0.40),
        "Gold": make_material("Gold", (0.92, 0.70, 0.18, 1.0), 0.88, 0.24),
        "Coral": vinyl("Coral", (0.96, 0.28, 0.26), 0.34),
        "Crimson": vinyl("Crimson", (0.86, 0.15, 0.22), 0.32),
        "Magenta": vinyl("Magenta", (0.94, 0.22, 0.58), 0.30),
        "Yellow": vinyl("Yellow", (0.99, 0.78, 0.14), 0.34),
        "Orange": vinyl("Orange", (0.98, 0.48, 0.14), 0.36),
        "Cyan": vinyl("Cyan", (0.14, 0.78, 0.94), 0.32),
        "Mint": vinyl("Mint", (0.18, 0.80, 0.54), 0.36),
        "CheckerDark": matte("CheckerDark", (0.11, 0.12, 0.15), 0.55),
        # Backdrop materials (island, balloon basket)
        "Grass": matte("Grass", (0.24, 0.68, 0.28), 0.84),
        "GrassLight": matte("GrassLight", (0.38, 0.78, 0.30), 0.82),
        "Rock": matte("Rock", (0.58, 0.52, 0.46), 0.90),
        "RockDark": matte("RockDark", (0.40, 0.36, 0.34), 0.92),
        "Bark": matte("Bark", (0.42, 0.26, 0.15), 0.88),
        "Wicker": matte("Wicker", (0.64, 0.44, 0.23), 0.82),
        "WickerDark": matte("WickerDark", (0.44, 0.28, 0.14), 0.86),
        "Sandbag": matte("Sandbag", (0.76, 0.66, 0.48), 0.88),
        "Rope": matte("Rope", (0.80, 0.70, 0.50), 0.86),
        # Emissive accents
        "GlowAmber": glow("GlowAmber", (1.0, 0.74, 0.18), 3.6),
        "GlowYellow": glow("GlowYellow", (1.0, 0.90, 0.30), 3.2),
        "GlowCyan": glow("GlowCyan", (0.22, 0.94, 1.0), 3.4),
        "GlowFlame": glow("GlowFlame", (1.0, 0.56, 0.14), 4.5),
        "GlowWarm": glow("GlowWarm", (1.0, 0.86, 0.52), 2.8),
    }


def _strut(
    name: str,
    a: Point,
    b: Point,
    radius: float,
    material: bpy.types.Material,
    segs: int = 8,
) -> bpy.types.Object:
    """A cylinder spanning from `a` to `b`."""
    va, vb = Vector(a), Vector(b)
    along = vb - va
    mid = (va + vb) * 0.5
    rot = along.to_track_quat("Z", "Y").to_euler()
    return make_cylinder(name, radius, radius, along.length, segs, tuple(mid), material, tuple(rot))


def _box_strut(
    name: str,
    a: Point,
    b: Point,
    w: float,
    d: float,
    material: bpy.types.Material,
    bevel: float = 0.01,
) -> bpy.types.Object:
    """A beveled rectangular beam spanning from `a` to `b`."""
    va, vb = Vector(a), Vector(b)
    along = vb - va
    mid = (va + vb) * 0.5
    rot = along.to_track_quat("Z", "Y").to_euler()
    return make_box(name, (w, d, along.length), tuple(mid), material, bevel, tuple(rot))


def _ellipse_ring_x(x: float, ry: float, rz: float, segs: int = 16) -> list[Point]:
    return [(x, math.cos(TAU * i / segs) * ry, math.sin(TAU * i / segs) * rz) for i in range(segs)]


def _circle_ring_z(z: float, r: float, segs: int = 18, cx: float = 0.0, cy: float = 0.0) -> list[Point]:
    return [(cx + math.cos(TAU * i / segs) * r, cy + math.sin(TAU * i / segs) * r, z) for i in range(segs)]


def _star_emblem_x(
    name: str,
    x: float,
    out_sign: float,
    r_outer: float,
    r_inner: float,
    depth: float,
    material: bpy.types.Material,
    points: int = 5,
    cz: float = 0.0,
) -> bpy.types.Object:
    """A crisp extruded star emblem lying on the YZ plane at `x`, protruding along `out_sign * X`."""
    bm = bmesh.new()
    n = points * 2
    front = []
    back = []
    for i in range(n):
        a = math.pi * 0.5 + TAU * i / n
        r = r_outer if i % 2 == 0 else r_inner
        y = math.cos(a) * r
        z = cz + math.sin(a) * r
        back.append(bm.verts.new((x, y, z)))
        front.append(bm.verts.new((x + out_sign * depth, y, z)))
    center_f = bm.verts.new((x + out_sign * (depth + 0.015), 0.0, cz))
    center_b = bm.verts.new((x, 0.0, cz))
    for i in range(n):
        k = (i + 1) % n
        bm.faces.new((back[i], back[k], front[k], front[i]))
        bm.faces.new((front[i], front[k], center_f))
        bm.faces.new((back[k], back[i], center_b))
    return make_mesh_object(name, bm, material)


def _pennant(
    name: str,
    top_a: Point,
    top_b: Point,
    drop: float,
    out_y: float,
    material: bpy.types.Material,
) -> bpy.types.Object:
    """A thin double-sided triangular bunting flag hanging from `top_a`..`top_b`."""
    va, vb = Vector(top_a), Vector(top_b)
    mid = (va + vb) * 0.5 + Vector((0.0, out_y, -drop))
    bm = bmesh.new()
    t = Vector((0.0, 0.012, 0.0))
    f0, f1, f2 = bm.verts.new(va + t), bm.verts.new(vb + t), bm.verts.new(mid + t)
    b0, b1, b2 = bm.verts.new(va - t), bm.verts.new(vb - t), bm.verts.new(mid - t)
    bm.faces.new((f0, f1, f2))
    bm.faces.new((b1, b0, b2))
    bm.faces.new((f0, b0, b1, f1))
    bm.faces.new((f1, b1, b2, f2))
    bm.faces.new((f2, b2, b0, f0))
    return make_mesh_object(name, bm, material)


# ---------------------------------------------------------------------------
# 1. Sweeper beam (origin at pivot = 0.55 m above deck)
# ---------------------------------------------------------------------------


def build_sweeper_beam(pal: Palette) -> Objects:
    """Padded striped sweeper beam (8.6 m long) mounted on a chunky motor pedestal reaching the deck."""
    parts: Objects = []
    deck_z = -SWEEPER_PIVOT_HEIGHT
    half_l = SWEEPER_HALF_LENGTH
    ry = SWEEPER_HALF_WIDTH - 0.005
    rz = SWEEPER_HALF_HEIGHT - 0.005

    # Heavy bolted motor pedestal from deck top (`deck_z`) through pivot up to beacon cap.
    parts.append(make_cylinder("BasePlate", 0.62, 0.56, 0.10, 12, (0.0, 0.0, deck_z + 0.05), pal["DarkRubber"]))
    parts.append(make_cylinder("BaseCollar", 0.52, 0.46, 0.12, 12, (0.0, 0.0, deck_z + 0.16), pal["Yellow"]))
    for i in range(8):
        a = TAU * i / 8
        parts.append(make_cylinder(f"BaseBolt_{i}", 0.042, 0.042, 0.06, 6, (math.cos(a) * 0.53, math.sin(a) * 0.53, deck_z + 0.11), pal["Steel"]))
    parts.append(make_cylinder("MotorDrum", 0.44, 0.44, 0.72, 16, (0.0, 0.0, deck_z + 0.56), pal["Navy"], smooth=True))
    for z_ring in (deck_z + 0.34, deck_z + 0.78):
        parts.append(make_ring_torus(f"DrumRing_{z_ring:.2f}", 0.445, 0.032, 18, 8, (0.0, 0.0, z_ring), pal["Steel"], smooth=True))
    parts.append(make_cylinder("MotorCap", 0.46, 0.34, 0.16, 14, (0.0, 0.0, 0.37), pal["DarkSteel"]))
    parts.append(make_cylinder("BeaconBase", 0.22, 0.20, 0.08, 12, (0.0, 0.0, 0.48), pal["DarkRubber"]))
    parts.append(make_sphere("BeaconDome", (0.18, 0.18, 0.18), (0.0, 0.0, 0.56), pal["GlowAmber"], 2, smooth=True))
    parts.append(make_ring_torus("BeaconCage", 0.21, 0.020, 14, 6, (0.0, 0.0, 0.56), pal["Steel"]))

    # Both padded sweeper arms extending along -X and +X to +-half_l.
    for side in (-1.0, 1.0):
        # Steel mounting yoke & clamp collar gripping the arm.
        parts.append(make_box(f"Clamp_{side}", (0.36, 0.48, 0.40), (side * 0.52, 0.0, 0.0), pal["DarkSteel"], 0.03))
        parts.append(make_cylinder(f"Collar_{side}", 0.29, 0.29, 0.12, 14, (side * 0.72, 0.0, 0.0), pal["Steel"], (0.0, math.radians(90), 0.0)))

        # Segmented pillowed foam pads alternating Yellow and Coral for clear motion readability.
        seg_count = 6
        x_start = 0.78
        x_end = half_l - 0.24
        seg_len = (x_end - x_start) / seg_count
        for i in range(seg_count):
            xa = x_start + i * seg_len
            xb = xa + seg_len
            xm = (xa + xb) * 0.5
            rings = [
                _ellipse_ring_x(side * (xa + 0.015), ry * 0.90, rz * 0.90, 16),
                _ellipse_ring_x(side * (xa + 0.08), ry, rz, 16),
                _ellipse_ring_x(side * xm, ry * 1.02, rz * 1.02, 16),
                _ellipse_ring_x(side * (xb - 0.08), ry, rz, 16),
                _ellipse_ring_x(side * (xb - 0.015), ry * 0.90, rz * 0.90, 16),
            ]
            if side < 0:
                rings.reverse()
            mat = pal["Yellow"] if i % 2 == 0 else pal["Coral"]
            parts.append(make_mesh_object(f"Pad_{side}_{i}", loft_profiles(rings), mat, smooth=True))
            # Dark rubber recessed ring seam between pads.
            if i + 1 < seg_count:
                parts.append(
                    make_ring_torus(
                        f"Seam_{side}_{i}",
                        ry * 0.88,
                        0.035,
                        14,
                        6,
                        (side * xb, 0.0, 0.0),
                        pal["DarkRubber"],
                        (0.0, math.radians(90), 0.0),
                        (rz / ry, 1.0, 1.0),
                    )
                )

        # Rounded cushioned end-cap reaching right to +-half_l (4.30 m).
        cap_rings = [
            _ellipse_ring_x(side * (x_end - 0.01), ry * 0.94, rz * 0.94, 16),
            _ellipse_ring_x(side * (x_end + 0.06), ry * 1.03, rz * 1.03, 16),
            _ellipse_ring_x(side * (half_l - 0.08), ry * 0.82, rz * 0.82, 16),
            _ellipse_ring_x(side * half_l, ry * 0.34, rz * 0.34, 16),
        ]
        if side < 0:
            cap_rings.reverse()
        parts.append(make_mesh_object(f"EndCap_{side}", loft_profiles(cap_rings), pal["White"], smooth=True))
        parts.append(make_sphere(f"EndTip_{side}", (0.045, 0.11, 0.10), (side * (half_l - 0.02), 0.0, 0.0), pal["Crimson"], 1, smooth=True))

    return parts


# ---------------------------------------------------------------------------
# 2. Wall piston ram & side housing
# ---------------------------------------------------------------------------


def build_piston_ram(pal: Palette) -> Objects:
    """Cushioned boxing-bumper ram centered at origin, striking toward `-X` (rotated 180 deg for `-X` wall).

    Hitbox extents: X in [-1.15, +1.15], Y (course Z) in [-0.72, +0.72], Z (up) in [-0.65, +0.65].
    Twin hydraulic chrome rods reach back to +2.35 so they stay anchored inside the side housing.
    """
    hx, hz, hy = PISTON_HALF_SIZE  # Bevy (x, y_up, z_depth) -> Blender (x, z_up, y_depth)
    parts: Objects = []

    # Plump rounded crimson cushioned striking pad at front (-X).
    # Built as a lofted rounded-rectangle profile from x = -hx to x = -0.18.
    def rounded_rect_ring(x: float, ry: float, rz: float, corner: float) -> list[Point]:
        pts: list[Point] = []
        iy, iz = ry - corner, rz - corner
        for sy, sz, a0 in ((1, 1, 0.0), (-1, 1, math.pi * 0.5), (-1, -1, math.pi), (1, -1, math.pi * 1.5)):
            cy, cz = sy * iy, sz * iz
            for k in range(4):
                a = a0 + math.pi * 0.5 * k / 3
                pts.append((x, cy + math.cos(a) * corner, cz + math.sin(a) * corner))
        return pts

    pad_rings = [
        rounded_rect_ring(-hx, hy * 0.78, hz * 0.78, 0.16),
        rounded_rect_ring(-hx + 0.10, hy * 0.96, hz * 0.96, 0.20),
        rounded_rect_ring(-hx + 0.34, hy * 1.00, hz * 1.00, 0.22),
        rounded_rect_ring(-0.24, hy * 0.98, hz * 0.98, 0.20),
        rounded_rect_ring(-0.14, hy * 0.90, hz * 0.90, 0.16),
    ]
    parts.append(make_mesh_object("CushionPad", loft_profiles(pad_rings), pal["Crimson"], smooth=True))

    # Raised white quilting strips + crisp yellow/white star emblem on the striking face.
    parts.append(make_box("PadStripeH", (0.28, hy * 1.98, 0.10), (-0.64, 0.0, 0.0), pal["Yellow"], 0.02))
    parts.append(make_box("PadStripeV", (0.28, 0.10, hz * 1.98), (-0.64, 0.0, 0.0), pal["Yellow"], 0.02))
    parts.append(_star_emblem_x("ImpactStar", -hx - 0.005, -1.0, 0.36, 0.16, 0.04, pal["White"]))
    parts.append(_star_emblem_x("ImpactStarInner", -hx - 0.030, -1.0, 0.22, 0.10, 0.03, pal["Yellow"]))

    # Thick yellow & dark-rubber collar bumper behind the cushion.
    parts.append(make_box("YellowCollar", (0.36, hy * 1.94, hz * 1.92), (0.04, 0.0, 0.0), pal["Yellow"], 0.06))
    parts.append(make_box("RubberCollar", (0.14, hy * 1.98, hz * 1.96), (-0.12, 0.0, 0.0), pal["DarkRubber"], 0.04))

    # Diagonal hazard stripes on top and sides of the collar.
    for sy in (-1.0, 1.0):
        for i in range(3):
            z_off = (i - 1) * 0.34
            parts.append(
                make_box(
                    f"SideChevron_{sy}_{i}",
                    (0.24, 0.04, 0.14),
                    (0.05, sy * (hy - 0.01), z_off),
                    pal["CheckerDark"],
                    0.008,
                    (0.0, math.radians(24), 0.0),
                )
            )

    # Heavy steel backing carriage block (x = 0.22..1.12).
    parts.append(make_box("BackPlate", (0.26, hy * 1.82, hz * 1.80), (0.34, 0.0, 0.0), pal["DarkSteel"], 0.04))
    parts.append(make_box("RamBody", (0.68, hy * 1.56, hz * 1.54), (0.78, 0.0, 0.0), pal["Navy"], 0.05))
    for sy in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            parts.append(
                make_cylinder(
                    f"Bolt_{sy}_{sz}",
                    0.055,
                    0.055,
                    0.08,
                    8,
                    (0.34, sy * (hy * 0.78), sz * (hz * 0.75)),
                    pal["Steel"],
                    (0.0, math.radians(90), 0.0),
                )
            )

    # Twin heavy chrome hydraulic piston rods reaching back into the housing (x = 0.85..2.35).
    for sy in (-1.0, 1.0):
        y = sy * 0.34
        parts.append(
            make_cylinder(
                f"Rod_{sy}",
                0.135,
                0.135,
                1.60,
                14,
                (1.55, y, 0.0),
                pal["Steel"],
                (0.0, math.radians(90), 0.0),
                smooth=True,
            )
        )
        parts.append(
            make_cylinder(
                f"RodFlange_{sy}",
                0.185,
                0.185,
                0.10,
                14,
                (1.12, y, 0.0),
                pal["Gold"],
                (0.0, math.radians(90), 0.0),
            )
        )

    return parts


def build_piston_housing(pal: Palette) -> Objects:
    """Side-mounted pneumatic launcher housing bolted to the deck edge (`x = 0`, `z = 0` = deck top).

    Extends into `+X` (clear of the track) for a `+X` wall; rotated 180 deg around Y in Bevy for `-X`.
    """
    parts: Objects = []

    # Under-deck steel cantilever bracket clutching the bridge edge (z = -0.82..0.0).
    parts.append(make_box("DeckClamp", (2.25, 1.72, 0.24), (1.05, 0.0, -0.14), pal["DarkSteel"], 0.03))
    parts.append(make_box("DeckLip", (0.28, 1.66, 0.62), (0.04, 0.0, -0.44), pal["DarkSteel"], 0.02))
    for sy in (-1.0, 1.0):
        parts.append(_box_strut(f"UnderBrace_{sy}", (0.12, sy * 0.66, -0.74), (1.92, sy * 0.66, -0.14), 0.14, 0.14, pal["Navy"], 0.02))

    # Recessed dark throat frame at the mouth (x = 0.02..0.32) surrounding the ram opening.
    mouth_z0, mouth_z1 = 0.0, 1.44
    mouth_y = 0.86
    parts.append(make_box("MouthTunnelBack", (0.04, mouth_y * 1.94, mouth_z1 - 0.02), (0.30, 0.0, (mouth_z0 + mouth_z1) * 0.5), pal["CheckerDark"]))
    parts.append(make_box("MouthTop", (0.30, mouth_y * 2 + 0.26, 0.18), (0.16, 0.0, mouth_z1 + 0.09), pal["Yellow"], 0.025))
    parts.append(make_box("MouthBot", (0.30, mouth_y * 2 + 0.26, 0.12), (0.16, 0.0, mouth_z0 - 0.04), pal["DarkRubber"], 0.02))
    for sy in (-1.0, 1.0):
        parts.append(make_box(f"MouthSide_{sy}", (0.30, 0.18, mouth_z1 + 0.16), (0.16, sy * (mouth_y + 0.08), (mouth_z0 + mouth_z1) * 0.5), pal["Yellow"], 0.025))
        for k in range(4):
            parts.append(make_box(f"HazardMark_{sy}_{k}", (0.32, 0.05, 0.12), (0.16, sy * (mouth_y + 0.16), 0.22 + k * 0.34), pal["CheckerDark"]))

    # Main arcade pneumatic shell (x = 0.30..2.35).
    parts.append(make_box("MainShell", (2.06, 1.92, 1.62), (1.33, 0.0, 0.78), pal["Navy"], 0.08))
    parts.append(make_box("TopCap", (1.92, 1.76, 0.16), (1.34, 0.0, 1.62), pal["Orange"], 0.04))
    parts.append(make_box("BackCap", (0.24, 1.80, 1.48), (2.36, 0.0, 0.76), pal["DarkSteel"], 0.04))

    # Side detail panels, vents, and brass pressure gauges.
    for sy in (-1.0, 1.0):
        parts.append(make_box(f"SidePanel_{sy}", (1.55, 0.08, 1.12), (1.34, sy * 0.96, 0.78), pal["White"], 0.025))
        parts.append(make_box(f"SideStripe_{sy}", (1.42, 0.10, 0.20), (1.34, sy * 0.97, 0.78), pal["Coral"], 0.015))
        parts.append(make_cylinder(f"GaugeRim_{sy}", 0.18, 0.18, 0.08, 14, (0.86, sy * 1.00, 1.12), pal["Gold"], (math.radians(90), 0.0, 0.0)))
        parts.append(make_cylinder(f"GaugeFace_{sy}", 0.14, 0.14, 0.09, 14, (0.86, sy * 1.01, 1.12), pal["White"], (math.radians(90), 0.0, 0.0)))

    # Twin rear pneumatic pressure cylinders enclosing the ram's rods when retracted (x = 2.35..3.55).
    for sy in (-1.0, 1.0):
        y = sy * 0.34
        parts.append(
            make_cylinder(
                f"RearCanister_{sy}",
                0.24,
                0.24,
                1.20,
                16,
                (2.94, y, 0.65),
                pal["Steel"],
                (0.0, math.radians(90), 0.0),
                smooth=True,
            )
        )
        parts.append(
            make_cylinder(
                f"RearBand_{sy}",
                0.265,
                0.265,
                0.12,
                16,
                (2.85, y, 0.65),
                pal["Yellow"],
                (0.0, math.radians(90), 0.0),
            )
        )
        parts.append(make_sphere(f"RearDome_{sy}", (0.14, 0.23, 0.23), (3.52, y, 0.65), pal["Coral"], 2, smooth=True))

    # Top glowing warning strobe lamp.
    parts.append(make_cylinder("StrobeBase", 0.20, 0.17, 0.10, 12, (0.62, 0.0, 1.72), pal["DarkRubber"]))
    parts.append(make_sphere("StrobeDome", (0.16, 0.16, 0.17), (0.62, 0.0, 1.84), pal["GlowAmber"], 2, smooth=True))
    return parts


# ---------------------------------------------------------------------------
# 3. Pendulum hammer & steel truss gantry frame
# ---------------------------------------------------------------------------


def build_pendulum_hammer(pal: Palette) -> Objects:
    """Oversized game-show mallet hanging along `-Z` from origin pivot `(0, 0, 0)` to `-4.15 m`."""
    arm = PENDULUM_ARM_LENGTH
    bob_r = PENDULUM_BOB_RADIUS
    parts: Objects = []

    # Pivot yoke gripping the overhead gantry shaft.
    parts.append(make_cylinder("PivotHub", 0.28, 0.28, 0.66, 16, (0.0, 0.0, 0.0), pal["DarkSteel"], (math.radians(90), 0.0, 0.0)))
    for sy in (-1.0, 1.0):
        parts.append(make_cylinder(f"PivotCap_{sy}", 0.20, 0.16, 0.08, 12, (0.0, sy * 0.35, 0.0), pal["Gold"], (math.radians(90), 0.0, 0.0)))
        parts.append(make_box(f"YokePlate_{sy}", (0.34, 0.08, 0.56), (0.0, sy * 0.24, -0.22), pal["Navy"], 0.02))

    # Twin-rail open-truss pendulum shaft with yellow safety rungs down to the mallet collar.
    shaft_top = -0.34
    shaft_bot = -arm + bob_r * 0.80
    for sx in (-1.0, 1.0):
        parts.append(make_cylinder(f"ShaftRail_{sx}", 0.055, 0.055, shaft_top - shaft_bot, 10, (sx * 0.14, 0.0, (shaft_top + shaft_bot) * 0.5), pal["Steel"]))
    rungs = 7
    for i in range(rungs):
        z = lerp(shaft_top - 0.15, shaft_bot + 0.20, i / (rungs - 1))
        parts.append(make_box(f"Rung_{i}", (0.32, 0.08, 0.07), (0.0, 0.0, z), pal["Yellow"], 0.015))
        if i + 1 < rungs:
            zn = lerp(shaft_top - 0.15, shaft_bot + 0.20, (i + 1) / (rungs - 1))
            s = 1.0 if i % 2 == 0 else -1.0
            parts.append(_strut(f"Diag_{i}", (-s * 0.13, 0.0, z), (s * 0.13, 0.0, zn), 0.032, pal["DarkSteel"], 6))

    # Reinforced socket collar joining shaft to mallet barrel.
    parts.append(make_cylinder("MalletCollar", 0.30, 0.24, 0.30, 14, (0.0, 0.0, -arm + 0.62), pal["DarkSteel"]))
    parts.append(make_ring_torus("CollarRing", 0.28, 0.038, 16, 8, (0.0, 0.0, -arm + 0.54), pal["Gold"], smooth=True))

    # Oversized barrel-shaped carnival mallet head centered at z = -arm, oriented along X (swing axis).
    # Total X span = [-bob_r, +bob_r] = [-0.72, +0.72], barrel radius = 0.61 -> matches collision sphere r=0.72.
    def mallet_ring(x: float, r: float, segs: int = 20) -> list[Point]:
        return [(x, math.cos(TAU * i / segs) * r, -arm + math.sin(TAU * i / segs) * r) for i in range(segs)]

    barrel_rings = [
        mallet_ring(-0.58, 0.54),
        mallet_ring(-0.42, 0.60),
        mallet_ring(0.0, 0.63),
        mallet_ring(0.42, 0.60),
        mallet_ring(0.58, 0.54),
    ]
    parts.append(make_mesh_object("MalletBarrel", loft_profiles(barrel_rings), pal["Crimson"], smooth=True))

    # Bold center and end metal hoops wrapping the mallet barrel.
    parts.append(
        make_cylinder("CenterBand", 0.648, 0.648, 0.22, 20, (0.0, 0.0, -arm), pal["Navy"], (0.0, math.radians(90), 0.0), smooth=True)
    )
    for sx in (-1.0, 1.0):
        parts.append(
            make_ring_torus(
                f"BrassHoop_{sx}",
                0.575,
                0.048,
                20,
                8,
                (sx * 0.49, 0.0, -arm),
                pal["Gold"],
                (0.0, math.radians(90), 0.0),
                smooth=True,
            )
        )
        # Plump yellow rubber striking cushion caps reaching right to +-bob_r (+-0.72).
        cap_rings = [
            mallet_ring(sx * 0.55, 0.555),
            mallet_ring(sx * 0.63, 0.565),
            mallet_ring(sx * 0.69, 0.49),
            mallet_ring(sx * bob_r, 0.34),
        ]
        if sx < 0:
            cap_rings.reverse()
        parts.append(make_mesh_object(f"StrikePad_{sx}", loft_profiles(cap_rings), pal["Yellow"], smooth=True))
        parts.append(_star_emblem_x(f"MalletStar_{sx}", sx * (bob_r - 0.005), sx, 0.28, 0.12, 0.032, pal["White"], cz=-arm))

    # Bottom brass cap nut where shaft exits through the mallet head.
    parts.append(make_cylinder("BottomNut", 0.15, 0.12, 0.12, 8, (0.0, 0.0, -arm - 0.64), pal["Gold"]))
    return parts


def build_pendulum_frame(pal: Palette) -> Objects:
    """Steel stadium gantry frame holding up a swinging pendulum at `z = 5.20 m`.

    Towers sit at `x = +-4.45` on side outriggers bolted to the `+-3.10 m` bridge edge, staying
    completely clear of the mallet's full `0.92 rad` swing arc (`|x| <= 4.02 m`).
    """
    parts: Objects = []
    tower_x = 4.45
    top_z = PENDULUM_ANCHOR_HEIGHT
    bridge_x = PENDULUM_BRIDGE_HALF_W

    for side in (-1.0, 1.0):
        tx = side * tower_x
        bx = side * bridge_x

        # Cantilever steel outrigger arm gripping the bridge deck side (z = -0.78..0.0).
        parts.append(make_box(f"Outrigger_{side}", (tower_x - bridge_x + 0.55, 0.86, 0.36), (side * (bridge_x + (tower_x - bridge_x) * 0.5), 0.0, -0.22), pal["DarkSteel"], 0.03))
        parts.append(_box_strut(f"OutriggerBrace_{side}", (bx - side * 0.05, 0.0, -0.76), (tx, 0.0, -0.20), 0.22, 0.30, pal["Navy"], 0.02))
        parts.append(make_box(f"TowerFoot_{side}", (0.82, 0.94, 0.34), (tx, 0.0, 0.05), pal["Navy"], 0.04))
        parts.append(make_box(f"TowerBoot_{side}", (0.76, 0.86, 0.14), (tx, 0.0, 0.28), pal["Yellow"], 0.025))

        # Four vertical steel truss chords rising from z = 0.28 to z = top_z + 0.52.
        dx, dy = 0.24, 0.28
        h = top_z + 0.24
        for cx in (-dx, dx):
            for cy in (-dy, dy):
                parts.append(make_cylinder(f"Chord_{side}_{cx}_{cy}", 0.052, 0.052, h, 8, (tx + cx, cy, 0.28 + h * 0.5), pal["White"]))

        # Truss bays with horizontal frames and X-bracing.
        bays = 6
        for i in range(bays):
            z0 = lerp(0.35, top_z + 0.45, i / bays)
            z1 = lerp(0.35, top_z + 0.45, (i + 1) / bays)
            for cy in (-dy, dy):
                parts.append(_strut(f"HorizX_{side}_{i}_{cy}", (tx - dx, cy, z1), (tx + dx, cy, z1), 0.034, pal["Steel"], 6))
                s = 1.0 if i % 2 == 0 else -1.0
                parts.append(_strut(f"BraceF_{side}_{i}_{cy}", (tx - s * dx, cy, z0), (tx + s * dx, cy, z1), 0.030, pal["Coral"], 6))
            for cx in (-dx, dx):
                parts.append(_strut(f"HorizY_{side}_{i}_{cx}", (tx + cx, -dy, z1), (tx + cx, dy, z1), 0.034, pal["Steel"], 6))

        # Top shoulder cap and stadium corner lamp.
        parts.append(make_box(f"ShoulderCap_{side}", (0.72, 0.82, 0.24), (tx, 0.0, top_z + 0.58), pal["Navy"], 0.04))
        parts.append(make_sphere(f"TopLamp_{side}", (0.14, 0.14, 0.14), (tx, 0.0, top_z + 0.80), pal["GlowAmber"], 2, smooth=True))

    # Overhead spanning truss beam connecting the two towers at z = top_z..top_z+0.55.
    beam_len = tower_x * 2.0
    for dz in (0.04, 0.52):
        for cy in (-0.26, 0.26):
            parts.append(make_cylinder(f"TopChord_{dz}_{cy}", 0.056, 0.056, beam_len, 8, (0.0, cy, top_z + dz), pal["White"], (0.0, math.radians(90), 0.0)))
    span_bays = 10
    for i in range(span_bays):
        x0 = lerp(-tower_x + 0.28, tower_x - 0.28, i / span_bays)
        x1 = lerp(-tower_x + 0.28, tower_x - 0.28, (i + 1) / span_bays)
        for cy in (-0.26, 0.26):
            parts.append(_strut(f"SpanV_{i}_{cy}", (x0, cy, top_z + 0.04), (x0, cy, top_z + 0.52), 0.032, pal["Steel"], 6))
            parts.append(_strut(f"SpanD_{i}_{cy}", (x0, cy, top_z + 0.04), (x1, cy, top_z + 0.52), 0.032, pal["Yellow"], 6))

    # Central motorized gearbox & axle at (0, 0, top_z) that the pendulum yoke swings around.
    parts.append(make_box("Gearbox", (0.96, 0.86, 0.72), (0.0, 0.0, top_z + 0.26), pal["Navy"], 0.06))
    parts.append(make_box("GearboxStripe", (1.00, 0.90, 0.14), (0.0, 0.0, top_z + 0.44), pal["Coral"], 0.02))
    parts.append(make_cylinder("AxleShaft", 0.13, 0.13, 0.94, 14, (0.0, 0.0, top_z), pal["Steel"], (math.radians(90), 0.0, 0.0)))
    for sy in (-1.0, 1.0):
        parts.append(make_sphere(f"GearLight_{sy}", (0.11, 0.07, 0.11), (0.0, sy * 0.44, top_z + 0.30), pal["GlowCyan"], 1, smooth=True))

    return parts


# ---------------------------------------------------------------------------
# 4. Inflatable bumper pillar (origin at floor z=0, base r=0.60, h=1.40)
# ---------------------------------------------------------------------------


def build_bumper(pal: Palette) -> Objects:
    """Plump 3-tier inflatable vinyl bumper pillar standing on `z = 0` (`r = 0.60`, `h = 1.40`)."""
    r = BUMPER_BASE_RADIUS
    h = BUMPER_BASE_HEIGHT
    parts: Objects = []

    # Heavy dark rubber anchor foot with chrome bolts.
    parts.append(make_cylinder("Foot", r * 1.05, r * 0.96, 0.14, 18, (0.0, 0.0, 0.07), pal["DarkRubber"]))
    for i in range(8):
        a = TAU * i / 8
        parts.append(make_cylinder(f"FootBolt_{i}", 0.036, 0.036, 0.05, 6, (math.cos(a) * r * 0.94, math.sin(a) * r * 0.94, 0.14), pal["Steel"]))

    # Three stacked pillowed inflatable ribs built as smooth lathed segments.
    tiers = [
        (0.13, 0.50, r * 0.98, pal["Magenta"]),
        (0.49, 0.94, r * 1.02, pal["Coral"]),
        (0.93, 1.32, r * 0.98, pal["Magenta"]),
    ]
    for idx, (z0, z1, peak_r, mat) in enumerate(tiers):
        rings = []
        steps = 7
        for s in range(steps + 1):
            t = s / steps
            z = lerp(z0, z1, t)
            bulge = math.sin(t * math.pi)
            rad = peak_r * (0.84 + 0.18 * bulge)
            rings.append(_circle_ring_z(z, rad, 20))
        parts.append(make_mesh_object(f"VinylTier_{idx}", loft_profiles(rings), mat, smooth=True))

    # Contrasting vertical vinyl seam ribs hugging the middle cushion.
    for i in range(6):
        a = TAU * i / 6
        x, y = math.cos(a) * r * 0.96, math.sin(a) * r * 0.96
        parts.append(make_sphere(f"SidePad_{i}", (0.085, 0.085, 0.16), (x, y, 0.72), pal["White"], 2, smooth=True))

    # Glowing bouncy neon rings cinching the grooves between inflatable cushions.
    parts.append(make_ring_torus("CyanRing", r * 0.92, 0.068, 22, 10, (0.0, 0.0, 0.495), pal["GlowCyan"], smooth=True))
    parts.append(make_ring_torus("YellowRing", r * 0.95, 0.082, 22, 10, (0.0, 0.0, 0.935), pal["GlowYellow"], smooth=True))

    # Domed glossy vinyl cap + little brass inflation valve on top (top at z = h = 1.40).
    cap_rings = [
        _circle_ring_z(1.26, r * 0.88, 20),
        _circle_ring_z(1.33, r * 0.72, 20),
        _circle_ring_z(1.38, r * 0.42, 20),
        _circle_ring_z(h, r * 0.16, 20),
    ]
    parts.append(make_mesh_object("TopDome", loft_profiles(cap_rings), pal["White"], smooth=True))
    parts.append(make_cylinder("Valve", 0.065, 0.055, 0.04, 10, (0.0, 0.0, h - 0.01), pal["Gold"]))
    return parts


# ---------------------------------------------------------------------------
# 5. Checkpoint arch & Grand Finish arch
# ---------------------------------------------------------------------------


def build_checkpoint_arch(pal: Palette) -> Objects:
    """Festive ribbed inflatable stadium gate (`x = +-4.25`), framing the dynamic light bar at `z = 3.85`."""
    parts: Objects = []
    span = 4.25

    for side in (-1.0, 1.0):
        x = side * span
        # Weighted stadium anchor boots.
        parts.append(make_box(f"Base_{side}", (0.92, 0.98, 0.36), (x, 0.0, 0.18), pal["Navy"], 0.05))
        parts.append(make_box(f"BaseTrim_{side}", (0.86, 0.92, 0.14), (x, 0.0, 0.42), pal["Coral"], 0.03))

        # Ribbed inflatable vertical pillar (z = 0.46..3.85).
        ribs = 5
        for i in range(ribs):
            z0 = lerp(0.46, 3.82, i / ribs)
            z1 = lerp(0.46, 3.82, (i + 1) / ribs)
            rings = [
                _circle_ring_z(z0, 0.31, 16, x, 0.0),
                _circle_ring_z(lerp(z0, z1, 0.5), 0.37, 16, x, 0.0),
                _circle_ring_z(z1, 0.31, 16, x, 0.0),
            ]
            mat = pal["White"] if i % 2 == 0 else pal["Cyan"]
            parts.append(make_mesh_object(f"PillarRib_{side}_{i}", loft_profiles(rings), mat, smooth=True))
            if i + 1 < ribs:
                parts.append(make_ring_torus(f"Belt_{side}_{i}", 0.33, 0.035, 16, 6, (x, 0.0, z1), pal["Navy"]))

        # Plump rounded elbow turning into the overhead header.
        parts.append(make_sphere(f"Elbow_{side}", (0.44, 0.44, 0.44), (x, 0.0, 4.18), pal["Coral"], 2, smooth=True))

        # Small festive checkered flag atop each corner elbow.
        parts.append(make_cylinder(f"FlagPole_{side}", 0.030, 0.022, 0.95, 8, (x, 0.0, 4.95), pal["Steel"]))
        parts.append(make_sphere(f"FlagTip_{side}", (0.055, 0.055, 0.055), (x, 0.0, 5.44), pal["Gold"], 1))
        # Fluttering triangular pennant pointing outward along +X/-X.
        bm = bmesh.new()
        p0 = bm.verts.new((x, 0.0, 5.38))
        p1 = bm.verts.new((x, 0.0, 4.96))
        p2 = bm.verts.new((x + side * 0.62, 0.08, 5.18))
        q0 = bm.verts.new((x, -0.025, 5.38))
        q1 = bm.verts.new((x, -0.025, 4.96))
        q2 = bm.verts.new((x + side * 0.62, 0.055, 5.18))
        bm.faces.new((p0, p1, p2))
        bm.faces.new((q1, q0, q2))
        bm.faces.new((p0, q0, q1, p1))
        bm.faces.new((p1, q1, q2, p2))
        bm.faces.new((p2, q2, q0, p0))
        parts.append(make_mesh_object(f"CornerFlag_{side}", bm, pal["Yellow"]))

    # Segmented inflatable overhead arch bar (z = 4.00..4.56), leaving z = 3.85 open for CheckpointBeacon!
    top_segs = 8
    for i in range(top_segs):
        x0 = lerp(-span + 0.20, span - 0.20, i / top_segs)
        x1 = lerp(-span + 0.20, span - 0.20, (i + 1) / top_segs)
        xm = (x0 + x1) * 0.5
        rings = [
            [(x0, math.cos(TAU * k / 16) * 0.34, 4.28 + math.sin(TAU * k / 16) * 0.28) for k in range(16)],
            [(xm, math.cos(TAU * k / 16) * 0.39, 4.28 + math.sin(TAU * k / 16) * 0.33) for k in range(16)],
            [(x1, math.cos(TAU * k / 16) * 0.34, 4.28 + math.sin(TAU * k / 16) * 0.28) for k in range(16)],
        ]
        mat = pal["White"] if i % 2 == 0 else pal["Cyan"]
        parts.append(make_mesh_object(f"HeaderSeg_{i}", loft_profiles(rings), mat, smooth=True))
        if i + 1 < top_segs:
            parts.append(
                make_ring_torus(
                    f"HeaderBelt_{i}",
                    0.35,
                    0.032,
                    16,
                    6,
                    (x1, 0.0, 4.28),
                    pal["Navy"],
                    (0.0, math.radians(90), 0.0),
                    (0.84, 1.0, 1.0),
                )
            )

    # Recessed dark bezel framing the CheckpointBeacon light bar at z = 3.85 (width = 7.8 m).
    parts.append(make_box("BeaconHousingTop", (8.10, 0.38, 0.10), (0.0, 0.0, 4.00), pal["Navy"], 0.02))
    for side in (-1.0, 1.0):
        parts.append(make_box(f"BeaconCap_{side}", (0.20, 0.40, 0.34), (side * 3.96, 0.0, 3.86), pal["Navy"], 0.02))

    # Center stadium crest badge above the header.
    parts.append(make_cylinder("CrestRim", 0.52, 0.52, 0.18, 16, (0.0, 0.0, 4.66), pal["Navy"], (math.radians(90), 0.0, 0.0)))
    parts.append(make_cylinder("CrestFace", 0.42, 0.42, 0.22, 16, (0.0, 0.0, 4.66), pal["Yellow"], (math.radians(90), 0.0, 0.0)))
    parts.append(make_cylinder("CrestCore", 0.24, 0.24, 0.25, 16, (0.0, 0.0, 4.66), pal["Coral"], (math.radians(90), 0.0, 0.0)))

    return parts


def build_finish_arch(pal: Palette) -> Objects:
    """Grand royal-blue, gold & checkered stadium Finish Arch (`x = +-5.15`, height up to `7.3 m`)."""
    parts: Objects = []
    span = 5.15

    for side in (-1.0, 1.0):
        x = side * span
        # Stepped victory pedestal.
        parts.append(make_box(f"Plinth_{side}", (1.30, 1.30, 0.40), (x, 0.0, 0.20), pal["White"], 0.05))
        parts.append(make_box(f"PlinthGold_{side}", (1.10, 1.10, 0.26), (x, 0.0, 0.50), pal["Gold"], 0.04))

        # Fluted royal-blue victory column with golden rings.
        parts.append(make_cylinder(f"Column_{side}", 0.44, 0.40, 4.70, 16, (x, 0.0, 2.95), pal["RoyalBlue"], smooth=True))
        for z_ring in (0.95, 2.15, 3.35, 4.55):
            parts.append(make_ring_torus(f"ColRing_{side}_{z_ring:.2f}", 0.44, 0.065, 18, 8, (x, 0.0, z_ring), pal["Gold"], smooth=True))
        # Coral accent stripes down the sides of the column.
        for z_band in (1.55, 2.75, 3.95):
            parts.append(make_cylinder(f"ColBand_{side}_{z_band:.2f}", 0.455, 0.455, 0.24, 16, (x, 0.0, z_band), pal["Coral"], smooth=True))

        # Ornate capital & tall trophy flagpole with fluttering pennant.
        parts.append(make_box(f"Capital_{side}", (1.18, 1.18, 0.42), (x, 0.0, 5.45), pal["Gold"], 0.05))
        parts.append(make_cylinder(f"FinialPole_{side}", 0.045, 0.032, 1.55, 10, (x, 0.0, 6.40), pal["Gold"]))
        parts.append(make_sphere(f"FinialBall_{side}", (0.14, 0.14, 0.14), (x, 0.0, 7.22), pal["GlowYellow"], 2, smooth=True))

        # Waving swallowtail victory pennant.
        def pennant_surf(u: float, v: float, sx: float = side) -> Vector:
            half_h = 0.26 * (1.0 - 0.85 * u)
            wave = 0.10 * math.sin(u * 6.0) * u
            return Vector((sx * (span + 0.04 + 1.05 * u), wave, 6.82 + lerp(half_h, -half_h, v)))

        parts.append(make_patch(f"TowerPennant_{side}", pennant_surf, (0.0, 1.0), (0.0, 1.0), (8, 2), pal["Coral"], 0.0, 0.02))

        # Twin angled stadium spotlights pointing down at the finish line.
        parts.append(make_cylinder(f"SpotBody_{side}", 0.16, 0.22, 0.34, 12, (x - side * 0.52, 0.0, 4.35), pal["DarkSteel"], (0.0, side * math.radians(52), 0.0)))
        parts.append(make_cylinder(f"SpotLens_{side}", 0.19, 0.19, 0.05, 12, (x - side * 0.66, 0.0, 4.24), pal["GlowWarm"], (0.0, side * math.radians(52), 0.0)))

    # Grand overhead checkered racing gantry header (z = 4.72..5.86).
    parts.append(make_box("HeaderCore", (span * 2.0 - 0.15, 0.72, 1.08), (0.0, 0.0, 5.28), pal["Navy"], 0.04))
    parts.append(make_box("HeaderTopCornice", (span * 2.0 + 0.55, 0.94, 0.20), (0.0, 0.0, 5.88), pal["Gold"], 0.04))
    parts.append(make_box("HeaderBotCornice", (span * 2.0 + 0.20, 0.86, 0.18), (0.0, 0.0, 4.70), pal["Gold"], 0.04))

    # Crisp 2-row checkered racing pattern across front and back faces!
    cols = 14
    tile_w = (span * 2.0 - 0.95) / cols
    for col in range(cols):
        cx = -(span - 0.475) + (col + 0.5) * tile_w
        for row in range(2):
            cz = 5.04 + row * 0.46
            mat = pal["CheckerDark"] if (col + row) % 2 == 0 else pal["White"]
            parts.append(make_box(f"Check_{col}_{row}", (tile_w * 0.98, 0.78, 0.45), (cx, 0.0, cz), mat))

    # Glowing marquee bulbs lining the top and bottom golden cornices (both faces).
    bulb_count = 13
    for i in range(bulb_count):
        bx = lerp(-span + 0.65, span - 0.65, i / (bulb_count - 1))
        for sy in (-1.0, 1.0):
            for bz in (4.70, 5.88):
                parts.append(make_sphere(f"Bulb_{i}_{sy}_{bz:.1f}", (0.075, 0.075, 0.075), (bx, sy * 0.47, bz), pal["GlowWarm"], 1, smooth=True))

    # Giant sculpted 3D Golden Crown centerpiece atop the finish arch!
    crown_z = 6.00
    parts.append(make_cylinder("CrownBase", 1.08, 1.18, 0.34, 14, (0.0, 0.0, crown_z + 0.15), pal["Gold"]))
    parts.append(make_ring_torus("CrownBand", 1.12, 0.065, 18, 8, (0.0, 0.0, crown_z + 0.08), pal["Crimson"], smooth=True))
    # 5 crown spikes fanning out along X/Y.
    for i in range(5):
        a = lerp(-0.85, 0.85, i / 4)
        sx = math.sin(a) * 1.15
        tall = 0.95 if i == 2 else (0.76 if i in (1, 3) else 0.58)
        parts.append(
            make_cylinder(
                f"CrownSpike_{i}",
                0.22,
                0.04,
                tall,
                6,
                (sx, 0.0, crown_z + 0.28 + tall * 0.5),
                pal["Gold"],
                (0.0, a * 0.35, 0.0),
            )
        )
        tip_x = sx + math.sin(a * 0.35) * tall * 0.52
        tip_z = crown_z + 0.28 + tall * math.cos(a * 0.35) + 0.04
        parts.append(make_sphere(f"CrownJewel_{i}", (0.12, 0.12, 0.12), (tip_x, 0.0, tip_z), pal["GlowYellow"] if i == 2 else pal["Coral"], 1, smooth=True))

    # Festive corner bunting pennants draping gently under both ends of the arch.
    bunting_colors = [pal["Coral"], pal["Yellow"], pal["Cyan"], pal["Magenta"]]
    for side in (-1.0, 1.0):
        for k in range(4):
            u0, u1 = k / 4, (k + 1) / 4
            x0 = side * lerp(span - 0.55, span - 2.35, u0)
            x1 = side * lerp(span - 0.55, span - 2.35, u1)
            z0 = 4.60 - 0.32 * math.sin(u0 * math.pi)
            z1 = 4.60 - 0.32 * math.sin(u1 * math.pi)
            parts.append(_pennant(f"Bunting_{side}_{k}", (x0, 0.0, z0), (x1, 0.0, z1), 0.38, 0.0, bunting_colors[k % 4]))

    return parts


# ---------------------------------------------------------------------------
# 6. Backdrop scenery: floating island, hot air balloon, crowd blimp
# ---------------------------------------------------------------------------


def build_floating_island(pal: Palette) -> Objects:
    """Whimsical stylized floating sky island (`z = 0` = grass top), with puffy trees & sky crystal."""
    parts: Objects = []
    rng = random.Random(42)

    # Tapered faceted cliff underside from z = -0.25 down to a craggy point at z = -4.9.
    segs = 11
    levels = [
        (-0.22, 4.10),
        (-0.85, 3.85),
        (-1.75, 2.95),
        (-2.85, 1.85),
        (-3.95, 0.92),
        (-4.85, 0.18),
    ]
    rock_rings = []
    for lvl_idx, (z, base_r) in enumerate(levels):
        ring = []
        for i in range(segs):
            a = TAU * i / segs + (0.12 if lvl_idx % 2 else 0.0)
            jitter = rng.uniform(0.84, 1.15) if lvl_idx < len(levels) - 1 else 1.0
            r = base_r * jitter
            ring.append((math.cos(a) * r, math.sin(a) * r, z + rng.uniform(-0.14, 0.14)))
        rock_rings.append(ring)
    parts.append(make_mesh_object("CliffBody", loft_profiles(rock_rings), pal["Rock"]))

    # Secondary jutting side crags & dangling orbiting pebbles.
    for idx, (loc, rad, mat) in enumerate(
        (
            ((2.1, -1.6, -1.9), (1.15, 0.95, 1.45), pal["RockDark"]),
            ((-2.3, 1.2, -1.6), (1.05, 1.10, 1.30), pal["RockDark"]),
            ((0.3, 2.2, -2.4), (0.90, 0.85, 1.20), pal["Rock"]),
            ((-1.9, -2.4, -3.5), (0.55, 0.48, 0.60), pal["Rock"]),
            ((2.6, 1.7, -3.1), (0.45, 0.50, 0.52), pal["RockDark"]),
        )
    ):
        parts.append(make_sphere(f"Crag_{idx}", rad, loc, mat, 1))

    # Glowing sky crystal embedded underneath the island tip (subtle magical lift cue).
    parts.append(make_cylinder("SkyCrystal", 0.04, 0.46, 1.15, 6, (0.0, 0.0, -5.05), pal["GlowCyan"]))

    # Lush overhanging rounded green turf cap (z = -0.35..+0.32).
    grass_rings = [
        _circle_ring_z(-0.34, 4.18, 14),
        _circle_ring_z(-0.08, 4.38, 14),
        _circle_ring_z(0.18, 4.05, 14),
        _circle_ring_z(0.32, 2.40, 14),
    ]
    parts.append(make_mesh_object("GrassCap", loft_profiles(grass_rings), pal["Grass"]))

    # Stylized puffy sky trees perched on top of the island.
    def add_tree(tag: str, x: float, y: float, scale: float) -> None:
        parts.append(make_cylinder(f"Trunk_{tag}", 0.24 * scale, 0.14 * scale, 1.45 * scale, 8, (x, y, 0.22 + 0.72 * scale), pal["Bark"]))
        for k, (ox, oy, oz, rad, mat) in enumerate(
            (
                (0.0, 0.0, 1.85, 1.05, pal["Grass"]),
                (0.52, 0.30, 1.55, 0.74, pal["GrassLight"]),
                (-0.48, -0.22, 1.62, 0.78, pal["Grass"]),
                (0.08, -0.45, 2.38, 0.72, pal["GrassLight"]),
            )
        ):
            parts.append(make_sphere(f"Foliage_{tag}_{k}", (rad * scale, rad * scale, rad * 0.88 * scale), (x + ox * scale, y + oy * scale, 0.22 + oz * scale), mat, 2))

    add_tree("Big", -1.25, 0.75, 1.15)
    add_tree("Mid", 1.55, -0.60, 0.88)
    add_tree("Small", 0.35, 1.80, 0.68)

    # Mossy surface boulders + a cheerful little stadium pennant pole on the island edge.
    parts.append(make_sphere("BoulderA", (0.72, 0.58, 0.48), (1.35, 1.25, 0.36), pal["Rock"], 1))
    parts.append(make_sphere("BoulderB", (0.44, 0.38, 0.32), (-1.95, -1.35, 0.32), pal["RockDark"], 1))
    parts.append(make_cylinder("IslandPole", 0.06, 0.04, 2.40, 8, (-0.15, -1.85, 1.42), pal["White"]))
    parts.append(make_sphere("IslandBall", (0.11, 0.11, 0.11), (-0.15, -1.85, 2.66), pal["Gold"], 1))
    bm = bmesh.new()
    p0 = bm.verts.new((-0.15, -1.85, 2.58))
    p1 = bm.verts.new((-0.15, -1.85, 2.02))
    p2 = bm.verts.new((0.95, -1.65, 2.34))
    q0 = bm.verts.new((-0.15, -1.89, 2.58))
    q1 = bm.verts.new((-0.15, -1.89, 2.02))
    q2 = bm.verts.new((0.95, -1.69, 2.34))
    bm.faces.new((p0, p1, p2))
    bm.faces.new((q1, q0, q2))
    bm.faces.new((p0, q0, q1, p1))
    bm.faces.new((p1, q1, q2, p2))
    bm.faces.new((p2, q2, q0, p0))
    parts.append(make_mesh_object("IslandFlag", bm, pal["Coral"]))

    return parts


def build_hot_air_balloon(pal: Palette) -> Objects:
    """Festive ribbed hot-air balloon (`z = 0` = basket bottom, height `8.8 m`).

    Uses `TeamColor` on primary gores so Bevy can tint each spawned sky balloon a different colour!
    """
    parts: Objects = []

    # Woven wicker basket (z = 0.0..1.12) with rolled lip and side sandbags.
    parts.append(make_box("Basket", (1.24, 1.24, 1.06), (0.0, 0.0, 0.53), pal["Wicker"], 0.08))
    parts.append(make_box("BasketRim", (1.36, 1.36, 0.14), (0.0, 0.0, 1.06), pal["WickerDark"], 0.04))
    parts.append(make_box("BasketBase", (1.18, 1.18, 0.12), (0.0, 0.0, 0.06), pal["WickerDark"], 0.03))
    for sx in (-1.0, 1.0):
        parts.append(make_sphere(f"Sandbag_{sx}", (0.14, 0.18, 0.22), (sx * 0.72, 0.0, 0.78), pal["Sandbag"], 1))

    # 4 rigging ropes rising to the brass burner frame + warm glowing burner flame.
    for sx in (-1.0, 1.0):
        for sy in (-1.0, 1.0):
            parts.append(_strut(f"Rope_{sx}_{sy}", (sx * 0.56, sy * 0.56, 1.08), (sx * 0.66, sy * 0.66, 2.38), 0.030, pal["Rope"], 6))
    parts.append(make_ring_torus("BurnerRing", 0.44, 0.045, 14, 6, (0.0, 0.0, 2.02), pal["DarkSteel"]))
    parts.append(make_sphere("Flame", (0.28, 0.28, 0.46), (0.0, 0.0, 2.40), pal["GlowFlame"], 2, smooth=True))

    # 12-gore sculpted teardrop envelope (z = 2.32..8.75, max radius 2.95 at z = 5.85).
    profile = [
        (2.32, 0.74),
        (2.78, 1.08),
        (3.48, 1.65),
        (4.35, 2.32),
        (5.25, 2.80),
        (6.05, 2.96),
        (6.85, 2.84),
        (7.55, 2.40),
        (8.15, 1.68),
        (8.56, 0.88),
        (8.76, 0.16),
    ]
    gores = 12
    gore_mats = [pal["TeamColor"], pal["White"], pal["Yellow"]]
    for g in range(gores):
        a0 = TAU * g / gores
        a1 = TAU * (g + 1) / gores
        am = (a0 + a1) * 0.5
        bm = bmesh.new()
        rows = []
        for z, r in profile:
            r_mid = r * 1.045  # Plump inflated pillowing per gore!
            p0 = bm.verts.new((math.cos(a0) * r, math.sin(a0) * r, z))
            pm = bm.verts.new((math.cos(am) * r_mid, math.sin(am) * r_mid, z))
            p1 = bm.verts.new((math.cos(a1) * r, math.sin(a1) * r, z))
            rows.append((p0, pm, p1))
        for r_a, r_b in zip(rows, rows[1:]):
            bm.faces.new((r_a[0], r_a[1], r_b[1], r_b[0]))
            bm.faces.new((r_a[1], r_a[2], r_b[2], r_b[1]))
        parts.append(make_mesh_object(f"Gore_{g}", bm, gore_mats[g % len(gore_mats)], smooth=True))

    # Golden equator trim band, throat skirt, and crown button.
    parts.append(make_ring_torus("EquatorBand", 3.04, 0.085, 24, 8, (0.0, 0.0, 6.05), pal["Gold"], smooth=True))
    parts.append(make_ring_torus("ThroatSkirt", 0.78, 0.070, 16, 8, (0.0, 0.0, 2.34), pal["Navy"], smooth=True))
    parts.append(make_sphere("CrownButton", (0.28, 0.28, 0.14), (0.0, 0.0, 8.76), pal["Gold"], 1, smooth=True))
    return parts


def build_crowd_blimp(pal: Palette) -> Objects:
    """Cheerful sky-stadium blimp (`14 m` long along Blender `Y` = Bevy `-Z`, centered at origin)."""
    parts: Objects = []

    # Streamlined dirigible hull along Y (-6.9..+6.9).
    hull_profile = [
        (-6.90, 0.14),
        (-6.20, 0.92),
        (-5.00, 1.65),
        (-3.40, 2.24),
        (-1.50, 2.54),
        (0.50, 2.62),
        (2.40, 2.48),
        (4.10, 2.08),
        (5.45, 1.46),
        (6.35, 0.76),
        (6.90, 0.14),
    ]
    segs = 22
    hull_rings = [[(math.cos(TAU * i / segs) * r, y, math.sin(TAU * i / segs) * r) for i in range(segs)] for y, r in hull_profile]
    parts.append(make_mesh_object("Hull", loft_profiles(hull_rings), pal["White"], smooth=True))

    # Nose cone (coral) & mooring spire (gold) at +Y front.
    nose_rings = [[(math.cos(TAU * i / segs) * (r + 0.03), y, math.sin(TAU * i / segs) * (r + 0.03)) for i in range(segs)] for y, r in hull_profile[8:]]
    parts.append(make_mesh_object("NoseCone", loft_profiles(nose_rings), pal["Coral"], smooth=True))
    parts.append(make_cylinder("MooringSpire", 0.08, 0.02, 0.75, 8, (0.0, 7.20, 0.0), pal["Gold"], (math.radians(90), 0.0, 0.0)))

    # Bold racing stripe bands wrapping the mid-hull (coral + yellow + cyan).
    for tag, y0, y1, r_pad, mat in (
        ("StripeFront", 1.85, 2.55, 0.05, pal["Coral"]),
        ("StripeMid", -0.85, 1.85, 0.04, pal["Cyan"]),
        ("StripeRear", -1.55, -0.85, 0.05, pal["Yellow"]),
    ):
        band_rings = []
        for t in (0.0, 0.5, 1.0):
            y = lerp(y0, y1, t)
            # Approximate hull radius at y
            r = 2.62 - 0.032 * (y - 0.5) ** 2 + r_pad
            band_rings.append([(math.cos(TAU * i / segs) * r, y, math.sin(TAU * i / segs) * r) for i in range(segs)])
        parts.append(make_mesh_object(tag, loft_profiles(band_rings), mat, smooth=True))

    # Side racing billboard shields on both flanks (so it looks like a festive TV broadcast blimp!).
    for sx in (-1.0, 1.0):
        parts.append(make_box(f"BoardRim_{sx}", (0.12, 3.60, 1.15), (sx * 2.62, 0.45, 0.0), pal["Gold"], 0.03))
        parts.append(make_box(f"BoardFace_{sx}", (0.16, 3.25, 0.86), (sx * 2.64, 0.45, 0.0), pal["Navy"], 0.02))
        parts.append(make_box(f"BoardGlow_{sx}", (0.18, 2.80, 0.24), (sx * 2.65, 0.45, 0.0), pal["GlowYellow"]))

    # 4 cruciform tail fins at the stern (-Y).
    for idx, angle in enumerate((0.0, math.pi * 0.5, math.pi, math.pi * 1.5)):
        bm = bmesh.new()
        fin_pts = [(-3.6, 1.2), (-6.3, 2.75), (-6.8, 2.35), (-6.1, 0.65)]
        c, s = math.cos(angle), math.sin(angle)
        nx, nz = -s * 0.09, c * 0.09
        side_a = [bm.verts.new((c * r + nx, y, s * r + nz)) for y, r in fin_pts]
        side_b = [bm.verts.new((c * r - nx, y, s * r - nz)) for y, r in fin_pts]
        bm.faces.new(side_a)
        bm.faces.new(list(reversed(side_b)))
        for k in range(len(fin_pts)):
            kn = (k + 1) % len(fin_pts)
            bm.faces.new((side_a[k], side_a[kn], side_b[kn], side_b[k]))
        mat = pal["Coral"] if idx % 2 == 0 else pal["Yellow"]
        parts.append(make_mesh_object(f"TailFin_{idx}", bm, mat))

    # Hanging observation gondola with warm glowing panoramic windows.
    parts.append(make_box("GondolaBody", (1.28, 3.85, 1.05), (0.0, 0.35, -2.92), pal["Navy"], 0.14))
    parts.append(make_box("GondolaKeel", (1.00, 3.20, 0.24), (0.0, 0.35, -3.46), pal["Coral"], 0.06))
    parts.append(make_box("GondolaWindows", (1.36, 3.15, 0.44), (0.0, 0.45, -2.86), pal["GlowWarm"], 0.04))
    for sy in (-1.0, 1.0):
        parts.append(make_box(f"GondolaStrut_{sy}", (0.86, 0.28, 0.68), (0.0, 0.35 + sy * 1.15, -2.35), pal["DarkSteel"], 0.03))

    # Twin side engine pods & propellers.
    for sx in (-1.0, 1.0):
        parts.append(_strut(f"EngStrut_{sx}", (sx * 0.56, -0.35, -2.90), (sx * 1.18, -0.35, -2.85), 0.08, pal["Steel"], 8))
        parts.append(make_cylinder(f"EngPod_{sx}", 0.24, 0.18, 0.95, 12, (sx * 1.24, -0.35, -2.85), pal["DarkSteel"], (math.radians(90), 0.0, 0.0)))
        parts.append(make_sphere(f"PropHub_{sx}", (0.10, 0.14, 0.10), (sx * 1.24, -0.88, -2.85), pal["Gold"], 1))
        for k in range(3):
            a = TAU * k / 3
            parts.append(
                make_box(
                    f"PropBlade_{sx}_{k}",
                    (0.10, 0.03, 0.48),
                    (sx * 1.24 + math.cos(a) * 0.24, -0.89, -2.85 + math.sin(a) * 0.24),
                    pal["Yellow"],
                    0.008,
                    (0.0, a + math.pi * 0.5, 0.0),
                )
            )

    return parts


# ---------------------------------------------------------------------------
# Export & studio preview
# ---------------------------------------------------------------------------

BUILDERS = [
    ("sweeper_beam", build_sweeper_beam),
    ("piston_ram", build_piston_ram),
    ("piston_housing", build_piston_housing),
    ("pendulum_hammer", build_pendulum_hammer),
    ("pendulum_frame", build_pendulum_frame),
    ("bumper", build_bumper),
    ("checkpoint_arch", build_checkpoint_arch),
    ("finish_arch", build_finish_arch),
    ("floating_island", build_floating_island),
    ("hot_air_balloon", build_hot_air_balloon),
    ("crowd_blimp", build_crowd_blimp),
]


def export_obstacle_course(out_dir: Path = OBSTACLE_DIR) -> None:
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


def render_obstacle_course_preview(preview_path: Path) -> None:
    """Render all obstacle course models staged together in a studio lineup."""
    clear_scene()
    pal = build_palette()
    # Studio lights are on +Y looking toward -Y, so rotate props by pi to face the camera.
    back = math.pi
    _place(build_finish_arch(pal), (0.0, -5.6, 0.0), (0.0, 0.0, back), scale=0.58)
    _place(build_checkpoint_arch(pal), (-6.8, -3.2, 0.0), (0.0, 0.0, back - 0.28), scale=0.54)
    _place(build_pendulum_frame(pal), (6.6, -3.2, 0.0), (0.0, 0.0, back + 0.25), scale=0.54)
    _place(build_pendulum_hammer(pal), (6.6, -3.2, PENDULUM_ANCHOR_HEIGHT * 0.54), (0.0, 0.38, back + 0.25), scale=0.54)

    # Foreground hazards: sweeper, piston + housing (aligned along housing axis), bumper.
    _place(build_sweeper_beam(pal), (-1.2, 1.3, SWEEPER_PIVOT_HEIGHT * 0.54), (0.0, 0.0, 0.26), scale=0.54)
    p_rot = back + 0.32
    p_scale = 0.62
    p_origin = Vector((3.2, 1.5, 0.55))
    _place(build_piston_housing(pal), tuple(p_origin), (0.0, 0.0, p_rot), scale=p_scale)
    ram_offset = Vector((-1.05 * p_scale, 0.0, 0.65 * p_scale))
    ram_offset.rotate(Euler((0.0, 0.0, p_rot), "XYZ"))
    _place(build_piston_ram(pal), tuple(p_origin + ram_offset), (0.0, 0.0, p_rot), scale=p_scale)
    _place(build_bumper(pal), (-4.6, 1.9, 0.0), (0.0, 0.0, 0.0), scale=0.92)

    # Sky backdrop models framed cleanly above without overlapping the finish crown.
    _place(build_hot_air_balloon(pal), (-7.2, -5.8, 3.0), (0.0, 0.0, 0.3), scale=0.40)
    _place(build_crowd_blimp(pal), (6.5, -5.5, 5.4), (0.0, 0.0, math.radians(-62)), scale=0.30)
    _place(build_floating_island(pal), (-2.6, -6.5, 6.2), (0.0, 0.0, 0.6), scale=0.32)

    _render_studio(preview_path, (0.0, 17.5, 5.4), (0.0, -2.0, 2.5))
