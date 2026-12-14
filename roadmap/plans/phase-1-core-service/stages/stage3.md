# Stage 3 · Operation registry, sessions, permissions and dispatch

- **End-user goal:** a request envelope handed to the core gets the right result envelope: the right operation runs, a session that may only read can't change anything, a path outside the project is refused, a dry run changes nothing, and a retried request with the same idempotency key gets the first answer instead of running twice.
- **Validation:** `cargo test -p betterstudio-core --locked dispatch::` passes, including one test per row of the error table in Phase 3.3, and every result the tests receive passes `OperationResult::validate()` (0005 rule 11).
- **Testing layer:** AUTONOMOUS. Everything runs in-process; no socket, no daemon.
- **Depends on:** stages 1 and 2.

---

## Phase 3.1 · Operation registry

**Goal:** every operation is described once, and the description is what both front doors will show and check.

**Deliverables:**
- `OperationDescriptor` in `betterstudio-protocol` (name, version, description, side effects, duration class, cost note, needs interactive editor, input and output schema), registered in the schema registry, `sdk/schemas/operation-descriptor.schema.json` generated (in the same `mechanical:` commit pattern as 2.2)
- `core/src/registry.rs`: a `Registry` you add typed operations to (`Operation` trait or equivalent: typed `Input: DeserializeOwned + JsonSchema` with unknown fields refused, typed `Output: Serialize + JsonSchema`, a descriptor, and a handler that receives a context with the session, the project and its `ProjectRoots`). Adding two operations with the same name and version panics at startup, not at request time. `Registry::list()` returns descriptors sorted by name
- The three 1.2 operations from 0006 rule 9: `daemon.status`, `project.info`, `daemon.shutdown` (the last one only sets a shutdown flag the daemon reads in stage 4)

**Test case (Claude-driven):**
- *Setup:* stage 2 done.
- *Action:* `cargo test -p betterstudio-core --locked registry::`
- *Expected:* tests cover: the three operations are listed with their side effects (`daemon.status` and `project.info` read-only, `daemon.shutdown` `changes_project` or a daemon-level equivalent that 0006 names); a duplicate registration panics; each descriptor's input and output schema is the one `betterstudio_sdk::schemas::input_schema`/`output_schema` would generate (same settings as 0005 rule 9, so 1.5 can hand them to MCP unchanged).
- *Pass signal:* `test result: ok` with at least 4 tests in `registry::` and 0 failed.

**Completion criteria:**
- [x] Tests pass
- [x] Schema file generated, not hand-written; drift check passes
- [x] Every descriptor field §13.3 asks MCP tools to declare (cost, expected duration class, side effects, permissions, interactive editor needed) is present (`git grep -n -i -E "cost|duration|side_effect|needs_editor|access" sdk/protocol/src`)

**Status:** [x]

**Notes:** registry:: → 6 passed. Schema in mechanical 371974a.

---

## Phase 3.2 · Sessions and permission checks

**Goal:** each session has a project, an access level and a scope, and the checks 0006 rule 8 lists happen before any handler runs.

**Deliverables:**
- `core/src/session.rs`: `Session` (a new `SessionId` from a v4 UUID, `ProjectId`, granted access, client name and version, start time) and `SessionTable` (open, look up, close; in memory only)
- `core/src/permissions.rs`: one function that takes a session, a request and a descriptor and returns allowed or a 0005 error: wrong `project` or `session` → `permission_denied`; `read_only` session and a non-read-only operation → `permission_denied`; `irreversible` or `external` side effects → `approval_required`; a `scope` entry that isn't inside the session's scope → `permission_denied`
- Granted access is the lower of asked-for and the project file's `max_access` (a test proves `read_write` asked against `max_access: read_only` gives `read_only`)

**Test case (Claude-driven):**
- *Setup:* Phase 3.1 done.
- *Action:* `cargo test -p betterstudio-core --locked session:: permissions::`
- *Expected:* one test per refusal above, one per allowed path, and the access-capping test; session IDs from two `open` calls differ.
- *Pass signal:* `test result: ok` with at least 8 tests across both modules and 0 failed.

**Completion criteria:**
- [x] Tests pass
- [x] Each refusal's error code is the one 0006 rule 8 names (asserted on `code`, not on the message)

**Status:** [x]

**Notes:** session:: → 5 passed; permissions:: → 11 passed (run as two filters; cargo takes one).

---

## Phase 3.3 · Dispatcher: dry run, idempotency, result validation

**Goal:** one entry point takes raw request bytes and a session and always returns a valid result envelope.

**Deliverables:**
- `core/src/dispatch.rs`: `Dispatcher::handle(&self, session, bytes) -> OperationResult`, in this order: `Request::from_json` (0005 rule 11); look up the operation (`unknown_operation`, or `unsupported_version` when the name exists at another version); permission check (3.2); deserialize `input` into the typed input (`invalid_request`, with serde's message in `details`); idempotency check (0006 rule 10); run the handler (or plan only, for `dry_run`); build the result; `validate()` it. A result that fails `validate()` is never sent: it is replaced by a `failed` result with code `internal` and the violation names in `details`, and the test-only operations prove this
- Idempotency store as 0006 rule 10 says, with the cap as a constructor argument so a test can set it small
- Test-only operations, registered only under `#[cfg(test)]`: one that changes something (records a call count), one that returns an inconsistent result on purpose, one that panics. A handler panic becomes `internal`, and the daemon keeps running
- Tests

**Test case (Claude-driven):**
- *Setup:* Phase 3.2 done.
- *Action:* `cargo test -p betterstudio-core --locked dispatch::`
- *Expected:* one test for each row:

  | Case | Expected result |
  |---|---|
  | Malformed JSON, unknown request field, envelope version 2 | `failed`, `invalid_request` or `unsupported_version` as 0005 names |
  | Unknown operation name; known name, wrong version | `unknown_operation`; `unsupported_version` |
  | Input with an unknown field or a wrong type | `invalid_request` |
  | Read-only session, changing operation | `permission_denied`, handler not called |
  | Approval-needing operation | `approval_required`, handler not called |
  | Path outside the project in the input of a test operation | `path_outside_project` |
  | `dry_run: true` on the changing test operation | `succeeded`, every change `planned`, call count unchanged |
  | Same idempotency key and request twice | second result equals the first, call count 1 |
  | Same key, different request | `invalid_request` |
  | Idempotency store over its cap | the oldest key is forgotten (call count 2 on replay) |
  | Handler returns an inconsistent result | `failed`, `internal`, violation names in `details` |
  | Handler panics | `failed`, `internal`; the next request still works |
  | `project.info` on a good session | `succeeded`, output has the project ID and roots |

- *Pass signal:* `test result: ok` with at least 13 tests in `dispatch::` and 0 failed, and a helper in the tests asserts `validate()` passes on every result received.

**Completion criteria:**
- [x] Tests pass, one per table row
- [x] No code path returns a result without `validate()` (`git grep -n "OperationResult" core/src/dispatch.rs` reviewed by the boss)
- [x] Full chain passes: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

**Status:** [x]

**Notes:** dispatch:: → 22 passed. Boss full chain: fmt OK, clippy -D warnings clean, workspace 166 passed 0 failed, sdk preserve_order 22 passed.
