# 0001. Studio bridge route: built-in Studio MCP behind a BetterStudio adapter

- **Status:** accepted
- **Date:** 2026-12-11
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 0.3, 1.3
- **Supersedes:** none

## Context

BetterStudio needs one way to read and change a running Roblox Studio session (spec §13.1–13.3, §23, §24). Roadmap 1.3 builds that Studio adapter; 0.4 picks the stack around it. There are two native routes:

- **Built-in Studio MCP:** the MCP server that ships inside Studio (`StudioMCP`, stdio), documented at <https://create.roblox.com/docs/studio/mcp>.
- **Plugin bridge:** a BetterStudio-owned Studio plugin that long-polls the BetterStudio service over localhost HTTP, as Roblox's archived `Roblox/studio-rust-mcp-server` does.

Inputs:

- **Requirements:** 30 rows (R01–R30) taken from the spec, in [`docs/survey/0.3-build-vs-reuse.md`](../survey/0.3-build-vs-reuse.md#requirements). The table there gives each row's spec section, the built-in answer with evidence, and the plugin answer (design, not tested). It is the full requirement-by-requirement table for this decision; the summary below repeats every row.
- **0.2 spike** ([PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2), branch `rik/0.2-studio-bridge-spike`): a Node process drove the built-in server over stdio. 10/10 write and readback round trips (median about 317 ms), 3 concurrent clients with 0 failures, playtest start/stop/console/capture all worked. It also found: no set-property tool (writes go through `execute_luau`), no revision counter, no machine-readable errors, partial failures not reported, "server off", "Studio closed" and "Studio restarting" indistinguishable, and the tool list changing from 44 to 47 after a restart on the same build and server version.
- **Constraints:** spec §26, "Keep the local service independent of undocumented native interfaces". AGENTS.md: no Studio executable patching before F.1; installing a plugin needs Rik's approval (not given, so no plugin was tested).

Evidence keys used below: **[0.2] `file`** = `spikes/studio-bridge/evidence/<file>` on `rik/0.2-studio-bridge-spike`; **[docs]** = the Studio MCP docs page, read 2026-12-11; **[RO]** = [`docs/survey/0.3-evidence/4.2-readonly-checks.txt`](../survey/0.3-evidence/4.2-readonly-checks.txt); **[schemas]** = tool texts captured in [0.2] `failures/AB-recovery-preflight.json`; **design** = Phase 4.3 desk design, not tested.

Note (2026-12-12, PR #8): `rik/0.2-studio-bridge-spike` was deleted after PR #2 merged. The same [0.2] files are at commit `bbb6a23` (PR #2's merge); read one with `git show bbb6a23:spikes/studio-bridge/evidence/<file>`.

### Requirement-by-requirement summary

| ID | Requirement (spec) | Built-in Studio MCP | Evidence (built-in) | Plugin bridge | Evidence (plugin) |
|---|---|---|---|---|---|
| R01 | Explicit Studio target (§13.1, §13.2) | Yes, tested; stale and made-up ids reply identically | [0.2] `failures/C-unknown-studio-id.json`, `failures/B-followup-stale-studio-id.json` | Session GUID per plugin, S | not tested (design) |
| R02 | Read tree and properties (§13.1, §23) | Yes, tested | [0.2] `read-baseplate-diff.txt`, `read-tree-run1.json`; [RO] | Luau walk plus API dump, M | not tested (design) |
| R03 | Write with acknowledgement and readback (§13.3, §23) | Partly, tested: Luau write, separate readback | [0.2] `roundtrip-10.json` | Recorded write plus readback, S | not tested (design) |
| R04 | Expected-revision check before mutation (§13.1, §13.6, §23) | No; adapter baseline check in one Luau chunk (not tested) | [0.2] `history-probe.json`; [RO] | Own counter on tracked instances, M | not tested (design) |
| R05 | Revision before/after in results (§13.3) | No | [0.2] `roundtrip-10.json`; [RO] | Own counter, S | not tested (design) |
| R06 | Stable IDs, external mapping, ambiguity (§23) | Partly: `uniqueId` session-stable (tested); reload not tested; not readable from Luau | [0.2] `roundtrip-10.json`, `read-summary-after-B.json`; [RO] | GUID attribute, M | not tested (design) |
| R07 | Runtime discovery of build and operations (§13.1, §13.2, §23) | Partly, tested: `tools/list` works but changes without a version | [0.2] `toollist-diff-after-B.json` | Feature probe, M | not tested (design) |
| R08 | Five failure categories (§23) | No: text matching only; several cases indistinguishable | [0.2] `failures/*.json` | Own protocol, S | not tested (design) |
| R09 | Partial operation says what changed (§13.3) | No, tested | [0.2] `failures/F-partial-failure.json` | Per-change status, S | not tested (design) |
| R10 | Timeout/disconnect: keep state, reconnect, read back (§13.6) | Partly, tested: transport survives restart; timeout not tested | [0.2] `failures/B-studio-restart.json`, `failures/AB-recovery-roundtrip-1.json` | Session GUID change, M | not tested (design) |
| R11 | Degraded capability, reads keep working (§13.6) | Partly: only an empty list | [0.2] `failures/A-mcp-server-toggle.json` | Feature list, S | not tested (design) |
| R12 | Several agents, serialised writes (§23) | Partly: concurrent reads tested; writes not | [0.2] `concurrency.json` | Service-owned queue, M | not tested (design) |
| R13 | Script sync with separate states (§10, §23) | Partly: script tools documented, not tested | [docs]; [schemas] | Source readback, M | not tested (design) |
| R14 | Driven by our service; CLI and MCP share operations (§13.3, §26) | Yes, tested (Node MCP client over stdio) | [0.2] `preflight.json`, `roundtrip-10.json` | Own protocol, S | not tested (design) |
| R15 | Playtest start/stop (§24) | Partly, tested: start/stop only | [0.2] `playtest-probe.json` | `StudioTestService`, M | not tested (design) |
| R16 | Player input in playtests (§24) | Unknown: documented tools, not tested | [docs]; [schemas] | No documented route, L | not tested (design) |
| R17 | Tagged observation captures (§24, §19.8) | Partly: pixels tested, metadata not provided | [0.2] `playtest-probe.json` | Metadata yes, pixels no route, L | not tested (design) |
| R18 | Runtime state and logs (§13.1, §24) | Partly: whole-log console tested | [0.2] `playtest-probe.json` | `LogService`, M | not tested (design) |
| R19 | Supported import plus readback (§19.9, §23) | Partly: `insert_asset` by ID documented, not tested; no importer | [docs] | No importer route, L | not tested (design) |
| R20 | Documented interfaces only (§23, §26) | Yes (documented); contract unversioned | [docs]; [0.2] `toollist-diff-after-B.json` | Documented plugin APIs, S | not tested (design) |
| R21 | Scoped permissions, no implicit upload/publish (§13.3, §13.6) | No at the server; adapter allowlist | [docs] Warning box | Only our operations, S | not tested (design) |
| R22 | Local and offline (§13.2) | Unknown, not tested | [docs] | localhost only, S | not tested (design) |
| R23 | Windows-first (§13.2) | Unknown: documented, not tested | [docs] | Luau anywhere, S | not tested (design) |
| R24 | Request envelope fields (§13.3) | No at the server | [0.2] `preflight.json` | Own envelope, S | not tested (design) |
| R25 | Tool cost/side-effect descriptions (§13.3) | No at the server | [0.2] `toollist-diff-after-B.json` | Own catalog, S | not tested (design) |
| R26 | Install checks and uninstall manifest (§13.2) | Partly: nothing to install; toggle state not detectable | [docs]; [0.2] `failures/A-mcp-server-toggle.json` | Copy `.rbxm`, S | not tested (design) |
| R27 | Untrusted content, no secrets (§13.6) | Partly: tool descriptions include agent instructions | [schemas] | Data only, S | not tested (design) |
| R28 | Isolated test places (§24) | Partly: place identity readable; not enforced | [RO]; [docs] | Fixture allowlist, S | not tested (design) |
| R29 | Property-level baselines (§23) | Partly, tested: full property snapshot | [0.2] `read-baseplate-diff.txt` | Snapshots, M | not tested (design) |
| R30 | Evidence tied to IDs and revision (§13.1, §24) | Partly: ids yes, revision no | [0.2] `roundtrip-10.json`; [RO] | Session GUID plus counter, S | not tested (design) |

## Decision

**Option C: use Roblox's built-in Studio MCP server as the only Studio transport, behind a BetterStudio Studio adapter in the core service. Add a BetterStudio plugin only for a gap that has been proven, in testing, to be impossible to close through the built-in server.**

For roadmap 1.3, an agent building the Studio adapter follows these rules:

1. **The core service is an MCP client of `StudioMCP`.** It spawns the server over stdio (macOS `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP`, Windows `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat`) and keeps one long-lived connection. Agents never talk to `StudioMCP` directly through BetterStudio; they call BetterStudio's typed operations (CLI and MCP), which call the adapter.
2. **Allowlist, don't pass through.** The adapter uses only the tools it needs (start with `list_roblox_studios`, `get_studio_state`, `search_game_tree`, `inspect_instance`, `execute_luau`, `script_read`, `start_stop_play`, `get_console_output`, `screen_capture`). `save_place`, `open_place`, `close_place`, `insert_asset`, `upload_image`, `open_cloud_invoke`, `generate_*` and `submit_feedback` stay unreachable until a roadmap item adds them with the separate approval §13.6 requires.
3. **Contract check on every connect.** List tools, compare the names and input schemas the adapter relies on with a checked-in snapshot, and disable any operation whose tool is missing or changed (spec "Disable incompatible operations rather than silently running unverified integrations"). Never cache by Studio build or server version.
4. **Writes use adapter-owned Luau templates sent through `execute_luau`.** One call per operation, which in a single unyielding chunk: checks each target's current properties against the adapter's baseline (conflict = stop, report "incompatible revision"); applies changes one by one inside a `ChangeHistoryService` recording; records per-step status; reads the values back; and returns structured JSON. Agents never send free-form Luau through the write path.
5. **The adapter owns revisions.** It keeps a per-target property baseline and its own revision number for each `(studio_id, object)` it tracks, and reports revision before/after. A new `studio_id` means a new session: all baselines are stale and must be re-read.
6. **The adapter owns error codes.** Map the server's replies to the five §23 categories in one module, with a contract test per known reply text (cases A–G from 0.2). Don't trust `isError` alone for reads. Unknown text maps to "capability unavailable" with the raw text attached.
7. **IDs:** use `uniqueId` from `inspect_instance` within a session, keep path plus class as a fallback, and flag multiple matches as ambiguous. Persistent IDs across reloads wait for the 0.6 fixture test.
8. **First tests in 1.3, before building more:** a Windows smoke run (connect, read, write, readback); proof that the check-then-write Luau chunk can't interleave with a human edit; the cost of one undo waypoint per call; offline behaviour; and the player-input tools in a playtest on the fixture.

Note (2026-12-13, PR #10): the 0.6 fixture test that rule 7 waits for has run ([PR #9](https://github.com/rbrusilovski/BetterStudio/pull/9)). `uniqueId` survived closing and reopening a place file, but copies of a file share ids, so an id names an instance only within one place. Not tested: places saved to Roblox, Team Create and a full Studio restart. Results: [the 0.2 survey's 0.6 section](../survey/0.2-studio-bridge-spike.md#results-on-the-06-fixture-windows-2026-12-13); evidence in [`spikes/studio-bridge/evidence/fixture-0.6-windows/`](https://github.com/rbrusilovski/BetterStudio/tree/f0281a1b84b3cf6f9cc0ce7c7d86dcc7dbf09645/spikes/studio-bridge/evidence/fixture-0.6-windows) at commit `f0281a1` (not at `bbb6a23`). R06 above and the known limits below predate this note. The rules are unchanged.

## Options considered

- **A. Built-in MCP only (agents talk to Studio's server directly).** Least work, and it is the route 0.2 proved. Rejected because the raw server fails must-have rows the adapter can fix: no revisions (R04, R05), no structured or partial-failure errors (R08, R09), no scopes (R21: any client can save, upload or open other places), no request envelope (R24), and a tool set that changes without notice (R07). It also breaks R14: CLI and MCP would not share BetterStudio's typed operations.
- **B. Custom plugin bridge only.** We would own the protocol, so revisions, errors and scopes come naturally. Rejected because none of it has been tested, it costs several weeks of design work before reaching what the built-in server does today (Phase 4.3 estimate), and it has no documented route for three must-haves the built-in server documents or already does: player input (R16), edit-mode pixel capture (R17) and asset insert (R19). It also adds a plugin install, an HTTP permission prompt and update handling per machine (R26), and Roblox has moved its own investment away from this design.
- **C. Built-in MCP behind a BetterStudio adapter, plugin only for proven gaps.** Chosen. Keeps Roblox's maintained native reach, puts BetterStudio's contract (revisions, errors, scopes, envelope) in code we own, and keeps the plugin route available without building it speculatively.
- **D. Fork the archived standalone Rust server** (`Roblox/studio-rust-mcp-server`, MIT, archived, last push 2026-04-03). Rejected. It is a plugin bridge (option B) with only six tools (`run_code`, `insert_model`, `get_console_output`, `start_stop_play`, `run_script_in_play_mode`, `get_studio_mode`), no tree reads, revisions or IDs, and no upstream maintenance. Its long-poll pattern and installer are worth reusing as a reference if option B is ever needed; forking it gives little else.

## Consequences

- **Easier:** Phase 1 starts from a route already proven end to end on macOS (0.2). No plugin to install, sign, distribute or update. Roblox maintains the native side, including input and capture tools we could not build.
- **Harder:** BetterStudio depends on a closed server whose tool texts and schemas change without a version. The adapter needs contract tests run at every connect and on every Studio release, and a fast path to disable broken operations. Most of BetterStudio's safety contract (revisions, partial-failure reporting, conflict detection) is Luau we write and send through `execute_luau`; it is design until 1.3 tests it.
- **Known limits to report as limitations (§23):** human edits are seen only when the adapter re-reads a target (at write time), not as they happen; `uniqueId` persistence across reloads is unproven; every adapter call adds an undo step in Studio; "server off", "Studio closed" and "Studio restarting" can't be told apart.
- **Data sharing:** BetterStudio's onboarding (§13.2) must say that Studio shares place content with the user's model provider when a client connects, and that MCP clients can reach any place the user can open.
- **Roadmap effects:** 1.3 implements the rules above. 1.6 (script sync) and 1.10 (several agents) build on the adapter's queue and baselines. 3.5 and 4.1–4.3 reuse its playtest, console and capture operations.

## Consequences for 0.4 (stack)

What the stack Tay picks must support, because of this decision:

1. **A maintained MCP client library with stdio transport** in the core service's language: it must spawn a child process, run `initialize`, `tools/list` and `tools/call`, and handle text and image content. 0.2 used the official TypeScript SDK (`@modelcontextprotocol/sdk` 1.32.2, MIT) and it worked. If the core is Rust as spec §10 suggests, the obvious candidate is the official Rust SDK (`rmcp`, which Roblox's archived server used for its server side); whether its client side does what 0.2 needed was **not checked or tested** here, so 0.4 should include a 30-minute check that it can reproduce 0.2's `preflight.mjs` (connect, list tools, list studios).
2. **Child-process supervision on Windows and macOS:** start `StudioMCP` (via `cmd.exe /c …\mcp.bat` on Windows), restart it if it exits, cap each call with a timeout, and keep one long-lived connection.
3. **An MCP server library too**, since BetterStudio exposes its own typed operations over MCP (R14). Ideally the same SDK provides both client and server.
4. **Embedded Luau templates as data:** the write path ships versioned `.luau` files inside the service, fills in parameters safely (no string-built code from agent input), and parses the JSON they return.
5. **A contract-test harness** that runs against a live Studio (the 0.6 fixture): tool-list and schema snapshot diff, error-text fixtures for cases A–G, and the round trip. It must run on demand after a Studio update, not only in CI, because CI has no Studio.
6. **JSON-schema tooling** for the checked-in snapshot of Roblox's tool schemas and for BetterStudio's own request envelope (§13.3), from one source of truth (§26).
7. **No dependency on a plugin toolchain yet.** Rojo or similar is needed only for script sync (1.6), not for the bridge. If a plugin is later approved for a proven gap, the stack will then need a way to build an `.rbxm` (for example Rojo; record its license when it is added); don't add it now.

## What would make us revisit

Re-open this decision (write a superseding record) if any of these happen:

- **Roblox changes the built-in server's terms, access or tools** in a way that removes something the adapter relies on (`execute_luau`, `inspect_instance`, `search_game_tree`, `start_stop_play`, or the `studio_id` model), or restricts third-party clients.
- **Roblox adds what the adapter emulates:** a property-write tool, revisions or compare-and-set, error codes, or per-client scopes. Then the adapter should use them and drop its Luau workaround.
- **Roblox open-sources the built-in server or publishes a versioned tool contract.** No such plan was stated as of 2026-12-11.
- **Testing in 1.3 shows the Luau write template can't meet R04 or R09** (check-then-write is not atomic, or the undo history makes it unusable). Then run the Phase 4.4 plugin probe with Rik's approval and consider a plugin for revisions only.
- **Windows testing fails** or behaves materially differently from macOS (R23 is a must).
- **The built-in server needs an internet connection** for the operations BetterStudio uses offline (R22).
- **Tool churn becomes unmanageable:** for example, contract checks disable a core operation more than once per Studio release cycle.
- **F.1 completes** and opens a supported native route that changes the trade-off.
