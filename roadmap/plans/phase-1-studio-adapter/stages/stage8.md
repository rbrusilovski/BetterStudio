# Stage 8 · PR, review and handoff

- **End-user goal:** Tay has one reviewed PR for 1.3, the sheet says it's waiting for review, and Rik has a deep review report with a merge verdict.
- **Validation:** the PR's CI is green on Windows and macOS (and the `fixtures` job), both live runs are recorded, the boss checklist is 12/12 PASS, and the deep PR review (standard level) has no unresolved required fix.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 8.4: Rik OKs the sheet write if the boss can't make it. Phase 8.5: Rik or Tay accepts or rejects decision 0007; Tay reviews and merges (0004 rule 8).
- **Depends on:** stages 1–7.

The draft PR is opened early, after worker-1.3a's review (see [`../boss/BOSS.md`](../boss/BOSS.md)), so CI proves stage 2's Windows and macOS cases. Phases 8.1 and 8.2 finish it once stage 7 is in.

---

## Phase 8.1 · Full local check and push

**Goal:** the branch passes every command CI runs, then is pushed.

**Deliverables:** the branch on GitHub, with the plan's status board current in a separate `plan:` commit.

**Test case (Claude-driven):**
- *Action:* `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo test -p betterstudio-sdk --locked --features test-preserve-order && cargo metadata --manifest-path spikes/stack-0.4/rmcp-preflight/Cargo.toml --format-version 1 --no-deps > /dev/null && python3 -m unittest discover -s fixtures/roblox -p "test_*.py" && python3 -m unittest discover -s fixtures/blender -p "test_*.py" && (cd fixtures/roblox/checker && npm ci && node --test) && echo CHAIN-OK`, then `git push -u origin <branch>`
- *Pass signal:* `CHAIN-OK` printed (Linux; CI covers Windows and macOS), and `git ls-remote origin <branch>` shows the local HEAD.

**Completion criteria:**
- [x] Chain prints `CHAIN-OK`
- [x] Pushed; remote HEAD equals local HEAD

**Status:** [x]

**Notes:** PASS at the stage 7 head: fmt, clippy, cargo test --workspace (401 passed, 0 failed, 9 ignored live), sdk with test-preserve-order, 0.4 manifest loads, Roblox unittest OK (3), Blender OK (6), checker npm ci + node --test 25 pass 0 fail. Pushed.

---

## Phase 8.2 · Open the PR

**Goal:** a PR into `main` titled `1.3: Studio adapter and capability probe` with every template section filled, marked ready for review once CI is green and both live runs are in.

**Deliverables:** the PR, with: What this does (including the short plan AGENTS.md asks for), Roadmap (`completes 1.3` only if stages 1–7 all passed, CI and both live runs included; else `progresses 1.3`), Evidence (each phase PASS/FAIL/NOT RUN/BLOCKED/INCONCLUSIVE with command and output excerpt, the CI job links for the Windows and macOS cases, and links to `evidence/macos-*` and `evidence/windows-*`), Made by (Rik), New dependencies (`rmcp` `=3.13.0`, Apache-2.0, and its tree; new tokio features), Where to look (commit-by-commit walk-through: several hundred lines of logic), a list of the mechanical commits, a note that decision 0007 is proposed and must be accepted before 1.4–1.6 build on it, the AGENTS.md edit called out for Tay, the pinned-link edits listed, and a note that the branch name deviates from 0004 rule 7 because of the cloud session.

**Test case (Claude-driven):**
- *Action:* `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq '.title, .base.ref'`; read the Roadmap IDs bot comment; read the check runs for the head commit.
- *Pass signal:* title as above, base `main`; the bot comment lists `1.3`; `rust (windows-latest)`, `rust (macos-latest)` and `fixtures` all `success` on the head commit.

**Completion criteria:**
- [ ] Every template section filled
- [ ] CI green on the head commit
- [ ] Marked ready for review (`gh api -X POST repos/rbrusilovski/BetterStudio/pulls/<n>/ccr/ready_for_review` or equivalent) only after CI is green and 6.2 and 6.3 are `[x]`

**Status:** [ ]

**Notes:**

---

## Phase 8.3 · Boss review and deep PR review (standard)

**Goal:** the PR passes the boss checklist and Rik's deep PR review at standard level, with every required fix made.

**Deliverables:** checklist 12/12 PASS recorded here; a deep review report at `/mnt/project-files/pr-reviews/pr-review_BetterStudio_<n>_<sha7>.md` written by the review thread; every required fix made through the worker that owns the code, re-checked, pushed; a re-review if the report asks for one.

**Test case (Claude-driven):**
- *Action:* the boss runs checklist items 1–12, then asks the review thread for the `deep-pr-review` skill at **standard** level on the head commit, and reads the report.
- *Pass signal:* the latest report's verdict has no unresolved required fix, and the boss lists each fix with the commit that made it.

**Completion criteria:**
- [ ] Checklist 12/12 PASS
- [ ] Latest deep review: no required fix left open
- [ ] A fix that touched the write template or the connection has its live test re-run by a person (Stage 6), or the PR says it wasn't and why

**Status:** [ ]

**Notes:**

---

## Phase 8.4 · Update the progress sheet

**Goal:** the sheet shows 1.3 waiting for review.

**Deliverables:** Checklist tab, row 1.3: Status **Agent committed (waiting for review)**, Owner Rik, PR link in column K, date in L, Notes "Made by: Rik". Never **Complete**.

**Test case (Claude-driven):**
- *Action:* read the row back after writing it.
- *Pass signal:* the read shows exactly those values. If the boss can't write the sheet (or auto mode blocks it), it asks Rik to OK the write or make it, and this phase waits.

**Completion criteria:**
- [ ] Row reads back as above

**Status:** [ ]

**Notes:**

---

## Phase 8.5 · Hand off to Tay and close out

**Goal:** Tay knows what to review and what's decided, and the plan says what's left.

**Deliverables:** a handoff message to Rik (for Tay) with the PR link, the review verdict, what 0007 decides in Rik's decision format if he hasn't answered yet, the live-run findings (atomicity, undo cost, offline, player input) in plain words, and what 1.4, 1.5, 1.6 and 1.7 can now build on; the status board final in a `plan:` commit.

**Test case (handed to a person):**
- *Action:* Rik or Tay accepts or rejects 0007 and reviews the PR.
- *Pass signal:* 0007's status changed by a person; the PR approved by the other person. The boss never merges.

**Completion criteria:**
- [ ] Handoff sent; status board final
- [ ] 0007 status set by a person (recorded here when it happens)

**Status:** [ ]

**Notes:**
