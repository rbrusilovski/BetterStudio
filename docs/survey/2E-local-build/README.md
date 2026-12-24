# 2E: what the local build does in real Studio

Stage 2E, check 1. The route is decided in [0018](../../decisions/0018-local-model-build.md); this page has the evidence. What Studio's own import window shows is in [import-window.md](import-window.md).

**Short answer: it works on macOS.** In Edit, with nothing switched on, Studio builds a mesh part from numbers, with collision and every texture map. Shape, collision and color can reach a playtest. After save and reopen, only an empty part with its size and collision is left.

| | macOS | Windows |
|---|---|---|
| All questions below | **PASS**, 2026-12-22, Studio 0.751.0.7511598, macOS 27.2.1, Apple M5 | **NOT RUN**, needs Tay's PC |

PASS means the question was answered from what Studio did, not that the answer is good news. Everything ran in a copy of the fixture place, saved only to its own local file. No script calls anything that uploads or publishes, and the Importer wasn't opened.

## Answers

**1. Does it work outside a playtest, and what does it need?** Yes, with nothing switched on, in an unpublished place. Roblox's documentation says published games need "Allow Mesh / Image APIs"; not tested. ([build.json](results-macos/build.json))

**2. Collision and texture maps?** All work in Edit.
- *Collision.* Rays through a U shape's gap pass with `Default` and `PreciseConvexDecomposition`, and are stopped by `Box` and `Hull`, as they should be.
- *Maps.* Color, normal, roughness, metalness and the emissive mask each change the [picture](results-macos/1-build-lit.jpg): compare each plate with the plain one, top right. Roughness and metalness are subtle there: they were judged by eye, on plates where half the map differs.
- *Trap:* a mesh isn't recentered. `Position` is the mesh's own origin, not its middle, so a builder has to center the vertices or allow for it.
- *Trap:* asking for `Box` on an off-center mesh gives box collision but reads back as `Hull`. Setting `CollisionFidelity` on a finished part doesn't change its collision, and the property goes back to what it was.
- *Trap:* a `SurfaceAppearance` takes only live `EditableImage`s. It refuses DataModel content for every map ([build.json](results-macos/build.json), "value should be an EditableImage Content"). Roblox's documentation shows the opposite: the code sample of [`CreateSurfaceAppearanceAsync`](https://create.roblox.com/docs/reference/engine/classes/AssetService#CreateSurfaceAppearanceAsync) (page updated 2026-12-18) passes a result of `CreateDataModelContentAsync` as `EmissiveMask`. The sample is only on the website: Roblox's GitHub copy of that page has just its name. `MeshPart.TextureContent` accepts it, for color only.
- *Trap:* when parts share one live `EditableMesh` and only some have texture maps, Studio didn't draw one of them (seen while writing the scripts, not in the results). Parts that share one DataModel content were all drawn.

**3. Do they reach a playtest?** It depends on how the part holds them. ([playtest.json](results-macos/playtest.json), [picture](results-macos/4-playtest-built-before.jpg), left to right as in the table)

| Built in Edit, then Play | Collision | Shape | Color | Normal, roughness, metalness |
|---|---|---|---|---|
| Linked to the `EditableMesh` | yes | **no**, a small block | no | no |
| Mesh as DataModel content, `SurfaceAppearance` | yes | yes | no | no |
| Mesh and color as DataModel content (`TextureContent`) | yes | yes | **yes** | no |
| The same plus a `SurfaceAppearance` | yes | yes | **no**, the emptied one hides it | no |

Server and player agree, and collision was right for `Box`, `Hull`, `Default` and `Precise`. In a playtest the shape can be seen but its triangles can't be counted: Studio won't turn that content back into a mesh. Built during a playtest **by the server**, the player gets shape and color only from DataModel content; live images arrive as a checkerboard. Built **by the player's side**, shape, collision and every map read back right, and the server doesn't see any of it. The maps are also drawn there: a [picture](results-macos/4-playtest-plates-by-client.jpg) of the test plates shows the same marks as [the one in Edit](results-macos/1-build-lit.jpg) for each map ([plates.json](results-macos/plates.json)). Two limits:
- *Only some seconds later.* Studio draws a new playtest in less detail at first. After 2 s only color and the emissive mask showed, and after 20 s every map did (seen while writing the scripts; the recorded picture is from 40 s). A picture taken too soon looks as if maps are missing.
- *Little memory.* The player's side could hold 8 `EditableMesh`es at once, however small, and then `CreateEditableMesh` returned nil. Edit held 500, where the count stopped.

Stopping the playtest leaves the Edit build intact.

**4. What is left after save, close and reopen?** The part, its name, place, size and collision, for all four kinds of collision. The mesh and every texture are gone, DataModel content included: the file holds `<null>` for every one of this trial's. Such a part has `MeshContent.SourceType` `None`, which is how to tell it is empty. Studio still draws it as a block. ([reopen.json](results-macos/reopen.json))

**5. How big, and how fast?** The largest allowed mesh fits in one call: 60,000 vertices and 20,000 triangles is 2.9 MB as base64. A 12 MB call worked. A 16 MB one had no answer after 15 s, and Studio kept working. One more triangle or vertex is refused ("Triangle count above limit", "Vertex count above limit"). ([limits.json](results-macos/limits.json))

| Time to make the part | Box | Hull | Default | Precise |
|---|---|---|---|---|
| 2,000 triangles | under 1 ms | 12 ms | 33 ms | 0.5 s |
| 20,000 triangles, shared vertices | 1 ms | 0.1 s | 0.1 s | 6 s |
| 20,000 triangles, 60,000 vertices | 2 ms | 0.2 s | 0.1 s | **14 s** |

*Trap:* with more than 30,000 vertices, copying the part's mesh with `CreateEditableMeshAsync` answers without an error and gives an **empty** mesh, if the part is linked to an `EditableMesh`. With DataModel content the count is right at every size.

**6. Is a build one undo step?** Yes, if it is added to the place in one go. After undo and redo, seven parts read back exactly as before: triangles, size, collision by ray, and one pixel of color and of each map ([redo.json](results-macos/redo.json), [picture](results-macos/3-after-redo.jpg)). Edit > Undo and Edit > Redo in Studio's menu did the same. Any later `execute_luau` call empties Redo, even one that only reads.

**7. Can another edit land while a build waits?** Yes, both an agent's and a person's. These calls made Luau wait:

| Call | Waited |
|---|---|
| `CreateMeshPartAsync` with `Hull`, `Default` or `Precise` | always, 12 ms to 14 s |
| `CreateDataModelContentAsync`, for a mesh or an image | always, 11 to 45 ms |
| `CreateEditableMeshAsync`, to count the triangles of DataModel content | always, about 17 ms (on a live mesh it didn't wait, 5 times of 5) |
| `CreateMeshPartAsync` with `Box`, `CreateSurfaceAppearanceAsync` | never here, but Roblox documents both as calls that can. `Box` was timed only on live meshes |

What the wait does to undo depends on when the place is changed ([waiting.json](results-macos/waiting.json), [by-hand.json](results-macos/by-hand.json)). Every build here holds its mesh and color as DataModel content, as 0018 chooses.

| The build changes the place | Another agent's edit ends during the wait | Another agent's call starts during the wait and is still open at the end | A person edits during the wait |
|---|---|---|---|
| Before it waits | one undo takes **both** | one undo takes **both** | the build splits, and undoing the person's edit removes the model |
| After every wait, same call | separate steps | one undo takes **both** | separate steps |
| In a second call that never waits | separate steps | separate steps | separate steps |

One case still shares a step with the second call: another agent's call that **starts between the two calls** and is still open when the model is added. One undo then takes both.

*The add never waited*, and took under 1 ms each time. It checks what was prepared, adds it, and reads back mesh, color and size, and with one ray that it is solid, not which kind of collision it has. It doesn't count triangles: the prepare call counts them, and the add checks that the part still holds the very content that was counted. That is enough, because an identical copy isn't equal, changing the original mesh didn't change the content, a script can't set `MeshContent`, and after `MeshPart:ApplyMesh` the two were no longer equal (`content` in waiting.json). The add refused, with the place unchanged, when nothing was prepared, the name was taken, a script had been put in, a part had been swapped for one with its name, or `ApplyMesh` had put in an identical copy of the mesh.

*A build that stops halfway.* Each call was cut off while it waited:

| | The client gives up and says so | The server is killed |
|---|---|---|
| Prepare call | stopped, place unchanged | ran on, **place unchanged**, the model waits in memory |
| One-call build | stopped, place unchanged | ran on, and **the model was added later** |

If the add's own answer is lost, the mark it leaves in memory shows that it ran. A missing mark proves nothing by itself (0018 rule 4).

*This differs from Windows.* There, Luau whose client gave up [ran to its end](../../../roadmap/plans/phase-1-several-agents/evidence/windows-2026-12-20/calls-given-up-on.md), and 0014 rule 13 says so. On this Mac it stopped at its wait, a plain `task.wait` included. 0018 doesn't depend on either.

**8. Can Studio hold 0.001 studs?** Yes, close enough to the origin. The worst position error was 0.00046 at 16,000 studs, 0.00098 at 20,000 and 0.00195 at 50,000. That is how finely the number type (float32) can count, so the limit is about 32,000 studs from the origin. Vertices come back exactly as sent, and the normals of the one cube tried came back within 0.0007 once they had been DataModel content (`content` in waiting.json). Sizes hold from 0.001 to 2,048 studs: thinner becomes 0.001, larger is refused. ([precision.json](results-macos/precision.json))

## Weak or untested

- Windows. Times are from one fast Mac, mostly one or two runs each.
- The by-hand edits were one Edit > Duplicate per case, and one Undo and Redo, pressed in Studio's menu by the agent through computer use.
- Textures were 64 pixels or smaller. Large images, transparency and very many parts in one build weren't tried.
- Team Create, published places and a full Studio restart weren't tried.

## Run it again

**Have only one Studio open.** With it at its start page and its MCP server on, copy the fixture outside the repo as `fixture-run-<x>.rbxlx` and open the copy (see [the fixture's README](../../../fixtures/roblox/README.md)). The scripts run nothing in any other place, and `reopen` stops, before it closes anything, if `COPY_PATH` isn't the very file that is open.

**An exception to the fixture's rules:** `reopen` uses Studio MCP's `save_place`, because what a save keeps is one of the questions. It saves only an unpublished `fixture-run-*` copy, to its own local file. Decision 0018 rule 8 allows this.

```sh
(cd fixtures/roblox/checker && npm ci)
COPY_PATH=/tmp/bs-fixture/fixture-run-2e.rbxlx node docs/survey/2E-local-build/run.mjs results-macos fixture-run-2e
node docs/survey/2E-local-build/run.mjs results-macos fixture-run-2e by-hand
```

Windows PowerShell:

```powershell
Push-Location fixtures\roblox\checker; npm ci; Pop-Location
$env:STUDIO_MCP_PATH = Join-Path (Split-Path (Get-ItemProperty HKCU:\Software\Roblox\RobloxStudio).ContentFolder) 'StudioMCP.exe'
$env:COPY_PATH = "$env:TEMP\bs-fixture\fixture-run-2e.rbxlx"
node docs\survey\2E-local-build\run.mjs results-windows fixture-run-2e
node docs\survey\2E-local-build\run.mjs results-windows fixture-run-2e by-hand
```

The first run takes about four minutes on a fast Mac. `by-hand` prints what to press in Studio's Edit menu, four times, and takes about a minute more. Name steps (`build limits redo waiting playtest plates precision reopen by-hand`) to run only those.

A run that prints `WITH PROBLEMS` exits with 1. It had a failed call, an edit that missed its moment, or a save, close, undo or redo that didn't happen. The message says which. Run that step again before believing its results. For the texture maps, look at the plate pictures yourself: judge them only if the diamond plate at the top shows its pattern. A picture that couldn't be taken counts as a problem, and the old one is deleted first.

Absolute paths are blanked in the results, because they can hold a person's name. The terminal can still show them, so don't paste terminal text into the pull request.
