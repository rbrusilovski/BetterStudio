# Stage 7 · PR, reviews, sheet and handoff

- **End-user goal:** Tay has one reviewed pull request for 1.7 with the plan, the code, the live evidence and the review report behind it; the progress sheet says it's waiting for review; Rik has the review report.
- **Validation:** the PR is ready for review with CI green on Windows, macOS and the `fixtures` job; the boss's checklist item 12 passes; the standard PR review says merge, or merge after small fixes that were then made; sheet row 1.7 reads "Agent committed (waiting for review)" with Owner Rik.
- **Testing layer:** HUMAN-INTERRUPTED (7.4 if the boss can't write the sheet; 7.5: a person accepts 0010 and merges).
- **Depends on:** stages 1–6.

---

## Phase 7.1 · Full local check and push

**Goal:** the three AGENTS.md checks pass on the final branch, and it is pushed.

**Deliverables:**
- The output of `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && echo CHAIN-OK`, plus `cargo test -p betterstudio-sdk --locked --features test-preserve-order` and the gen-schemas drift check
- The branch pushed

**Test case (Claude-driven):**
- *Setup:* the final branch.
- *Action:* the chain above.
- *Expected:* every command exits 0.
- *Pass signal:* `CHAIN-OK` printed, and `git status --porcelain` empty after `gen-schemas`.

**Completion criteria:**
- [ ] Test passes
- [ ] Pushed; the commit recorded here

**Status:** [ ]

**Notes:**

---

## Phase 7.2 · Open the PR (or finish the draft)

**Goal:** the PR's title, body and checks are complete.

**Deliverables:**
- PR into `main`, title `1.7: Conflict and reconnect handling`, body starting with the session's attribution lines, every template section filled: `completes 1.7` or `progresses 1.7` (PLAN.md Conventions), the plan link, the 0010 note (proposed; Rik's calls and his answers; its amendments to 0006 rules 4 and 9, 0007 rules 3 and 9, 0008 rule 12 and 0009 rules 9 and 12), the branch-name note, new dependencies (none), the gate suite's two test files named as Phase 1's "disconnect and conflict tests", "Where to look" by commit, the stage 2 and stage 6 evidence links, the commands run with output
- CI green on Windows, macOS and `fixtures`; the Roadmap IDs bot comment lists 1.7

**Test case (Claude-driven):**
- *Setup:* the pushed branch.
- *Action:* `gh api repos/rbrusilovski/BetterStudio/pulls/<n>` and `gh api repos/rbrusilovski/BetterStudio/commits/<head>/check-runs`.
- *Expected:* title and base as above; every check run `success`.
- *Pass signal:* the title matches, and every check run's `conclusion` is `success`.

**Completion criteria:**
- [ ] Test passes
- [ ] Every template section filled
- [ ] Bot comment lists 1.7

**Status:** [ ]

**Notes:**

---

## Phase 7.3 · Boss review and standard PR review

**Goal:** the boss's checklist passes, and Rik's standard PR review finds nothing left to fix.

**Deliverables:**
- Checklist items 1–12 recorded here, PASS each
- The review thread asked for Rik's `deep-pr-review` skill in **standard** mode (never deep mode) on the head commit; its report saved under the project's `pr-reviews/` folder by that thread
- Every required fix sent to the owning worker, re-checked and pushed; a re-review asked for if the report calls for one; live steps re-run if a fix touched what they cover

**Test case (Claude-driven):**
- *Setup:* the ready PR.
- *Action:* run the checklist; read the review report's verdict.
- *Expected:* 12/12 PASS; verdict "merge" or "merge after small fixes" with those fixes made.
- *Pass signal:* the verdict line quoted here with the report's file name and the commit it reviewed.

**Completion criteria:**
- [ ] Checklist 12/12
- [ ] Review verdict recorded, every required fix done
- [ ] CI green on the final head

**Status:** [ ]

**Notes:**

---

## Phase 7.4 · Update the progress sheet

**Goal:** row 1.7 says it's waiting for review.

**Deliverables:**
- Checklist tab, row 1.7: Status "Agent committed (waiting for review)", Owner Rik, PR link, date; read back. Never Complete. If the boss can't write, it asks Rik

**Test case (Claude-driven):**
- *Setup:* sheet access.
- *Action:* write, then read back the row.
- *Expected:* the four cells as above.
- *Pass signal:* the read-back values quoted here.

**Completion criteria:**
- [ ] Row read back
- [ ] Status not Complete

**Status:** [ ]

**Notes:**

---

## Phase 7.5 · Hand off to Tay and close out

**Goal:** Tay knows what to review, and Rik knows what is his to decide.

**Deliverables:**
- A handoff note on the PR or to Rik: what 1.7 does, what it leaves to 1.8, 1.9, 1.10 and 1.11, the open calls (0010 acceptance; the amendments to 0006, 0007, 0008 and 0009 to apply in place after acceptance, marked as Rik's format asks), how to re-run the live checks
- Status board final

**Test case (Claude-driven):**
- *Setup:* everything above done.
- *Action:* post the note; update the board.
- *Expected:* every phase `[x]` except those waiting on a person, which say who.
- *Pass signal:* the board shows no `[ ]` and no `[~]` without a named person.

**Completion criteria:**
- [ ] Note posted
- [ ] Board final
- [ ] 0010 accepted or rejected by a person (recorded when it happens)

**Status:** [ ]

**Notes:**
