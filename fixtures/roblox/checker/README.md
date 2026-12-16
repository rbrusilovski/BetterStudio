# Fixture checker

`fixture-check.mjs` reads an open copy of the [fixture place](../README.md) through Roblox Studio's built-in MCP
server (`StudioMCP`) and compares it with [`fixture-place.manifest.json`](../fixture-place.manifest.json). It calls
only `list_roblox_studios` and `inspect_instance`, and refuses any Studio window that isn't a `fixture-run-*` copy.
It was written for the 0.2 Studio bridge spike and the 0.6 fixture test, and moved here when roadmap 1.3 retired
that spike.

## Run

Open a copy and check it as [`fixtures/roblox/README.md`](../README.md#check-a-copy) shows. In short, from this
folder:

```sh
npm ci
PLACE_NAME=fixture-run-a node fixture-check.mjs     # macOS; on Windows set STUDIO_MCP_PATH too
node fixture-check.mjs --compare-ids <a.json> <b.json>   # compare two reports' uniqueIds; no Studio
```

Exit codes: 0 everything matches; 1 a mismatch; 2 no Studio, no connection, no fixture copy, a missing or malformed
manifest, or (with `--compare-ids`) a report it can't read; 3 the original `fixture-place.rbxlx` is open.

Environment: `STUDIO_MCP_PATH` (the server, default the macOS app's), `STUDIO_ID` or `PLACE_NAME` (which window),
and `EVIDENCE_DIR` (where reports go; a relative path is resolved against this folder). Unset, reports go to
`betterstudio-fixture-check/` in the system's temporary folder, never into the repo.

## Tests

```sh
npm ci
node --test
```

They test `fixture-lib.mjs` and the checker's exits that come before Studio is contacted. They need no Studio.
CI runs them, with the Python fixture tests, in the `fixtures` job of [`ci.yml`](../../../.github/workflows/ci.yml).

## Dependency

| Package | Version | Purpose | License |
| --- | --- | --- | --- |
| `@modelcontextprotocol/sdk` | 1.32.2 | Official MCP TypeScript SDK: stdio client used to start and talk to `StudioMCP` | MIT |

Its own transitive dependencies are pinned in `package-lock.json`. Node 18 or newer.
