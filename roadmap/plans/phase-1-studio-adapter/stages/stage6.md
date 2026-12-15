# Stage 6 · Live Studio runs on macOS and Windows

- **End-user goal:** Rik and Tay have seen the adapter connect, probe, read, write, conflict and recover on a real Studio on macOS and on Windows, on fixture copies, with the evidence saved in this plan's `evidence/` folder; and decision 0001 rule 8's first tests (Windows smoke run, check-then-write atomicity, undo cost, offline behaviour, player-input tools in a playtest) have answers.
- **Validation:** every live test passes on both OSes, the contract snapshot matches each OS's live tool list (or a person-approved snapshot update is committed), and each re-recorded error text maps to the same code as its stage 3 fixture.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 6.2 needs Rik at his Mac with Studio open; Phase 6.3 needs someone at a Windows machine with Studio (Tay, or Rik). Each run has two hands-on steps a test can't do: editing a property in Studio while the atomicity test runs, and turning the network off for the offline case. Phase 6.1 is autonomous.
- **Depends on:** stages 1–5.

---

## Phase 6.1 · Live tests written

**Goal:** the live tests exist, compile in CI, and are skipped there.

**Deliverables:**
- `adapters/studio/tests/live.rs`, every test `#[ignore = "needs live Studio"]`, sharing a guard that probes first and refuses (fails with a clear message) unless the Studio chosen by `BETTERSTUDIO_LIVE_STUDIO_ID` (or the only Studio whose place name starts `fixture-run-`) is a fixture copy whose marker reads `fixture-place/1`. Each test writes its evidence JSON to `BETTERSTUDIO_EVIDENCE_DIR` (required; the test fails if unset), with Studio ids replaced by `<studio-id>` and no user names or home paths. Tests:
  - `live_smoke`: connect, probe (build, contract report), read `Workspace.FixtureLab.RoundTrip`, write `Transparency`, read back, restore; 10 cycles with timings (0.2's round trip)
  - `live_contract`: the live tool list against the snapshot; on a mismatch writes the diff and the regenerated snapshot to the evidence folder (never to `contract/`) and fails
  - `live_error_texts`: re-records cases C (made-up id), D (missing path), E (missing property) and F (template step failure on a property that doesn't exist, mid-way) and checks each maps to the stage 3 code
  - `live_twins`: `Workspace.FixtureLab.Twins.Twin` is refused as ambiguous
  - `live_partial_and_conflict`: a three-property write whose second property doesn't exist → `partially_applied`, first property restored after; read, change the property through a second `execute_luau` call standing in for another writer, then write → `stale_revision`, nothing applied
  - `live_atomicity` (hands-on): the test sends, through its own `rmcp` client (see the player-input probe), a copy of the template with a 3-second busy loop (no yield) between the baseline check and the apply, prints "edit RoundTrip.Transparency in Studio now", and records what Studio did with the person's edit (expected: Studio is unresponsive during the chunk and the edit lands after it, so the write is not interleaved); then reads back
  - `live_undo_cost`: counts undo waypoints added by one probe-with-build, one read and one write (`ChangeHistoryService` state before and after, and the person presses Undo once in Studio and reports what it undid, recorded by the boss)
  - `live_offline` (hands-on): with the network off, `live_smoke`'s first cycle; records which calls worked
  - `live_player_input_probe`: 0001 rule 8's probe. It opens its own `rmcp` client to `StudioMCP` inside the test file (Studio's server takes several clients, 0.2's concurrency run), so the adapter's allowlist stays closed and no product code can reach these tools; 0007 names this as the one test-only exception. It starts a playtest on the fixture, sends one key press with `user_keyboard_input` toward the door's ProximityPrompt and reads `OpenCount`, stops the playtest whatever happens; records what the input tools did. It never saves.
- `adapters/studio/tests/LIVE.md`: the exact steps for a person, per OS: copy the fixture, open the copy, turn on the MCP server, set the environment, run `cargo test -p betterstudio-adapter-studio --locked -- --ignored --test-threads=1`, do the two hands-on steps when prompted, what to send back

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked` (live tests must show as ignored) and `cargo test -p betterstudio-adapter-studio --locked -- --ignored live_smoke` with no Studio and no override (must fail fast with the guard's message, not hang).
- *Pass signal:* the first prints `test result: ok` with the live tests counted as ignored; the second fails within 30 s with the guard's message.

**Completion criteria:**
- [x] Live tests compile and are ignored by default; CI skips them
- [x] The guard refuses a non-fixture place (unit-tested with a fake that reports another place name and no marker)
- [x] `LIVE.md` covers macOS and Windows; nothing in it saves, publishes or uploads

**Status:** [x]

**Notes:** PASS, 72e325a: live.rs 9 tests #[ignore = "needs live Studio"] plus 2 guard tests against the fake; with no Studio the live run fails at once with a reason, no hang. Runbook: adapters/studio/tests/LIVE.md.

---

## Phase 6.2 · Live run on macOS (Rik)

**Goal:** every live test passes on Rik's Mac against a fixture copy.

**Deliverables:** `roadmap/plans/phase-1-studio-adapter/evidence/macos-<date>/` with every test's JSON, the cargo output, the Studio build, and Rik's notes for the two hands-on steps; committed by the boss in a `plan:` commit.

**Test case (Claude-driven, handed to a person):**
- *Setup:* the boss sends Rik `LIVE.md`'s macOS steps and the branch to check out (or starts a Remote Control session on Rik's Mac to run the commands once Rik has the fixture copy open and the MCP server on).
- *Action:* `BETTERSTUDIO_EVIDENCE_DIR=<dir> cargo test -p betterstudio-adapter-studio --locked -- --ignored --test-threads=1`
- *Expected:* every live test `ok`; atomicity: the edit lands after the chunk; undo cost recorded; offline: which calls worked is recorded (a failure here is a finding for 0007's revisit list, not a test failure, unless the adapter hangs or misreports the kind).
- *Pass signal:* cargo prints `test result: ok` with 0 failed for the ignored set, and the evidence folder has one JSON per test.

**Completion criteria:**
- [x] All live tests pass, or each failure has gone back to the owning worker, been fixed, and the failing test re-run green
- [x] Evidence committed; no Studio id, user name or home path in it
- [x] A contract or error-text change found here is handled as Stage 6's Validation says, with Rik's OK for a snapshot update

**Status:** [x]

**Notes:** PASS (run 2, 2c009e7): 8 passed + live_offline passed on Studio 0.750.0.7502041; evidence/macos-2026-12-14-run2/. Run 1 (evidence/macos-2026-12-14-run1/) failed: TryBeginRecording nil inside execute_luau; live check showed Studio's per-call Assistant recording; fixed by worker-1.3b (9576b71, 1f9fc45, 0007 amended 2c009e7) with Rik's approval. One Undo reverts a whole write; edit lands after the 3 s chunk. Run 3 (32c538f, evidence/macos-2026-12-15-run3/): 10/10 incl. live_template_conflict (found_by template) and live_typed_values (Vector3, Color3, rotated CFrame, enum, twice); live_atomicity INCONCLUSIVE (prompt missed, no person's edit), run 2 covers it; since e5792ff live_atomicity fails when no edit lands.

---

## Phase 6.3 · Live run on Windows

**Goal:** the same on Windows, with the default `cmd.exe /c mcp.bat` launch (no override), which is 0001 rule 8's Windows smoke run.

**Deliverables:** `evidence/windows-<date>/`, as 6.2, plus the launch command the probe used.

**Test case (Claude-driven, handed to a person):**
- *Setup:* the boss sends `LIVE.md`'s Windows steps to whoever has Windows (ask Rik who), PowerShell, from the repo root.
- *Action:* `$env:BETTERSTUDIO_EVIDENCE_DIR = "<dir>"; cargo test -p betterstudio-adapter-studio --locked -- --ignored --test-threads=1`
- *Expected:* as 6.2; the contract matches Windows' tool list (0.6 recorded a different set from macOS's, so the snapshot must hold for both).
- *Pass signal:* `test result: ok`, 0 failed, one JSON per test.

**Completion criteria:**
- [ ] All live tests pass on Windows (or failures fixed and re-run green)
- [ ] The default launch was used (no `BETTERSTUDIO_STUDIO_MCP`), shown in the probe evidence
- [ ] Evidence committed; no Windows user name in it

**Status:** [ ]

**Notes:**
