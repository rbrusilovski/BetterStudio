# BetterStudio

BetterStudio is a Roblox-specific capability pack for AI coding agents such as Claude Code and Codex. It gives an existing agent production skills, version-aware Roblox knowledge, executable tools, and Blender and Three.js porting pipelines, so the same model builds better Roblox games. It ships alongside a modified Studio application, which is a separate track.

**Status:** in development, not released. The [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) tracks what's done.

## Roadmap

- **Interactive roadmap:** [BetterStudio build roadmap](https://claude.ai/artifact/7q5Tv5DxAAWDhxBjHE8j4D), with a treemap view and a house view. Click a phase to see its subphases, gates, priorities and status.
- **Progress checklist:** [BetterStudio roadmap progress](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) (Google Sheets). This is where status lives: what's in progress, waiting for review or complete, and which phases are unlocked.
- **Roadmap for agents:** [`roadmap/ROADMAP.md`](roadmap/ROADMAP.md), with one file per phase in [`roadmap/phases/`](roadmap/phases/).

The plan runs in eight phases plus a separate native-app track: 85 subphases, 56 of them pivotal. A phase unlocks when every pivotal item in the phase before it is complete.

## Source of truth

[`BetterStudio_AI_Capability_Platform.md`](BetterStudio_AI_Capability_Platform.md) defines what BetterStudio is and how each part must behave. The roadmap sets the order of the work. When they disagree, the spec wins.

## How we work

1. Pick an item from an unlocked phase in the progress sheet, set it to **In progress** and put your name in **Owner**.
2. Work on a branch named `rik/<id>-<short-name>` or `tay/<id>-<short-name>` (`<person>/<short-name>` for work with no roadmap ID) and open a pull request into `main`.
3. Name the roadmap IDs in the PR title, description or commits: `completes 2.3` when it's done, `progresses 2.3` when it's partial.
4. GitHub checks run on the PR: CI checks formatting, lints and tests the Rust workspace on Windows and macOS, and another check comments with the IDs it found.
5. If an agent made the commit, the row goes to **Agent committed (waiting for review)**.
6. The other person reviews the PR and approves it on GitHub before it merges ([decision 0004](docs/decisions/0004-repo-layout-and-conventions.md)).
7. Whoever reviews and merges sets the row to **Complete** in the sheet.

Agents follow the rules in [`AGENTS.md`](AGENTS.md). Significant decisions are recorded in [`docs/decisions/`](docs/decisions/).

## Repository layout

The folders follow spec §26; [decision 0004](docs/decisions/0004-repo-layout-and-conventions.md) has the full table, with each folder's language.

```text
BetterStudio_AI_Capability_Platform.md   the spec (source of truth)
AGENTS.md                                rules for every AI agent working in the repo
CLAUDE.md                                points Claude Code at AGENTS.md
Cargo.toml, Cargo.lock                   Rust workspace
rust-toolchain.toml                      pins Rust 1.100.1 with rustfmt and clippy
core/                                    local service, registry, permissions, project identity (Rust)
sdk/                                     CLI, MCP, client integration (Rust)
  protocol/                              the operation envelope (decision 0005), the daemon channel's handshake and frames (0006)
  schemas/                               generated JSON Schemas; never edited by hand
adapters/
  studio/                                supported Studio operations, capability probing (Rust)
  filesystem/                            script files: sync mapping, revisions, writes, Git state (Rust)
  blender/ threejs/                      the other adapters, empty for now
verification/                            the evidence store (decision 0012); scenarios and evaluators later (Rust)
native/ knowledge/ skills/ toolkit/      the other §26 folders, each with a README until work lands
directives/ interface/
benchmarks/ packaging/
fixtures/                                shared test assets: the Roblox fixture place and Blender scenes
docs/
  decisions/                             decision records, with a template
  survey/                                Phase 0 findings
  setup.md                               setting up a Windows or macOS machine
roadmap/
  ROADMAP.md                             agent-facing roadmap summary and ID index
  phases/                                one detailed file per phase
  plans/                                 execution plans for groups of subphases, one folder each
spikes/                                  throwaway Phase 0 evidence, removed as Phase 1 replaces it
.github/
  workflows/ci.yml                       format, lint and tests on Windows and macOS
  workflows/roadmap-ids.yml              comments roadmap IDs found in each PR
  pull_request_template.md
```
