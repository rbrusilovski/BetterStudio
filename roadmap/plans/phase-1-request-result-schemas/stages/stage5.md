# Stage 5 · PR, review and handoff

- **End-user goal:** Tay has one reviewed PR for 1.1, the sheet says it's waiting for review, and Rik has a deep review report with a merge verdict.
- **Validation:** the PR's CI is green on Windows and macOS, the boss checklist is 12/12 PASS, and the deep PR review (standard level) has no unresolved "must fix" item.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 5.4: Rik OKs the sheet write if the boss can't make it. Phase 5.5: Rik or Tay accepts or rejects decision 0005; Tay reviews and merges (0004 rule 8).
- **Depends on:** stages 1–4.

---

## Phase 5.1 · Full local check and push

**Goal:** the branch passes every command CI runs, then is pushed.

**Deliverables:** the branch on GitHub, with the plan files' status board current in a separate commit.

**Test case (Claude-driven):**
- *Action:* `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo test -p betterstudio-sdk --locked --features test-preserve-order && cargo metadata --manifest-path spikes/stack-0.4/rmcp-preflight/Cargo.toml --format-version 1 --no-deps > /dev/null`, then `git push -u origin <branch>`
- *Pass signal:* the chain exits 0 (Linux; CI covers Windows and macOS), and `git ls-remote origin <branch>` shows the local HEAD.

**Completion criteria:**
- [x] Chain exits 0
- [x] Pushed; remote HEAD equals local HEAD

**Status:** [x]

**Notes:**

Boss: chain CHAIN-OK on Linux; pushed 4b49145, then the review fixes.

---

## Phase 5.2 · Open the PR

**Goal:** a draft PR into `main` titled `1.1: Request and result schemas` with every template section filled.

**Deliverables:** the PR, with: What this does (including the short plan AGENTS.md asks for), Roadmap (`completes 1.1` only if stages 1–4 all passed), Evidence (each phase PASS/FAIL/NOT RUN/BLOCKED/INCONCLUSIVE with command and output excerpt), Made by ("Rik's agent"), New dependencies (name, purpose, license), Where to look (commit-by-commit walk-through, since this is several hundred lines of logic), and a note that the branch name deviates from 0004 rule 7 because of the cloud session.

**Test case (Claude-driven):**
- *Action:* `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq '.title, .base.ref, .draft'`; read the Roadmap IDs bot comment.
- *Pass signal:* title as above, base `main`; the bot comment lists `1.1`.

**Completion criteria:**
- [x] PR open, all sections filled
- [x] CI `rust (windows-latest)` and `rust (macos-latest)` green (if CI fails, the fix goes back through the worker or the boss fixes it on the branch and records it here)

**Status:** [x]

**Notes:**

PR #11 opened as a draft; roadmap-ids bot comment lists 1.1; CI green on Windows and macOS for 4b49145.

---

## Phase 5.3 · Boss review and deep PR review (standard)

**Goal:** the PR has passed the boss checklist and Rik's `deep-pr-review` skill at standard level, with every required fix made.

**Deliverables:**
- Boss checklist result (12 items, [`../boss/BOSS.md`](../boss/BOSS.md#review-checklist))
- Deep review report `.md` from the `deep-pr-review` skill, standard level, attached for Rik
- Fix commits for any "must fix" findings, each re-checked

**Test case (Claude-driven):**
- *Action:* run the checklist; run the deep review on the PR.
- *Pass signal:* checklist 12/12 PASS; review verdict is mergeable, or every required fix has a commit and a re-check line.

**Completion criteria:**
- [x] 12/12 PASS
- [x] Report delivered to Rik
- [x] No open "must fix"

**Status:** [x]

**Notes:**

Checklist 12/12 PASS; deep review (standard) 🔴 with a 7-item fix list, all applied in round 2 and re-checked by the boss (CHAIN-OK; Python jsonschema rejects `fixture-place\n`).

---

## Phase 5.4 · Update the progress sheet

**Goal:** row 1.1 reads **Agent committed (waiting for review)**, Owner Rik, with the PR link and date.

**Test case (human if the boss can't write):**
- *Action:* boss writes columns G, H, K, L of row 1.1 on the Checklist tab through the Sheets connector and reads them back; if it can't, it gives Rik the exact cell values.
- *Pass signal:* the read-back shows the four values.

**Completion criteria:**
- [x] Row 1.1 updated and read back (or Rik confirms he made the change)
- [x] Nothing set to Complete

**Status:** [x]

**Notes:**

Read back 2026-12-14: G "Agent committed (waiting for review)", H Rik, K https://github.com/rbrusilovski/BetterStudio/pull/11, L Dec 14, 2026.

---

## Phase 5.5 · Hand off to Tay and close out

**Goal:** Tay knows what to review, and the plan's status board is final.

**Deliverables:** a short note for Rik to send Tay (PR link, decision 0005 needs a person to accept it, what 1.2, 1.3 and 1.8 get from it); the status board updated in the plan commit on the branch.

**Test case (human):**
- *Pass signal:* Rik confirms the note was sent; later, decision 0005's status is changed by Rik or Tay, and the PR is approved and merged by the other person.

**Completion criteria:**
- [x] Note given to Rik
- [x] Status board final, every `[x]` with evidence
- [x] Decision 0005 accepted or rejected by a person (recorded here when it happens)

**Status:** [x]

**Notes:**

Handoff note given to Rik 2026-12-14. Decision 0005 accepted by Rik on 2026-12-14. Rik then answered both remaining questions: `unknown` state (R12) and the file-name rule were added (c6de361, fd93ba6, c143313; CHAIN-OK).

Final review (standard) at 0064bb9: merge after small fixes. Rik merged [PR #11](https://github.com/rbrusilovski/BetterStudio/pull/11) on 2026-12-14 (44491aa).
