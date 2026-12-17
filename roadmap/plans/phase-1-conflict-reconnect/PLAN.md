# Plan: Conflict and reconnect handling (1.7)

- **Owner:** Rik
- **Roadmap ID:** `1.7` Conflict and reconnect handling (Pivotal, Studio side): "Stop a change if the expected revision moved; after a disconnect, read back the real state before continuing."
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md). Phase 1's exit gate names this work: "disconnect and conflict tests pass".
- **Spec sections:** §13.6 ("On timeout or disconnection, preserve the latest known revision and any partial effects, then reconnect and read back actual state. If the expected revision changed, stop the mutation and present a conflict. If a dependency is unavailable, report degraded capabilities and keep read-only functions working"), §23 (check conflicts before mutation; record a new revision only on acknowledgement or independent inspection; detect deletion, recreation and ambiguous matches and "require resolution rather than assuming identity"; for filesystem conflicts use normal Git workflows; "If a human edits an affected object, detect the revision change where supported and stop stale agent mutations"), §13.3 (typed results; read-only and changing operations distinguishable; idempotency keys) of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0003](../../../docs/decisions/0003-core-service-stack.md) rules 2, 4, 7 and 8 (tokio; a timeout on every call; the daemon owns the Studio connection and revisions; revisions unambiguous across restarts without persisting); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rules 2–4 and 6; [0005](../../../docs/decisions/0005-operation-envelope.md) (no new error code, status or change state; `stale_revision` "a conflict, the mutation stopped"; `details` is any JSON the operation adds; R6, R9, R11, R12); [0006](../../../docs/decisions/0006-core-daemon-and-channel.md) rules 4, 5, 9 and 10 (handshake and `welcome`; lifecycle; the registry's descriptor; idempotency keys, which a retry after a dropped connection may reuse from a new session, and which are lost on restart); [0007](../../../docs/decisions/0007-studio-adapter.md) rules 1, 3, 6, 7, 9, 10 and 11 (one child, the next call starts a new one; 30-second call timeout and what a timed-out write reports; a gone `studio_id` drops its baselines; one error module; revisions and when baselines drop; the write template; change states); [0008](../../../docs/decisions/0008-cli-and-mcp-server.md) rules 6, 10, 12 and 14 (exit 4 "needs a readback" and exit 6 "conflict"; `sync status`; the MCP server's resend-reads-only rule; equivalent results); [0009](../../../docs/decisions/0009-script-sync.md) rules 8, 9, 11 and 16 (script states, "behind" versus `studio_differs`, the write's conflict check and wait, and "resolving a conflict is 1.7's")
- **Created:** 2026-12-17
- **How it runs:** a boss Claude Code session runs four worker subagents one after the other, reviews each against the checklist in [`boss/BOSS.md`](boss/BOSS.md), pushes, opens the PR, gets Rik to run a short live diagnostic early (Stage 2) and the full live checks late (Stage 6), and then hands the PR to a separate review thread for the deep PR review. Stages 1, 3, 4 and 5 need no Studio and run in a cloud session against 1.3's fake Studio MCP server, taught new ways to fail here; Windows and macOS behaviour is proven by CI on the PR.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions, assumptions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0010 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | Live diagnostic on Rik's Mac: what Studio and its MCP server do when the connection breaks, Studio restarts, or a write is cut off | Preparing or reading the diagnostic |
| [`stages/stage3.md`](stages/stage3.md) | Conflicts: one typed conflict report on every `stale_revision`, and a way to resolve a script conflict | Building or reviewing the conflict work |
| [`stages/stage4.md`](stages/stage4.md) | The daemon and Studio: in-doubt instances, reconnect then read back inside the write, daemon-side deadlines, new fake-server failures | Building or reviewing the Studio-side work |
| [`stages/stage5.md`](stages/stage5.md) | Agents and the daemon: telling a restarted daemon from a broken connection, safe resends, readback after a broken change, `sync status`, the gate test suite | Building or reviewing the front-door work |
| [`stages/stage6.md`](stages/stage6.md) | Live runs on a real Studio, macOS and Windows | Preparing or running the live checks |
| [`stages/stage7.md`](stages/stage7.md) | PR, boss review, deep PR review, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.7-design-diagnostic.md`](boss/briefs/1.7-design-diagnostic.md) | Brief for `worker-1.7a` (stage 1, Phase 2.1) | Starting or debugging that worker |
| [`boss/briefs/1.7-conflicts.md`](boss/briefs/1.7-conflicts.md) | Brief for `worker-1.7b` (stage 3) | Starting or debugging that worker |
| [`boss/briefs/1.7-studio-reconnect.md`](boss/briefs/1.7-studio-reconnect.md) | Brief for `worker-1.7c` (stage 4) | Starting or debugging that worker |
| [`boss/briefs/1.7-agent-reconnect.md`](boss/briefs/1.7-agent-reconnect.md) | Brief for `worker-1.7d` (stage 5, Phase 6.1) | Starting or debugging that worker |
| `evidence/` | Live output from stages 2 and 6 (created by those stages) | Checking what real Studio did |

## Goal

When this plan is done, one pull request is waiting for Tay's review. It makes BetterStudio safe to use when things go wrong halfway: a person edits the same thing an agent is changing, Studio's MCP server stops answering, Studio is closed and reopened, or the agent's own connection to the daemon breaks or the daemon restarts. In each case BetterStudio stops a stale change, tells the agent exactly what conflicted, and reads back the real state before anything continues, so an agent never has to guess.

1. **Proposed decision 0010**, the record for conflicts and reconnects. It says what a conflict report holds, how a script conflict is resolved, what "in doubt" means for an instance whose write was cut off, when and how BetterStudio reconnects and reads back on its own, how long each changing operation may take on the daemon's side, how a front door tells a broken connection from a restarted daemon, when a changing request may be sent again, and what 1.7 leaves to 1.8, 1.10 and 1.11. It amends 0006 rules 4 and 9 (`daemon_run` in `welcome`; a deadline in each descriptor), 0007 rules 3 and 9 (keep the last known revision instead of dropping it), 0008 rule 12 (the MCP server's resend rule) and 0009 rules 9 and 12 (`expected_studio_revision`; filling `studio_id` for `sync.read_script`), each marked as Rik's amendment format asks, to apply only once 0010 is accepted.
2. **Conflicts presented, not just refused** (stage 3): every `stale_revision` error, from `studio.set_properties` and `sync.write_script` alike, carries one typed conflict report in `details`: what was expected, what is there now, why they differ (someone else changed it, the daemon restarted, the instance is in doubt, Studio's copy of a script differs), and which read to run next. For scripts, a new read-only `sync.read_script` shows both sides, and `sync.write_script` gains `expected_studio_revision`, so an agent can resolve a conflict it has seen instead of being stuck behind `studio_differs`.
3. **Reconnect, then read back** (stage 4): when a `studio.set_properties` call times out or its connection breaks after the write was sent, the adapter starts a new connection and reads the instance back within the same operation, and turns each `unknown` change into what really happened. If that readback can't happen, the instance stays **in doubt**: its last known revision is kept (not dropped), and any write to it is refused until a read settles it. Every changing operation gets a daemon-side deadline, so the daemon always answers before the front door gives up (the follow-up the 1.6 review asked for).
4. **Agents and a broken daemon connection** (stage 5): the daemon's `welcome` names its run, so a front door knows whether it reconnected to the same daemon or a new one. The MCP server gives every changing call an idempotency key; after a broken connection to the same daemon it asks again with that key and gets the first result; after a daemon restart it never resends, and instead reads back the affected resource and returns that with the "outcome unknown" answer. The CLI's hints name the right read (`sync.check` for scripts). `sync status` shows instances in doubt and changes lost with a closed Studio. One test suite, the phase gate's "disconnect and conflict tests", runs every case.
5. **Proof on a real setup**: an early diagnostic on Rik's Mac (Stage 2) settles what real Studio does when its MCP server or Studio itself goes away; the full live run (Stage 6) has a person's edit stop a stale change with a readable conflict, BetterStudio recover from a killed MCP server and a reopened place, and Claude Code resolve a script conflict through the MCP server, on macOS and Windows.

1.7 sits on 1.2, 1.3, 1.4, 1.5 and 1.6 (all merged; 1.2 and 1.3 Complete in the sheet). 1.8 (evidence, persistence, stable ID mapping), 1.9 (second client), 1.10 (several agents) and 1.11 (property-level diffing) build on it.

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik and Tay can read one page that says what BetterStudio does when a change conflicts or a connection breaks, and which choices are theirs | AUTONOMOUS (acceptance happens in stage 7) | 2 | none |
| [2](stages/stage2.md) | Rik has seen, on his own Studio, what happens to ids, revisions and a cut-off write when Studio's MCP server or Studio itself goes away and comes back | HUMAN-INTERRUPTED (2.2) | 3 | 1 |
| [3](stages/stage3.md) | An agent that hits a conflict is told what it expected, what is there now and what to read next, and can resolve a script conflict it has seen | AUTONOMOUS (Windows and macOS through CI) | 3 | 1 |
| [4](stages/stage4.md) | When Studio stops answering mid-write, BetterStudio reconnects, reads back, and reports what really happened, or keeps the instance in doubt and refuses to build on a guess; the daemon always answers before the front door gives up | AUTONOMOUS (Windows and macOS through CI) | 4 | 1, 2, 3 |
| [5](stages/stage5.md) | When an agent's connection to the daemon breaks or the daemon restarts, the agent gets the real outcome or a readback, never a silent double change, and the phase gate's disconnect and conflict tests pass | AUTONOMOUS (Windows and macOS through CI) | 4 | 1–4 |
| [6](stages/stage6.md) | Rik (and Tay on Windows) have seen a person's edit stop a stale change, BetterStudio recover from a killed MCP server and a reopened place, and Claude Code resolve a script conflict | HUMAN-INTERRUPTED (6.2, 6.3) | 3 | 1–5 |
| [7](stages/stage7.md) | Tay has one reviewed PR for 1.7, the sheet says it's waiting for review, and Rik has the review report | HUMAN-INTERRUPTED (7.4, 7.5) | 5 | 1–6 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0010.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md, decisions 0003–0009, the 1.6 review reports
   │
   ├── worker-1.7a → stage 1 and Phase 2.1 (0010 draft and check; the live diagnostic test
   │        and DIAGNOSTIC.md), phases 1.1 → 2.1
   │        boss reviews (checklist items 1–11), at most two fix rounds
   │        boss posts 0010 to Rik in his decision format with the diagnostic steps (Phase 2.2),
   │        keeps going (0010 stays proposed; the diagnostic blocks only stage 4)
   │        boss pushes and opens the draft PR
   │
   ├── worker-1.7b → stage 3 (conflict report, script conflict resolution), phases 3.1 → 3.3
   │        boss reviews, pushes; CI proves 3.x on Windows and macOS
   │
   ├── (wait here for Rik's diagnostic output if it hasn't come) boss → Phase 2.3:
   │        records findings, revises 0010 where the facts differ, tells Rik what changed
   │
   ├── worker-1.7c → stage 4 (in doubt, reconnect and readback, deadlines, fake server),
   │        phases 4.1 → 4.4; boss reviews, pushes; CI proves 4.x on Windows and macOS
   │
   ├── worker-1.7d → stage 5 and Phase 6.1 (daemon run in welcome, safe resend, readback after
   │        a broken change, sync status, gate suite, LIVE.md)
   │        boss reviews, pushes; CI proves 5.x on Windows and macOS
   │
   ├── Boss → stage 6: posts Rik the live checklist; Tay gets the Windows steps (Rik decides);
   │        failures go back to the owning worker, then the person re-runs the failing step
   │
   └── Boss → stage 7: finish the PR, ask the review thread for the deep PR review (standard),
            apply the fix list through the owning worker, sheet, handoff
```

Four workers, each with a small context: the design and the diagnostic harness (worker-1.7a), the conflict report and script resolution (worker-1.7b), the Studio-side reconnect work, which waits for the diagnostic (worker-1.7c), and the front-door reconnect work with the gate suite and the live checklist (worker-1.7d).

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0010 | [x] | `docs/decisions/0010-conflict-and-reconnect.md` (c91de9d); headings diff empty; Status `proposed` |
| 1.2 | Check the draft against the spec and 0003–0009 | [x] | 33/33 terms found in 0010 (boss grep); `git diff --stat origin/main -- docs/decisions/` names only 0010 |
| 2.1 | Live diagnostic test and steps | [x] | `live_reconnect`: 8 passed, 1 ignored (needs live Studio); hooks behind `test-support` feature; `evidence/DIAGNOSTIC.md` (2764fd5) |
| 2.2 | Rik runs the diagnostic on his Mac | [x] | `evidence/diagnostic-macos-2026-12-16/` (run1 D1–D6, run2 D4), Studio 0.751, macOS 27.2.1 |
| 2.3 | Record findings and revise 0010 | [x] | D1–D6 in stage2.md 2.3 Notes; 0010 rules 10, 11, 12, 13 revised (Revision log) |
| 3.1 | The conflict report type (protocol) | [x] | `cargo test -p betterstudio-protocol --locked conflict` 8 passed; schema up to date (5579a52, 461c126) |
| 3.2 | Every `stale_revision` fills the report | [x] | `cargo test --workspace --locked conflict_report` 12 passed, every reason but `in_doubt` (stage 4) (6f68def) |
| 3.3 | Resolving a script conflict: `sync.read_script`, `expected_studio_revision` | [x] | `--test sync resolve` 5 passed; equivalence 2 passed (0bfe2a9). Windows/macOS: CI on PR 17 |
| 4.1 | Fake server: cut-off writes and restarts | [x] | `cargo test -p betterstudio-adapter-studio --locked fake_` 24 passed (8849768, 9b68e8a) |
| 4.2 | In doubt: keep the last known revision, refuse writes until a read | [x] | `cargo test --workspace --locked in_doubt` 13 passed (02fa7ea) |
| 4.3 | Reconnect and read back inside the write | [x] | `--locked recovery` adapter 12 + core 1 passed; one `luau set_properties` per test from the fake log (7cfec79) |
| 4.4 | Daemon-side deadlines | [x] | `--locked deadline` 6 + 5 passed (625f61f, 4ac3acf mechanical). Windows/macOS: CI on PR 17 |
| 5.1 | The daemon's run in `welcome`; front doors wait the operation's deadline | [x] | `daemon_run` tests, `read_timeout` agrees with every deadline, op run newest version (c7b1b2f, c5d7f35) |
| 5.2 | Safe resend and readback after a broken change (MCP and CLI) | [x] | `sdk/cli/tests/reconnect.rs` F1–F4, F6 (197e5a2, 7aba627) |
| 5.3 | `sync status`: in doubt and lost | [x] | sync_status in doubt and lost, F7 (9f6c2b8) |
| 5.4 | The disconnect and conflict test suite, equivalence, docs | [x] | gate suite: `conflict_reconnect` 16 + `reconnect` 8 = 24 cases, equivalence 2 (32da9b1). Windows/macOS: CI on PR 17 |
| 6.1 | Live checklist written (`core/LIVE.md`) | [x] | `core/LIVE.md` (373a5d7); its Studio-free table re-run on Linux, exit codes match |
| 6.2 | Live run on macOS (Rik) | [ ] | |
| 6.3 | Live run on Windows | [ ] | |
| 7.1 | Full local check and push | [ ] | |
| 7.2 | Open the PR (or finish the draft) | [ ] | |
| 7.3 | Boss review and deep PR review (standard) | [ ] | |
| 7.4 | Update the progress sheet | [ ] | |
| 7.5 | Hand off to Tay and close out | [ ] | |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| after 1.2 (non-blocking) | Rik reads the boss's summary of 0010 and says accept, change or reject, including the calls listed under Assumptions | A message in Rik's decision format: what it answers, what it decides, options weighed, costs accepted, calls that are Rik's |
| 2.2 | Rik, on his Mac, opens a `fixture-run-*` copy with Studio's MCP server on and runs the diagnostic test, which pauses for him to kill `StudioMCP`, turn the MCP server off and on, and close and reopen the copy, following `evidence/DIAGNOSTIC.md` | The test's JSON output saved; whether `studio_id` and `uniqueId`s survive each kind of break; whether a write cut off right after sending landed; how long Studio took to answer again |
| 6.2 | Rik, on his Mac with a fixture copy and Script Sync on: runs the CLI steps in `core/LIVE.md`, then gives Claude Code the prompts in it | Each step's JSON and exit code match LIVE.md; a person's edit gives a conflict report naming the property and both values; a killed `StudioMCP` mid-session is recovered by the next call with a readback; a reopened place needs a fresh read; Claude Code resolves a script conflict through `sync.read_script` and `script_change`; evidence under `evidence/macos-<date>/` |
| 6.3 | Whoever has Windows (Tay, unless Rik says otherwise) does the same | Same, under `evidence/windows-<date>/` |
| 7.4 | Rik OKs the sheet change if the boss can't write it | Row 1.7 reads "Agent committed (waiting for review)", Owner Rik, PR link |
| 7.5 | Rik or Tay accepts or rejects decision 0010; Tay reviews and merges | Decision status changed by a person; PR approved by the other person (0004 rule 8) |

## Conventions

- **Where code goes:** no new crate. The conflict report type is in `betterstudio-protocol` (`sdk/protocol/src/`), next to the error type it fills, with its schema generated into `sdk/schemas/`. In-doubt tracking, the recovery readback and the per-call deadline are in the Studio adapter (`adapters/studio/src/revisions.rs`, `write.rs`, `connection/`). Script conflict resolution is in `core/src/ops/sync/` (`read.rs` new for `sync.read_script`, `write.rs` for `expected_studio_revision`) and the filesystem adapter only if a helper it already owns needs a small change. Daemon-side deadlines are in core's dispatch (`core/src/dispatch.rs`) and the registry descriptor (`core/src/registry.rs`, `sdk/protocol`'s `OperationDescriptor`). The daemon's run ID in `welcome` is in `core/src/channel/` and `sdk/protocol/src/channel.rs`. The front-door work is in `sdk/src/frontdoor/` (timeouts, hints, resend rule) and `sdk/cli/src/mcp/` (`session.rs`, `tools.rs`) and `sdk/cli/src/sync.rs` (`sync status`). The gate suite is `core/tests/conflict_reconnect.rs` and `sdk/cli/tests/reconnect.rs`.
- **Nothing new writes to Studio.** Every readback 1.7 adds uses `inspect_instance`, `search_game_tree` or `script_read`, never `execute_luau`, so recovering adds **no undo waypoint**. No new tool joins 0007's allowlist. BetterStudio still never writes a script's `Source` (0009 rule 1): resolving a script conflict writes the **file**, and the sync tool moves it.
- **The fake Studio server:** tests reach Studio only through the daemon with `BETTERSTUDIO_STUDIO_MCP` pointing at 1.3's fake server (`adapters/studio/tests/support/fake_studio_mcp.rs`, no copy). Stage 4 adds scenarios: a write that **applies and then hangs**, one that **applies and then dies**, one that dies **before** applying, a server that **restarts with the same `studio_id`** and one that comes back with **a new `studio_id`** (a reopened place), one whose instance changes `uniqueId` across the restart, and a person's edit landing **between** the cut-off and the recovery readback. The world the fake keeps must survive its own restart for these (a state file the test names). Every test daemon uses its own `BETTERSTUDIO_DAEMON_ADDR` and a drop guard, like 1.2's tests.
- **Killing the daemon in tests:** stage 5's tests stop a test daemon hard (kill, not `daemon.shutdown`) mid-operation and start a new one at the same address. They kill only processes the test started, by their handle.
- **Decision number:** `0010` is reserved for this plan's design record.
- **Branch:** the plan files are on `claude/project-thread-gyrk2y`. The boss runs on its own cloud session branch, started from that branch, not on `rik/1.7-conflict-reconnect` as 0004 rule 7 asks, because a cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.7-conflict-reconnect`. There is no plan-only PR: the 1.7 PR carries the plan commit.
- **PR title:** `1.7: Conflict and reconnect handling`, with `completes 1.7` only if every phase in stages 1–6 passed, CI and both live runs included; otherwise `progresses 1.7` (Rik may choose to merge with the Windows run pending, as he did for 1.3 and 1.6).
- **Plan files:** workers never edit them. The boss keeps the status board current and commits it in `plan:` commits on the same branch. Live evidence goes under this plan's `evidence/` folder, committed by the boss, scrubbed of Studio ids, user names and home paths.
- **Generated schemas:** every new or changed protocol type, operation input or output is regenerated with `cargo run -p betterstudio-sdk --bin gen-schemas` and committed in its own `mechanical:` commit.
- **New dependencies:** none. Everything here uses crates the workspace already has (`tokio`, `serde`, `schemars`, `sha2`, `uuid`, `rmcp` `=3.13.0`). A worker that thinks it needs one stops and reports it; the boss asks Rik.
- **Out of scope for 1.7:** persisting revisions, baselines, in-doubt marks or idempotency keys across a daemon restart, and evidence records (1.8: after a restart, everything in doubt is simply unknown, and 1.7 says so); a stable ID mapping across places, renames and moves (1.8); a write queue or fair ordering for several agents (1.10: 1.7 keeps the per-project write lock 1.6 added); whole-instance property diffing (1.11: 1.7's conflict report compares only the properties a write touches, as 0007 rule 10 already checks); Git merges or any Git write (§23: "use normal Git workflows"; BetterStudio reports, the person or agent runs Git); three-way merging of script text (an agent merges; BetterStudio shows both sides and checks revisions); retrying a changing request automatically after a daemon restart, ever; choosing a Studio for the person after a reopen (§13.1: `connect` asks again); a second agent client (1.9); deleting `spikes/stack-0.4/`.

## Assumptions

Stated defaults, not yet settled by a person. Decision 0010 records each one, and Rik or Tay accept or change it. The ones marked **Rik's call** go into the boss's 0010 summary as questions. Stage 2's diagnostic may change the ones marked *(diagnostic)*.

- **What "a conflict" is, and how it is shown (Rik's call):** still `stale_revision` (0005: no new code or status), with one typed report in the error's `details`, schema `conflict-report`: `resource`; `reason`, one of `revision_moved` (someone else changed it since the agent's read), `no_baseline` (never read in this daemon run), `daemon_restarted` (the expected revision comes from an earlier run of the daemon: its `studio:<run>:…` part is not this run's), `in_doubt` (an earlier write's outcome is still unknown, rule below), `values_changed` (the write template found live values that differ from the baseline), `studio_differs` and `studio_has_script` (0009's script cases), `file_changed` (the file's revision isn't the expected one); `expected_revision` and `current_revision` (each when known); for Studio properties, each written property's baseline value and live value (only the properties the write named: whole-instance diffing is 1.11); for a script, the file's expected and current revisions and Studio's text revision, **never any script text**; and `next`, the read-only operation that settles it (`studio.read` with its input, or `sync.read_script` / `sync.check`). The rejected options: a new error code `conflict` (0005 chose one code per fact, and `stale_revision` already means exactly this), or free-form `details` per operation (an agent would have to learn each shape).
- **Resolving a script conflict (Rik's call):** a new read-only operation **`sync.read_script`** v1 (`{path, studio_id?}` → the file's text and revision, Studio's normalised text and its **Studio text revision** `studio:sha256:<hex>` of 0009 rule 6's normalised text, and whether they are equal, behind or differ), and `sync.write_script` v2 gains an optional **`expected_studio_revision`**: when given and Studio's current text revision equals it, 0009 rule 9's Studio check passes even though Studio differs from the file, because the agent has seen Studio's side and chosen. So an agent can keep the person's Studio edit (write Studio's text to the file), keep its own, or merge, and the write still refuses if either side moved again. `sync.check` adds the Studio text revision to each file it reads. The rejected options: report only, and leave the person to fix it by hand (an agent could never get past `studio_differs`); a `--force` that skips the Studio check (it would overwrite what nobody has seen).
- **In doubt instead of dropped (Rik's call; amends 0007 rules 3 and 9):** when a write's outcome is unknown (timeout, broken connection, unparseable answer, after sending), the instance's baseline and last known revision are **kept** and marked **in doubt**, with the values the write sent. A write to an instance in doubt is refused (`stale_revision`, reason `in_doubt`) until a `studio.read` settles it. That read compares Studio's values with both the baseline and the sent values and says, per property, `landed`, `not_landed` or `changed_by_someone_else` (in a new `settled` field of its output), then issues a revision as 0007 rule 9 already says. §13.6 asks to "preserve the latest known revision and any partial effects"; dropping it today loses the fact that a write may have happened. The rejected option: keep today's drop, where the next read can't tell the agent whether its own write landed. A `studio_id` that is gone (closed place, 0007 rule 6) still drops its baselines, but its in-doubt writes are kept in a **lost** list that `sync status` shows until the daemon stops, so nobody believes they landed.
- **Reconnect and read back inside the write (Rik's call):** when `studio.set_properties` times out or its connection breaks **after** the template was sent, the adapter, within the same operation: starts a new `StudioMCP` child (0007 rule 1 already starts one on the next call; here the write makes that call), runs the contract check, and reads the instance back with `inspect_instance` (no `execute_luau`, no undo waypoint), **once**, within a recovery budget the deadline keeps back for it (default 20 s: a new child's `initialize` and `tools/list` may take 10 s each, 0007 rule 3). Each `unknown` change becomes `verified` (acknowledgement `readback`) if the live value is what was sent, `planned` if it is still the baseline, and stays `unknown` with a `values_changed` conflict report if it is neither. The result keeps the original error (`timeout` or `not_connected`) and adds `details.recovery` (`settled`, `in_doubt` or `not_attempted`, and why). If the readback can't happen (Studio still gone, new `studio_id`, different `uniqueId` at the path), the instance stays in doubt. The rejected options: leave every recovery to the agent's next read (the agent sees `unknown` and has to know to read), or retry the write itself (it may have landed; a second send could stack two undo steps or overwrite a person's edit).
- **Identity across a reconnect** *(diagnostic)*: the recovery readback trusts that the instance is the same only if the `studio_id` is the same and the `uniqueId` at the path equals the tracked one. Stage 2 shows whether killing `StudioMCP`, toggling the MCP server, or reopening the place keeps `studio_id` and `uniqueId`s. If a reopened place keeps its `uniqueId`s under a new `studio_id`, 0010 still treats it as a new Studio (§13.1: never assume; copies of a file share ids, 0007 rule 8).
- **Daemon-side deadlines (Rik's call; amends 0006 rule 9's descriptor):** each changing operation declares a **deadline** in its descriptor (`deadline_seconds`), and the daemon answers by then whatever happens: `studio.set_properties` 60 s (its Studio calls share what is left after the 20-second recovery budget), `sync.write_script` 25 s plus its `wait_seconds`. Each Studio call inside an operation gets `min(30 s, time left)`. The front doors wait each operation's deadline plus 10 s, read from the descriptor, replacing 1.6's special case for `sync.write_script` (`frontdoor::read_timeout`). So a hung Studio ends in the daemon's own answer, never in the front door's "outcome unknown" (the 1.6 review's suggestion). The rejected options: keep one 30-second client timeout and per-call Studio timeouts (a hung call at 29 s still loses the answer), or raise the client timeout alone (the daemon could still take longer).
- **A restarted daemon versus a broken connection (Rik's call; amends 0006 rule 4's `welcome` and 0008 rule 12):** the `welcome` gains **`daemon_run`**, a v4 UUID made when the daemon starts (the adapter's revision run, 0007 rule 9, is the same value, so a revision names the daemon run that issued it). The MCP server sends every changing call with an idempotency key (the agent's if given, else one it makes). If the connection breaks after sending, it reconnects: **same `daemon_run`**: it sends the same request again with the same key, which 0006 rule 10 answers with the first result (or `invalid_request` retriable while the first is still running: it waits and asks again, within the deadline); **a new `daemon_run`**: it never resends (keys are gone, 0006 rule 10), and returns "outcome unknown" (exit 4's meaning) with a **readback attached**: `studio.read` of the path and properties for `studio.set_properties`, `sync.check` of the file for `sync.write_script`. The CLI is one command per process, so it doesn't resend: on a broken changing call it exits 4 and its hint names the same readback (and `sync.check` for scripts, the 1.6 review's ask). The rejected options: never resend (today's rule: safe but leaves every broken change unknown even when the daemon has the answer), or resend after a restart with `expected_revision` as the guard (a write with no `expected_revision` would run twice).
- **`sync status`:** gains `in_doubt` (instances whose last write is unknown, with the properties and when) and `lost` (in-doubt writes in a Studio that went away), never calling Studio, as 0008 rule 10 asks. After a daemon restart both are empty and the text says nothing from before the restart is known (persisting is 1.8's).
- **The gate suite:** Phase 1's exit gate says "disconnect and conflict tests pass". 1.7 names them: `core/tests/conflict_reconnect.rs` (adapter and daemon cases) and `sdk/cli/tests/reconnect.rs` (front-door cases), each case listed in 0010 with the spec sentence it proves. Phase 1's gate review runs these two files.
- **Studio restarts and the remembered Studio:** a `studio.json` whose `studio_id` Studio no longer knows keeps failing with exit 7 and "run `betterstudio connect`", as 1.4 built. 1.7 doesn't pick the reopened place for the person (§13.1).

## Revision log

| Date | Change | Why |
|---|---|---|
| 2026-12-17 | Plan created | Rik asked for a plan for 1.7 and a boss loop to build it |
| 2026-12-17 | 0010 rule 8: `op run` without `--version` runs the newest version the daemon lists; `sync.write_script` v1 stays removed. Built by worker-1.7d (front doors) | Rik's call on the boss's decision card: removing v1 broke a plain `op run` |
| 2026-12-17 | 0010 rules 12, 13, 23 (R3): a recovery readback that sees a sent value still at its baseline reads once more 3 s later and, if still there, leaves the change `unknown` and the instance in doubt (`not_landed_yet`); never `planned`, never retriable | Diagnostic D4 (`evidence/diagnostic-macos-2026-12-16/run2/D4-write-cut-at-send.json`): two of three cut-off writes read back at the baseline after ~110 ms and landed afterwards |
| 2026-12-17 | 0010 rule 10: a settling read reports `not_landed` only when it starts at least 5 s after the cut-off; sooner, the instance stays in doubt | Same D4 finding; 5 s is a margin over the sub-second landings seen, not a measured bound |
| 2026-12-17 | 0010 rule 11: Studio's "No Roblox Studio instances are connected" reply is recognised (`no_studio_connected`, `not_connected`), handled like a `studio_id` missing from a probe | Diagnostic D2 (`run1/D2-mcp-server-toggled.json`): with the MCP server off, a read came back `capability_unavailable`/`unrecognised`; the same `studio_id` and `uniqueId` returned when it was turned on |
