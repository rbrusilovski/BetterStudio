# Stage 3 · Error map, capability probe and reads

- **End-user goal:** code can ask what Studio can do right now (which Studios are open, their build, which operations work), read an instance's properties and get a revision for it, and gets one named failure kind for every reply Studio's server has been seen to give.
- **Validation:** `cargo test -p betterstudio-adapter-studio --locked` passes, with one contract test per recorded reply text (0.2 cases A–G and the 0.6 Windows failures), and a probe and read against the fake server return the shapes 0007 rule 12 describes.
- **Testing layer:** AUTONOMOUS. Real Studio's replies are re-recorded in stage 6, and a changed text there sends this stage's map back for a fix.
- **Depends on:** stages 1 and 2.

---

## Phase 3.1 · Error map: five kinds, one module

**Goal:** every failure the adapter can meet becomes exactly one 0005 error, in one module.

**Deliverables:**
- `adapters/studio/src/errors.rs`: one function from (tool, `isError`, reply text or transport error) to an `OperationError` with the code 0007 rule 7 gives, the raw text in `details.studio_text` and never in `message`; `retriable` set as 0007 says (for example `not_connected` after a restart: yes; unknown text: no)
- Reads don't trust `isError` alone (0.2 case D: `isError: false` with "Could not find any instances")
- One test per fixture reply: `fixture_reply_<case>` asserting the code, so a changed Studio text fails a named test

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked errors::`
- *Expected:* A (no Studios) → `not_connected`; B and B-followup (stale `studio_id`) → `not_connected`; C (made-up id) → `not_connected`; D (missing path) → `invalid_request` (input error, resource named); E (missing property) → `invalid_request`; F (Luau runtime error mid-way) → the template's own per-step result decides (stage 4), the raw text alone → `capability_unavailable` with the text attached; G (binary missing) → `not_connected`; an unseen text → `capability_unavailable` with the text attached; a timeout → `timeout`.
- *Pass signal:* `test result: ok` and one named test per case in the output (`grep -c fixture_reply_` on the test output ≥ 9).

**Completion criteria:**
- [x] Tests pass; one per recorded reply
- [x] No other module builds an `OperationError` from a Studio reply (`grep -rn "ErrorCode::" adapters/studio/src | grep -v errors.rs` shows only codes BetterStudio raises itself, each listed in the report)

**Status:** [x]

**Notes:** PASS, f55c6e5: errors:: 16 passed, 13 fixture_reply_* tests; no ErrorCode:: outside errors.rs.

---

## Phase 3.2 · Capability probe

**Goal:** one call that says what Studio can do right now, without changing anything but the one undo step a `version()` read costs.

**Deliverables:**
- `adapters/studio/src/probe.rs`: `probe(studio_id: Option<&str>)` returning the server's name and version, the `ContractReport`, the Studio instances from `list_roblox_studios` (id, name, mode), and per adapter operation `ready`, `unavailable` (with the reason: contract, OS, no Studio) or `needs_approval`; with a `studio_id`, also that Studio's build from `execute_luau` `return version()`, place name, whether it's the edit data model, and whether `Workspace.BetterStudioFixture` reads a `fixture-place/` version (so tests and 1.4 can tell a fixture copy)
- The probe never fails as a whole because one part failed: each part carries its own error (§13.6, reads keep working)

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked probe::`
- *Expected:* `normal` with no id: instances listed, every operation `ready`, no `execute_luau` call made (the fake counts calls); with an id: the build string from the fake's `version()` reply; `no_studios`: instances empty, operations that need a Studio `unavailable`, the probe itself `Ok`; `tool_missing`: `studio.set_properties` `unavailable` with reason `contract`; Linux without the override: everything `unavailable` with reason `os`.
- *Pass signal:* `test result: ok`, and the report pastes one probe output as JSON.

**Completion criteria:**
- [x] Tests pass
- [x] Probe without `studio_id` sends no `execute_luau` (asserted by the fake's call count)

**Status:** [x]

**Notes:** PASS, cd4e754: probe:: 2 unit + 6 integration ok; no studio_id means 0 execute_luau calls (fake log count).

---

## Phase 3.3 · Reads, baselines, revisions and ambiguity

**Goal:** reading an instance records what it looked like and gives it a revision a later write can check against.

**Deliverables:**
- `adapters/studio/src/read.rs`: read by `studio_id` and path (and optionally the property names wanted) with `inspect_instance`; detect more than one instance at the path with `search_game_tree` (the fixture's `Workspace.FixtureLab.Twins`) and refuse as ambiguous (`invalid_request`, both matches' `uniqueId`s in `details`); return path, class, `uniqueId`, properties and the revision
- `adapters/studio/src/revisions.rs`: the per-`(studio_id, uniqueId)` baseline and counter, the revision string form from 0007 rule 9 (a `Revision` from `betterstudio-protocol`), and the rules that drop baselines (a `studio_id` the server no longer lists, a timed-out write on that instance)
- A re-read that finds different values than the baseline (someone else changed it) records the new values and moves the revision on, and says so in the read's output (`changed_since_last_read: true`)

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked read:: revisions::`
- *Expected:* first read → a revision and a baseline; same values again → same revision; changed values (the fake's scenario) → a new revision and `changed_since_last_read`; Twins → ambiguous refusal naming two ids; a `studio_id` dropped from `list_roblox_studios` → its baselines gone, and a later read of the same `(studio_id, uniqueId)` gets a revision that equals none it had before in this run; revisions from two adapter instances (two daemon runs) never compare equal; every revision string passes `Revision`'s own parse.
- *Pass signal:* `test result: ok`.

**Completion criteria:**
- [x] Tests pass
- [x] Nothing is written to disk (revisions are in memory until 1.8)
- [x] The full stage 1–3 chain passes: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

**Status:** [x]

**Notes:** PASS, ec23ed7: read:: and revisions:: 6 unit + 10 integration ok; nothing written to disk. Boss re-ran the chain: fmt OK, clippy OK, cargo test --workspace --locked 350 passed 0 failed; sdk tests with test-preserve-order pass.
