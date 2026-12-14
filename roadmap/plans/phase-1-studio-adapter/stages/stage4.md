# Stage 4 · Luau write templates and property writes

- **End-user goal:** code can change one instance's properties and get back exactly which changes landed, a conflict (`stale_revision`) when someone else changed them since the read, a partial failure when a step fails mid-way, and `unknown` when it can't tell whether a change reached Studio.
- **Validation:** `cargo test -p betterstudio-adapter-studio --locked write::` passes against the fake server for every outcome below, and every result it builds passes `OperationResult::validate()` (0005 R1–R12).
- **Testing layer:** AUTONOMOUS for the Rust side. The fake server can't run Luau, so it answers the template with canned JSON; whether the Luau itself does what the canned JSON claims is proven only in stage 6 (6.2 and 6.3), which is why this stage's completion doesn't claim the template works on Studio.
- **Depends on:** stages 1–3.

---

## Phase 4.1 · Luau templates and safe parameters

**Goal:** the write template exists as a versioned `.luau` file, and agent input can only reach it as data.

**Deliverables:**
- `adapters/studio/luau/set_properties.luau`, compiled in with `include_str!`: in one chunk with no yields, it decodes its parameters with `HttpService:JSONDecode`, finds the instance by path and checks its class (0.2 found Luau can't read `UniqueId`, so the adapter checks `uniqueId` with `inspect_instance` before sending and in the readback after, as 0007 rule 8 says), refuses if more than one instance matches the path, compares each written property's live value with the baseline, and if any differs returns `{conflict: [...]}` and changes nothing; otherwise opens a `ChangeHistoryService:TryBeginRecording` recording, applies each property in order under `pcall`, stops at the first failure, reads each applied property back, closes the recording (commit if anything applied, cancel otherwise), and returns `{steps: [{property, status: "applied"|"failed"|"not_run", readback, error?}], recording: ...}` as JSON
- `adapters/studio/src/luau.rs`: fills the template with parameters as one JSON string literal using a Luau long bracket whose level is longer than any `]=…]` run in the JSON (so no agent string can close it), and parses the template's reply into typed step results; tagged values (`Vector3`, `Color3`, `CFrame`) encoded and decoded in one place, numbers compared as Luau compares them (0.2's `history-probe` float precision note)
- A template version constant, sent in the chunk and returned in its reply, checked by the parser

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked luau::`
- *Expected:* the filled template contains the parameters only inside the long bracket (a test feeds hostile strings: `]]`, `]==]`, `"); os.exit()`, newlines, NUL is refused before filling); round trip of every tagged value; a reply with the wrong template version, missing fields or extra steps is refused as `internal` with the text attached; the template text contains no `wait`, `task.wait`, `spawn`, `task.spawn`, `delay` or `coroutine` (a test greps it).
- *Pass signal:* `test result: ok`.

**Completion criteria:**
- [x] Tests pass
- [x] No function builds Luau by formatting agent input into code (review: `grep -n "format!" adapters/studio/src/luau.rs` shows only the long-bracket fill)
- [x] The report states plainly that the template has not run on Studio yet

**Status:** [x]

**Notes:** PASS, e1a562c: luau:: 9 passed (hostile strings stay inside the long bracket, NUL refused, no yields in the template); the only format! is the long-bracket fill. The Luau itself runs on Studio only in stage 6.

---

## Phase 4.2 · Property writes: conflict, partial failure, unknown, readback

**Goal:** `set_properties` turns the template's reply, timeouts and disconnects into a result with the right status, change states, revisions and errors.

**Deliverables:**
- `adapters/studio/src/write.rs`: `set_properties(studio_id, path, unique_id, changes, expected_revision, dry_run)`:
  - no baseline for the instance in this run → `failed`, `stale_revision`, "read it first", nothing sent
  - `expected_revision` given and not the current revision → `failed`, `stale_revision`, nothing sent
  - dry run → every change `planned`, nothing sent but a read-only check that the instance and properties exist (or no call at all, as 0007 says)
  - template reply `conflict` → `failed`, `stale_revision` naming the properties that moved, baseline refreshed from the reply, revision moved on
  - all steps applied → each change `synced`, acknowledgement `destination`; then an independent `inspect_instance` read: properties that read back as written become `verified` with acknowledgement `readback`; one that doesn't stays `synced` with a warning; `revision_after` set
  - step k fails → `partially_applied` with steps before k `synced`, k and later `planned`, the step's error mapped by 0007 rule 7 (a missing property is `invalid_request`), `revision_after` set (something landed and was acknowledged)
  - first step fails → `failed`, all `planned`
  - timeout or `not_connected` after the call was sent → every change `unknown`, error `timeout` or `not_connected`, no `revision_after` (R12), baseline marked stale so the next write needs a fresh read
  - `not_connected` before the call was sent → `failed`, all `planned`, `retriable`
- Every result built here is checked with `validate()` in its test

**Test case (Claude-driven):**
- *Setup:* the fake server returns canned template replies per scenario: `write_ok`, `write_conflict`, `write_partial` (step 2 of 3 fails), `write_first_fails`, `write_readback_mismatch`, and `hang` / `die_mid_call` during the write.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked write::`
- *Expected:* each bullet above produces exactly that status, those change states, that error code and the right `revision_before` / `revision_after`; every result passes `validate()`.
- *Pass signal:* `test result: ok`, one named test per bullet (at least 10).

**Completion criteria:**
- [x] Tests pass; every result passes `validate()`
- [x] Partial failure is `partially_applied` plus an error, never its own status or error code (0005 rule 5)
- [x] The full chain passes: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

**Status:** [x]

**Notes:** PASS, 466379f + b0764e8: write:: 18 passed, one test per case (conflict, partial, timeout/lost connection/unreadable answer give unknown with no revision_after, verified readback). Design changes listed in worker-1.3b's report: a conflict drops the baseline (0007 rule 9); 2 inspect_instance + 1 execute_luau per write (0007 cost column updated in b9ae5d9).
