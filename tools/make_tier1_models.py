#!/usr/bin/env python3
"""Stylized low-poly PBR Blender `.glb` builders for Tier 1 Smocka minigames:
  - Racing (`assets/minigames/racing/`): `car.glb`, `tree.glb`, `grandstand.glb`, `tire_stack.glb`
  - Sumo (`assets/minigames/sumo/`): `wrestler_body.glb`, `wrestler_leg.glb`, `wrestler_arm.glb`
  - 3D Shooter (`assets/minigames/shooter3d/`): `paint_gun.glb`

Called from `tools/make_models.py` (`--game racing|sumo|shooter3d|all --tier1-preview <path>`).
Blender coordinates with `export_yup=True`:
  - Blender `+X` = Bevy `+X`
  - Blender `+Y` = Bevy `-Z`
  - Blender `+Z` = Bevy `+Y` (up)
Any material named `TeamColor` is automatically tinted by `GltfModelsPlugin` at runtime.
"""

from __future__ import annotations

import math
from pathlib import Path

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

REPO_ROOT = Path(__file__).resolve().parent.parent
RACING_DIR = REPO_ROOT / "assets" / "minigames" / "racing"
SUMO_DIR = REPO_ROOT / "assets" / "minigames" / "sumo"
SHOOTER3D_DIR = REPO_ROOT / "assets" / "minigames" / "shooter3d"


# ---------------------------------------------------------------------------
# Shared material & BMesh helpers
# ---------------------------------------------------------------------------


def clear_scene() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)


def make_material(
    name: str,
    rgba: tuple[float, float, float, float],
    metallic: float = 0.0,
    roughness: float = 0.6,
    emission: tuple[float, float, float, float] | None = None,
    emission_strength: float = 0.0,
) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is None:
        bsdf = mat.node_tree.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    if emission is not None and "Emission Color" in bsdf.inputs:
        bsdf.inputs["Emission Color"].default_value = emission
        bsdf.inputs["Emission Strength"].default_value = emission_strength
    return mat


def build_palette() -> dict[str, bpy.types.Material]:
    return {
        "TeamColor": make_material("TeamColor", (0.20, 0.52, 0.92, 1.0), 0.16, 0.36),
        "Steel": make_material("Steel", (0.76, 0.80, 0.86, 1.0), 0.88, 0.26),
        "LightMetal": make_material("LightMetal", (0.64, 0.68, 0.74, 1.0), 0.75, 0.32),
        "Metal": make_material("Metal", (0.24, 0.27, 0.32, 1.0), 0.72, 0.38),
        "DarkSteel": make_material("DarkSteel", (0.14, 0.16, 0.20, 1.0), 0.68, 0.44),
        "Rubber": make_material("Rubber", (0.09, 0.09, 0.11, 1.0), 0.0, 0.88),
        "Tire": make_material("Tire", (0.11, 0.11, 0.13, 1.0), 0.0, 0.90),
        "Stripe": make_material("Stripe", (0.96, 0.96, 0.98, 1.0), 0.05, 0.34),
        "Glass": make_material("Glass", (0.04, 0.07, 0.13, 1.0), 0.62, 0.16),
        "Gold": make_material("Gold", (0.90, 0.70, 0.24, 1.0), 0.88, 0.24),
        "Headlight": make_material(
            "Headlight",
            (1.0, 0.96, 0.78, 1.0),
            0.0,
            0.18,
            emission=(1.0, 0.95, 0.70, 1.0),
            emission_strength=2.5,
        ),
        "Taillight": make_material(
            "Taillight",
            (1.0, 0.18, 0.15, 1.0),
            0.0,
            0.22,
            emission=(1.0, 0.16, 0.12, 1.0),
            emission_strength=3.2,
        ),
        "PaintWindow": make_material(
            "PaintWindow",
            (0.92, 0.96, 1.0, 1.0),
            0.10,
            0.10,
            emission=(0.82, 0.90, 1.0, 1.0),
            emission_strength=0.35,
        ),
        "Wood": make_material("Wood", (0.40, 0.24, 0.13, 1.0), 0.0, 0.82),
        "FoliageDark": make_material("FoliageDark", (0.13, 0.38, 0.18, 1.0), 0.0, 0.88),
        "FoliageMid": make_material("FoliageMid", (0.18, 0.50, 0.22, 1.0), 0.0, 0.85),
        "FoliageLight": make_material("FoliageLight", (0.25, 0.60, 0.26, 1.0), 0.0, 0.82),
        "Concrete": make_material("Concrete", (0.68, 0.70, 0.74, 1.0), 0.0, 0.86),
        "StandRoof": make_material("StandRoof", (0.84, 0.22, 0.20, 1.0), 0.08, 0.56),
        "StandTrim": make_material("StandTrim", (0.94, 0.94, 0.96, 1.0), 0.1, 0.45),
        "TireRed": make_material("TireRed", (0.82, 0.20, 0.18, 1.0), 0.0, 0.82),
        "TireWhite": make_material("TireWhite", (0.92, 0.92, 0.94, 1.0), 0.0, 0.80),
        "Skin": make_material("Skin", (0.94, 0.75, 0.62, 1.0), 0.0, 0.62),
        "Hair": make_material("Hair", (0.09, 0.09, 0.12, 1.0), 0.05, 0.44),
    }


def make_mesh_object(
    name: str,
    bm: bmesh.types.BMesh,
    material: bpy.types.Material,
    smooth: bool = False,
) -> bpy.types.Object:
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    for f in bm.faces:
        f.smooth = smooth
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(material)
    bpy.context.collection.objects.link(obj)
    return obj


def loft_profiles(
    rings: list[list[tuple[float, float, float]]],
    cap_start: bool = True,
    cap_end: bool = True,
) -> bmesh.types.BMesh:
    bm = bmesh.new()
    bm_rings = [[bm.verts.new(p) for p in ring] for ring in rings]
    n = len(bm_rings[0])
    for r0, r1 in zip(bm_rings, bm_rings[1:]):
        for i in range(n):
            j = (i + 1) % n
            bm.faces.new((r0[i], r0[j], r1[j], r1[i]))
    if cap_start:
        bm.faces.new(list(reversed(bm_rings[0])))
    if cap_end:
        bm.faces.new(bm_rings[-1])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return bm


def make_box(
    name: str,
    size: tuple[float, float, float],
    loc: tuple[float, float, float],
    material: bpy.types.Material,
    bevel: float = 0.0,
    rot: tuple[float, float, float] = (0.0, 0.0, 0.0),
) -> bpy.types.Object:
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    bmesh.ops.scale(bm, vec=Vector(size), verts=bm.verts)
    if bevel > 0.0:
        bmesh.ops.bevel(
            bm,
            geom=list(bm.edges),
            offset=bevel,
            segments=1,
            affect="EDGES",
            clamp_overlap=True,
        )
    xform = Matrix.Translation(Vector(loc)) @ Euler(rot, "XYZ").to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=xform, verts=bm.verts)
    return make_mesh_object(name, bm, material, smooth=False)


def make_cylinder(
    name: str,
    radius0: float,
    radius1: float,
    length: float,
    segs: int,
    loc: tuple[float, float, float],
    material: bpy.types.Material,
    rot: tuple[float, float, float] = (0.0, 0.0, 0.0),
    smooth: bool = False,
) -> bpy.types.Object:
    bm = bmesh.new()
    bmesh.ops.create_cone(
        bm,
        cap_ends=True,
        cap_tris=False,
        segments=segs,
        radius1=radius0,
        radius2=radius1,
        depth=length,
    )
    xform = Matrix.Translation(Vector(loc)) @ Euler(rot, "XYZ").to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=xform, verts=bm.verts)
    return make_mesh_object(name, bm, material, smooth=smooth)


def make_sphere(
    name: str,
    radius: tuple[float, float, float],
    loc: tuple[float, float, float],
    material: bpy.types.Material,
    subdivisions: int = 2,
    smooth: bool = False,
) -> bpy.types.Object:
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=subdivisions, radius=1.0)
    bmesh.ops.scale(bm, vec=Vector(radius), verts=bm.verts)
    bmesh.ops.translate(bm, vec=Vector(loc), verts=bm.verts)
    return make_mesh_object(name, bm, material, smooth=smooth)


def make_ring_torus(
    name: str,
    major_r: float,
    minor_r: float,
    major_segs: int,
    minor_segs: int,
    loc: tuple[float, float, float],
    material: bpy.types.Material,
    rot: tuple[float, float, float] = (0.0, 0.0, 0.0),
    scale: tuple[float, float, float] = (1.0, 1.0, 1.0),
    smooth: bool = False,
) -> bpy.types.Object:
    bm = bmesh.new()
    rings = []
    for i in range(major_segs):
        a = 2.0 * math.pi * i / major_segs
        ca, sa = math.cos(a), math.sin(a)
        ring = []
        for j in range(minor_segs):
            b = 2.0 * math.pi * j / minor_segs
            r = major_r + minor_r * math.cos(b)
            z = minor_r * math.sin(b)
            ring.append(bm.verts.new((r * ca * scale[0], r * sa * scale[1], z * scale[2])))
        rings.append(ring)
    for i in range(major_segs):
        r0 = rings[i]
        r1 = rings[(i + 1) % major_segs]
        for j in range(minor_segs):
            jn = (j + 1) % minor_segs
            bm.faces.new((r0[j], r1[j], r1[jn], r0[jn]))
    xform = Matrix.Translation(Vector(loc)) @ Euler(rot, "XYZ").to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=xform, verts=bm.verts)
    return make_mesh_object(name, bm, material, smooth=smooth)


def make_hollow_tire(
    name: str,
    outer_r: float,
    inner_r: float,
    height: float,
    segs: int,
    loc: tuple[float, float, float],
    material: bpy.types.Material,
) -> bpy.types.Object:
    bm = bmesh.new()
    h0, h1 = -height * 0.5, height * 0.5
    chamf = height * 0.14
    profile = [
        (inner_r, h0),
        (outer_r - chamf * 0.6, h0),
        (outer_r, h0 + chamf),
        (outer_r, h1 - chamf),
        (outer_r - chamf * 0.6, h1),
        (inner_r, h1),
    ]
    rings = []
    for i in range(segs):
        a = 2.0 * math.pi * i / segs
        ca, sa = math.cos(a), math.sin(a)
        rings.append([bm.verts.new((r * ca, r * sa, z)) for (r, z) in profile])
    m = len(profile)
    for i in range(segs):
        r0 = rings[i]
        r1 = rings[(i + 1) % segs]
        for j in range(m):
            jn = (j + 1) % m
            bm.faces.new((r0[j], r0[jn], r1[jn], r1[j]))
    bmesh.ops.translate(bm, vec=Vector(loc), verts=bm.verts)
    return make_mesh_object(name, bm, material, smooth=False)


def _oct_ring(rx: float, ry: float, z: float, cy: float = 0.0, cx: float = 0.0) -> list[tuple[float, float, float]]:
    c = 0.72
    return [
        (cx + rx, cy, z),
        (cx + rx * c, cy + ry * c, z),
        (cx, cy + ry, z),
        (cx - rx * c, cy + ry * c, z),
        (cx - rx, cy, z),
        (cx - rx * c, cy - ry * c, z),
        (cx, cy - ry, z),
        (cx + rx * c, cy - ry * c, z),
    ]


# ---------------------------------------------------------------------------
# RACING models (forward = Blender +X, up = Blender +Z)
# ---------------------------------------------------------------------------


def build_car(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Chunky stylized arcade GT/formula racer (fits x in [-0.40, 0.44], z in [0, 0.36])."""
    parts: list[bpy.types.Object] = []

    # Underbody floor, front splitter & rear diffuser.
    parts.append(make_box("ChassisFloor", (0.76, 0.42, 0.045), (0.01, 0.0, 0.072), pal["DarkSteel"], bevel=0.008))
    parts.append(make_box("FrontSplitter", (0.14, 0.44, 0.020), (0.37, 0.0, 0.056), pal["DarkSteel"], bevel=0.005))
    parts.append(make_box("RearDiffuser", (0.10, 0.38, 0.055), (-0.35, 0.0, 0.088), pal["DarkSteel"], bevel=0.006))

    # Sculpted sloped main body shell (TeamColor).
    body_sections = [
        # (x, half_w, z_bot, z_top)
        (-0.37, 0.195, 0.082, 0.215),
        (-0.18, 0.215, 0.078, 0.228),
        (0.06, 0.212, 0.078, 0.212),
        (0.26, 0.180, 0.074, 0.165),
        (0.42, 0.132, 0.068, 0.128),
    ]
    rings = []
    for x, hw, zb, zt in body_sections:
        ch = 0.022
        rings.append([
            (x, -hw, zb + ch),
            (x, -hw + ch, zb),
            (x, hw - ch, zb),
            (x, hw, zb + ch),
            (x, hw - ch, zt),
            (x, -hw + ch, zt),
        ])
    parts.append(make_mesh_object("BodyHull", loft_profiles(rings), pal["TeamColor"]))

    # Flared sidepod intakes.
    for side in (-1.0, 1.0):
        parts.append(make_box(f"Sidepod_{side}", (0.30, 0.055, 0.095), (-0.02, side * 0.218, 0.132), pal["TeamColor"], bevel=0.012))
        parts.append(make_box(f"SideIntake_{side}", (0.045, 0.046, 0.068), (0.125, side * 0.218, 0.132), pal["DarkSteel"], bevel=0.005))

    # Crisp white center racing stripe following the hood & deck.
    parts.append(make_box("HoodStripe", (0.28, 0.086, 0.014), (0.25, 0.0, 0.168), pal["Stripe"], rot=(0.0, 0.20, 0.0)))
    parts.append(make_box("DeckStripe", (0.36, 0.086, 0.014), (-0.18, 0.0, 0.226), pal["Stripe"]))

    # Teardrop cockpit canopy (dark glossy glass) + roll hoop.
    canopy_sections = [
        (-0.24, 0.095, 0.215, 0.265),
        (-0.08, 0.140, 0.212, 0.322),
        (0.06, 0.132, 0.202, 0.296),
        (0.18, 0.088, 0.182, 0.210),
    ]
    c_rings = []
    for x, hw, zb, zt in canopy_sections:
        c_rings.append([
            (x, -hw, zb),
            (x, hw, zb),
            (x, hw * 0.72, zt),
            (x, -hw * 0.72, zt),
        ])
    parts.append(make_mesh_object("Canopy", loft_profiles(c_rings), pal["Glass"]))
    parts.append(make_box("RoofScoop", (0.11, 0.055, 0.036), (-0.12, 0.0, 0.312), pal["TeamColor"], bevel=0.008))

    # Elevated rear wing on twin struts + side endplates.
    parts.append(make_box("RearWing", (0.125, 0.455, 0.026), (-0.345, 0.0, 0.322), pal["TeamColor"], bevel=0.005, rot=(0.0, -0.14, 0.0)))
    for side in (-1.0, 1.0):
        parts.append(make_box(f"WingStrut_{side}", (0.068, 0.024, 0.12), (-0.335, side * 0.125, 0.262), pal["DarkSteel"], bevel=0.004))
        parts.append(make_box(f"WingEndplate_{side}", (0.155, 0.018, 0.095), (-0.345, side * 0.232, 0.318), pal["DarkSteel"], bevel=0.004))

    # Twin chrome exhaust pipes at the rear (-X).
    for side in (-1.0, 1.0):
        parts.append(
            make_cylinder(
                f"Exhaust_{side}",
                0.020,
                0.024,
                0.08,
                10,
                (-0.39, side * 0.075, 0.092),
                pal["Steel"],
                rot=(0.0, math.pi * 0.5, 0.0),
            )
        )

    # Headlights (+X) and taillights (-X).
    for side in (-1.0, 1.0):
        parts.append(make_box(f"Headlight_{side}", (0.032, 0.082, 0.042), (0.415, side * 0.098, 0.118), pal["Headlight"], bevel=0.006))
        parts.append(make_box(f"Taillight_{side}", (0.030, 0.096, 0.036), (-0.375, side * 0.132, 0.168), pal["Taillight"], bevel=0.005))

    # Four chunky racing wheels with recessed metallic 5-spoke-look hubs touching z = 0.0.
    for wx, wy, wr, ww in (
        (0.22, -0.215, 0.095, 0.095),
        (0.22, 0.215, 0.095, 0.095),
        (-0.215, -0.225, 0.102, 0.112),
        (-0.215, 0.225, 0.102, 0.112),
    ):
        parts.append(
            make_cylinder(
                f"Tire_{wx:.2f}_{wy:.2f}",
                wr,
                wr,
                ww,
                14,
                (wx, wy, wr),
                pal["Tire"],
                rot=(math.pi * 0.5, 0.0, 0.0),
            )
        )
        parts.append(
            make_cylinder(
                f"Rim_{wx:.2f}_{wy:.2f}",
                wr * 0.56,
                wr * 0.56,
                ww + 0.012,
                10,
                (wx, wy, wr),
                pal["Steel"],
                rot=(math.pi * 0.5, 0.0, 0.0),
            )
        )
        parts.append(
            make_cylinder(
                f"HubCap_{wx:.2f}_{wy:.2f}",
                wr * 0.22,
                wr * 0.22,
                ww + 0.022,
                8,
                (wx, wy, wr),
                pal["DarkSteel"],
                rot=(math.pi * 0.5, 0.0, 0.0),
            )
        )
    return parts


def build_tree(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Three-tier stylized low-poly pine tree (base at z = 0.0, height ~1.88)."""
    parts = [
        make_cylinder("Trunk", 0.135, 0.095, 0.62, 8, (0.0, 0.0, 0.31), pal["Wood"]),
        make_cylinder("FoliageLow", 0.58, 0.12, 0.78, 9, (0.0, 0.0, 0.84), pal["FoliageDark"]),
        make_cylinder("FoliageMid", 0.46, 0.08, 0.72, 9, (0.0, 0.0, 1.24), pal["FoliageMid"], rot=(0.0, 0.0, 0.35)),
        make_cylinder("FoliageTop", 0.32, 0.0, 0.64, 9, (0.0, 0.0, 1.58), pal["FoliageLight"], rot=(0.0, 0.0, 0.7)),
    ]
    return parts


def build_grandstand(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Trackside spectator grandstand (3.7 m wide, facing track along Blender -Y = Bevy +Z)."""
    parts: list[bpy.types.Object] = []
    parts.append(make_box("BasePlinth", (3.65, 1.48, 0.20), (0.0, 0.0, 0.10), pal["Concrete"], bevel=0.02))
    # Four stepped seating tiers rising toward the back (+Y).
    for tier in range(4):
        z = 0.26 + tier * 0.21
        y = -0.50 + tier * 0.32
        parts.append(make_box(f"Step_{tier}", (3.55, 0.34, z), (0.0, y, z * 0.5 + 0.10), pal["Concrete"], bevel=0.015))
        parts.append(make_box(f"Bench_{tier}", (3.48, 0.18, 0.055), (0.0, y - 0.04, z + 0.12), pal["Wood"], bevel=0.01))
    # Back & side walls.
    parts.append(make_box("BackWall", (3.62, 0.12, 1.45), (0.0, 0.68, 0.80), pal["Concrete"], bevel=0.02))
    for side in (-1.0, 1.0):
        parts.append(make_box(f"SideWall_{side}", (0.12, 1.44, 0.92), (side * 1.76, 0.0, 0.56), pal["Concrete"], bevel=0.02))
        parts.append(make_box(f"FrontPillar_{side}", (0.09, 0.09, 1.38), (side * 1.74, -0.62, 0.80), pal["DarkSteel"], bevel=0.01))
        parts.append(make_box(f"RearPillar_{side}", (0.10, 0.10, 1.46), (side * 1.74, 0.64, 0.84), pal["DarkSteel"], bevel=0.01))
    # Sloped red awning roof with crisp white fascia trim.
    parts.append(make_box("Roof", (3.92, 1.74, 0.12), (0.0, 0.02, 1.64), pal["StandRoof"], bevel=0.02, rot=(-0.10, 0.0, 0.0)))
    parts.append(make_box("RoofTrim", (3.96, 0.10, 0.14), (0.0, -0.84, 1.56), pal["StandTrim"], bevel=0.015))
    return parts


def build_tire_stack(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Twin stacked red/white ribbed racing tire barrier (base z = 0.0, top z = 0.34)."""
    return [
        make_hollow_tire("TireLow", 0.205, 0.105, 0.165, 14, (0.0, 0.0, 0.0825), pal["TireRed"]),
        make_hollow_tire("TireHigh", 0.205, 0.105, 0.165, 14, (0.0, 0.0, 0.2475), pal["TireWhite"]),
    ]


# ---------------------------------------------------------------------------
# SUMO models (forward = Blender +X, up = Blender +Z)
# ---------------------------------------------------------------------------


def build_wrestler_body(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Chunky stylized sumo wrestler (*rikishi*) torso, mawashi, sagari, head and topknot."""
    parts: list[bpy.types.Object] = []

    # Broad, sturdy belly & chest torso (wider side-to-side along Y).
    torso_rings = [
        _oct_ring(0.32, 0.36, 0.24),
        _oct_ring(0.44, 0.48, 0.42),
        _oct_ring(0.46, 0.50, 0.60),
        _oct_ring(0.39, 0.44, 0.78),
        _oct_ring(0.24, 0.28, 0.88),
    ]
    parts.append(make_mesh_object("Torso", loft_profiles(torso_rings), pal["Skin"], smooth=False))

    # Player-coloured mawashi belt wrap around waist + thick back musubi knot (-X).
    parts.append(
        make_ring_torus(
            "MawashiBelt",
            0.445,
            0.102,
            22,
            10,
            (0.0, 0.0, 0.44),
            pal["TeamColor"],
            scale=(0.98, 1.06, 1.05),
        )
    )
    parts.append(make_box("MusubiKnot", (0.19, 0.36, 0.22), (-0.46, 0.0, 0.46), pal["TeamColor"], bevel=0.025))
    parts.append(make_box("MusubiBand", (0.21, 0.11, 0.24), (-0.47, 0.0, 0.46), pal["Gold"], bevel=0.012))

    # Five front sagari apron cords hanging over the front belly (+X).
    for i, dy in enumerate((-0.16, -0.08, 0.0, 0.08, 0.16)):
        length = 0.25 if i == 2 else 0.23
        parts.append(make_box(f"Sagari_{i}", (0.068, 0.052, length), (0.44, dy, 0.32), pal["TeamColor"], bevel=0.012))
        parts.append(make_box(f"SagariTip_{i}", (0.072, 0.054, 0.036), (0.442, dy, 0.21), pal["Gold"], bevel=0.006))

    # Expressive round head + dark oiled hair cap + headband + chonmage topknot.
    parts.append(make_sphere("Head", (0.235, 0.245, 0.235), (0.04, 0.0, 1.00), pal["Skin"], subdivisions=2))
    parts.append(make_sphere("HairCap", (0.245, 0.248, 0.215), (-0.02, 0.0, 1.06), pal["Hair"], subdivisions=2))
    parts.append(
        make_ring_torus(
            "Hachimaki",
            0.232,
            0.032,
            18,
            8,
            (0.035, 0.0, 1.075),
            pal["TeamColor"],
        )
    )
    parts.append(make_cylinder("TopknotStem", 0.068, 0.058, 0.14, 10, (0.0, 0.0, 1.24), pal["Hair"], rot=(0.0, 0.20, 0.0)))
    parts.append(make_sphere("TopknotTie", (0.072, 0.072, 0.032), (0.01, 0.0, 1.26), pal["Gold"], subdivisions=1))
    parts.append(make_sphere("TopknotBun", (0.125, 0.088, 0.068), (0.055, 0.0, 1.31), pal["Hair"], subdivisions=2))

    # Fierce eyes, angled brows, and rosy cheeks facing +X.
    for side in (-1.0, 1.0):
        parts.append(make_sphere(f"Eye_{side}", (0.032, 0.032, 0.032), (0.258, side * 0.084, 1.00), pal["Hair"], subdivisions=1))
        parts.append(
            make_box(
                f"Brow_{side}",
                (0.028, 0.095, 0.028),
                (0.264, side * 0.088, 1.048),
                pal["Hair"],
                bevel=0.004,
                rot=(side * 0.36, 0.0, 0.0),
            )
        )
        # Sideburns framing the jaw.
        parts.append(make_box(f"Ear_{side}", (0.055, 0.048, 0.085), (0.03, side * 0.245, 0.99), pal["Skin"], bevel=0.012))

    return parts


def build_wrestler_leg(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Stout sumo leg pivoted at (0, 0, 0) (Bevy y = 0.21), sole at z = -0.21, toes along +X."""
    parts = [
        make_cylinder("Thigh", 0.122, 0.138, 0.32, 10, (0.0, 0.0, 0.01), pal["Skin"]),
        make_sphere("Foot", (0.175, 0.118, 0.072), (0.065, 0.0, -0.145), pal["Skin"], subdivisions=2),
        make_box("FootSole", (0.27, 0.18, 0.036), (0.06, 0.0, -0.192), pal["Skin"], bevel=0.012),
    ]
    return parts


def build_wrestler_arm(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Muscular sumo arm & broad open slapping palm pivoted at shoulder (0, 0, 0) along +X."""
    parts = [
        make_sphere("Shoulder", (0.145, 0.142, 0.142), (0.02, 0.0, 0.0), pal["Skin"], subdivisions=2),
        make_cylinder(
            "UpperArm",
            0.125,
            0.108,
            0.34,
            10,
            (0.18, 0.0, -0.02),
            pal["Skin"],
            rot=(0.0, math.pi * 0.5, 0.0),
        ),
        make_box("Palm", (0.15, 0.075, 0.175), (0.39, 0.0, -0.01), pal["Skin"], bevel=0.024),
        make_sphere("Thumb", (0.055, 0.036, 0.058), (0.36, 0.0, 0.092), pal["Skin"], subdivisions=1),
    ]
    return parts


# ---------------------------------------------------------------------------
# 3D SHOOTER model (forward = Blender +Y = Bevy -Z, up = Blender +Z)
# ---------------------------------------------------------------------------


def build_paint_gun(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    """Stylized sport paintball marker; muzzle tip sits at Blender (0, 0.47, 0.02)."""
    parts: list[bpy.types.Object] = []

    # Sculpted receiver body with bevelled lines & TeamColor side inlays.
    parts.append(make_box("Receiver", (0.074, 0.345, 0.098), (0.0, 0.0, 0.0), pal["Metal"], bevel=0.012))
    parts.append(make_box("UpperShroud", (0.062, 0.255, 0.042), (0.0, 0.035, 0.046), pal["DarkSteel"], bevel=0.008))
    parts.append(make_box("TopRail", (0.028, 0.155, 0.020), (0.0, 0.095, 0.072), pal["DarkSteel"], bevel=0.004))
    for side in (-1.0, 1.0):
        parts.append(make_box(f"SideInlay_{side}", (0.010, 0.24, 0.026), (side * 0.039, 0.02, 0.012), pal["TeamColor"], bevel=0.003))

    # Ported competition barrel pointing along +Y (muzzle at y = +0.47, z = +0.02).
    parts.append(
        make_cylinder(
            "BarrelJacket",
            0.029,
            0.027,
            0.125,
            16,
            (0.0, 0.215, 0.02),
            pal["Metal"],
            rot=(math.pi * 0.5, 0.0, 0.0),
        )
    )
    parts.append(
        make_cylinder(
            "BarrelTube",
            0.021,
            0.021,
            0.295,
            16,
            (0.0, 0.320, 0.02),
            pal["DarkSteel"],
            rot=(math.pi * 0.5, 0.0, 0.0),
        )
    )
    parts.append(
        make_cylinder(
            "MuzzleCollar",
            0.031,
            0.030,
            0.052,
            16,
            (0.0, 0.444, 0.02),
            pal["TeamColor"],
            rot=(math.pi * 0.5, 0.0, 0.0),
        )
    )
    parts.append(
        make_cylinder(
            "MuzzleTip",
            0.024,
            0.024,
            0.018,
            16,
            (0.0, 0.468, 0.02),
            pal["DarkSteel"],
            rot=(math.pi * 0.5, 0.0, 0.0),
        )
    )

    # Vertical feedneck + sport paintball hopper on top with TeamColor shell & clear window.
    parts.append(make_cylinder("Feedneck", 0.024, 0.028, 0.072, 12, (0.0, 0.01, 0.068), pal["DarkSteel"]))
    parts.append(make_sphere("HopperBody", (0.052, 0.098, 0.052), (0.0, 0.0, 0.124), pal["TeamColor"], subdivisions=2))
    parts.append(make_box("HopperWindow", (0.058, 0.068, 0.024), (0.0, 0.042, 0.132), pal["PaintWindow"], bevel=0.006))
    parts.append(make_box("HopperLid", (0.056, 0.076, 0.018), (0.0, -0.028, 0.172), pal["DarkSteel"], bevel=0.005))

    # Pistol grip, trigger guard, front vertical foregrip.
    parts.append(make_box("PistolGrip", (0.042, 0.056, 0.135), (0.0, -0.095, -0.092), pal["Rubber"], bevel=0.008, rot=(-0.28, 0.0, 0.0)))
    parts.append(
        make_ring_torus(
            "TriggerGuard",
            0.026,
            0.0065,
            14,
            8,
            (0.0, -0.035, -0.062),
            pal["DarkSteel"],
            rot=(0.0, math.pi * 0.5, 0.0),
        )
    )
    parts.append(make_box("Foregrip", (0.040, 0.050, 0.105), (0.0, 0.115, -0.078), pal["Rubber"], bevel=0.008))

    # Rear HPA compressed-air tank + pressure gauge.
    parts.append(make_cylinder("TankBody", 0.039, 0.039, 0.135, 16, (0.0, -0.238, -0.012), pal["LightMetal"], rot=(math.pi * 0.5, 0.0, 0.0)))
    parts.append(make_sphere("TankBack", (0.039, 0.039, 0.039), (0.0, -0.305, -0.012), pal["LightMetal"], subdivisions=2))
    parts.append(make_cylinder("TankBand", 0.041, 0.041, 0.028, 16, (0.0, -0.228, -0.012), pal["TeamColor"], rot=(math.pi * 0.5, 0.0, 0.0)))
    parts.append(make_cylinder("Gauge", 0.016, 0.016, 0.016, 10, (0.038, -0.195, -0.012), pal["Gold"], rot=(0.0, math.pi * 0.5, 0.0)))

    # Gloved hands matching gun.rs anchor points.
    for hy, hz in ((-0.10, -0.095), (0.115, -0.082)):
        parts.append(make_sphere(f"Hand_{hy:.2f}", (0.044, 0.050, 0.046), (0.0, hy, hz), pal["TeamColor"], subdivisions=2))
        parts.append(make_box(f"Cuff_{hy:.2f}", (0.068, 0.042, 0.056), (0.0, hy - 0.032, hz - 0.006), pal["DarkSteel"], bevel=0.008))

    return parts


# ---------------------------------------------------------------------------
# Export groups & studio preview
# ---------------------------------------------------------------------------


GAME_EXPORTS = {
    "racing": (
        RACING_DIR,
        [
            ("car", build_car),
            ("tree", build_tree),
            ("grandstand", build_grandstand),
            ("tire_stack", build_tire_stack),
        ],
    ),
    "sumo": (
        SUMO_DIR,
        [
            ("wrestler_body", build_wrestler_body),
            ("wrestler_leg", build_wrestler_leg),
            ("wrestler_arm", build_wrestler_arm),
        ],
    ),
    "shooter3d": (
        SHOOTER3D_DIR,
        [
            ("paint_gun", build_paint_gun),
        ],
    ),
}


def export_selected(filepath: Path, objs: list[bpy.types.Object]) -> None:
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.export_scene.gltf(
        filepath=str(filepath),
        export_format="GLB",
        export_yup=True,
        use_selection=True,
        export_apply=True,
        export_materials="EXPORT",
    )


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


def render_tier1_preview(preview_path: Path) -> None:
    """Render a clean studio lineup of Racing, Sumo, and 3D Shooter Tier 1 models."""
    clear_scene()
    pal = build_palette()

    # Back-center: Grandstand turned so camera sees the stepped seating benches.
    _place(build_grandstand(pal), (0.0, -2.25, 0.0), (0.0, 0.0, math.radians(170)), scale=0.68)
    # Back-right: Pine tree.
    _place(build_tree(pal), (2.45, -1.25, 0.0), scale=0.95)
    # Right-front: Tire stack + Racing car angled 3/4 toward camera.
    _place(build_tire_stack(pal), (2.25, 0.65, 0.0), scale=1.35)
    _place(build_car(pal), (1.15, 0.65, 0.0), (0.0, 0.0, math.radians(-146)), scale=1.85)
    # Center-front: Assembled Sumo wrestler facing camera 3/4 (front + sagari + brows).
    sumo_root = bpy.data.objects.new("SumoRoot", None)
    bpy.context.collection.objects.link(sumo_root)
    sumo_root.location = (-0.55, 0.35, 0.0)
    sumo_root.rotation_euler = (0.0, 0.0, math.radians(112))
    for o in build_wrestler_body(pal):
        o.parent = sumo_root
    for side in (-1.0, 1.0):
        for o in build_wrestler_leg(pal):
            o.parent = sumo_root
            o.location = (o.location.x - 0.02, o.location.y + side * 0.22, o.location.z + 0.21)
        for o in build_wrestler_arm(pal):
            o.parent = sumo_root
            o.location = (o.location.x + 0.08, o.location.y + side * 0.43, o.location.z + 0.68)
    # Left-front: 3D Shooter paint gun showcased whole in frame.
    _place(build_paint_gun(pal), (-2.05, 0.55, 0.72), (0.0, math.radians(-8), math.radians(-62)), scale=2.05)

    # Studio floor.
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=14.0)
    make_mesh_object("Floor", bm, make_material("Floor", (0.14, 0.15, 0.18, 1.0), 0.1, 0.78))

    world = bpy.data.worlds.new("Studio")
    bpy.context.scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Color"].default_value = (0.20, 0.22, 0.27, 1.0)
        bg.inputs["Strength"].default_value = 0.95

    for lname, loc, rot, energy, color, size in (
        ("Key", (4.0, 5.2, 4.8), (math.radians(52), 0.0, math.radians(142)), 780.0, (1.0, 0.95, 0.86), 3.6),
        ("Fill", (-4.8, 3.6, 2.8), (math.radians(65), 0.0, math.radians(-135)), 340.0, (0.72, 0.84, 1.0), 4.5),
        ("Rim", (0.0, -4.6, 3.8), (math.radians(58), 0.0, 0.0), 420.0, (1.0, 0.92, 0.78), 4.5),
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
    cdata.lens = 40.0
    cobj = bpy.data.objects.new("Cam", cdata)
    cobj.location = (0.0, 7.6, 2.55)
    direction = Vector((0.0, -0.35, 0.62)) - cobj.location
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
