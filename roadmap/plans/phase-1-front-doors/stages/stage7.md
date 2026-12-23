# Stage 7 · PR, review and handoff

- **End-user goal:** Tay has one reviewed PR for 1.4 and 1.5, the sheet says it's waiting for review, and Rik has a deep review report with a merge verdict.
- **Validation:** the PR's CI is green on Windows and macOS (and the `fixtures` job), the live runs are recorded (or Rik's call to merge without one is), the boss checklist is 12/12 PASS, and the deep PR review (standard level) has no unresolved required fix.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 7.4: Rik OKs the sheet write if the boss can't make it. Phase 7.5: Rik or Tay accepts or rejects decision 0008; Tay reviews and merges (0004 rule 8).
- **Depends on:** stages 1–6.

The draft PR is opened early, after worker-1.4a's review (see [`../boss/BOSS.md`](../boss/BOSS.md)), so CI proves stage 2 on Windows and macOS. Phases 7.1 and 7.2 finish it once stage 6 is in.

---

## Phase 7.1 · Full local check and push

**Goal:** the branch passes every command CI runs, then is pushed.

**Deliverables:** the branch on GitHub, with the plan's status board current in a separate `plan:` commit.

**Test case (Claude-driven):**
- *Action:* `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo test -p betterstudio-sdk --locked --features test-preserve-order && cargo metadata --manifest-path spikes/stack-0.4/rmcp-preflight/Cargo.toml --format-version 1 --no-deps > /dev/null && python3 -m unittest discover -s fixtures/roblox -p "test_*.py" && python3 -m unittest discover -s fixtures/blender -p "test_*.py" && (cd fixtures/roblox/checker && npm ci && node --test) && echo CHAIN-OK`, then `git push -u origin <branch>`
- *Pass signal:* `CHAIN-OK` printed (Linux; CI covers Windows and macOS), and `git ls-remote origin <branch>` shows the local HEAD.

**Completion criteria:**
- [x] Chain prints `CHAIN-OK`
- [x] Pushed; remote HEAD equals local HEAD

**Status:** [x]

**Notes:** PASS: the full chain (fmt, clippy -D warnings, workspace tests, sdk preserve_order tests, stack-0.4 cargo metadata, fixtures roblox+blender unittest OK, checker node --test pass 25 fail 0) printed CHAIN-OK at ea4eb1a. No betterstudio process left.

---

## Phase 7.2 · Open the PR

**Goal:** a PR into `main` titled `1.4, 1.5: CLI and MCP server` with every template section filled, marked ready for review once CI is green and the live runs are in (or Rik has said to go without the Windows run).

**Deliverables:** the PR, with: What this does (including the short plan AGENTS.md asks for), Roadmap (`completes 1.4, 1.5` only if stages 1–6 all passed, CI and both live runs included; else `progresses 1.4, 1.5`), Evidence (each phase PASS/FAIL/NOT RUN/BLOCKED/INCONCLUSIVE with command and output excerpt, CI job links for Windows and macOS, links to `evidence/macos-*` and `evidence/windows-*`), Made by (Rik), New dependencies (`clap` and its tree, MIT OR Apache-2.0; `rmcp` `server` and `transport-io` features and their tree; new tokio features), Where to look (commit-by-commit walk-through), the list of mechanical commits, a note that decision 0008 is proposed (and that it amends 0007 rule 6 only once accepted), and a note that the branch name deviates from 0004 rule 7 because of the cloud session.

**Test case (Claude-driven):**
- *Action:* `gh api repos/rbrusilovski/BetterStudio/pulls/<n> --jq '.title, .base.ref'`; read the Roadmap IDs bot comment; read the check runs for the head commit.
- *Pass signal:* title as above, base `main`; the bot comment lists `1.4` and `1.5`; `rust (windows-latest)`, `rust (macos-latest)` and `fixtures` all `success` on the head commit.

**Completion criteria:**
- [x] Every template section filled
- [x] CI green on the head commit
- [x] Marked ready for review (`gh api -X POST repos/rbrusilovski/BetterStudio/pulls/<n>/ccr/ready_for_review`) only after CI is green and 6.2 is `[x]` (and 6.3, unless Rik has said to go without it)

**Status:** [x]

**Notes:** PASS: every template section filled (What this does with short plan, Roadmap completes 1.4, 1.5, Evidence with CI run links and both live runs, Made by Rik, New dependencies, Where to look, mechanical commits, 0008 proposed + 0007 rule 6 note, branch note, handoff). Check runs at 3e83b02: rust (windows-latest), rust (macos-latest), fixtures, roadmap-ids all success. Marked ready for review 2026-12-16.

---

## Phase 7.3 · Boss review and deep PR review (standard)

**Goal:** the PR passes the boss checklist and Rik's deep PR review at standard level, with every required fix made.

**Deliverables:** checklist 12/12 PASS recorded here; a deep review report at `/mnt/project-files/pr-reviews/pr-review_BetterStudio_<n>_<sha7>.md` written by the review thread; every required fix made through the worker that owns the code, re-checked, pushed; a re-review if the report asks for one.

**Test case (Claude-driven):**
- *Action:* the boss runs checklist items 1–12, then asks the review thread for the `deep-pr-review` skill at **standard** level on the head commit, and reads the report.
- *Pass signal:* checklist 12/12 PASS; the latest report's verdict is merge-ready, or every required fix it lists is marked done with the commit that did it.

**Completion criteria:**
- [x] Checklist 12/12 PASS
- [x] Deep review report saved; every required fix done or answered with Rik's call
- [ ] A fix that touches auto-start, the MCP server's stdio handling or `connect`'s writes gets the affected live step re-run by the person

**Status:** [x]

**Notes:** Boss checklist at 3e83b02, all PASS: 1 branch (claude/project-thread-8yobo0, nothing on main); 2 one purpose (plus 1.3's test-only Windows fixes and record, by Rik's ask); 3 mechanical commits 293a02d, f98604b, 21e5003, c27acc7, 8ed46aa, 3c279a6 hold no logic; 4 evidence re-run and CI logs read; 5 spec fit spot-checked (one JSON value, --write, doctor starts nothing, connect writes only .betterstudio/); 6 0008 proposed, Rik's 4 calls recorded, 0007 untouched; 7 new crates only clap tree + pastey (rmcp server); 8 gen-schemas 13 up to date, preserve_order tests pass; 9 no secrets, home paths or Studio ids in changed files or evidence; 10 no TCP listener, no unsafe in sdk/cli, no new #[ignore]; 11 every stage criterion ticked from evidence; 12 PR title, completes 1.4, 1.5, sections, bot comment, CI green. Deep review (standard) at ddffb8a: changes required (/mnt/project-files/pr-reviews/pr-review_BetterStudio_15_ddffb8a.md). Fix 1 worker-1.4b 575e14a; fixes 4-7 worker-1.5 d1b78fc, a47076b, c8508bc; fix 2 worker-1.4a 1ae2746; fix 3 PR body by the boss; C19 Rik's call exit 4, worker-1.4b 9d66161; C12 unproven until Tay runs LIVE.md step 8 (Rik's call). Boss re-ran fmt, clippy, workspace tests, preserve_order tests and gen-schemas (13 up to date): all PASS. Re-review at 1635950: merge after small fixes (pr-review_BetterStudio_15_1635950.md). Both should-fix items done by the boss (a doc comment and regenerated schemas, too small for a worker restart; and the PR body's evidence). Boss re-run at the new head: workspace 508 passed, 0 failed, 11 ignored; preserve_order 48; gen-schemas 13 up to date; fmt and clippy PASS. Still required before merge: 0008 accepted by Rik or Tay. Done at f6fc509. Rik accepted 0008 on 2026-12-16, before the merge. No re-run of the live steps after the review fixes is recorded, so that line stays open.

---

## Phase 7.4 · Update the progress sheet

**Goal:** the sheet shows 1.4 and 1.5 waiting for review.

**Deliverables:** rows 1.4 and 1.5 in the Checklist tab: Status **Agent committed (waiting for review)**, Owner Rik, PR link in column K, date in L, a one-line note in M (for example "Windows live run pending" if it is).

**Test case (human-confirmed):**
- *Action:* the boss writes the rows with the Google Sheets connector, or asks Rik to if it can't.
- *Pass signal:* reading the rows back shows the values above. Never **Complete** (AGENTS.md).

**Completion criteria:**
- [x] Both rows read back as above
- [x] Neither row set to Complete

**Status:** [x]

**Notes:** PASS: written with the Sheets connector and read back. Neither row Complete. (A first write hit row 11, 1.3, by an off-by-one; restored at once to its exact earlier values and read back.)

---

## Phase 7.5 · Hand off to Tay and close out

**Goal:** Tay knows what to review, and the plan's status board is final.

**Deliverables:** a handoff note in the PR (a comment, or the description's last section): what to review first (0008, then the Where-to-look order), the live evidence, what Rik decided on 0008's calls, and anything open (for example the Windows run); the status board's final `plan:` commit.

**Test case (human):**
- *Action:* Rik or Tay accepts or rejects 0008; Tay reviews and merges.
- *Pass signal:* 0008's status changed by a person, and the PR merged by Rik or Tay. The boss never merges.

**Completion criteria:**
- [x] Handoff note posted
- [x] Status board final
- [x] 0008's status set by a person, not the boss (Rik accepted it 2026-12-16; the boss wrote the line at his request)

**Status:** [x]

**Notes:** Rik accepted 0008 on 2026-12-16 and asked to keep Tay's Windows check of an `mcp`-started daemon (LIVE.md step 8) marked unproven. Answered 2026-12-20 by Tay's 1.9 runs: the daemon outlives a headless Claude Code on Windows (PLAN.md, Revision log). Handoff note is the PR description's Handoff section. Rik merged [PR #15](https://github.com/rbrusilovski/BetterStudio/pull/15) on 2026-12-16 (e55fe19).
