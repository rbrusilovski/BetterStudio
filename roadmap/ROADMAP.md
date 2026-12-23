# BetterStudio roadmap

This is a plan, not a contract. The coordinator can split, merge, reorder or rewrite stages as we learn, and says what changed. Ask Rik first if it changes a stage's result or priority, drops a stage, or changes a phase's "Move on when" line or a safety limit.

Two rules hold in every stage, whether or not it mentions them:

- Anything that touches Studio is checked in real Studio, on macOS and Windows, before the stage is Complete. Where a stage says "Nothing extra", Rik or Tay do nothing beyond that usual check.
- Every upload to Roblox, an import included, needs Rik's yes for that file, each time.

This is the build plan for BetterStudio, written for AI agents and for the two people directing them. It extends [the spec](../BetterStudio_AI_Capability_Platform.md); it does not replace it.

## Order of authority

1. [`BetterStudio_AI_Capability_Platform.md`](../BetterStudio_AI_Capability_Platform.md) is the source of truth for what BetterStudio is and how each part must behave.
2. This file sets the order the work happens in and what each phase must prove.
3. The files in [`phases/`](phases/) say what each phase's subphases (Phases 0 and 1) or stages (from Phase 2 on) must prove. [`old-ids.md`](old-ids.md) matches old numbers to stages.

[`plans/`](plans/) shows how Phases 0 and 1 were carried out. It is kept for its evidence and sets no rules.

If they disagree, the spec wins. Report the conflict instead of picking one silently.

## Where status lives

Progress is tracked in the [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit), not in this repo. The sheet is the source of truth for what is not started, in progress, waiting for review, complete or blocked, and which phases are unlocked.

## How a phase unlocks

Phases run in order. A phase unlocks when every **pivotal** item in the phase before it is Complete. Phase 4 has one more condition: if stage 3G shows BetterStudio losing to plain Studio, it waits for Rik's decision. Non-pivotal and optional items can be finished later without blocking anything. Track F is separate: nothing in phases 0–7 depends on it, and nothing else in it starts before FA is accepted.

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
| [Phase 2](phases/phase-2-runtime-knowledge-toolkit.md) | Skill runtime, knowledge and toolkit | Directives 002, 003 and the start of 007 | 5 / 8 | Install a pinned skill, activate it, run one tool, catch a missing dependency and roll back an update; held-out API questions come back correct and cited. |
| [Phase 3](phases/phase-3-mvp-slice.md) | MVP slice: Forge and the Blender bridge | Directives 004 and 005 · the MVP slice | 6 / 7 | Blender prop → Roblox → one interaction → a real test → matched captures. Changing the source and re-importing keeps placement and behaviour, and Forge beats plain Studio on the same task. |
| [Phase 4](phases/phase-4-verification.md) | Verification | Directive 010 (basic checks already ship with earlier phases) | 3 / 7 | Deliberately broken fixtures are caught at the stated coverage, failed or missing evidence is never certified, and new changes invalidate old evidence. |
| [Phase 5](phases/phase-5-skill-library.md) | Skill library | Directives 004 (finish), 008 and 007 | 6 / 13 | The six-skill core bundle is stable. Every later skill ships as a preview until its own gates pass. |
| [Phase 6](phases/phase-6-directives-threejs.md) | Directives and Three.js porting | Directives 009 and 006 | 4 / 8 | BUILD, AUDIT, FINISH and PORT visibly differ, AUDIT cannot change the project, CONTINUE keeps real state, and a small Three.js game ports with a fidelity ledger. |
| [Phase 7](phases/phase-7-proof-release.md) | Proof and release | Directive 011 | 4 / 7 | Fresh-machine install works, comparative runs are repeatable, and limitations, benchmark evidence and rollback are published. |
| [Track F](phases/track-f-native-app.md) | Native app track | Separate track · directive 000 · companion design bible | 1 / 4 | Nothing in phases 0–7 depends on this track. Work here starts only after the authorization review. |

## Working rules for agents

The rules for agents live in [`AGENTS.md`](../AGENTS.md) at the repo root. Follow that file; this one doesn't repeat it.

A GitHub check reads pull requests for `completes 1.8` or `progresses 2A` and comments with the IDs it found, so the reviewer knows which rows to update.

## ID index

Stages are listed in working order. An ID keeps its letter for good, so a stage added later takes the next free one.

**Phase 0 · Survey and setup**

- `0.1` Inventory starting points for Motion, Grade and Forge (Pivotal)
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

- `2A` Tools that run safely (Pivotal)
- `2B` Skills you can install, use and roll back (Pivotal)
- `2C` Which sources we may use (Pivotal)
- `2D` Roblox answers with sources (Pivotal)
- `2E` A safe way to bring a model into Studio (Pivotal)
- `2F` Catch wrong Roblox code (Non-pivotal)
- `2G` Knowledge updates you can undo (Non-pivotal)
- `2H` Search by meaning (Optional)

**Phase 3 · MVP slice: Forge and the Blender bridge**

- `3A` Build and change a scene safely (Pivotal)
- `3B` A Blender prop arrives correctly (Pivotal)
- `3C` Re-import without losing work (Pivotal)
- `3D` Forge, the first real skill (Pivotal)
- `3E` The whole example, working (Pivotal)
- `3G` First comparison with plain Studio (Pivotal)
- `3F` A Blender panel (Optional)

**Phase 4 · Verification**

- `4A` Play-test a game automatically (Pivotal)
- `4B` Pictures that count as evidence (Pivotal)
- `4C` Catch things broken on purpose (Pivotal)
- `4D` Tests with several players (Non-pivotal)
- `4E` Performance you can compare (Non-pivotal)
- `4F` A test helper for inside the game (Non-pivotal)
- `4G` A second opinion on pictures (Optional)

**Phase 5 · Skill library**

- `5A` Grade, the lighting skill (Pivotal)
- `5B` Rigs and animation from Blender (Pivotal)
- `5C` Motion, the animation skill (Pivotal)
- `5D` Port, for Blender (Pivotal)
- `5M` Test with Debug (Pivotal)
- `5E` The six core skills are stable (Pivotal)
- `5F` Asset and environment skills (Non-pivotal)
- `5G` Gameplay and simulation skills (Non-pivotal)
- `5H` Interface and presentation skills (Non-pivotal)
- `5I` Systems and production skills (Non-pivotal)
- `5J` The Monetization skill (Non-pivotal)
- `5K` Reliability skills (Non-pivotal)
- `5L` Skills from other people (Optional)

**Phase 6 · Directives and Three.js porting**

- `6A` Directives that do what they say (Pivotal)
- `6B` Pick up where the last agent stopped (Pivotal)
- `6C` Understand a Three.js game (Pivotal)
- `6D` Port a small Three.js game (Pivotal)
- `6E` The other seven workflows (Non-pivotal)
- `6F` Watch a Three.js game while it runs (Non-pivotal)
- `6H` Port a realistic Three.js game (Non-pivotal)
- `6G` Point out visual differences (Optional)

**Phase 7 · Proof and release**

- `7A` Install it on a fresh computer (Pivotal)
- `7B` The full comparison with plain Studio (Pivotal)
- `7C` It recovers when things go wrong (Pivotal)
- `7G` Published limits and proof (Pivotal)
- `7D` Blind judging of looks (Non-pivotal)
- `7E` Turn failures into tests (Non-pivotal)
- `7F` Which part earns its keep (Optional)

**Track F · Native app track**

- `FA` What Roblox allows (Pivotal)
- `FB` A BetterStudio panel in Studio (Non-pivotal)
- `FC` Themes the supported way (Non-pivotal)
- `FD` Changing the Studio program (Optional)
