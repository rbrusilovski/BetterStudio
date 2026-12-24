# fixtures

Synthetic and licensed test assets that more than one part uses: the small fixture corpus kept in the repo (spec §20). Roadmap 0.6 adds the first ones: the Roblox test place and the Blender files.

- [`roblox/`](roblox/README.md): `fixture-place.rbxlx`, a small place with known contents, for anything that reads or writes a place through Studio. Open a copy, never the original.
- [`blender/`](blender/README.md): three small Blender scenes with known contents (a lopsided object with labelled axes, nested parents, a multi-material prop), each with the JSON it's checked against.
- [`glb/`](glb/README.md): the same scenes exported as `.glb` files, plus one with awkward names and contents, each with the JSON a reader is checked against.
- [`rigs/`](rigs/README.md): a character, a machine and a broken rig for each fault but one, built by a script in Studio, with the JSON `rig.inspect` is checked against.
- [`skills/`](skills/README.md): two small skill packages and a lock file with both, for anything that reads skills.

Layout and conventions: [decision 0004](../docs/decisions/0004-repo-layout-and-conventions.md).
