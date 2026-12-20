# Stage 3 · The read side, front doors and the test suite

- **End-user goal:** an agent reading an instance is told which properties changed since its last read, or since any recent revision it names, with before and after values; the CLI and MCP server give the same answer; one test suite proves every 1.11 case.
- **Validation:** `core/tests/property_diffing.rs` runs every case from stages 2 and 3 through the daemon against the fake server; the equivalence test shows `op run studio.read` / `studio.set_properties` and the MCP tools give the same results.
- **Testing layer:** AUTONOMOUS (Windows and macOS through CI).
- **Depends on:** stages 1 and 2.

---

## Phase 3.1 · `studio.read` v2: `changed_properties` and `since_revision`

**Goal:** a read says what changed, not only that something did.

**Deliverables:**
- `adapters/studio/src/read.rs`: output `changed_properties` (`[{property, before, after}]`, sorted, through the diff helper and the 1 KiB digest rule) whenever `changed_since_last_read` is true; input `since_revision` (optional `Revision`): diff the read's map against that revision's map if in history, else `since_revision_unknown: true` and no list; a `since_revision` from another daemon run is "unknown", not an error; the in-doubt `settled` output unchanged
- `core/src/ops/studio.rs`: `studio.read` version 2; v1 removed; description names the new fields; still read-only, still two Studio calls, deadline unchanged
- Tests: first read (no list); unchanged read (no list, same revision); a person's edit to two properties (both listed, before/after right); `since_revision` two revisions back lists the union; an aged-out or other-run `since_revision` → `since_revision_unknown`; a long string → digest

**Test case (Claude-driven):**
- *Setup:* the fake server; a test daemon per test.
- *Action:* `cargo test --workspace --locked changed_properties`.
- *Expected:* every case above passes.
- *Pass signal:* `0 failed`.

**Completion criteria:**
- [x] Test passes
- [x] Generated schemas in a `mechanical:` commit
- [x] No Studio reply text or script text in any new field (a test checks a read of a script instance lists no `Source` text beyond the digest)

**Status:** [x]

**Notes:** 2026-12-20: built by worker-1.11b (b316cad, 2577ec1, 66e23db); evidence in PLAN.md's status board; CI run 50588228384 green on Windows, macOS, fixtures.

---

## Phase 3.2 · Front doors, schemas, docs

**Goal:** agents and people find the new behaviour where they already look.

**Deliverables:**
- MCP tool descriptions for `studio.read` and `studio.set_properties` come from the registry (no hand-written copy); check the `studio` family lists v2 only
- The CLI's `stale_revision` hint (1.7's, `sdk/src/frontdoor/`) names the overlapping properties when the report has them; no new exit code (still 6)
- Every doc and LIVE file that names `studio.read` v1 or `studio.set_properties` v1 updated (`git grep -n "studio.set_properties.*v1\|studio.read.*v1\|\"version\": 1" -- '*.md'` reviewed); the section on reading a conflict that 1.7 added (in `sdk/protocol`'s docs or wherever 0010 names it) gains the property-level paragraph

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo test -p betterstudio-cli --locked --test mcp`; `cargo test -p betterstudio-sdk --locked frontdoor`.
- *Expected:* tool-list tests show v2 descriptions; the hint test shows the property names.
- *Pass signal:* `0 failed` in both runs.

**Completion criteria:**
- [x] Test passes
- [x] `cargo test -p betterstudio-sdk --locked` passes with and without `--features test-preserve-order`
- [x] No stale v1 reference left in docs (the grep above, reviewed line by line in the report)

**Status:** [x]

**Notes:** 2026-12-20: built by worker-1.11b (b316cad, 2577ec1, 66e23db); evidence in PLAN.md's status board; CI run 50588228384 green on Windows, macOS, fixtures.

---

## Phase 3.3 · The 1.11 test suite and equivalence

**Goal:** one suite a reviewer can run to see every 1.11 case.

**Deliverables:**
- `core/tests/property_diffing.rs`: stage 2's cases (a)–(e), two agents on different properties, two agents on the same property (second refused, names it), stage 3.1's read cases, and an in-doubt instance still refused first (0010 rule 4 (a) order unchanged); each test checks the fake's log for the number of `execute_luau` calls
- `sdk/cli/tests/equivalence.rs`: `studio.read` v2 with `since_revision` and `studio.set_properties` v2 with `conflict_scope` give equivalent results through `op run` and MCP (0008 rule 14)

**Test case (Claude-driven):**
- *Setup:* the fake server.
- *Action:* `cargo test -p betterstudio-core --locked --test property_diffing`; `cargo test -p betterstudio-cli --locked --test equivalence`.
- *Expected:* every case passes.
- *Pass signal:* `0 failed` in both runs, and the suite lists at least 12 tests.

**Completion criteria:**
- [x] Test passes
- [x] Full workspace check passes: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`
- [x] CI green on Windows and macOS for the pushed head (read in the logs by the boss)

**Status:** [x]

**Notes:** 2026-12-20: built by worker-1.11b (b316cad, 2577ec1, 66e23db); evidence in PLAN.md's status board; CI run 50588228384 green on Windows, macOS, fixtures.
