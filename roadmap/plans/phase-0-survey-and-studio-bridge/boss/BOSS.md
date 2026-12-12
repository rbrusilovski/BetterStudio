# Boss loop for 0.1, 0.2 and 0.3

This file is the instruction set for the **boss**: one Claude Code session on Rik's Mac that runs this plan by starting worker subagents, checking their work and stopping for Rik where a person is needed. Workers each get their own context window and git worktree, so their work and files never mix.

## How Rik starts it

```bash
cd ~/"Claude Code/BetterRobloxStudio"
git fetch origin
git checkout rik/plan-phase-0-0.1-0.3     # or: git checkout main && git pull, once this plan is merged
claude
```

Then type:

> Act as the boss for `roadmap/plans/phase-0-survey-and-studio-bridge/boss/BOSS.md`. Start with Stage 1.

Keep Roblox Studio open with the throwaway place the whole time.

## The boss's job

1. Read [`PLAN.md`](../PLAN.md) and the repo's [`AGENTS.md`](../../../../AGENTS.md). Open a stage file in [`../stages/`](../stages/) only when you run that stage, start its worker or review its results, and a brief in [`briefs/`](briefs/) only when you start that worker.
2. Run Stage 1 with Rik ([`stages/stage1.md`](../stages/stage1.md)). Don't start any worker until Phase 1.4 passes.
3. Start **wave 1**: `worker-0.1`, `worker-0.2` and `worker-0.3a`, in the background, in parallel.
4. While they run, relay permission prompts and questions between them and Rik (see "Talking to Rik").
5. When `worker-0.2` reports its PR open, start **wave 2**: `worker-0.3b`.
6. Review each returned report and PR against the [review checklist](#review-checklist). Send failures back.
7. Run Stage 5 ([`stages/stage5.md`](../stages/stage5.md)) yourself.
8. Keep `PLAN.md`'s status board and the stage files' statuses current in your checkout as phases finish, each with an evidence link (PR URL, file path or command output). Don't commit them until Phase 5.4.

## What the boss must never do

- Merge a PR, push to `main`, or set a sheet row to **Complete**.
- Edit files on a worker's branch. Send the worker back instead.
- Mark a phase `[x]` without evidence in its stage file.
- Downgrade a HUMAN-INTERRUPTED check to "done" because Rik is away. Wait, or mark `[!]` with the reason.
- Approve a decision record. Only Rik or Tay set a decision to `accepted`.
- Start a worker for an ID outside 0.1, 0.2 and 0.3, or let a worker change Studio other than `worker-0.2` in the throwaway place.

## Starting a worker

Start each worker as a **general-purpose subagent with `isolation: worktree`**, so it gets a fresh worktree under `.claude/worktrees/` branched from `origin/main`. Its prompt is put together from three parts, in this order:

1. The worker's brief from [`briefs/`](briefs/), in full.
2. The [shared worker rules](#shared-worker-rules) section below, in full.
3. The full text of the phases it owns, copied from the stage file. Workers can't read this plan from their worktree until it's merged, so paste the phases; don't link them.

| Worker | Brief | Phases | Wave | Run in background |
|---|---|---|---|---|
| `worker-0.1` | [`briefs/0.1.md`](briefs/0.1.md) | Stage 2: 2.1–2.4 | 1 | yes |
| `worker-0.2` | [`briefs/0.2.md`](briefs/0.2.md) | Stage 3: 3.1–3.6 | 1 | yes (its permission prompts reach Rik through the main session) |
| `worker-0.3a` | [`briefs/0.3.md`](briefs/0.3.md), part A | Stage 4: 4.1, 4.3 | 1 | yes |
| `worker-0.3b` | [`briefs/0.3.md`](briefs/0.3.md), part B | Stage 4: 4.2, 4.4, 4.5 | 2 | yes |

`worker-0.3b` continues on the branch `worker-0.3a` pushed (`rik/0.3-build-vs-reuse`). Give it 0.3a's report and the 0.2 PR URL.

## Talking to Rik

Workers can't ask Rik questions. They return a report with `NEEDS RIK:` lines instead. When one comes back:

1. Ask Rik exactly what the worker needs, in one message. Use multiple choice where it fits.
2. Pass his answer back to the same worker. Resume it if Claude Code offers that; otherwise start a new worker with the same brief, its previous report and the answer, on the same branch.

Known points where Rik is needed:

- **Phase 2.1:** where Tay's Motion, Grade and Forge code lives, and read access to it. Ask this before starting `worker-0.1`, and pass the answer in its prompt.
- **Phase 2.2:** optional approval to run Tay's tools or tests locally.
- **Phase 3.1:** confirm Studio is open with the throwaway place.
- **Phase 3.3:** glance at the Baseplate after the round trip.
- **Phase 3.4:** toggle the MCP server off and on; quit and reopen Studio.
- **Phase 3.5:** a playtest will start and stop.
- **Phase 4.4:** approve or decline installing a test plugin.
- **Phase 5.2:** apply the sheet changes.
- **Phase 5.3:** send Tay the note.

Batch questions when you can. If Rik doesn't answer, carry on with work that doesn't need him and mark the waiting phase `[!]` with what it waits on.

## Review checklist

Run this on every worker report and PR before telling Rik it's ready. Each item is PASS or FAIL.

1. **Branch and target:** PR head is `rik/<id>-…`, base is `main`; nothing pushed to `main`.
2. **One purpose:** files changed belong to this ID only (`gh pr view <n> --json files`).
3. **Template:** What this does, Roadmap, Evidence and Made by are all filled; Made by says "Rik's agent".
4. **Roadmap wording:** `completes <id>` only if every phase for that ID passed; otherwise `progresses <id>`. The Roadmap IDs bot comment is present and lists the right ID.
5. **Evidence:** each phase listed with PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE, with the command and an output excerpt or file path. Nothing claimed as working that wasn't run.
6. **Plan in the PR:** the description says what changed, which files, and how it was proven (`AGENTS.md`: write a short plan first).
7. **Dependencies:** any new dependency named with purpose and license.
8. **Mechanical changes:** lockfiles, generated or moved files in their own commit, labelled mechanical.
9. **Secrets:** `git grep -n -i -E "token|cookie|password|secret|apikey"` over the PR's files finds nothing sensitive.
10. **Spec boundaries:** no change to the spec, `ROADMAP.md` or phase files; decisions left `proposed`; Studio not saved or published.
11. **Stage criteria:** every completion-criteria box for the worker's phases can be ticked from the evidence.

A failing item goes back to the worker with the item number and what to fix. After two rounds on the same PR, stop and ask Rik.

## Shared worker rules

*(Paste this whole section into every worker's prompt.)*

You are one of Rik's worker agents on BetterStudio. A boss session started you and will check your work.

- **Follow `AGENTS.md` exactly.** It's loaded already. The spec (`BetterStudio_AI_Capability_Platform.md`) is the source of truth; if your task disagrees with it, stop and report the conflict.
- **You are in your own git worktree,** branched from `origin/main`. Create your branch first: `git switch -c <branch from your brief>`, or `git fetch origin <branch> && git switch <branch>` if your brief says to continue an existing one.
- **Stay in scope:** only your roadmap ID and the phases pasted below. Don't edit files under `roadmap/plans/`, the spec, `ROADMAP.md` or the phase files.
- **Where things go:** write-ups in `docs/survey/`, spike code in `spikes/studio-bridge/`, evidence in `spikes/studio-bridge/evidence/`, decisions in `docs/decisions/` with the number your brief gives.
- **Evidence or it didn't happen:** for each phase, run its test case, save the output, and report PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE. Three failed attempts at the same test means stop and report BLOCKED with what you tried.
- **Studio:** only `worker-0.2` may change anything, and only in the throwaway place. Never save the place, never publish, never upload or insert assets, never use Studio's save dialog.
- **No secrets** in code, logs, evidence or commits. No new dependency without naming its purpose and license in the PR.
- **Pull request:** push your branch and open a PR into `main` with `gh pr create`, filling every section of `.github/pull_request_template.md`. "Made by" is "Rik's agent".
- **Sheet:** you probably can't reach the progress sheet. Don't try workarounds; the boss handles it.
- **You can't ask Rik questions.** If you need him (Studio state, an approval, Tay's answer), finish everything you can, then return with a `NEEDS RIK:` line that says exactly what to ask and why.

**Finish by returning this report and nothing else:**

```text
WORKER REPORT <worker name>
Branch: <name>          PR: <url or "not opened">
Phases:
  <n.n> <PASS|FAIL|NOT RUN|BLOCKED|INCONCLUSIVE> — <one line, with evidence path or command>
New dependencies: <name, purpose, license> or none
NEEDS RIK: <exact question and why> or none
Notes for the boss: <anything the next worker or Tay must know>
```
