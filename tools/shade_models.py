"""Bake soft shading into the `.glb` models: what's tucked in between other parts, or close to the ground, gets darker.
It's stored as a colour for each vertex, which Bevy multiplies the material's own with, so it costs next to nothing to
draw and shows with every graphics setting. Large faces are split up where the shade changes across them.

The scripts that make the models call `shade_model` on each file they export. To shade files that are already there, run
it in Blender's own Python, from the repository root (files that are shaded already are left as they are):

    blender --background --python tools/shade_models.py -- assets/minigames/melee/pillar.glb
    blender --background --python tools/shade_models.py -- --all
"""

import argparse
import json
import math
import struct
import sys
from pathlib import Path
from typing import Any

import bpy  # ruff: ignore[unused-import]  (has to come before mathutils outside of Blender itself)
import numpy as np
from mathutils.bvhtree import BVHTree

REPO_ROOT = Path(__file__).resolve().parent.parent
MODELS_DIR = REPO_ROOT / "assets" / "minigames"

# What `asset.extras` says in a file that's been shaded, so that it isn't done twice.
MARK = "smocka_shaded"

# How far away something still casts shade: this much of the model's size, and never further than so many metres.
REACH = 0.3
LONGEST_REACH = 2.5
# How dark it gets where everything around is blocked, and the darkest that anything is made.
STRENGTH = 1.0
DARKEST = 0.35
# The ground below a model that stands on it reflects light too, so it only counts as this much of a wall.
GROUND_WEIGHT = 0.5
# A model whose lowest point is within this of 0 stands on the ground.
STANDS_WITHIN = 0.05

RAYS = 64
SAMPLES_PER_TRIANGLE = 4
SAMPLES_PER_MODEL = 40_000
# Triangles are split where the shade is this far off from what it should be, until their sides are down to this much of
# the reach.
TOLERANCE = 0.07
SHORTEST_SIDE = 0.2
ROUNDS = 5
# These are drawn by the thousands, so they keep the triangles they have.
NEVER_SPLIT = {"skiing/pine", "skiing/rock"}
# How many of a point's rays have to hit the inside of something for it to be inside of it, out of sight.
BURIED = 0.6
# A point that's blocked more than this may be on a triangle that faces the wrong way.
BLOCKED = 0.75

COMPONENT_TYPES = {5120: "i1", 5121: "u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


class Glb:
    """A `.glb` file with a single buffer, as Blender writes them."""

    def __init__(self, path: Path) -> None:
        data = path.read_bytes()
        json_length = struct.unpack_from("<I", data, 12)[0]
        self.gltf: dict[str, Any] = json.loads(data[20 : 20 + json_length])
        binary = data[28 + json_length :]
        self.views = [
            binary[view.get("byteOffset", 0) :][: view["byteLength"]] for view in self.gltf.get("bufferViews", [])
        ]

    def read(self, accessor: int) -> np.ndarray:
        """An accessor's values, one row for each, with normalized integers as 0 to 1."""
        about = self.gltf["accessors"][accessor]
        kind = np.dtype(COMPONENT_TYPES[about["componentType"]])
        width = WIDTHS[about["type"]]
        values = np.frombuffer(
            self.views[about["bufferView"]], kind, about["count"] * width, about.get("byteOffset", 0)
        ).reshape(-1, width)
        return values / np.iinfo(kind).max if about.get("normalized") else values

    def add(
        self, values: np.ndarray, kind: str, *, target: int = 34962, normalized: bool = False, bounds: bool = False
    ) -> int:
        """Add an accessor with a row for each of `values`, and return its number."""
        about = {
            "bufferView": len(self.views),
            "componentType": next(number for number, name in COMPONENT_TYPES.items() if np.dtype(name) == values.dtype),
            "count": len(values),
            "type": kind,
        }
        if normalized:
            about["normalized"] = True
        if bounds:
            about |= {"min": values.min(axis=0).tolist(), "max": values.max(axis=0).tolist()}
        self.views.append(values.tobytes())
        self.gltf["bufferViews"].append({"buffer": 0, "target": target})
        self.gltf["accessors"].append(about)
        return len(self.gltf["accessors"]) - 1

    def write(self, path: Path) -> None:
        """Write the file, without the accessors that no mesh uses any more."""
        binary = bytearray()
        accessors, views = [], []
        for mesh in self.gltf["meshes"]:
            for primitive in mesh["primitives"]:
                for holder, name in [
                    *((primitive["attributes"], key) for key in primitive["attributes"]),
                    (primitive, "indices"),
                ]:
                    about = self.gltf["accessors"][holder[name]]
                    holder[name] = len(accessors)
                    view = self.views[about["bufferView"]]
                    views.append(self.gltf["bufferViews"][about["bufferView"]])
                    views[-1] |= {"byteOffset": len(binary), "byteLength": len(view)}
                    accessors.append(about | {"bufferView": len(views) - 1})
                    binary += view + bytes(-len(view) % 4)
        self.gltf |= {"accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(binary)}]}
        text = json.dumps(self.gltf, separators=(",", ":"), ensure_ascii=False).encode()
        text += b" " * (-len(text) % 4)
        path.write_bytes(
            struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(binary))
            + struct.pack("<I4s", len(text), b"JSON")
            + text
            + struct.pack("<I4s", len(binary), b"BIN\0")
            + binary
        )


def local_transform(node: dict[str, Any]) -> np.ndarray:
    if "matrix" in node:
        return np.array(node["matrix"], float).reshape(4, 4).T
    x, y, z, w = node.get("rotation", (0, 0, 0, 1))
    matrix = np.eye(4)
    matrix[:3, :3] = np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    ) * np.array(node.get("scale", (1, 1, 1)))
    matrix[:3, 3] = node.get("translation", (0, 0, 0))
    return matrix


def placed_primitives(gltf: dict[str, Any]) -> list[tuple[dict[str, Any], np.ndarray]]:
    """Every primitive in the scene, with the transform from its own space to the model's."""
    placed = []
    nodes = [(node, np.eye(4)) for node in gltf["scenes"][0]["nodes"]]
    while nodes:
        index, parent = nodes.pop()
        node = gltf["nodes"][index]
        transform = parent @ local_transform(node)
        nodes += [(child, transform) for child in node.get("children", [])]
        if "mesh" in node:
            placed += [(primitive, transform) for primitive in gltf["meshes"][node["mesh"]]["primitives"]]
    return placed


def hemisphere(count: int) -> np.ndarray:
    """Directions around +Z, closer together towards it, so that each stands for the same amount of light."""
    steps = np.arange(count) + 0.5
    radius = np.sqrt(steps / count)
    angle = steps * math.pi * (3 - math.sqrt(5))
    return np.stack([radius * np.cos(angle), radius * np.sin(angle), np.sqrt(1 - radius**2)], axis=1)


def sample_points(corners: np.ndarray, areas: np.ndarray, rng: np.random.Generator) -> tuple[np.ndarray, np.ndarray]:
    """Points spread over the triangles: which one each is on, and how close it is to each of the three corners."""
    counts = np.ceil(areas / areas.sum() * SAMPLES_PER_MODEL).astype(int)
    triangles = np.repeat(np.arange(len(corners)), np.maximum(counts, SAMPLES_PER_TRIANGLE))
    u, v = rng.random((2, len(triangles)))
    root = np.sqrt(u)
    return triangles, np.stack([1 - root, root * (1 - v), root * v], axis=1)


def occlusion(
    tree: BVHTree, points: np.ndarray, normals: np.ndarray, reach: float, rng: np.random.Generator, *, ground: bool
) -> tuple[np.ndarray, np.ndarray]:
    """How much is blocked around each point, from 0 to 1, and whether the point is inside of something."""
    # Two directions along the surface at each point, turned at random so the rays don't line up.
    helper = np.where(np.abs(normals[:, :1]) < 0.9, [[1.0, 0.0, 0.0]], [[0.0, 1.0, 0.0]])
    side = np.cross(normals, helper)
    side /= np.linalg.norm(side, axis=1, keepdims=True)
    other = np.cross(normals, side)
    turn = rng.random((len(points), 1)) * math.tau
    side, other = np.cos(turn) * side + np.sin(turn) * other, np.cos(turn) * other - np.sin(turn) * side
    directions = np.einsum("rk,kpc->prc", hemisphere(RAYS), np.stack([side, other, normals]))

    blocked = np.zeros(len(points))
    buried = np.zeros(len(points), bool)
    cast = tree.ray_cast
    for index, (point, rays) in enumerate(zip(points.tolist(), directions.tolist(), strict=True)):
        total = 0.0
        inside = 0
        for ray in rays:
            _, normal, _, distance = cast(point, ray)
            if distance is not None:
                total += max(1 - distance / reach, 0.0)
                inside += normal[0] * ray[0] + normal[1] * ray[1] + normal[2] * ray[2] > 0
            if ground and (distance is None or distance > reach) and ray[1] * reach < -point[1]:
                total += GROUND_WEIGHT * (1 - max(point[1], 0.0) / (-ray[1] * reach))
        blocked[index] = total / RAYS
        buried[index] = inside > BURIED * RAYS
    return blocked, buried


def fit_vertices(
    triangles: np.ndarray, samples: np.ndarray, weights: np.ndarray, near: np.ndarray, values: np.ndarray
) -> np.ndarray:
    """The value for each vertex with which the surface between them comes closest to the samples on it. Simply taking
    what's measured at the vertices would let a corner that's hidden inside of another part darken a whole wall."""
    count = triangles.max() + 1
    corners = triangles[samples]
    edges = np.concatenate([triangles[:, [0, 1]], triangles[:, [1, 2]], triangles[:, [2, 0]]])
    # Just enough to even out what too few samples say, and to give what has none of its own the same as next to it.
    stiffness = 0.02 * np.tile(np.bincount(samples, weights, len(triangles)), 3) + 1e-6
    average = np.average(values, weights=weights)

    def add_up(at: np.ndarray, amounts: np.ndarray) -> np.ndarray:
        return np.bincount(at.ravel(), amounts.ravel(), count)

    def apply(x: np.ndarray) -> np.ndarray:
        across = (x[corners] * near).sum(axis=1) * weights
        pull = (x[edges[:, 0]] - x[edges[:, 1]]) * stiffness
        return add_up(corners, near * across[:, None]) + add_up(edges, np.stack([pull, -pull], axis=1)) + 1e-9 * x

    diagonal = add_up(corners, near**2 * weights[:, None]) + add_up(edges, np.stack([stiffness, stiffness], axis=1))
    diagonal += 1e-9
    result = np.full(count, average)
    residual = add_up(corners, near * (values * weights)[:, None]) + 1e-9 * average - apply(result)
    step = residual / diagonal
    direction = step
    energy = residual @ step
    start = energy
    for _ in range(400):
        if energy <= 1e-10 * start:
            break
        pushed = apply(direction)
        length = energy / (direction @ pushed)
        result = result + length * direction
        residual = residual - length * pushed
        step = residual / diagonal
        energy, previous = residual @ step, energy
        direction = step + energy / previous * direction
    return result


# How a triangle with corners 0, 1 and 2 and the middles 3 (of 0-1), 4 (of 1-2) and 5 (of 2-0) is split up, by which of
# its sides are: 1 for the first, 2 for the second and 4 for the third, added up.
SPLITS = {
    1: ((0, 3, 2), (3, 1, 2)),
    2: ((0, 1, 4), (0, 4, 2)),
    4: ((0, 1, 5), (5, 1, 2)),
    3: ((3, 1, 4), (0, 3, 4), (0, 4, 2)),
    6: ((5, 4, 2), (0, 1, 4), (0, 4, 5)),
    5: ((0, 3, 5), (3, 1, 2), (3, 2, 5)),
    7: ((0, 3, 5), (3, 1, 4), (5, 4, 2), (3, 4, 5)),
}
# How close each of those six is to the three corners.
SPLIT_POINTS = np.array([[1, 0, 0], [0, 1, 0], [0, 0, 1], [0.5, 0.5, 0], [0, 0.5, 0.5], [0.5, 0, 0.5]])


class Surface:
    """All of a model's triangles, with the points on them that the shade was measured at."""

    def __init__(self, parts: list[dict[str, np.ndarray]], triangles: np.ndarray, owners: np.ndarray) -> None:
        self.attributes = {name: np.concatenate([part[name] for part in parts]) for name in parts[0]}
        self.triangles = triangles
        # Which primitive each vertex belongs to.
        self.owners = owners

    def sides(self, positions: np.ndarray) -> np.ndarray:
        """A number for each side of each triangle, which is the same for all that are in the same place."""
        pairs = np.sort(positions[np.stack([self.triangles, np.roll(self.triangles, -1, axis=1)], axis=2)], axis=2)
        return pairs[..., 0] * (positions.max() + 1) + pairs[..., 1]

    def split(self, divide: np.ndarray, samples: np.ndarray, near: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        """Split the sides that `divide` says, and return which triangle each sample is on now and where on it."""
        starts, ends = self.triangles, np.roll(self.triangles, -1, axis=1)
        pairs = np.sort(np.stack([starts[divide], ends[divide]], axis=1), axis=1)
        pairs, which = np.unique(pairs, axis=0, return_inverse=True)
        middles = np.zeros_like(self.triangles)
        middles[divide] = which.ravel() + len(self.owners)
        six = np.concatenate([self.triangles, middles], axis=1)
        self.owners = np.concatenate([self.owners, self.owners[pairs[:, 0]]])
        for name, values in self.attributes.items():
            self.attributes[name] = np.concatenate([values, values[pairs].mean(axis=1)])

        pattern = divide @ [1, 2, 4]
        kept = pattern == 0
        triangles = [self.triangles[kept]]
        renumbered = np.cumsum(kept) - 1
        new_samples, new_near = renumbered[samples], near.copy()
        count = len(triangles[0])
        for number, children in SPLITS.items():
            parents = np.flatnonzero(pattern == number)
            order = np.zeros(len(pattern), int)
            order[parents] = np.arange(len(parents))
            here = np.flatnonzero(pattern[samples] == number)
            best = np.full(len(here), -np.inf)
            for child in children:
                triangles.append(six[parents][:, child])
                inside = near[here] @ np.linalg.inv(SPLIT_POINTS[list(child)])
                better = inside.min(axis=1) > best
                best = np.where(better, inside.min(axis=1), best)
                new_samples[here[better]] = count + order[samples[here[better]]]
                new_near[here[better]] = inside[better]
                count += len(parents)
        self.triangles = np.concatenate(triangles)
        return new_samples, new_near


def glows(gltf: dict[str, Any], primitive: dict[str, Any]) -> bool:
    """Whether the primitive gives light itself, so that nothing around it makes it darker."""
    material = gltf["materials"][primitive["material"]] if "material" in primitive else {}
    return max(material.get("emissiveFactor", [0])) > 0


def same(rows: np.ndarray) -> np.ndarray:
    """A number for each row, which is the same for all rows that are equal."""
    return np.unique(rows.astype(np.int64), axis=0, return_inverse=True)[1].ravel()


def shade_model(path: Path) -> bool:
    """Shade the model in the file at `path`, and return whether it wasn't already."""
    glb = Glb(path)
    extras = glb.gltf["asset"].setdefault("extras", {})
    if MARK in extras:
        return False
    extras[MARK] = True

    # Put everything together in the model's own space.
    primitives = placed_primitives(glb.gltf)
    parts, triangles, owners = [], [], []
    first = 0
    for number, (primitive, transform) in enumerate(primitives):
        attributes = primitive["attributes"]
        unknown = attributes.keys() - {"POSITION", "NORMAL", "TEXCOORD_0", "COLOR_0"}
        if unknown:
            raise ValueError(f"{path} has vertex attributes this can't split up: {unknown}")
        points = glb.read(attributes["POSITION"])
        colors = np.ones((len(points), 4))
        if "COLOR_0" in attributes:
            own = glb.read(attributes["COLOR_0"])
            colors[:, : own.shape[1]] = own
        parts.append(
            {
                "position": points @ transform[:3, :3].T + transform[:3, 3],
                "normal": glb.read(attributes["NORMAL"]) @ np.linalg.inv(transform[:3, :3]),
                "texture": glb.read(attributes["TEXCOORD_0"])
                if "TEXCOORD_0" in attributes
                else np.zeros((len(points), 2)),
                "color": colors,
            }
        )
        triangles.append(glb.read(primitive["indices"]).reshape(-1, 3).astype(int) + first)
        owners.append(np.full(len(points), number))
        first += len(points)
    surface = Surface(parts, np.concatenate(triangles), np.concatenate(owners))
    position = surface.attributes["position"]
    size = np.ptp(position, axis=0).max()
    reach = min(REACH * size, LONGEST_REACH)

    # Slivers without any area have no side that faces out, and can't be seen.
    corners = position[surface.triangles]
    faces = np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
    areas = np.linalg.norm(faces, axis=1) / 2
    solid = areas > 1e-12 * size**2
    surface.triangles, corners, faces, areas = surface.triangles[solid], corners[solid], faces[solid], areas[solid]
    faces /= 2 * areas[:, None]

    # Measure how much is blocked all over it.
    rng = np.random.default_rng(1)
    samples, near = sample_points(corners, areas, rng)
    points = np.einsum("sc,scd->sd", near, corners[samples])
    stands = abs(position[:, 1].min()) < STANDS_WITHIN
    tree = BVHTree.FromPolygons(position.tolist(), surface.triangles.tolist(), all_triangles=True)
    out = faces[samples]
    blocked, buried = occlusion(tree, points + out * 1e-4 * size, out, reach, rng, ground=stands)
    # Some triangles face into the model, or into the thin board they're one side of. They're drawn from both sides, so
    # it's the other side that's seen.
    back = np.flatnonzero(buried | (blocked > BLOCKED))
    if len(back):
        behind, hidden = occlusion(tree, points[back] - out[back] * 1e-4 * size, -out[back], reach, rng, ground=stands)
        turned = ~hidden & (buried[back] | (behind < blocked[back]))
        blocked[back] = np.where(turned, behind, blocked[back])
        buried[back] &= ~turned
    weights = (areas / np.bincount(samples, minlength=len(areas)))[samples] / areas.mean()
    weights = np.where(buried, 1e-3 * weights, weights)

    # Find the shade for each vertex, and split the triangles that it's too far off on.
    rounds = 0 if f"{path.parent.name}/{path.stem}" in NEVER_SPLIT else ROUNDS
    for attempt in range(rounds + 1):
        position, normal = surface.attributes["position"], surface.attributes["normal"]
        normal = normal / np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-9)
        places = np.rint(position / (1e-4 * size))
        # Vertices that are only apart because the material changes there get the same shade.
        joined = same(np.concatenate([places, np.rint(normal * 8)], axis=1))
        together = joined[surface.triangles]
        fitted = fit_vertices(together, samples, weights, near, blocked)
        if attempt == rounds:
            break
        off = (fitted[together[samples]] * near).sum(axis=1) - blocked
        seen = np.bincount(samples, ~buried, len(together))
        spread = np.sqrt(np.bincount(samples, off**2 * ~buried, len(together)) / np.maximum(seen, 1))
        corners = position[surface.triangles]
        lengths = np.linalg.norm(np.roll(corners, -1, axis=1) - corners, axis=2)
        longest = lengths.max(axis=1, keepdims=True)
        wanted = (spread > TOLERANCE) & (seen >= 8)
        divide = wanted[:, None] & (lengths > 0.7 * longest) & (lengths > 2 * SHORTEST_SIDE * reach)
        if not divide.any():
            break
        # A side is split in every triangle that has it, so that no cracks open up.
        sides = surface.sides(same(places))
        samples, near = surface.split(np.isin(sides, sides[divide]), samples, near)
    shade = np.clip(1 - STRENGTH * fitted, DARKEST, 1)[joined]
    glowing = np.array([glows(glb.gltf, primitive) for primitive, _ in primitives])[surface.owners]
    surface.attributes["color"][:, :3] *= np.where(glowing, 1, shade)[:, None]

    for number, (primitive, transform) in enumerate(primitives):
        own = np.flatnonzero(surface.owners == number)
        renumbered = np.zeros(len(surface.owners), int)
        renumbered[own] = np.arange(len(own))
        about = primitive["attributes"]
        places = (position[own] - transform[:3, 3]) @ np.linalg.inv(transform[:3, :3]).T
        about["POSITION"] = glb.add(places.astype("<f4"), "VEC3", bounds=True)
        directions = normal[own] @ transform[:3, :3]
        directions /= np.maximum(np.linalg.norm(directions, axis=1, keepdims=True), 1e-9)
        about["NORMAL"] = glb.add(directions.astype("<f4"), "VEC3")
        if "TEXCOORD_0" in about:
            about["TEXCOORD_0"] = glb.add(surface.attributes["texture"][own].astype("<f4"), "VEC2")
        if "COLOR_0" in about or not glows(glb.gltf, primitive):
            # Shade alone is never so dark that it needs the finer steps that a dark colour does.
            kind = np.dtype("<u2" if "COLOR_0" in about else "u1")
            colors = np.rint(surface.attributes["color"][own] * np.iinfo(kind).max).astype(kind)
            about["COLOR_0"] = glb.add(colors, "VEC4", normalized=True)
        mine = surface.triangles[surface.owners[surface.triangles[:, 0]] == number]
        kind = "<u2" if len(own) < 65535 else "<u4"
        primitive["indices"] = glb.add(renumbered[mine].reshape(-1, 1).astype(kind), "SCALAR", target=34963)
    glb.write(path)
    return True


def main() -> None:
    arguments = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    parser = argparse.ArgumentParser(prog="shade_models.py", description=__doc__.split("\n\n")[0])
    parser.add_argument("files", nargs="*", type=Path)
    parser.add_argument("--all", action="store_true", help=f"every model in {MODELS_DIR.relative_to(REPO_ROOT)}")
    options = parser.parse_args(arguments)
    files = sorted(MODELS_DIR.rglob("*.glb")) if options.all else options.files
    if not files:
        parser.error("name the files to shade, or use --all")
    for file in files:
        print(f"{'shaded' if shade_model(file) else 'was already shaded'}: {file}", flush=True)


if __name__ == "__main__":
    main()
