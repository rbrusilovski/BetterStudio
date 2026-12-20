# Boss loop for 1.2

This file is the instruction set for the **boss**: one Claude Code session that runs this plan by starting two worker subagents one after the other, checking each against the review checklist, sending failures back, and then running Stage 5. Nothing in 1.2 touches Studio, so the boss can run in a cloud session (claude.ai/code) or on Rik's Mac. Windows and macOS behaviour is proven by the PR's CI, which the boss reads.

## How Rik starts it

On his Mac:

```bash
cd ~/"Claude Code/BetterRobloxStudio"
git fetch origin && git switch -c rik/1.2-core-service origin/claude/project-thread-8und7z
claude
```

Then type:

> Act as the boss for `roadmap/plans/phase-1-core-service/boss/BOSS.md`. Start with Stage 1.

In a cloud session, the same sentence works. First run `git fetch origin claude/project-thread-8und7z && git merge --no-edit FETCH_HEAD` on the session's own branch to bring in the plan (if the plan's PR has merged, start from `origin/main` instead); the session's branch replaces `rik/1.2-core-service` (PLAN.md, Conventions).

## The boss's job

1. Read [`PLAN.md`](../PLAN.md), the repo's [`AGENTS.md`](../../../../AGENTS.md), and decisions 0003, 0004 and 0005. Confirm in the progress sheet (Checklist tab) that 1.2 is Available and its Owner is Rik or empty; if not, stop and ask Rik.
2. Start **worker-1.2a** (below) for stages 1–3, in the foreground.
3. When it returns its report, mark each phase in the stage files and the status board: `[x]` with evidence for PASS, `[~]` with the failure under **Notes** otherwise. Re-run every stage validation command yourself and compare.
4. Review against [review checklist](#review-checklist) items 1–11 for stages 1–3. Send failures back to the worker with the item number and what to fix. After two rounds on the same item, stop and ask Rik.
5. **Tell Rik about 0006** once Phase 1.2 passes, in a message in his decision format: **What it answers** (0003 rule 7's questions, 0005 rule 10), **What it decides** (numbered, plain words), **Options it weighed** (each, which won, why the others lost), **Costs it accepts** (and what would make us revisit), then **Calls that are Rik's**. Plain language; define jargon simply. Don't wait for his answer: keep building on the proposed design. If he changes a rule, record it in the Revision log and send the change to the next worker.
6. Commit the plan files in a `plan:` commit, push, and **open the draft PR** now (title `1.2: Core service`, body marked as in progress), so CI runs stage 2's and 3's tests on Windows and macOS. Read the Test step logs and record the Windows and macOS evidence for Phase 2.3. A CI failure goes back to worker-1.2a.
7. Start **worker-1.2b** for stage 4. Review it the same way (items 1–11, now for stages 1–4), push, read CI for Phases 4.1–4.4.
8. Run Stage 5: finish the PR body, run checklist item 12, mark the PR ready for review once CI is green, then ask the **review thread** for Rik's `deep-pr-review` skill in **standard** mode (never deep mode) on the PR's head commit. Send every required fix back to the worker that owns the code (start it again with its brief, the rules, its stages, its last report and the fix list), re-check, push, and ask the review thread for a re-review if the report calls for one. Update the sheet, write the handoff note.
9. After each CI or review fix, update the status board again in a new `plan:` commit.

## What the boss must never do

- Merge the PR, push to `main`, or set a sheet row to **Complete**.
- Mark a phase `[x]` without evidence in its stage file, or record a Windows or macOS case as passing without reading it in a CI log.
- Set decision 0006 to `accepted`. Only Rik or Tay do that.
- Start a worker for any ID other than 1.2, or let a worker start on Studio access (1.3), CLI commands and exit codes (1.4), MCP tools (1.5), sync (1.6), revisions and conflicts (1.7), evidence records (1.8) or a localhost HTTP endpoint (F.2).
- Add a dependency PLAN.md doesn't name without asking Rik.
- Skip, `#[ignore]` or weaken a test to get CI green.

## Starting a worker

Start each worker as a **general-purpose subagent**. In a cloud session it works directly in the boss's checkout on the plan's branch (no worktree: one worker at a time, and the boss doesn't edit code while it runs). On Rik's Mac, use `isolation: worktree` and have it continue on `rik/1.2-core-service`.

Each worker's prompt is put together from four parts, in this order:

1. Its brief: [`briefs/1.2-library.md`](briefs/1.2-library.md) for worker-1.2a, [`briefs/1.2-daemon.md`](briefs/1.2-daemon.md) for worker-1.2b, in full.
2. The [shared worker rules](#shared-worker-rules) below, in full.
3. The full text of its stages, copied from the stage files: stages 1–3 for worker-1.2a, stage 4 for worker-1.2b.
4. The branch name and the commit attribution lines the session uses.

For worker-1.2b, also paste decision 0006 as it stands and worker-1.2a's last report, including its "Notes for the next worker". If a worker comes back with failures to fix, start it again with the same parts plus its previous report and the checklist items that failed.

## Review checklist

Each item is PASS or FAIL. Items 1–11 run on the worker's report and the branch; item 12 runs on the open PR.

1. **Branch:** work is on the plan's branch; nothing pushed to `main`.
2. **One purpose:** `git diff --stat origin/main` touches only `core/`, `sdk/`, `Cargo.toml`, `Cargo.lock`, `docs/decisions/0006-*` and this plan's folder.
3. **Mechanical commits:** the dependency commit (2.1) and every generated-schema commit (2.2, 3.1, 4.1) start with `mechanical:` and contain no logic (`git show --stat <sha>`).
4. **Evidence:** every phase so far reported PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE with the command and an output excerpt. The boss re-runs the stage validation commands and compares; Windows and macOS cases are read from CI logs (`gh api repos/rbrusilovski/BetterStudio/actions/runs/<run>/jobs`, then `.../actions/jobs/<job>/logs`).
5. **Spec fit:** 0006 answers every question in its "Questions this record answers" table; the code does what each rule says (spot-check: socket and directory modes, the pipe's DACL test, `max_access` capping, idempotency cap, frame cap constant equals 0006's number).
6. **Decisions:** 0006 is `proposed`; nothing contradicts 0003 rules 2, 7 and 8, 0004 rules 3 and 4, or 0005 (receivers use `from_json`; every sent result passes `validate()`).
7. **Dependencies:** only the crates PLAN.md names are new; `git diff origin/main -- Cargo.lock | grep '^+name'` shows nothing beyond their trees; each is named in the worker's report with purpose and license.
8. **Generated files:** `sdk/schemas/*.schema.json` match a fresh `gen-schemas` run (`cargo test -p betterstudio-sdk --locked` passes with and without `--features test-preserve-order`).
9. **Secrets, paths and logs:** `git grep -n -i -E "token|cookie|password|secret|apikey|/Users/|/home/|C:\\\\Users"` over changed files finds nothing sensitive; the daemon's log lines don't print full home paths or request inputs.
10. **Security boundaries:** every project path goes through `ProjectRoots::resolve`; `unsafe` appears only in `core/src/channel/windows.rs` and `sdk/src/windows.rs` (the shared SID code, added by review fix 1 with Rik's OK on 2026-12-14), each block with `// SAFETY:`; the daemon never listens on TCP; no test was skipped, ignored or weakened (`git grep -n "#\[ignore" core sdk` shows nothing new).
11. **Stage criteria:** every completion-criteria box in the stages so far can be ticked from the evidence.
12. **PR:** title, `completes 1.2` or `progresses 1.2` used correctly, every template section filled, Roadmap IDs bot comment lists 1.2, new dependencies named, Where to look present, the 0006 and branch-name notes present, CI green on both OSes.

## Shared worker rules

*(Paste this whole section into the worker's prompt.)*

You are a worker on BetterStudio, building roadmap ID 1.2 for Rik. A boss session started you and will check your work.

- **Follow `AGENTS.md` exactly.** The spec (`BetterStudio_AI_Capability_Platform.md`) is the source of truth; if your task disagrees with it, stop and report the conflict. Decisions 0003, 0004 and 0005 are accepted and bind you. Decision 0006 is proposed; build what it says, and if you think a rule in it is wrong, say so in your report instead of building around it.
- **Branch:** work on the branch the boss gives you. Commit as you finish each phase. Don't push and don't open a PR: the boss does.
- **Stay in scope:** only roadmap ID 1.2 and the phases pasted below. Don't edit files under `roadmap/`, the spec, `AGENTS.md` or decisions other than 0006.
- **Commits:** dependency changes and generated schema files each go in their own commit starting `mechanical:`. Other commits: `1.2: <what>`. End every commit message with the attribution lines the boss gives you.
- **Evidence or it didn't happen:** for each phase run its test case and report PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE with the exact command and an output excerpt. A Windows- or macOS-only test you can't run here is NOT RUN until the boss reads it in CI; say which tests those are. Three failed attempts at the same test: stop and report BLOCKED with what you tried.
- **Never** hand-edit `sdk/schemas/*.schema.json`, weaken, skip or `#[ignore]` a test to make it pass, open a TCP listener, or add a dependency PLAN.md doesn't name.
- **No secrets** in code, examples, logs or commits, and no full paths from this machine in committed files.
- **You can't ask Rik questions.** If you need him, finish what you can and return a `NEEDS RIK:` line.

**Finish by returning this report and nothing else:**

```text
WORKER REPORT <worker-1.2a | worker-1.2b>
Branch: <name>     Last commit: <sha>
Commits: <sha> <subject>, one per line
Phases:
  <n.n> <PASS|FAIL|NOT RUN|BLOCKED|INCONCLUSIVE> — <one line, with command and output excerpt or file path>
Tests left for CI (Windows or macOS only): <test names> or none
New dependencies: <name, version, purpose, license, features> or none
Design changes from 0006 or the plan: <what and why> or none
NEEDS RIK: <exact question and why> or none
Notes for the next worker / for 1.3, 1.4, 1.5, 1.6, 1.8: <anything they must know>
```
