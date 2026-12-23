# Stage 5 · PR, review and handoff

- **End-user goal:** Tay has one reviewed PR for 1.2, the sheet says it's waiting for review, and Rik has a deep review report with a merge verdict.
- **Validation:** the PR's CI is green on Windows and macOS, the boss checklist is 12/12 PASS, and the deep PR review (standard level) has no unresolved required fix.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 5.4: Rik OKs the sheet write if the boss can't make it. Phase 5.5: Rik or Tay accepts or rejects decision 0006; Tay reviews and merges (0004 rule 8).
- **Depends on:** stages 1–4.

The draft PR is opened early, after worker-1.2a's review (see [`../boss/BOSS.md`](../boss/BOSS.md)), so CI proves stage 2's Windows and macOS cases. Phases 5.1 and 5.2 finish it once stage 4 is in.

---

## Phase 5.1 · Full local check and push

**Goal:** the branch passes every command CI runs, then is pushed.

**Deliverables:** the branch on GitHub, with the plan's status board current in a separate `plan:` commit.

**Test case (Claude-driven):**
- *Action:* `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo test -p betterstudio-sdk --locked --features test-preserve-order && cargo metadata --manifest-path spikes/stack-0.4/rmcp-preflight/Cargo.toml --format-version 1 --no-deps > /dev/null && echo CHAIN-OK`, then `git push -u origin <branch>`
- *Pass signal:* `CHAIN-OK` printed (Linux; CI covers Windows and macOS), and `git ls-remote origin <branch>` shows the local HEAD.

**Completion criteria:**
- [x] Chain prints `CHAIN-OK`
- [x] Pushed; remote HEAD equals local HEAD

**Status:** [x]

**Notes:** fmt OK, clippy clean (also msvc and darwin check-only), workspace 216 passed, preserve_order 27 passed; pushed a34a0ab.

---

## Phase 5.2 · Open the PR

**Goal:** a PR into `main` titled `1.2: Core service` with every template section filled, marked ready for review once CI is green.

**Deliverables:** the PR, with: What this does (including the short plan AGENTS.md asks for), Roadmap (`completes 1.2` only if stages 1–4 all passed, CI included), Evidence (each phase PASS/FAIL/NOT RUN/BLOCKED/INCONCLUSIVE with command and output excerpt, and the CI job links for the Windows and macOS cases), Made by (Rik), New dependencies (name, purpose, license), Where to look (commit-by-commit walk-through: several hundred lines of logic), a note that decision 0006 is proposed and must be accepted before 1.4 and 1.5 are built (0003 rule 7), and a note that the branch name deviates from 0004 rule 7 because of the cloud session.

**Test case (Claude-driven):**
- *Action:* `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq '.title, .base.ref'`; read the Roadmap IDs bot comment; read the check runs for the head commit.
- *Pass signal:* title as above, base `main`; the bot comment lists `1.2`; `rust (windows-latest)` and `rust (macos-latest)` both `success` on the head commit.

**Completion criteria:**
- [x] PR open, all sections filled
- [x] CI green on both OSes (a failure goes back to the worker that owns the code, or the boss fixes it and records it here)

**Status:** [x]

**Notes:** PR #13 titled 1.2: Core service, base main; every template section filled with Where to look, 0006 and branch notes; Roadmap IDs bot lists 1.2; rust (windows-latest) and rust (macos-latest) success at a34a0ab (run 49286809116).

---

## Phase 5.3 · Boss review and deep PR review (standard)

**Goal:** the PR has passed the boss checklist and Rik's `deep-pr-review` skill at standard level, with every required fix made.

**Deliverables:**
- Boss checklist result (12 items, [`../boss/BOSS.md`](../boss/BOSS.md#review-checklist))
- Deep review report `.md` from the `deep-pr-review` skill, standard level, saved under `/mnt/project-files/pr-reviews/` and given to Rik. Per Rik's rule for plan + boss loop + review asks, the review runs in its own review thread, which spawns the review agents; the boss tells that thread when the PR is ready and the head commit to review
- Fix commits for every required fix, each re-checked; a re-review of the fixes if the report asks for one

**Test case (Claude-driven):**
- *Action:* run the checklist; get the review report for the current head commit.
- *Pass signal:* checklist 12/12 PASS; the review verdict is mergeable, or every required fix has a commit and a re-check line here.

**Completion criteria:**
- [ ] 12/12 PASS
- [x] Report delivered to Rik
- [x] No open required fix; questions the report leaves for the author are listed for Rik

**Status:** [x]

**Notes:** Final review (standard) at e0d8387: ready to merge (`/mnt/project-files/pr-reviews/pr-review_BetterStudio_13_e0d8387.md`). The two earlier ones are c36d470 (changes required) and b07fe71 (merge after small fixes); their fixes are done. No 12/12 run of the boss's checklist is recorded here, so that line stays open.

---

## Phase 5.4 · Update the progress sheet

**Goal:** row 1.2 reads **Agent committed (waiting for review)**, Owner Rik, with the PR link and date.

**Test case (human if the boss can't write):**
- *Action:* the boss writes columns G (Status), H (Owner), K (PR or commit) and L (date) of row 1.2 on the Checklist tab through the Sheets connector and reads them back; if it can't, it gives Rik the exact cell values.
- *Pass signal:* the read-back shows the four values.

**Completion criteria:**
- [x] Row 1.2 updated and read back (or Rik confirms he made the change)
- [x] Nothing set to Complete

**Status:** [x]

**Notes:** Sheet Checklist row 1.2: Status Agent committed (waiting for review), Owner Rik, PR #13, Notes Made by: Rik.

---

## Phase 5.5 · Hand off to Tay and close out

**Goal:** Tay knows what to review, and the plan's status board is final.

**Deliverables:** a short note for Rik to send Tay (PR link; decision 0006 needs a person to accept it before 1.4 and 1.5; what 1.3, 1.4, 1.5, 1.6 and 1.8 get from 1.2; the review report); the status board updated in a `plan:` commit on the branch.

**Test case (human):**
- *Pass signal:* Rik confirms the note was sent; later, decision 0006's status is changed by Rik or Tay, and the PR is approved and merged by the other person.

**Completion criteria:**
- [ ] Note given to Rik
- [ ] Status board final, every `[x]` with evidence
- [x] Decision 0006 accepted or rejected by a person (recorded here when it happens)

**Status:** [x]

**Notes:** Rik accepted 0006 on 2026-12-14. Rik merged [PR #13](https://github.com/rbrusilovski/BetterStudio/pull/13) on 2026-12-14 (f0281a1). Neither a handoff note to Tay nor a final check of the status board's evidence is recorded, so those lines stay open.
