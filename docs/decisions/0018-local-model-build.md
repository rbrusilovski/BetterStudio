# 0018. Building a model locally in Studio

- **Status:** proposed
- **Date:** 2026-12-22
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2E (shapes 3B, 3C, 3E and 3G)
- **Supersedes:** none. Adds one exception to 0001 rule 4 and 0007 rule 10, for `asset.import` only.

## Why

2E puts a model file into a test place without a person and without uploading. The route was chosen on 2026-12-22: BetterStudio rebuilds the mesh inside Studio, and Rik imports by hand only what has to be kept. Nobody had tried it.

It works on macOS ([evidence](../survey/2E-local-build/README.md)). **Windows is NOT RUN.** But the calls that make a mesh part can make Luau wait, for up to 14 seconds, and 0001 rule 4 and 0007 rule 10 say a write is one call that never waits. The trial showed why that rule matters:

- Other edits land during the wait, a person's and an agent's.
- If the model is already in the place by then, one undo also takes the other edit, or undoing a person's edit removes the model.
- If the connection dies during the wait, Studio still finishes the build and adds the model later.

## Decision

1. **Prepare, then add.** `asset.import` builds in two kinds of call.
   - **Prepare calls may wait, and never change the place.** They make the parts, meshes and images with no parent and keep them in Studio's memory (`shared`), under a key for that run.
   - **One add call never waits.** It follows 0007 rule 10 as it stands: check first, add the whole model with one parent write, read it back, in one undo step.
2. **That is the whole exception.** It covers only prepare calls of `asset.import`, from templates the adapter owns. Property writes, and the call that changes the place, still never wait.
3. **The import holds its Studio's edit turn** from its first prepare call to its read back (0014 rule 4). If a prepare call fails, is cancelled or is lost, the add call isn't sent, so the place is unchanged. The next import clears what was left in memory.
4. **The add call checks again** that the place is the same, the name is free and everything prepared is still there. Anything else stops it before a change.
5. **Meshes and color are held as DataModel content** (`CreateDataModelContentAsync`), color in `MeshPart.TextureContent`. Only that reaches a playtest. Normal, roughness and metalness maps need a `SurfaceAppearance`, which hides the color in a playtest. So a build either shows every map in Edit, or its color in a playtest. The answer says which, and color in a playtest is the default.
6. **Read back what is there, not what was asked:**
   - Count triangles on the linked mesh or its DataModel content, never on a copy: copies of meshes over 30,000 vertices come back empty with no error.
   - Compare positions using the mesh's own origin, because Studio doesn't recenter it.
   - Check `Box` collision with a ray, because it can read back as `Hull`.
   - Report a part whose `MeshContent` is `None` as empty.
7. **0.001 studs stays the limit**, for models within 32,000 studs of the origin. Sizes under 0.001 or over 2,048 studs are listed or refused by name.

## What we didn't choose

- **One call that waits first and adds last.** It is simpler, and undo is right in most cases. But a build whose connection dies still lands later, and an agent's call that is still running shares its undo step.
- **Only `Box` collision, which never waited here.** Roblox documents it as a call that can wait, and doorways and hollow props would be solid.
- **Building inside each playtest.** Every map works if the player's side builds, but the server doesn't see it, and the place itself stays empty. It remains possible for 3E if the maps matter.

## What it costs

- An import is several calls, and other BetterStudio edits in that Studio wait for all of it.
- Prepared parts sit in Studio's memory, where another agent's own Luau could change them. The add call's check and the read back catch that; they don't prevent it.
- Precise collision on the largest mesh took 14 s on a fast Mac. The limit for one call is 30 s (0007 rule 3), so a slower PC may not finish it.
- After save and reopen the mesh and textures are gone, whichever way they are held. 3C has to refill them.
- Playtests in 3E and 3G can use local props for shape, collision and color. Props that need the other maps there have to be imported by hand or built inside the playtest.

We would change this if Windows behaves differently, if Studio starts saving these meshes, or if a `SurfaceAppearance` starts taking DataModel content.
