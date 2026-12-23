# Plan: Script sync with readback (1.6)

- **Owner:** Rik
- **Roadmap ID:** `1.6` Script sync with readback (Pivotal, Studio side): "Rojo or Script Sync plus Git, tracking written, synced, integrated and verified as different states (§23)."
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md)
- **Spec sections:** §23 (declare authority per domain: local scripts may be authoritative through the project's configured sync tool; use Script Sync or Rojo where compatible, and Git for filesystem revisions; a sync transaction has a baseline revision, affected resources, ownership, expected values, change plan, application result and destination readback; check conflicts before mutation; record a new revision only on acknowledgement or independent inspection; distinguish written, synchronized, integrated and verified: "If a model changes a file but Studio has not received it, the operation remains unsynchronized"; names and paths alone are not identity; for filesystem conflicts use normal Git workflows), §13.1 (bootstrap resolves connection status; never assume the focused Studio), §13.2 (identify source ownership, filesystem or editor, per domain during onboarding; write configuration only with permission), §13.3 (JSON output, read-only commands distinguishable from changes, same typed operations behind CLI and MCP), §13.6 (scoped project paths, reject traversal outside roots, untrusted repository content, on timeout or disconnect read back actual state, keep reads working when a dependency is missing), §26 (`adapters/filesystem/`: ownership, sync and Git integration) of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0003](../../../docs/decisions/0003-core-service-stack.md) rules 2, 5, 7 and 8 (tokio; schemas from Rust types; the daemon owns the Studio connection and revisions; revisions unambiguous across restarts); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rules 2–4 and 6 (code in `adapters/filesystem/`; new crate named `betterstudio-*`; generated schemas; live tests `#[ignore = "needs live Studio"]`); [0005](../../../docs/decisions/0005-operation-envelope.md) (the §23 change states `written`, `synced`, `integrated`, `verified` and `unknown` already exist; R1–R12; no new error code or status); [0006](../../../docs/decisions/0006-core-daemon-and-channel.md) rules 6–10 (`.betterstudio/` ignores itself; path checks against the roots; sessions, access levels, registry, idempotency); [0007](../../../docs/decisions/0007-studio-adapter.md) rules 4–9 and 13 (the allowlist already holds `script_read`; contract check; `studio_id` always explicit; one error module; `uniqueId` and ambiguity; revisions; `set_properties` refuses `Source` and `LinkedSource` until 1.6); [0008](../../../docs/decisions/0008-cli-and-mcp-server.md) rules 3, 8, 10, 13 and 15 (`--write` for changing operations; `.betterstudio/studio.json` supplies `studio_id`; `sync.status` "1.6 fills in scripts here"; a changing `sync.*` operation is in no MCP family until the family map names it)
- **Created:** 2026-12-16
- **How it runs:** a boss Claude Code session runs four worker subagents one after the other, reviews each against the checklist in [`boss/BOSS.md`](boss/BOSS.md), pushes, opens the PR, gets Rik to run a short live diagnostic early (Stage 2) and the full live checks late (Stage 6), and then hands the PR to a separate review thread for the deep PR review. Stages 1, 3, 4 and 5 need no Studio and run in a cloud session against 1.3's fake Studio MCP server, extended here to hold scripts and simulate a sync tool; Windows and macOS behaviour is proven by CI on the PR.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions, assumptions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0009 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | Live diagnostic on Rik's Mac: what Studio's `script_read` returns and how fast Script Sync (and Rojo, if installed) delivers a file change | Preparing or reading the diagnostic |
| [`stages/stage3.md`](stages/stage3.md) | The filesystem adapter: mappings from files to Studio scripts, file revisions, safe writes, Git status | Building or reviewing `adapters/filesystem/` |
| [`stages/stage4.md`](stages/stage4.md) | Studio side: reading a script's source back, the integration check, the fake server's scripts and fake sync tool | Building or reviewing the adapter changes |
| [`stages/stage5.md`](stages/stage5.md) | Core operations `sync.check`, `sync.write_script`, `sync.status` v2, and the CLI and MCP pieces | Building or reviewing the operations |
| [`stages/stage6.md`](stages/stage6.md) | Live runs on a real Studio with Script Sync, macOS and Windows | Preparing or running the live checks |
| [`stages/stage7.md`](stages/stage7.md) | PR, boss review, deep PR review, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.6-design-diagnostic.md`](boss/briefs/1.6-design-diagnostic.md) | Brief for `worker-1.6a` (stage 1, Phase 2.1) | Starting or debugging that worker |
| [`boss/briefs/1.6-filesystem.md`](boss/briefs/1.6-filesystem.md) | Brief for `worker-1.6b` (stage 3) | Starting or debugging that worker |
| [`boss/briefs/1.6-studio-readback.md`](boss/briefs/1.6-studio-readback.md) | Brief for `worker-1.6c` (stage 4) | Starting or debugging that worker |
| [`boss/briefs/1.6-operations.md`](boss/briefs/1.6-operations.md) | Brief for `worker-1.6d` (stage 5, Phase 6.1) | Starting or debugging that worker |
| `evidence/` | Live output from stages 2 and 6 (created by those stages) | Checking what real Studio did |

## Goal

When this plan is done, one pull request is waiting for Tay's review. It lets an agent change a game's scripts the way it already changes any file, and then know, from BetterStudio rather than from hope, whether Studio has the change:

1. **Proposed decision 0009**, the record for script sync: BetterStudio never pushes script source into Studio itself; the project's sync tool (Rojo or Roblox's built-in Script Sync) does, and BetterStudio reads back. It says how each tool's file-to-script mapping is found, what a file revision is, what `written`, `synced`, `integrated` and `verified` mean for a script, how a write checks for conflicts first, how long it waits for Studio, what Git contributes, the three operations and their MCP family, and what stays refused in `studio.set_properties`.
2. **The filesystem adapter** (`adapters/filesystem/`, new crate `betterstudio-adapter-filesystem`): reads the mapping (a Rojo project file in the repository, or a Script Sync mapping the person declares in `.betterstudio/sync.json`), turns a script file into its Studio path and class and back, computes content revisions, writes files atomically inside the project roots, and reports Git status through read-only `git` commands.
3. **Studio readback** in the Studio adapter: read a script's source through the allowlisted tool Stage 2 proves, compare it with the file under one normalisation rule, and check the script instance is where the mapping says, with the right class and enabled.
4. **Three operations** in `core/src/ops/sync.rs`: `sync.check` (read-only: for each script file, is it written, synced, integrated, or does Studio differ), `sync.write_script` (writes one script file with a conflict check, waits for Studio, reports the change as it gets as far as it gets), and `sync.status` v2 (scripts filled in from what the daemon knows, never calling Studio). The CLI's `sync status` shows scripts, a new `sync map` command declares a Script Sync mapping with the person's permission, and the MCP server gains a `script_change` family.
5. **Proof on a real setup**: an early diagnostic on Rik's Mac (Stage 2) settles the unknowns before the Studio side is built; the full live run (Stage 6) has Claude Code, through the MCP server, edit a fixture script, see it reach Studio through Script Sync, and catch a person's conflicting edit, on macOS and Windows.

1.6 sits on 1.2, 1.3, 1.4 and 1.5 (1.2 and 1.3 Complete; 1.4 and 1.5 merged in PR #15). 1.7 (conflicts and reconnects), 1.8 (evidence, persistence, stable ID mapping) and 1.9 (second client) build on it.

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik and Tay can read one page that says how BetterStudio tracks a script from file to Studio, which tool moves it, and what each state means | AUTONOMOUS (acceptance happens in stage 7) | 2 | none |
| [2](stages/stage2.md) | Rik has seen, on his own Studio, what reading a script back returns and how fast a file change reaches Studio, so the Studio side is built on facts | HUMAN-INTERRUPTED (2.2) | 3 | 1 |
| [3](stages/stage3.md) | Given a game folder, BetterStudio can say which Studio script each script file becomes, what revision the file is at, and what Git thinks of it, and can write a file safely | AUTONOMOUS (Windows and macOS through CI) | 4 | 1 |
| [4](stages/stage4.md) | BetterStudio can read a script's source back from Studio and tell whether it matches the file and is in place, enabled, with the right class | AUTONOMOUS (Windows and macOS through CI) | 3 | 1, 2 |
| [5](stages/stage5.md) | An agent can ask "has Studio got my script change?", write a script with a conflict check, and see script sync in `sync status`, from the CLI and from MCP with the same results | AUTONOMOUS (Windows and macOS through CI) | 4 | 1–4 |
| [6](stages/stage6.md) | Rik (and Tay on Windows) have seen Claude Code edit a fixture script, Studio receive it through Script Sync, and a person's conflicting edit stop a stale write | HUMAN-INTERRUPTED (6.2, 6.3) | 3 | 1–5 |
| [7](stages/stage7.md) | Tay has one reviewed PR for 1.6, the sheet says it's waiting for review, and Rik has the review report | HUMAN-INTERRUPTED (7.4, 7.5) | 5 | 1–6 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0009.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md, decisions 0003–0008
   │
   ├── worker-1.6a → stage 1 and Phase 2.1 (0009 draft and check; the live diagnostic test
   │        and DIAGNOSTIC.md), phases 1.1 → 2.1
   │        boss reviews (checklist items 1–11), at most two fix rounds
   │        boss posts 0009 to Rik in his decision format with the diagnostic steps (Phase 2.2),
   │        keeps going (0009 stays proposed; the diagnostic doesn't block stage 3)
   │        boss pushes and opens the draft PR
   │
   ├── worker-1.6b → stage 3 (filesystem adapter), phases 3.1 → 3.4
   │        boss reviews, pushes; CI proves 3.x on Windows and macOS
   │
   ├── (wait here for Rik's diagnostic output if it hasn't come) boss → Phase 2.3:
   │        records findings, revises 0009 where the facts differ, tells Rik what changed
   │
   ├── worker-1.6c → stage 4 (Studio readback, integration check, fake server), phases 4.1 → 4.3
   │        boss reviews, pushes; CI proves 4.x on Windows and macOS
   │
   ├── worker-1.6d → stage 5 and Phase 6.1 (operations, CLI, MCP family, LIVE.md)
   │        boss reviews, pushes; CI proves 5.x on Windows and macOS
   │
   ├── Boss → stage 6: posts Rik the live checklist; Tay gets the Windows steps (Rik decides);
   │        failures go back to the owning worker, then the person re-runs the failing step
   │
   └── Boss → stage 7: finish the PR, ask the review thread for the deep PR review (standard),
            apply the fix list through the owning worker, sheet, handoff
```

Four workers, each with a small context: the design and the diagnostic harness (worker-1.6a), the new filesystem crate (worker-1.6b), the Studio adapter changes, which wait for the diagnostic (worker-1.6c), and the operations with both front doors and the live checklist (worker-1.6d).

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0009 | [x] | 589867a; template headings diff empty; Status proposed |
| 1.2 | Check the draft against the spec and 0003–0008 | [x] | 32/32 terms found; only 0009 added under docs/decisions/ |
| 2.1 | Live diagnostic test and steps | [x] | 05677dd; `--test live_scripts` 5 passed, 1 ignored; evidence/DIAGNOSTIC.md |
| 2.2 | Rik runs the diagnostic on his Mac | [x] | evidence/diagnostic-macos-2026-12-15/ (3f2cbc3) |
| 2.3 | Record findings and revise 0009 | [x] | stage2.md Notes; 0009 rule 7 (37a58cd), rule 3 (77f5c78) |
| 3.1 | `betterstudio-adapter-filesystem` crate (mechanical) | [x] | 11d7e3b; lock adds only the crate |
| 3.2 | Mappings: Rojo project file and Script Sync `sync.json` | [x] | 5d0b4f2; Linux 27 pass; CI run 49726793678 Win+mac green (windows separators, link refusal) |
| 3.3 | File revisions, safe writes, path checks | [x] | 425dbb7; Linux 13 pass; CI 49726793678 Win+mac green (rename over file, junction, read-only) |
| 3.4 | Git status, read-only | [x] | 0ff9eee; Linux 13 pass; CI 49726793678 Win+mac green (real git, stand-in timeout/cap on mac) |
| 4.1 | Read a script's source back from Studio | [x] | bb785ff; CI 49760773093 green Win+mac |
| 4.2 | Integration check | [x] | f7e4f53; CI 49760773093 green Win+mac |
| 4.3 | Fake server: scripts and a fake sync tool | [x] | 7a87267; CI 49760773093 green Win+mac |
| 5.1 | `sync.check` | [x] | c5b6580; Linux pass (636 total); CI 49766903484 green Win+mac |
| 5.2 | `sync.write_script` | [x] | dd790e8; Linux pass; CI 49766903484 green Win+mac |
| 5.3 | `sync.status` v2, CLI `sync status` and `sync map` | [x] | e869ef6, 9642def; Linux pass; CI 49766903484 green Win+mac |
| 5.4 | MCP `script_change` family, equivalence, docs | [x] | 2379356; Linux pass; CI 49766903484 green Win+mac |
| 6.1 | Live checklist written (`adapters/filesystem/LIVE.md`) | [x] | 02037a8; adapters/filesystem/LIVE.md, Studio-free CLI steps run on Linux, exit codes match |
| 6.2 | Live run on macOS (Rik) | [x] | 2026-12-16 at 7e89b39, evidence/macos-2026-12-16/: A and B PASS; Q2 FAIL fixed 03c56db, live re-run PASS (q2-rerun/: exit 0 integrated, q2c integrated); r0 INCONCLUSIVE (page order, fixed 36068f5) |
| 6.3 | Live run on Windows | [x] | Tay, 2026-12-17 at 66e99e8, Studio 0.750.0.7502041, evidence/windows-2026-12-17/: parts A and B PASS |
| 7.1 | Full local check and push | [x] | CHAIN-OK after review fixes (be34809): 661 passed; preserve_order 49 passed; schemas up to date |
| 7.2 | Open the PR (or finish the draft) | [x] | PR #16, body final, completes 1.6 (Windows run 6.3 not run: Rik's call 2026-12-16 "go ahead, i will get you tays results later") |
| 7.3 | Boss review and deep PR review (standard) | [x] | 06318b7: changes required, all 8 fixed; re-review at cbc0e47: Ready to merge (pr-review_BetterStudio_16_cbc0e47.md); CI green |
| 7.4 | Update the progress sheet | [x] | row 1.6 read back: Agent committed (waiting for review), Rik, PR #16, Dec 16, 2026 |
| 7.5 | Hand off to Tay and close out | [x] | handoff sent to Rik 2026-12-17; merge is Rik's or Tay's; Windows run 6.3 (Tay) followed on 2026-12-17 |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| after 1.2 (non-blocking) | Rik reads the boss's summary of 0009 and says accept, change or reject, including the calls listed under Assumptions | A message in Rik's decision format: what it answers, what it decides, options weighed, costs accepted, calls that are Rik's |
| 2.2 | Rik, on his Mac, opens a `fixture-run-*` copy with Studio's MCP server on, runs the diagnostic test, then turns on Script Sync for one fixture folder and edits a file on disk, following `evidence/DIAGNOSTIC.md`; Rojo only if he chooses to install it | The test's JSON output saved; the time from saving the file to Studio showing the change; what the first sync dialog asked |
| 6.2 | Rik, on his Mac with a fixture copy and Script Sync on: runs the CLI steps in `adapters/filesystem/LIVE.md`, then gives Claude Code the prompts in it | Each step's JSON and exit code match LIVE.md; Claude Code edits `FixtureDoorLogic`, sees it `integrated`, and a write after Rik's own Studio edit is refused as `stale_revision`; evidence under `evidence/macos-<date>/` |
| 6.3 | Whoever has Windows (Tay, unless Rik says otherwise) does the same | Same, under `evidence/windows-<date>/` |
| 7.4 | Rik OKs the sheet change if the boss can't write it | Row 1.6 reads "Agent committed (waiting for review)", Owner Rik, PR link |
| 7.5 | Rik or Tay accepts or rejects decision 0009; Tay reviews and merges | Decision status changed by a person; PR approved by the other person (0004 rule 8) |

## Conventions

- **Where code goes:** a new crate `betterstudio-adapter-filesystem` in `adapters/filesystem/` (§26 gives that folder "ownership, sync and Git integration"; 0004 rule 3 names it). It depends on `betterstudio-protocol` only, never on core or the Studio adapter, and is added to the workspace `members`. It owns: reading mappings, file-to-script naming rules per tool, file revisions, atomic writes, and `git` status. The Studio adapter (`adapters/studio/`) gains script readback and the integration check, using only allowlisted tools (0007 rule 4; `script_read` and `inspect_instance` are already on it). The operations live in `core/src/ops/sync.rs`, which 0008 left for 1.6, and join the two adapters; neither adapter knows the other. The CLI's `sync status` and new `sync map` are in `sdk/cli/src/sync.rs`; the MCP family entry is in `sdk/src/frontdoor/mod.rs` (`mcp_family`).
- **BetterStudio doesn't move scripts into Studio.** The sync tool the person runs (Script Sync inside Studio, or `rojo serve` with its plugin) does. Nothing in this plan writes a script's `Source` through `execute_luau`, and `studio.set_properties` keeps refusing `Source` and `LinkedSource` (0007 rule 7), with its message updated to name `sync.write_script`.
- **The fake Studio server:** tests reach Studio only through the daemon with `BETTERSTUDIO_STUDIO_MCP` pointing at 1.3's fake server (`adapters/studio/tests/support/fake_studio_mcp.rs`, no copy). Stage 4 teaches it to hold script instances with sources and to act as a sync tool: on each `script_read` it reads the mapped file from a folder the test names, honouring scenarios `sync_delay_ms=<n>`, `sync_never` and `studio_edit` (Studio's copy changed by "a person"). Every test daemon uses its own `BETTERSTUDIO_DAEMON_ADDR` and a drop guard, like 1.2's tests.
- **Fixtures for tests:** small game folders under `adapters/filesystem/tests/fixtures/` (a Rojo project with `default.project.json`, a Script Sync folder with a `sync.json`, one with names Script Sync rejects, one whose Rojo file reaches outside the project). The Roblox fixture place (`fixtures/roblox/`) is not changed; live runs use a `fixture-run-*` copy of it.
- **Decision number:** `0009` is reserved for this plan's design record.
- **Branch:** the plan files are on `claude/project-thread-mm5193`. The boss runs on its own cloud session branch, started from that branch, not on `rik/1.6-script-sync` as 0004 rule 7 asks, because a cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.6-script-sync`. There is no plan-only PR: the 1.6 PR carries the plan commit.
- **PR title:** `1.6: Script sync with readback`, with `completes 1.6` only if every phase in stages 1–6 passed, CI and both live runs included; otherwise `progresses 1.6` (Rik may choose to merge with the Windows run pending, as he did for 1.3).
- **Plan files:** workers never edit them. The boss keeps the status board current and commits it in `plan:` commits on the same branch. Live evidence goes under this plan's `evidence/` folder, committed by the boss, scrubbed of Studio ids, user names and home paths.
- **Generated schemas:** every new operation input or output type and any new protocol type is regenerated with `cargo run -p betterstudio-sdk --bin gen-schemas` and committed in its own `mechanical:` commit.
- **New dependencies** (named in the PR with purpose and license; nothing else without asking Rik):
  - `sha2` `0.11` (already in `Cargo.lock` through `rmcp`, so no new crate is downloaded), MIT OR Apache-2.0, default features off: content revisions of script files (`file:sha256:<hex>`). Named as a new direct dependency of `betterstudio-adapter-filesystem`.
  - No Git library: Git status comes from the `git` program the person already has, run with fixed read-only arguments (see Assumptions). No file-watching crate: nothing watches files in 1.6; `sync.check` and `sync.write_script` look when asked.
  - `tokio` (already in the workspace) for the `git` child process with a timeout; `tempfile` (already a dev-dependency) for tests.
- **Out of scope for 1.6:** running or installing Rojo or Script Sync for the person (BetterStudio only reads their mapping and Studio's result); pushing script source into Studio by BetterStudio itself; deleting, renaming or moving scripts as operations (an agent deletes or moves files itself; `sync.check` reports what it sees); a persistent file-to-instance ID mapping across renames and moves (1.8, §23's external mapping); conflict resolution flows, reconnect-then-readback and Git merges (1.7; 1.6 only refuses a stale write); evidence records and `verified` (1.8 and phase 4: 1.6 never marks a change `verified`, see Assumptions); several agents writing at once (1.10); non-script instances, models, attributes and tags (Script Sync ignores them; spec §23 keeps them Studio-authoritative); watching files continuously; Git commits, checkouts or any Git write; a second agent client (1.9); deleting `spikes/stack-0.4/`.

## Assumptions

Stated defaults, not yet settled by a person. Decision 0009 records each one, and Rik or Tay accept or change it. The ones marked **Rik's call** go into the boss's 0009 summary as questions. Stage 2's diagnostic may change the ones marked *(diagnostic)*.

- **Who moves the script (Rik's call):** the project's sync tool, never BetterStudio. Rojo (files to Studio, through `rojo serve` and its Studio plugin) and Script Sync (two-way, built into Studio) both already do it, and spec §23 says to use them. BetterStudio's job is the part neither does: say which state a change has reached, and stop a write that would overwrite something it hasn't seen. Without a sync tool, a script write stays `written` and BetterStudio says the file isn't in Studio. The rejected option: BetterStudio writes `Source` itself through an `execute_luau` template, which would make it a third sync tool fighting the person's own, and add an undo waypoint per write.
- **Which tools 1.6 supports (Rik's call):** both, by reading their mappings. **Rojo:** the repository's `default.project.json` (or the file `sync.json` names), whose `tree` maps folders and files to Studio paths through `$path`; Rojo's naming (`.server.luau` Script, `.client.luau` LocalScript, `.luau` ModuleScript, `init.*` for a script with children; `.lua` the same). **Script Sync:** Studio remembers its mapping inside the place, where BetterStudio can't read it, so the person declares it once in `.betterstudio/sync.json` (`{"tool": "script_sync", "folders": [{"dir": "src/server", "studio_path": "ServerScriptService"}]}`), written by `betterstudio sync map` with their permission; Script Sync's naming (`.server.luau` Script, `.client.luau` Script with client run context, `.local.luau` LocalScript, `.luau` ModuleScript, `.legacy.luau`, `init.*`). **Live proof:** Script Sync (nothing to install); Rojo only if Rik chooses to install it, otherwise Rojo is proven by CI only and the PR says so.
- **Mappings are untrusted input:** a Rojo file comes from the repository. Every path it names is resolved and checked against the project roots with 0006 rule 7's checks; a mapping that reaches outside is refused for that entry with `path_outside_project`, and the rest still works. BetterStudio never runs Rojo or any program a mapping names.
- **File revision:** `file:sha256:<64 hex>` of the file's bytes. Content-addressed, so it is the same after a daemon restart and needs nothing stored (0003 rule 8), and two agents that see the same bytes see the same revision. An absent file has no revision; `sync.write_script` with no `expected_revision` creates only a new file.
- **Comparing file and Studio (diagnostic):** equal after turning CRLF into LF in both and ignoring one trailing newline; nothing else. Stage 2 shows what `script_read` really returns (line numbers? trailing newline? the editor's unsaved text or `Source`?) and 0009 is revised to match.
- **What each state means for a script (Rik's call):**
  - `written`: the file on disk has the new bytes (read back from disk after the rename).
  - `synced`: Studio's source for the mapped script equals the file, read back through `script_read` (or whatever Stage 2 proves), with acknowledgement `readback`.
  - `integrated`: the script is where the mapping says, with the class its file name implies, and, for a `Script` or `LocalScript`, `Enabled` is true (read through `inspect_instance`). A disabled script is `synced` but not `integrated`, and the result says why.
  - `verified`: **never set by 1.6.** It needs a test of that change (§23, 0005 R7, the 1.8 note in the phase file); phase 4 and 1.8 supply it. The rejected option: count the readback as `verified` too, which would make three of the four states mean the same read.
- **Waiting for Studio (Rik's call):** `sync.write_script` writes, then checks Studio every 250 ms for up to `wait_seconds` (default 10, at most 30). If Studio hasn't got the change by then, the result is `partially_applied` with a `timeout` error (`retriable: true`), the change stays `written`, and the message says to run `sync.check` later. The rejected option: `succeeded` with a warning, which an agent could read as done.
- **Conflict check before a write:** `sync.write_script` stops with `stale_revision`, writing nothing, when the file's current revision differs from `expected_revision`, or when Studio's copy of that script differs from the file's current bytes (a person's edit in Studio that hasn't reached the file, which Rojo would overwrite and Script Sync would race). A Studio that can't be reached doesn't stop the write: the change becomes `written`, and the result says Studio wasn't checked. Resolving conflicts is 1.7.
- **Git (Rik's call):** reported, never written. Each file's Git state (`tracked`, `modified`, `untracked`, `ignored`) and the repository's `HEAD` come from `git status --porcelain=v2 -z` and `git rev-parse HEAD`, run as a child process of the daemon with a fixed argument list, the project folder as working directory, `GIT_OPTIONAL_LOCKS=0`, no shell, a 5-second timeout and output size cap. `git` is found on `PATH`, unlike auto-start's own executable, because it is the person's tool; if it's missing or the folder isn't a repository, Git fields are `not_available` and everything else works. The rejected options: a Git library crate (a large new dependency for two read-only questions), or reading `.git` by hand (packs, worktrees and submodules make it wrong).
- **Operations:**
  - `sync.check` v1, `read_only`, duration `seconds`: input `{studio_id?, paths?}` (default: every mapped script file, capped at 500 with a warning); output per file: path, mapped Studio path and class, file revision, Git state, state reached (`written`, `synced`, `integrated`) or `studio_differs` / `missing_in_studio` / `unmapped` / `not_checked` with a reason. Remembers what it saw in daemon memory for `sync.status`. Calls Studio (`script_read`, `inspect_instance`; no `execute_luau`, so no undo waypoint).
  - `sync.write_script` v1, `changes_project` (changes files in the project; never saves the place), duration `seconds`: input `{studio_id?, path, content, wait_seconds?}` plus the envelope's `expected_revision`, `dry_run` and `idempotency_key`; one change, resource `{kind: "file", id: "<path relative to the project>"}`, kind `created` or `modified`, state as far as it got. `revision_before` / `revision_after` are file revisions. A path outside the roots or not mapped to a script is refused (`path_outside_project` or `invalid_request`).
  - `sync.status` v2, `read_only`, `instant`: v1's output plus a filled `scripts` section (tool and mapping found, each script file's last state from `sync.check` or a write in this daemon run, Git state), never calling Studio. v1 is removed, not kept beside v2: its only answer was "not available", and both front doors run the newest version (0008 rule 13).
- **Front doors:** CLI `betterstudio sync status` prints the scripts section; `betterstudio sync map <dir> <studio-path>` writes `.betterstudio/sync.json` after asking (or with `--yes`; `--json` needs `--yes`), like `connect` writes `studio.json`; `sync.check` and `sync.write_script` are reached through `op run` (the second needs `--write`). MCP: a new **`script_change`** family holds `sync.write_script` (added to `mcp_family`, as 0008 rule 13 asks for a changing `sync.*` operation); `sync.check` joins `project` as a read-only `sync.*` operation, automatically.
- **`studio.set_properties` and scripts (Rik's call):** it keeps refusing `Source` and `LinkedSource` for good, with the same `details.reason` (`script_source_until_1_6`, kept so clients that match on it don't break) and a message that names `sync.write_script`. 0009 amends 0007 rule 7's row in place, marked as Rik's amendment format asks.

## Revision log

| Date | Change | Why |
|---|---|---|
| 2026-12-16 | Plan created | Rik asked for a plan for 1.6 and a boss loop to build it |
| 2026-12-16 | 0009 rule 10: git argument list and environment updated to what stage 3 built (`rev-parse --show-prefix --verify --quiet`, `GIT_LITERAL_PATHSPECS`, cleared `GIT_*` overrides, 16 KiB path batches); filter-driver residual risk named | worker-1.6b found `rev-parse HEAD` alone can't map repository-root paths or handle a repository with no commit |
| 2026-12-16 | Rik accepted all seven 0009 defaults and will install Rojo: Stage 6 (LIVE.md, 6.2) adds a live Rojo run beside Script Sync; D8 in the diagnostic becomes worth doing | Rik's calls on 0009 |
| 2026-12-16 | 0009 rule 7 rewritten from the diagnostic: `script_read` replies are line-numbered (strict parser, `unexpected_reply`), no line ranges, no ambiguity detection in `script_read` | D1, D2 |
| 2026-12-16 | 0009 rule 3: services can be synced; Script Sync puts the synced instance's own folder on disk, so `dir` names that folder; `sync map` warns on a name mismatch | D7 |
| 2026-12-16 | Rik chose to accept the git filter-driver residual risk (0009 rule 10, as written) | decision card |
| 2026-12-16 | Rik chose: `sync map` keeps refusing an overlapping or same-target entry with a fix-it message (as built, 0009 rule 13 unchanged) | decision card |
| 2026-12-16 | macOS live run: empty-script `script_read` reply read as empty source (03c56db); 0009 rule 7 gains Q1–Q3 and trailing-newline facts and Script Sync's undo waypoint (70f6a23); LIVE.md fixes (36068f5) | Rik's live run |
| 2026-12-16 | Rik's call: go ahead without the Windows run (6.3); Tay's results follow later | Rik |
| 2026-12-16 | Deep review fixes: lagging second write no longer stale (58e6a84), front doors wait 30 s + wait_seconds for a script write (32ca19a), `sync map` uses the loader's mapping check (b971ca5, b08ffe3), `git status --untracked-files=all` (fe906b5), new tests; 0009 rules 8, 9, 10, 11, 13 follow | PR 16 review |
| 2026-12-17 | Optional test polish from the re-review (394c651..9cef4c7), at Rik's ask; no re-review (Rik) | Rik |
| 2026-12-21 | 6.3 (Windows live run) was BLOCKED from 2026-12-20; PR 24 removes the block, and it waits for Tay | Studio 0.751.0.7511598 requires `datamodel_type` in `inspect_instance` and `script_read`, which BetterStudio didn't send, so script readback from Studio was off ([PR #20](https://github.com/rbrusilovski/BetterStudio/pull/20)). PR 24 sends it |
| 2026-12-22 | Correction: 6.3 (Windows live run) had already passed on 2026-12-17, three days before Studio 0.751 blocked script readback. The 2026-12-21 row above is wrong to say that it waits for Tay | Tay posted the run on [PR 16](https://github.com/rbrusilovski/BetterStudio/pull/16#issuecomment-7829641126) on 2026-12-18, after it had merged, and it wasn't recorded here |
