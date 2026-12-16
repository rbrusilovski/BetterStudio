# Stage 2 · Daemon-side additions

- **End-user goal:** any client of the daemon can ask it for every registered operation with its schemas, and for what it knows about a project's sync, and the daemon can be started from a library call, so the CLI's `betterstudio daemon run` and `betterstudio-daemon run` are the same code.
- **Validation:** `cargo test -p betterstudio-core --locked` passes on Linux here and on Windows and macOS in CI, including a daemon test that calls `daemon.operations` and `sync.status` through a real channel connection; `betterstudio-daemon` still passes every 1.2 lifecycle test unchanged.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI).
- **Depends on:** stage 1.

---

## Phase 2.1 · Daemon entry point in the core library (mechanical move)

**Goal:** `serve()`, `stop_signal()` and the runtime setup move from `core/src/bin/betterstudio-daemon.rs` into a public `betterstudio_core::daemon` module, and the binary becomes a thin caller.

**Deliverables:**
- `core/src/daemon.rs` with `pub fn run() -> ExitCode` (or the closest shape that keeps the binary's behaviour, exit codes and log lines byte for byte), exported from `core/src/lib.rs`
- `core/src/bin/betterstudio-daemon.rs` keeps only argument parsing and usage text, and calls `betterstudio_core::daemon::run()`
- One commit starting `mechanical:` (a move with no logic change); a follow-up `1.4:` commit only if the move needs a signature change, explained in its message

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo test -p betterstudio-core --locked --test daemon` and `git show --stat <sha>` for the move commit.
- *Expected:* every existing daemon lifecycle test passes unchanged (same count as on `main`); the move commit touches only the two files and `lib.rs`.
- *Pass signal:* `test result: ok` with the same number of passed tests as `main` (the worker states both counts), and `git diff main -- core/tests/` is empty.

**Completion criteria:**
- [x] Test passes with the same count as `main`
- [x] No test file changed; usage text and exit codes unchanged
- [x] Move commit is `mechanical:`

**Status:** [x]

**Notes:** PASS: `cargo test -p betterstudio-core --locked --test daemon` 20 passed on d326e0f and after 293a02d; `git show --stat 293a02d` touches only core/src/bin/betterstudio-daemon.rs, core/src/daemon.rs, core/src/lib.rs.

---

## Phase 2.2 · `daemon.operations`

**Goal:** a read-only operation that returns every registered operation's descriptor with its generated input and output schemas, on project sessions and on control connections.

**Deliverables:**
- `daemon.operations` v1 registered in `core/src/ops/mod.rs` as 0008 rule 11 says: side effects `read_only`, duration `instant`, no editor; input `{}` (unknown fields refused); output a list, sorted by name then version, of `{descriptor, input_schema, output_schema}` taken from the registry (the same schemas 0006 rule 9 generates, unchanged, so 1.5 can hand them to MCP; `sdk/tests/mcp_compat.rs` already checks they suit MCP)
- Test-only operations stay out of the list in a normal daemon (they're registered only in tests, 0006 rule 9)
- Any new protocol type its output needs, with a generated schema in a separate `mechanical:` commit
- Unit tests in `core/src/ops/` and a daemon test in `core/tests/daemon.rs` that opens a session and a control connection and calls it from each

**Test case (Claude-driven):**
- *Setup:* a test daemon on its own `BETTERSTUDIO_DAEMON_ADDR`, as 1.2's tests start one.
- *Action:* `cargo test -p betterstudio-core --locked operations`
- *Expected:* from a session and from a control connection, the result is `succeeded` and lists exactly the builtin operations (`daemon.operations`, `daemon.shutdown`, `daemon.status`, `project.info`, `studio.probe`, `studio.read`, `studio.set_properties`, and `sync.status` once Phase 2.3 adds it to the same literal list), each with a non-empty input and output schema, and each schema equals the registry's own for that operation.
- *Pass signal:* `test result: ok`, and the test asserts the operation-name list and schema equality (not only a count).

**Completion criteria:**
- [x] Test passes; the list names every builtin operation and nothing else
- [x] Works on a control connection and a project session; a `read_only` session may call it
- [x] `cargo run -p betterstudio-sdk --bin gen-schemas` leaves the tree clean after the schema commit

**Status:** [~]

**Notes:** PASS. Linux: `cargo test -p betterstudio-core --locked operations` lib 8, e2e 2. CI run 49687252974 at 5b7e371: rust (windows-latest) and rust (macos-latest) both show e2e_daemon_operations_lists_every_builtin_from_a_session_and_a_control_connection ... ok and the ops::tests units ok, 0 FAILED.

---

## Phase 2.3 · `sync.status`

**Goal:** a read-only operation that reports a project's sync state as far as the daemon knows it today, without claiming anything §23 forbids.

**Deliverables:**
- A read-only accessor on the Studio adapter (for example `Adapter::tracked(studio_id) -> Vec<TrackedSummary>`: path, class, `uniqueId`, current revision, whether a baseline is held), touching no Studio and starting no child process; no other adapter change
- `sync.status` v1 in `core/src/ops/` (a new `sync.rs`, or with `studio.rs`; 0008 rule 11 decides): side effects `read_only`, duration `instant`, needs a project session (refused on a control connection with `permission_denied`), no editor; input `{studio_id?}`; output: the project ID, the `studio_id` asked about (or none), the adapter's tracked instances for it with revisions, and a `scripts` section that reads `{"state": "not_available", "reason": "script sync arrives in roadmap 1.6"}`
- It never starts `StudioMCP`, never calls Studio and never reports a change as `synced` or `verified`
- Unit tests, and a test in `core/tests/studio.rs` with the fake server: after `studio.read` of `Workspace.FixtureLab.RoundTrip` and one `studio.set_properties`, `sync.status` lists that instance with the write's `revision_after`; with no reads it lists nothing; and the fake server's call log shows `sync.status` made no call

**Test case (Claude-driven):**
- *Setup:* a test daemon with `BETTERSTUDIO_STUDIO_MCP` pointing at the fake server, as 1.3's `core/tests/studio.rs` does.
- *Action:* `cargo test -p betterstudio-core --locked sync_status`
- *Expected:* the cases above; the fake server's log shows no call made by `sync.status`.
- *Pass signal:* `test result: ok`, with the revision equality and the zero-call count asserted.

**Completion criteria:**
- [x] Test passes on Linux; CI's Windows and macOS jobs pass the same tests
- [x] The adapter change is read-only and starts nothing (checked by the zero-call assertion and by `git diff main -- adapters/studio/src` showing only the accessor and its test)
- [x] `scripts` is `not_available`; no field says `synced` or `verified`

**Status:** [~]

**Notes:** PASS. Linux: lib 4, tests/studio.rs 3. CI run 49687252974 at 5b7e371: Windows and macOS logs show e2e_sync_status_after_a_read_and_a_write_reports_the_writes_revision_without_calling_studio, _is_refused_on_a_control_connection, _lists_nothing_before_any_read_and_starts_no_server ... ok; 0 FAILED.
