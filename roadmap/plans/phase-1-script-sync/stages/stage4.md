# Stage 4 · Studio side: readback and the integration check

- **End-user goal:** BetterStudio can read a script's source back from Studio, tell whether it matches the file under 0009's comparison rule, and tell whether the script is in place, with the class its file name implies, and enabled, using only tools already on 0007's allowlist and adding nothing to Studio's undo history.
- **Validation:** `cargo test -p betterstudio-adapter-studio --locked` passes on Linux here and on Windows and macOS in CI, against the fake Studio server with its new script store; every new reply shape Stage 2 recorded has a test in `errors.rs`' style; 1.3's tests pass unchanged.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI; real Studio in stage 6).
- **Depends on:** stage 1, and stage 2 (Phase 2.3's findings decide the readback tool, the reply parser and the comparison rule).

---

## Phase 4.1 · Read a script's source back from Studio

**Goal:** an adapter function that returns a script's source as Studio holds it, or exactly one 0005 error.

**Deliverables:**
- `adapters/studio/src/scripts.rs`: `read_script_source(studio_id, path) -> Result<ScriptSource, OperationError>` using the tool 2.3 chose (default `script_read` with `should_read_entire_file: true`), parsing the reply into raw text exactly as D1 found it (line-number prefixes or headers stripped only if D1 shows them), and checking path ambiguity the same way `studio.read` does (0007 rule 8)
- Every reply Stage 2 recorded (missing path, non-script, ambiguous, not connected) mapped in `errors.rs`, with each recorded reply copied (scrubbed) into `adapters/studio/tests/fixtures/replies/` and a test per reply; raw text only in `details.studio_text` (0007 rule 7, R27)
- The contract check (0007 rule 5) now lists the readback tool as used by the new function, so a missing or changed `script_read` turns off only script readback (`capability_unavailable`, reason `contract`)
- No new `studio.*` operation (the sync operations call this function), and no `execute_luau`

**Test case (Claude-driven):**
- *Setup:* the fake server (after 4.3's script store exists, or replies served from the recorded fixtures before then).
- *Action:* `cargo test -p betterstudio-adapter-studio --locked scripts`
- *Expected:* a fixture script's source comes back byte-equal to what the fake holds (CRLF and trailing-newline cases included); each recorded failure reply gives its mapped error code; a contract snapshot without `script_read` gives `capability_unavailable` with reason `contract` while `studio.read` still works.
- *Pass signal:* `test result: ok`, with one named test per recorded reply.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] `git grep -n execute_luau adapters/studio/src/scripts.rs` prints nothing
- [x] Every Stage 2 reply file has a test

**Status:** [x] PASS (boss re-ran Linux: 611 passed; CI run 49760773093 green on Windows and macOS)

**Notes:**

---

## Phase 4.2 · Integration check

**Goal:** a function that says whether a script is where the mapping says, with the expected class and run context, and enabled.

**Deliverables:**
- `scripts.rs`: `check_integration(studio_id, path, expected_class, expected_run_context) -> Integration` using `inspect_instance` (properties as D5 found them): `Integrated`, or `NotIntegrated { reason }` with reasons `missing`, `wrong_class { found }`, `wrong_run_context { found }`, `disabled`; never an error for a script that simply isn't integrated
- The `set_properties` refusal message for `Source` and `LinkedSource` updated to name `sync.write_script` (0009's 0007 amendment), with `details.reason` unchanged and its existing tests updated only in the message they assert

**Test case (Claude-driven):**
- *Setup:* the fake server holding an enabled `Script`, a disabled `Script`, a `ModuleScript`, and a `LocalScript` at a path the mapping expects to be a `Script`.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked integration`
- *Expected:* `Integrated`; `disabled`; `Integrated` (a ModuleScript has no `Enabled`); `wrong_class { found: "LocalScript" }`; a missing path gives `missing`.
- *Pass signal:* `test result: ok`, with an assertion per case; the `script_source_until_1_6` tests still assert that reason code.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] `details.reason` for the `Source` refusal unchanged
- [x] No 1.3 test removed or weakened (`git diff origin/main --stat -- adapters/studio/tests` shows additions, and changed assertions only on the refusal message)

**Status:** [x] PASS (boss re-ran Linux: 611 passed; CI run 49760773093 green on Windows and macOS)

**Notes:**

---

## Phase 4.3 · Fake server: scripts and a fake sync tool

**Goal:** the fake Studio server can hold scripts and act like Script Sync or Rojo, so every later test runs the whole file-to-Studio path without Studio.

**Deliverables:**
- In `adapters/studio/tests/support/fake_studio_mcp.rs`: script instances (path, class, run context, enabled, source) that `inspect_instance` and `script_read` answer in the shapes Stage 2 recorded
- A fake sync tool: when `FAKE_STUDIO_SYNC` names a project folder and mapping file (a small JSON the test writes: Studio path to file path), each `script_read` first copies the mapped file's current bytes into that script's source, so a file written on disk "reaches Studio" on the next read; scenarios `sync_delay_ms=<n>` (a file change becomes visible only `n` ms after its modification time), `sync_never` (Studio never gets file changes), `studio_edit=<path>` (that script's Studio source differs from the file, as if a person typed in Studio), and `script_read_missing` (the tool is absent from the tool list)
- Tests of the fake itself (it is test code, but stage 5's tests depend on it behaving)

**Test case (Claude-driven):**
- *Setup:* a temporary project folder and a fake server started with `FAKE_STUDIO_SYNC`.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked fake_sync`
- *Expected:* after writing a file, `read_script_source` returns the new bytes; with `sync_delay_ms=500` it returns the old bytes before 500 ms and the new after; with `sync_never` always the old; with `studio_edit` the edited text.
- *Pass signal:* `test result: ok`, with a timing assertion that tolerates CI jitter (old before 400 ms, new by 2 s).

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] No copy of the fake server elsewhere; `core` and `sdk/cli` reuse it the way 1.3 and 1.4 do
- [x] The fake never reads a file outside the folder the test names

**Status:** [x] PASS (boss re-ran Linux: 611 passed; CI run 49760773093 green on Windows and macOS)

**Notes:**
