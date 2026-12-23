#!/usr/bin/env python3
"""Generate stylized low-poly PBR medieval weapons and shields with Blender (`bpy`).

Usage:
    /snap/bin/blender --background --python tools/make_models.py
    /snap/bin/blender --background --python tools/make_models.py -- --preview /tmp/melee_preview.png

Exports glTF Binary (`.glb`) files straight into `assets/minigames/melee/`, matching the
coordinate conventions expected by `src/minigames/melee/visuals/weapons.rs`:
  - Weapons: grip origin at `(0, 0, 0)`, blade/shaft along Blender `+Z` (`+Y` in Bevy),
    width along `X`, thickness along `Y`.
  - Shields: centred at `(0, 0, 0)`, upright along Blender `+Z` (`+Y` in Bevy),
    front face pointing toward Blender `+Y` (`-Z` in Bevy).
  - Any material named `TeamColor` is automatically tinted with the fighter's player/team
    colour when loaded by `GltfModelsPlugin`.
"""

from __future__ import annotations

import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = REPO_ROOT / "assets" / "minigames" / "melee"


# ---------------------------------------------------------------------------
# Scene & material helpers
# ---------------------------------------------------------------------------


def clear_scene() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)


def make_material(
    name: str,
    rgba: tuple[float, float, float, float],
    metallic: float,
    roughness: float,
) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is None:
        bsdf = mat.node_tree.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    return mat


def build_palette() -> dict[str, bpy.types.Material]:
    return {
        "Steel": make_material("Steel", (0.72, 0.76, 0.82, 1.0), 0.90, 0.28),
        "EdgeSteel": make_material("EdgeSteel", (0.88, 0.91, 0.95, 1.0), 0.96, 0.16),
        "DarkSteel": make_material("DarkSteel", (0.24, 0.26, 0.30, 1.0), 0.82, 0.44),
        "Gold": make_material("Gold", (0.88, 0.67, 0.22, 1.0), 0.92, 0.24),
        "Wood": make_material("Wood", (0.34, 0.20, 0.10, 1.0), 0.0, 0.72),
        "Leather": make_material("Leather", (0.20, 0.12, 0.07, 1.0), 0.0, 0.84),
        "TeamColor": make_material("TeamColor", (0.22, 0.48, 0.88, 1.0), 0.08, 0.50),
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


# ---------------------------------------------------------------------------
# Geometry primitives
# ---------------------------------------------------------------------------


def loft_profiles(
    rings: list[list[tuple[float, float, float]]],
    cap_start: bool = True,
    cap_end: bool = True,
) -> bmesh.types.BMesh:
    """Loft a list of equal-length 3D vertex rings into a closed watertight BMesh."""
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


def diamond_ring(half_w: float, half_t: float, z: float) -> list[tuple[float, float, float]]:
    """6-vertex hollow-ground-feel sword cross-section (sharp edges along +-X)."""
    inner_w = half_w * 0.35
    return [
        (half_w, 0.0, z),
        (inner_w, half_t * 0.72, z),
        (0.0, half_t, z),
        (-inner_w, half_t * 0.72, z),
        (-half_w, 0.0, z),
        (-inner_w, -half_t * 0.72, z),
        (0.0, -half_t, z),
        (inner_w, -half_t * 0.72, z),
    ]


def diamond_tip_ring(z: float) -> list[tuple[float, float, float]]:
    return [(0.0, 0.0, z)] * 8


def make_blade(
    name: str,
    sections: list[tuple[float, float, float]],
    tip_z: float,
    steel: bpy.types.Material,
    edge_steel: bpy.types.Material,
) -> bpy.types.Object:
    """Build a crisp tapered sword/spear blade with brighter bevelled edge faces."""
    bm = bmesh.new()
    rings = [[bm.verts.new(p) for p in diamond_ring(w, t, z)] for (z, w, t) in sections]
    tip = bm.verts.new((0.0, 0.0, tip_z))
    n = 8

    edge_indices = {0, 3, 4, 7}  # faces touching +-X cutting edges
    for r0, r1 in zip(rings, rings[1:]):
        for i in range(n):
            j = (i + 1) % n
            f = bm.faces.new((r0[i], r0[j], r1[j], r1[i]))
            f.material_index = 1 if i in edge_indices else 0
            f.smooth = False
    top = rings[-1]
    for i in range(n):
        j = (i + 1) % n
        f = bm.faces.new((top[i], top[j], tip))
        f.material_index = 1 if i in edge_indices else 0
        f.smooth = False
    cap = bm.faces.new(list(reversed(rings[0])))
    cap.material_index = 0
    cap.smooth = False

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(steel)
    obj.data.materials.append(edge_steel)
    bpy.context.collection.objects.link(obj)
    return obj


def make_tube(
    name: str,
    z0: float,
    z1: float,
    r0: float,
    r1: float,
    segs: int,
    material: bpy.types.Material,
    smooth: bool = False,
) -> bpy.types.Object:
    rings = [
        [(math.cos(2 * math.pi * i / segs) * r0, math.sin(2 * math.pi * i / segs) * r0, z0) for i in range(segs)],
        [(math.cos(2 * math.pi * i / segs) * r1, math.sin(2 * math.pi * i / segs) * r1, z1) for i in range(segs)],
    ]
    return make_mesh_object(name, loft_profiles(rings), material, smooth=smooth)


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


def make_extruded_polygon(
    name: str,
    pts_xz: list[tuple[float, float]],
    thickness: float,
    material: bpy.types.Material,
    edge_material: bpy.types.Material | None = None,
    bevel_edge: float = 0.0,
) -> bpy.types.Object:
    """Extrude a 2D XZ silhouette symmetrically along Y, optionally tapering its outer edges."""
    bm = bmesh.new()
    hy = thickness * 0.5
    front = [bm.verts.new((x, hy, z)) for x, z in pts_xz]
    back = [bm.verts.new((x, -hy, z)) for x, z in pts_xz]
    bm.faces.new(front)
    bm.faces.new(list(reversed(back)))
    n = len(pts_xz)
    for i in range(n):
        j = (i + 1) % n
        bm.faces.new((front[i], back[i], back[j], front[j]))
    if bevel_edge > 0.0:
        bmesh.ops.bevel(
            bm,
            geom=list(bm.edges),
            offset=bevel_edge,
            segments=1,
            affect="EDGES",
            clamp_overlap=True,
        )
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    for f in bm.faces:
        f.smooth = False
        if edge_material is not None:
            # Side / chamfer faces leaning outward get sharpened edge steel.
            f.material_index = 1 if abs(f.normal.y) < 0.72 else 0
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(material)
    if edge_material is not None:
        obj.data.materials.append(edge_material)
    bpy.context.collection.objects.link(obj)
    return obj


def make_crossguard(
    name: str,
    half_span: float,
    thickness_y: float,
    height_z: float,
    z_center: float,
    sweep_z: float,
    material: bpy.types.Material,
) -> bpy.types.Object:
    """Build a gently swept medieval crossguard with flared quillon tips."""
    rings = []
    stations = [
        (-1.0, 0.72, 1.35),
        (-0.55, 0.85, 0.90),
        (0.0, 1.15, 1.25),
        (0.55, 0.85, 0.90),
        (1.0, 0.72, 1.35),
    ]
    for s, wy, hz in stations:
        x = s * half_span
        zc = z_center + sweep_z * (s * s)
        hy = thickness_y * 0.5 * wy
        hh = height_z * 0.5 * hz
        rings.append([
            (x, -hy, zc - hh),
            (x, hy, zc - hh),
            (x, hy, zc + hh),
            (x, -hy, zc + hh),
        ])
    bm = loft_profiles(rings)
    bmesh.ops.bevel(bm, geom=list(bm.edges), offset=0.004, segments=1, affect="EDGES", clamp_overlap=True)
    return make_mesh_object(name, bm, material, smooth=False)


def make_rivet(
    name: str,
    loc: tuple[float, float, float],
    radius: float,
    material: bpy.types.Material,
) -> bpy.types.Object:
    return make_sphere(name, (radius, radius * 0.65, radius), loc, material, subdivisions=1, smooth=True)


# ---------------------------------------------------------------------------
# Weapons (+Z up, grip origin at (0, 0, 0))
# ---------------------------------------------------------------------------


def build_longsword(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        # Ribbed leather grip + gold collar rings.
        make_tube("Grip", -0.04, 0.16, 0.019, 0.021, 10, pal["Leather"]),
        make_tube("GripRingLow", -0.045, -0.030, 0.024, 0.024, 10, pal["Gold"]),
        make_tube("GripRingMid", 0.055, 0.068, 0.023, 0.023, 10, pal["Gold"]),
        make_tube("GripRingTop", 0.145, 0.162, 0.025, 0.025, 10, pal["Gold"]),
        # Faceted wheel pommel + peen cap.
        make_sphere("Pommel", (0.040, 0.024, 0.040), (0.0, 0.0, -0.075), pal["Gold"], subdivisions=2),
        make_sphere("Peen", (0.014, 0.014, 0.014), (0.0, 0.0, -0.118), pal["Steel"], subdivisions=1),
        # Swept crossguard.
        make_crossguard("Crossguard", 0.145, 0.038, 0.026, 0.172, 0.026, pal["Gold"]),
        # Tapered double-edged blade with bevelled edge steel.
        make_blade(
            "Blade",
            [
                (0.18, 0.042, 0.013),
                (0.42, 0.039, 0.012),
                (0.74, 0.033, 0.010),
                (0.98, 0.024, 0.008),
            ],
            1.18,
            pal["Steel"],
            pal["EdgeSteel"],
        ),
        # Subtle recessed dark fuller strip along lower blade.
        make_box("FullerF", (0.014, 0.004, 0.44), (0.0, 0.011, 0.44), pal["DarkSteel"]),
        make_box("FullerB", (0.014, 0.004, 0.44), (0.0, -0.011, 0.44), pal["DarkSteel"]),
    ]
    return parts


def build_greatsword(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        make_tube("Grip", -0.12, 0.21, 0.023, 0.026, 10, pal["Leather"]),
        make_tube("GripRing0", -0.125, -0.105, 0.029, 0.029, 10, pal["Gold"]),
        make_tube("GripRing1", 0.035, 0.052, 0.028, 0.028, 10, pal["Gold"]),
        make_tube("GripRing2", 0.195, 0.215, 0.031, 0.031, 10, pal["Gold"]),
        make_sphere("Pommel", (0.052, 0.030, 0.052), (0.0, 0.0, -0.165), pal["Gold"], subdivisions=2),
        make_crossguard("Crossguard", 0.245, 0.048, 0.034, 0.228, 0.045, pal["Gold"]),
        # Leather-wrapped ricasso + parrying lugs.
        make_box("Ricasso", (0.048, 0.020, 0.14), (0.0, 0.0, 0.305), pal["Leather"], bevel=0.004),
        make_box("ParryLugL", (0.065, 0.018, 0.026), (-0.060, 0.0, 0.39), pal["DarkSteel"], bevel=0.004, rot=(0.0, -0.45, 0.0)),
        make_box("ParryLugR", (0.065, 0.018, 0.026), (0.060, 0.0, 0.39), pal["DarkSteel"], bevel=0.004, rot=(0.0, 0.45, 0.0)),
        # Broad tapered claymore blade.
        make_blade(
            "Blade",
            [
                (0.36, 0.060, 0.016),
                (0.75, 0.054, 0.014),
                (1.18, 0.045, 0.012),
                (1.48, 0.032, 0.009),
            ],
            1.68,
            pal["Steel"],
            pal["EdgeSteel"],
        ),
        make_box("FullerF", (0.018, 0.004, 0.62), (0.0, 0.014, 0.72), pal["DarkSteel"]),
        make_box("FullerB", (0.018, 0.004, 0.62), (0.0, -0.014, 0.72), pal["DarkSteel"]),
    ]
    return parts


def build_battle_axe(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        # Octagonal ash haft + leather grip wrap + iron butt cap.
        make_tube("Haft", -0.14, 1.06, 0.024, 0.026, 8, pal["Wood"]),
        make_tube("ButtCap", -0.17, -0.12, 0.028, 0.032, 8, pal["DarkSteel"]),
        make_tube("GripWrap", -0.06, 0.22, 0.027, 0.028, 8, pal["Leather"]),
        make_tube("CollarLow", 0.21, 0.235, 0.031, 0.031, 8, pal["Gold"]),
        # Iron socket + rivets.
        make_box("Socket", (0.078, 0.074, 0.14), (0.0, 0.0, 0.90), pal["DarkSteel"], bevel=0.008),
        make_rivet("RivetFL", (-0.022, 0.038, 0.87), 0.009, pal["Gold"]),
        make_rivet("RivetFR", (0.022, 0.038, 0.93), 0.009, pal["Gold"]),
        make_rivet("RivetBL", (-0.022, -0.038, 0.93), 0.009, pal["Gold"]),
        make_rivet("RivetBR", (0.022, -0.038, 0.87), 0.009, pal["Gold"]),
        # Top armor-piercing spike.
        make_blade(
            "TopSpike",
            [(0.96, 0.030, 0.024), (1.06, 0.020, 0.014)],
            1.22,
            pal["Steel"],
            pal["EdgeSteel"],
        ),
    ]
    # Twin curved crescent axe blades with tapered bevel edges.
    for side in (-1.0, 1.0):
        pts = [
            (side * 0.036, 0.945),
            (side * 0.145, 0.995),
            (side * 0.255, 1.080),
            (side * 0.305, 0.990),
            (side * 0.320, 0.900),
            (side * 0.298, 0.795),
            (side * 0.235, 0.695),
            (side * 0.135, 0.785),
            (side * 0.036, 0.855),
        ]
        if side < 0:
            pts.reverse()
        label = "BladeL" if side < 0 else "BladeR"
        parts.append(
            make_extruded_polygon(
                label,
                pts,
                thickness=0.032,
                material=pal["Steel"],
                edge_material=pal["EdgeSteel"],
                bevel_edge=0.012,
            )
        )
    return parts


def build_spear(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        # Long tapered ash shaft + iron butt spike + leather grip wrap.
        make_tube("Shaft", -0.18, 1.62, 0.020, 0.022, 10, pal["Wood"]),
        make_blade(
            "ButtSpike",
            [(-0.18, 0.022, 0.022)],
            -0.31,
            pal["DarkSteel"],
            pal["Steel"],
        ),
        make_tube("GripWrap", -0.08, 0.22, 0.023, 0.024, 10, pal["Leather"]),
        # Socket + wing lugs.
        make_tube("Socket", 1.54, 1.68, 0.027, 0.024, 10, pal["DarkSteel"]),
        make_box("WingL", (0.055, 0.016, 0.022), (-0.042, 0.0, 1.63), pal["Gold"], bevel=0.004, rot=(0.0, -0.35, 0.0)),
        make_box("WingR", (0.055, 0.016, 0.022), (0.042, 0.0, 1.63), pal["Gold"], bevel=0.004, rot=(0.0, 0.35, 0.0)),
        # Small heraldic TeamColor pennant below the socket.
        make_extruded_polygon(
            "Pennant",
            [(0.020, 1.53), (0.20, 1.48), (0.15, 1.42), (0.21, 1.35), (0.020, 1.39)],
            thickness=0.008,
            material=pal["TeamColor"],
        ),
        # Leaf-shaped diamond spearhead.
        make_blade(
            "Spearhead",
            [
                (1.66, 0.026, 0.014),
                (1.75, 0.054, 0.018),
                (1.88, 0.040, 0.014),
            ],
            2.05,
            pal["Steel"],
            pal["EdgeSteel"],
        ),
    ]
    return parts


def build_mace(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        # Tapered shaft + leather grip + pommel cap + collars.
        make_tube("Shaft", -0.10, 0.66, 0.021, 0.026, 8, pal["Wood"]),
        make_tube("Grip", -0.06, 0.18, 0.024, 0.025, 8, pal["Leather"]),
        make_sphere("Pommel", (0.036, 0.036, 0.030), (0.0, 0.0, -0.105), pal["Gold"], subdivisions=1),
        make_tube("CollarLow", 0.56, 0.60, 0.032, 0.036, 8, pal["Gold"]),
        make_tube("CollarTop", 0.87, 0.90, 0.036, 0.028, 8, pal["Gold"]),
        # Octagonal forged iron mace head core.
        make_tube("Core", 0.60, 0.88, 0.052, 0.052, 8, pal["DarkSteel"]),
        # Crown spike on top.
        make_blade(
            "TopSpike",
            [(0.88, 0.032, 0.032), (0.94, 0.020, 0.020)],
            1.05,
            pal["Steel"],
            pal["EdgeSteel"],
        ),
    ]
    # Six gothic pointed steel flanges arranged radially around the core.
    flange_pts = [
        (0.038, 0.865),
        (0.095, 0.835),
        (0.128, 0.745),
        (0.098, 0.655),
        (0.038, 0.625),
    ]
    for i in range(6):
        angle = i * math.tau / 6.0
        flange = make_extruded_polygon(
            f"Flange{i}",
            flange_pts,
            thickness=0.018,
            material=pal["Steel"],
            edge_material=pal["EdgeSteel"],
            bevel_edge=0.006,
        )
        flange.rotation_euler = (0.0, 0.0, angle)
        bpy.context.view_layer.objects.active = flange
        flange.select_set(True)
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=False)
        flange.select_set(False)
        parts.append(flange)
    return parts


def build_halberd(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        # Tall octagonal pole + iron butt cap + grip wrap.
        make_tube("Pole", -0.20, 1.72, 0.023, 0.025, 8, pal["Wood"]),
        make_tube("ButtCap", -0.24, -0.18, 0.027, 0.029, 8, pal["DarkSteel"]),
        make_tube("GripWrap", -0.08, 0.28, 0.026, 0.027, 8, pal["Leather"]),
        # Long steel langets reinforcing the head mount.
        make_box("LangetL", (0.012, 0.056, 0.42), (-0.026, 0.0, 1.54), pal["DarkSteel"], bevel=0.003),
        make_box("LangetR", (0.012, 0.056, 0.42), (0.026, 0.0, 1.54), pal["DarkSteel"], bevel=0.003),
        make_tube("SocketCollar", 1.38, 1.42, 0.036, 0.036, 8, pal["Gold"]),
        make_rivet("RivetF", (0.0, 0.030, 1.58), 0.009, pal["Gold"]),
        make_rivet("RivetB", (0.0, -0.030, 1.58), 0.009, pal["Gold"]),
        # Front curved axe blade (+X).
        make_extruded_polygon(
            "AxeHead",
            [
                (0.028, 1.66),
                (0.14, 1.72),
                (0.24, 1.77),
                (0.285, 1.62),
                (0.255, 1.46),
                (0.18, 1.38),
                (0.11, 1.45),
                (0.028, 1.50),
            ],
            thickness=0.028,
            material=pal["Steel"],
            edge_material=pal["EdgeSteel"],
            bevel_edge=0.010,
        ),
        # Rear armor-piercing curved hook/beak (-X).
        make_extruded_polygon(
            "Beak",
            [
                (-0.028, 1.63),
                (-0.14, 1.60),
                (-0.23, 1.52),
                (-0.16, 1.50),
                (-0.028, 1.53),
            ],
            thickness=0.024,
            material=pal["Steel"],
            edge_material=pal["EdgeSteel"],
            bevel_edge=0.007,
        ),
        # Tall four-sided top spike.
        make_blade(
            "TopSpike",
            [
                (1.70, 0.032, 0.020),
                (1.88, 0.026, 0.016),
                (2.04, 0.016, 0.010),
            ],
            2.20,
            pal["Steel"],
            pal["EdgeSteel"],
        ),
    ]
    return parts


# ---------------------------------------------------------------------------
# Shields (+Z up, centre at (0, 0, 0), front facing Blender +Y -> Bevy -Z)
# ---------------------------------------------------------------------------


def build_buckler(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    segs = 18
    # Slightly domed TeamColor disc.
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, cap_tris=False, segments=segs, radius1=0.215, radius2=0.215, depth=0.032)
    bmesh.ops.rotate(bm, matrix=Matrix.Rotation(math.pi * 0.5, 3, "X"), verts=bm.verts)
    for v in bm.verts:
        r2 = v.co.x * v.co.x + v.co.z * v.co.z
        v.co.y += (0.045 - r2 * 0.45) * (1.0 if v.co.y > 0 else 0.7)
    disc = make_mesh_object("BucklerFace", bm, pal["TeamColor"], smooth=False)

    # Outer steel rim ring.
    rim_bm = bmesh.new()
    outer, inner, hy = 0.238, 0.200, 0.022
    vo_f, vo_b, vi_f, vi_b = [], [], [], []
    for i in range(segs):
        a = i * math.tau / segs
        cx, cz = math.cos(a), math.sin(a)
        vo_f.append(rim_bm.verts.new((cx * outer, hy, cz * outer)))
        vo_b.append(rim_bm.verts.new((cx * outer, -hy, cz * outer)))
        vi_f.append(rim_bm.verts.new((cx * inner, hy + 0.008, cz * inner)))
        vi_b.append(rim_bm.verts.new((cx * inner, -hy, cz * inner)))
    for i in range(segs):
        j = (i + 1) % segs
        rim_bm.faces.new((vo_f[i], vo_f[j], vo_b[j], vo_b[i]))
        rim_bm.faces.new((vi_f[i], vi_f[j], vo_f[j], vo_f[i]))
        rim_bm.faces.new((vo_b[i], vo_b[j], vi_b[j], vi_b[i]))
        rim_bm.faces.new((vi_b[i], vi_b[j], vi_f[j], vi_f[i]))
    rim = make_mesh_object("Rim", rim_bm, pal["Steel"], smooth=False)

    parts = [
        disc,
        rim,
        make_sphere("Boss", (0.072, 0.055, 0.072), (0.0, 0.055, 0.0), pal["Gold"], subdivisions=2),
        # Rear leather grip bar.
        make_box("RearGrip", (0.032, 0.038, 0.16), (0.0, -0.042, 0.0), pal["Leather"], bevel=0.005),
    ]
    for i in range(8):
        a = i * math.tau / 8.0
        parts.append(make_rivet(f"Rivet{i}", (math.cos(a) * 0.218, 0.028, math.sin(a) * 0.218), 0.009, pal["Gold"]))
    return parts


def make_curved_heater_plate(
    name: str,
    scale_xz: float,
    thickness: float,
    y_offset: float,
    material: bpy.types.Material,
) -> bpy.types.Object:
    pts = [
        (-0.27, 0.34),
        (0.27, 0.34),
        (0.27, 0.14),
        (0.24, -0.04),
        (0.16, -0.20),
        (0.0, -0.35),
        (-0.16, -0.20),
        (-0.24, -0.04),
        (-0.27, 0.14),
    ]
    scaled = [(x * scale_xz, z * scale_xz) for x, z in pts]
    obj = make_extruded_polygon(name, scaled, thickness=thickness, material=material, bevel_edge=0.006)
    # Curve slightly around Z so front (+Y) bows outward in the middle.
    for v in obj.data.vertices:
        v.co.y += y_offset + (0.045 - v.co.x * v.co.x * 0.75)
    obj.data.update()
    return obj


def build_heater_shield(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    parts = [
        make_curved_heater_plate("Rim", 1.06, 0.036, 0.0, pal["Steel"]),
        make_curved_heater_plate("Field", 0.94, 0.038, 0.008, pal["TeamColor"]),
        make_curved_heater_plate("Back", 0.98, 0.020, -0.018, pal["Wood"]),
        # Embossed gold heraldic cross on the front (+Y).
        make_box("CrossV", (0.044, 0.018, 0.48), (0.0, 0.078, 0.0), pal["Gold"], bevel=0.004),
        make_box("CrossH", (0.34, 0.018, 0.044), (0.0, 0.074, 0.08), pal["Gold"], bevel=0.004),
        make_sphere("Boss", (0.052, 0.038, 0.052), (0.0, 0.092, 0.08), pal["Gold"], subdivisions=2),
        make_box("RearStrap", (0.14, 0.032, 0.036), (0.0, -0.025, 0.04), pal["Leather"], bevel=0.004),
    ]
    return parts


def build_tower_shield(pal: dict[str, bpy.types.Material]) -> list[bpy.types.Object]:
    def make_pavise(name: str, w: float, h: float, thickness: float, y_off: float, mat: bpy.types.Material) -> bpy.types.Object:
        pts = [
            (-w * 0.92, h),
            (w * 0.92, h),
            (w, h * 0.80),
            (w, -h * 0.80),
            (w * 0.88, -h),
            (-w * 0.88, -h),
            (-w, -h * 0.80),
            (-w, h * 0.80),
        ]
        obj = make_extruded_polygon(name, pts, thickness=thickness, material=mat, bevel_edge=0.006)
        for v in obj.data.vertices:
            v.co.y += y_off + (0.065 - v.co.x * v.co.x * 0.55)
        obj.data.update()
        return obj

    parts = [
        make_pavise("SteelFrame", 0.36, 0.56, 0.040, 0.0, pal["Steel"]),
        make_pavise("TeamField", 0.31, 0.50, 0.044, 0.008, pal["TeamColor"]),
        make_pavise("WoodBack", 0.32, 0.52, 0.022, -0.022, pal["Wood"]),
        # Vertical reinforcing keel + top/bottom steel cross bands.
        make_box("Keel", (0.052, 0.028, 0.98), (0.0, 0.088, 0.0), pal["DarkSteel"], bevel=0.006),
        make_box("BandTop", (0.60, 0.024, 0.052), (0.0, 0.066, 0.36), pal["Steel"], bevel=0.004),
        make_box("BandBot", (0.60, 0.024, 0.052), (0.0, 0.066, -0.36), pal["Steel"], bevel=0.004),
        make_sphere("CenterBoss", (0.082, 0.052, 0.082), (0.0, 0.105, 0.06), pal["Gold"], subdivisions=2),
        make_box("RearGrip", (0.16, 0.036, 0.040), (0.0, -0.022, 0.02), pal["Leather"], bevel=0.005),
    ]
    for z in (-0.36, 0.36):
        for x in (-0.23, 0.0, 0.23):
            parts.append(make_rivet(f"Riv_{x}_{z}", (x, 0.072 + (0.03 if x == 0 else 0.0), z), 0.012, pal["Gold"]))
    return parts


# ---------------------------------------------------------------------------
# Export & optional preview render
# ---------------------------------------------------------------------------


BUILDERS = [
    ("longsword", build_longsword),
    ("greatsword", build_greatsword),
    ("battle_axe", build_battle_axe),
    ("spear", build_spear),
    ("mace", build_mace),
    ("halberd", build_halberd),
    ("buckler", build_buckler),
    ("heater_shield", build_heater_shield),
    ("tower_shield", build_tower_shield),
]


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


def render_preview(preview_path: Path, pal: dict[str, bpy.types.Material]) -> None:
    """Line all 9 exported models up on a dark studio stage and render a quick Cycles preview."""
    clear_scene()
    pal = build_palette()

    # Separate weapons (left-to-right, upper row) and shields (lower row) with zero overlap.
    weapon_x = [-2.05, -1.32, -0.50, 0.30, 1.05, 1.85]
    shield_x = [-1.15, 0.0, 1.15]
    for idx, (name, builder) in enumerate(BUILDERS):
        objs = builder(pal)
        if idx < 6:
            x = weapon_x[idx]
            y = -0.35
            z = 1.18
        else:
            x = shield_x[idx - 6]
            y = 0.55
            z = 0.56
        for obj in objs:
            obj.location.x += x
            obj.location.y += y
            obj.location.z += z

    # Studio backdrop floor.
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=10.0)
    floor_mat = make_material("Floor", (0.12, 0.12, 0.15, 1.0), 0.1, 0.75)
    make_mesh_object("Floor", bm, floor_mat)

    # World light.
    world = bpy.data.worlds.new("Studio")
    bpy.context.scene.world = world
    bg = world.node_tree.nodes.get("Background")
    if bg:
        bg.inputs["Color"].default_value = (0.16, 0.18, 0.22, 1.0)
        bg.inputs["Strength"].default_value = 0.85

    # Key + rim area lights.
    for lname, loc, rot, energy, color, size in (
        ("Key", (3.5, 4.5, 4.2), (math.radians(52), 0.0, math.radians(142)), 520.0, (1.0, 0.94, 0.85), 3.0),
        ("Fill", (-4.2, 3.2, 2.4), (math.radians(65), 0.0, math.radians(-135)), 240.0, (0.72, 0.84, 1.0), 4.0),
        ("Rim", (0.0, -3.5, 3.4), (math.radians(58), 0.0, 0.0), 320.0, (1.0, 0.92, 0.78), 4.0),
    ):
        ldata = bpy.data.lights.new(lname, type="AREA")
        ldata.energy = energy
        ldata.color = color
        ldata.size = size
        lobj = bpy.data.objects.new(lname, ldata)
        lobj.location = loc
        lobj.rotation_euler = rot
        bpy.context.collection.objects.link(lobj)

    # Camera framed wide enough to show every tip and base cleanly.
    cdata = bpy.data.cameras.new("Cam")
    cdata.lens = 35.0
    cobj = bpy.data.objects.new("Cam", cdata)
    cobj.location = (0.0, 6.9, 2.35)
    direction = Vector((0.0, -0.1, 1.50)) - cobj.location
    cobj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    bpy.context.collection.objects.link(cobj)

    scene = bpy.context.scene
    scene.camera = cobj
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 16
    scene.render.resolution_x = 1280
    scene.render.resolution_y = 720
    scene.render.filepath = str(preview_path)
    bpy.ops.render.render(write_still=True)


def parse_preview_arg(argv: list[str]) -> Path | None:
    if "--" not in argv:
        return None
    rest = argv[argv.index("--") + 1 :]
    if "--preview" in rest:
        i = rest.index("--preview")
        if i + 1 < len(rest):
            return Path(rest[i + 1])
    return None


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    preview_path = parse_preview_arg(sys.argv)

    for name, builder in BUILDERS:
        clear_scene()
        pal = build_palette()
        objs = builder(pal)
        out = OUT_DIR / f"{name}.glb"
        export_selected(out, objs)
        print(f"Exported {out} ({out.stat().st_size} bytes)")

    if preview_path is not None:
        render_preview(preview_path, {})
        print(f"Rendered preview {preview_path}")


if __name__ == "__main__":
    main()
