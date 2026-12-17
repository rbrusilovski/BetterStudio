# Stage 1 · The design: proposed decision 0009

- **End-user goal:** Rik and Tay can read one page that says how BetterStudio tracks a script from a file on disk to Studio: which tool moves it, how the mapping is found, what a file revision is, what `written`, `synced`, `integrated` and `verified` mean, how a write checks for conflicts, what Git contributes, and which operations an agent calls.
- **Validation:** `docs/decisions/0009-script-sync.md` exists with status `proposed`, follows `docs/decisions/0000-template.md`, answers every row in its "Questions this record answers" table, and changes no accepted record except the one marked amendment to 0007 rule 7's table row (which takes effect only if 0009 is accepted).
- **Testing layer:** AUTONOMOUS (acceptance by a person happens in stage 7).
- **Depends on:** none.

---

## Phase 1.1 · Draft decision 0009

**Goal:** a proposed decision record that turns PLAN.md's Assumptions into numbered rules a worker can build from.

**Deliverables:**
- `docs/decisions/0009-script-sync.md`, status `proposed`, Proposed by Rik, Roadmap IDs `1.6 (shapes 1.7, 1.8 and 1.10)`, with the template's headings
- Context that quotes the spec sentences it answers (§23's authority, transaction and four-state sentences; §13.2's source ownership; §13.6's path rules) and lists what Phase 0 found about Script Sync and Rojo (`docs/survey/0.3-build-vs-reuse.md` rows R06 and R13: `script_read` exists but is untested; Script Sync ignores attributes and tags; Script Sync is beta and can change)
- Rules covering, at least: who moves scripts; supported tools and how each mapping is found (Rojo project file; `.betterstudio/sync.json` for Script Sync, its JSON shape and who writes it); each tool's file-naming table; mappings as untrusted input; file revisions; the comparison rule; the four states for a script and the reason 1.6 never sets `verified`; the conflict check; waiting for Studio; Git; how `sync.check` and `sync.write_script` get a `studio_id` (0008 rule 8 fills it only where the input requires one); the three operations with input, output, side effects, duration, cost and editor need in 0007 rule 12's table form; the MCP family; the `set_properties` refusal and its marked 0007 amendment; what Studio calls each operation makes and whether they add undo waypoints; what 1.6 leaves to 1.7, 1.8, 1.10 and later
- Options weighed for each choice Rik must make (PLAN.md Assumptions marked **Rik's call**), each with why the losers lost
- A "Questions this record answers" table (question, asked by, answered in) like 0007's
- A "Revisit if" list: Script Sync's behaviour changes, `script_read` leaves the server's tool list, Rojo's project format changes, 1.8's ID mapping needs a different resource ID for scripts

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `grep -c '^## ' docs/decisions/0009-script-sync.md` and `diff <(grep '^## ' docs/decisions/0000-template.md) <(grep '^## ' docs/decisions/0009-script-sync.md)`; `grep -n 'Status:' docs/decisions/0009-script-sync.md`.
- *Expected:* the template's headings in order (extra subsections under Decision allowed); status `proposed`.
- *Pass signal:* the `diff` prints nothing, and the Status line reads `proposed`.

**Completion criteria:**
- [x] Test passes
- [x] Every PLAN.md Assumption appears as a rule, or the report says why it was changed
- [x] Each Rik's call lists its options and the chosen default
- [x] No other decision file is edited

**Status:** [x] PASS (boss re-ran 2026-12-16: fmt, clippy -D warnings, `--test live_scripts` 5 passed 1 ignored; worker-1.6a commits 589867a, 05677dd)

**Notes:**

---

## Phase 1.2 · Check the draft against the spec and 0003–0008

**Goal:** proof that 0009 covers what the spec and the accepted records ask of 1.6 and contradicts none of them.

**Deliverables:**
- In the worker's report: a table of these terms, each with the 0009 rule that answers it: `written`, `synchronized`, `integrated`, `verified`, `baseline revision`, `expected values`, `destination readback`, `Script Sync`, `Rojo`, `Git`, `source ownership`, `untrusted`, `roots`, `path_outside_project`, `stale_revision`, `timeout`, `partially_applied`, `script_read`, `allowlist`, `undo`, `studio_id`, `studio.json`, `sync.json`, `--write`, `script_change`, `sync.status`, `Source`, `LinkedSource`, `attributes`, `1.7`, `1.8`, `1.10`
- A list of every accepted rule 0009 relies on (0005 change states and R6, R7, R11, R12; 0006 rules 6–10; 0007 rules 4, 5, 6, 7, 8, 9; 0008 rules 3, 8, 10, 13, 15), each with the 0009 sentence that uses it

**Test case (Claude-driven):**
- *Setup:* the draft from 1.1.
- *Action:* for each term above, `grep -n -i -F '<term>' docs/decisions/0009-script-sync.md`; `git diff --stat origin/main -- docs/decisions/` .
- *Expected:* every term found; only `0009-script-sync.md` is changed under `docs/decisions/`.
- *Pass signal:* 32/32 terms found (the worker lists each with a line number), and the diff stat names one file.

**Completion criteria:**
- [x] Test passes
- [x] No accepted record is edited (the 0007 amendment is written inside 0009 as text to apply on acceptance)
- [x] Any place 0009 reads an accepted record differently is listed in the report for Rik

**Status:** [x] PASS (boss re-ran 2026-12-16: fmt, clippy -D warnings, `--test live_scripts` 5 passed 1 ignored; worker-1.6a commits 589867a, 05677dd)

**Notes:**
