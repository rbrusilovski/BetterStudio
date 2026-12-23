"""What mesh.inspect runs inside Blender: opens a .blend file and describes its meshes as JSON.

Started by betterstudio_toolkit::blender, which writes this file into a private folder with
request.json, and reads result.json from there. Nothing goes through stdout, where Blender writes too.

- The scripts a .blend file carries never run: Blender is started with them off, and the file is
  opened with use_scripts=False too.
- Nothing here saves. The scene is only changed in memory.
- It never looks at a picture's path. BetterStudio does that, inside the project only.
"""

import gzip
import hashlib
import json
import math
import os
import re
import sys

import bpy
import numpy

# How many faces or edges a fault names. It always gives their full number.
MOST_NAMED = 10
# How many corners are worked on at once, so a big mesh doesn't need its size in memory many times.
CORNERS_AT_ONCE = 1_000_000
# How far a 32-bit coordinate can be off by rounding, as a part of its size, with room for a few of them.
ROUNDING = 2.0 ** -22


class Refused(Exception):
    """The file can't be inspected as asked. Not a bug."""

    def __init__(self, reason, **more):
        super().__init__(reason)
        self.answer = {"refused": {"reason": reason, **more}}


# ---- values

def text(value):
    """A name or path as valid UTF-8: a .blend file can hold any bytes there."""
    return value.encode("utf-8", "surrogateescape").decode("utf-8", "replace")


def number(value):
    """The shortest number that is the same 32-bit float, which is all Blender keeps."""
    return float(str(numpy.float32(value))) + 0.0


def numbers(values):
    """The values, or None if one isn't a finite number, which JSON can't hold."""
    values = [number(v) for v in values]
    return values if all(math.isfinite(v) for v in values) else None


def rows(matrix):
    found = [numbers(row) for row in matrix]
    return None if None in found else found


def read(items, name, kind, width=1):
    """One property of every item, as a numpy array."""
    values = numpy.empty(len(items) * width, dtype=kind)
    items.foreach_get(name, values)
    return values.reshape(-1, width) if width > 1 else values


# ---- the file

def blend_version(path):
    """The Blender version in a .blend file's header, as (major, minor), or None if it has no such header."""
    with open(path, "rb") as file:
        start = file.read(4)
        file.seek(0)
        try:
            if start == b"\x28\xb5\x2f\xfd":
                import zstandard
                head = zstandard.ZstdDecompressor().stream_reader(file).read(32)
            elif start[:2] == b"\x1f\x8b":
                head = gzip.GzipFile(fileobj=file).read(32)
            else:
                head = file.read(32)
        except Exception:
            return None
    # "BLENDER-v405" until Blender 5, then "BLENDER17-01v0502".
    found = re.match(rb"BLENDER(?:[-_][vV](\d)(\d\d)|\d\d-\d\d[vV](\d\d)(\d\d))", head)
    if not found:
        return None
    major, minor = (n for n in found.groups() if n is not None)
    return int(major), int(minor)


def open_blend(path):
    version = blend_version(path)
    if version is None:
        raise Refused("not_a_blend")
    # Blender opens a newer file, but drops what it doesn't know ("expect loss of data").
    if version > tuple(bpy.app.version[:2]):
        raise Refused("newer_file", version="%d.%d" % version)
    try:
        bpy.ops.wm.open_mainfile(filepath=path, load_ui=False, use_scripts=False)
    except RuntimeError as err:
        raise Refused("cant_open", said=text(str(err))) from err
    if bpy.data.version[:2] > bpy.app.version[:2]:
        raise Refused("newer_file", version="%d.%d" % bpy.data.version[:2])


def absolute(path, library=None):
    """Where a path stored in the file leads. "//" is the folder of the .blend file it is stored in."""
    if sys.platform != "win32" and path.startswith("//"):
        path = path.replace("\\", "/")
    return os.path.normpath(bpy.path.abspath(path, library=library))


def sha256(path):
    try:
        with open(path, "rb") as file:
            return hashlib.file_digest(file, "sha256").hexdigest()
    except OSError:
        return None


def libraries():
    """The .blend files this one links to, directly or not. A packed one is inside the file itself."""
    found = []
    for library in bpy.data.libraries:
        if not library.packed_file and not getattr(library, "is_archive", False):
            path = absolute(library.filepath)
            found.append({"filepath": stored(library.filepath), "path": text(path), "sha256": sha256(path)})
    return sorted(found, key=lambda entry: entry["path"])


def stored(path):
    """A path as the file has it, the same on every system."""
    return text(path).replace("\\", "/")


def open_with_libraries(path):
    """Opens the file, and gives the libraries it was opened with.

    Which libraries it has is only known once it is open. So it is opened again after they were hashed,
    and BetterStudio hashes them once more afterwards: what was read in between is what the hash says.
    """
    open_blend(path)
    before = libraries()
    if before:
        open_blend(path)
        if libraries() != before:
            raise Refused("file_changed")
    return before


def reads_other_files(scene):
    """Whether an object's place may come from a file that isn't tracked, such as an animation cache."""
    if bpy.data.cache_files or scene.rigidbody_world:
        return True
    if any(n.bl_idname.startswith("GeometryNodeImport") for g in bpy.data.node_groups for n in g.nodes):
        return True
    for obj in bpy.data.objects:
        for modifier in obj.modifiers:
            if modifier.type in {"FLUID", "MESH_CACHE", "MESH_SEQUENCE_CACHE"}:
                return True
            if modifier.type == "NODES" and len(modifier.bakes):
                return True
    return False


# ---- one mesh

def bounds(points):
    if not len(points):
        return None
    low, high = numbers(points.min(axis=0)), numbers(points.max(axis=0))
    return {"min": low, "max": high} if low and high else None


def world_points(points, matrix):
    matrix = numpy.array(matrix, dtype=numpy.float64)
    return points @ matrix[:3, :3].T + matrix[:3, 3]


def encloses_nothing(points, height):
    """Whether a face whose area adds up to zero really has none.

    A face that crosses itself can add up to zero too, because one half counts against the other. It does
    have an area. One that folds back on itself, or whose corners are all on one line, has none.
    """
    corners = [p for i, p in enumerate(points) if numpy.linalg.norm(p - points[i - 1]) > height]
    folded = True
    while folded and len(corners) > 2:
        folded = False
        for i in range(len(corners)):
            if numpy.linalg.norm(corners[i - 1] - corners[(i + 1) % len(corners)]) <= height:
                # Out to corner i and straight back: drop it, and one of the two it lies between.
                gone = {i, (i + 1) % len(corners)}
                corners = [c for n, c in enumerate(corners) if n not in gone]
                folded = True
                break
    if len(corners) < 3:
        return True
    corners = numpy.array(corners)
    away = corners - corners[0]
    lengths = numpy.linalg.norm(away, axis=1)
    along = away[lengths.argmax()] / lengths.max()
    return bool(numpy.linalg.norm(numpy.cross(away, along), axis=1).max() <= height)


def zero_area_faces(points, starts, totals, corners):
    """The faces with no area, as far as 32-bit coordinates can tell."""
    found = []
    first = 0
    while first < len(starts):
        # As many whole faces as fit.
        last = int(numpy.searchsorted(starts, starts[first] + CORNERS_AT_ONCE, side="left"))
        last = max(last, first + 1)
        begin, count = starts[first], totals[first:last]
        here = starts[first:last] - begin
        at = points[corners[begin:begin + int(count.sum())]].astype(numpy.float64)
        # Measured from each face's first corner, so a face far from the origin loses nothing.
        origin = numpy.repeat(at[here], count, axis=0)
        off = at - origin
        following = numpy.arange(1, len(at) + 1)
        following[here + count - 1] = here
        area = numpy.linalg.norm(numpy.add.reduceat(numpy.cross(off, off[following]), here), axis=1) / 2
        extent = numpy.maximum.reduceat(numpy.linalg.norm(off, axis=1), here)
        height = numpy.maximum.reduceat(numpy.abs(at).max(axis=1), here) * ROUNDING
        for face in numpy.flatnonzero(area <= extent * height):
            face_points = at[here[face]:here[face] + count[face]]
            if count[face] == 3 or encloses_nothing(face_points, 2 * height[face]):
                found.append(first + int(face))
        first = last
    return found


def crowded_edges(mesh, faces_of_corners, corner_edges):
    """The edges that belong to more than two faces, as (edge, how many faces)."""
    uses = numpy.bincount(corner_edges, minlength=len(mesh.edges))
    many = uses[corner_edges] > 2
    # A face that runs along an edge twice still counts once.
    pairs = numpy.unique(numpy.stack([corner_edges[many], faces_of_corners[many]], axis=1), axis=0)
    edges, faces = numpy.unique(pairs[:, 0], return_counts=True)
    return [(int(e), int(n)) for e, n in zip(edges, faces) if n > 2]


def uv_layers(mesh, coordinates):
    found = []
    for layer in mesh.uv_layers:
        uv = read(layer.uv, "vector", numpy.float32, 2)
        entry = {"name": text(layer.name), "bounds": bounds(uv)}
        if coordinates:
            entry["uv"] = (numpy.round(uv.astype(numpy.float64), 6) + 0.0).tolist()
            if not numpy.isfinite(uv).all():
                entry["uv"] = [numbers(pair) for pair in uv]
        found.append(entry)
    return found


def describe_mesh(mesh, coordinates):
    """What is the same for every object that uses this mesh."""
    points = read(mesh.vertices, "co", numpy.float32, 3)
    starts = read(mesh.polygons, "loop_start", numpy.int32)
    totals = read(mesh.polygons, "loop_total", numpy.int32)
    corners = read(mesh.loops, "vertex_index", numpy.int32)
    corner_edges = read(mesh.loops, "edge_index", numpy.int32)
    faults = []
    if len(starts):
        flat = zero_area_faces(points, starts, totals, corners)
        if flat:
            faults.append({"kind": "zero_area_faces", "count": len(flat), "faces": flat[:MOST_NAMED]})
        crowded = crowded_edges(mesh, numpy.repeat(numpy.arange(len(starts)), totals), corner_edges)
        if crowded:
            named = [{"edge": e, "vertices": list(mesh.edges[e].vertices), "faces": n} for e, n in crowded[:MOST_NAMED]]
            faults.append({"kind": "edges_with_many_faces", "count": len(crowded), "edges": named})
        if not len(mesh.uv_layers):
            faults.append({"kind": "missing_uvs"})
    return {
        "points": points,
        "materials_of_faces": read(mesh.polygons, "material_index", numpy.int32),
        "faults": faults,
        "bad_numbers": not numpy.isfinite(points).all(),
        "facts": {
            "mesh": text(mesh.name),
            "bounds_local": bounds(points),
            "vertices": len(points),
            "faces": len(starts),
            "triangles": int((totals - 2).sum()),
            "uv_layers": uv_layers(mesh, coordinates),
        },
    }


# ---- the scene

def place_every_object(scene, objects):
    """Has Blender work out where every object is.

    It leaves out the ones that are hidden or in an excluded collection, and then their matrix is just the
    default one. An object that another depends on is always worked out, so some are added, in memory only,
    that depend on all of them. Each takes a few: Blender's time grows with the square of that number.
    """
    for first in range(0, len(objects), 50):
        helper = bpy.data.objects.new("BetterStudio", None)
        scene.collection.objects.link(helper)
        for obj in objects[first:first + 50]:
            constraint = helper.constraints.new("COPY_LOCATION")
            constraint.target = obj
            constraint.influence = 0
    bpy.context.view_layer.update()


def own_scale(obj):
    return [a * b for a, b in zip(obj.scale, obj.delta_scale)]


def negative_scale(obj):
    """The object's scale if it is negative.

    A child of a mirrored object is mirrored too, but the fault is its parent's. It is the child's only when
    nothing above it explains it, such as with a constraint.
    """
    scale = own_scale(obj)
    if min(scale) < 0:
        return scale
    if obj.type != "MESH" or obj.matrix_world.determinant() >= 0:
        return None
    above = obj.parent
    while above:
        if min(own_scale(above)) < 0:
            return None
        above = above.parent
    return scale


def node_trees(tree, seen):
    """A node tree and every group used in it."""
    if tree is None or tree in seen:
        return
    seen.append(tree)
    for node in tree.nodes:
        if node.type == "GROUP":
            node_trees(node.node_tree, seen)


def input_value(node, name):
    """A shader input's own value, or None if there is no such node or something is linked to it."""
    if node is None or node.inputs[name].is_linked:
        return None
    value = node.inputs[name].default_value
    return number(value) if isinstance(value, float) else numbers(value)


def image_paths(image):
    path = image.filepath
    if not path:
        return []
    if image.source != "TILED":
        paths = [path]
    else:
        paths = []
        for tile in image.tiles:
            u, v = (tile.number - 1001) % 10 + 1, (tile.number - 1001) // 10 + 1
            paths.append(path.replace("<UDIM>", str(tile.number)).replace("<UVTILE>", f"u{u}_v{v}"))
    return [text(absolute(p, image.library)) for p in paths]


class Listed:
    """Materials or images, each described once, in the order they are first met."""

    def __init__(self, describe):
        self.describe = describe
        self.places = {}
        self.entries = []

    def add(self, block):
        if block not in self.places:
            described = self.describe(block)
            self.places[block] = len(self.entries)
            self.entries.append(described)
        return self.places[block]


def describe_image(image):
    # A picture made in Blender (GENERATED) or a render (VIEWER) has no file.
    return {
        "name": text(image.name),
        "filepath": stored(image.filepath),
        "packed": bool(image.packed_file or len(image.packed_files)),
        "has_file": image.source not in {"GENERATED", "VIEWER"},
        "paths": image_paths(image),
    }


def describe_material(material, images):
    top = material.node_tree
    trees = []
    node_trees(top, trees)
    nodes = [node for tree in trees for node in tree.nodes]
    used = [n.image for n in nodes if n.bl_idname in {"ShaderNodeTexImage", "ShaderNodeTexEnvironment"} and n.image]
    own = list(top.nodes) if top else []
    bsdf = next((n for n in own if n.bl_idname == "ShaderNodeBsdfPrincipled"), None)
    pictures = {"ShaderNodeTexImage", "ShaderNodeTexEnvironment", "ShaderNodeTexCoord"}
    return {
        "name": text(material.name),
        "nodes": sorted(n.bl_idname for n in own),
        "procedural": any(n.bl_idname.startswith("ShaderNodeTex") and n.bl_idname not in pictures for n in nodes),
        "base_color": input_value(bsdf, "Base Color"),
        "metallic": input_value(bsdf, "Metallic"),
        "roughness": input_value(bsdf, "Roughness"),
        "image_places": sorted({images.add(image) for image in used}),
    }


def describe_object(obj, meshes, materials, coordinates):
    name = text(obj.name)
    matrix = rows(obj.matrix_world)
    entry = {
        "name": name,
        "type": obj.type,
        "library": stored(obj.library.filepath) if obj.library else None,
        "parent": text(obj.parent.name) if obj.parent else None,
        "location": numbers(obj.location),
        "rotation_euler_deg": numbers(math.degrees(a) for a in obj.rotation_euler),
        "rotation_mode": obj.rotation_mode,
        "scale": numbers(obj.scale),
        "matrix_parent_inverse": rows(obj.matrix_parent_inverse),
        "matrix_world": matrix,
    }
    described = {"object": entry, "mesh": None, "faults": [], "material_places": [], "not_inspected": None}
    if obj.is_missing or (obj.data and obj.data.is_missing):
        described["not_inspected"] = "It is linked from a file that isn't there, or that no longer has it."
        return described
    if obj.instance_type == "COLLECTION" and obj.instance_collection:
        collection = text(obj.instance_collection.name)
        described["not_inspected"] = f"It shows the collection {collection!r}. What is in that wasn't inspected."
    if matrix is None:
        described["not_inspected"] = "Its place isn't made of finite numbers."
    if obj.type == "MESH":
        mesh = obj.data
        if mesh not in meshes:
            meshes[mesh] = describe_mesh(mesh, coordinates)
        found = meshes[mesh]
        slots = [slot.material for slot in obj.material_slots]
        per_material = {}
        for slot, count in enumerate(numpy.bincount(numpy.maximum(found["materials_of_faces"], 0))):
            if count and slot < len(slots) and slots[slot]:
                key = text(slots[slot].name)
                per_material[key] = per_material.get(key, 0) + int(count)
        if found["bad_numbers"]:
            described["not_inspected"] = "Some of its vertices aren't at finite numbers."
        world = None if matrix is None or found["bad_numbers"] else world_points(found["points"], obj.matrix_world)
        described["mesh"] = {
            **found["facts"],
            "bounds_world": None if world is None else bounds(world),
            "mirrored": obj.matrix_world.determinant() < 0,
            "material_slots": [text(m.name) if m else None for m in slots],
            "faces_per_material": per_material,
            "modifiers": [m.type for m in obj.modifiers],
        }
        described["faults"] = [{"object": name, **fault} for fault in found["faults"]]
        described["material_places"] = sorted({materials.add(m) for m in slots if m})
    scale = negative_scale(obj)
    if scale:
        described["faults"].append({"object": name, "kind": "negative_scale", "scale": numbers(scale)})
    return described


def describe(request, found_libraries):
    scene = bpy.context.scene
    if request["scene"] is not None:
        scene = next((s for s in bpy.data.scenes if text(s.name) == request["scene"]), None)
        if scene is None:
            raise Refused("no_such_scene")
        bpy.context.window.scene = scene
    objects = sorted(scene.objects, key=lambda o: o.name)
    place_every_object(scene, objects)
    if request["objects"] is not None:
        names = {text(o.name) for o in objects}
        for name in request["objects"]:
            if name not in names:
                raise Refused("no_such_object", name=name)
        objects = [o for o in objects if text(o.name) in request["objects"]]

    warnings = []
    if bpy.app.autoexec_fail:
        warnings.append("The file has scripts. They were not run, so anything a script places may be somewhere else here")
    others = [text(s.name) for s in bpy.data.scenes if s != scene]
    if others and request["scene"] is None:
        warnings.append(f"The file has other scenes, which weren't inspected: {', '.join(map(repr, others))}")
    images = Listed(describe_image)
    materials = Listed(lambda material: describe_material(material, images))
    meshes = {}
    described = [describe_object(o, meshes, materials, request["uv_coordinates"]) for o in objects]
    units = scene.unit_settings
    return {
        "scene": text(scene.name),
        "units": {
            "system": units.system,
            "scale_length": number(units.scale_length),
            "length_unit": units.length_unit,
        },
        "objects": described,
        "materials": materials.entries,
        "images": images.entries,
        "libraries": found_libraries,
        "reads_other_files": reads_other_files(scene),
        "warnings": warnings,
    }


def main():
    folder = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(folder, "request.json"), encoding="utf-8") as file:
        request = json.load(file)
    try:
        answer = {"found": describe(request, open_with_libraries(request["file"]))}
    except Refused as refused:
        answer = refused.answer
    with open(os.path.join(folder, "result.json"), "w", encoding="utf-8") as file:
        json.dump(answer, file, allow_nan=False)


main()
