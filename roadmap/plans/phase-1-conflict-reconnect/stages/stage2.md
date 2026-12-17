# Stage 2 · Live diagnostic: what real Studio does when the connection goes away

- **End-user goal:** Rik has seen, on his own Studio, what happens to the `studio_id`, the instances' `uniqueId`s and a write that was cut off, when Studio's MCP server process is killed, when the MCP server is turned off and on in Studio, and when the place is closed and reopened, so the reconnect work in stage 4 is built on facts, not guesses.
- **Validation:** `evidence/diagnostic-macos-<date>/` holds the test's JSON output for each break (scrubbed), and Phase 2.3's Notes answer D1–D6 with the file that shows each answer; 0010 is revised where the facts differ from its defaults, one commit per rule, each with a Revision log line.
- **Testing layer:** HUMAN-INTERRUPTED (2.2: a real Studio on Rik's Mac; Rik kills a process, flips Studio's MCP server toggle, closes and reopens a place, and checks Studio's undo history).
- **Depends on:** stage 1 (the questions come from 0010's defaults). Only stage 4 waits for it; stage 3 doesn't.

---

## Phase 2.1 · Live diagnostic test and steps

**Goal:** one opt-in test Rik runs that pauses at each break, plus a page that tells him what to do at each pause.

**Deliverables:**
- `adapters/studio/tests/live_reconnect.rs`, every test `#[ignore = "needs live Studio"]`, refusing to run unless the chosen Studio's place name starts with `fixture-run-` (the 1.3 live tests' guard, reused, not copied). It drives the adapter's own API (no second MCP client) and writes one JSON file per step under a folder named by `BETTERSTUDIO_DIAG_OUT`, with Studio ids replaced by `<studio_id>` and no user names or home paths. Questions:
  - **D1, `StudioMCP` killed:** read `Workspace.FixtureLab.RoundTrip`; the test kills the adapter's child by its handle; read again. Does the next call start a new child and see the same `studio_id`? The same `uniqueId`? Same values, same revision? How long did the new child take to answer?
  - **D2, MCP server toggled:** the test pauses; Rik turns Studio's MCP server off, presses Enter; the test calls `list_roblox_studios` and a read and records the answers; Rik turns it on again, presses Enter; the test reads again until it answers (up to 60 s). What do calls answer while off (`{"studios":[]}`, "not connected", hang)? Same `studio_id` and `uniqueId` after?
  - **D3, place closed and reopened:** the test pauses; Rik closes the `fixture-run-*` copy without saving and opens it again, presses Enter; the test lists Studios and reads. Is the `studio_id` new? Are the `uniqueId`s the same as before? What does a call with the old `studio_id` answer?
  - **D4, a write cut off right after sending:** with a test-only hook in `adapters/studio/src/test_support.rs` (compiled only for tests, never in the daemon), the adapter sends its own `set_properties` template for `RoundTrip.Transparency` and the test kills the child as soon as the request is written, before any answer; a new child reads the property back. Did the write land? Three tries, with different values. Then Rik opens Edit in Studio and says how many undo steps the three writes left.
  - **D5, a write cut off while Studio is busy:** the same as D4, but the kill comes 2 s after sending (Studio answers a template in well under that, 0.2 and 1.3 timings), to show whether "answered but not received" is a real case.
  - **D6, timings:** for each break, the seconds from the break (or Rik's Enter) to the first successful call.
- `roadmap/plans/phase-1-conflict-reconnect/evidence/DIAGNOSTIC.md`: what Rik needs (his Mac, Studio with the MCP server on, a `fixture-run-*` copy of the fixture place, the branch, Rust), how to make the copy, the one command to run with `--ignored --nocapture`, what to do at each pause, what to look at in Studio (the undo history for D4), what to send back (the output folder), and a line saying the test only reads and writes `RoundTrip.Transparency` in a fixture copy and never saves
- The test's offline parts (the guard, the JSON writer, the scrubber, the hook) unit-tested against the fake server

**Test case (Claude-driven):**
- *Setup:* none beyond the repo.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked --test live_reconnect` (runs the offline tests; the live ones are ignored); `cargo clippy --workspace --all-targets --locked -- -D warnings`; `git grep -n 'needs live Studio' adapters/studio/tests/live_reconnect.rs`.
- *Expected:* offline tests pass, the live ones are listed as ignored, clippy is clean.
- *Pass signal:* test output shows `0 failed` and every live test as `ignored`; the hook is behind `cfg(test)` or a test-only feature, shown by `git grep -n 'cfg' adapters/studio/src/test_support.rs`.

**Completion criteria:**
- [x] Test passes
- [x] The guard refuses a place whose name doesn't start with `fixture-run-` (an offline test proves it with the fake's `not_fixture` scenario)
- [x] DIAGNOSTIC.md never asks for a save, a publish or a real game
- [x] The hook can't be reached from the daemon binary

**Status:** [x]

**Notes:**

---

## Phase 2.2 · Rik runs the diagnostic on his Mac

**Goal:** the diagnostic's output from a real Studio.

**Deliverables:**
- The output folder from Rik's run, saved by the boss under `evidence/diagnostic-macos-<date>/`, scrubbed, with Studio's version and macOS version in a `NOTES.md`
- Rik's answer on D4's undo steps

**Test case (Claude-driven, human-run):**
- *Setup:* Rik's Mac, Studio with a `fixture-run-*` copy open and the MCP server on, the branch checked out.
- *Action:* Rik follows DIAGNOSTIC.md (the boss may run the command through a Remote Control session once the copy is open; Rik still does the pauses).
- *Expected:* one JSON file per step for D1–D6.
- *Pass signal:* the folder holds a `summary.json` with an entry for each of D1–D6.

**Completion criteria:**
- [x] Output saved and scrubbed
- [x] Studio and macOS versions recorded
- [x] D4's undo count recorded

**Status:** [x]

**Notes:**

---
Rik ran it 2026-12-16 (PT) on Studio 0.751.0.7511587, macOS 27.2.1: run1 D1–D6 passed; run2 re-ran D4 (run1 recorded no Undo presses) and passed. Evidence: `evidence/diagnostic-macos-2026-12-16/`. Studio 0.751 changed two tool schemas, which turned off writes under the old contract snapshot; Rik's commit 554f5d7 (merged) records the 0.751 list. NOTES.md's D2/D3 lines are still blank; NOTES.md names that commit 084bd9d (its pre-rebase id).

---

## Phase 2.3 · Record findings and revise 0010

**Goal:** 0010 matches what real Studio does.

**Deliverables:**
- D1–D6 answered in this phase's Notes, each with the evidence file
- 0010 revised where the facts differ (one commit per rule, a Revision log line in PLAN.md for each), most likely in: identity across a reconnect (if `uniqueId`s change after a `StudioMCP` restart, the recovery readback can't trust them and the in-doubt rule must say what settles it instead); the recovery budget (from D6); whether "answered but not received" happens (D5)
- A short message to Rik saying what changed
- **Stop and ask Rik before stage 4** if D1 shows the `studio_id` or `uniqueId`s change when only `StudioMCP` restarts: then no readback after a reconnect can prove it is looking at the same instance, and the design needs his call

**Test case (Claude-driven):**
- *Setup:* the evidence folder.
- *Action:* the boss reads each step file and writes the answers.
- *Expected:* every D has an answer and a file.
- *Pass signal:* six answers in Notes, each naming a file under `evidence/diagnostic-macos-<date>/`.

**Completion criteria:**
- [x] D1–D6 answered with evidence
- [x] 0010 revised (or Notes say why nothing changed)
- [x] Rik told what changed

**Status:** [x]

**Notes:**
Files are under `evidence/diagnostic-macos-2026-12-16/`.
- **D1, StudioMCP killed** (`run1/D1-studiomcp-killed.json`): a new child started; same `studio_id`, same `uniqueId`, same values, same revision; first answer 114 ms. Identity survives a StudioMCP restart, so 0010 rule 14 stands and no question for Rik before stage 4.
- **D2, MCP server toggled** (`run1/D2-mcp-server-toggled.json`): while off, `list_roblox_studios` answered `[]` in 1 ms and a read answered at once with "No Roblox Studio instances are connected", which 1.3 classes `capability_unavailable`/`unrecognised`. After turning it on: same `studio_id` and `uniqueId`, first answer 436 ms. 0010 rule 11 revised (recognised reply, `not_connected`).
- **D3, place reopened** (`run1/D3-place-reopened.json`): new `studio_id`, same `uniqueId`; the old id answers `not_connected` ("studio_id is not connected"); first answer 439 ms. Matches 0010 rules 11 and 14; no change.
- **D4, cut at send** (`run1/` and `run2/D4-write-cut-at-send.json`): all three writes landed, but two read back at the baseline ~110 ms after the cut and landed afterwards (run1 the same). Each write left exactly one undo step; the macOS Edit menu shows only "Undo". 0010 rules 12, 13 (second readback after 3 s; a baseline value stays `unknown`, never retriable) and 10 (`not_landed` only 5 s after the cut-off) revised.
- **D5, cut 2 s after sending** (`run1/D5-write-cut-after-2s.json`): Studio answered before the cut every time, all three landed, readback 126 ms. "Answered but not received" doesn't happen at 2 s; the cut-at-send case (D4) is the real one.
- **D6, timings** (`run1/D6-timings.json`): new child 114 ms; server back on 436 ms; reopened place 439 ms; readbacks 111–211 ms. The 20 s recovery budget is ample; kept.
- Also seen: `list_roblox_studios` listed two `studio_id`s with one Studio running and no place open (NOTES.md). No rule change: `connect` already asks (§13.1); stage 6 should watch for it.
