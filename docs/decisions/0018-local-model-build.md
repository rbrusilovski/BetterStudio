# 0018. Building a model locally in Studio

- **Status:** accepted (by Rik, 2026-12-23, on the macOS trial; Windows trial still to run)
- **Date:** 2026-12-22
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2E (shapes 3B, 3C, 3E and 3G)
- **Supersedes:** none. Adds one exception to 0001 rule 4 and 0007 rule 10, for `asset.import` only, and one to 0007 rule 4, for a test script.

## Why

2E puts a model file into a test place without a person and without uploading. The route chosen on 2026-12-22: BetterStudio rebuilds the mesh inside Studio, and Rik imports by hand only what has to be kept.

It works on macOS ([evidence](../survey/2E-local-build/README.md)). **Windows is NOT RUN.** But the calls that make a mesh part, make its content and count its triangles can make Luau wait, for up to 14 seconds. 0001 rule 4 and 0007 rule 10 say a write is one call that never waits, and the trial showed why:

- Other edits land during the wait, a person's and an agent's.
- If the model is already in the place by then, one undo also takes the other edit, or undoing a person's edit removes the model.
- If the server dies during the wait, Studio still finishes the build and adds the model later.

## Decision

1. **Prepare, then add.** `asset.import` builds in two kinds of call.
   - **Prepare calls may wait, and never change the place.** They make the parts, meshes and images with no parent, count each mesh's triangles, and keep it all in Studio's memory (`shared`), under a key for that run.
   - **One add call never waits.** It follows 0007 rule 10 as it stands: check first, add the whole model with one parent write, read it back, in one undo step.
2. **That is the whole exception.** It covers only prepare calls of `asset.import`, from templates the adapter owns. Property writes, and the call that changes the place, still never wait.
3. **The import holds its Studio's edit turn** from its first prepare call to its read back (0014 rule 4), and has a total time limit, which pull request 3 sets. If a prepare call fails, is cancelled or is lost, the add call isn't sent, so the place is unchanged. The next import clears what earlier ones left in memory, within the limits in rule 4.
4. **The add call checks again** that the place is the same, the name is free, and the prepared model holds exactly the instances, sizes and contents that were prepared. Anything else stops it before a change. It then marks the run's key as added.
   - **A lost answer** leaves the import `unknown`, and the add is never sent twice. A read settles it as 0010 rule 10 does. The mark or the model means it landed. The run's memory still there without the mark means it didn't, but only 5 s after the cut-off and once the add's server has gone. If that memory is gone too, nothing can settle it, and it moves to the lost list (0010 rule 11).
   - **Clearing** only drops memory. It never destroys or changes a model that is in the place, and it waits until an `unknown` import is settled or lost.
5. **Meshes and color are held as DataModel content** (`CreateDataModelContentAsync`), color in `MeshPart.TextureContent`. Only that reaches a playtest. Normal, roughness and metalness maps need a `SurfaceAppearance`, which hides the color in a playtest. So a build either shows every map in Edit, or its color in a playtest. The answer says which, and color in a playtest is the default.
6. **Read back what is there, not what was asked:**
   - **Triangles:** the prepare call counts them from the content. The add call never counts. It checks that the part in the place holds that same content (`==`), which needs no wait. A later count is a read: it may wait, and changes nothing.
   - **Position:** compare using the mesh's own origin, because Studio doesn't recenter it.
   - **Collision:** check with rays, because `Box` can read back as `Hull`. One ray only shows that a part is solid. Telling the kinds apart takes one through a gap or past a slope.
   - **Empty parts:** report a part whose `MeshContent` is `None` as empty.
7. **0.001 studs stays the limit**, for models within 32,000 studs of the origin. Sizes under 0.001 or over 2,048 studs are listed or refused by name.
8. **The trial's script is a third test-only client** beside the two in 0007 rule 4. It is never linked into the daemon, and may use `open_place`, `close_place` and `save_place`, only on an unpublished `fixture-run-*` copy.

## What we didn't choose

- **One call that waits first and adds last.** Simpler, but a build whose server dies still lands later, and another agent's open call shares its undo step.
- **Taking the edit turn only for the add call.** Other agents would hardly wait. But 0014 rule 4 gives an import the turn, and what it checked first could change before the add.
- **Only `Box` collision, which never waited here on live meshes.** Roblox documents it as a call that can wait, and doorways and hollow props would be solid.
- **Building inside each playtest.** Every map shows if the player's side builds, but the server doesn't see it, the place itself stays empty, and that side could hold only 8 meshes at once while building.

## What it costs

- **A long import makes other agents' edits fail.** They wait a third of their time, 20 s for `studio.set_properties` (0014 rule 5), then fail with `timeout` and can be tried again.
- Precise collision on the largest mesh took 14 s on a fast Mac. Two of those outlast the 20 s, and a slower PC may not finish one within a call's 30 s (0007 rule 3).
- If an agent outside BetterStudio starts a call between the last prepare call and the add, and it is still open when the add runs, they share one undo step. One undo then takes both.
- Prepared parts sit in Studio's memory, where another agent's own Luau could change them. The add call catches added, removed or swapped parts, and swapped meshes and colors. It doesn't catch a change to a property it doesn't compare, or to the memory it compares with.
- After save and reopen the mesh and textures are gone. 3C has to refill them.
- Playtests in 3E and 3G can use local props for shape, collision and color. Props that need the other maps there have to be imported by hand or built inside the playtest.

**Not tried:** Windows, many parts or large images in one import, clearing leftovers, two imports in a row, and the edit turn itself, which needs product code.

We would change this if Windows behaves differently, if Studio starts saving these meshes, or if a `SurfaceAppearance` starts taking DataModel content.
