# Stage 1 · The Studio adapter design, written down

- **End-user goal:** Rik and Tay can read one page, proposed decision 0007, that says how BetterStudio talks to Studio, how it picks a Studio, what it checks on every connect, which five failures it tells apart and how it knows a change landed, and accept or reject it.
- **Validation:** every 0001 rule that 1.3 implements, every 0003 rule 3–6 constraint, and each of §23's five failure kinds has a numbered rule in 0007 (Phase 1.2's check prints the mapping), and nothing in 0007 contradicts an accepted decision.
- **Testing layer:** AUTONOMOUS. The worker writes and checks the record; acceptance is a person's call (the non-blocking checkpoint after this stage, and Phase 8.5), not a test here.
- **Depends on:** nothing.

---

## Phase 1.1 · Draft decision 0007

**Goal:** `docs/decisions/0007-studio-adapter.md` exists with status `proposed` and states the design stages 2–5 build.

**Deliverables:**
- `docs/decisions/0007-studio-adapter.md`, from `docs/decisions/0000-template.md`, Roadmap IDs `1.3` (shapes 1.4–1.8), with numbered rules for:
  1. **Where it runs and when:** one adapter and one `StudioMCP` child per daemon (0003 rule 7), started on the first `studio.*` call, restarted on the next call after it exits, stopped with the daemon and confirmed gone (0003 rule 4).
  2. **Launch:** 0001 rule 1's commands per OS, Linux unsupported (`capability_unavailable`), and the `BETTERSTUDIO_STUDIO_MCP` override, with why it doesn't need a superseding record (it is not a new default; 0003 rule 4).
  3. **Timeouts:** per-call defaults, what a timed-out read and a timed-out write report (0005 `timeout`, `unknown` changes, R12).
  4. **Allowlist:** the tools the adapter may call (0001 rule 2's list), enforced so that no other tool name can be sent; the excluded tools named; and the one test-only exception: stage 6's live tests open their own client to run 0001 rule 8's player-input probe and the atomicity variant of the template, outside the adapter.
  5. **Contract check:** the snapshot file, what is compared (names and input schemas, not descriptions), when (every connect, and on `notifications/tools/list_changed`), what a mismatch does (turn off only the operations that use that tool; reads keep working, §13.6), never cached by build or server version (0001 rule 3).
  6. **Choosing a Studio:** always an explicit `studio_id` (§13.1); what an unknown or stale one returns; a new `studio_id` drops every baseline (0001 rule 5).
  7. **Failure kinds:** a table from every known server reply (0.2 cases A–G, 0.6 Windows), launch failure, timeout and BetterStudio's own refusals to one 0005 code (`capability_unavailable`, `permission_denied`, `not_connected`, `stale_revision`, partial failure as `partially_applied`, or `invalid_request` for a missing instance or property). Unknown text maps to `capability_unavailable` with the raw text in `details`, never shown to an agent as instructions (R27). `isError` alone is not trusted for reads (0001 rule 6).
  8. **IDs and ambiguity:** `uniqueId` within one place, path plus class as fallback, more than one match is refused as ambiguous (0001 rule 7, the 0.6 note: ids name an instance only within one place).
  9. **Revisions and baselines:** the revision string's exact form, per `(studio_id, uniqueId)`, unambiguous across daemon restarts without being persisted (0003 rule 8), what bumps it (only an acknowledged write, §23), what makes a baseline stale.
  10. **The write template:** steps in one non-yielding chunk (baseline check, `ChangeHistoryService` recording, apply in order, stop at first failure, same-chunk readback, JSON result), parameters as JSON only, the template versioned with the adapter.
  11. **Change states and acknowledgement:** `planned`, `synced` (same-chunk readback, acknowledgement `destination`), `verified` (independent `inspect_instance` readback, acknowledgement `readback`, R7), `unknown` (timeout or disconnect partway).
  12. **Operations in 1.3:** `studio.probe` (read-only), `studio.read` (read-only), `studio.set_properties` (`changes_project`), each with its input, output, duration class and cost note; `studio_id` in every input but the probe's.
  13. **What 1.3 leaves to later IDs:** the list in PLAN.md's "Out of scope".
- A **Questions this record answers** table, like 0006's, mapping each 0001 rule, 0003 rule 3–6 and §23 failure kind to the rule that answers it
- **Options considered**, at least: start the server at daemon start vs on first use; let operations default to the only Studio vs always require `studio_id`; revision per instance vs per place; check the baseline in Rust before sending vs inside the Luau chunk; trust same-chunk readback alone vs add an independent read
- **Consequences** and **What would make us revisit**: at least Roblox shipping a property-write tool or revisions (0001's revisit list), the contract check turning off a core operation more than once per Studio release, live tests showing the check-then-write chunk can interleave with a human edit, undo cost making Studio's history unusable

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `grep -n "^- \*\*Status:\*\* proposed" docs/decisions/0007-studio-adapter.md` and `grep -c "^[0-9]*\. \*\*" docs/decisions/0007-studio-adapter.md`
- *Expected:* the status line is found; at least 13 numbered rules; the headings match `0000-template.md`.
- *Pass signal:* both commands print a match (status line once, rule count ≥ 13), and `diff <(grep '^## ' docs/decisions/0000-template.md) <(grep '^## ' docs/decisions/0007-studio-adapter.md)` shows only headings 0007 adds.

**Completion criteria:**
- [x] Status is `proposed`; "Proposed by: Rik"
- [x] Every rule above is present and in plain words
- [x] Questions table present; options and revisit list present

**Status:** [x]

**Notes:** PASS, 4d5bb2f: 0007 status proposed, Proposed by Rik, 13 rules, questions table, options and revisit list; template headings match (boss re-checked).

---

## Phase 1.2 · Check the draft against the spec, 0001, 0003, 0005 and 0006

**Goal:** proof that 0007 covers what it must and contradicts nothing accepted.

**Deliverables:** a check the worker runs and quotes in its report (not a committed file): for each term below, the 0007 rule that answers it.

**Test case (Claude-driven):**
- *Setup:* Phase 1.1 done.
- *Action:* for each of these, `grep -n -i "<term>" docs/decisions/0007-studio-adapter.md`: `StudioMCP`, `mcp.bat`, `BETTERSTUDIO_STUDIO_MCP`, `timeout`, `allowlist`, `save_place`, `snapshot`, `tools/list_changed`, `studio_id`, `capability_unavailable`, `permission_denied`, `not_connected`, `stale_revision`, `partially_applied`, `uniqueId`, `ambiguous`, `revision`, `baseline`, `ChangeHistoryService`, `readback`, `verified`, `unknown`, `studio.probe`, `studio.read`, `studio.set_properties`, `version()`. Then `git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/ROADMAP.md roadmap/phases docs/decisions/000[0-6]*`.
- *Expected:* every term found in a rule; the diff is empty (no accepted record or the spec touched).
- *Pass signal:* 26/26 terms found, and the `git diff --stat` prints nothing.

**Completion criteria:**
- [x] 26/26 terms found, each quoted with its rule number in the report
- [x] No accepted decision, the spec, the roadmap or phase files changed
- [x] Any place 0007 reads 0001 differently is listed in the report's "Design changes" line, not silently built

**Status:** [x]

**Notes:** PASS: 26/26 terms in the Decision section; no accepted decision, spec, roadmap or phase file changed (git diff --stat origin/main on those paths empty). Readings that differ from the plan are in worker-1.3a's design changes (missing binary is not_connected; 'lacking capability' is capability_unavailable; ambiguity details carry only the uniqueIds Studio returns) and in the 0007 summary sent to Rik.
