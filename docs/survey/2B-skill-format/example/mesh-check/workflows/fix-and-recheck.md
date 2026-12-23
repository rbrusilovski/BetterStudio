# Fix and check again

1. Work on a copy of the `.blend` file, and tell the person its name.
2. Fix one kind of fault at a time, in this order: `missing_image`, `negative_scale`, `zero_area_faces`, `edges_with_many_faces`, `missing_uvs`. New UVs come last because the other fixes can change them.
3. Run `mesh.inspect` on the copy after each kind. Go on only if that kind is gone and no new one has come.
4. Compare `bounds_world` and `triangles` with the first run. If the size or shape changed more than the fix explains, go back a step.
5. Leave the original file alone. The person decides whether the copy replaces it.
