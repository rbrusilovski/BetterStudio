# BetterStudio

BetterStudio is a Roblox-specific capability pack for AI coding agents such as Claude Code and Codex. It gives an existing agent production skills, version-aware Roblox knowledge, executable tools, and Blender and Three.js porting pipelines, so the same model builds better Roblox games. It ships alongside a modified Studio application, which is a separate track.

**Status:** planning. Nothing is built yet.

## Roadmap

- **Interactive roadmap:** [BetterStudio build roadmap](https://claude.ai/artifact/7q5Tv5DxAAWDhxBjHE8j4D), with a treemap view and a house view. Click a phase to see its subphases, gates, priorities and status.
- **Progress checklist:** [BetterStudio roadmap progress](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) (Google Sheets). This is where status lives: what's in progress, waiting for review or complete, and which phases are unlocked.
- **Roadmap for agents:** [`roadmap/ROADMAP.md`](roadmap/ROADMAP.md), with one file per phase in [`roadmap/phases/`](roadmap/phases/).

The plan runs in eight phases plus a separate native-app track: 85 subphases, 56 of them pivotal. A phase unlocks when every pivotal item in the phase before it is complete.

## Source of truth

[`BetterStudio_AI_Capability_Platform.md`](BetterStudio_AI_Capability_Platform.md) defines what BetterStudio is and how each part must behave. The roadmap sets the order of the work. When they disagree, the spec wins.

## How we work

1. Pick an item from an unlocked phase in the progress sheet, set it to **In progress** and put your name in **Owner**.
2. Work on a branch and open a pull request into `main`.
3. Name the roadmap IDs in the PR title, description or commits: `completes 2.3` when it's done, `progresses 2.3` when it's partial.
4. A GitHub check comments on the PR with the IDs it found.
5. If an agent made the commit, the row goes to **Agent committed (waiting for review)**.
6. Whoever reviews and merges sets the row to **Complete** in the sheet.

Agents follow the rules in [`AGENTS.md`](AGENTS.md). Significant decisions are recorded in [`docs/decisions/`](docs/decisions/).

## Repository layout

```text
BetterStudio_AI_Capability_Platform.md   the spec (source of truth)
AGENTS.md                                rules for every AI agent working in the repo
CLAUDE.md                                points Claude Code at AGENTS.md
docs/
  decisions/                             decision records, with a template
roadmap/
  ROADMAP.md                             agent-facing roadmap summary and ID index
  phases/                                one detailed file per phase
  plans/                                 execution plans for groups of subphases, one folder each
.github/
  workflows/roadmap-ids.yml              comments roadmap IDs found in each PR
  pull_request_template.md
```
