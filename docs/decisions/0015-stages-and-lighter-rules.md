# 0015. Stages from Phase 2, and lighter rules for agents

- **Status:** proposed
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** none
- **Supersedes:** part of 0004 (the branch names in rule 7, and rule 6's last sentence). The rest of 0004 stands.

## Why

Rik asked for the plan and the rules to suit a stronger model: say what must be true, and leave the method to the agent. The old rules asked for written plans, set reading orders and fixed layouts that protected nothing.

## Decision

1. From Phase 2 on, work is divided into stages with IDs like `2A` and `FA`. Phases 0 and 1 keep `1.8`. [`roadmap/old-ids.md`](../../roadmap/old-ids.md) matches the old numbers. Code and accepted decisions keep the numbers they were written with. The roadmap says what each stage must achieve; its prompt, written just before it starts, decides the exact checks and pull requests.
2. The `roadmap-ids` check reads both kinds of ID.
3. Branches can have any name. Nobody pushes to `main` (0004 rule 7).
4. Written plans are optional, and no new folders are added to `roadmap/plans/`. The ones there stay, because tests and decisions point to their evidence.
5. A decision record is for choices that would be hard to undo, in two pages at most.
6. Agents review pull requests with the `opus-pr-review` skill. That comes before the person's review and doesn't replace it. Rule 8 of 0004 stands: Rik or Tay reviews the other's pull requests, merges them and marks the work Complete.

Everything else in 0004 stays, including the layout, the CI checks on Windows and macOS, and the live Studio rule.

## What we didn't choose

- **Renumbering old IDs in code and decisions.** It would touch many files and break links in merged pull requests.
- **Editing 0004.** It is accepted, so what was agreed then should stay readable.

## What it costs

- Two kinds of ID, and one table to look old ones up in.
- Less written planning. If reviews start finding work that went the wrong way for a long time, bring back a short plan for risky stages.
