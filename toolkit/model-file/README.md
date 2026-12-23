# toolkit/model-file

Reads a `.glb` model file (binary glTF 2.0) into its objects, parents, positions, sizes, meshes, materials and images (roadmap 2E). It never touches Studio or the network, and any part of BetterStudio can call it: `read_file(path)` or `read_bytes(bytes)`.

To see what it makes of a file:

```sh
cargo run -p betterstudio-model-file --example read-model -- fixtures/glb/awkward_prop.glb
```

- **Units and directions stay as they are:** one file unit is one stud, Y up. Nothing is simplified, split or shrunk.
- **A mesh over 60,000 vertices or 20,000 triangles refuses the whole file**, naming every such mesh and the objects that use it. The count is for the whole mesh, all its materials together, and is made before any geometry is read.
- **`left_out` lists the rest by name.** `not_carried` means it isn't in the answer: lights, cameras, bones, shape keys, animations, extra UV maps, glow, ambient occlusion, missing images and so on. `wont_fit` means it is in the answer but over one of Studio's limits: an image over 1024 pixels, a side over 2048 studs, a name over 100 characters.
- **Links are never followed.** An image that is a link is listed as left out. Geometry that is a link refuses the file.
- **Compressed meshes are refused** (Draco, meshopt), with the name of the extension.

It can only list what is in the file. Blender's exporter drops some things itself, such as procedural textures, before the file exists.

Images are recognised and measured, but their pixels aren't decoded. The limits come from Roblox's documentation for `EditableMesh`, `EditableImage`, `BasePart.Size` and `Instance.Name`, read on 2026-12-23.
