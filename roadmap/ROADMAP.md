# BetterStudio roadmap

This is the build plan for BetterStudio, written for AI agents and for the two people directing them. It extends [the spec](../BetterStudio_AI_Capability_Platform.md); it does not replace it.

## Order of authority

1. [`BetterStudio_AI_Capability_Platform.md`](../BetterStudio_AI_Capability_Platform.md) is the source of truth for what BetterStudio is and how each part must behave.
2. This file sets the order the work happens in and what each phase must prove.
3. The files in [`phases/`](phases/) list each phase's subphases in detail.

If they disagree, the spec wins. Report the conflict instead of picking one silently.

## Where status lives

Progress is tracked in the [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit), not in this repo. The sheet is the source of truth for what is not started, in progress, waiting for review, complete or blocked, and which phases are unlocked.

**Status snapshot (December 11, 2026):** nothing has started. Phase 0 and Track F are available; phases 1–7 are locked.

## How a phase unlocks

Phases run in order. A phase unlocks when every **pivotal** item in the phase before it is Complete. Non-pivotal and optional items can be finished later without blocking anything. Track F is separate: nothing in phases 0–7 depends on it, and it starts only after F.1.

| Tag | Meaning |
|---|---|
| Pivotal | Part of the phase's exit gate. Must be Complete before the next phase unlocks. |
| Non-pivotal | Needed eventually, but can come later. |
| Optional | Stretch goal. |

## Phases

| Phase | Name | Directives | Pivotal / total | Move on when |
|---|---|---|---|---|
| [Phase 0](phases/phase-0-survey.md) | Survey and setup | Prep work, no directive | 6 / 7 | An outside script can read a test place, change one property and read the change back, and the two of you have agreed on stack and repo layout. |
| [Phase 1](phases/phase-1-core-service.md) | Core service, agent connection and sync | Directive 001 | 9 / 11 | Two agent clients each complete a read → edit → test loop on the fixture place, and disconnect and conflict tests pass. |
| [Phase 2](phases/phase-2-runtime-knowledge-toolkit.md) | Skill runtime, knowledge and toolkit | Directives 002, 003 and the start of 007 | 11 / 14 | Install a pinned skill, activate it, run one tool, catch a missing dependency and roll back an update; held-out API questions come back correct and cited. |
| [Phase 3](phases/phase-3-mvp-slice.md) | MVP slice: Forge and the Blender bridge | Directives 004 and 005 · the MVP slice | 9 / 11 | Blender prop → Roblox → one interaction → a real test → matched captures. Changing the source and re-importing keeps placement and behaviour, and Forge beats plain Studio on the same task. |
| [Phase 4](phases/phase-4-verification.md) | Verification | Directive 010 (basic checks already ship with earlier phases) | 5 / 10 | Deliberately broken fixtures are caught at the stated coverage, failed or missing evidence is never certified, and new changes invalidate old evidence. |
| [Phase 5](phases/phase-5-skill-library.md) | Skill library | Directives 004 (finish), 008 and 007 | 3 / 10 | The six-skill core bundle is stable. Every later skill ships as a preview until its own gates pass. |
| [Phase 6](phases/phase-6-directives-threejs.md) | Directives and Three.js porting | Directives 009 and 006 | 7 / 10 | BUILD, AUDIT, FINISH and PORT visibly differ, AUDIT cannot change the project, CONTINUE keeps real state, and a small Three.js game ports with a fidelity ledger. |
| [Phase 7](phases/phase-7-proof-release.md) | Proof and release | Directive 011 | 5 / 8 | Fresh-machine install works, comparative runs are repeatable, and limitations, benchmark evidence and rollback are published. |
| [Track F](phases/track-f-native-app.md) | Native app track | Separate track · directive 000 · companion design bible | 1 / 4 | Nothing in phases 0–7 depends on this track. Work here starts only after the authorization review. |

## Working rules for agents

These hold until a full agent rules file is added.

1. Before starting work, read this file, then the phase file for the IDs you're working on, then the spec sections that phase file lists.
2. Work only on IDs in an unlocked phase (check the sheet). Don't start pivotal work in a locked phase.
3. Work on a branch and open a pull request. Never push to `main`.
4. Name roadmap IDs in the pull request title, description or commit messages:
   - `completes 2.3` when the work fully meets that subphase's description;
   - `progresses 2.3` when it's partial.
   
   You can list several: `completes 2.3, 2.4`.
5. After pushing, set those rows in the sheet to **Agent committed (waiting for review)** if you have access to it. Only a person sets **Complete**, after review and merge.
6. Don't edit this file or the phase files to mark progress. Status belongs in the sheet.
7. Don't claim something works without evidence (tests, captures, readback). The spec's honesty rules apply to roadmap progress too.

A GitHub check reads pull requests for these phrases and comments with the IDs it found, so the reviewer knows which rows to update.

## ID index

**Phase 0 · Survey and setup**

- `0.1` Inventory existing Motion, Grade and Forge (Pivotal)
- `0.2` Studio bridge spike (Pivotal)
- `0.3` Build vs. reuse Roblox’s Studio MCP (Pivotal)
- `0.4` Stack decision (Pivotal)
- `0.5` Repo layout and conventions (Pivotal)
- `0.6` Fixture place and test assets (Pivotal)
- `0.7` Baseline capture (Non-pivotal)

**Phase 1 · Core service, agent connection and sync**

- `1.1` Request and result schemas (Pivotal)
- `1.2` Core service (Pivotal)
- `1.3` Studio adapter and capability probe (Pivotal)
- `1.4` CLI (Pivotal)
- `1.5` MCP server (Pivotal)
- `1.6` Script sync with readback (Pivotal)
- `1.7` Conflict and reconnect handling (Pivotal)
- `1.8` Evidence store, minimal (Pivotal)
- `1.9` Second agent client (Pivotal)
- `1.10` Several agents at once (Non-pivotal)
- `1.11` Property-level diffing (Optional)

**Phase 2 · Skill runtime, knowledge and toolkit**

- `2.1` Skill package format (Pivotal)
- `2.2` Catalog and discovery (Pivotal)
- `2.3` Activation and context budget (Pivotal)
- `2.4` Lockfile, checksums, rollback (Pivotal)
- `2.5` Dependency resolution (Pivotal)
- `2.6` Source licensing check (Pivotal)
- `2.7` API metadata and exact lookup (Pivotal)
- `2.8` Docs ingestion and full-text search (Pivotal)
- `2.9` Held-out question suite (Pivotal)
- `2.10` Static Luau API checker (Non-pivotal)
- `2.11` Knowledge updates with rollback (Non-pivotal)
- `2.12` Embedding search (Optional)
- `2.13` Tool runner (Pivotal)
- `2.14` First four tools (Pivotal)

**Phase 3 · MVP slice: Forge and the Blender bridge**

- `3.1` Blender exporter manifest (Pivotal)
- `3.2` Transform calibration (Pivotal)
- `3.3` Geometry checks and collision (Pivotal)
- `3.4` Material translation (Pivotal)
- `3.5` Import with readback (Pivotal)
- `3.6` Re-import tracking (Pivotal)
- `3.7` Forge packaged as a skill (Pivotal)
- `3.8` MVP vertical slice (Pivotal)
- `3.9` Baseline comparison (Pivotal)
- `3.10` Rig and animation export (Non-pivotal)
- `3.11` Blender add-on panel (Optional)

**Phase 4 · Verification**

- `4.1` Scenario runner (Pivotal)
- `4.2` Playtest and input automation (Pivotal)
- `4.3` Observation bundles (Pivotal)
- `4.4` Result states and invalidation (Pivotal)
- `4.5` Seeded-defect suite (Pivotal)
- `4.6` Multi-client runs (Non-pivotal)
- `4.7` Performance capture (Non-pivotal)
- `4.8` Opt-in dev SDK (Non-pivotal)
- `4.9` Multimodal visual review (Optional)
- `4.10` Video capture (Optional)

**Phase 5 · Skill library**

- `5.1` Motion and Grade (Pivotal)
- `5.2` Port, Test and Debug (Pivotal)
- `5.3` Stable gate for the six (Pivotal)
- `5.4` Toolkit expansion (Non-pivotal)
- `5.5` Asset and environment pack (Non-pivotal)
- `5.6` Gameplay and simulation pack (Non-pivotal)
- `5.7` Interface and presentation pack (Non-pivotal)
- `5.8` Systems and production pack (Non-pivotal)
- `5.9` Reliability pack (Non-pivotal)
- `5.10` Third-party skills (Optional)

**Phase 6 · Directives and Three.js porting**

- `6.1` Directive parser and brief (Pivotal)
- `6.2` Directive records and states (Pivotal)
- `6.3` BUILD, AUDIT, FINISH, PORT (Pivotal)
- `6.4` CONTINUE and handoff (Pivotal)
- `6.5` Remaining seven workflows (Non-pivotal)
- `6.6` Three.js source scanner (Pivotal)
- `6.7` Converter registry (Pivotal)
- `6.8` Small game port (Pivotal)
- `6.9` Runtime capture adapter (Non-pivotal)
- `6.10` Automated visual diff (Optional)

**Phase 7 · Proof and release**

- `7.1` Installer and onboarding (Pivotal)
- `7.2` Benchmark harness (Pivotal)
- `7.3` Held-out task set (Pivotal)
- `7.4` Reliability gates (Pivotal)
- `7.5` Published limits and provenance (Pivotal)
- `7.6` Blind visual review (Non-pivotal)
- `7.7` Failure-to-fixture loop (Non-pivotal)
- `7.8` Ablation studies (Optional)

**Track F · Native app track**

- `F.1` Authorization and terms review (Pivotal)
- `F.2` Editor panel as a Studio plugin (Non-pivotal)
- `F.3` Themes through supported means (Non-pivotal)
- `F.4` Native executable modification (Optional)
