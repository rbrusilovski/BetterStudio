"""Makes the .blend files that mesh_inspect.rs inspects with a real Blender, in the folder after "--".

  faults.blend    every fault mesh.inspect names, and meshes that only look as if they had one
  linked.blend    links an object from parts/library.blend, and shows a picture
  scripts.blend   carries scripts, and links parts/scripts_library.blend, which does too. Any that runs
                  leaves a file in ran/
  fluid.blend     a fluid simulation with its cache in cache/, where opening the file makes Blender
                  write. If the cache is marked as outdated, it deletes there too
  cloth.blend     a cloth simulation that keeps its cache on disk, beside the file
  places.blend    objects that are moved in every way there is. Where Blender has them is in places.json
  edit_mode.blend, object_mode.blend   one mesh, saved in Edit Mode and not
  odd.blend       faces and scales that only rounding could call faults, numbers that aren't any, and a script
  far_scene.blend opens with a scene that is in parts/scene.blend
  collection.blend  shows a collection from parts/trees.blend, and has an object in no scene
"""

import json
import math
import os
import shutil
import sys

import bpy

FOLDER = sys.argv[sys.argv.index("--") + 1]


def new_file():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    # No .blend1 beside a file that is saved twice.
    bpy.context.preferences.filepaths.save_version = 0


def save(name):
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(FOLDER, name), compress=False)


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
    bpy.data.texts.new("Notes").write("This isn't a script.")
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


def fluid():
    new_file()
    save("fluid.blend")
    box = add("Domain", [(x, y, z) for x in (0, 1) for y in (0, 1) for z in (0, 1)],
              [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)])
    settings = box.modifiers.new("Fluid", "FLUID")
    settings.fluid_type = "DOMAIN"
    settings.domain_settings.cache_directory = os.path.join(FOLDER, "cache")
    save("fluid.blend")


def cloth():
    new_file()
    save("cloth.blend")
    sheet = add("Sheet", SQUARE, [(0, 1, 2, 3)])
    sheet.modifiers.new("Cloth", "CLOTH").point_cache.use_disk_cache = True
    bpy.context.scene.frame_set(3)
    save("cloth.blend")
    # Saving it wrote one already.
    shutil.rmtree(os.path.join(FOLDER, "blendcache_cloth"), ignore_errors=True)


def key(obj, path, values, index=-1):
    """Animates a property: a value for each frame."""
    for frame, value in values.items():
        if index < 0:
            setattr(obj, path, value)
        else:
            getattr(obj, path)[index] = value
        obj.keyframe_insert(path, index=index, frame=frame)


def places():
    new_file()
    save("places.blend")
    scene = bpy.context.scene
    twins = {}

    def empty(name, location=(0, 0, 0), collection=None):
        obj = bpy.data.objects.new(name, None)
        obj.location = location
        (collection or scene.collection).objects.link(obj)
        return obj

    moving = {1: (0, 0, 0), 11: (10, 20, 30)}
    target = empty("Target")
    key(target, "location", moving)
    key(target, "rotation_euler", {1: (0, 0, 0), 11: (1, 2, 3)})
    key(target, "scale", {1: (1, 1, 1), 11: (3, 2, 1.5)})

    # Hidden in every way, each beside one that isn't: Blender itself doesn't place a hidden object.
    seen = empty("Moving")
    key(seen, "location", moving)
    off = bpy.data.collections.new("Switched off")
    left_out = bpy.data.collections.new("Left out")
    for collection in (off, left_out):
        scene.collection.children.link(collection)
    for name, collection in (("viewport", None), ("eye", None), ("collection", off), ("excluded", left_out),
                             ("animated", None), ("render", None)):
        obj = empty("Hidden by " + name, collection=collection)
        key(obj, "location", moving)
        child = empty("Child of hidden by " + name, (1, 2, 3), collection)
        child.parent = obj
        twins[obj.name] = "Moving"
        twins[child.name] = "Child of moving"
    empty("Child of moving", (1, 2, 3)).parent = seen
    bpy.data.objects["Hidden by viewport"].hide_viewport = True
    bpy.data.objects["Child of hidden by viewport"].hide_viewport = True
    bpy.data.objects["Hidden by render"].hide_render = True
    key(bpy.data.objects["Hidden by animated"], "hide_viewport", {1: False, 3: True})
    key(bpy.data.objects["Child of hidden by animated"], "hide_viewport", {1: False, 3: True})

    # Constraints. Those Blender adds without a target do nothing until they have one.
    for kind in bpy.types.Constraint.bl_rna.properties["type"].enum_items.keys():
        obj = empty("Constraint " + kind, (4, 5, 6))
        obj.rotation_euler = (0.1, 0.2, 0.3)
        try:
            constraint = obj.constraints.new(kind)
        except RuntimeError:
            bpy.data.objects.remove(obj)
            continue
        if kind == "ARMATURE":
            continue  # It takes bones: below.
        if hasattr(constraint, "target"):
            try:
                constraint.target = target
            except TypeError:
                pass
        for name in ("use_min_x", "use_limit_x"):
            if hasattr(constraint, name):
                setattr(constraint, name, True)
        for name in ("min_x", "to_max_x"):
            if hasattr(constraint, name):
                setattr(constraint, name, 7.0)
        if kind == "ACTION":
            constraint.action = target.animation_data.action
            constraint.transform_channel = "LOCATION_X"
            constraint.min, constraint.max = 0, 10
            constraint.frame_start, constraint.frame_end = 1, 11

    # Bones.
    data = bpy.data.armatures.new("Bones")
    bones = bpy.data.objects.new("Bones", data)
    scene.collection.objects.link(bones)
    bpy.context.view_layer.objects.active = bones
    bpy.ops.object.mode_set(mode="EDIT")
    before = None
    for n in range(3):
        bone = data.edit_bones.new(f"Bone {n}")
        bone.head, bone.tail = (0, 0, n), (0, 0.5, n + 1)
        bone.parent, before = before, bone
    bpy.ops.object.mode_set(mode="OBJECT")
    for n, bone in enumerate(bones.pose.bones):
        bone.rotation_mode = "XYZ"
        key(bone, "rotation_euler", {1: (0, 0, 0), 11: (0.3, 0.2 * n, 0.1)})
    bones.pose.bones[1].constraints.new("COPY_ROTATION").target = target
    reach = bones.pose.bones[2].constraints.new("IK")
    reach.target, reach.chain_count = target, 2
    held = empty("On a bone", (1, 0, 0))
    held.parent, held.parent_type, held.parent_bone = bones, "BONE", "Bone 2"
    copying = empty("Copies a bone").constraints.new("COPY_TRANSFORMS")
    copying.target, copying.subtarget = bones, "Bone 1"
    armature = bpy.data.objects["Constraint ARMATURE"].constraints[0]
    for n in range(2):
        weight = armature.targets.new()
        weight.target, weight.subtarget, weight.weight = bones, f"Bone {n}", 0.5

    # Points of a mesh: one that stays as it is, and one that a modifier changes by a picture.
    write_picture(os.path.join(FOLDER, "height.png"))
    for name in ("Plain", "Shaped by a picture"):
        mesh = add(name, SQUARE, [(0, 1, 2, 3)])
        mesh.location = (0, 0, 9)
        for kind, points in (("VERTEX", [1]), ("VERTEX_3", [0, 1, 2])):
            obj = empty(f"{name} {kind}")
            obj.parent, obj.parent_type = mesh, kind
            for at, point in enumerate(points):
                obj.parent_vertices[at] = point
    texture = bpy.data.textures.new("Height", "IMAGE")
    texture.image = bpy.data.images.load(os.path.join(FOLDER, "height.png"))
    bpy.data.objects["Shaped by a picture"].modifiers.new("Displace", "DISPLACE").texture = texture

    # Drivers and curves.
    def driven(name, expression, kind="SCRIPTED"):
        driver = empty(name).driver_add("location", 0).driver
        driver.type = kind
        variable = driver.variables.new()
        variable.name = "other"
        variable.type = "TRANSFORMS"
        variable.targets[0].id = target
        variable.targets[0].transform_type = "LOC_X"
        driver.expression = expression

    driven("Driven by a sum", "", "SUM")
    driven("Driven by a formula", "sin(other) * 2 + frame / 4")
    driven("Driven by a script", "[other][0]")
    # By what is read, and by what isn't.
    bones.pose.bones[0]["Property"] = 3.0
    for name, by, path in (("a bone", bones, 'pose.bones["Bone 1"].rotation_euler[0]'),
                           ("the frame", scene, "frame_current"),
                           ("a bone's property", bones, 'pose.bones["Bone 0"]["Property"]'),
                           ("the frame rate", scene, "render.fps")):
        driver = empty("Driven by " + name).driver_add("location", 0).driver
        driver.type = "SUM"
        target_of = driver.variables.new().targets[0]
        if by == scene:
            target_of.id_type = "SCENE"
        target_of.id, target_of.data_path = by, path
    bent = bpy.data.armatures.new("Bent")
    bending = bpy.data.objects.new("Bent", bent)
    scene.collection.objects.link(bending)
    bpy.context.view_layer.objects.active = bending
    bpy.ops.object.mode_set(mode="EDIT")
    bone = bent.edit_bones.new("Bone")
    bone.tail, bone.bbone_segments, bone.bbone_curveinx = (0, 0, 4), 4, 2
    bpy.ops.object.mode_set(mode="OBJECT")
    carried = empty("On a bent bone", (0, 0, 2)).constraints.new("ARMATURE").targets.new()
    carried.target, carried.subtarget = bending, "Bone"
    curved = empty("Curve modifiers")
    key(curved, "location", {1: 0, 3: 2}, index=0)
    key(curved, "location", {1: 0, 11: 5}, index=1)
    curves = curved.animation_data.action.layers[0].strips[0].channelbags[0].fcurves
    curves[0].modifiers.new("CYCLES")
    curves[1].modifiers.new("NOISE").strength = 3
    generated = empty("Generated curve")
    key(generated, "location", {1: 0, 11: 5}, index=1)
    curves = generated.animation_data.action.layers[0].strips[0].channelbags[0].fcurves
    curves[0].modifiers.new("GENERATOR").coefficients = (3, 2)
    follower = empty("Follows a driven one")
    follower.constraints.new("COPY_LOCATION").target = bpy.data.objects["Driven by a script"]
    for name in ("Mixed from tracks", "With an action put aside"):
        mixed = empty(name)
        key(mixed, "location", moving)
        action = mixed.animation_data.action
        mixed.animation_data.action = None
        track = mixed.animation_data.nla_tracks.new()
        track.strips.new("Strip", 1, action)
        track.mute = name != "Mixed from tracks"

    scene.frame_set(6)
    view = bpy.context.view_layer.layer_collection.children
    off.hide_viewport = True
    view["Left out"].exclude = True
    for name in ("Hidden by eye", "Child of hidden by eye"):
        bpy.data.objects[name].hide_set(True)
    scene.frame_set(6)
    places = {o.name: [list(row) for row in o.matrix_world] for o in scene.objects}
    places.update({name: places[twin] for name, twin in twins.items()})
    with open(os.path.join(FOLDER, "places.json"), "w", encoding="utf-8") as file:
        json.dump(places, file)
    save("places.blend")


def modes():
    new_file()
    obj = add("Square", SQUARE, [(0, 1, 2, 3)])
    corners = obj.data.uv_layers[0].uv
    for n, at in enumerate(((0, 0), (0.5, 0), (0.5, 0.25), (0, 0.25))):
        corners[n].vector = at
    save("object_mode.blend")
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.mode_set(mode="EDIT")
    save("edit_mode.blend")


def odd():
    new_file()
    # Flat to nothing on one axis, whichever way the children are turned.
    flat = bpy.data.objects.new("Flat", None)
    bpy.context.scene.collection.objects.link(flat)
    flat.scale = (1, 1, 0)
    flat.rotation_euler = (0.3, 0.5, 0.7)
    for n in range(40):
        child = add(f"Child {n}", SQUARE, [(0, 1, 2, 3)])
        child.parent = flat
        child.rotation_euler = (n * 0.7, n * 1.3, n * 2.1)
        child.location = (n * 1.1, n / 3, n / 7)
        child.scale = (1 + n / 9, 1.7, 0.3 + n / 11)
    # A millimetre high, three kilometres out.
    far = [(3000 + n, 2000, 1000) for n in range(20)]
    points = [p for x, y, z in far for p in ((x, y, z), (x + 0.5, y, z), (x, y, z + 0.001))]
    add("Thin and far", points, [tuple(range(3 * n, 3 * n + 3)) for n in range(20)])
    nan = add("No number", SQUARE, [(0, 1, 2, 3)])
    material = bpy.data.materials.new("No number")
    shader = next(n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Roughness"].default_value = math.nan
    shader.inputs["Metallic"].default_value = 0.25
    nan.data.materials.append(material)
    bpy.data.texts.new("starts.py").use_module = True
    save("odd.blend")


def far_scene():
    new_file()
    bpy.context.scene.name = "Far"
    add("There", SQUARE, [(0, 1, 2, 3)])
    save("parts/scene.blend")
    new_file()
    save("far_scene.blend")
    with bpy.data.libraries.load(os.path.join(FOLDER, "parts", "scene.blend"), link=True, relative=True) as (there, here):
        here.scenes = there.scenes
    bpy.context.window.scene = here.scenes[0]
    save("far_scene.blend")


def collection():
    new_file()
    trees = bpy.data.collections.new("Trees")
    add("Tree", SQUARE, [(0, 1, 2, 3)], collection=trees)
    trees.use_fake_user = True
    save("parts/trees.blend")
    new_file()
    save("collection.blend")
    with bpy.data.libraries.load(os.path.join(FOLDER, "parts", "trees.blend"), link=True, relative=True) as (_, here):
        here.collections = ["Trees"]
    bpy.context.scene.collection.children.link(here.collections[0])
    add("Tree", SQUARE, [(0, 1, 2, 3)], uv=False)
    left = bpy.data.objects.new("Left over", None)
    left.use_fake_user = True
    save("collection.blend")


for folder in ("parts", "ran"):
    os.makedirs(os.path.join(FOLDER, folder), exist_ok=True)
faults()
linked()
scripts()
fluid()
cloth()
places()
modes()
odd()
far_scene()
collection()
