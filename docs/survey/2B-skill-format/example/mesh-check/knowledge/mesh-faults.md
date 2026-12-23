# Mesh faults

`mesh.inspect` names each fault by `kind`.

| Kind | What it means | How to fix it in Blender |
|---|---|---|
| `zero_area_faces` | Faces with no size. They can shade wrongly. | Merge vertices by distance, or dissolve degenerate faces. |
| `edges_with_many_faces` | An edge shared by more than two faces, so the surface has no clear inside. | Delete the hidden face, or split the parts. |
| `missing_uvs` | No UV map, so a picture can't be placed on it. | Unwrap the mesh. |
| `missing_image` | A material uses a picture whose file isn't there. | Put the file back, or choose it again. Ask the person where it is. |
| `negative_scale` | The object is mirrored, so faces can point the wrong way. | Apply the scale, then recalculate the normals. |

## Not a fault, but check it

`mesh.inspect` describes a mesh before its modifiers. If `modifiers` isn't empty, the model that leaves Blender can have more triangles than `triangles` says, and faults of its own.
