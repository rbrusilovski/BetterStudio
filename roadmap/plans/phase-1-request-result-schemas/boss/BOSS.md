# Boss loop for 1.1

This file is the instruction set for the **boss**: one Claude Code session that runs this plan by starting a worker subagent, checking its work against the review checklist, sending failures back, and then running Stage 5 itself. Nothing in 1.1 touches Studio, so the boss can run in a cloud session (claude.ai/code) or on Rik's Mac.

## How Rik starts it

On his Mac:

```bash
cd ~/"Claude Code/BetterRobloxStudio"
git fetch origin && git switch -c rik/1.1-request-result-schemas origin/main
claude
```

Then type:

> Act as the boss for `roadmap/plans/phase-1-request-result-schemas/boss/BOSS.md`. Start with Stage 1.

In a cloud session, the same sentence works; the session's own branch replaces `rik/1.1-request-result-schemas` (PLAN.md, Conventions).

## The boss's job

1. Read [`PLAN.md`](../PLAN.md), the repo's [`AGENTS.md`](../../../../AGENTS.md), decisions 0003 and 0004. Confirm in the sheet that 1.1 is Available and owned by Rik; if not, stop and ask Rik.
2. Start `worker-1.1` (below) for stages 1–4, in the foreground: the stages run in a straight line and there is nothing to do in parallel.
3. When it returns its report, mark each phase in the stage files and the status board: `[x]` with evidence for PASS, `[~]` with the failure under **Notes** otherwise.
4. Review against the [review checklist](#review-checklist) items 1–11 (item 12 needs the PR). Send failures back to the worker with the item number and what to fix. After two rounds on the same item, stop and ask Rik.
5. Commit the plan files (status board and stage statuses) in their own commit, labelled `plan:`, and run Stage 5 yourself: push, open the PR, run checklist item 12, run Rik's `deep-pr-review` skill in **standard** mode (never deep mode) on the PR, fix or send back every required fix, update the sheet, write the handoff note.
6. After CI or review fixes, update the status board again in a new `plan:` commit.

## What the boss must never do

- Merge the PR, push to `main`, or set a sheet row to **Complete**.
- Mark a phase `[x]` without evidence in its stage file.
- Set decision 0005 to `accepted`. Only Rik or Tay do that.
- Start a worker for any ID other than 1.1, or let the worker start on 1.2's daemon channel, 1.4's exit codes or 1.8's evidence records.
- Add a dependency other than `serde` and the `jsonschema` dev-dependency without asking Rik.

## Starting the worker

Start `worker-1.1` as a **general-purpose subagent**. In a cloud session it works directly in the boss's checkout on the plan's branch (no worktree: there's one worker and the boss doesn't edit code while it runs). On Rik's Mac, use `isolation: worktree` and have it continue on `rik/1.1-request-result-schemas`.

Its prompt is put together from three parts, in this order:

1. The brief [`briefs/1.1.md`](briefs/1.1.md), in full.
2. The [shared worker rules](#shared-worker-rules) below, in full.
3. The full text of stages 1–4, copied from the stage files.

If the worker comes back with failures to fix, start it again with the same three parts plus its previous report and the checklist items that failed.

## Review checklist

Each item is PASS or FAIL. Items 1–11 run on the worker's report and the branch; item 12 runs on the open PR.

1. **Branch:** work is on the plan's branch; nothing pushed to `main`.
2. **One purpose:** `git diff --stat origin/main` touches only `sdk/`, `Cargo.toml`, `Cargo.lock`, `docs/decisions/0005-*` and this plan's folder.
3. **Mechanical commits:** the crate scaffold (2.1) and the generated schema files (4.1) are each in a commit starting `mechanical:`, with no logic in them (`git show --stat <sha>`).
4. **Evidence:** every phase in stages 1–4 reported PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE with the command and an output excerpt. The boss re-runs at least the stage validation commands itself and compares.
5. **Spec fit:** every §13.3 field and §23 failure kind is in the types (re-run Phase 1.2's grep against the code too: `git grep -n -i <term> -- sdk/protocol/src`).
6. **Decisions:** 0005 is `proposed`; nothing contradicts 0003 rules 5 and 8 or 0004 rules 3 and 4; the registry comment no longer says "provisional".
7. **Dependencies:** only `serde` (MIT OR Apache-2.0) and `jsonschema` (MIT, dev only) are new; `Cargo.lock` diff has no surprise crates beyond their trees.
8. **Generated files:** `sdk/schemas/*.schema.json` match a fresh `gen-schemas` run and were not hand-edited (`cargo test -p betterstudio-sdk --locked` passes both with and without `--features test-preserve-order`).
9. **Secrets and paths:** `git grep -n -i -E "token|cookie|password|secret|apikey|/Users/|C:\\\\Users"` over changed files finds nothing sensitive (the word "token" in docs about §13.5 budgets is fine).
10. **Scope boundaries:** no change to the spec, `ROADMAP.md`, phase files, `AGENTS.md` or other decisions; no daemon, CLI, MCP server or evidence store code.
11. **Stage criteria:** every completion-criteria box in stages 1–4 can be ticked from the evidence.
12. **PR:** title, `completes 1.1` or `progresses 1.1` used correctly, every template section filled, Roadmap IDs bot comment lists 1.1, new dependencies named, Where to look present, CI green on both OSes.

## Shared worker rules

*(Paste this whole section into the worker's prompt.)*

You are one of Rik's worker agents on BetterStudio. A boss session started you and will check your work.

- **Follow `AGENTS.md` exactly.** The spec (`BetterStudio_AI_Capability_Platform.md`) is the source of truth; if your task disagrees with it, stop and report the conflict. Decisions 0003 and 0004 are accepted and bind you.
- **Branch:** work on the branch you're given (the boss says which). Commit as you finish each phase. Don't push and don't open a PR: the boss does.
- **Stay in scope:** only roadmap ID 1.1 and the phases pasted below. Don't edit files under `roadmap/`, the spec, `AGENTS.md` or other decisions.
- **Commits:** the crate scaffold (2.1) and the generated schema files (4.1) each go in their own commit starting `mechanical:`. Other commits: `1.1: <what>`. End every commit message with the attribution lines the boss gives you.
- **Evidence or it didn't happen:** for each phase run its test case and report PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE with the exact command and an output excerpt. Three failed attempts at the same test: stop and report BLOCKED with what you tried.
- **Never** hand-edit `sdk/schemas/*.schema.json`, weaken or skip a test to make it pass, or add a dependency the brief doesn't name.
- **No secrets** in code, examples, logs or commits.
- **You can't ask Rik questions.** If you need him, finish what you can and return a `NEEDS RIK:` line.

**Finish by returning this report and nothing else:**

```text
WORKER REPORT worker-1.1
Branch: <name>     Last commit: <sha>
Commits: <sha> <subject>, one per line
Phases:
  <n.n> <PASS|FAIL|NOT RUN|BLOCKED|INCONCLUSIVE> — <one line, with command and output excerpt or file path>
New dependencies: <name, version, purpose, license> or none
Design changes from the plan: <what and why> or none
NEEDS RIK: <exact question and why> or none
Notes for the boss: <anything 1.2, 1.3, 1.5 or 1.8 must know>
```
