# Stage 1 · The design: decision 0011

- **End-user goal:** Rik can read one page that says how BetterStudio decides a conflict per property instead of per instance, what an agent sees when it reads or is refused, what stays whole-instance, and which choices are his.
- **Validation:** 0011 answers every question in its own "Questions this record answers" table, names each rule of 0007 and 0010 it amends with the marked-amendment text ready, and contradicts nothing else in 0003–0010; the boss's grep for the term list below finds every term in it.
- **Testing layer:** AUTONOMOUS (acceptance by Rik happens before Stage 5's review).
- **Depends on:** none.

---

## Phase 1.1 · Draft decision 0011

**Goal:** `docs/decisions/0011-property-level-conflicts.md` exists, status `proposed`, in the template's shape.

**Deliverables:**
- `docs/decisions/0011-property-level-conflicts.md` (or the next free number, PLAN.md Conventions), from `docs/decisions/0000-template.md`, Proposed by Rik, Roadmap IDs `1.11`, status `proposed`
- Rules covering, at least: the revision history (what is kept per instance, 16 maps, the 32 MiB cap, eviction order, when it's dropped, memory only); what "changed" means (presence, `luau::same`); `studio.set_properties` v2 in 0007 rule 12's table form (input `conflict_scope`: `properties` default or `instance`; output `rebased_from`; v1 removed); the per-property check and its place in 0010 rule 4's order, with the `history_gone` cause; the rebased write's warning; recording unrelated live changes found by the pre-send read as an observed revision; `studio.read` v2 (input `since_revision`; output `changed_properties`, `since_revision_unknown`; the 1 KiB digest rule); the conflict report's `properties` for `revision_moved` and the new optional `other_changed`; what stays whole-instance (identity, scripts, `Source`/`LinkedSource`); several agents (different properties both succeed in turn, same property conflicts, ordering is 1.10's); what 1.11 leaves to 1.8 and 1.10
- An "Amends" section with the exact replacement text for 0007 rule 9 (history, the observed-revision bullet) and 0010 rules 3 (`properties` for `revision_moved`, `other_changed`) and 4 (d), each written as Rik's format asks ("Amended <date> by 0011" header line; inline note keeping the original sentence), to apply only after acceptance
- "Options weighed" for each Rik's call in PLAN.md's Assumptions, with the rejected options and why
- A "Questions this record answers" table mapping each spec sentence (§23's three, §13.3, §13.6) and the roadmap line to the rule that answers it

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `diff <(grep '^## ' docs/decisions/0000-template.md) <(grep '^## ' docs/decisions/0011-*.md)`; `grep -n '^- \*\*Status:\*\*' docs/decisions/0011-*.md`.
- *Expected:* the headings diff is empty; status is `proposed`.
- *Pass signal:* `diff` exits 0, and the status line reads `proposed`.

**Completion criteria:**
- [x] Test passes
- [x] No other decision file is edited (`git diff --stat origin/main -- docs/decisions/` names only 0011)
- [x] Every Rik's call from PLAN.md's Assumptions appears under "Options weighed" with a recommendation

**Status:** [x]

**Notes:** 2026-12-20, boss re-ran: `diff` of headings exit 0; `3:- **Status:** proposed`; `git diff --stat origin/main -- docs/decisions/` lists only 0011. Four Rik's calls under Options weighed (worker added SHA-256 for the digest).

---

## Phase 1.2 · Check the draft against the spec and 0005–0010

**Goal:** the design is complete and consistent before any code is written.

**Deliverables:**
- In the worker's report: a table of these terms, each with the 0011 rule that answers it: `revision history`, `16`, `32 MiB`, `history_gone`, `conflict_scope`, `instance`, `properties`, `rebased_from`, `other_changed`, `changed_properties`, `since_revision`, `since_revision_unknown`, `1 KiB`, `luau::same`, `float32`, `observed revision`, `revision_moved`, `values_changed`, `instance_replaced`, `in_doubt`, `daemon_restarted`, `no_baseline`, `uniqueId`, `undo`, `Source`, `Git`, `1.8`, `1.10`, `v2`
- A list of every sentence in 0007 and 0010 that 0011 changes, each with its amendment text in 0011, and a statement that no other accepted rule is contradicted (or the conflict, reported)

**Test case (Claude-driven):**
- *Setup:* the draft from 1.1.
- *Action:* `for t in "history_gone" "conflict_scope" "rebased_from" "other_changed" "changed_properties" "since_revision" "since_revision_unknown" "1 KiB" "32 MiB" "observed revision" "revision_moved" "1.10" "1.8"; do grep -q -- "$t" docs/decisions/0011-*.md || echo "MISSING $t"; done`
- *Expected:* nothing printed.
- *Pass signal:* the loop prints no `MISSING` line.

**Completion criteria:**
- [x] Test passes
- [x] The term table covers all 29 terms
- [x] Each amendment names the exact rule and keeps the original sentence in its inline note

**Status:** [x]

**Notes:** 2026-12-20, boss re-ran the term loop: no MISSING. Worker found 0011 must also amend 0005 rule 2, 0007 rule 12 and 0010 rule 2 (listed in 0011). NEEDS RIK: the §13.6 reading (option C vs D) and adding `sha2` to `adapters/studio`; asked in the thread.
