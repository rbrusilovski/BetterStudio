# 2E: what the local build does in real Studio

Stage 2E, check 1. The route is decided in [0018](../../decisions/0018-local-model-build.md); this page has the evidence.

**Short answer: it works on macOS.** Without a playtest and without switching anything on, Studio builds a mesh part from numbers, with collision and every texture map. Shape, collision and color can reach a playtest. After save and reopen, only an empty part with its size and collision is left.

| | macOS | Windows |
|---|---|---|
| All questions below | **PASS**, 2026-12-22, Studio 0.751.0.7511598, macOS 27.2.1, Apple M5 | **NOT RUN**, needs Tay's PC |

PASS means the question was answered from what Studio did, not that the answer is good news. Everything ran in a copy of the fixture place, saved only to its own local file. Nothing was uploaded or published, and the Importer wasn't opened.

## Answers

**1. Does it work outside a playtest, and what does it need?** Yes, with nothing switched on, in an unpublished place. Roblox's documentation says published games need "Allow Mesh / Image APIs"; not tested. ([build.json](results-macos/build.json))

**2. Collision and texture maps?** All work in Edit.
- *Collision.* Rays through a U shape's gap pass with `Default` and `PreciseConvexDecomposition`, and are stopped by `Box` and `Hull`, as they should be.
- *Maps.* Color, normal, roughness, metalness and the emissive mask each change the [picture](results-macos/1-build-lit.jpg). Roughness and metalness are subtle there: they were judged by eye, on plates where half the map differs.
- *Trap:* a mesh isn't recentered. `Position` is the mesh's own origin, not its middle, so a builder has to center the vertices or allow for it.
- *Trap:* asking for `Box` on an off-center mesh gives box collision but reads back as `Hull`. Setting `CollisionFidelity` on a finished part doesn't change its collision, and the property goes back to what it was.
- *Trap:* a `SurfaceAppearance` takes only live `EditableImage`s. It refuses DataModel content, although Roblox's documentation shows that working. `MeshPart.TextureContent` accepts it, for color only.

**3. Do they reach a playtest?** It depends on how the part holds them. ([playtest.json](results-macos/playtest.json), [picture](results-macos/4-playtest-built-before.jpg), left to right as in the table)

| Built in Edit, then Play | Collision | Shape | Color | Normal, roughness, metalness |
|---|---|---|---|---|
| Linked to the `EditableMesh` | yes | **no**, a small block | no | no |
| Mesh as DataModel content, `SurfaceAppearance` | yes | yes | no | no |
| Mesh and color as DataModel content (`TextureContent`) | yes | yes | **yes** | no |
| The same plus a `SurfaceAppearance` | yes | yes | **no**, the emptied one hides it | no |

Server and player agree. In a playtest the shape can be seen but its triangles can't be counted: Studio won't turn that content back into a mesh. Built during a playtest **by the server**, the player gets shape and color only from DataModel content; live images arrive as a checkerboard. Built **by the player's side**, everything works, and the server doesn't see it. Stopping the playtest leaves the Edit build intact.

**4. What is left after save, close and reopen?** The part, its name, place, size and collision. The mesh and every texture are gone, DataModel content included: the file holds `<null>` for each. Such a part has `MeshContent.SourceType` `None`, which is how to tell it is empty. Studio still draws it as a block. ([reopen.json](results-macos/reopen.json))

**5. How big, and how fast?** The largest allowed mesh fits in one call: 60,000 vertices and 20,000 triangles is 2.9 MB as base64. A 12 MB call worked. A 16 MB one was never answered, and Studio kept working. One more triangle or vertex is refused ("Triangle count above limit", "Vertex count above limit"). ([limits.json](results-macos/limits.json))

| Time to make the part | Box | Hull | Default | Precise |
|---|---|---|---|---|
| 2,000 triangles | under 1 ms | 12 ms | 33 ms | 0.5 s |
| 20,000 triangles, shared vertices | 1 ms | 0.1 s | 0.1 s | 6 s |
| 20,000 triangles, 60,000 vertices | 2 ms | 0.2 s | 0.1 s | **14 s** |

*Trap:* with more than 30,000 vertices, copying the part's mesh with `CreateEditableMeshAsync` answers without an error and gives an **empty** mesh. Counting on `MeshContent.Object`, or on DataModel content, is right.

**6. Is a build one undo step?** Yes, if it is added to the place in one go. Redo brings back mesh, textures and collision, from Luau and from Studio's Edit menu. Any later `execute_luau` call empties Redo, even one that only reads.

**7. Can another edit land while a build waits?** Yes, both an agent's and a person's. Making a part waited for a frame or more with `Hull`, `Default` and `Precise` in most calls, up to 14 s. `Box` and `SurfaceAppearance` never waited here, though Roblox documents both as calls that can. What the wait does to undo depends on when the place is changed ([waiting.json](results-macos/waiting.json), [by-hand.json](results-macos/by-hand.json)):

| The build changes the place | Another agent's edit ends during the wait | Another agent's edit is still running | A person edits during the wait |
|---|---|---|---|
| Before it waits | one undo takes **both** | one undo takes **both** | the build splits, and undoing the person's edit removes the model |
| After every wait, same call | separate steps | one undo takes **both** | separate steps |
| In a second call that never waits | separate steps | separate steps | not tried by hand |

If the server is killed during the wait, a one-call build **still adds the model** afterwards, with nobody left to hear about it. If the client gives up and says so, Studio stops the call at its wait. Both are in waiting.json.

**8. Can Studio hold 0.001 studs?** Yes, close enough to the origin. The worst position error was 0.00046 at 16,000 studs, 0.00098 at 20,000 and 0.00195 at 50,000. That is how finely the number type (float32) can count, so the limit is about 32,000 studs from the origin. Vertices come back exactly as sent. Sizes hold from 0.001 to 2,048 studs: thinner becomes 0.001, larger is refused. ([precision.json](results-macos/precision.json))

## Weak or untested

- Windows. Times are from one fast Mac, mostly one or two runs each.
- The by-hand edit was one Edit > Duplicate per case, pressed in Studio's menu by the agent.
- Textures were 64 pixels or smaller. Large images, transparency and very many parts in one build weren't tried.
- Team Create, published places and a full Studio restart weren't tried.

## Run it again

With one Studio at its start page and its MCP server on, copy the fixture outside the repo as `fixture-run-<x>.rbxlx` and open the copy (see [the fixture's README](../../../fixtures/roblox/README.md)). The script refuses any other place. The `reopen` step saves to that copy.

```sh
(cd fixtures/roblox/checker && npm ci)
COPY_PATH=/tmp/bs-fixture/fixture-run-2e.rbxlx node docs/survey/2E-local-build/run.mjs results-macos fixture-run-2e
```

Windows PowerShell:

```powershell
Push-Location fixtures\roblox\checker; npm ci; Pop-Location
$env:STUDIO_MCP_PATH = Join-Path (Split-Path (Get-ItemProperty HKCU:\Software\Roblox\RobloxStudio).ContentFolder) 'StudioMCP.exe'
$env:COPY_PATH = "$env:TEMP\bs-fixture\fixture-run-2e.rbxlx"
node docs\survey\2E-local-build\run.mjs results-windows fixture-run-2e
```

It takes about two minutes. Add step names (`build limits waiting playtest precision reopen`) to run only those. The by-hand edit isn't in the script.
