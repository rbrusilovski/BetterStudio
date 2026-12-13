"""Build the three Blender fixtures and their expected JSON (roadmap 0.6).

For each fixture: start from an empty factory scene, build it from the tables below, check it against its design
(an AssertionError lists every mismatch), save the .blend, then write <fixture>.expected.json.

  <blender> --background --factory-startup --python-exit-code 1 --python generate_fixtures.py -- --out <folder> [--only <fixture>]
"""

import argparse
import math
import os
import sys

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

from fixture_describe import describe_scene, dumps_stable  # noqa: E402

FIXTURES = ("lopsided_axes", "nested_parents", "multi_material_prop")
TOL = 1e-6
BLUE, GREEN, RED, WHITE = (0.0, 0.0, 1.0, 1.0), (0.0, 1.0, 0.0, 1.0), (1.0, 0.0, 0.0, 1.0), (1.0, 1.0, 1.0, 1.0)


# ---- building blocks

def add_box(bm, lo, hi):
    """Add a separate box shell from lo to hi. Faces wind outward and come back as -Z, +Z, -Y, +X, +Y, -X."""
    (x0, y0, z0), (x1, y1, z1) = lo, hi
    corners = ((x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0),
               (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1))
    v = [bm.verts.new(c) for c in corners]
    order = ((0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7))
    return [bm.faces.new([v[i] for i in face]) for face in order]


def cube(half):
    return (-half, -half, -half), (half, half, half)


def mesh_object(name, boxes):
    bm = bmesh.new()
    for lo, hi in boxes:
        add_box(bm, lo, hi)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def set_transform(obj, location, rotation_deg, scale):
    obj.location = location
    obj.rotation_mode = "XYZ"
    obj.rotation_euler = [math.radians(a) for a in rotation_deg]
    obj.scale = scale


def new_material(name, base_color=None, metallic=None, roughness=None):
    """A material whose node tree is just Principled BSDF -> Material Output (Blender 5.x has no use_nodes)."""
    material = bpy.data.materials.new(name)
    tree = material.node_tree
    if tree is None:
        raise RuntimeError(f"Blender gave material {name} no node tree")
    tree.nodes.clear()
    output = tree.nodes.new("ShaderNodeOutputMaterial")
    output.location = (300, 0)
    bsdf = tree.nodes.new("ShaderNodeBsdfPrincipled")
    tree.links.new(bsdf.outputs["BSDF"], output.inputs["Surface"])
    if base_color is not None:
        bsdf.inputs["Base Color"].default_value = base_color
        material.diffuse_color = base_color  # so the Solid viewport shows the same colour
    if metallic is not None:
        bsdf.inputs["Metallic"].default_value = metallic
    if roughness is not None:
        bsdf.inputs["Roughness"].default_value = roughness
    return material, tree, bsdf


# ---- lopsided_axes: 1 unit = 1 m, Z up; no text, so the axes are told apart by length, cube count, colour, name

AXES = (  # axis index, length, marker cubes, material, colour
    (0, 1, 1, "Axis_X_Red", RED),
    (1, 2, 2, "Axis_Y_Green", GREEN),
    (2, 3, 3, "Axis_Z_Blue", BLUE),
)


def along(axis, start, end, half):
    lo, hi = [-half] * 3, [half] * 3
    lo[axis], hi[axis] = start, end
    return tuple(lo), tuple(hi)


def build_lopsided_axes():
    lopsided = mesh_object("Lopsided", [((0, 0, 0), (2, 1, 0.5)), ((1.5, 0.5, 0.5), (2, 1, 2)), ((0, -0.5, 0), (0.5, 0, 0.25))])
    lopsided.location = (1, 2, 0)
    lopsided.data.materials.append(new_material("Lopsided_Grey", (0.5, 0.5, 0.5, 1.0))[0])
    for axis, length, cubes, material, colour in AXES:
        boxes = [along(axis, 0, length, 0.025)]
        boxes += [along(axis, length + 0.15 * k, length + 0.15 * k + 0.1, 0.05) for k in range(cubes)]
        obj = mesh_object("Axis_" + "XYZ"[axis], boxes)
        obj.data.materials.append(new_material(material, colour)[0])


# ---- nested_parents: identity parent inverse everywhere except Inverse_Child

NESTED = (  # name, parent, location, rotation XYZ (degrees), scale, cube half-size (None: an Empty)
    ("Root", None, (2, 0, 0), (0, 0, 45), (1, 1, 1), None),
    ("Child_A", "Root", (0, 1, 0), (30, 0, 0), (1, 2, 0.5), 0.5),
    ("Child_B", "Child_A", (0, 0, 1), (0, 0, 0), (-1, 1, 1), 0.5),
    ("Leaf", "Child_B", (0.5, 0, 0), (0, 90, 0), (1, 1, 1), 0.25),
    ("Inverse_Child", "Root", (3, 0, 0), (0, 0, 0), (1, 1, 1), 0.25),
)


def build_nested_parents():
    objects = {}
    for name, parent, location, rotation, scale, half in NESTED:
        if half is None:
            obj = bpy.data.objects.new(name, None)
            obj.empty_display_type = "PLAIN_AXES"
            obj.empty_display_size = 0.5
            bpy.context.scene.collection.objects.link(obj)
        else:
            obj = mesh_object(name, [cube(half)])
        if parent:
            obj.parent = objects[parent]
        set_transform(obj, location, rotation, scale)
        objects[name] = obj
    bpy.context.view_layer.update()
    objects["Inverse_Child"].matrix_parent_inverse = objects["Root"].matrix_world.inverted()


# ---- multi_material_prop: a crate with three materials, one image texture and one procedural texture

LABEL_PATH = "//textures/fixture_label.png"
LABEL_SIZE = 64
CRATE_FACE_SLOTS = (1, 1, 0, 0, 2, 0)  # -Z, +Z metal; -Y, +X wood; +Y label; -X wood (slots: Wood, Metal, Label)
FACE_UVS = ((0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0))
LABEL_LOOP = ((0.5, 0.5, -0.5), (-0.5, 0.5, -0.5), (-0.5, 0.5, 0.5), (0.5, 0.5, 0.5))  # reads upright from +Y


def label_pixels():
    pixels = []
    for y in range(LABEL_SIZE):  # row 0 is the bottom, in Blender's pixel order
        for x in range(LABEL_SIZE):
            if y < 8:
                pixels.extend(BLUE)
            elif y >= 48 and x < 16:
                pixels.extend(RED)
            else:
                pixels.extend(WHITE)
    return pixels


def label_image():
    image = bpy.data.images.new("fixture_label", LABEL_SIZE, LABEL_SIZE, alpha=True, float_buffer=False)
    image.pixels[:] = label_pixels()
    os.makedirs(bpy.path.abspath("//textures"), exist_ok=True)
    image.filepath_raw = LABEL_PATH
    image.file_format = "PNG"
    image.save()
    image.source = "FILE"
    image.reload()  # read back what is on disk, so the JSON's pixel hash is the PNG's
    return image


def build_multi_material_prop():
    wood, wood_tree, wood_bsdf = new_material("Crate_Wood", roughness=0.8)
    noise = wood_tree.nodes.new("ShaderNodeTexNoise")
    noise.location = (-300, 0)
    noise.inputs["Scale"].default_value = 5.0
    noise.inputs["Detail"].default_value = 2.0
    wood_tree.links.new(noise.outputs["Color"], wood_bsdf.inputs["Base Color"])
    metal = new_material("Crate_Metal", (0.8, 0.8, 0.8, 1.0), metallic=1.0, roughness=0.3)[0]
    label, label_tree, label_bsdf = new_material("Crate_Label", roughness=0.5)
    texture = label_tree.nodes.new("ShaderNodeTexImage")
    texture.location = (-300, 0)
    texture.image = label_image()
    label_tree.links.new(texture.outputs["Color"], label_bsdf.inputs["Base Color"])

    bm = bmesh.new()
    uv = bm.loops.layers.uv.new("UVMap")
    for face, slot in zip(add_box(bm, *cube(0.5)), CRATE_FACE_SLOTS):
        face.material_index = slot
        for loop, coord in zip(face.loops, FACE_UVS):
            loop[uv].uv = coord
    mesh = bpy.data.meshes.new("Crate")
    bm.to_mesh(mesh)
    bm.free()
    for material in (wood, metal, label):
        mesh.materials.append(material)
    bpy.context.scene.collection.objects.link(bpy.data.objects.new("Crate", mesh))


# ---- design checks: each one lists what's wrong instead of stopping at the first

def close(a, b, tol=TOL):
    a, b = list(a), list(b)
    return len(a) == len(b) and all(abs(x - y) <= tol for x, y in zip(a, b))


def flat(rows):
    return [v for row in rows for v in row]


def bounds(obj, world):
    points = [(obj.matrix_world @ v.co) if world else v.co for v in obj.data.vertices]
    return [min(p[i] for p in points) for i in range(3)], [max(p[i] for p in points) for i in range(3)]


def expect_mesh(errors, name, local=None, world=None, vertices=None, faces=None):
    obj = bpy.data.objects[name]
    for label, want, is_world in (("local", local, False), ("world", world, True)):
        if want is not None:
            got = bounds(obj, is_world)
            if not (close(got[0], want[0]) and close(got[1], want[1])):
                errors.append(f"{name} {label} bounds {got} != {want}")
    if vertices is not None and len(obj.data.vertices) != vertices:
        errors.append(f"{name} has {len(obj.data.vertices)} vertices, not {vertices}")
    if faces is not None and len(obj.data.polygons) != faces:
        errors.append(f"{name} has {len(obj.data.polygons)} faces, not {faces}")


def check_lopsided_axes(errors):
    expect_mesh(errors, "Lopsided", local=((0, -0.5, 0), (2, 1, 2)), world=((1, 1.5, 0), (3, 3, 2)), vertices=24, faces=18)
    for name, axis, top, vertices, faces in (("Axis_X", 0, 1.1, 16, 12), ("Axis_Y", 1, 2.25, 24, 18), ("Axis_Z", 2, 3.4, 32, 24)):
        lo, hi = [-0.05] * 3, [0.05] * 3
        lo[axis], hi[axis] = 0.0, top
        expect_mesh(errors, name, world=(lo, hi), vertices=vertices, faces=faces)


def lrs(location, rotation_deg, scale):
    return Matrix.LocRotScale(Vector(location), Euler([math.radians(a) for a in rotation_deg], "XYZ"), Vector(scale))


def check_nested_parents(errors):
    world = {}
    for name, parent, location, rotation, scale, _ in NESTED:
        local = lrs(location, rotation, scale)
        if parent is None:
            world[name] = local
        elif name == "Inverse_Child":
            world[name] = world[parent] @ world[parent].inverted() @ local
        else:
            world[name] = world[parent] @ local
    for name, want in world.items():
        obj = bpy.data.objects[name]
        if not close(flat(obj.matrix_world), flat(want)):
            errors.append(f"{name} matrix_world differs from the table's product")
        inverse = world["Root"].inverted() if name == "Inverse_Child" else Matrix.Identity(4)
        if not close(flat(obj.matrix_parent_inverse), flat(inverse)):
            errors.append(f"{name} matrix_parent_inverse is wrong")
    if not close(bpy.data.objects["Inverse_Child"].matrix_world.translation, (3, 0, 0)):
        errors.append("Inverse_Child's world translation isn't (3, 0, 0)")
    if not bpy.data.objects["Child_B"].matrix_world.determinant() < 0:
        errors.append("Child_B's world matrix should have a negative determinant")


def check_multi_material_prop(errors):
    description = describe_scene("multi_material_prop")
    crate_entry = next(o for o in description["objects"] if o["name"] == "Crate")
    if crate_entry["faces_per_material"] != {"Crate_Wood": 3, "Crate_Metal": 2, "Crate_Label": 1}:
        errors.append(f"faces_per_material is {crate_entry['faces_per_material']}")
    procedural = {m["name"]: m["procedural"] for m in description["materials"]}
    if procedural != {"Crate_Wood": True, "Crate_Metal": False, "Crate_Label": False}:
        errors.append(f"procedural flags are {procedural}")

    image = bpy.data.images["fixture_label"]
    if image.filepath != LABEL_PATH:
        errors.append(f"label image path is {image.filepath!r}, not {LABEL_PATH!r}")
    if list(image.size) != [LABEL_SIZE, LABEL_SIZE] or image.channels != 4 or image.depth != 32:
        errors.append(f"label image is {list(image.size)}, {image.channels} channels, {image.depth} bits")
    else:
        pixels = image.pixels[:]
        for (x, y), want in (((0, 0), BLUE), ((63, 7), BLUE), ((0, 8), WHITE), ((0, 63), RED),
                             ((15, 48), RED), ((16, 48), WHITE), ((0, 47), WHITE), ((63, 63), WHITE)):
            i = (y * LABEL_SIZE + x) * 4
            if not close(pixels[i:i + 4], want, 0.5 / 255):
                errors.append(f"label pixel ({x}, {y}) is {pixels[i:i + 4]}, not {want}")

    mesh = bpy.data.objects["Crate"].data
    uv = mesh.uv_layers.get("UVMap")
    if uv is None:
        errors.append("Crate has no UVMap layer")
    for poly in mesh.polygons:
        if poly.normal.dot(poly.center) <= 0:
            errors.append(f"Crate face {poly.index} winds inward")
        if uv is not None and not close(flat(uv.data[i].uv for i in poly.loop_indices), flat(FACE_UVS)):
            errors.append(f"Crate face {poly.index} UVs are not (0,0) (1,0) (1,1) (0,1) in loop order")
    label_faces = [p for p in mesh.polygons if mesh.materials[p.material_index].name == "Crate_Label"]
    if len(label_faces) == 1:
        loop = flat(mesh.vertices[v].co for v in label_faces[0].vertices)
        if not close(loop, flat(LABEL_LOOP)):
            errors.append(f"label face loop is {loop}")


BUILDERS = {"lopsided_axes": build_lopsided_axes, "nested_parents": build_nested_parents,
            "multi_material_prop": build_multi_material_prop}
CHECKS = {"lopsided_axes": check_lopsided_axes, "nested_parents": check_nested_parents,
          "multi_material_prop": check_multi_material_prop}


def check_design(fixture):
    errors = []
    CHECKS[fixture](errors)
    if errors:
        raise AssertionError(f"{fixture} doesn't match its design:\n  " + "\n  ".join(errors))


# ---- generate

def remove_if_present(path):
    if os.path.exists(path):
        os.remove(path)


def generate(fixture, out):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    blend = os.path.join(out, fixture + ".blend")
    remove_if_present(blend)
    # Save the empty scene first, so "//" paths (the label texture) resolve inside the output folder.
    bpy.ops.wm.save_as_mainfile(filepath=blend, check_existing=False, compress=False)
    BUILDERS[fixture]()
    bpy.context.view_layer.update()
    check_design(fixture)
    remove_if_present(blend)  # replace the empty placeholder
    # Write only the scene and the data it uses. A full save also stores Blender's UI state, which holds local
    # paths such as the file browser's default folder (with the Windows user name). Uncompressed (Blender 5.x
    # compresses by default), so git can delta it and the file can be searched for personal data. No path remap:
    # the file goes in the same folder, and remapping would write the texture path with "\\" on Windows.
    bpy.data.libraries.write(blend, {bpy.context.scene}, path_remap="NONE", compress=False)
    with open(os.path.join(out, fixture + ".expected.json"), "w", encoding="utf-8", newline="\n") as f:
        f.write(dumps_stable(describe_scene(fixture)))
    print(f"generated {fixture}")


def parse_args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(prog="generate_fixtures.py")
    parser.add_argument("--out", required=True, help="folder for the .blend, JSON and texture files")
    parser.add_argument("--only", choices=FIXTURES, help="generate just this fixture")
    return parser.parse_args(argv)


def main():
    args = parse_args()
    out = os.path.abspath(args.out)
    os.makedirs(out, exist_ok=True)
    for fixture in [args.only] if args.only else FIXTURES:
        generate(fixture, out)


main()
