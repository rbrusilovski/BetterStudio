# Stage 2 · The write side: history and the property-level check

- **End-user goal:** an agent's write is refused only when a property it writes changed since the revision it read; when refused, it is told exactly which properties changed, with the value it saw and the value now; when let through on an older revision, it is told which other properties changed.
- **Validation:** against the fake server, through the daemon: (a) read, a person changes `Color`, a read sees it, write `Size` with the first revision → `succeeded`, `rebased_from` set, warning names `Color`; (b) the same with the person changing `Size` → `stale_revision`, reason `revision_moved`, report `properties` = `[Size]` with both values, nothing sent (fake's log shows no `execute_luau`); (c) the same as (a) with `conflict_scope: "instance"` → `stale_revision` as today; (d) an `expected_revision` aged out of the history → `revision_moved`, `cause` `history_gone`; (e) a person's edit to `Color` no read has seen, write `Size` → succeeds, the pre-send read records an observed revision, and the write's revision's baseline holds the new `Color`.
- **Testing layer:** AUTONOMOUS (Windows and macOS through CI).
- **Depends on:** stage 1.

---

## Phase 2.1 · Revision history per instance

**Goal:** the adapter can answer "which properties changed between revision A and now?" for any revision still kept.

**Deliverables:**
- `adapters/studio/src/revisions.rs`: each tracked instance keeps its last 16 `(revision, property map)` entries; a daemon-wide byte budget (32 MiB of serialised maps, counted on insert) evicts the oldest entries across instances first; history is dropped with the baseline (every existing drop path) and never outlives it; in-doubt and lost handling unchanged
- One diff helper in the adapter (`adapters/studio/src/diff.rs` or inside `revisions.rs`): two property maps in; the changed property names (added, removed, different by `luau::same`) and before/after values out, sorted by name. Reads and writes both use it; nothing else compares maps by hand (`t.baseline == properties` in `observe` and `read.rs` goes through it, with the same result for equal maps)
- `Revisions::changed_since(studio_id, key, revision) -> Option<Changed>`: `None` if the revision isn't in that instance's history
- Unit tests: eviction at 17 entries; the byte cap evicts across instances, oldest first; float32 rounding isn't a change; a property present in one map only is a change; history goes with every baseline drop; numbers never repeat (existing test still passes)

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked history`.
- *Expected:* the unit tests above pass; the existing `revisions` tests still pass.
- *Pass signal:* `0 failed` in this run and in `cargo test -p betterstudio-adapter-studio --locked revisions`.

**Completion criteria:**
- [x] Test passes
- [x] `git grep -n "baseline ==" adapters/studio/src` finds no hand comparison left outside the helper
- [x] No new dependency; nothing persisted

**Status:** [x]

**Notes:** 2026-12-20: built by worker-1.11a (8ce2fdd, 7e819b7, 69202da, 9fa163f, 80a5cf4); evidence in PLAN.md's status board; CI run 50586475630 green on Windows, macOS, fixtures.

---

## Phase 2.2 · `studio.set_properties` v2: the property-level check

**Goal:** a write on an older revision goes ahead when none of its properties changed, and is refused when one did.

**Deliverables:**
- `adapters/studio/src/write.rs`: the `revision_mismatch` path (today `expected != tracked.revision` refuses) becomes 0011's check: with `conflict_scope` `properties` (default), refuse only if `changed_since` is `None` (`cause` `history_gone`) or names a written property; otherwise continue against the current baseline and add the warning and `rebased_from`. With `instance`, today's rule. The order of 0010 rule 4 (a)–(f) is otherwise unchanged
- The pre-send `inspect_instance`: properties the write doesn't touch that differ from the baseline are recorded with `observe` (an observed revision) before `begin_write`, and named in a warning; the claim is then taken on the newly observed revision, under the same lock rules 1.7 built (no gap where another write can claim)
- `core/src/ops/studio.rs`: `studio.set_properties` version 2, input `conflict_scope` (optional enum `properties` | `instance`, unknown values refused), output `rebased_from` (optional `Revision`); v1 removed; description says it checks per property
- Tests (fake server, through the daemon): validation cases (a), (c), (e) from this stage's header; two agents writing different properties from one read both succeed in turn; a dry run with an older revision reports the same decision without calling Studio

**Test case (Claude-driven):**
- *Setup:* the fake server through `BETTERSTUDIO_STUDIO_MCP`; a test daemon per test.
- *Action:* `cargo test --workspace --locked property_scope`.
- *Expected:* every case passes; the fake's log shows exactly one `execute_luau` per succeeding write and none for refused ones.
- *Pass signal:* `0 failed`, and the test names in the report cover cases (a), (c), (e), two agents and the dry run.

**Completion criteria:**
- [x] Test passes
- [x] The existing 1.7 gate suite still passes: `cargo test -p betterstudio-core --locked --test conflict_reconnect` and `cargo test -p betterstudio-cli --locked --test reconnect`
- [x] Generated schemas in a `mechanical:` commit
- [x] No new Studio tool call (`git diff origin/main -- adapters/studio/src | grep -n "StudioTool::"` adds none)

**Status:** [x]

**Notes:** 2026-12-20: built by worker-1.11a (8ce2fdd, 7e819b7, 69202da, 9fa163f, 80a5cf4); evidence in PLAN.md's status board; CI run 50586475630 green on Windows, macOS, fixtures.

---

## Phase 2.3 · Conflict reports name the overlapping properties

**Goal:** a `revision_moved` refusal says exactly which written properties changed, with both values, and which others changed too.

**Deliverables:**
- `sdk/protocol/src/conflict.rs`: optional `other_changed: Vec<String>` on the report; `history_gone` documented as a `cause`; constructors updated; schema regenerated (`mechanical:` commit)
- `adapters/studio/src/errors.rs`: `revision_moved` fills `properties` with each overlapping written property (`baseline` = value at `expected_revision`, `live` = current value, both through the 1 KiB digest rule) and `other_changed` with the rest (names only, at most 20)
- Tests: validation cases (b) and (d); a report from (b) round-trips through `ConflictReport::from_details`; a long string value in the report is a digest, not the text; the 1.7 dispatch check that every `stale_revision` carries a report still passes

**Test case (Claude-driven):**
- *Setup:* as 2.2.
- *Action:* `cargo test --workspace --locked revision_moved`; `cargo test -p betterstudio-protocol --locked conflict`.
- *Expected:* cases (b), (d), the round-trip and the digest test pass.
- *Pass signal:* `0 failed` in both runs.

**Completion criteria:**
- [x] Test passes
- [x] `cargo run -p betterstudio-sdk --bin gen-schemas && git status --porcelain sdk/schemas/` prints nothing after the schema commit
- [x] No new error code, status, change state or `ConflictReason` value (0005 rule 8)

**Status:** [x]

**Notes:** 2026-12-20: built by worker-1.11a (8ce2fdd, 7e819b7, 69202da, 9fa163f, 80a5cf4); evidence in PLAN.md's status board; CI run 50586475630 green on Windows, macOS, fixtures.
