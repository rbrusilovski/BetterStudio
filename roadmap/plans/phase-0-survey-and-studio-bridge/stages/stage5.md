# Stage 5 · Review, sheet and handoff

- **End-user goal:** Tay opens three PRs that are ready to review, the progress sheet shows them as waiting for review, and he has the 0.3 recommendation in hand before finishing 0.4.
- **Validation:** the boss's review checklist passes for all three PRs; the sheet rows for 0.1–0.3 read "Agent committed (waiting for review)" with Owner "Rik" and the PR links; Rik has sent Tay the handoff note; no agent worktrees are left behind except ones kept on purpose; one close-out PR records the final plan statuses.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 5.2: Rik updates the sheet if the boss can't reach it. Phase 5.3: Rik sends the handoff note to Tay.
- **Depends on:** stages 2, 3 and 4.
- **Run by:** the boss session itself, no worker.

---

## Phase 5.1 · Boss review of the three PRs

**Goal:** each PR meets `AGENTS.md` before a person spends time on it.

**Deliverables:**
- A review note per PR in the boss session, listing each checklist item as PASS or FAIL
- Send-backs to the worker for any FAIL, at most two rounds per PR, then escalate to Rik

**Test case (Claude-driven):**
- *Setup:* PRs for 0.1, 0.2 and 0.3 open.
- *Action:* for each PR run `gh pr view <n> --json title,body,files,commits,comments` and check the list in [`boss/BOSS.md`](../boss/BOSS.md#review-checklist).
- *Expected:* every item passes, or has been sent back and fixed.
- *Pass signal:* for each PR the review note shows every checklist item as PASS, and the Roadmap IDs bot comment is present.

**Completion criteria:**
- [ ] 0.1 PR passes the checklist
- [ ] 0.2 PR passes the checklist
- [ ] 0.3 PR passes the checklist
- [ ] Anything that could not be fixed in two rounds escalated to Rik with the exact failing item

**Status:** [ ]

**Notes:**

---

## Phase 5.2 · Update the progress sheet

**Goal:** the sheet shows the three IDs as waiting for review, as `AGENTS.md` requires after an agent pushes.

**Deliverables:**
- Rows `0.1`, `0.2`, `0.3`: Status "Agent committed (waiting for review)", Owner "Rik", "PR or commit" set to the PR URL, "Last updated" set to the date
- If the boss can't reach the sheet: the exact four values per row printed for Rik, and a line in each PR saying the sheet was updated by hand

**Test case (human, prepared by Claude):**
- *Setup:* Phase 5.1 done.
- *Action:* the boss tries the sheet; if it has no access it prints the table of changes and asks Rik to apply them, then to confirm.
- *Expected:* the sheet matches the printed table.
- *Pass signal:* Rik confirms, or a read of the sheet shows the three rows with the new status and PR links.

**Completion criteria:**
- [ ] Three rows updated
- [ ] No row set to Complete (only the reviewer who merges does that)
- [ ] Rows for 0.4–0.7 untouched

**Status:** [ ]

**Notes:**

---

## Phase 5.3 · Hand the 0.3 result to Tay for 0.4

**Goal:** Tay knows the recommended Studio bridge route and what it requires of the stack before he finishes 0.4.

**Deliverables:**
- A short note drafted by the boss for Rik to send Tay, covering:
  - links to the three PRs
  - the 0.3 recommendation in two sentences
  - the "Consequences for 0.4" bullets
  - that decision numbers 0001 and 0002 are taken and his start at 0003
  - that `docs/survey/` and `spikes/` are placeholders his 0.5 layout can move
  - that 0.2 should be re-run on his 0.6 fixture place when it's ready

**Test case (human, prepared by Claude):**
- *Setup:* 0.3 PR open.
- *Action:* the boss shows the note; Rik sends it through whatever he and Tay use.
- *Expected:* Tay has the note.
- *Pass signal:* Rik confirms it was sent.

**Completion criteria:**
- [ ] Note drafted with all items above
- [ ] Rik confirms it was sent

**Status:** [ ]

**Notes:**

---

## Phase 5.4 · Clean up and close out the plan

**Goal:** no stray worktrees, and the plan files in the repo show what actually happened.

**Deliverables:**
- `git worktree list` showing only the main checkout, plus any worktree Rik chose to keep
- A close-out PR (branch `rik/plan-phase-0-closeout`) that updates `PLAN.md`'s status board and each stage file's statuses, evidence links and notes. It also adds a revision-log entry for anything that changed

**Test case (Claude-driven):**
- *Setup:* Phases 5.1–5.3 done.
- *Action:* `git worktree list`; for each leftover agent worktree with no unpushed work, `git worktree remove <path>` (after `git worktree unlock` if needed); then open the close-out PR.
- *Expected:* only the main checkout remains, or kept worktrees are listed with a reason; every phase in the plan has a status and, if `[x]`, an evidence link.
- *Pass signal:* `git worktree list | wc -l` equals 1 plus the number of kept worktrees, and `grep -c '| \[ \] |' roadmap/plans/phase-0-survey-and-studio-bridge/PLAN.md` prints 0. An optional phase that was skipped is marked `[x]` with `NOT RUN (optional): <reason>` in its evidence cell.

**Completion criteria:**
- [ ] Worktrees cleaned up
- [ ] Every phase has a final status and evidence link
- [ ] Close-out PR open into `main`
- [ ] Rik told that the plan is closed and what is waiting on Tay

**Status:** [ ]

**Notes:**
