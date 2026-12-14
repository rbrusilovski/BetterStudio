# Stage 5 · The adapter hosted in the daemon

- **End-user goal:** an agent connected to the daemon (through `betterstudio_sdk::client`, as 1.4 and 1.5 will be) can run `studio.probe`, `studio.read` and `studio.set_properties`, and sees each of §23's five failure kinds (capability unavailable, permission denied, not connected, incompatible revision, partial failure) as a different result.
- **Validation:** `cargo test -p betterstudio-core --locked --test studio` passes on Linux with the fake server, and in the PR's CI on `windows-latest` and `macos-latest`, read from the job logs by the boss; the sdk drift test passes with and without `preserve_order`.
- **Testing layer:** AUTONOMOUS. The daemon runs the fake server through `BETTERSTUDIO_STUDIO_MCP`.
- **Depends on:** stages 1–4.

---

## Phase 5.1 · `studio.*` operations in the registry, schemas

**Goal:** the three operations are registered once with full descriptors, and their input and output schemas are generated.

**Deliverables:**
- `core/src/ops.rs` moved to `core/src/ops/mod.rs` in a `mechanical:` commit; `core/src/ops/studio.rs` with `studio.probe`, `studio.read` and `studio.set_properties` as `Handler`s: name, version 1, description, side effects (`read_only`, `read_only`, `changes_project`), duration class (`seconds`), cost note (each names the undo step an `execute_luau` call adds where it does), `needs_editor: true`; inputs refuse unknown fields
- `set_properties` takes the request's `expected_revision` and `dry_run` from the context; changes report `resource` as the instance (a `ResourceId` form 0007 names, such as `studio:<studio_id>:<uniqueId>`)
- The descriptors' schemas generated in a `mechanical:` commit (whatever 1.2's registry already writes to `sdk/schemas/`; nothing hand-edited)

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-core --locked ops:: registry::` and `cargo test -p betterstudio-sdk --locked` and `cargo test -p betterstudio-sdk --locked --features test-preserve-order`
- *Expected:* the registry lists the three new operations with the side effects above; a `read_only` session calling `studio.set_properties` gets `permission_denied` before the handler runs (0006 rule 8); the drift check passes both ways.
- *Pass signal:* all three commands `test result: ok`.

**Completion criteria:**
- [x] Tests pass; schema files generated, not hand-written; the move commit is mechanical
- [x] Descriptors carry cost, duration class, side effects, access and `needs_editor` (§13.3)

**Status:** [x]

**Notes:** PASS, 92368c2 (mechanical move), b6f3855 (mechanical dep), 1d81a7d: core 147 passed incl. registry side effects and permission_denied for a read_only session; gen-schemas: 7 files up to date (no schema change).

---

## Phase 5.2 · Hosted in the daemon: start, shutdown, sync-to-async

**Goal:** the daemon owns one adapter, starts Studio's server only when a `studio.*` operation first needs it, and leaves no server process behind when it stops.

**Deliverables:**
- `DaemonState` holds the adapter (created at daemon start, connected lazily) and the runtime handle the handlers use (PLAN.md Conventions: `Handle::block_on` from the blocking pool, never a second runtime)
- On every daemon stop path (Ctrl-C, SIGTERM, `daemon.shutdown`), the adapter is shut down inside the daemon's existing 10-second drain, and the daemon confirms the child exited before removing the socket (0003 rule 4)
- `daemon.status` gains nothing that starts the server; if it reports Studio at all, it reports only whether the child is running (an optional output field, no version bump)

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-core --locked --test studio lifecycle_`
- *Expected:* a daemon started with the override runs `daemon.status` without starting the fake (the fake writes a marker file when started; it doesn't exist); the first `studio.probe` starts it once; two sessions each running `studio.read` share one child (one marker); after `daemon.shutdown` from a control connection, the fake's process is gone and the daemon exits 0; a fake that ignores stdin closing is killed within the drain.
- *Pass signal:* `test result: ok` locally; CI logs show every `lifecycle_` test in `studio` `ok` on Windows and macOS.

**Completion criteria:**
- [x] Tests pass locally and in CI on both OSes
- [x] No test leaves a daemon or fake server running (drop guards, as 1.2's tests)

**Status:** [x]

**Notes:** PASS on all three OSes: Linux locally (lifecycle_ 5 ok, no leftovers); CI run 49422553893 at cdcfc79, rust (windows-latest) and rust (macos-latest) both success, core --test studio 15 passed on each, 0 FAILED.

---

## Phase 5.3 · End to end: the five failure kinds through the daemon

**Goal:** the roadmap's own test for 1.3: each of §23's five kinds reaches a client as a distinct result.

**Deliverables:**
- `core/tests/studio.rs` (`e2e_` tests), each through a real daemon and `betterstudio_sdk::client`:
  - **capability unavailable:** fake `tool_missing` → `studio.set_properties` `failed`, `capability_unavailable`, details naming `execute_luau` and the contract
  - **permission denied:** a `read_only` session → `studio.set_properties` `failed`, `permission_denied`
  - **not connected:** fake `no_studios`, or a stale `studio_id` (case B text) → `studio.read` `failed`, `not_connected`
  - **incompatible revision:** read, then fake `write_conflict` → `failed`, `stale_revision`; and a wrong `expected_revision` → `failed`, `stale_revision`, nothing sent
  - **partial failure:** fake `write_partial` → `partially_applied`, one change `synced` or `verified`, the rest `planned`, an error naming the failed property
  - plus: a successful read-then-write → `succeeded`, changes `verified`, `revision_after` set; a write during which the fake dies → `failed`, changes `unknown`, no `revision_after`; an idempotent retry of a successful write with the same key returns the first result without a second `tools/call` (0006 rule 10; the fake counts calls)
- Each test asserts the result's status and error code and that `OperationResult::from_json` accepts what the client received

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-core --locked --test studio e2e_`
- *Expected:* every case above as stated; five distinct (status, code) pairs for the five kinds.
- *Pass signal:* `test result: ok` locally; CI logs show every `e2e_` test in `studio` `ok` on Windows and macOS; the boss pastes the five (status, code) pairs into this phase's Notes.

**Completion criteria:**
- [x] Tests pass locally and in CI on both OSes
- [x] The five kinds are five different (status, code) pairs
- [x] Full chain passes: fmt, clippy `-D warnings`, `cargo test --workspace --locked`, sdk tests with `preserve_order`

**Status:** [x]

**Notes:** PASS on all three OSes: Linux locally (15 ok; five distinct (status, code) pairs; boss chain at b9ae5d9 397 passed, 0 failed, 9 ignored live); CI run 49422553893: core --test studio 15 passed on Windows (7.75 s) and macOS (6.21 s).
