# Plan: Property-level diffing (1.11)

- **Owner:** Rik
- **Roadmap ID:** `1.11` Property-level diffing (Optional, Studio side): "Compare instance properties against a baseline for finer conflict detection than whole-object checks."
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md). 1.11 is optional: it is not part of Phase 1's exit gate. In the sheet it sits on 1.7 (merged, PR 17).
- **Spec sections:** §23 ("Check conflicts before mutation." "For filesystem conflicts, use normal Git workflows; for supported object-level changes, compare property-level baselines." "If a human edits an affected object, detect the revision change where supported and stop stale agent mutations."), §13.3 (typed results, expected revision, warnings), §13.6 (stop the mutation and present a conflict) of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0003](../../../docs/decisions/0003-core-service-stack.md) rules 7 and 8 (the daemon owns revisions; nothing persisted); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rules 2–4 and 6; [0005](../../../docs/decisions/0005-operation-envelope.md) (no new error code, status or change state; rule 8 versioning; `stale_revision` "a conflict, the mutation stopped"); [0007](../../../docs/decisions/0007-studio-adapter.md) rules 8, 9, 10, 11 and 13 (ids; one revision per `(studio_id, uniqueId)` and its baseline; the write template's per-property check; change states; "property-level diffing beyond the written properties' baseline (1.11)"); [0008](../../../docs/decisions/0008-cli-and-mcp-server.md) rules 13 and 14 (a newer operation version removes the older; CLI and MCP give equivalent results); [0010](../../../docs/decisions/0010-conflict-and-reconnect.md) rules 2–5, 9, 13 and 24 (the conflict report and its `properties` field; the order of `stale_revision` reasons; in doubt; "whole-instance property diffing (1.11: the report compares only the properties a write named)")
- **Created:** 2026-12-19
- **How it runs:** one boss Claude Code session runs two worker subagents one after the other, reviews each against [`boss/BOSS.md`](boss/BOSS.md), pushes, opens the PR, gets Rik to run a short live check on his Mac (Stage 4), then hands the PR to a **separate review thread**, which runs Rik's `deep-pr-review` skill in standard mode (never deep mode); the boss fixes every upheld item it sends, pushes for a re-review until the verdict is ✅, and merges only then (Stage 5). Stages 1–3 need no Studio and run in a cloud session against 1.3's fake Studio MCP server; Windows and macOS are proven by CI on the PR.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions, assumptions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0011 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | Revision history and the property-level write check in the Studio adapter | Building or reviewing the write side |
| [`stages/stage3.md`](stages/stage3.md) | Reads that say which properties changed; front doors, schemas, docs, the 1.11 test suite | Building or reviewing the read side |
| [`stages/stage4.md`](stages/stage4.md) | Live run on Rik's Mac | Preparing or running the live check |
| [`stages/stage5.md`](stages/stage5.md) | PR, review in its own thread, fixes by the boss, merge on ✅, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the review-and-merge loop, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.11-history-writes.md`](boss/briefs/1.11-history-writes.md) | Brief for `worker-1.11a` (stages 1 and 2) | Starting or debugging that worker |
| [`boss/briefs/1.11-reads-frontdoors.md`](boss/briefs/1.11-reads-frontdoors.md) | Brief for `worker-1.11b` (stage 3, Phase 4.1) | Starting or debugging that worker |
| `evidence/` | Live output from Stage 4 (created by it) | Checking what real Studio did |

## Goal

When this plan is done, 1.11 is merged into `main` after a ✅ standard PR review (`deep-pr-review` skill, standard mode; never deep mode). BetterStudio decides conflicts **per property** instead of per instance:

- **Today (1.3 + 1.7):** each instance has one revision. Any change to any of its properties, once a read sees it, moves that revision, and a write carrying the old revision is refused (`stale_revision`, reason `revision_moved`) even when it touches only properties nobody changed. Whether an unrelated edit blocks a write depends on whether a read happened to see it first. A person who changes a Part's `Color` can stop an agent's write to its `Size`.
- **After 1.11:** the adapter keeps, for each instance, the property maps of its last few revisions in this daemon run. A write whose `expected_revision` is older than the current one is checked **property by property**: if none of the properties it writes changed between that revision and now, it goes ahead against the current state, and its result warns which other properties changed (names only). If any written property changed, it is refused, and the conflict report names exactly those properties with the value at the agent's revision and the value now. `studio.read` says **which** properties changed since the last read (and, on request, since any revision still in the history), not just `changed_since_last_read: true`. The pre-send check records unrelated live changes as an observed revision, so the new revision a write issues never claims stale values for properties it didn't touch.

Deliverables:

1. **Proposed decision 0011**, the record for property-level conflicts (Stage 1): the revision history (what it keeps, how much, when it's dropped), the per-property write rule and its place in 0010 rule 4's order, the `conflict_scope` input, what `studio.read` reports, how values are compared, what a conflict report holds, what stays whole-instance (identity: path, class, `uniqueId`; scripts, which stay file-level per §23), and the amendments it makes to 0007 rule 9 and 0010 rules 3 and 4, marked as Rik's format asks, applied in place only after Rik accepts 0011.
2. **The write side** (Stage 2): revision history in `adapters/studio/src/revisions.rs`; `studio.set_properties` v2 with the property-level check and `conflict_scope`; the conflict report's `properties` filled for `revision_moved`; unrelated live changes found by the pre-send read recorded before the write's own revision.
3. **The read side** (Stage 3): `studio.read` v2 with `changed_properties` and an optional `since_revision`; CLI and MCP descriptions, equivalence tests, generated schemas, docs; one test suite, `core/tests/property_diffing.rs`, that runs every 1.11 case through the daemon.
4. **Proof on real Studio** (Stage 4): on Rik's Mac, a person's edit to one property doesn't stop an agent's write to another, an edit to the same property does, with a report naming it, and one Undo still reverts exactly the agent's write.
5. **Merged** (Stage 5): a separate review thread reviews the PR with `deep-pr-review` (standard); the boss fixes every upheld item and pushes for re-review, and merges on ✅.

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik can read one page that says how BetterStudio decides a conflict per property, and which choices are his | AUTONOMOUS (acceptance happens in stage 5) | 2 | none |
| [2](stages/stage2.md) | An agent's write is refused only when a property it writes changed, and when refused it is told exactly which properties and both values | AUTONOMOUS (Windows and macOS through CI) | 3 | 1 |
| [3](stages/stage3.md) | An agent reading an instance is told which properties changed since its last read, or since any recent revision, through the CLI and MCP alike | AUTONOMOUS (Windows and macOS through CI) | 3 | 1, 2 |
| [4](stages/stage4.md) | Rik has seen, on his own Studio, an unrelated edit let a write through, a same-property edit stop it with a readable report, and Undo revert only the write | HUMAN-INTERRUPTED (4.2) | 2 | 1–3 |
| [5](stages/stage5.md) | 1.11 is merged after a ✅ standard PR review, the sheet says so, and Rik has the report | HUMAN-INTERRUPTED (5.3 if ⏸️; 0011 acceptance) | 4 | 1–4 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0011.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md, decisions 0005, 0007, 0008, 0010, the PR 17 review reports
   │
   ├── worker-1.11a → stage 1 (0011 draft and check), then stage 2 (history, write check,
   │        conflict report), phases 1.1 → 2.3
   │        boss reviews (checklist items 1–11) after stage 1 and again after stage 2
   │        after stage 1: boss posts 0011 to Rik in his decision format, keeps going
   │        boss pushes and opens the draft PR after stage 1
   │
   ├── worker-1.11b → stage 3 and Phase 4.1 (studio.read v2, front doors, suite, LIVE steps)
   │        boss reviews, pushes; CI proves 2.x and 3.x on Windows and macOS
   │
   ├── Boss → stage 4: posts Rik the live steps, waits; failures go back to the owning worker
   │
   └── Boss → stage 5: PR ready; asks Rik to accept 0011 if he hasn't; hands the PR to the
            review thread (standard); 🟡/🔴 → fix every upheld item through the owning worker,
            push, review thread re-reviews; ✅ → merge; ⏸️ → stop and tell Rik what it needs
```

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0011 | [x] | 3fadd94; headings diff vs template exit 0; status `proposed`; only 0011 under docs/decisions |
| 1.2 | Check the draft against the spec and 0005–0010 | [x] | term loop prints no MISSING (boss re-ran); 29-term table in worker report; two calls for Rik (§13.6 reading, `sha2` edge) |
| 2.1 | Revision history per instance | [x] | 8ce2fdd; `history` 14 passed, `revisions` 20+3 passed (Linux); CI run 50586475630 green: rust (windows-latest), rust (macos-latest), fixtures |
| 2.2 | `studio.set_properties` v2: the property-level check | [x] | 7e819b7; `property_scope` 8 passed; 1.7 gate suites 16 + 8 passed unchanged (Linux); CI run 50586475630 green on Windows, macOS, fixtures |
| 2.3 | Conflict reports name the overlapping properties | [x] | 69202da, 9fa163f (mechanical), 80a5cf4 (SHA-256 digest); `revision_moved` tests pass; full suite 830 passed (Linux); CI run 50586475630 green on Windows, macOS, fixtures |
| 3.1 | `studio.read` v2: `changed_properties` and `since_revision` | [x] | b316cad; `changed_properties` 6 passed; read checks and records under one lock (Linux); CI run 50588228384 at 1c647f6 green: windows, macos, fixtures |
| 3.2 | Front doors, schemas, docs | [x] | 2577ec1; cli `mcp` 16 passed, sdk `frontdoor` 18 passed, schemas up to date (Linux); CI run 50588228384 at 1c647f6 green: windows, macos, fixtures |
| 3.3 | The 1.11 test suite and equivalence | [x] | 66e23db; `property_diffing` 19 passed, `equivalence` 2 passed; full suite 839 passed (Linux); CI run 50588228384 at 1c647f6 green: windows, macos, fixtures |
| 4.1 | Live steps written (`core/LIVE.md` section) | [x] | 81f79c5; Studio-free part run on Linux against the fake, every exit code and shape as the table says |
| 4.2 | Live run on macOS (Rik) | [x] | Rik, 2026-12-19 at 1c647f6: 12 of 12 PASS (`evidence/macos-2026-12-19/`); D1 BrickColor and D4 `revision_before` explained, LIVE.md updated (7b723b7) |
| 5.1 | Full local check, sync with `main`, push | [x] | origin/main has nothing new since ea4cf0e; last full run 839 passed at 81f79c5, only Markdown changed since; CI at head |
| 5.2 | PR ready for review | [x] | PR 18 marked ready, 2026-12-20; CI green at the merged head 5c60f68 |
| 5.3 | PR review loop (review thread, standard mode) | [x] | a3b91fc: merge after small fixes; f6cc392: changes required; 5c60f68: ready to merge |
| 5.4 | Merge on ✅, sheet, handoff | [x] | Rik merged [PR #18](https://github.com/rbrusilovski/BetterStudio/pull/18) on 2026-12-20 (39ddbd1) |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| after 1.2 (non-blocking) | Rik reads the boss's summary of 0011 and says accept, change or reject, including the calls under Assumptions | A message in Rik's decision format: what it answers, what it decides, options weighed, costs accepted, calls that are Rik's |
| 4.2 | Rik, on his Mac, opens a `fixture-run-*` copy with Studio's MCP server on and follows the 1.11 steps in `core/LIVE.md` (CLI, then one Claude Code prompt) | Each step's JSON and exit code match LIVE.md: an unrelated edit lets the write through with a warning; a same-property edit stops it with a report naming that property and both values; `studio.read` lists the changed properties; one Undo reverts only the write |
| before 5.3 | Rik accepts 0011 (or tells the boss to mark it accepted), so the review doesn't stop on a proposed record | 0011's status changed by Rik or on his explicit word; amendments to 0007 and 0010 applied in place, marked |
| 5.3, only if ⏸️ | Rik answers what the review says it needs | The boss's message names the charge and the question |

The Windows live run is **not planned** for 1.11: the change is pure revision logic in the daemon with no new Studio call, process or path handling, and CI runs every test on Windows. Rik can ask for one (Tay's steps would go in the shared `live-runs/` folder).

## Conventions

- **Where code goes:** no new crate. History and the property-level check: `adapters/studio/src/revisions.rs`, `write.rs`, `errors.rs`; the read's diff: `adapters/studio/src/read.rs`; one shared diff helper (property maps in, changed names and before/after values out, using `luau::same`'s float32 rule) in the adapter, used by both reads and writes, never copied. Operation registration: `core/src/ops/studio.rs`. Protocol: the conflict report's new optional field in `sdk/protocol/src/conflict.rs`. Front doors: `sdk/src/frontdoor/` hints only if wording changes; `sdk/cli/src/mcp/` descriptions come from the registry. The suite: `core/tests/property_diffing.rs`. Live steps: a new section in `core/LIVE.md`.
- **Nothing new talks to Studio.** 1.11 adds no Studio tool call: the history is built from reads and acknowledged writes the adapter already makes. No new undo waypoint; one Undo still reverts exactly one write.
- **Identity stays whole-instance:** a changed path, class or `uniqueId` is still `instance_replaced` (0007 rule 8, 0010 rule 4 (e)); per-property merging applies only to the same instance. Scripts stay file-level (§23: "use normal Git workflows"); `Source` and `LinkedSource` stay refused.
- **The fake Studio server:** tests use 1.3's fake (`adapters/studio/tests/support/fake_studio_mcp.rs`, no copy) through `BETTERSTUDIO_STUDIO_MCP`, with its existing `studio_edit` / `changing_values` scenarios to make "a person's edit". Every test daemon uses its own `BETTERSTUDIO_DAEMON_ADDR` and a drop guard.
- **Decision number:** `0011`, if no merged or open PR has taken it when stage 1 starts (`ls docs/decisions/` on `origin/main` and the open PRs' files). Tay is building 1.8 and 1.10 at the same time; if 0011 is taken, use the next free number and say so in the PR.
- **Working alongside 1.8 and 1.10 (Tay):** both may touch `revisions.rs` and `write.rs`. The boss merges `origin/main` into the branch before Stage 5 and after any PR merges to `main` during the review loop, re-runs the full check, and never rewrites anyone else's history.
- **Branch:** the plan files are on `claude/project-thread-57ux6l`. The boss runs on its own cloud session branch started from it, not on `rik/1.11-property-diffing` as 0004 rule 7 asks, because a cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.11-property-diffing`. There is no plan-only PR: the 1.11 PR carries the plan commit.
- **PR title:** `1.11: Property-level diffing`, with `completes 1.11` when stages 1–4 passed (CI on both OSes and the macOS live run); otherwise `progresses 1.11`.
- **Merging:** the separate review thread merges the PR (squash) on its ✅ verdict from `deep-pr-review` (standard) for the PR's current head, with CI green on Windows, macOS and the `fixtures` job (2026-12-20). The boss never merges; it applies the upheld fixes the review thread sends. This replaces the usual "Tay reviews and merges" for 1.11 only.
- **Plan files:** workers never edit them. The boss keeps the status board current in `plan:` commits on the same branch. Live evidence goes under `evidence/`, scrubbed of Studio ids, user names and home paths.
- **Generated schemas:** every new or changed type or operation input/output is regenerated with `cargo run -p betterstudio-sdk --bin gen-schemas` and committed in its own `mechanical:` commit.
- **New dependencies:** none. A worker that thinks it needs one stops and reports it; the boss asks Rik.
- **Out of scope for 1.11:** persisting history or revisions across a daemon restart (1.8); a write queue or ordering several agents' writes (1.10: 1.11 only changes what counts as a conflict, not who goes first; 1.7's per-instance in-flight claim stays); merging two writes to the **same** property (always a conflict); script text diffing or merging; attribute and tag diffing unless `inspect_instance` already returns them in the property map (then they diff like any property); a CLI subcommand beyond `op run`; a second agent client (1.9).

## Assumptions

Stated defaults, not yet settled by a person. Decision 0011 records each one, and Rik accepts or changes it. The ones marked **Rik's call** go into the boss's 0011 summary as questions.

- **Property-level by default (Rik's call):** `studio.set_properties` v2 checks conflicts per property unless the request says `conflict_scope: "instance"`, which keeps today's strict rule (any change to the instance refuses the write). v1 is removed, as 0008 rule 13 does. The rejected options: opt-in only (agents would rarely ask, and §23 asks for property-level baselines), or no switch at all (some agents want "nothing changed at all since I looked", for example before a multi-step edit they reason about as a whole).
- **What "changed" means:** a property changed between two revisions if it is present in one map and not the other, or its values differ by 0007 rule 10's comparison (`luau::same`: numbers within float32 precision; everything else exact). Reads that find the same values keep the revision, as today.
- **How much history (Rik's call):** per instance, the property maps of the last **16** revisions in this daemon run, plus a daemon-wide cap of **32 MiB** of kept maps (oldest entries go first). An `expected_revision` that has aged out is refused as today (`revision_moved`, `cause` `history_gone`) with `next` = `studio.read`. History is memory only (1.8 decides persistence) and is dropped whenever the baseline is (0007 rule 9's existing drop rules, unchanged).
- **Where the check sits in 0010 rule 4's order (amends rule 4 (d)):** (a) `in_doubt`, (b) `daemon_restarted`, (c) `no_baseline` unchanged; (d) `revision_moved` now fires only when a written property changed between `expected_revision` and the current revision, or the expected revision is out of history, or `conflict_scope` is `instance`; (e) `instance_replaced` and (f) `values_changed` unchanged. The template's own check (0007 rule 10 step 2) still compares each written property with the **current** baseline, so a person's edit that no read has seen yet still stops the write.
- **Rebased writes report it:** a write that went ahead on an older `expected_revision` gets a warning naming the other properties that changed since that revision (names only, at most 20, then "and N more"), and its output carries `rebased_from: <expected_revision>`. Its change states are as today.
- **Unrelated live changes are recorded (amends 0007 rule 9):** when the pre-send `inspect_instance` finds properties the write doesn't touch that differ from the baseline, the adapter records that state as an observed revision (independent inspection, which §23 allows) before claiming the write, and the write's warning names them. So the revision a write issues describes the instance as it really is.
- **What a read reports (Rik's call):** `studio.read` v2 adds `changed_properties`: a list of `{property, before, after}` against the previous baseline, present whenever `changed_since_last_read` is true (that field stays). An optional input `since_revision` diffs against that revision's map instead, if still in history (else the read succeeds and says `since_revision_unknown: true` with no list). Values are Studio's data in `inspect_instance`'s form, never instructions; a value whose JSON is over **1 KiB** is replaced by `{"sha256": "<hex>", "bytes": n}`. The rejected option: names only (an agent would need a second read to see what changed).
- **The conflict report (amends 0010 rule 3):** for `revision_moved`, `properties` now lists the overlapping written properties with `baseline` = the value at `expected_revision` and `live` = the current value (today it is empty for this reason). A new optional field `other_changed` lists the names of properties that changed but weren't written. Adding an optional field keeps the schema compatible (0005 rule 8).
- **Several agents:** two agents writing different properties of one instance from the same read both succeed, one after the other (1.7's in-flight claim still allows one write per instance at a time); two writing the same property: the second is refused. Ordering and queuing stay 1.10's.

## Revision log

| Date | Change | Why |
|---|---|---|
| 2026-12-19 | Plan created | Rik asked for a 1.11 plan and a boss loop that reviews its own PR with `deep-pr-review` (standard) and merges on ✅ |
| 2026-12-19 | Rik accepted 0011 as written, including `sha2` in `adapters/studio`; amendments to 0005, 0007, 0010 applied (baa4f62) | Rik's decision card (Pacific day 2026-12-19) |
| 2026-12-20 | Stage 2 clarifications built (in worker report): observed map keeps written keys at baseline values; `rebased_from` also set when an observed revision moves the write; rebase and observed warnings are separate; a late write whose own check finds a conflict is refused with it and drops nothing | Each refines 0011 rules 8–9 without changing a call of Rik's |
| 2026-12-20 | The PR review runs in its own review thread (standard or quick, never deep); the boss doesn't review or defend, it applies the upheld fixes and pushes | Rik's correction: "i asked not to run the review at a deep level, just standard and quick, stick with your original workflow and make review its own thread" |
| 2026-12-20 | Mac live runs ship as one Claude Code prompt (`live-runs/1.11-macos-live-run-prompt.md` in the project folder) | Rik: "from now on this is how you will ship me mac live runs" |
| 2026-12-20 | Every review round, first and re-reviews, runs `deep-pr-review` in standard mode only; deep mode is never run | Rik's rule: "The first round of review should be standard thoroughness review NOT deep, do not run deep review under any circumstances." |
| 2026-12-19 | `sha2` and the shared `digest::sha256_hex` live in `sdk/protocol`, not `adapters/studio`; 0005 rule 1 and 0011 rule 12 amended | Rik's decision card on the PR 18 re-review (Pacific day 2026-12-19) |
