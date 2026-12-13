# Plan: Phase 0 survey and Studio bridge (0.1, 0.2, 0.3)

- **Owner:** Rik (work done by Rik's agents)
- **Roadmap IDs:** `0.1` Inventory starting points for Motion, Grade and Forge · `0.2` Studio bridge spike · `0.3` Build vs. reuse Roblox's Studio MCP
- **Phase file:** [`roadmap/phases/phase-0-survey.md`](../../phases/phase-0-survey.md)
- **Spec sections:** §13.1–13.3, §13.6, §15, §23, §24, §26, §27.1 of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Created:** 2026-12-11
- **How it runs:** a boss Claude Code session on Rik's Mac starts one worker subagent per roadmap ID, each in its own context window and git worktree.

## How to read this plan

This file is enough to understand the scope, order, owners, status and human checkpoints. Open the deeper files only when you need what the table below says is in them.

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, owners, stage summaries, execution order, status board, checkpoints, conventions | Always first. Reviewing the plan, or checking where things stand |
| [`stages/stage1.md`](stages/stage1.md) | Setup: installing Claude Code, connecting Studio, boss dry run | Running setup, or setup failed |
| [`stages/stage2.md`](stages/stage2.md) | 0.1 step by step: each phase's deliverables, test and completion checklist | Running, reviewing or checking the evidence for 0.1 |
| [`stages/stage3.md`](stages/stage3.md) | 0.2 step by step | Running, reviewing or checking the evidence for 0.2 |
| [`stages/stage4.md`](stages/stage4.md) | 0.3 step by step | Running, reviewing or checking the evidence for 0.3 |
| [`stages/stage5.md`](stages/stage5.md) | Final review, sheet update, handoff to Tay, cleanup | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss session runs the plan: starting workers, talking to Rik, the review checklist, the rules every worker gets | Running the boss, or judging whether an agent PR passed review |
| [`boss/briefs/`](boss/briefs/) | One brief per worker: what it must read, what's known, its limits | Starting or debugging that one worker |

A reviewer checking a worker's PR needs this file, that ID's stage file and the review checklist in `boss/BOSS.md`, and nothing else.

## Goal

When this plan is done, three pull requests are waiting for Tay's review:

1. **0.1:** a record that no Motion, Grade or Forge implementation exists, a licensed list of tools and knowledge the three skills can be built on, and an effort estimate for each of the 17 spec capabilities. It comes with a proposed decision (0002) on how to build them, with exact wording to fix the spec and roadmap, which assume the code exists.
2. **0.2:** a script, run from outside Studio, that reads the instance tree of a test place, changes one property and reads the change back through a supported route. Evidence includes repeated runs and the failure modes.
3. **0.3:** a proposed decision record comparing Roblox's built-in Studio MCP server with a custom plugin bridge. It ends in one recommendation that Tay can build 0.4 (stack) on.

The 0.2 result is half of the Phase 0 exit gate. Tay's 0.4, 0.5 and 0.6 make up the other half.

## Who owns what in Phase 0

| ID | Owner | Notes for this plan |
|---|---|---|
| 0.1, 0.2, 0.3 | Rik | This plan |
| 0.4 Stack decision | Tay | Takes the 0.3 decision as input. Stage 5 hands it over |
| 0.5 Repo layout | Tay | Sets the real folder layout. Until it lands, this plan uses `docs/survey/` and `spikes/` (see Conventions) |
| 0.6 Fixture place | Tay | 0.2 runs against a throwaway place now and should be re-run on Tay's fixture place once it exists |
| 0.7 Baseline capture | unclaimed | Not part of this plan |

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik can start a boss session that launches a worker in its own worktree, and the worker can see Studio | HUMAN-INTERRUPTED (1.1, 1.2) | 4 | none |
| [2](stages/stage2.md) | Rik and Tay can read that Motion, Grade and Forge don't exist yet, what they can be built on, and how to fix the spec and roadmap (0.1) | AUTONOMOUS | 4 | 1 |
| [3](stages/stage3.md) | Anyone can run one script that reads, edits and reads back a property in a Studio place from outside Studio (0.2) | HUMAN-INTERRUPTED (3.1, 3.4) | 6 | 1 |
| [4](stages/stage4.md) | Rik and Tay can accept or reject one written recommendation on how BetterStudio talks to Studio (0.3) | HUMAN-INTERRUPTED (4.4, optional) | 5 | 1; phases 4.4 and 4.5 also need stage 3 |
| [5](stages/stage5.md) | Tay has three reviewed-ready PRs, the sheet is current, and 0.4 has its input | HUMAN-INTERRUPTED (5.2, 5.3) | 4 | 2, 3, 4 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), installing the `claude` command on Rik's Mac.

## Execution order

```text
Stage 1 (setup, Rik at the keyboard)
   │
   ├── Wave 1, in parallel ──────────────────────────────────────────────┐
   │     worker-0.1  → stage 2 (all phases)                               │
   │     worker-0.2  → stage 3 (all phases; Rik needed at 3.1 and 3.4)    │
   │     worker-0.3a → stage 4, phases 4.1 and 4.3 (desk research only)   │
   │                                                                      │
   ├── Wave 2, after the 0.2 PR is open ─────────────────────────────────┘
   │     worker-0.3b → stage 4, phases 4.2, 4.4 (optional), 4.5
   │
   └── Stage 5 (boss review, sheet, handoff to Tay)
```

Only worker-0.2 may change anything in Studio, and only in the throwaway place. worker-0.3a must not call Studio tools at all. worker-0.3b may call read-only Studio tools.

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with an evidence link. Read the stage file only for a phase whose status or evidence you need to check. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Install the Claude Code CLI on Rik's Mac | [x] | `claude --version` → 2.1.346 (Claude Code), exit 0 |
| 1.2 | Connect Claude Code to Studio's MCP server | [x] | `list_roblox_studios` → Place1, Edit, persistedToCloud false |
| 1.3 | Prepare the main checkout | [x] | on `main` at ae8c786 (plan merged in #1), clean; `.gitignore:13` ignores worktrees; `gh` logged in |
| 1.4 | Boss dry run with one worker | [x] | worker-dryrun: pwd under `.claude/worktrees/`, AGENTS_OK, saw Place1; main clean; worktree removed |
| 2.1 | Confirm nothing exists | [x] | [PR #6](https://github.com/rbrusilovski/BetterStudio/pull/6) (merged as b44d5b7): `docs/survey/0.1-evidence/2.1-git-grep.txt`; 4 rows; nothing exists |
| 2.2 | Survey what we can build on | [x] | [PR #6](https://github.com/rbrusilovski/BetterStudio/pull/6) (merged as b44d5b7): 15 rows, 5 flagged; `docs/survey/0.1-evidence/2.2-link-check.txt` 31/31 returned 200 |
| 2.3 | Spec coverage and decision 0002 | [x] | [PR #6](https://github.com/rbrusilovski/BetterStudio/pull/6) (merged as b44d5b7): 17 coverage rows; decision 0002 proposed by the worker with the spec and roadmap untouched, then accepted by Rik (2026-12-12) and its wording applied to the spec, roadmap and sheet in the same PR |
| 2.4 | Open the 0.1 PR | [x] | [PR #6](https://github.com/rbrusilovski/BetterStudio/pull/6) (merged as b44d5b7), completes 0.1; boss review 11/11 PASS |
| 3.1 | Preflight: an outside script reaches Studio | [x] | [PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2) (merged as bbb6a23): `spikes/studio-bridge/evidence/preflight.json` (44 tools, Place1); `spikes/studio-bridge/evidence/concurrency.json` 0 failures |
| 3.2 | Read the instance tree | [x] | [PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2) (merged as bbb6a23): `spikes/studio-bridge/evidence/read-tree-run1.json`, `spikes/studio-bridge/evidence/read-baseplate-diff.txt` (empty); uniqueId stable; no revision counter |
| 3.3 | Edit one property and read it back | [x] | [PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2) (merged as bbb6a23): `spikes/studio-bridge/evidence/roundtrip-10.json` 10/10, restored, median 317 ms; Rik confirmed the Baseplate looked normal (2026-12-11) |
| 3.4 | Failure modes | [x] | [PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2) (merged as bbb6a23): `spikes/studio-bridge/evidence/failures/` cases A–G and S; server off, Studio closed and a stale id all look like "not connected" or an empty list; F (partial failure) isn't reported |
| 3.5 | Playtest probe (optional) | [x] | [PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2) (merged as bbb6a23): `spikes/studio-bridge/evidence/playtest-probe.json` Edit → Play → Edit; capture returned (202k base64 chars, not stored) |
| 3.6 | Write up and open the 0.2 PR | [x] | [PR #2](https://github.com/rbrusilovski/BetterStudio/pull/2) (merged as bbb6a23), completes 0.2; boss review 11/11 PASS |
| 4.1 | What BetterStudio needs from a Studio bridge | [x] | [PR #3](https://github.com/rbrusilovski/BetterStudio/pull/3) (merged as 4adfa15): 30 rows; `docs/survey/0.3-evidence/4.1-section-check.txt` RESULT: PASS |
| 4.2 | Map the built-in Studio MCP server against those needs | [x] | [PR #3](https://github.com/rbrusilovski/BetterStudio/pull/3) (merged as 4adfa15): built-in column 30/30; `docs/survey/0.3-evidence/4.2-table-check.txt` PASS; read-only Studio calls only |
| 4.3 | Assess a custom plugin bridge | [x] | [PR #3](https://github.com/rbrusilovski/BetterStudio/pull/3) (merged as 4adfa15): plugin column filled, design only; `docs/survey/0.3-evidence/4.3-link-check.txt` all 200 |
| 4.4 | Minimal plugin bridge prototype (optional) | [x] | NOT RUN (optional): no must-have row needs a plugin to settle it; Rik did not approve an install |
| 4.5 | Write decision 0001 and open the 0.3 PR | [x] | [PR #3](https://github.com/rbrusilovski/BetterStudio/pull/3) (merged as 4adfa15), completes 0.3; decision 0001 (option C) proposed by the worker, then accepted by Rik (2026-12-11); boss review 11/11 PASS |
| 5.1 | Boss review of the three PRs | [x] | PRs #2, #3 and #6: each 11/11 PASS on the first round |
| 5.2 | Update the progress sheet | [x] | Boss wrote via the Sheets connector, reading each write back: 0.3 (2026-12-11, on Rik's yes) and 0.1 (2026-12-12) set to Agent committed with PR link and date; 0.2 link and date only (already merged). For decision 0002, the titles and descriptions of rows 0.1, 3.7 and 5.1 were changed (2026-12-12). The boss set nothing to Complete; the reviewer did for 0.2 and 0.3 |
| 5.3 | Hand the 0.3 result to Tay for 0.4 | [x] | note drafted by the boss; Rik confirmed he sent it to Tay (2026-12-11) |
| 5.4 | Clean up and close out the plan | [x] | `git worktree list` → main checkout only; close-out [PR #7](https://github.com/rbrusilovski/BetterStudio/pull/7) |

## Human checkpoints

| Phase | What Rik does | What he should see |
|---|---|---|
| 1.1 | Installs the `claude` command | `claude --version` prints a version |
| 1.2 | Connects Studio's MCP server to Claude Code | `/mcp` lists the Studio server; Claude names the open place |
| 3.1 | Opens Studio with the throwaway place and leaves it open | The worker's preflight lists the place |
| 3.4 | Toggles the MCP server off and on, and closes and reopens Studio, when the worker asks through the boss | Each failure gives a different, named error |
| 4.4 | Optional: approves installing a test plugin into Studio's local plugins folder | Plugin shows in Studio's Plugins tab; no publishing |
| 5.2 | Updates the sheet if the boss can't reach it | Rows 0.1–0.3 read "Agent committed (waiting for review)" |
| 5.3 | Sends Tay the handoff note | Tay knows the 0.3 recommendation before finishing 0.4 |

## Conventions

- **Where outputs go** (until Tay's 0.5 sets the real layout):
  - Write-ups: `docs/survey/0.1-inventory.md`, `docs/survey/0.2-studio-bridge-spike.md`, `docs/survey/0.3-build-vs-reuse.md`
  - Throwaway spike code: `spikes/studio-bridge/`, with a README saying it is not production code and gets replaced once 0.4 and 0.5 land
  - Evidence files from runs: `spikes/studio-bridge/evidence/`
- **Decision numbers:** `0001` is reserved for 0.3 (Studio bridge route) and `0002` for 0.1 (how Motion, Grade and Forge are built, since none exist). Tay's 0.4 and 0.5 decisions start at `0003`.
- **Branches:** `rik/<id>-<short-name>`, for example `rik/0.2-studio-bridge-spike`. One PR per roadmap ID.
- **PR titles:** `0.2: Studio bridge spike` style, with `completes 0.2` or `progresses 0.2` in the description as [`AGENTS.md`](../../../AGENTS.md) requires.
- **Plan files:** workers never edit them. The boss keeps the status board and phase checklists current in its own checkout and commits them in one close-out PR (Phase 5.4).
- **Status:** the progress sheet is the only authority on whether a roadmap ID is in progress, waiting for review or complete. This plan's checkboxes only log which steps have run and what they proved.
- **Studio safety:** no saving or publishing to Roblox, no asset uploads, no purchases. Edits happen only in the throwaway place. Studio's own save dialog can upload to Roblox, so workers never use it.

## Assumptions

- No Motion, Grade or Forge implementation exists: Tay confirmed on 2026-12-12 that he has none, and Rik has none. The spec (overview, §15, §27 directive 004) and roadmap items 0.1, 3.7 and 5.1 assume they exist; 0.1 records this and proposes wording fixes in decision 0002 without editing the spec or roadmap.
- Roblox Studio's built-in MCP server is the first supported route to try for 0.2. Its binary on macOS is `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP` and its tools are documented at <https://create.roblox.com/docs/studio/mcp>. Roblox no longer develops the older standalone `studio-rust-mcp-server`.
- Claude Code subagents run in their own context windows, can run in parallel, can be isolated in a git worktree with `isolation: worktree`, inherit the main session's MCP tools, pass permission prompts through to Rik, and cannot ask him questions directly (<https://code.claude.com/docs/en/sub-agents.md>). The boss asks for them.
- Claude Code on Rik's Mac probably can't reach the Google progress sheet. If so, the boss prints the exact row changes for Rik.

## Revision log

| Date | Change | Reason |
|---|---|---|
| 2026-12-11 | Plan created | Rik took 0.1, 0.2 and 0.3; Tay took 0.4, 0.5 and 0.6 |
| 2026-12-11 | Stage 2 rewritten (all phases still `[ ]`): inventory Tay's existing code instead of assuming none exists; decision 0002 is now about how to import them | Tay confirmed he has Motion, Grade and Forge |
| 2026-12-11 | Removed `roadmap/plans/README.md` | It repeated what `PLAN.md` and `AGENTS.md` already say |
| 2026-12-11 | Moved stage files to `stages/` and the boss instructions and briefs to `boss/`; added "How to read this plan" | So a reviewer can start from this file and open only what it needs |
| 2026-12-12 | Stage 2 rewritten: no Motion, Grade or Forge code exists | Rik and Tay confirmed |
| 2026-12-11 | Ran from `main`, not `rik/plan-phase-0-0.1-0.3` | The plan was merged (#1) before the boss started; Phase 1.3 allows `main` |
| 2026-12-11 | The boss ran worker-0.2's own `watch.mjs` for Phase 3.4 cases A and B; worker-0.2 was restarted with its earlier report | So the timing worked for Rik; the first worker's transcript couldn't be resumed (BOSS.md's fallback) |
| 2026-12-11 | Decision 0001 set to `accepted` on PR #3's branch at Rik's instruction | Rik accepted it; only Rik or Tay may |
| 2026-12-12 | BOSS.md: the Phase 2.1 and 2.2 points where Rik is needed were replaced with a 2.4 note to relay the PR to Tay | They described the old Stage 2 |
| 2026-12-12 | 0.1's title and description updated to match decision 0002 (accepted by Rik and applied to the spec, roadmap and sheet in PR #6) | Keeps the plan's wording in line with the roadmap |
