# BetterStudio

BetterStudio is a Roblox-specific capability pack for AI coding agents such as Claude Code and Codex. It gives an existing agent production skills, version-aware Roblox knowledge, executable tools, and Blender and Three.js porting pipelines, so the same model builds better Roblox games. It ships alongside a modified Studio application, which is a separate track.

**Status:** in development, not released. The [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) tracks what's done.

## Roadmap

- **Interactive roadmap:** [BetterStudio build roadmap](https://claude.ai/artifact/7q5Tv5DxAAWDhxBjHE8j4D), with a treemap view and a house view. Click a phase to see its stages, gates, priorities and status.
- **Progress checklist:** [BetterStudio roadmap progress](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) (Google Sheets). This is where status lives: what's in progress, waiting for review or complete, and which phases are unlocked.
- **Roadmap for agents:** [`roadmap/ROADMAP.md`](roadmap/ROADMAP.md), with one file per phase in [`roadmap/phases/`](roadmap/phases/).

The plan runs in eight phases plus a separate native-app track: Phases 0 and 1 have 18 subphases, and the rest have 55 stages. 44 of the 73 are pivotal. A phase unlocks when every pivotal item in the phase before it is complete.

## Source of truth

[`docs/build/spec/build-spec.md`](docs/build/spec/build-spec.md) defines what BetterStudio is and how each part must behave. The roadmap sets the order of the work. When they disagree, the spec wins.

## How we work

1. Pick a stage from an unlocked phase in the progress sheet, set it to **In progress** and put your name in **Owner**.
2. Work on a branch and open a pull request into `main`. Name the roadmap IDs in it: `completes 2A` when it's done, `progresses 2A` when it's partial.
3. GitHub checks run: formatting, lints and tests on Windows and macOS, and a comment listing the IDs it found. An agent may review it with the `opus-pr-review` skill.
4. The row goes to **Agent committed (waiting for review)**.
5. The other person reviews and approves the pull request, merges it, and sets the row to **Complete** once the stage is done ([decision 0004](docs/decisions/0004-repo-layout-and-conventions.md)).

Agents follow the rules in [`AGENTS.md`](AGENTS.md). Decisions that would be hard to undo are recorded in [`docs/decisions/`](docs/decisions/).

## Repository layout

The folders follow spec §26; [decision 0004](docs/decisions/0004-repo-layout-and-conventions.md) has the full table, with each folder's language.

```text
AGENTS.md                                rules for every AI agent working in the repo
CLAUDE.md                                points Claude Code at AGENTS.md, and says how to run and test
CONTEXT.md                               a short map of where everything is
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
toolkit/                                 what production tools share: running a program and stopping all it started, and working with Blender (Rust)
knowledge/                               the local copy of the accepted Roblox docs, looking names up and asking questions in it, our own Studio findings, and the leak check (Rust)
native/ skills/                          the other §26 folders, each with a README until work lands
directives/ interface/
benchmarks/                              scoring for Roblox answers (Rust); more experiments later
packaging/                               empty for now
fixtures/                                shared test assets: the Roblox fixture place and Blender scenes
docs/
  build/
    spec/build-spec.md                   the spec (source of truth)
    STAGES.md                            the boss's board for the stages still to build
    boss-prompt.md                       how the boss agent runs the build
  decisions/                             decision records, with a template
  survey/                                Phase 0 findings
  setup.md                               setting up a Windows or macOS machine
  upload-by-hand.md                      importing a model to keep, and how the yes could be faked
roadmap/
  ROADMAP.md                             agent-facing roadmap summary and ID index
  phases/                                one detailed file per phase
  old-ids.md                             which stage each old subphase number became
  plans/                                 how Phases 0 and 1 were carried out, kept for its evidence
.github/
  workflows/ci.yml                       format, lint and tests on Windows and macOS
  workflows/roadmap-ids.yml              comments roadmap IDs found in each PR
  pull_request_template.md
```
