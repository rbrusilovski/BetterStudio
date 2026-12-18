# Stage 3 · Conflicts: one report, and a way through for scripts

- **End-user goal:** an agent that hits a conflict is told, in one shape for every operation, what it expected, what is there now, why they differ and which read to run next; and an agent stuck behind a script that differs in Studio can see both sides and resolve it, without BetterStudio ever overwriting what nobody has seen.
- **Validation:** every `stale_revision` the daemon can send, in `studio.set_properties` and `sync.write_script`, carries a `details` object that parses as the conflict report, with the reason 0010 names for that path, shown by one test per path against the fake server; an agent following `next` and then writing with the new revision (or `expected_studio_revision`) succeeds; and a write still refuses if either side moved after the read.
- **Testing layer:** AUTONOMOUS (Windows and macOS through CI).
- **Depends on:** stage 1.

---

## Phase 3.1 · The conflict report type (protocol)

**Goal:** one typed conflict report every operation uses.

**Deliverables:**
- In `sdk/protocol/src/` (beside `Error`): `ConflictReport` and its `ConflictReason` enum, as 0010 defines them (resource, reason, expected and current revision, per-property baseline and live values, script revisions, `next` as an operation name with its input), with constructors and a `ConflictReport::from_details(&Value)` that a front door or test uses to read one back; nothing in it can hold script text (a test serialises each variant and checks the field list)
- The schema `sdk/schemas/conflict-report.schema.json` from `gen-schemas`, in a `mechanical:` commit
- A short section in the protocol crate's docs (or `docs/` page 0010 names) on reading a conflict

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo test -p betterstudio-protocol --locked conflict`; `cargo run -p betterstudio-sdk --bin gen-schemas && git status --porcelain sdk/schemas/`.
- *Expected:* round-trip and field-list tests pass; the schema exists and regenerating changes nothing.
- *Pass signal:* `0 failed`, and `git status --porcelain sdk/schemas/` prints nothing after the second `gen-schemas` run.

**Completion criteria:**
- [x] Test passes
- [x] The schema commit is `mechanical:` and holds only generated files
- [x] No new error code, status or change state (0005)

**Status:** [x]

**Notes:**

---

## Phase 3.2 · Every `stale_revision` fills the report

**Goal:** no conflict leaves the daemon without its report.

**Deliverables:**
- `adapters/studio/src/` (`errors.rs`, `write.rs`, `revisions.rs`): each of 0007 rule 7's `stale_revision` rows builds a report: no baseline (`no_baseline`, or `daemon_restarted` when `expected_revision`'s run part isn't this run's), `expected_revision` differs (`revision_moved`, with the current revision), the template's step 2 found other live values (`values_changed`, with each written property's baseline and live value, from the template's answer), the instance recreated or its class changed (`revision_moved`, naming what changed); `next` is `studio.read` with the same `studio_id`, `path` and properties
- `core/src/ops/sync/write.rs`: 0009 rule 9's refusals build a report: `file_changed` (expected versus current file revision), `studio_differs` and `studio_has_script` (with the file's revision and Studio's text revision, never the text); `next` is `sync.read_script` with the path
- One test per path, against the fake server's existing scenarios (`write_conflict`, `changing_values`, `write_recreated`, `write_class_changed`, `studio_edit`, `studio_edit_at`), asserting the reason and that `ConflictReport::from_details` reads it; one test that a revision from another run gives `daemon_restarted`
- A check in the dispatch path (debug builds and tests) that every sent `stale_revision` error's `details` parses as a report, so a new conflict path can't forget it

**Test case (Claude-driven):**
- *Setup:* the fake server through `BETTERSTUDIO_STUDIO_MCP`.
- *Action:* `cargo test --workspace --locked conflict_report`.
- *Expected:* one passing test per path listed above.
- *Pass signal:* `0 failed`, and the test names listed in the report cover every reason in `ConflictReason` except `in_doubt` (stage 4).

**Completion criteria:**
- [x] Test passes
- [x] `git grep -n "StaleRevision" adapters core` shows every construction site goes through the report's constructors
- [x] No script text, Studio reply text or home path in any report (a test greps a serialised report from a `studio_differs` case for the script's first line)

**Status:** [x]

**Notes:**

---

## Phase 3.3 · Resolving a script conflict: `sync.read_script`, `expected_studio_revision`

**Goal:** an agent can see both sides of a script conflict and write past it on purpose, and only on purpose.

**Deliverables:**
- `core/src/ops/sync/read.rs`: `sync.read_script` v1, `read_only`, duration `seconds`, input `{path, studio_id?}` (front doors fill `studio_id` as for `sync.check`, 0009 rule 12, amended in 0010), output: the file's text and revision (or absent), Studio's normalised text and Studio text revision `studio:sha256:<hex>` (or `not_checked` with a reason), and `relation`: `equal`, `behind` (0009 rule 8), `differs` or `missing_in_studio`. Calls `script_read` only (no `execute_luau`, no undo waypoint). Same path checks and mapping rules as `sync.check`; a file over 0009's size cap is refused, not cut
- `sync.check` v2 adds `studio_text_revision` to each file it read from Studio (v1 removed, as 0008 rule 13 does for a newer version)
- `sync.write_script` v2: optional `expected_studio_revision`; 0009 rule 9's Studio check passes when Studio differs from the file but its current text revision equals it; it still refuses (`stale_revision`, reason `studio_differs`, current Studio text revision in the report) when Studio moved again, and still refuses `file_changed` when the file moved; v1 removed
- `sync.read_script` joins the MCP `project` family automatically (read-only `sync.*`); `sync.write_script` v2 stays in `script_change`
- Tests against the fake server with its sync tool: (a) a person's Studio edit, then `sync.write_script` → `studio_differs` with `next` = `sync.read_script`; `sync.read_script` → `differs` with both revisions; write Studio's text to the file with both revisions → `succeeded`, state `integrated`; (b) the same, but the person edits Studio again between the read and the write (`studio_edit_at`) → `stale_revision`, file unchanged; (c) the file changes between the read and the write → `file_changed`, file unchanged
- Generated schemas in a `mechanical:` commit; `docs/` and `sdk/cli/LIVE.md` references to `sync.write_script` v1 updated

**Test case (Claude-driven):**
- *Setup:* the fake server with its sync tool, a temporary project folder per test.
- *Action:* `cargo test -p betterstudio-core --locked --test sync resolve`; `cargo test -p betterstudio-cli --locked --test equivalence`.
- *Expected:* (a), (b), (c) pass; the equivalence test covers `sync.read_script` and `sync.write_script` v2.
- *Pass signal:* `0 failed` in both runs, and the file's bytes after (b) and (c) equal its bytes before the write (asserted by digest).

**Completion criteria:**
- [x] Test passes
- [x] Nothing writes a script's `Source`; the resolution writes the file only
- [x] The daemon log never prints script text (a test greps a captured log for the script's first line)

**Status:** [x]

**Notes:**

Boss (3.x): built to 0010 where the stage text differs (sync.check stays v1 with `studio_revision`; recreated/class-changed/gone instance is `instance_replaced`; read_script output per rule 7; >4 MiB returns no text, `too_large`). Template `ambiguous` is now `stale_revision`/`instance_replaced`. Open for Rik: `op run` defaults to `--version 1`, so removing `sync.write_script` v1 breaks a bare `op run`.
