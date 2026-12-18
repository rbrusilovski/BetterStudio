# Stage 1 · The design: proposed decision 0010

- **End-user goal:** Rik and Tay can read one page that says what BetterStudio does when a change conflicts or a connection breaks: what a conflict report holds, how a script conflict is resolved, what "in doubt" means, when BetterStudio reconnects and reads back on its own, how long each changing operation may take, when a front door may send a changing request again, and which choices are theirs.
- **Validation:** `docs/decisions/0010-conflict-and-reconnect.md` exists with status `proposed`, follows `docs/decisions/0000-template.md`, answers every row in its "Questions this record answers" table, and changes no accepted record: its amendments to 0006 rule 4 (`welcome`) and rule 9 (descriptor), 0007 rules 3 and 9, 0008 rule 12 and 0009 rules 9 and 12 are written inside 0010 as text to apply on acceptance.
- **Testing layer:** AUTONOMOUS (acceptance by a person happens in stage 7).
- **Depends on:** none.

---

## Phase 1.1 · Draft decision 0010

**Goal:** a proposed decision record that turns PLAN.md's Assumptions into numbered rules a worker can build from.

**Deliverables:**
- `docs/decisions/0010-conflict-and-reconnect.md`, status `proposed`, Proposed by Rik, Roadmap IDs `1.7 (shapes 1.8, 1.10 and 1.11)`, with the template's headings
- Context that quotes the spec sentences it answers (§13.6's timeout, conflict and degraded-capability sentences; §23's "check conflicts before mutation", "require resolution rather than assuming identity", "use normal Git workflows" and "stop stale agent mutations"), lists what 1.3–1.6 already do (0007 rules 3, 6, 9–11; 0008 rule 12; 0009 rules 8–9) and the gaps 1.7 closes (the dropped baseline after an unknown write; no reconnect within an operation; the hung Studio call that ends in a client timeout, from the PR 16 review `pr-review_BetterStudio_16_cbc0e47.md`; a front door that can't tell a restarted daemon from a broken connection; a script conflict nobody can get past)
- Rules covering, at least: the conflict report (fields, reasons, `next`, what it never holds); each `stale_revision` path in 1.3 and 1.6 and the reason it gives; `sync.read_script` and `sync.write_script` v2 (`expected_studio_revision`) in 0007 rule 12's table form, with the Studio text revision's form; in doubt (what marks it, what it keeps, what settles it, what a read reports in `settled`); the lost list; reconnect and read back inside `studio.set_properties` (when, once, budget, how each `unknown` change is settled, `details.recovery`); identity across a reconnect (same `studio_id` and same `uniqueId`, or in doubt); script writes whose Studio connection breaks mid-wait (the wait's next poll reconnects, 0007 rule 1); daemon-side deadlines (descriptor field, each operation's value, per-call cap, what is answered at the deadline); `daemon_run` in `welcome` and in revisions; the front doors' wait; the MCP server's resend rule and readback; the CLI's exit 4 hint; `sync status`' `in_doubt` and `lost`; the gate suite and its case list; what 1.7 leaves to 1.8, 1.9, 1.10 and 1.11
- The marked amendment text for each accepted rule it changes, in Rik's format (an "Amended <date> by 0010" header line on the older record and an inline note keeping the original text), to apply only on acceptance
- Options weighed for each choice Rik must make (PLAN.md Assumptions marked **Rik's call**), each with why the losers lost
- A "Questions this record answers" table (question, asked by, answered in) like 0007's
- A "Revisit if" list: Studio's MCP server gains a way to cancel or confirm a call; `uniqueId` turns out not to survive a `StudioMCP` restart; 1.8 persists revisions (in doubt and lost then survive a restart); 1.10 adds a write queue; MCP clients start resending calls themselves

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `diff <(grep '^## ' docs/decisions/0000-template.md) <(grep '^## ' docs/decisions/0010-conflict-and-reconnect.md)`; `grep -n 'Status:' docs/decisions/0010-conflict-and-reconnect.md`.
- *Expected:* the template's headings in order (extra subsections under Decision allowed); status `proposed`.
- *Pass signal:* the `diff` prints nothing, and the Status line reads `proposed`.

**Completion criteria:**
- [x] Test passes
- [x] Every PLAN.md Assumption appears as a rule, or the report says why it was changed
- [x] Each Rik's call lists its options and the chosen default
- [x] No other decision file is edited

**Status:** [x]

**Notes:**

---

## Phase 1.2 · Check the draft against the spec and 0003–0009

**Goal:** proof that 0010 covers what the spec and the accepted records ask of 1.7 and contradicts none of them.

**Deliverables:**
- In the worker's report: a table of these terms, each with the 0010 rule that answers it: `stale_revision`, `conflict-report`, `revision_moved`, `no_baseline`, `daemon_restarted`, `in_doubt`, `values_changed`, `studio_differs`, `file_changed`, `next`, `sync.read_script`, `expected_studio_revision`, `settled`, `lost`, `recovery`, `uniqueId`, `studio_id`, `undo`, `deadline_seconds`, `daemon_run`, `idempotency`, `welcome`, `exit 4`, `sync.check`, `sync status`, `timeout`, `not_connected`, `partially_applied`, `unknown`, `Git`, `1.8`, `1.10`, `1.11`
- A list of every accepted rule 0010 relies on or amends (0005 rules 4, 5 and R6, R9, R11, R12; 0006 rules 4, 9, 10; 0007 rules 1, 3, 6, 7, 9, 10, 11; 0008 rules 6, 10, 12, 14; 0009 rules 6, 8, 9, 11, 16), each with the 0010 sentence that uses it, and for each amended rule its marked amendment text

**Test case (Claude-driven):**
- *Setup:* the draft from 1.1.
- *Action:* for each term above, `grep -n -i -F '<term>' docs/decisions/0010-conflict-and-reconnect.md`; `git diff --stat origin/main -- docs/decisions/`.
- *Expected:* every term found; only `0010-conflict-and-reconnect.md` is changed under `docs/decisions/`.
- *Pass signal:* 33/33 terms found (the worker lists each with a line number), and the diff stat names one file.

**Completion criteria:**
- [x] Test passes
- [x] No accepted record is edited (the amendments are written inside 0010 as text to apply on acceptance)
- [x] Any place 0010 reads an accepted record differently is listed in the report for Rik

**Status:** [x]

**Notes:**
1.2 (boss): 33/33 terms found. 0010 reads 0007 rule 7 as fixing the error code, not the `details.reason` names, so 1.3's `details.reason` values change (old value kept in `cause`): flagged to Rik.
