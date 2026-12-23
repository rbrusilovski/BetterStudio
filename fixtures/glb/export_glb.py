"""Export the .glb fixtures and write down what each one must contain (roadmap 2E).

The three Blender fixtures are opened from ../blender and exported as they are; the others are built here. Each
<fixture>.expected.json is worked out from the Blender scene, never from the exported file, so a reader checked against
it is checked against Blender. See README.md.

  <blender> --background --factory-startup --python-exit-code 1 --python export_glb.py -- --out <folder>
"""

import argparse
import json
import math
import os
import sys
import tempfile

import bpy
from mathutils import Matrix, Vector

HERE = os.path.dirname(os.path.abspath(__file__))
BLENDER_FIXTURES = os.path.join(os.path.dirname(HERE), "blender")

# Blender is Z up; glTF is Y up. The exporter turns (x, y, z) into (x, z, -y), and so does this.
TO_GLTF = Matrix(((1, 0, 0, 0), (0, 0, 1, 0), (0, -1, 0, 0), (0, 0, 0, 1)))

# What the reader must list as not carried over: (kind of thing, its name). Written by hand from what each scene holds.
NOT_CARRIED = {
    "lopsided_axes": [],
    "nested_parents": [],
    "multi_material_prop": [],
    "awkward_prop": [
        ("animation", "Lid swing"),
        ("material", "Glow"),
        ("mesh", "Lid mesh"),
        ("mesh", "Lid mesh"),
        ("object", "Kamera"),
        ("object", "Lámpara"),
    ],
    "rigged_prop": [
        ("material", "Pixels without UVs"),
        ("mesh", "Moved box mesh"),
        ("mesh", "Scaled box mesh"),
        ("object", "Moved box"),
        ("object", "Scaled box"),
    ],
}


# ---- awkward_prop: names with spaces and other scripts, shared mesh, empty, negative scale, shear, every map we carry

def image(name, size, colour, folder):
    img = bpy.data.images.new(name, size, size, alpha=False)
    img.pixels[:] = [*colour, 1.0] * (size * size)
    img.filepath_raw = os.path.join(folder, name + ".png")
    img.file_format = "PNG"
    img.save()
    img.source = "FILE"
    return img


def material(name):
    mat = bpy.data.materials.new(name)
    tree = mat.node_tree
    tree.nodes.clear()
    output = tree.nodes.new("ShaderNodeOutputMaterial")
    bsdf = tree.nodes.new("ShaderNodeBsdfPrincipled")
    tree.links.new(bsdf.outputs["BSDF"], output.inputs["Surface"])
    return mat, tree, bsdf


def box(name, lo, hi, uvs):
    corners = [(x, y, z) for x in (lo[0], hi[0]) for y in (lo[1], hi[1]) for z in (lo[2], hi[2])]
    faces = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(corners, [], faces)
    for layer in uvs:
        data = mesh.uv_layers.new(name=layer).data
        for i, loop in enumerate(data):
            loop.uv = ((0, 0), (0.75, 0), (0.75, 0.5), (0, 0.5))[i % 4]
    mesh.update()
    return mesh


def add(name, data, parent=None, location=(0, 0, 0), rotation=(0, 0, 0), scale=(1, 1, 1)):
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    obj.parent = parent
    obj.location = location
    obj.rotation_euler = [math.radians(a) for a in rotation]
    obj.scale = scale
    return obj


def build_awkward_prop(folder):
    painted, tree, bsdf = material("Lack – 漆")
    painted.use_backface_culling = True
    colour = tree.nodes.new("ShaderNodeTexImage")
    colour.image = image("color map", 16, (0.8, 0.4, 0.2), folder)
    tree.links.new(colour.outputs["Color"], bsdf.inputs["Base Color"])
    rough_metal = tree.nodes.new("ShaderNodeTexImage")
    rough_metal.image = image("rough metal", 8, (0.0, 0.5, 1.0), folder)
    rough_metal.image.colorspace_settings.name = "Non-Color"
    split = tree.nodes.new("ShaderNodeSeparateColor")
    tree.links.new(rough_metal.outputs["Color"], split.inputs["Color"])
    tree.links.new(split.outputs["Green"], bsdf.inputs["Roughness"])
    tree.links.new(split.outputs["Blue"], bsdf.inputs["Metallic"])
    bumps = tree.nodes.new("ShaderNodeTexImage")
    bumps.image = image("normal map", 4, (0.5, 0.5, 1.0), folder)
    bumps.image.colorspace_settings.name = "Non-Color"
    normal = tree.nodes.new("ShaderNodeNormalMap")
    tree.links.new(bumps.outputs["Color"], normal.inputs["Color"])
    tree.links.new(normal.outputs["Normal"], bsdf.inputs["Normal"])

    glow, _, bsdf = material("Glow")
    bsdf.inputs["Base Color"].default_value = (0.1, 0.2, 0.3, 1.0)
    bsdf.inputs["Metallic"].default_value = 0.25
    bsdf.inputs["Roughness"].default_value = 0.75
    bsdf.inputs["Emission Color"].default_value = (1.0, 0.5, 0.0, 1.0)
    bsdf.inputs["Emission Strength"].default_value = 1.0

    root = add("Große Kiste 箱", None, location=(-3, 4, 1.5), rotation=(0, 0, 30))
    body_mesh = box("Body mesh", (0, 0, 0), (2, 1, 0.5), ["UVMap"])
    body_mesh.materials.append(painted)
    body = add("  spaced  out  ", body_mesh, root, location=(0.5, 0, 0), scale=(1, 2, 1))
    add("Mirrored copy", body_mesh, root, location=(0, -2, 0), scale=(-1, 1, 1))
    add("Sheared", body_mesh, body, location=(0, 0, 1), rotation=(0, 0, 45))
    add("пусто", None, body, location=(1, 1, 1))
    lid_mesh = box("Lid mesh", (-0.5, -0.25, 0), (1, 0.25, 0.125), ["UVMap", "Second UVs"])
    lid_mesh.materials.append(glow)
    lid = add("Lid", lid_mesh, root, location=(0, 0, 2))
    lid.shape_key_add(name="Basis")
    bent = lid.shape_key_add(name="Bent")
    bent.data[0].co.z += 0.5
    bent.value = 0
    lid.rotation_euler = (0, 0, 0)
    lid.keyframe_insert("rotation_euler", frame=1)
    lid.rotation_euler = (1, 0, 0)
    lid.keyframe_insert("rotation_euler", frame=10)
    lid.animation_data.action.name = "Lid swing"
    bpy.context.scene.frame_set(1)
    add("Kamera", bpy.data.cameras.new("Kamera"), location=(0, -5, 2))
    add("Lámpara", bpy.data.lights.new("Lámpara", "POINT"), location=(0, 0, 5))


# ---- rigged_prop: boxes on a moved and on a scaled rig, and pixelated textures with and without a UV map

def pixelated(name, image_name, folder):
    mat, tree, bsdf = material(name)
    texture = tree.nodes.new("ShaderNodeTexImage")
    texture.image = image(image_name, 4, (0.2, 0.4, 0.6), folder)
    texture.interpolation = "Closest"
    tree.links.new(texture.outputs["Color"], bsdf.inputs["Base Color"])
    return mat


def add_rig(name, location, scale):
    rig = add(name, bpy.data.armatures.new(name + " bones"), location=location, scale=scale)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    bone = rig.data.edit_bones.new(name + " bone")
    bone.head, bone.tail = (0, 0, 0), (0, 0, 1)
    bpy.ops.object.mode_set(mode="OBJECT")
    return rig


def build_rigged_prop(folder):
    for name, location, scale in (("Moved", (5, 0, 0), (1, 1, 1)), ("Scaled", (0, 5, 0), (2, 2, 2))):
        rig = add_rig(name + " rig", location, scale)
        skinned = add(name + " box", box(name + " box mesh", (0, 0, 0), (1, 1, 1), []), rig)
        skinned.vertex_groups.new(name=name + " rig bone").add(range(8), 1.0, "REPLACE")
        skinned.modifiers.new("Rig", "ARMATURE").object = rig
    plain = box("Pixel box", (0, 0, 0), (1, 1, 1), ["UVMap"])
    plain.materials.append(pixelated("Pixels", "pixels", folder))
    add("Pixel box", plain)
    bare = box("Bare box", (0, 0, 0), (1, 1, 1), [])
    bare.materials.append(pixelated("Pixels without UVs", "unplaced pixels", folder))
    add("Bare box", bare, location=(0, 0, 2))


BUILT_HERE = {"awkward_prop": build_awkward_prop, "rigged_prop": build_rigged_prop}


# ---- what the exported file must contain, from the Blender scene

def r(x):
    value = round(float(x), 6)
    return 0.0 if value == 0 else value


def point(v):
    return TO_GLTF @ Vector(v)


def bounds(points):
    points = list(points)
    return {"min": [r(min(p[i] for p in points)) for i in range(3)],
            "max": [r(max(p[i] for p in points)) for i in range(3)]}


def describe_mesh(mesh, materials):
    """Counts, bounds, enclosed volume, and per material its area and distinct corners (position, normal, UV)."""
    mesh.calc_loop_triangles()
    uv = mesh.uv_layers[0].data if mesh.uv_layers else None
    pieces, volume = {}, 0.0
    for tri in mesh.loop_triangles:
        name = materials[tri.material_index].name if materials else None
        piece = pieces.setdefault(name, {"triangles": 0, "area": 0.0, "corners": {}})
        a, b, c = (point(mesh.vertices[v].co) for v in tri.vertices)
        piece["triangles"] += 1
        piece["area"] += (b - a).cross(c - a).length / 2
        volume += a.dot(b.cross(c)) / 6
        for loop, vertex in zip(tri.loops, tri.vertices):
            corner = [r(v) for v in point(mesh.vertices[vertex].co)] + [r(v) for v in point(mesh.corner_normals[loop].vector)]
            if uv:  # Blender's V starts at the bottom, glTF's at the top
                corner += [r(uv[loop].uv[0]), r(1 - uv[loop].uv[1])]
            piece["corners"][(vertex, *corner)] = corner
    return {
        "vertices": sum(len(p["corners"]) for p in pieces.values()),
        "triangles": sum(p["triangles"] for p in pieces.values()),
        "bounds": bounds(point(v.co) for v in mesh.vertices),
        "volume": r(volume),
        "pieces": [{"material": name, "triangles": p["triangles"], "area": r(p["area"]),
                    "corners": sorted(p["corners"].values())} for name, p in sorted(pieces.items(), key=lambda i: str(i[0]))],
    }


def linked_image(socket):
    """The image that feeds a socket, through a Normal Map or Separate Color node if there is one."""
    while socket.is_linked:
        node = socket.links[0].from_node
        if node.bl_idname == "ShaderNodeTexImage":
            return node.image
        if "Color" not in node.inputs:
            return None
        socket = node.inputs["Color"]
    return None


def describe_material(mat, has_uvs):
    bsdf = next(n for n in mat.node_tree.nodes if n.bl_idname == "ShaderNodeBsdfPrincipled")
    colour, metal, rough = (bsdf.inputs[n] for n in ("Base Color", "Metallic", "Roughness"))
    images = {"color": linked_image(colour), "metallic_roughness": linked_image(rough), "normal": linked_image(bsdf.inputs["Normal"])}
    closest = any(n.bl_idname == "ShaderNodeTexImage" and n.interpolation == "Closest" for n in mat.node_tree.nodes)
    return {
        "pixelated": closest and has_uvs,
        # A linked input leaves glTF's factor at 1. That covers the procedural wood too: its colour can't be exported.
        "color": [1.0] * 4 if colour.is_linked else [r(v) for v in colour.default_value],
        "metallic": 1.0 if metal.is_linked else r(metal.default_value),
        "roughness": 1.0 if rough.is_linked else r(rough.default_value),
        "double_sided": not mat.use_backface_culling,
        "images": {use: img.name if img and has_uvs else None for use, img in images.items()},
    }, [img for img in images.values() if img]


def describe(fixture):
    bpy.context.view_layer.update()
    objects, meshes, materials, images = {}, {}, {}, {}
    for obj in bpy.context.scene.objects:
        # Cameras and lights look along their own -Z in Blender and in glTF, so their own axes stay as they are.
        own_axes = Matrix() if obj.type in ("CAMERA", "LIGHT") else TO_GLTF.inverted()
        world = TO_GLTF @ obj.matrix_world @ own_axes
        rigged = any(m.type == "ARMATURE" for m in obj.modifiers)
        entry = {
            "parent": obj.parent.name if obj.parent else None,
            "position": [r(v) for v in world.translation],
            "world": [[r(v) for v in row] for row in world],
            "mesh": None,
        }
        if obj.type == "ARMATURE":  # Each bone is an object in the file, with its own axes as Blender has them
            for bone in obj.data.bones:
                at = TO_GLTF @ obj.matrix_world @ bone.matrix_local
                objects[bone.name] = {"parent": obj.name, "position": [r(v) for v in at.translation],
                                      "world": [[r(v) for v in row] for row in at], "mesh": None}
        if obj.type == "MESH":
            if not rigged:  # A mesh on bones isn't placed by its object, so the reader gives that object none
                entry["mesh"] = obj.data.name
                entry["bounds"] = bounds(point(obj.matrix_world @ v.co) for v in obj.data.vertices)
            shape = obj.data
            if rigged:  # The exporter writes such a mesh where it is in the scene
                shape = shape.copy()
                shape.transform(obj.matrix_world)
            meshes.setdefault(obj.data.name, describe_mesh(shape, obj.data.materials))
            for mat in obj.data.materials:
                materials[mat.name], used = describe_material(mat, bool(obj.data.uv_layers))
                images.update({img.name: {"size": list(img.size)} for img in used})
        objects[obj.name] = entry
    return {
        "schema_version": 1,
        "fixture": fixture,
        "blender": "%d.%d" % tuple(bpy.app.version[:2]),
        "objects": objects,
        "meshes": meshes,
        "materials": materials,
        "images": images,
        "not_carried": [list(item) for item in NOT_CARRIED[fixture]],
    }


def main():
    parser = argparse.ArgumentParser(prog="export_glb.py")
    parser.add_argument("--out", required=True, help="folder for the .glb and JSON files")
    out = os.path.abspath(parser.parse_args(sys.argv[sys.argv.index("--") + 1:]).out)
    os.makedirs(out, exist_ok=True)
    for fixture in NOT_CARRIED:
        with tempfile.TemporaryDirectory() as folder:
            if fixture in BUILT_HERE:
                bpy.ops.wm.read_factory_settings(use_empty=True)
                BUILT_HERE[fixture](folder)
            else:
                bpy.ops.wm.open_mainfile(filepath=os.path.join(BLENDER_FIXTURES, fixture + ".blend"), load_ui=False)
            expected = describe(fixture)
            # The exporter's defaults, plus the things a prop may hold that we must report rather than lose quietly.
            bpy.ops.export_scene.gltf(filepath=os.path.join(out, fixture + ".glb"), export_format="GLB",
                                      export_cameras=True, export_lights=True)
        with open(os.path.join(out, fixture + ".expected.json"), "w", encoding="utf-8", newline="\n") as f:
            f.write(json.dumps(expected, indent=1, sort_keys=True, ensure_ascii=False) + "\n")
        print(f"exported {fixture}")


main()
