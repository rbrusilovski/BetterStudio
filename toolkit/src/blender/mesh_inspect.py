"""What mesh.inspect runs inside Blender: opens a clean copy of a .blend file and measures its meshes.

Started by betterstudio_toolkit::blender, which writes this file into a private folder with
request.json, and reads result.json and names.json from there. Nothing goes through stdout, where Blender writes too.

- What it opens is never the file itself, but the copy betterstudio_toolkit::blend makes. That has no
  scripts, paths, simulations, modifiers or pictures. The files it links to are such copies too, beside it.
- What isn't in the copy, such as the materials' nodes, BetterStudio reads itself.
- Nothing here saves. The scene is only changed in memory.
"""

import json
import math
import os

import bpy
import numpy

FOLDER = os.path.dirname(os.path.abspath(__file__))
# How many faces or edges a fault names. It always gives their full number.
MOST_NAMED = 10
# How many corners are worked on at once, so a big mesh doesn't need its size in memory many times.
CORNERS_AT_ONCE = 1_000_000
# How far a corner can be off its line because of rounding, in steps of a 32-bit number of its size.
ROUNDING = 2
# An object whose axes span less than this part of the box they would span at right angles is flat.
FLAT = 1e-5


class Refused(Exception):
    """The file can't be inspected as asked. Not a bug."""

    def __init__(self, reason, **more):
        super().__init__(reason)
        self.answer = {"refused": {"reason": reason, **more}}


# ---- values

def text(value):
    """What Blender said, as valid UTF-8: there can be a path in it, which can hold any bytes."""
    return value.encode("utf-8", "surrogateescape").decode("utf-8", "replace")


def number(value):
    """The shortest number that is the same 32-bit float, which is all Blender keeps."""
    return float(str(numpy.float32(value))) + 0.0


def finite(value):
    """The number, or None if it isn't a finite one, which JSON can't hold."""
    return number(value) if math.isfinite(value) else None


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


def item(block):
    """What BetterStudio knows something by: the number of the copy it is in, and its name's exact bytes."""
    copy = 0
    if block.library:
        copy = int(os.path.splitext(os.path.basename(block.library.filepath))[0])
    return [copy, block.name.encode().hex()]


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
        size = numpy.maximum.reduceat(numpy.abs(at).max(axis=1), here)
        height = numpy.spacing(size.astype(numpy.float32)).astype(numpy.float64) * ROUNDING
        for face in numpy.flatnonzero(area <= extent * height / 2):
            face_points = at[here[face]:here[face] + count[face]]
            if count[face] == 3 or encloses_nothing(face_points, height[face]):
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
        entry = {"name": layer.name, "bounds": bounds(uv)}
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
            "mesh": mesh.name,
            "bounds_local": bounds(points),
            "vertices": len(points),
            "faces": len(starts),
            "triangles": int((totals - 2).sum()),
            "uv_layers": uv_layers(mesh, coordinates),
        },
    }


# ---- the scene

def place_every_object(scene):
    """Has Blender work out where every object is on the frame the file was saved at.

    It leaves out the ones that are hidden, but nothing in the copy is, and no animation in it hides anything.
    """
    # A part of a frame can be stored as a negative number, which Blender doesn't take.
    time = scene.frame_current + scene.frame_subframe
    scene.frame_set(math.floor(time), subframe=time - math.floor(time))


def side(matrix):
    """Which way round a transform leaves things: 1, -1 if it mirrors them, or 0 if it leaves them flat."""
    axes = numpy.array(matrix, dtype=numpy.float64)[:3, :3]
    box = numpy.linalg.norm(axes, axis=0).prod()
    volume = numpy.linalg.det(axes)
    if not math.isfinite(volume) or abs(volume) <= box * FLAT:
        return 0
    return 1 if volume > 0 else -1


def own_scale(obj):
    return [a * b for a, b in zip(obj.scale, obj.delta_scale)]


def negative_scale(obj):
    """The object's scale if it is negative.

    One that is flat has no inside to turn out. A child of a mirrored object is mirrored too, but the fault is its parent's. It is the child's only when
    nothing above it explains it, such as with a constraint.
    """
    scale = own_scale(obj)
    way = side(obj.matrix_world)
    if way == 0:
        return None
    if min(scale) < 0:
        return scale
    if obj.type != "MESH" or way > 0:
        return None
    above = obj.parent
    while above:
        if min(own_scale(above)) < 0:
            return None
        above = above.parent
    return scale


def describe_object(obj, meshes, coordinates):
    matrix = rows(obj.matrix_world)
    found = {
        "item": item(obj),
        # Not said of an object whose data isn't in the copy, which is an empty one here.
        "type": obj.type,
        "transform": {
            "parent": obj.parent.name if obj.parent else None,
            "location": numbers(obj.location),
            "rotation_euler_deg": numbers(math.degrees(a) for a in obj.rotation_euler),
            "rotation_mode": obj.rotation_mode,
            "scale": numbers(obj.scale),
            "matrix_parent_inverse": rows(obj.matrix_parent_inverse),
            "matrix_world": matrix,
        },
        "mesh": None,
        "faults": [],
        "not_inspected": None,
    }
    if obj.is_missing or (obj.data and obj.data.is_missing):
        found["not_inspected"] = "It is linked from a file that isn't there, or that no longer has it."
        return found
    if obj.instance_type == "COLLECTION" and obj.instance_collection:
        collection = obj.instance_collection.name
        found["not_inspected"] = f"It shows the collection {collection!r}. What is in that wasn't inspected."
    if matrix is None:
        found["not_inspected"] = "Its place isn't made of finite numbers."
    if obj.type == "MESH":
        mesh = obj.data
        if mesh not in meshes:
            meshes[mesh] = describe_mesh(mesh, coordinates)
        measured = meshes[mesh]
        slots = [slot.material for slot in obj.material_slots]
        # An index past the last slot counts for none of them.
        indexes = measured["materials_of_faces"]
        indexes = numpy.where((indexes >= 0) & (indexes < len(slots)), indexes, len(slots) * (indexes >= 0))
        if measured["bad_numbers"]:
            found["not_inspected"] = "Some of its vertices aren't at finite numbers."
        world = None if matrix is None or measured["bad_numbers"] else world_points(measured["points"], obj.matrix_world)
        found["mesh"] = {
            "facts": {
                **measured["facts"],
                "bounds_world": None if world is None else bounds(world),
                "mirrored": side(obj.matrix_world) < 0,
            },
            "slots": [item(m) if m else None for m in slots],
            "faces_of_slots": numpy.bincount(indexes, minlength=len(slots) + 1)[:len(slots)].tolist(),
        }
        found["faults"] = list(measured["faults"])
    scale = negative_scale(obj)
    if scale:
        found["faults"].append({"kind": "negative_scale", "scale": numbers(scale)})
    return found


def identifiers(kind):
    """The names of a type's kinds, by the numbers files have for them."""
    return {entry.value: entry.identifier for entry in kind.bl_rna.properties["type"].enum_items}


def describe(request):
    try:
        bpy.ops.wm.open_mainfile(filepath=request["file"], load_ui=False, use_scripts=False)
    except RuntimeError as err:
        raise Refused("cant_open", said=text(str(err))) from err
    wanted = request["scene"]
    named = [s for s in bpy.data.scenes if wanted is None or s.name == wanted]
    scene = next((s for s in named if not s.library), None)
    if scene is None and named:
        raise Refused("linked_scene", name=wanted, copy=item(named[0])[0])
    if scene is None:
        raise Refused("no_such_scene")
    bpy.context.window.scene = scene
    # Asking each object for its scenes would look through every object again.
    shown = {o for s in bpy.data.scenes for o in s.objects}
    left_out = sorted(o.name for o in bpy.data.objects if not o.library and o not in shown)
    objects = sorted(scene.objects, key=lambda o: (o.name, item(o)))
    # For an answer that turns out too long: then the names are all there is.
    write("names.json", [o.name for o in objects], request["most_bytes"])
    place_every_object(scene)
    if request["objects"] is not None:
        names = {o.name for o in objects}
        for name in request["objects"]:
            if name not in names:
                raise Refused("no_such_object", name=name)
        wanted = set(request["objects"])
        objects = [o for o in objects if o.name in wanted]
    meshes = {}
    units = scene.unit_settings
    return {
        "scene": scene.name,
        "other_scenes": [s.name for s in bpy.data.scenes if s != scene],
        "in_no_scene": left_out,
        "units": {
            "system": units.system,
            "scale_length": finite(units.scale_length),
            "length_unit": units.length_unit,
        },
        "objects": [describe_object(o, meshes, request["uv_coordinates"]) for o in objects],
        "object_types": identifiers(bpy.types.Object),
        "modifier_types": identifiers(bpy.types.Modifier),
    }


def write(name, value, most):
    """Writes it as JSON, up to a little over `most` bytes. BetterStudio reads no file that is over it."""
    written = 0
    with open(os.path.join(FOLDER, name), "w", encoding="ascii") as file:
        for piece in json.JSONEncoder(allow_nan=False).iterencode(value):
            file.write(piece)
            written += len(piece)
            if written > most:
                break


def main():
    with open(os.path.join(FOLDER, "request.json"), encoding="utf-8") as file:
        request = json.load(file)
    try:
        answer = {"found": describe(request)}
    except Refused as refused:
        answer = refused.answer
    write("result.json", answer, request["most_bytes"])


main()
