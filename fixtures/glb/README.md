# Model file fixtures

`.glb` files exported from Blender 5.2.5, each with an `<fixture>.expected.json` that says what must be in it (roadmap 2E). The JSON is worked out from the Blender scene, never from the exported file, and uses the file's axes (Y up).

| Fixture | What it's for |
|---|---|
| `lopsided_axes`, `nested_parents`, `multi_material_prop` | The scenes in [`../blender`](../blender/README.md), exported as they are. |
| `awkward_prop` | Names with spaces and other scripts, a mesh that three objects share, an empty, a mirrored and a slanted object, a color, normal and roughness/metalness map, and things that can't be carried over: a light, a camera, an animation, shape keys, a second UV map and glow. |
| `rigged_prop` | Boxes on a moved and on a scaled rig, and a pixelated texture on a box with a UV map and on one without. |

`not_carried` in the JSON is the one part written by hand, in `export_glb.py`. `SHA256SUMS` comes from `sha256sum`.

To export them again, from the repo root, with Blender 5.2 or with Python 3.13 and `pip install bpy==5.2.5`:

```sh
blender --background --factory-startup --python-exit-code 1 --python fixtures/glb/export_glb.py -- --out fixtures/glb
python fixtures/glb/export_glb.py -- --out fixtures/glb
(cd fixtures/glb && sha256sum *.glb > SHA256SUMS)
```

Never edit the JSON by hand. The tests that use these files are in [`toolkit/model-file`](../../toolkit/model-file/README.md).
