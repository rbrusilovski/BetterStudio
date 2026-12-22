# Stage 6 · Live runs with Script Sync, macOS and Windows

- **End-user goal:** Rik on his Mac, and Tay on Windows, have seen the CLI and Claude Code (through `betterstudio mcp`) edit a fixture script on disk, Studio receive it through Script Sync, BetterStudio report it `integrated`, a disabled script reported as not integrated, and a write refused as `stale_revision` after the person edits the same script in Studio.
- **Validation:** `evidence/macos-<date>/RESULTS.md` and `evidence/windows-<date>/RESULTS.md` record every LIVE.md step with PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE, the JSON each step printed, Studio's version, the OS and the commit tested; every failure was fixed and its step re-run.
- **Testing layer:** HUMAN-INTERRUPTED (6.2 and 6.3: a real Studio with Script Sync and a real Claude Code; the person watches Studio's editor and makes the conflicting edit).
- **Depends on:** stages 1–5.

---

## Phase 6.1 · Live checklist written (`adapters/filesystem/LIVE.md`)

**Goal:** one page a person follows from a clean fixture copy to the last step, with the expected output for each.

**Deliverables:**
- `adapters/filesystem/LIVE.md`, built from stage 2's findings: make a `fixture-run-*` copy and a throwaway project folder (never a real game); `betterstudio connect --init`; turn on Script Sync for the folder D7 found works, choosing **Keep Studio** on the first dialog so the fixture's scripts come to disk; `betterstudio sync map …`; then:
  1. `betterstudio sync status --json`: the fixture scripts listed with revisions, no states yet
  2. `betterstudio op run sync.check --json`: `FixtureDoorLogic` and `FixtureDoor` `integrated`; `UnitTestRunner` `synced` with reason `disabled`
  3. `betterstudio op run sync.write_script --write --json` adding a comment line to `FixtureDoorLogic` with the revision from step 2: `succeeded`, change `integrated`, acknowledgement `readback`; the person sees the comment in Studio's editor
  4. The person types a change into `FixtureDoorLogic` in Studio's editor and waits for Script Sync to save it to disk, then runs step 3 again with the old revision: `failed`, `stale_revision`, file unchanged by BetterStudio
  5. Stop Script Sync, write again with the current revision: `partially_applied`, `timeout`, change `written`; `sync.check` shows `studio_differs` until sync is turned back on
  6. Claude Code with `betterstudio mcp` registered: three prompts (check sync; change a constant in `FixtureDoorLogic` through BetterStudio and confirm it reached Studio; explain the state of `UnitTestRunner`); the person checks Claude Code used `script_change` and reported the states BetterStudio returned
  7. Clean-up: stop Script Sync, close the copy without saving
- Each step: the command, what to look for, and the exit code (0008's table). A stop before step 3 if the place name doesn't start with `fixture-run-`
- What to send back: each step's JSON, with Studio ids replaced by `<studio_id>`

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* the boss reads LIVE.md against 0009 and stage 5's tests, and runs every CLI step that doesn't need Studio (the ones that should fail without it) on Linux.
- *Expected:* every step's expected output matches what the tests assert; the Studio-free steps fail with the documented exit codes.
- *Pass signal:* the boss's review lists steps 1–7 each as matching, and the Studio-free runs' exit codes equal LIVE.md's.

**Completion criteria:**
- [x] Test passes
- [x] LIVE.md never asks for a real game, a save or a publish
- [x] The conflict step (4) is in it

**Status:** [x] PASS — adapters/filesystem/LIVE.md (02037a8, fixes 36068f5 after the macOS run)

**Notes:**

---

## Phase 6.2 · Live run on macOS (Rik)

**Goal:** LIVE.md passes on Rik's Mac.

**Deliverables:**
- `evidence/macos-<date>/RESULTS.md` with each step's result and JSON (scrubbed), Studio's version, macOS version, the commit tested
- Any failure sent to the worker that owns the code and the step re-run

**Test case (Claude-driven, human-run):**
- *Setup:* Rik's Mac, Studio with a `fixture-run-*` copy and its MCP server on, Script Sync available, the branch checked out and `cargo install --path sdk/cli --locked` run.
- *Action:* Rik follows LIVE.md steps 1–7 (the boss may run the CLI steps through a Remote Control session once he has the copy open).
- *Expected:* each step's output matches LIVE.md.
- *Pass signal:* RESULTS.md shows PASS for steps 1–7, each with its JSON.

**Completion criteria:**
- [x] Every step PASS, or FAIL fixed and re-run
- [x] Evidence committed by the boss, scrubbed
- [x] Studio and OS versions and the commit recorded

**Status:** [x] PASS — Rik, macOS 27.2.1, Studio 0.750.0.7502041, Rojo 7.8.0, 2026-12-16 at 7e89b39; evidence/macos-2026-12-16/. Part A and B match LIVE.md; Q2 (empty script) failed, fixed in 03c56db and passed on live re-run (q2-rerun/); r0 INCONCLUSIVE because Rojo renamed the place before the check (page order, fixed 36068f5); R1–R4 PASS.

**Notes:**

---

## Phase 6.3 · Live run on Windows

**Goal:** LIVE.md passes on Windows.

**Deliverables:**
- `evidence/windows-<date>/RESULTS.md`, as 6.2
- A Windows step file for Tay in the project's shared files (the boss writes it from LIVE.md, with PowerShell commands)

**Test case (Claude-driven, human-run):**
- *Setup:* a Windows machine with Studio, a fixture copy, Script Sync, Rust and the branch.
- *Action:* the person follows LIVE.md.
- *Expected:* as 6.2, plus CRLF files compared equal (step 3's file saved with Windows line endings).
- *Pass signal:* RESULTS.md shows PASS for steps 1–7.

**Completion criteria:**
- [ ] Every step PASS, or FAIL fixed and re-run, or Rik's call to go without it recorded here
- [ ] Evidence committed by the boss, scrubbed
- [ ] Studio and OS versions and the commit recorded

**Status:** [!] NOT RUN — Rik's call 2026-12-16: go ahead without it; Tay's results to follow (steps in the project's live-runs/1.6-windows-steps-for-Tay.md). BLOCKED since 2026-12-20: Studio 0.751.0.7511598 requires `datamodel_type` in `inspect_instance` and `script_read`, which BetterStudio doesn't send, so `sync/script_readback` is off and no script write can be confirmed ([PR #20](https://github.com/rbrusilovski/BetterStudio/pull/20)). Unblocks when 1.3's tool contract is recorded again and the adapter sends the new input.

**Notes:**
