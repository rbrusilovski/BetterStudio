# toolkit/model-file

Reads a `.glb` model file (binary glTF 2.0) into its objects, parents, positions, sizes, meshes, materials and images (roadmap 2E). It never touches Studio or the network, and any part of BetterStudio can call it: `read_file(path)` or `read_bytes(bytes)`.

To see what it makes of a file:

```sh
cargo run -p betterstudio-model-file --example read-model -- fixtures/glb/awkward_prop.glb
```

- **Units and directions stay as they are:** one file unit is one stud, Y up. Nothing is simplified, split or shrunk.
- **A mesh over 60,000 vertices or 20,000 triangles refuses the whole file**, naming every such mesh and the objects that use it. The count is for the whole mesh, all its materials together, and is made before any geometry is read.
- **`left_out` lists the rest by name.** `not_carried` means it isn't in the answer: lights, cameras, meshes on bones, shape keys, animations, extra UV maps, glow, ambient occlusion, missing images and so on. `wont_fit` means it is in the answer but over one of Studio's limits: an image over 1024 pixels, a side over 2048 or under 0.001 studs, a name over 100 characters.
- **Links are never followed.** An image that is a link is listed as left out. Geometry that is a link refuses the file.
- **Compressed meshes are refused** (Draco, meshopt), with the name of the extension.
- **A mesh on bones is left off its object**, because the bones place it and the object doesn't. Rigs are roadmap 5B.
- **Names can repeat**, so each entry also gives the item's number in the file: `index` on objects and images, and the place in the list for meshes and materials.
- **Files that would take too much memory are refused**, for example when the list of what's left out would pass 32 MB. A caller that shows the list should shorten it.

It can only list what is in the file. Blender's exporter drops some things itself, such as procedural textures and images it couldn't find, before the file exists.

Images are recognised and measured, and damage to the file around the picture is noticed, but the pixels aren't decoded until `Image::pixels` is asked for them, so a picture that reads here can still fail then. The limits come from Roblox's documentation for `EditableMesh`, `EditableImage`, `BasePart.Size` and `Instance.Name`, read on 2026-12-23.
