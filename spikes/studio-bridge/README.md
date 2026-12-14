# Studio bridge spike (roadmap 0.2)

Throwaway code. It answers one question for Phase 0: can an outside process read a place's
instance tree, change one property and read the change back through a supported route? The
route is Roblox Studio's built-in MCP server (`StudioMCP`), spoken to over stdio. Nothing here is
the BetterStudio service, and the runtime choice is not the stack decision (that is roadmap 0.4).

Results and the write-up: [`docs/survey/0.2-studio-bridge-spike.md`](../../docs/survey/0.2-studio-bridge-spike.md).

## Requirements

- macOS with Roblox Studio installed at `/Applications/RobloxStudio.app` (override the server path with `STUDIO_MCP_PATH`). On Windows, set `STUDIO_MCP_PATH` to Studio's `StudioMCP.exe`, as [`fixtures/roblox/README.md`](../../fixtures/roblox/README.md) shows.
- Studio open on a **throwaway** place or a copy of the fixture place, with the MCP server turned on in Studio's Assistant settings.
- Node 18 or newer (tested on Node 24.22.2).

## Dependency

| Package | Version | Purpose | License |
| --- | --- | --- | --- |
| `@modelcontextprotocol/sdk` | 1.32.2 | Official MCP TypeScript SDK: stdio client used to start and talk to `StudioMCP` | MIT |

Its own transitive dependencies are pinned in `package-lock.json`.

## Run

```sh
cd spikes/studio-bridge
npm ci
node preflight.mjs            # 3.1: list tools and open Studio instances -> evidence/preflight.json
node concurrency.mjs 25       # 3.1: two extra clients in parallel for 25 s -> evidence/concurrency.json
node read.mjs --tag run1      # 3.2: tree + Workspace.Baseplate -> evidence/read-*.json
node roundtrip.mjs 10         # 3.3: 10 read/write/read-back/restore cycles -> evidence/roundtrip-10.json
node history-probe.mjs        # 3.3: undo history and float precision -> evidence/history-probe.json
node failures.mjs all         # 3.4 cases C-F -> evidence/failures/*.json
node watch.mjs <case> 180 3   # 3.4 cases A and B: poll while Studio's state changes
node failures.mjs S           # after case B: old studio_id vs case C's made-up id
node tooldiff.mjs --out <f>   # tool list drift vs evidence/preflight.json, plus Studio build
node playtest.mjs             # 3.5: start and stop a playtest -> evidence/playtest-probe.json
node fixture-check.mjs        # 0.6: compare the open fixture copy with its manifest -> evidence/fixture-check.json
node --test                   # unit tests for fixture-lib.mjs and fixture-check.mjs; no Studio needed
```

Every script exits 0 on success and non-zero on failure, and prints where it saved its evidence.

Environment variables: `STUDIO_ID` (use this Studio instance), `PLACE_NAME` (pick the instance
whose name contains this, default `Place1`), `TARGET_PATH` and `PROPERTY` (roundtrip target,
default `Workspace.Baseplate` / `Transparency`), and `EVIDENCE_DIR` (save evidence there instead
of `evidence/`; a relative path is resolved against this folder).

## Safety

- The write scripts change `Workspace.Baseplate.Transparency` (and `Reflectance` in case F) and
  restore the original value. Run them only on a throwaway place or a fixture copy.
- Each `execute_luau` call adds an "Assistant" waypoint to Studio's undo history. Pressing Undo in
  Studio after a run replays the spike's changes, so don't.
- `playtest.mjs` starts a playtest and always tries to stop it before exiting. Tell whoever is
  at Studio first.
- No script saves, publishes, uploads or inserts assets.
