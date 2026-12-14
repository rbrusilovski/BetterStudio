# Stage 3 · Envelope rules

- **End-user goal:** code that builds or parses an envelope gets a named error for every rule §13.3 and §23 set, instead of a silently wrong result reaching an agent.
- **Validation:** the golden example set in Phase 3.3 (valid and invalid JSON files) passes and fails exactly as each file's name says, through the same `validate` functions the core will call.
- **Testing layer:** AUTONOMOUS.
- **Depends on:** stage 2.

---

## Phase 3.1 · Request rules

**Goal:** `Request::validate()` returns `Ok(())` or a list of named rule violations.

**Deliverables:**
- `sdk/protocol/src/rules.rs` (or methods on the types) with a `RuleViolation` enum, one variant per rule
- Rules: `envelope_version` is one this crate supports; `scope` entries are unique; anything else 0005 adds. (ID formats are already enforced by the types in 2.2.)
- Unit tests, one per rule, each proving the rule fires and that a valid request passes

**Test case (Claude-driven):**
- *Setup:* Phase 2.3 done.
- *Action:* `cargo test -p betterstudio-protocol --locked rules::request`
- *Expected:* one failing case per rule and one passing case.
- *Pass signal:* `test result: ok`, 0 failed, test count ≥ number of request rules + 1.

**Completion criteria:**
- [x] Test passes
- [x] Each `RuleViolation` variant's doc comment cites the spec section or 0005 rule it enforces

**Status:** [x]

**Notes:**

3ac7c6b: `rules::request` → 5 passed (Q1 envelope version, Q2 unique scope, valid case, all-violations case, from_json).

---

## Phase 3.2 · Result rules

**Goal:** `OperationResult::validate()` enforces the rules that keep a result honest.

**Deliverables:**
- Rules (from 0005 rules 3–5, spec §13.3, §13.6, §23, §24):
  1. `succeeded` ⇒ `errors` is empty
  2. `failed` ⇒ `errors` is non-empty and no change is past `planned`
  3. `partially_applied` ⇒ `errors` is non-empty and at least one change is `written` or later (§13.3: "A partially applied operation must say which changes occurred")
  4. `dry_run` ⇒ every change is `planned` and `revision_after` is absent
  5. not `dry_run` and `succeeded` ⇒ no change is `planned` (a successful real run reports what happened; `planned` changes in a failed or partial real run are the ones that didn't happen)
  6. `revision_after` present ⇒ `acknowledgement` is not `none` (§23: "Record a new revision only when the destination acknowledges the change or independent inspection confirms it")
  7. a change in state `verified` ⇒ `acknowledgement` is `readback` (§23: verified means read back, not just written)
  8. `evidence_ids` are unique
  9. an error with code `stale_revision` ⇒ status `failed` and no change past `planned` (§13.6: "stop the mutation")
- Unit tests, one failing and one passing case per rule

**Test case (Claude-driven):**
- *Setup:* Phase 3.1 done.
- *Action:* `cargo test -p betterstudio-protocol --locked rules::result`
- *Expected:* each of the 9 rules has a test where it fires with its own `RuleViolation` variant, plus valid results for each status.
- *Pass signal:* `test result: ok`, 0 failed, at least 12 tests.

**Completion criteria:**
- [x] Test passes
- [x] Rule list in the code matches 0005 (if the worker finds a rule above wrong, it changes 0005 and the code together and says why in its report; it does not silently drop a rule)

**Status:** [x]

**Notes:**

84c1f94: `rules::result` → 19 passed; R1–R9 as planned plus R10 (supported envelope_version); 5 valid results. Rule list matches 0005 rule 4.

---

## Phase 3.3 · Golden examples, valid and invalid

**Goal:** a set of JSON files anyone can read shows what a correct and an incorrect envelope looks like, and a test keeps them honest.

**Deliverables:**
- `sdk/protocol/examples/` with `request-*.valid.json`, `request-*.invalid.json`, `result-*.valid.json`, `result-*.invalid.json`. At least: a minimal request, a full request, a dry-run request; a request with an unknown field, a bad operation name, a zero operation version; a succeeded result, a dry-run result, a partially applied result, a stale-revision conflict; and one invalid result per result rule in 3.2
- `sdk/protocol/tests/examples.rs`: parses every file and runs `validate`; `.valid.json` must pass both, `.invalid.json` must fail one of them. Each invalid file has a sibling `.expect` or a field in a table in the test naming the rule it must fail, so a file that fails for the wrong reason is caught
- No example contains a real project path, user name or token

**Test case (Claude-driven):**
- *Setup:* Phase 3.2 done.
- *Action:* `cargo test -p betterstudio-protocol --locked --test examples`
- *Expected:* every file checked; counts printed.
- *Pass signal:* `test result: ok`, and the test asserts it saw at least 6 valid and at least 12 invalid files (so an empty folder can't pass).

**Completion criteria:**
- [x] Test passes
- [x] Each invalid file fails for its named reason
- [x] `git grep -n -i -E "token|cookie|password|secret|apikey|/Users/|C:\\\\Users" -- sdk/protocol/examples` finds nothing sensitive

**Status:** [x]

**Notes:**

a5a2211: `--test examples` → 9 valid and 21 invalid examples checked, each invalid one for its named error; secrets/paths grep over examples clean.
