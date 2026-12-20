# Stage 5 · PR, standard PR review loop, merge on ✅

- **End-user goal:** 1.11 is merged into `main` after a ✅ standard PR review of its final head, the sheet says it's waiting for Rik's Complete, and Rik has every review report.
- **Validation:** the last `deep-pr-review` (standard) report for the PR's merged head says ✅ Ready to merge; CI was green on Windows, macOS and the `fixtures` job for that head; the PR is merged with that head's SHA.
- **Testing layer:** HUMAN-INTERRUPTED (0011 acceptance before 5.3; 5.3 again only if the verdict is ⏸️).
- **Depends on:** stages 1–4.

---

## Phase 5.1 · Full local check, sync with `main`, push

**Goal:** the branch is current with `main` and passes everything AGENTS.md asks.

**Deliverables:**
- `git fetch origin main && git merge --no-edit origin/main` (Tay's 1.8 or 1.10 may have merged; resolve conflicts in `revisions.rs` / `write.rs` keeping both behaviours, and re-run the suites of both); no rebase, no force-push
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `cargo test -p betterstudio-sdk --locked --features test-preserve-order`, all passing; pushed

**Test case (Claude-driven):**
- *Setup:* the boss's checkout.
- *Action:* the four commands above.
- *Expected:* all pass.
- *Pass signal:* exit 0 for each; the test summary line (`N passed, 0 failed`) recorded here.

**Completion criteria:**
- [x] Test passes
- [x] `git log origin/main..HEAD` shows no rewritten commit from `main`
- [x] Pushed

**Status:** [x]

**Notes:** 2026-12-20: origin/main unchanged since ea4cf0e (no merge needed); last full run at 81f79c5: fmt, clippy clean, 839 passed, sdk preserve-order 43 passed; only Markdown changed after it.

---

## Phase 5.2 · PR ready for review

**Goal:** the PR tells a reviewer everything AGENTS.md asks.

**Deliverables:**
- PR `1.11: Property-level diffing` (the draft from Stage 1), body starting with the session's attribution lines, every section of `.github/pull_request_template.md` filled: `completes 1.11` (or `progresses 1.11`), the plan link, "no new dependency", Where to look (history → write check → report → read → front doors → suite), the 0011 note with its amendments to 0007 rule 9 and 0010 rules 3 and 4, the client-visible changes (`studio.read` v2 and `studio.set_properties` v2 replace v1; a write that used to be refused for an unrelated change now goes ahead with a warning), the branch-name note, the evidence (commands and output, CI links, `evidence/macos-<date>/`), and that Rik asked the boss to merge on ✅
- Marked ready for review (`gh api -X POST repos/rbrusilovski/BetterStudio/pulls/<n>/ccr/ready_for_review`) once CI is green and 4.2 is `[x]`
- Sheet row 1.11: **Agent committed (waiting for review)**, Owner Rik, PR link, Notes "Made by: Rik" (if the sheet can't be reached, say so in the PR)

**Test case (Claude-driven):**
- *Setup:* the open PR.
- *Action:* `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq '.draft,.title'`; `gh api repos/rbrusilovski/BetterStudio/commits/<head>/check-runs --jq '.check_runs[]|[.name,.conclusion]|@tsv'`.
- *Expected:* `false`, the title; every check `success`.
- *Pass signal:* draft is `false` and no check run has a conclusion other than `success` or `skipped`.

**Completion criteria:**
- [ ] Test passes
- [ ] Checklist item 12 in `boss/BOSS.md` PASS
- [ ] Sheet updated (or the PR says why not)

**Status:** [ ]

**Notes:**

---

## Phase 5.3 · PR review loop (standard mode only, boss as defense)

Rik's rule (2026-12-20): "The first round of review should be standard thoroughness review NOT deep, do not run deep review under any circumstances." Every round, the first review and every re-review, runs the `deep-pr-review` skill in **standard** mode only; never pass or accept `deep` mode, even if the skill suggests it for a large PR.

**Goal:** a ✅ verdict on the PR's current head.

**Deliverables:**
- Before the first review: 0011 accepted by Rik (his message, or his explicit word for the boss to mark it), and its amendments applied in place to 0007 and 0010 in the marked format, in a commit Rik's word covers. If he hasn't answered, ask once with a decision card and wait; an unaccepted record is a review blocker
- Each round: the boss runs Rik's `deep-pr-review:deep-pr-review` skill on the PR at **standard** mode, as the **defense** (`Defense: author session`), conceding right charges and rebutting wrong ones with evidence, never changing code during the trial. Each report saved to the project's shared `pr-reviews/` folder (`pr-review_BetterStudio_<n>_<sha7>.md`) and listed in this phase's Notes with its verdict
- 🔴 or 🟡: every **upheld** item fixed (blockers and should-fix; nits fixed when cheap), each fix through the worker that owns that code, re-checked by the boss (full check, 5.1), pushed, CI green; then a **re-review** of the new head (the skill's re-review, still in standard mode, never deep). A fix that changes the write check, the read diff or the report re-runs the affected live step (4.2) with Rik first
- ⏸️: stop, and tell Rik in one message exactly what the review needs (the charge, the question, the options); resume on his answer
- At most **three** fix-and-re-review rounds; if the fourth verdict still isn't ✅, stop and ask Rik

**Test case (Claude-driven):**
- *Setup:* the ready PR, CI green.
- *Action:* run the skill; read the verdict line of the report.
- *Expected:* ✅ Ready to merge on the current head.
- *Pass signal:* the latest report's verdict is ✅ and its head SHA equals `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq .head.sha`.

**Completion criteria:**
- [ ] Test passes
- [ ] Every upheld item in every earlier report is fixed, and the re-review says so
- [ ] Every report saved in `pr-reviews/` and linked here

**Status:** [ ]

**Notes:**

---

## Phase 5.4 · Merge on ✅, sheet, handoff

**Goal:** 1.11 is in `main`.

**Deliverables:**
- Final `plan:` commit with the status board; CI green on it; then a **re-check that the ✅ still holds**: if the plan commit is the only change since the reviewed head (`git diff --stat <reviewed>..<head>` lists only this plan's folder), merge; otherwise re-review first
- Squash merge: `gh api -X PUT repos/rbrusilovski/BetterStudio/pulls/<n>/merge -f merge_method=squash -f sha=<head>` (Rik's standing instruction for this plan; PLAN.md Conventions)
- Sheet row 1.11 stays **Agent committed**, Notes "Merged <sha> after ✅ standard review; Complete needs Rik's OK" (never set Complete)
- Handoff message to Rik: merged SHA, the review reports and verdicts, what 1.11 leaves to 1.8 and 1.10, and the one-line ask to OK the sheet's Complete

**Test case (Claude-driven):**
- *Setup:* the ✅ PR.
- *Action:* the merge call; `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq '.merged,.merge_commit_sha'`.
- *Expected:* `true` and a SHA.
- *Pass signal:* `.merged` is `true`.

**Completion criteria:**
- [ ] Test passes
- [ ] Sheet row updated (not Complete)
- [ ] Handoff sent

**Status:** [ ]

**Notes:**
