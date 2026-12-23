"""Makes the .blend files that mesh_inspect.rs inspects with a real Blender, in the folder after "--".

  faults.blend    every fault mesh.inspect names, and meshes that only look as if they had one
  linked.blend    links an object from parts/library.blend, and shows a picture
  scripts.blend   carries scripts, and links parts/scripts_library.blend, which does too. Any that runs
                  leaves a file in ran/
"""

import os
import sys

import bpy

FOLDER = sys.argv[sys.argv.index("--") + 1]


def new_file():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    # No .blend1 beside a file that is saved twice.
    bpy.context.preferences.filepaths.save_version = 0


def save(name):
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(FOLDER, name))


def add(name, points, faces, uv=True, collection=None):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(points, [], faces)
    if uv:
        mesh.uv_layers.new(name="UVMap")
    obj = bpy.data.objects.new(name, mesh)
    (collection or bpy.context.scene.collection).objects.link(obj)
    return obj


SQUARE = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]


def picture_material(name, path, in_group=False):
    material = bpy.data.materials.new(name)
    tree = material.node_tree
    if in_group:
        group = bpy.data.node_groups.new(name + " group", "ShaderNodeTree")
        tree.nodes.new("ShaderNodeGroup").node_tree = group
        tree = group
    image = bpy.data.images.new(name + " picture", 4, 4)
    if path:
        image.source = "FILE"
        image.filepath = path
    tree.nodes.new("ShaderNodeTexImage").image = image
    return material


def write_picture(path):
    image = bpy.data.images.new("picture", 4, 4)
    image.filepath_raw = path
    image.file_format = "PNG"
    image.save()
    bpy.data.images.remove(image)


def faults():
    new_file()
    save("faults.blend")  # "//" means its folder, so it has to have one.
    add("Good", SQUARE, [(0, 1, 2, 3)])
    # Zero-area faces. The third corner is where rounding puts a point on the line, not exactly on it.
    a, b = (0.1, 0.2, 0.3), (10.7, 3.3, 8.9)
    third = tuple(p + (q - p) / 3 for p, q in zip(a, b))
    add("On one line é", [*SQUARE, a, b, third], [(0, 1, 2, 3), (4, 5, 6)])
    add("One point", [(5, 5, 5)] * 4, [(0, 1, 2, 3)])
    add("Folded back", [(0, 0, 0), (1, 0, 0), (1, 1, 0), (1, 0, 0)], [(0, 1, 2, 3)])
    # Not zero: a crossed face adds up to zero but has area, and thin or tiny isn't none.
    add("Crossed", [(0, 0, 0), (1, 1, 0), (1, 0, 0), (0, 1, 0)], [(0, 1, 2, 3)])
    add("Thin", [(0, 0, 0), (10, 0, 0), (10, 0.0001, 0), (0, 0.0001, 0)], [(0, 1, 2, 3)])
    add("Tiny", [tuple(c * 1e-5 for c in p) for p in SQUARE], [(0, 1, 2, 3)])
    # Three faces on the edge from 0 to 1. In "Open", and between two faces, no edge has more than two.
    fin = [(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1)]
    add("Fin", fin, [(0, 1, 2), (1, 0, 3), (0, 1, 4)])
    add("Open", fin, [(0, 1, 2), (1, 0, 3)])
    add("No UVs", SQUARE, [(0, 1, 2, 3)], uv=False)
    add("Only edges", SQUARE, [], uv=False)
    bpy.context.scene.collection.objects.link(bpy.data.objects.new("Empty", None))
    # Pictures.
    write_picture(os.path.join(FOLDER, "there é.png"))
    for name, path, in_group in (
        ("There", "//there é.png", False),
        ("Not there", "//gone/picture.png", False),
        ("In a group", "//gone in a group.png", True),
        ("Outside", "//../outside.png", False),
        ("Made here", None, False),
        ("Packed", "//packed.png", False),
    ):
        obj = add("Picture " + name, SQUARE, [(0, 1, 2, 3)])
        if name == "Packed":
            write_picture(os.path.join(FOLDER, "packed.png"))
        material = picture_material(name, path, in_group)
        obj.data.materials.append(material)
        if name == "Packed":
            bpy.data.images["Packed picture"].pack()
            os.remove(os.path.join(FOLDER, "packed.png"))
    # Scale. The child of a mirrored object is mirrored, but the fault is its parent's.
    mirror = add("Mirrored", SQUARE, [(0, 1, 2, 3)])
    mirror.scale = (1, -2, 1)
    add("Child of mirrored", SQUARE, [(0, 1, 2, 3)]).parent = mirror
    twice = add("Turned by two minuses", SQUARE, [(0, 1, 2, 3)])
    twice.scale = (-1, -1, 1)
    # Blender doesn't work out where a hidden object is unless something needs it.
    left_out = bpy.data.collections.new("Left out")
    bpy.context.scene.collection.children.link(left_out)
    add("Left out", SQUARE, [(0, 1, 2, 3)], collection=left_out).location = (1, 2, 3)
    bpy.context.view_layer.layer_collection.children["Left out"].exclude = True
    hidden = add("Hidden", SQUARE, [(0, 1, 2, 3)])
    hidden.location = (1, 2, 3)
    hidden.hide_viewport = True
    # A modifier isn't applied.
    add("Modified", SQUARE, [(0, 1, 2, 3)]).modifiers.new("Array", "ARRAY")
    bpy.context.scene.unit_settings.scale_length = 0.01
    save("faults.blend")


def link(library):
    with bpy.data.libraries.load(library, link=True, relative=True) as (there, here):
        here.objects = there.objects
        here.texts = there.texts
    for obj in here.objects:
        bpy.context.scene.collection.objects.link(obj)


def linked():
    new_file()
    add("Part", SQUARE, [(0, 1, 2, 3)])
    save("parts/library.blend")
    add("Another", SQUARE, [(0, 1, 2, 3)])
    save("parts/library_changed.blend")
    new_file()
    save("linked.blend")
    link(os.path.join(FOLDER, "parts", "library.blend"))
    write_picture(os.path.join(FOLDER, "shown.png"))
    obj = add("Own", SQUARE, [(0, 1, 2, 3)])
    obj.data.materials.append(picture_material("Shown", "//shown.png"))
    obj.data.materials.append(picture_material("Later", "//later.png"))
    save("linked.blend")


def scripts():
    def carry(name):
        leave = f"open({os.path.join(FOLDER, 'ran', name)!r} + %r, 'w').close()"
        text = bpy.data.texts.new(name + ".py")
        text.write(leave % " text")
        text.use_module = True
        obj = add(name, SQUARE, [(0, 1, 2, 3)])
        driver = obj.driver_add("location", 0).driver
        driver.type = "SCRIPTED"
        driver.expression = f"{leave % ' driver'} or 5"
        key = obj.data.materials
        key.append(picture_material(name, None))
        value = key[0].node_tree.nodes[0].driver_add("location", 0).driver
        value.type = "SCRIPTED"
        value.expression = f"{leave % ' material driver'} or 5"

    new_file()
    carry("library")
    save("parts/scripts_library.blend")
    new_file()
    save("scripts.blend")
    link(os.path.join(FOLDER, "parts", "scripts_library.blend"))
    carry("file")
    save("scripts.blend")


os.makedirs(os.path.join(FOLDER, "parts"), exist_ok=True)
os.makedirs(os.path.join(FOLDER, "ran"), exist_ok=True)
faults()
linked()
scripts()
