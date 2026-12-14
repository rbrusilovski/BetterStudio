# Plan: Request and result schemas (1.1)

- **Owner:** Rik (work done by Rik's agents)
- **Roadmap IDs:** `1.1` Request and result schemas (Pivotal, Shared)
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md)
- **Spec sections:** §13.3 (request and result fields), §13.6 (validate inputs, partial effects), §23 (revisions, the four sync states, the five failure kinds), §24 (evidence IDs), §26 (one source of truth for schemas) of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0003](../../../docs/decisions/0003-core-service-stack.md) rule 5 (Rust types with `serde` and `schemars` are the source; generated files are never edited by hand) and rule 8 (revision IDs stay unambiguous across restarts); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rule 3 (crates, splitting inside a §26 folder) and rule 4 (registry, drift check, kebab-case names)
- **Created:** 2026-12-14
- **How it runs:** a boss Claude Code session starts one worker subagent for the build stages, reviews its work against the checklist in [`boss/BOSS.md`](boss/BOSS.md), then opens the PR and runs the review itself. Nothing needs Studio, so the whole plan can run in a cloud session.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0005 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | The protocol crate and the envelope types | Building or reviewing the types |
| [`stages/stage3.md`](stages/stage3.md) | Envelope rules (validation) and their tests | Building or reviewing validation |
| [`stages/stage4.md`](stages/stage4.md) | Generated schema files, MCP-compatible settings, cross-language check | Building or reviewing the schema files |
| [`stages/stage5.md`](stages/stage5.md) | PR, boss review, deep PR review, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.1.md`](boss/briefs/1.1.md) | The worker's brief | Starting or debugging the worker |

## Goal

When this plan is done, one pull request is waiting for Tay's review. It gives Phase 1 a single, typed definition of the operation envelope that 1.2 (core service), 1.3 (Studio adapter), 1.4 (CLI), 1.5 (MCP server) and 1.8 (evidence store) all build on:

1. **Rust types** for the request and result envelope in a small crate that every other crate can depend on, carrying every field §13.3 names.
2. **Envelope rules** enforced in code, so an inconsistent result (for example "succeeded" with errors, or a new revision nobody acknowledged) can't be built or parsed.
3. **Generated JSON Schema files** in `sdk/schemas/`, produced with the settings rmcp uses for MCP tools, and proven readable outside Rust by validating example JSON against them.
4. **Proposed decision 0005** recording the design choices that are interfaces between parts, for Rik or Tay to accept.

1.1 is "Available" in the sheet and sits on nothing; 1.2, 1.3 and 1.8 sit on it.

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik and Tay can read and accept or reject one page that says what the envelope contains and why | AUTONOMOUS (acceptance happens in stage 5) | 2 | none |
| [2](stages/stage2.md) | A Phase 1 crate can `use betterstudio_protocol::{Request, OperationResult}` and round-trip both through JSON | AUTONOMOUS | 3 | 1 |
| [3](stages/stage3.md) | Code that builds or parses an envelope gets a named error for every rule §13.3 and §23 set, instead of a silently wrong result | AUTONOMOUS | 3 | 2 |
| [4](stages/stage4.md) | A TypeScript or Python tool, or an MCP client, can read `sdk/schemas/` and validate envelopes without Rust | AUTONOMOUS | 3 | 2, 3 |
| [5](stages/stage5.md) | Tay has one reviewed PR for 1.1, the sheet says it's waiting for review, and Rik has the review report | HUMAN-INTERRUPTED (5.4, 5.5) | 5 | 1–4 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0005.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md
   │
   ├── worker-1.1 → stages 1–4, phases 1.1 → 4.3, in order, on the plan's branch
   │        (returns a WORKER REPORT; boss reviews against BOSS.md's checklist;
   │         failures go back to the same worker, at most two rounds)
   │
   └── Boss → stage 5: open the PR, deep PR review (standard), sheet, handoff
```

One worker is enough: the stages depend on each other in a straight line and touch the same files.

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0005 | [ ] | |
| 1.2 | Check the draft against §13.3 and §23 | [ ] | |
| 2.1 | Add the protocol crate (mechanical) | [ ] | |
| 2.2 | ID and revision types | [ ] | |
| 2.3 | Request and result envelope types | [ ] | |
| 3.1 | Request rules | [ ] | |
| 3.2 | Result rules | [ ] | |
| 3.3 | Golden examples, valid and invalid | [ ] | |
| 4.1 | Register the envelopes and generate the files | [ ] | |
| 4.2 | Schemas match what MCP clients see | [ ] | |
| 4.3 | Examples validate against the files outside Rust's types | [ ] | |
| 5.1 | Full local check and push | [ ] | |
| 5.2 | Open the PR | [ ] | |
| 5.3 | Boss review and deep PR review (standard) | [ ] | |
| 5.4 | Update the progress sheet | [ ] | |
| 5.5 | Hand off to Tay and close out | [ ] | |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| 5.4 | Rik OKs the sheet change if the boss can't write it | Row 1.1 reads "Agent committed (waiting for review)", Owner Rik, PR link |
| 5.5 | Rik or Tay accepts or rejects decision 0005; Tay reviews and merges | Decision status changed by a person; PR approved by the other person (0004 rule 8) |

## Conventions

- **Where code goes:** the envelope types live in a new crate `betterstudio-protocol` at `sdk/protocol/` (inside §26's `sdk/`, which owns schemas; 0004 rule 3 allows splitting a crate inside its own folder without a record). It depends only on `serde`, `serde_json` and `schemars`, so `core`, `adapters/studio` and the `sdk` CLI and MCP server can all depend on it without pulling in each other. The registry in `betterstudio_sdk::schemas` lists its types.
- **Decision number:** `0005` is reserved for this plan's design record.
- **Branch:** this run uses the session's branch `claude/project-thread-44al2y`, not `rik/1.1-request-result-schemas` as 0004 rule 7 asks, because the cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.1-request-result-schemas`.
- **PR title:** `1.1: Request and result schemas`, with `completes 1.1` in the description only if every phase in stages 1–4 passed.
- **Plan files:** the worker never edits them. The boss keeps the status board current and commits the plan in its own commit on the same branch, so the PR carries the plan and its evidence; the plan commit is labelled as not product code.
- **New dependencies:** `serde` (derive; MIT OR Apache-2.0) for the types, and `jsonschema` (MIT) as a dev-dependency for the cross-language check. Both are named in the PR with purpose and license. Nothing else without asking Rik.
- **Out of scope for 1.1:** operation-specific input and output schemas (each operation adds its own in 1.3–1.8), how clients reach the daemon (0003 rule 7, written in 1.2), CLI exit codes (1.4), evidence record contents (1.8), deleting spikes.

## Assumptions

- `schemars` 1 generates draft 2020-12 schemas with `SchemaSettings::draft2020_12()`, and `.for_serialize()` gives the shape a result has when written out; rmcp builds MCP tool schemas with these settings (the comment on `SchemaEntry::schema` in `sdk/src/schemas.rs`, from 0.5). Phase 4.2 checks this against rmcp's source at the pinned version `=3.13.0` rather than trusting it.
- The `input` of a request is operation-specific, so the envelope carries it as arbitrary JSON and the generic runner validates it against the operation's own schema before dispatch (§13.3: "Discovery can return capability-specific schemas; the generic runner validates them before dispatch"). 1.1 does not build that runner.
- Revision IDs are opaque strings to every client. Their format is the core's business (1.2, 1.8); 1.1 only guarantees they are non-empty and compared exactly.

## Revision log

| Date | Change | Reason |
|---|---|---|
| 2026-12-14 | Plan created | Rik asked for a plan and boss loop for 1.1 |
