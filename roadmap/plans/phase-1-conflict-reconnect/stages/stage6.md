# Stage 6 · Live runs: conflicts and reconnects on a real Studio, macOS and Windows

- **End-user goal:** Rik on his Mac, and Tay on Windows, have seen a person's edit in Studio stop a stale property write and a stale script write with a readable conflict report; BetterStudio recover on its own after `StudioMCP` is killed mid-session; a reopened place need a fresh read and show the old Studio's unsettled write as lost; and Claude Code, through `betterstudio mcp`, resolve a script conflict and ride out a daemon restart without changing anything twice.
- **Validation:** `evidence/macos-<date>/RESULTS.md` and `evidence/windows-<date>/RESULTS.md` record every LIVE.md step with PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE, the JSON each step printed, Studio's version, the OS and the commit tested; every failure was fixed and its step re-run.
- **Testing layer:** HUMAN-INTERRUPTED (6.2 and 6.3: a real Studio and a real Claude Code; the person edits in Studio, kills `StudioMCP`, closes and reopens the place and watches the undo history).
- **Depends on:** stages 1–5.

---

## Phase 6.1 · Live checklist written (`core/LIVE.md`)

**Goal:** one page a person follows from a clean fixture copy to the last step, with the expected output for each.

**Deliverables:**
- `core/LIVE.md`, built from stage 2's findings, reusing 1.6's setup (a `fixture-run-*` copy, a throwaway project folder, `betterstudio connect --init`, Script Sync on with `sync map`, as `adapters/filesystem/LIVE.md` does; never a real game). Steps:
  1. **Property conflict:** `studio.read` `Workspace.FixtureLab.RoundTrip` `Transparency`; the person changes `Transparency` in Studio's Properties panel; `studio.set_properties` with the read's revision → `failed`, exit 6, conflict report reason `values_changed` naming `Transparency` with the baseline and the person's value, `next` = `studio.read`; follow `next`, write again with the new revision → `succeeded`
  2. **Revision from before a restart:** `betterstudio daemon stop`, then `studio.set_properties` with step 1's last revision → `daemon_restarted`
  3. **`StudioMCP` killed between calls:** the person kills `StudioMCP` (Activity Monitor or `pkill -x StudioMCP` on macOS; Task Manager or `taskkill /IM StudioMCP.exe /F` on Windows); `studio.read` → answers with the same `studio_id` and the same revision (D1); `sync status` shows nothing in doubt
  4. **Place reopened:** close the copy without saving, open it again; `betterstudio sync status` → the old `studio_id`'s tracked instances gone; `studio.read` with the old `studio_id` → exit 7; `betterstudio connect` picks the reopened copy (the person chooses); a write with the old revision → `no_baseline` or `daemon_restarted` per 0010
  5. **Script conflict resolved (Rojo):** with `rojo serve` and its plugin connected, as in part B of `adapters/filesystem/LIVE.md` (Rojo moves files into Studio only, so a person's Studio edit stays different from the file, which Script Sync's two-way sync wouldn't hold still), the person types a line into `FixtureDoorLogic` in Studio; `sync.write_script` → `failed`, exit 6, reason `studio_differs`, `next` = `sync.read_script`; `sync.read_script` → `differs` with both revisions and both texts; write the merged text (the person's line kept) with `expected_revision` and `expected_studio_revision` → `succeeded`, `integrated`; the person sees the merged text in Studio. If the person has no Rojo, this step is NOT RUN and RESULTS.md says so
  6. **Claude Code:** with `betterstudio mcp` registered, prompts: (a) change `RoundTrip.Transparency` through BetterStudio while the person changes it in Studio first; Claude Code reports the conflict with both values and asks before writing again; (b) with Rojo running as in step 5, resolve a script conflict in `FixtureDoorLogic` keeping the person's line; (c) while Claude Code writes a script, the person runs `betterstudio daemon stop`; Claude Code reports the outcome as unknown with the readback, and the file shows one write, not two
  7. **Undo:** the person opens Studio's undo history and counts BetterStudio's steps: one per successful property write, none from any recovery or read
  8. **Clean-up:** stop Script Sync, close the copy without saving
- Each step: the command, what to look for, the exit code (0008's table). A stop before step 1 if the place name doesn't start with `fixture-run-`
- What to send back: each step's JSON, with Studio ids replaced by `<studio_id>`

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* the boss reads LIVE.md against 0010 and stages 3–5's tests, and runs every CLI step that doesn't need Studio (the ones that should fail without it) on Linux.
- *Expected:* every step's expected output matches what the tests assert; the Studio-free steps fail with the documented exit codes.
- *Pass signal:* the boss's review lists steps 1–8 each as matching, and the Studio-free runs' exit codes equal LIVE.md's.

**Completion criteria:**
- [x] Test passes
- [x] LIVE.md never asks for a real game, a save or a publish
- [x] Steps 1, 3, 5 and 6c (conflict, reconnect, resolution, restart) are in it

**Status:** [x]

**Notes:**

---
Worker-1.7d: undo check (step 7) moved between steps 3 and 4 (closing the copy drops undo history); step 5 uses its own Rojo project mapping only FixtureDoorLogic in fixture-run-b.

---

## Phase 6.2 · Live run on macOS (Rik)

**Goal:** LIVE.md passes on Rik's Mac.

**Deliverables:**
- `evidence/macos-<date>/RESULTS.md` with each step's result and JSON (scrubbed), Studio's version, macOS version, the commit tested
- Any failure sent to the worker that owns the code and the step re-run

**Test case (Claude-driven, human-run):**
- *Setup:* Rik's Mac, Studio with a `fixture-run-*` copy and its MCP server on, Script Sync and Rojo available, the branch checked out and `cargo install --path sdk/cli --locked` run.
- *Action:* Rik follows LIVE.md steps 1–8 (the boss may run the CLI steps through a Remote Control session once he has the copy open; the Studio edits, kills and reopens are his).
- *Expected:* each step's output matches LIVE.md.
- *Pass signal:* RESULTS.md shows PASS for steps 1–8, each with its JSON.

**Completion criteria:**
- [x] Every step PASS, or FAIL fixed and re-run
- [x] Evidence committed by the boss, scrubbed
- [x] Studio and OS versions and the commit recorded

**Status:** [x]

**Notes:**
Rik's run 2026-12-17 (Studio 0.751, macOS 27.2.1, commit 6143156), evidence `evidence/macos-2026-12-17/` (NOTES.md has every step). PASS: A1, 0, 1, 2, 4, 5, 6a, 6b, 8; the never-twice rule held everywhere (6c's line count 1, with a graceful stop and with `kill -9`). Findings sent back for fixes:
- Step 3 DIFFERS: a read ~1 s after `pkill StudioMCP` got `no_studio_connected` (Studio not yet attached to the new server), which dropped the baselines, so the next read had a new revision. Fix: 0010 rule 11 revised (wait up to 5 s for Studio to attach to a new server) → worker-1.7c.
- Step 1 note: re-sending s1b's write after the conflict says `no_baseline` "hasn't read … yet"; the baseline was dropped by the conflict (0007 rule 9), so the reason is right but the message misleads → worker-1.7c.
- 6a/6c: the MCP tool result carries only the message text: no error code, no conflict `properties`, no `details.readback` reach the model → worker-1.7d. 6b: an input schema error names no field (optional) → worker-1.7d.
- LIVE.md: step 3's expectation (same revision) only holds once the attach fix is in; step 7: probes leave no undo step (3 steps seen: s1d's write, the person's edit and selection); 6c needs a hard kill of the daemon (a graceful `daemon stop` lets the in-flight write finish); `pkill -x StudioMCP` kills every StudioMCP on the Mac, including other apps' → worker-1.7d.
- Re-run needed after the fixes: steps 3 and 6c (and 6a for the text).
Re-run 2026-12-17 at c022f04 (after ed5df64, b18ee1d, b68e167, d4f58ad, c022f04), evidence `evidence/macos-2026-12-17/rerun-c022f04/`: step 3 PASS (only BetterStudio's StudioMCP killed; s3a and s3c same revision; in_doubt and lost empty); 6a PASS (the error text shows baseline 0, live 0.6; Claude Code still re-read once, as the hint tells it to); 6c PASS (hard kill: `error (not_connected)` with `details.readback`, never resent, line count 1; the schema error names `text`). Open, not a 1.7 bug: a read after a conflict says `changed_since_last_read: false` because the conflict dropped the baseline (0007 rule 9), so it is a first read.



---

## Phase 6.3 · Live run on Windows

**Goal:** LIVE.md passes on Windows.

**Deliverables:**
- `evidence/windows-<date>/RESULTS.md`, as 6.2
- A Windows step file for Tay in the project's shared files (the boss writes it from LIVE.md, with PowerShell commands)

**Test case (Claude-driven, human-run):**
- *Setup:* a Windows machine with Studio, a fixture copy, Script Sync, Rojo if the person has it, Rust and the branch.
- *Action:* the person follows LIVE.md.
- *Expected:* as 6.2, plus step 3's kill through `cmd.exe /c mcp.bat` leaving no `StudioMCP.exe` the adapter started (0007 rule 2's Windows note).
- *Pass signal:* RESULTS.md shows PASS for steps 1–8.

**Completion criteria:**
- [ ] Every step PASS, or FAIL fixed and re-run, or Rik's call to go without it recorded here
- [ ] Evidence committed by the boss, scrubbed
- [ ] Studio and OS versions and the commit recorded

**Status:** [!] NOT RUN: BLOCKED

**Notes:** Tay prepared the run on 2026-12-20 (Windows 10 19045, Studio 0.751.0.7511598) and could not start it. Studio 0.751.0.7511598 requires `datamodel_type` in `inspect_instance` and `script_read`, which BetterStudio doesn't send, so `studio.read`, `studio.set_properties` and `sync/script_readback` are off ([PR #20](https://github.com/rbrusilovski/BetterStudio/pull/20)). Unblocks when 1.3's tool contract is recorded again and the adapter sends the new input. [PR #22](https://github.com/rbrusilovski/BetterStudio/pull/22)'s live runs are 1.9's; they test none of this checklist's steps.
