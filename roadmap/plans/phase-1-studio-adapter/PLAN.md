# Plan: Studio adapter and capability probe (1.3)

- **Owner:** Rik
- **Roadmap IDs:** `1.3` Studio adapter and capability probe (Pivotal, Studio side)
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md)
- **Spec sections:** §13.1 (bootstrap resolves Studio build and connection status; never assume the focused Studio window is the target), §13.2 (non-destructive capability probe; show which features are ready, unavailable or need approval), §13.3 (typed operations; descriptions carry cost, duration class, side effects, permissions, whether an editor is needed), §13.6 (on timeout or disconnect keep the last known revision and partial effects, read back; report degraded capabilities, keep reads working; uploads and publishing need separate approval), §23 (discover the Studio build and supported operations at runtime; distinguish capability unavailable, permission denied, not connected, incompatible revision and partial failure; record a new revision only on acknowledgement; stable IDs, ambiguous matches), §24 (tests only in fixture places), §26 (`adapters/studio/`) of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0001](../../../docs/decisions/0001-studio-bridge-route.md) rules 1–8 (built-in Studio MCP behind an adapter: launch, allowlist, contract check on every connect, Luau write templates, adapter-owned revisions and error codes, `uniqueId`, first tests); [0003](../../../docs/decisions/0003-core-service-stack.md) rules 2–7 (tokio, `rmcp` pinned `=3.13.0`, launch with a timeout on every call and confirm the server exited, live-Studio tests opt-in, the daemon owns the one Studio connection); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rules 2, 3, 4 and 6; [0005](../../../docs/decisions/0005-operation-envelope.md) (error codes, change states, R1–R12; no new error code); [0006](../../../docs/decisions/0006-core-daemon-and-channel.md) rules 8–10 (sessions, permissions, registry, idempotency)
- **Created:** 2026-12-14
- **How it runs:** a boss Claude Code session runs three worker subagents one after the other, reviews each against the checklist in [`boss/BOSS.md`](boss/BOSS.md), pushes, opens the PR, hands a person the live-Studio checklist for Stage 6, and then hands the PR to a separate review thread for the deep PR review. Stages 1–5 and 7 need no Studio and run in a cloud session against a fake Studio MCP server; Windows and macOS behaviour is proven by CI on the PR. Stage 6 needs a real Studio on macOS and on Windows.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0007 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | Connection to Studio's server, the fake server, the contract check and allowlist | Building or reviewing the connection |
| [`stages/stage3.md`](stages/stage3.md) | Error map, capability probe, reads with baselines and revisions | Building or reviewing probe and reads |
| [`stages/stage4.md`](stages/stage4.md) | Luau write templates and `studio.set_properties` | Building or reviewing writes |
| [`stages/stage5.md`](stages/stage5.md) | The adapter hosted in the daemon, schemas, the five failure kinds end to end | Building or reviewing the daemon side |
| [`stages/stage6.md`](stages/stage6.md) | Live Studio runs on macOS and Windows (0001 rule 8's first tests) | Preparing or running the live tests |
| [`stages/stage7.md`](stages/stage7.md) | Retire the 0.2 spike: move the fixture checker, repoint links, CI job | Building or reviewing the spike removal |
| [`stages/stage8.md`](stages/stage8.md) | PR, boss review, deep PR review, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.3-adapter.md`](boss/briefs/1.3-adapter.md) | Brief for `worker-1.3a` (stages 1–3) | Starting or debugging that worker |
| [`boss/briefs/1.3-writes-daemon.md`](boss/briefs/1.3-writes-daemon.md) | Brief for `worker-1.3b` (stages 4–5, and live-run fixes) | Starting or debugging that worker |
| [`boss/briefs/1.3-spike.md`](boss/briefs/1.3-spike.md) | Brief for `worker-1.3c` (stage 7) | Starting or debugging that worker |
| `evidence/` | Live-run output from Stage 6 (created by that stage) | Checking what Studio actually did |

## Goal

When this plan is done, one pull request is waiting for Tay's review. It gives Phase 1 the only route to Studio, hosted in the 1.2 daemon, that 1.4 (`doctor`, `connect`), 1.5 (scene tools), 1.6 (script sync), 1.7 (conflicts) and 1.8 (evidence tied to revisions) build on:

1. **Proposed decision 0007**, the record that turns 0001's rules into an interface: where the adapter runs and when it starts Studio's server, how a Studio is chosen (always by explicit `studio_id`), the contract snapshot and what a mismatch disables, the five §23 failure kinds as 0005 error codes, how the adapter forms revisions and keeps baselines, the write template's steps, the change states a write reports, and the first `studio.*` operations.
2. **A Studio connection in `betterstudio-adapter-studio`**: one long-lived `rmcp` client of `StudioMCP` over stdio, launched as 0001 rule 1 says, every call capped by a timeout, restarted after it exits, shut down with a check that the process is gone. Only allowlisted tools can be named in code (0001 rule 2).
3. **A capability probe**: at every connect the adapter compares Studio's tool list and input schemas with a checked-in snapshot and turns off each operation whose tool is missing or changed; `studio.probe` reports the server, the Studio instances, each one's build (`version()`), place and mode, and which operations are ready, unavailable or need approval (§13.2, §23).
4. **One error map**: every reply from Studio's server, every launch failure and every timeout maps to exactly one of capability unavailable, permission denied, not connected, stale revision or partial failure (or an input error), with a contract test per known reply text from 0.2 and 0.6.
5. **Reads and writes with revisions**: `studio.read` reads an instance and its properties by path, records a property baseline and an adapter revision per `(studio_id, uniqueId)`, and flags ambiguous paths; `studio.set_properties` writes properties of one instance through an adapter-owned Luau template that checks the baseline, applies each step inside one `ChangeHistoryService` recording, reads back and returns per-step status, so a conflict stops it with `stale_revision` and a mid-way failure is `partially_applied` with the remaining changes `planned`.
6. **Proof on real Studio** (Stage 6): a macOS and a Windows run on fixture copies of the smoke test, contract snapshot, error texts, check-then-write atomicity, undo cost, offline behaviour and the player-input probe (0001 rule 8).
7. **The 0.2 spike retired** (Stage 7): its fixture checker moved next to the fixture place, links to its evidence pinned to a commit, the fixture tests added to CI, then `spikes/studio-bridge/` deleted (0004 rule 2).

1.3 is "Available" in the sheet and sits on 1.1 and 1.2 (both Complete). 1.4, 1.5 and 1.6 sit on it; 1.7 also needs 1.6.

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik and Tay can read and accept or reject one page that says how BetterStudio talks to Studio, which failures it tells apart and how it knows a change landed | AUTONOMOUS (acceptance happens in stage 8) | 2 | none |
| [2](stages/stage2.md) | Code can start Studio's MCP server (or a stand-in), keep one connection, survive it dying, refuse any tool off the allowlist and say when the server's tools no longer match what BetterStudio was built against | AUTONOMOUS (Windows and macOS through CI) | 4 | 1 |
| [3](stages/stage3.md) | Code can ask what Studio can do right now, read an instance with a revision, and get one named failure kind for every reply Studio has been seen to give | AUTONOMOUS | 3 | 1, 2 |
| [4](stages/stage4.md) | Code can change an instance's properties and get back exactly which changes landed, a conflict when someone else changed them first, and `unknown` when it can't tell | AUTONOMOUS (the Luau itself is proven in stage 6) | 2 | 1–3 |
| [5](stages/stage5.md) | An agent connected to the daemon can run `studio.probe`, `studio.read` and `studio.set_properties`, and sees each of the five §23 failure kinds as a different result | AUTONOMOUS (Windows and macOS through CI) | 3 | 1–4 |
| [6](stages/stage6.md) | Rik and Tay have seen the adapter read, write, conflict and recover on a real Studio on macOS and on Windows, with the evidence saved | HUMAN-INTERRUPTED (6.2, 6.3) | 3 | 1–5 |
| [7](stages/stage7.md) | The fixture checker runs from its new home, CI checks the fixtures, and the 0.2 spike is gone without breaking a link | AUTONOMOUS (CI) | 2 | 6 |
| [8](stages/stage8.md) | Tay has one reviewed PR for 1.3, the sheet says it's waiting for review, and Rik has the review report | HUMAN-INTERRUPTED (8.4, 8.5) | 5 | 1–7 |

Eight stages, one more than this skill's usual ceiling: stage 6 is the only one that needs a person at Studio, and stage 7 is mechanical and must come after it (the live runs still use the checker's current commands until it moves), so neither folds into a neighbour.

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0007.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md, decisions 0001, 0003–0006
   │
   ├── worker-1.3a → stages 1–3 (design, connection + contract, probe + reads + error map), phases 1.1 → 3.3
   │        boss reviews (checklist items 1–11), at most two fix rounds
   │        boss posts 0007 to Rik in his decision format, keeps going (0007 stays proposed)
   │        boss pushes and opens the draft PR, so CI proves stage 2's Windows and macOS cases
   │
   ├── worker-1.3b → stages 4–5 (writes, hosted in the daemon), phases 4.1 → 5.3
   │        boss reviews, at most two fix rounds, pushes; CI proves 5.x on Windows and macOS
   │
   ├── Boss → stage 6: posts the live-run checklist to Rik (macOS) and for the Windows run;
   │        waits; reads the evidence; live failures go back to worker-1.3b (or 1.3a for
   │        connection and contract code), then the person re-runs the failing case
   │
   ├── worker-1.3c → stage 7 (move the checker, pin links, CI job, delete the 0.2 spike)
   │        boss reviews, pushes; CI's new fixtures job proves it
   │
   └── Boss → stage 8: finish the PR, ask the review thread for the deep PR review (standard),
            apply the fix list through the owning worker, sheet, handoff
```

Three workers: the adapter's connection and reads are one body of code in one crate (worker-1.3a); writes and the daemon wiring build on it and are where live failures will land (worker-1.3b); the spike removal is mechanical and touches no Rust (worker-1.3c). A fresh worker per step keeps each worker's context small.

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0007 | [x] | PASS, 4d5bb2f: 0007 status proposed, Proposed by Rik, 13 rules, questions table, options and revisit list; template headings match (boss re-checked). |
| 1.2 | Check the draft against the spec, 0001, 0003, 0005 and 0006 | [x] | PASS: 26/26 terms; no accepted decision or roadmap file changed (stage1.md Notes) |
| 2.1 | Adapter crate dependencies (mechanical) | [x] | PASS, 74875b9 (mechanical): rmcp =3.13.0 and its tree (stage2.md Notes) |
| 2.2 | Fake Studio MCP server and recorded replies | [x] | PASS, b34c503 (mechanical, 20 fixture files) and b1a3361: fake:: tests 2 passed; fixture grep for home paths prints nothing. |
| 2.3 | Connection: launch, timeouts, restart, shutdown | [x] | PASS: Linux local; CI 49417870661 Windows + macOS connection:: all ok |
| 2.4 | Contract snapshot and tool allowlist | [x] | PASS, b7f93ef: one call_tool site; snapshot = 9 allowlisted tools |
| 3.1 | Error map: five kinds, one module | [x] | PASS, f55c6e5: errors:: 16 passed, 13 fixture_reply_* tests; no ErrorCode:: outside errors.rs. |
| 3.2 | Capability probe | [x] | PASS, cd4e754: probe:: 2 unit + 6 integration ok; no studio_id means 0 execute_luau calls (fake log count). |
| 3.3 | Reads, baselines, revisions and ambiguity | [x] | PASS, ec23ed7; boss re-ran fmt, clippy, 350 tests passed |
| 4.1 | Luau templates and safe parameters | [x] | PASS, e1a562c: luau:: 9 passed (hostile strings stay inside the long bracket, NUL refused, no yields in the template); the only format! is the long-bracket fill |
| 4.2 | Property writes: conflict, partial failure, unknown, readback | [x] | PASS, 466379f: write:: 18 passed (stage4.md Notes) |
| 5.1 | `studio.*` operations in the registry, schemas | [x] | PASS, 92368c2 (mechanical move), b6f3855 (mechanical dep), 1d81a7d: core 147 passed incl. registry side effects and permission_denied for a read_only session; g |
| 5.2 | Hosted in the daemon: start, shutdown, sync-to-async | [x] | PASS: Linux; CI 49422553893 Windows + macOS lifecycle_ ok |
| 5.3 | End to end: the five failure kinds through the daemon | [x] | PASS: Linux; CI 49422553893 Windows + macOS 15 passed each |
| 6.1 | Live tests written (`#[ignore = "needs live Studio"]`) | [x] | PASS: 11 live tests (9 at 72e325a, live_template_conflict and live_typed_values at 2b64840) + 2 guard tests; LIVE.md |
| 6.2 | Live run on macOS (Rik) | [x] | PASS: run 2 at 2c009e7 (8 + offline), run 3 at 32c538f (10/10; atomicity inconclusive, run 2 counts) |
| 6.3 | Live run on Windows | [x] | PASS (Tay, 2026-12-14/15, ea215ba): all 11; hands-on tests passed on re-runs with a 60 s wait. evidence/windows-2026-12-14/ |
| 7.1 | Move the fixture checker, pin evidence links, CI job | [x] | PASS: checker moved, links pinned, CI fixtures job green at cde895a |
| 7.2 | Delete `spikes/studio-bridge/` | [x] | PASS: cde895a spike deleted; stack-0.4 untouched; CI green |
| 8.1 | Full local check and push | [x] | PASS: full chain incl. fixtures and checker tests; pushed |
| 8.2 | Open the PR | [x] | PASS: PR 14, CI green Windows + macOS at every head |
| 8.3 | Boss review and deep PR review (standard) | [x] | PASS: deep review at 88f5b7f and re-review at e718c13, both merge after small fixes; fixes done |
| 8.4 | Update the progress sheet | [x] | PASS: row 1.3 Complete on Rik's OK (2026-12-16), Windows run noted as pending |
| 8.5 | Hand off to Tay and close out | [x] | Rik merged PR 14 (2026-12-16); Tay's Windows run recorded after, with the hands-on timing fixes |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| after 1.2 (non-blocking) | Rik reads the boss's summary of 0007 and says accept, change or reject. Work continues on the proposed design meanwhile | A message in Rik's decision format: what it answers, what it decides, options weighed, costs accepted, calls that are Rik's |
| 6.2 | Rik opens a fixture copy in Studio on his Mac with the MCP server on, runs the live tests (or lets a Remote Control session run them), and does the two hands-on steps (edit during the atomicity test; turn Wi-Fi off for the offline case) | Every live test `ok`; evidence JSON under `evidence/macos-<date>/` |
| 6.3 | Whoever has Windows (Tay, or Rik on a Windows machine) does the same on Windows | Every live test `ok`; evidence under `evidence/windows-<date>/`; the `cmd.exe /c mcp.bat` launch used |
| 8.4 | Rik OKs the sheet change if the boss can't write it | Row 1.3 reads "Agent committed (waiting for review)", Owner Rik, PR link |
| 8.5 | Rik or Tay accepts or rejects decision 0007; Tay reviews and merges | Decision status changed by a person; PR approved by the other person (0004 rule 8) |

## Conventions

- **Where code goes:** everything that speaks to Studio's server is in `betterstudio-adapter-studio` (`adapters/studio/`): the connection, the allowlist, the contract snapshot and check, the error map, baselines and revisions, the Luau templates and the probe. It depends on `betterstudio-protocol` (for `OperationError`, `ErrorCode`, `Revision`, change states), never on `betterstudio-core`, and exposes an async Rust API. `betterstudio-core` depends on the adapter and wraps it as registry handlers in `core/src/ops/studio.rs` (turning `core/src/ops.rs` into `core/src/ops/mod.rs` is a `mechanical:` move). Operation input and output types go in `betterstudio-protocol` only if a client must read them beyond the generated schemas; otherwise they live with the handlers and their schemas are generated like 1.2's.
- **Async inside a handler:** handlers are sync and run on tokio's blocking pool (1.2's channel uses `spawn_blocking`). A studio handler calls the adapter through the daemon's runtime handle (`Handle::block_on`), never by starting a second runtime.
- **Fake server:** a small test-only stdio MCP server in `adapters/studio/tests/support/` (or a `[[bin]]` marked test-only, whichever lets integration tests launch it through `CARGO_BIN_EXE_`), hand-written newline JSON-RPC with `serde_json`, no new dependency. It replays recorded replies and can hang, crash, drop the connection, change its tool list or send `notifications/tools/list_changed` on cue. It never runs Luau: it answers the write template with canned JSON, so the Luau is only proven in stage 6.
- **Recorded replies:** copied from `spikes/studio-bridge/evidence/` (0.2, macOS) and `evidence/fixture-0.6-windows/` (0.6, Windows) into `adapters/studio/tests/fixtures/` in a `mechanical:` commit, each file naming its source file and commit, with place names, Studio ids and user names replaced as the spikes did. These must land before stage 7 deletes the spike.
- **Contract snapshot:** `adapters/studio/contract/studio-mcp-tools.json`, the names and input schemas of the allowlisted tools only (not their descriptions, which are agent-facing text from Roblox and change freely), built from the 0.2 and 0.6 tool lists; where macOS and Windows differ, the stage 2 worker reports it and the snapshot keeps the stricter shape. Updated only by a person after a live run shows a change, in its own commit.
- **Decision number:** `0007` is reserved for this plan's design record.
- **Branch:** the boss runs on its own cloud session branch, started from this plan's branch (`claude/project-thread-gr5v37`, which carries the plan files), not on `rik/1.3-studio-adapter` as 0004 rule 7 asks, because a cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.3-studio-adapter`.
- **PR title:** `1.3: Studio adapter and capability probe`, with `completes 1.3` in the description only if every phase in stages 1–7 passed, CI and both live runs included; otherwise `progresses 1.3`.
- **Plan files:** workers never edit them. The boss keeps the status board current and commits it in `plan:` commits on the same branch, so the PR carries the plan and its evidence. Stage 6's evidence files go under this plan's `evidence/` folder, committed by the boss.
- **Live tests:** `#[ignore = "needs live Studio"]`, run with `cargo test -p betterstudio-adapter-studio --locked -- --ignored --test-threads=1` (AGENTS.md). They refuse to run unless the chosen Studio's place is a `fixture-run-*` copy whose `Workspace.BetterStudioFixture` reads `fixture-place/1`, never the original file and never a real project (fixtures/roblox/README.md, 0001 R28).
- **New dependencies** (named in the PR with purpose and license; nothing else without asking Rik):
  - `rmcp` `=3.13.0` (Apache-2.0), features `client` and `transport-child-process`: the MCP client to `StudioMCP` (0003 rule 3). 3.14.0 is out; an upgrade is its own PR that re-runs the live tests (0003 rule 3), so not here.
  - `tokio` (already in the workspace), new features for the adapter only as needed: `process`, `time`, `sync`, `rt`, `macros`, `io-util`.
  - `uuid` (already in the workspace): the per-run part of revision IDs, if 0007 picks that form.
  - `tempfile` (already a workspace dev-dependency) for tests.
  - Nothing for Luau: templates are `.luau` files compiled in with `include_str!` (0003 table row 4). No Luau toolchain is added; the templates are proven on real Studio in stage 6.
- **Out of scope for 1.3:** CLI commands and exit codes, including `doctor`'s wording (1.4); MCP tool families (1.5); script reads and writes, Rojo, Script Sync and Git (1.6, `adapters/filesystem/`); reconnect-then-readback flows and conflict handling beyond reporting `stale_revision` and `unknown` (1.7); persisting revisions or evidence, and evidence records (1.8); a write queue for several agents (1.10); property-level diffing beyond the written properties' baseline (1.11); any operation on an allowlist-excluded tool (`save_place`, `open_place`, `close_place`, `insert_asset`, `upload_image`, `open_cloud_invoke`, `generate_*`, `submit_feedback`); playtest, console and capture operations (3.5, 4.1–4.3: the playtest is used only in stage 6's test-only probe); a Studio plugin (0001 option B); deleting `spikes/stack-0.4/` (left for a later cleanup unless Rik says otherwise).

## Assumptions

Stated defaults, not yet settled by a person. Decision 0007 records each one and Rik or Tay accept or change it.

- **One adapter per daemon**, one `StudioMCP` child per daemon, started on the first `studio.*` call (not at daemon start, so a machine without Studio still runs the daemon, and `daemon.status` never starts anything), kept for the daemon's life, restarted on the next call after it exits. Shut down with the daemon, and the daemon confirms the child exited (0003 rule 4).
- **Launch:** macOS `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP`; Windows `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat` (0001 rule 1); Linux has no Studio, so `studio.*` operations report `capability_unavailable` there. `BETTERSTUDIO_STUDIO_MCP` (a program path, with no arguments) overrides the launch on every OS; tests use it to point at the fake server. 0003 rule 4 says another launch command needs a superseding record, so the override is for tests and unusual installs, and the default stays 0001's.
- **Timeouts:** 30 seconds per call by default (0003 rule 4; 0.2 never came close), 10 seconds for `initialize` and `tools/list`. A write that times out reports its unsent changes `planned` and its sent ones `unknown`, error `timeout`, and marks that instance's baseline stale.
- **Choosing a Studio:** every `studio.*` operation except `studio.probe` names its `studio_id` in its input; the adapter never picks the focused or only window on its own (§13.1). A `studio_id` the server no longer knows is `not_connected` (0.2 cases B and C), and every baseline for it is dropped (0001 rule 5).
- **Revisions:** the adapter numbers each tracked instance's state, per `(studio_id, uniqueId)`, moving on at each acknowledged write and at each read that finds values different from the baseline (someone else changed it), never repeating a number within a run. A revision string is `studio:<run>:<n>`-style: it includes a per-daemon-run UUID so it can't be confused with one from an earlier run (0003 rule 8); 0007 fixes the exact form. Nothing is persisted (1.8 decides that).
- **Conflict check:** a write needs a baseline for its instance from a `studio.read` in this run, else it fails with `stale_revision` saying to read first. If the request's `expected_revision` doesn't match the adapter's current revision, it stops before sending anything. Inside the Luau chunk, each written property's live value must equal the baseline (a person's edit since the read shows as a difference), else nothing is applied and the result is `stale_revision`.
- **Write steps and states:** one instance per `studio.set_properties` call, several properties. The chunk applies them in order inside one `ChangeHistoryService` recording, stops at the first failure, and reads back each applied property in the same chunk: those are `synced` with acknowledgement `destination`. After the chunk, the adapter reads the instance again with `inspect_instance`; properties that read back as written become `verified` with acknowledgement `readback` (R7). A failure after the first step is `partially_applied`, with the remaining properties `planned`.
- **Values:** numbers, booleans, strings, and tagged `Vector3`, `Color3` and `CFrame` values, reaching Luau only as JSON inside the template (never string-built Luau from agent input; 0003 table row 4).
- **Permission denied:** comes from BetterStudio's own checks (a `read_only` session writing, a tool off the allowlist, an operation needing approval) and from any Studio reply that says Studio refused; stage 6 records whether Studio ever says so.
- **Side effects:** `studio.probe` and `studio.read` are `read_only`; `studio.set_properties` is `changes_project` (it changes the open place, which is part of the project; it never saves). Every `execute_luau` call adds an undo waypoint in Studio, including the probe's `version()` read; the probe reads the build only for a named `studio_id`, and stage 6 measures the cost.

## Revision log

| Date | Change | Reason |
|---|---|---|
| 2026-12-14 | Plan created | Rik asked for a plan and boss loop for 1.3, with a deep PR review at standard level once the PR is done |
| 2026-12-14 | Decision 0007 accepted by Rik, with one undo step per write (pending stage 6) and worker-1.3a's four changes; Tay does the Windows live run | Rik's answers in the 1.3 thread |
| 2026-12-14 | macOS run 1 found the write template's own undo recording refused inside execute_luau; Rik approved the fix (use Studio's per-call recording, amend 0007 rule 10); run 2 passed | evidence/macos-2026-12-14-run1/ and -run2/ |
| 2026-12-15 | Deep review fixes (template conflict and typed-value live tests, write-branch tests, nits) and Rik's calls (refuse Source until 1.6; Node checker is a 0007 test tool) built; macOS run 3 passed 10/10, with live_atomicity inconclusive (no person's edit; run 2 covers it); re-review nits and LinkedSource refusal (Rik) after | evidence/macos-2026-12-15-run3/ |
| 2026-12-16 | Rik: merge without the Windows run; 6.3 stays pending for a follow-up PR | Tay's Windows run was taking too long |
| 2026-12-16 | Tay's Windows run recorded (all 11 PASS) after the merge; default hands-on wait 60 s, NOW after the freeze, hands-off notice after restores | Tay's report on PR 14; Rik asked for the results and fixes to go on PR 15 |
| 2026-12-21 | The tool contract follows Studio 0.751.0.7511598, and every read names the `Edit` data model | Studio 0.751.0.7511598 requires `datamodel_type` in `inspect_instance` and `script_read` (Tay's Windows runs, 2026-12-20, [PR 20](https://github.com/rbrusilovski/BetterStudio/pull/20)). The list was recorded on Rik's Mac, where `live_contract` and eight more live tests passed (evidence/macos-2026-12-21/). Windows is still to run |
