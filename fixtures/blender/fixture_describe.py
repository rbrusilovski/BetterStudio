"""Describe a Blender fixture scene as stable JSON, and compare two descriptions (roadmap 0.6).

Nothing here imports Blender at module level, so round6, dumps_stable and diff run under plain Python
(see test_fixture_describe.py). describe_scene imports bpy when it is called.
"""

import json
import numbers


def round6(x):
    """Round to 6 decimals, writing -0.0 as 0.0 so the JSON never carries a sign on zero."""
    r = round(float(x), 6)
    return 0.0 if r == 0 else r


def _round_all(value):
    if isinstance(value, bool):
        return value
    if isinstance(value, float):
        return round6(value)
    if isinstance(value, dict):
        return {k: _round_all(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [_round_all(v) for v in value]
    return value


def dumps_stable(data):
    """Round every float, then dump with sorted keys and a trailing newline: the expected-JSON format."""
    return json.dumps(_round_all(data), indent=2, sort_keys=True) + "\n"


def _is_number(value):
    return isinstance(value, numbers.Real) and not isinstance(value, bool)


def diff(expected, actual, tol=1e-5, path="$"):
    """List the differences between two JSON-like values; numbers may differ by up to tol."""
    if isinstance(expected, dict) and isinstance(actual, dict):
        lines = []
        for key in sorted(set(expected) | set(actual)):
            sub = f"{path}.{key}"
            if key not in actual:
                lines.append(f"{sub}: missing")
            elif key not in expected:
                lines.append(f"{sub}: unexpected")
            else:
                lines.extend(diff(expected[key], actual[key], tol, sub))
        return lines
    if isinstance(expected, list) and isinstance(actual, list):
        lines = []
        for i in range(max(len(expected), len(actual))):
            sub = f"{path}[{i}]"
            if i >= len(actual):
                lines.append(f"{sub}: missing")
            elif i >= len(expected):
                lines.append(f"{sub}: unexpected")
            else:
                lines.extend(diff(expected[i], actual[i], tol, sub))
        return lines
    if _is_number(expected) and _is_number(actual):
        same = abs(expected - actual) <= tol
    else:
        same = type(expected) is type(actual) and expected == actual
    return [] if same else [f"{path}: expected {expected!r}, got {actual!r}"]


def _rows(matrix):
    return [[float(v) for v in row] for row in matrix]


def _bounds(points):
    points = list(points)
    return {"min": [min(p[i] for p in points) for i in range(3)], "max": [max(p[i] for p in points) for i in range(3)]}


def _socket_value(node, name):
    """The Principled input's value, or None when there's no Principled node or the input is linked."""
    if node is None or node.inputs[name].is_linked:
        return None
    value = node.inputs[name].default_value
    try:
        return [float(v) for v in value]
    except TypeError:
        return float(value)


def describe_scene(fixture):
    """Everything a later importer test needs to know about the open scene, as plain JSON-ready data."""
    import hashlib
    import math

    import bpy

    bpy.context.view_layer.update()
    scene = bpy.context.scene
    units = scene.unit_settings

    objects = []
    used_materials = {}
    for obj in sorted(scene.objects, key=lambda o: o.name):
        entry = {
            "name": obj.name,
            "type": obj.type,
            "parent": obj.parent.name if obj.parent else None,
            "location": list(obj.location),
            "rotation_euler_deg": [math.degrees(a) for a in obj.rotation_euler],
            "rotation_mode": obj.rotation_mode,
            "scale": list(obj.scale),
            "matrix_parent_inverse": _rows(obj.matrix_parent_inverse),
            "matrix_world": _rows(obj.matrix_world),
        }
        if obj.type == "MESH":
            mesh = obj.data
            slots = [s.material.name if s.material else None for s in obj.material_slots]
            per_material = {}
            for poly in mesh.polygons:
                name = slots[poly.material_index] if poly.material_index < len(slots) else None
                if name is not None:
                    per_material[name] = per_material.get(name, 0) + 1
            entry.update({
                "bounds_local": _bounds(v.co for v in mesh.vertices),
                "bounds_world": _bounds(obj.matrix_world @ v.co for v in mesh.vertices),
                "vertices": len(mesh.vertices),
                "faces": len(mesh.polygons),
                "triangles": sum(p.loop_total - 2 for p in mesh.polygons),
                "material_slots": slots,
                "faces_per_material": per_material,
                "uv_layers": [{"name": layer.name, "uv": [list(d.uv) for d in layer.data]} for layer in mesh.uv_layers],
            })
            for slot in obj.material_slots:
                if slot.material:
                    used_materials[slot.material.name] = slot.material
        objects.append(entry)

    materials = []
    used_images = {}
    for name in sorted(used_materials):
        nodes = list(used_materials[name].node_tree.nodes) if used_materials[name].node_tree else []
        idnames = sorted(n.bl_idname for n in nodes)
        bsdf = next((n for n in nodes if n.bl_idname == "ShaderNodeBsdfPrincipled"), None)
        textures = [n.image for n in nodes if n.bl_idname == "ShaderNodeTexImage" and n.image]
        for image in textures:
            used_images[image.name] = image
        materials.append({
            "name": name,
            "nodes": idnames,
            "procedural": any(i.startswith("ShaderNodeTex") and i != "ShaderNodeTexImage" for i in idnames),
            "base_color": _socket_value(bsdf, "Base Color"),
            "metallic": _socket_value(bsdf, "Metallic"),
            "roughness": _socket_value(bsdf, "Roughness"),
            "images": sorted(image.name for image in textures),
        })

    images = []
    for name in sorted(used_images):
        image = used_images[name]
        pixel_bytes = bytes(round(v * 255) for v in image.pixels[:])
        images.append({
            "name": name,
            # The file stores "//textures/x.png", but Blender on Windows reads it back with "\": keep JSON portable.
            "filepath": image.filepath.replace("\\", "/"),
            "size": list(image.size),
            "pixels_sha256": hashlib.sha256(pixel_bytes).hexdigest(),
        })

    return {
        "schema_version": 1,
        "fixture": fixture,
        "blender": "%d.%d" % tuple(bpy.app.version[:2]),
        "units": {
            "system": units.system,
            "scale_length": units.scale_length,
            "length_unit": units.length_unit,
            "up": "Z",
        },
        "objects": objects,
        "materials": materials,
        "images": images,
    }
