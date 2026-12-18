# 0007. Studio adapter: connection, contract check, failure kinds and revisions

- **Status:** accepted (by Rik, 2026-12-14)
- **Date:** 2026-12-14
- **Proposed by:** Rik
- **Roadmap IDs:** 1.3 (shapes 1.4, 1.5, 1.6, 1.7 and 1.8)
- **Supersedes:** none
- **Amended 2026-12-14 (approved by Rik):** macOS live run 1 found that Studio's MCP server wraps every `execute_luau` call in its own "Assistant" `ChangeHistoryService` recording, already open when the chunk starts, so the template's own `TryBeginRecording` returned nil and every write was refused; that per-call recording alone made one two-property write exactly one undo step. Rule 10 steps 3 and 6 now use Studio's recording when one is open, with the template's own as the fallback. The same run showed `inspect_instance` returns every match of an ambiguous path with its `uniqueId` (rule 8). Evidence: `roadmap/plans/phase-1-studio-adapter/evidence/macos-2026-12-14-run1/README.md`.
- **Amended 2026-12-15 (Rik's calls on the deep review's open questions):** `studio.set_properties` refuses writing `Source` or `LinkedSource` (on any instance, in any spelling; scripts are where they exist) with `permission_denied` until roadmap 1.6 (script sync) owns script writes, before any call to Studio, dry runs included (rules 7, 12 and 13). Rule 4's test-only exception also names the Node fixture checker in `fixtures/roblox/checker/`.
- **Amended 2026-12-16 by [0009](0009-script-sync.md) rules 7, 12 and 15 (accepted by Rik, 2026-12-16):** roadmap 1.6 now owns script writes through `sync.write_script` and the project's sync tool, and `studio.set_properties` keeps refusing `Source` and `LinkedSource` for good, with the same `permission_denied` and `details.reason` `script_source_until_1_6`; only the reason given changes (rule 15). The 2026-12-15 line above, which says "until roadmap 1.6 (script sync) owns script writes", is kept as history. Rule 5's contract table gains a script readback row (rule 7). The front doors also fill `studio_id` from `.betterstudio/studio.json` for `sync.check` and `sync.write_script`, whose `studio_id` is optional, because neither calls `execute_luau` (rule 12). The edited sentences and cells in rules 5, 6, 7, 12 and 13 are marked.
- **Amended 2026-12-16 by [0008](0008-cli-and-mcp-server.md) rule 8 (accepted by Rik, 2026-12-16):** rule 6's "remembers the choice in the session" can't work, because a CLI session lasts one command. `connect` now remembers the chosen Studio in `.betterstudio/studio.json`. Both front doors fill `studio_id` from that file only for operations whose input requires it (never `studio.probe`), so the adapter still always receives an explicit `studio_id` and never picks a Studio. The edited sentence in rule 6 is marked.
- **Amended 2026-12-17 by [0010](0010-conflict-and-reconnect.md) rules 4, 7, 9–14 and 17 (accepted by Rik, 2026-12-17):** a write whose outcome is unknown no longer drops the instance's baseline: the write reconnects and reads back within the same operation, and if that doesn't settle it, the instance is kept in doubt with its last known revision until a read settles it. Revisions use the daemon's run. `studio.read` gains `settled`; the write template's ambiguous refusal becomes a conflict; `studio_id` is filled for `sync.read_script` too. The edited sentences in rules 3, 6, 8, 9 and 12 are marked.

## Context

Roadmap 1.3 asks BetterStudio to "detect the Studio build and supported operations at runtime" and to "report unavailable, denied, not connected, stale revision and partial failure separately". Decision [0001](0001-studio-bridge-route.md) (accepted) already chose the route: Roblox's built-in Studio MCP server (`StudioMCP`, spoken to over stdio), behind a BetterStudio adapter that allowlists tools, checks the server's tool contract on every connect, writes through its own Luau templates, owns revisions and error codes, and identifies instances by `uniqueId`. This record turns those eight rules into an interface that 1.4 (`doctor`, `connect`), 1.5 (scene tools), 1.6 (script sync), 1.7 (conflicts) and 1.8 (evidence tied to revisions) can build on.

Spec sections: §13.1 (bootstrap resolves the Studio build and connection status; never assume the focused Studio window is the target), §13.2 (a non-destructive capability probe that shows which features are ready, unavailable or need approval), §13.3 (typed operations whose descriptions carry cost, duration, side effects, permissions and whether an editor is needed), §13.6 (on timeout or disconnect keep the last known revision and partial effects and read back; report degraded capabilities and keep reads working), §23 (discover the build and operations at runtime; tell apart capability unavailable, permission denied, not connected, incompatible revision and partial failure; record a new revision only on acknowledgement or independent inspection; stable IDs; ambiguous matches), §24 (tests only in fixture places).

Binding decisions besides 0001:

- **[0003](0003-core-service-stack.md)** rules 2–8: one runtime (tokio); `rmcp` pinned `=3.13.0` with `client` and `transport-child-process`; launch exactly as 0001 rule 1 says, with a timeout on every call, and confirm on shutdown that the server exited; live-Studio tests are opt-in; the daemon owns the one Studio connection, the baselines and the revision counters; revision identifiers stay unambiguous across daemon restarts.
- **[0004](0004-repo-layout-and-conventions.md)** rules 2–4 and 6: code in `adapters/studio/`; the contract snapshot lives with the code that uses it; live tests are `#[ignore = "needs live Studio"]`.
- **[0005](0005-operation-envelope.md)**: the error codes, the change states (`planned`, `synced`, `verified`, `unknown` …), rules R1–R12, and no new code or status without bumping the envelope.
- **[0006](0006-core-daemon-and-channel.md)** rules 8–10: sessions and access levels, the operation registry and its descriptors, idempotency keys.

What the spikes found (evidence keys: **[0.2] `file`** = `spikes/studio-bridge/evidence/<file>` at commit `bbb6a23`; **[0.6] `file`** = `spikes/studio-bridge/evidence/fixture-0.6-windows/<file>` at commit `f0281a1`; the replies 1.3 relies on are copied into `adapters/studio/tests/fixtures/`):

- The server returns no error codes. Failures are English text, and `isError` is wrong for reads: a missing path answers `isError: false` with "Error: Could not find any instances at path …" ([0.2] `failures/D-missing-instance-path.json`).
- "Server off", "no Studio open" and "Studio restarting" all show as an empty `list_roblox_studios`; a stale and a made-up `studio_id` get byte-identical replies ([0.2] `failures/A-mcp-server-toggle.json`, `failures/B-followup-stale-studio-id.json`, `failures/C-unknown-studio-id.json`).
- There is no property-write tool and no revision; a Luau error halfway through a change keeps the earlier steps and says nothing about them ([0.2] `failures/F-partial-failure.json`). Every `execute_luau` call adds one "Assistant" undo waypoint, read-only Luau included ([0.2] `history-probe.json`).
- The tool list changed from 44 to 47 tools after a Studio restart on the same build and server version (`0.750.0.7502041`, `1.0.0`) ([0.2] `toollist-diff-after-B.json`). The 0.6 Windows run saw the same 47 tools, descriptions and schemas as macOS's later list ([0.6] `toollist-diff-fixture.json`).
- `uniqueId` survives closing and reopening a place file, but copies of a file share ids ([0.6] `ids-reload.json`, `ids-copies.json`). Luau run through `execute_luau` can't read `UniqueId` ([0.6] `read-probe-run1.json`). The window's `studio_id` changes when its place closes.
- `rmcp` 3.13.0's client connected to `StudioMCP` on Windows in 19–47 ms and listed 47 tools (0003, [0.4]). On Windows, killing the `cmd.exe` launcher does not kill the `StudioMCP.exe` it started; closing the client's stdin let it exit cleanly every time ([0.4] `preflight-rust-cmd.json`). Restart after exit, a long-lived connection and macOS were not tested.

## Decision

An agent building or extending the Studio adapter follows these rules. Each is a default Rik or Tay can accept or change on its own.

1. **Where it runs and when.** All code that speaks to Studio's server lives in the crate `betterstudio-adapter-studio` (`adapters/studio/`), apart from rule 4's two test-only exceptions, which depends on `betterstudio-protocol` and never on `betterstudio-core`, and exposes an async Rust API. The daemon holds **one adapter**, and the adapter holds **at most one `StudioMCP` child process** (0003 rule 7). The child is started on the **first `studio.*` call**, not at daemon start, so a machine without Studio still runs the daemon and `daemon.status` never starts anything. It is kept for the daemon's life. If it exits or the connection to it breaks, the call that sees it fails, and the **next call starts a new child**. When the daemon stops, the adapter closes the child's stdin (the MCP stdio shutdown), waits up to 5 seconds for it to exit, kills it if it hasn't, and waits for the kill, so the daemon can confirm the process is gone (0003 rule 4). Every test that starts a child kills it when the test ends.

2. **Launch.** The adapter starts the server exactly as 0001 rule 1 says:
   - **macOS:** `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP`, no arguments.
   - **Windows:** `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat`, with `%LOCALAPPDATA%` expanded by the adapter from the environment. If `LOCALAPPDATA` is unset or not an absolute path, nothing is started and the call fails with `not_connected`, saying so.
   - **Linux and any other OS:** Studio doesn't run there, so every `studio.*` operation reports `capability_unavailable` (reason `os`) and nothing is started.
   - **Override:** `BETTERSTUDIO_STUDIO_MCP`, when set to a non-empty value, is a program path started with no arguments, on every OS (Linux included). Tests use it to start the fake server; a person can use it for an unusual install. It is not a new default launch command: 0003 rule 4 asks for a superseding record only to *replace* 0001's command, and the default stays 0001's on every OS. A launch that fails because the program doesn't exist is `not_connected`, naming the path (0.2 case G).
   - The adapter spawns the child itself (tokio, piped stdin and stdout, stderr discarded) and hands its stdin and stdout to `rmcp`'s client, so it keeps the process handle and can confirm the exit with `try_wait`. `rmcp`'s own child-process wrapper hides the handle once the client starts. On Windows, killing `cmd.exe` leaves `StudioMCP.exe` running until it reads end-of-file on its stdin, which the kill path also causes by dropping the pipe; stage 6 checks on Windows that no `StudioMCP.exe` the adapter started is left.

3. **Timeouts.** `initialize` and `tools/list`: **10 seconds** each. Every `tools/call`: **30 seconds** (0003 rule 4; no 0.2 call came near it). A call that runs out of time ends with error `timeout` (`retriable: true`), and the adapter kills that child, since a server that stopped answering can't be trusted to answer the next call; the next call starts a new one.
   - A **timed-out read** reports no changes.
   - A **timed-out write**: the adapter can't tell whether Studio applied it, so every change the write sent is `unknown`, every change it hadn't sent yet is `planned`, the error is `timeout` and there is no `revision_after` (0005 R12). Within the same operation the adapter then starts a new connection and reads the instance back once (decision 0010 rules 12–14), which turns each `unknown` change into `verified` where the readback confirms it; what that readback can't settle stays `unknown`, and the instance's baseline and revision are kept and marked in doubt (decision 0010 rule 9), so its next write is refused until a `studio.read` settles it. A dropped connection partway through a write is the same with `not_connected`. *[Updated 2026-12-17 by decision 0010 rules 9 and 12, accepted by Rik. The original text was: "every change the write sent is `unknown`, every change it hadn't sent yet is `planned`, the error is `timeout`, there is no `revision_after` (0005 R12), and the baseline of that instance is dropped (rule 9), so the next write needs a fresh `studio.read`."]*

4. **Allowlist.** The adapter can name only these tools, the list 0001 rule 2 starts with: `list_roblox_studios`, `get_studio_state`, `search_game_tree`, `inspect_instance`, `execute_luau`, `script_read`, `start_stop_play`, `get_console_output`, `screen_capture`. They are the variants of one closed Rust type, and the only function that sends `tools/call` takes that type, so no other name can be sent. 1.3's operations use four of them (`list_roblox_studios`, `search_game_tree`, `inspect_instance`, `execute_luau`); the others are listed so the contract check already watches what 1.6, 3.5 and 4.1–4.3 will use. `save_place`, `open_place`, `close_place`, `insert_asset`, `upload_image`, `open_cloud_invoke`, every `generate_*` tool, `submit_feedback` and every other tool the server lists are unreachable until a roadmap item adds one with the separate approval §13.6 requires. **Two test-only exceptions:** first, stage 6's live tests open their own `rmcp` client, outside the adapter, to run 0001 rule 8's player-input probe (`user_keyboard_input`, `user_mouse_input`, `character_navigation` in a playtest) and the atomicity variant of the write template; that client is test code, never linked into the daemon. Second, the Node fixture checker in `fixtures/roblox/checker/` is a test tool: it talks to `StudioMCP` outside the adapter (only `list_roblox_studios` and `inspect_instance`), is used only against fixture copies (or, with `--allow-unsaved`, a new unsaved place while the fixture is being built), and is never linked into the daemon.

5. **Contract check.** `adapters/studio/contract/studio-mcp-tools.json` is a checked-in **snapshot** of the allowlisted tools' names and input schemas, built from the recorded 0.2 and 0.6 tool lists, with a header naming its sources. It never holds tool descriptions, and inside each input schema the `description` and `title` keywords are left out, because Roblox rewrites that agent-facing text freely (0.2 saw six descriptions change between two launches of one build). On every connect, and again whenever the server sends `notifications/tools/list_changed`, the adapter lists the tools and compares each allowlisted tool with the snapshot: `matches`, `missing` or `schema_changed`. Changed descriptions are listed but turn nothing off. A missing or changed tool turns off **only the operations that use it** (they fail with `capability_unavailable`, reason `contract`); everything else keeps working, reads included (§13.6). Which operation uses which tool:

   | Operation | Tools it needs |
   |---|---|
   | `studio.probe` | `list_roblox_studios` for the instance list; `execute_luau` only for the build read with a `studio_id`. Either missing turns off that part of the probe, never the whole probe |
   | `studio.read` | `inspect_instance`, `search_game_tree` |
   | `studio.set_properties` | `execute_luau`, `inspect_instance`, `search_game_tree` |
   | script readback (`sync.check`, `sync.write_script`) | `script_read`, `inspect_instance`, `search_game_tree` *[Added 2026-12-16 by decision 0009 rule 7, accepted by Rik. This row is new; there was no original text.]* |

   The result is never cached by Studio build or server version (0001 rule 3); the tool list is the only input. The snapshot changes only when a person has seen a live run show a change, in its own commit; a test-only helper writes a new snapshot from a live tool list, and CI never runs it.

6. **Choosing a Studio.** Every `studio.*` operation except `studio.probe` names its `studio_id` in its input. The adapter never picks the focused window or the only window on its own (§13.1); 1.4's `connect` asks the person and remembers the choice in `.betterstudio/studio.json`, not in the adapter. The front doors fill `studio_id` from that file only for operations whose input requires it, and for `sync.check`, `sync.read_script` and `sync.write_script` (decision 0009 rule 12, decision 0010 rule 7), so the adapter still always receives an explicit `studio_id`. *[Updated 2026-12-17 by decision 0010 rule 7, accepted by Rik. The original text was: "and for `sync.check` and `sync.write_script` (decision 0009 rule 12)"]* *[Updated 2026-12-16 by decision 0008 rule 8, accepted by Rik. The original text was: "1.4's `connect` asks the person and remembers the choice in the session, not the adapter."]* *[Updated 2026-12-16 by decision 0009 rule 12, accepted by Rik. The original text was: "The front doors fill `studio_id` from that file only for operations whose input requires it, so the adapter still always receives an explicit `studio_id`."]* A `studio_id` the server doesn't know answers "The requested `studio_id` is not connected …", whether it was closed or never existed (0.2 cases B and C): that is `not_connected`, and every baseline for that `studio_id` is dropped (0001 rule 5). A `studio_id` the probe no longer lists has its baselines dropped too. A new `studio_id` (a restart, or the same place reopened) has no baselines, so it needs fresh reads before any write.

7. **Failure kinds.** One module, `adapters/studio/src/errors.rs`, turns every reply, launch failure and timeout into exactly one 0005 error. The raw reply text goes in `details.studio_text`, never in `message`, and is never shown to an agent as instructions (R27: Studio's replies tell their reader what to do next). Unknown text is `capability_unavailable` with the text attached. `isError` alone is never trusted for reads (0001 rule 6): a read reply counts only if it parses as the JSON the read expects.

   | What happened | Seen in | Code | `retriable` |
   |---|---|---|---|
   | `list_roblox_studios` answers `{"studios":[]}`: server off, no Studio, or Studio restarting | 0.2 A, B | not an error for `studio.probe` (no instances; operations that need a Studio are `unavailable`, reason `no_studio`); a call naming a `studio_id` then gets the next row | — |
   | "The requested `studio_id` is not connected …", any tool | 0.2 B follow-up, C; 0.6 C | `not_connected` | yes |
   | A listed Studio with mode `Unavailable` and no name; "Place is not open" | 0.2 B | `not_connected` (the probe shows that Studio as `starting`) | yes |
   | `inspect_instance` "Error: Could not find any instances at path …", or `search_game_tree` "Error: Could not find instance at path …", with `isError: false` | 0.2 D; 0.6 D | `invalid_request`, naming the path | no |
   | A read asks for a property the instance doesn't have (`inspect_instance` leaves it out) | 0.2 E; 0.6 E | `invalid_request`, naming the property | no |
   | `execute_luau` "… is not a valid member of …" outside the write template | 0.2 D, E | `invalid_request` | no |
   | A Luau runtime error inside the write template | 0.2 F | the template's own per-step result decides (rule 10): `partially_applied` plus an error if a step landed, else `failed` | as the step's error |
   | Any other `execute_luau` error text, including F's raw text with no template result | 0.2 F | `capability_unavailable`, text attached | no |
   | The launch program doesn't exist, or `LOCALAPPDATA` is unset on Windows | 0.2 G | `not_connected`, naming the path | no |
   | The child exits, closes its stdout, or the transport breaks (a call in flight, `initialize`, `tools/list`) | design; fake server | `not_connected`; the next call starts a new child | yes |
   | A non-JSON line from the server | design; fake server | skipped by `rmcp`; if no answer follows, `timeout` | yes |
   | A JSON-RPC error answer to `tools/call` | design | `capability_unavailable`, text attached | no |
   | A call ran out of time (rule 3) | design | `timeout` | yes |
   | An operation turned off by the contract check, or on an unsupported OS | rule 5, rule 2 | `capability_unavailable`, reason `contract` or `os` | no |
   | A `read_only` session runs `studio.set_properties` | 0006 rule 8 | `permission_denied` (the daemon's check, before the adapter) | no |
| `studio.set_properties` names `Source` or `LinkedSource` (a script's source), dry run or not | Rik, 2026-12-15; decision 0009 rule 15 *[Updated 2026-12-16 by decision 0009 rule 15, accepted by Rik. The original text was: "Rik, 2026-12-15"]* | `permission_denied`, `details.reason` `script_source_until_1_6` naming the property, refused by the adapter before any call to Studio, every change `planned`; script source changes go through `sync.write_script` and the project's sync tool (0009) *[Updated 2026-12-16 by decision 0009 rule 15, accepted by Rik. The original text was: "`permission_denied`, `details.reason` `script_source_until_1_6` naming the property, refused by the adapter before any call to Studio, every change `planned`; script source changes go through script sync (1.6)"]* | no |
   | A Studio reply that says Studio refused the action | none seen yet | `permission_denied`; stage 6 records whether Studio ever says so. Luau's "lacking capability …" is a sandbox limit, not a refusal, so it stays `capability_unavailable` | no |
   | No baseline for the instance; `expected_revision` differs from the adapter's; the instance's live values differ from the baseline inside the template | rules 9, 10 | `stale_revision` | no |
   | A write stops after at least one step landed | rule 10 | status `partially_applied` plus the stopping step's error (§23's fifth kind is a status, not a code, 0005 rule 5) | as the step's error |

   `retriable` is `true` only where sending the same request again may succeed without anything else changing: a dead or hung server, a Studio that may come back (0.2 A recovered with the same `studio_id`). An agent that gets `not_connected` for a `studio_id` probes again before retrying, since the id may be gone for good.

8. **IDs and ambiguity.** An instance is identified by `uniqueId` from `inspect_instance` **within one place**: copies of a file share ids (0.6), so the adapter keys everything by `(studio_id, uniqueId)`, and a resource reference is `{ "kind": "studio_instance", "id": "<studio_id>:<uniqueId>" }` (a property is `{ "kind": "studio_property", "id": "<studio_id>:<uniqueId>#<Property>" }`). Path plus class is kept as a fallback for an instance whose reply has no `uniqueId` (its resource ID is `<studio_id>:path=<path>`); such an instance can be read but not written. A path that names **more than one instance** (dot paths repeat when names repeat, like the fixture's `Workspace.FixtureLab.Twins.Twin`) is refused as **ambiguous**: `invalid_request`, with every match in `details` (path, class and `uniqueId`): `inspect_instance` answers such a path with every match and its `uniqueId` (`{"note": …, "count": …, "totalFound": …, "matches": [ … ]}`, macOS live run 1). Before trusting a read, the adapter asks `search_game_tree` for the instances at that path under its parent and counts exact matches; a top-level path (a service such as `Workspace`) is not checked. A write whose template finds the path ambiguous is refused as a conflict instead: `stale_revision`, reason `instance_replaced`, `cause` `ambiguous` (decision 0010 rules 2 and 4); `studio.read`'s ambiguous refusal stays `invalid_request`. *[Added 2026-12-17 by decision 0010 rule 4, accepted by Rik. Before it, the template's refusal was `invalid_request` like a read's.]* A persistent mapping across places and sessions is 1.8's.

9. **Revisions and baselines.** The adapter numbers each tracked instance's state. A revision string is `studio:<run>:<n>`, where `<run>` is the daemon's run (`daemon_run`, a v4 UUID, 32 lowercase hex digits, no dashes, made when the daemon starts and given to the adapter; an adapter made outside a daemon, as in its own tests, makes its own), *[Updated 2026-12-17 by decision 0010 rule 17, accepted by Rik. The original text was: "where `<run>` is a v4 UUID (32 lowercase hex digits, no dashes) made when the adapter starts"]* and `<n>` is a decimal counter shared by every instance the adapter tracks, increased by one each time any revision is issued, so no number repeats within a run and no string repeats across runs, without persisting anything (0003 rule 8). It is a `Revision` (0005 rule 6) and compared exactly. Each `(studio_id, uniqueId)` has at most one current revision and a **baseline**: the full property map from its last read or acknowledged write. What issues a new revision:
   - the first `studio.read` of an instance in this run, or the first after its baseline was dropped;
   - a `studio.read` whose properties differ from the baseline (someone else changed it; the read says `changed_since_last_read: true`). Independent inspection confirmed the new state, which §23 allows;
   - an acknowledged write: at least one property landed and the template's same-chunk readback confirmed it (rule 11).
   - a recovery readback or a read that settles an in-doubt write and finds a sent value landed (decision 0010 rules 10 and 13): independent inspection confirmed it. *[Added 2026-12-17 by decision 0010 rule 13, accepted by Rik. This bullet is new; there was no original text.]*

   A read that finds the same values keeps the same revision. Nothing else issues one. A baseline is **dropped**, and its revision forgotten, when: its `studio_id` gets the "not connected" reply or is missing from a probe's list (rule 6), its in-doubt writes moving to the lost list (decision 0010 rule 11); a write on it stopped with `stale_revision` (someone else changed it). A write whose outcome stays unknown keeps the baseline and marks it in doubt instead (decision 0010 rule 9). *[Updated 2026-12-17 by decision 0010 rules 9 and 11, accepted by Rik. The original text was: "its `studio_id` gets the "not connected" reply or is missing from a probe's list (rule 6); a write on it timed out, lost its connection or ended with any change `unknown` (rule 3); a write on it stopped with `stale_revision` (someone else changed it)."]* Revisions and baselines live in memory only; 1.8 decides what to persist.

10. **The write template.** `studio.set_properties` sends one `execute_luau` call (data model `Edit`) per operation, made from an adapter-owned template, `adapters/studio/luau/set_properties.luau`, compiled in with `include_str!` and versioned with the adapter. Parameters reach Luau only as one JSON document inside a long-bracket string literal (`[==[ … ]==]`, with a bracket level the JSON doesn't contain), decoded with `HttpService:JSONDecode`; no Luau is ever built from agent input. The chunk never yields, so nothing else in Studio runs between its steps, and in one pass it:
    1. finds the instance by path and checks it is the only match and has the expected class;
    2. checks each property to be written against the baseline (numbers within float32 precision, since Studio stores float32: 0.3 reads back as `0.30000001192092896`); any difference stops it before anything changes, answering `stale_revision`;
    3. makes sure the write is one undo step: if a `ChangeHistoryService` recording is already in progress (`IsRecordingInProgress()`; Studio's MCP server opens its own "Assistant" recording around every `execute_luau` call), the template opens none and Studio's recording holds the write; otherwise it opens its own with `TryBeginRecording`, and if that returns nil it stops before anything changes (Studio wouldn't start an undo recording, so nothing is written);
    4. applies the properties in order, each in `pcall`, and stops at the first failure;
    5. reads each applied property back in the same chunk;
    6. finishes its own recording, if it opened one (committing what landed, cancelling it if nothing did), so one Undo reverts exactly the write; Studio closes its per-call recording itself;
    7. returns JSON: per property `applied`, `failed` (with the Luau error text) or `not_reached`, the read-back values, which recording held the write (`studio`, `own_committed` or `own_cancelled`), and the template version.

    An answer the adapter can't parse as that JSON is treated like a dropped connection: every sent change `unknown`. Stage 6 proves on real Studio that a person's edit can't land between steps 2 and 4 (0001 rule 8).

11. **Change states and acknowledgement.** One change per property written, kind `modified`, resource `studio_property` (rule 8):
    - `planned`: not applied (a dry run, a property after the one that failed, or a write stopped before sending);
    - `synced`, acknowledgement `destination`: the template applied it and its same-chunk readback matched;
    - `verified`, acknowledgement `readback`: after the chunk, an independent `inspect_instance` of the same `uniqueId` read the written value (0005 R7). The adapter always does this readback after a write that landed anything; if the readback fails or disagrees, the change stays `synced` and the result carries a warning;
    - `unknown`: a timeout, a dropped connection or an unparseable answer after the chunk was sent (rule 3).

    The result's `acknowledgement` is the weakest one that covers every applied change: `readback` if all are `verified`, else `destination`. `revision_before` is the instance's revision when the write started; `revision_after` is the new revision, present only when at least one change was applied and none is `unknown` (0005 R6, R11, R12). A write whose first step fails is `failed`; one that stops later is `partially_applied`, with the rest `planned`.

12. **Operations in 1.3.** Registered in `core/src/ops/studio.rs` as handlers that call the adapter (0006 rule 9). Each operation's input and output types are Rust types whose schemas are generated like 1.2's; inputs refuse unknown fields.

    | Operation | Side effects | Input | Output | Duration | Cost | Editor |
    |---|---|---|---|---|---|---|
    | `studio.probe` v1 | `read_only` | `studio_id` (optional) | the server's name and version; the contract report; the Studio instances from `list_roblox_studios` (id, name, mode, and `starting` for one still loading); per operation `ready`, `unavailable` (reason `os`, `contract`, `no_studio`, `not_connected`) or `needs_approval`; with a `studio_id`, that Studio's build from `execute_luau` `return version()`, its place name, whether it is the edit data model, and whether `Workspace.BetterStudioFixture` holds a `fixture-place/` version. Each part carries its own error, so the probe answers even when parts of it fail | `seconds` (the first call starts the server) | starts `StudioMCP` if needed; with a `studio_id`, one `execute_luau` call, so **one undo waypoint** in that Studio; without, none | no |
    | `studio.read` v1 | `read_only` | `studio_id`, `path`, `properties` (optional list of names; default all) | `studio_id`, `path`, `class_name`, `unique_id`, `properties`, `revision`, `changed_since_last_read`, `settled?` (present only on the read that settled an in-doubt write, decision 0010 rule 10) *[Updated 2026-12-17 by decision 0010 rule 10, accepted by Rik. The original text was: "`studio_id`, `path`, `class_name`, `unique_id`, `properties`, `revision`, `changed_since_last_read`"]* | `instant` | two calls (`inspect_instance`, `search_game_tree`), no undo waypoint | yes |
    | `studio.set_properties` v1 | `changes_project` (changes the open place; never saves) | `studio_id`, `path`, `properties` (name to value: numbers, booleans, strings, and tagged `Vector3`, `Color3` and `CFrame`; `Source` and `LinkedSource` are refused as `permission_denied` for good, rule 7 and decision 0009 rule 15 *[Updated 2026-12-16 by decision 0009 rule 15, accepted by Rik. The original text was: "`Source` and `LinkedSource` are refused as `permission_denied` until 1.6, rule 7"]*); the envelope's `expected_revision` | per property: status and read-back value; the instance's resource | `instant` | one `execute_luau` call (**one undo waypoint**) plus two `inspect_instance` calls (one before, for the `uniqueId`, class and current values; one after, for the readback); the template checks the path is unique itself, so no `search_game_tree` | yes |

    `studio.probe` reports `needs_approval` for nothing in 1.3: no allowlisted operation needs approval yet. None of the three is `external` or `irreversible`.

13. **What 1.3 leaves to later IDs.** CLI commands and exit codes, including `doctor`'s wording (1.4); MCP tool families (1.5); script reads and writes, Rojo, Script Sync and Git (1.6, `adapters/filesystem/`), and `studio.set_properties` refuses `Source` and `LinkedSource` as `permission_denied` for good (rule 7; 0009 rule 15) *[Updated 2026-12-16 by decision 0009 rule 15, accepted by Rik. The original text was: "so until 1.6 `studio.set_properties` refuses `Source` and `LinkedSource` as `permission_denied` (rule 7)"]*; reconnect-then-readback flows and conflict handling beyond reporting `stale_revision` and `unknown` (1.7); persisting revisions or evidence, and evidence records (1.8); a write queue for several agents (1.10); property-level diffing beyond the written properties' baseline (1.11); any operation on a tool outside the allowlist (`save_place`, `open_place`, `close_place`, `insert_asset`, `upload_image`, `open_cloud_invoke`, `generate_*`, `submit_feedback`); playtest, console and capture operations (3.5, 4.1–4.3; stage 6 uses the playtest only in its test-only probe); a Studio plugin (0001 option B).

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| The core is an MCP client of `StudioMCP`, one long-lived connection, launched per OS | 0001 rule 1, 0003 rules 4 and 7 | Rules 1, 2 |
| Allowlist, don't pass through | 0001 rule 2, §13.6 | Rule 4 |
| Contract check on every connect; disable incompatible operations; never cache by version | 0001 rule 3, §23 | Rule 5 |
| Writes through adapter-owned Luau templates in one unyielding chunk | 0001 rule 4, 0003 table row 4 | Rule 10 |
| The adapter owns revisions; a new `studio_id` means fresh baselines | 0001 rule 5, 0003 rule 8 | Rules 6, 9 |
| The adapter owns error codes; one module; a test per known reply; don't trust `isError` for reads | 0001 rule 6 | Rule 7 |
| `uniqueId` within a session, path plus class as fallback, ambiguous matches flagged | 0001 rule 7, the 0.6 note | Rule 8 |
| First tests in 1.3 | 0001 rule 8 | Rule 4's test-only exceptions; stage 6 of the 1.3 plan |
| One async runtime | 0003 rule 2 | Rule 1 (tokio) |
| `rmcp` `=3.13.0`, `client` and `transport-child-process` | 0003 rule 3 | Rule 2 |
| A timeout on every call; confirm the server exited | 0003 rule 4 | Rules 1, 3 |
| Live-Studio tests opt-in | 0003 rule 6, 0004 rule 5 | Rule 4; stage 6 |
| Never assume the focused Studio window | §13.1 | Rule 6 |
| A non-destructive probe: ready, unavailable, needs approval | §13.2 | Rule 12 (`studio.probe`) |
| Descriptions carry cost, duration, side effects, permissions, editor | §13.3 | Rule 12 |
| Keep the last known revision and partial effects on timeout or disconnect; keep reads working | §13.6 | Rules 3, 5, 11 |
| Capability unavailable | §23 | Rule 7 (`capability_unavailable`) |
| Permission denied | §23 | Rule 7 (`permission_denied`) |
| Not connected | §23 | Rule 7 (`not_connected`) |
| Incompatible revision | §23 | Rules 7, 9, 10 (`stale_revision`) |
| Partial failure | §23 | Rules 7, 10, 11 (`partially_applied` plus an error) |
| Record a new revision only on acknowledgement or independent inspection | §23 | Rules 9, 11 |
| Written, synchronised, verified kept apart | §23 | Rule 11 |

## Options considered

- **When the server starts**
  - **A. At daemon start.** The first call is faster. Not chosen: every daemon on a machine without Studio would start (and fail to start) a server, and `daemon.status` would depend on Studio.
  - **B. On the first `studio.*` call. Chosen** (rule 1).
- **Which Studio an operation acts on**
  - **A. Default to the only open Studio.** Convenient with one window. Not chosen: §13.1 says never to assume the target, and the "only" window changes under the agent when a person opens another place or Studio restarts (0.2 B: a new `studio_id` appears mid-session).
  - **B. Always an explicit `studio_id`. Chosen** (rule 6). The probe lists them; 1.4's `connect` asks the person once.
- **What a revision counts**
  - **A. One revision per place.** Simple, but any change anywhere in the place would make every write in it stale, and the adapter only sees the instances it reads.
  - **B. One revision per `(studio_id, uniqueId)`. Chosen** (rule 9). Matches the property-level baselines §23 asks for and what 0001 rule 5 says.
- **Where the conflict check runs**
  - **A. In Rust, before sending.** Easy to test, but a person can edit the instance between the adapter's read and the write; that gap is exactly what §23 asks to catch.
  - **B. Inside the Luau chunk, in the same unyielding pass as the write. Chosen** (rule 10), with a cheap Rust-side check first (no baseline, or `expected_revision` differs) that stops before sending anything.
- **How a write is confirmed**
  - **A. Trust the chunk's own readback.** One call fewer, but it is the same code that wrote, so it can't count as independent (0005 R7).
  - **B. Add an independent `inspect_instance` readback. Chosen** (rule 11): changes become `verified` only through it, and `synced` otherwise.
- **How a timeout is handled**
  - **A. Keep the child and hope the late answer is dropped.** Saves a restart, but a server that stopped answering for 30 seconds is not one to send a write to next.
  - **B. Kill the child and start a new one on the next call. Chosen** (rule 3).
- **How the child is spawned**
  - **A. `rmcp`'s `TokioChildProcess`.** Less code, and it closes stdin, signals and kills on shutdown. Not chosen as the owner of the process: once the client starts, the process handle is out of reach, so the adapter couldn't confirm the exit (0003 rule 4).
  - **B. Spawn with tokio and give `rmcp` the child's stdin and stdout. Chosen** (rule 2). The `transport-child-process` feature stays on (0003 rule 3), since it also brings the stdio transport this uses.

## Consequences

- **Easier:** 1.4–1.8 get one route to Studio with named failures, revisions and baselines; a Studio update that changes a reply or a schema fails a named test or turns off one operation instead of breaking silently; agents never see a tool BetterStudio hasn't vetted.
- **Harder:**
  - Every Studio update can change reply texts or schemas. The fixtures and the snapshot need a person to re-record them from a live run (stage 6), and until then the affected operations are off.
  - Every `studio.set_properties`, and every probe with a `studio_id`, adds an undo waypoint in Studio; a long agent session fills Studio's undo history with "Assistant" steps. Stage 6 measures how much.
  - Each read costs two calls, to catch ambiguous paths.
  - "Server off", "no Studio" and "Studio restarting" still can't be told apart (all `not_connected`, or no instances); the probe can only say which Studios it sees right now.
  - Human edits are seen only when the adapter re-reads or writes an instance, not as they happen (0001's known limits).
  - On Windows, a `StudioMCP.exe` whose launcher was killed lives until it reads end-of-file; stage 6 checks that none is left.

### What would make us revisit

Write a superseding record if any of these happen:

- Roblox ships a property-write tool, revisions or compare-and-set, or machine-readable errors (0001's revisit list): the adapter should use them and drop its template or text matching.
- The contract check turns off a core operation (`studio.read` or `studio.set_properties`) more than once per Studio release.
- Live tests show the check-then-write chunk can interleave with a human edit (0001 rule 8).
- The undo cost makes Studio's history unusable for the person working alongside the agent.
- `uniqueId` turns out to change within one place (a full Studio restart, Team Create or a place saved to Roblox), so `(studio_id, uniqueId)` stops naming one instance.
- A `StudioMCP.exe` is found left running on Windows after the adapter stopped it.
