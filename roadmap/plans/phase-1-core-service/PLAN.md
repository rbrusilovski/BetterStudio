# Plan: Core service (1.2)

- **Owner:** Rik
- **Roadmap IDs:** `1.2` Core service (Pivotal, Studio side)
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md)
- **Spec sections:** §13.1 (bootstrap: resolve project, session, permissions), §13.2 (write configuration only with permission), §13.3 (one set of typed operations behind CLI and MCP; tool descriptions carry cost, duration class, side effects, permissions), §13.6 (scoped project paths, reject traversal, explicit approval for irreversible actions), §23 (each agent gets a session ID, scope and baseline), §26 (`core/` owns the local service, registry, permissions and project identity), §27 directive 001 of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0003](../../../docs/decisions/0003-core-service-stack.md) rule 2 (tokio), rule 7 (one long-running daemon; the record on how clients reach it is written at the start of 1.2), rule 8 (sessions don't survive a restart); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rules 3, 4 and 6; [0005](../../../docs/decisions/0005-operation-envelope.md) rules 2, 5, 10 and 11 (1.2 sets idempotency-key retention and caps frame size; receivers parse with `from_json`)
- **Created:** 2026-12-14
- **How it runs:** a boss Claude Code session runs two worker subagents one after the other, reviews each against the checklist in [`boss/BOSS.md`](boss/BOSS.md), then pushes, opens the PR and hands it to a separate review thread for the deep PR review. Nothing needs Studio, so the whole plan can run in a cloud session; Windows and macOS behaviour is proven by CI on the PR.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0006 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | Project identity and path scoping (library only) | Building or reviewing paths and project files |
| [`stages/stage3.md`](stages/stage3.md) | Operation registry, sessions, permissions and dispatch (in-process) | Building or reviewing dispatch |
| [`stages/stage4.md`](stages/stage4.md) | The daemon process, its channel, a client, and end-to-end tests | Building or reviewing the daemon |
| [`stages/stage5.md`](stages/stage5.md) | PR, boss review, deep PR review, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.2-library.md`](boss/briefs/1.2-library.md) | Brief for `worker-1.2a` (stages 1–3) | Starting or debugging that worker |
| [`boss/briefs/1.2-daemon.md`](boss/briefs/1.2-daemon.md) | Brief for `worker-1.2b` (stage 4) | Starting or debugging that worker |

## Goal

When this plan is done, one pull request is waiting for Tay's review. It gives Phase 1 a running local daemon that 1.3 (Studio adapter), 1.4 (CLI), 1.5 (MCP server), 1.6 (script sync) and 1.8 (evidence store) plug into:

1. **Proposed decision 0006**, the process-model record 0003 rule 7 asks for at the start of 1.2: the channel clients use to reach the daemon, who may connect, one daemon per user, lifecycle, frame size cap, the opening handshake, where project identity lives, the session permission model and how long idempotency keys are kept.
2. **Project identity and path scoping** in `betterstudio-core`: a project has a stable ID stored in the project folder and one or more roots, and every path an operation touches is resolved against those roots, refusing traversal, symlink escapes and Windows path tricks with `path_outside_project` (§13.6).
3. **One operation registry and dispatcher**: every operation is registered once with its name, version, side effects, cost and permissions, and both front doors (1.4, 1.5) will call the same dispatcher (§13.3). The dispatcher parses with `Request::from_json`, checks the session's access and scope, honours `dry_run` and idempotency keys, and validates every result before sending it (0005 rule 11).
4. **A daemon binary and its channel**: `betterstudio-daemon` listens on a per-user Unix socket (macOS, Linux) or named pipe (Windows), accepts only the same user, opens one session per connection, and shuts down cleanly. A small client in `betterstudio-sdk` is what 1.4 and 1.5 build on.

1.2 is "Available" in the sheet and sits on 1.1 (Complete). 1.4 and 1.5 sit on it, and also need 0006 accepted (0003 rule 7).

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik and Tay can read and accept or reject one page that says how agents reach the daemon, who may connect and where project identity lives | AUTONOMOUS (acceptance happens in stage 5) | 2 | none |
| [2](stages/stage2.md) | Code can open a project by folder, get its stable ID, and turn any path into a checked path inside the project, or a `path_outside_project` error, on all three OSes | AUTONOMOUS (Windows and macOS through CI) | 3 | 1 |
| [3](stages/stage3.md) | A request envelope handed to the core gets the right result envelope: right operation, right permission check, dry run and idempotent retry honoured | AUTONOMOUS | 3 | 1, 2 |
| [4](stages/stage4.md) | Two clients can connect to a running daemon at once, each gets its own session, and a stranger, an oversized frame or a second daemon is turned away | AUTONOMOUS (Windows and macOS through CI) | 4 | 1–3 |
| [5](stages/stage5.md) | Tay has one reviewed PR for 1.2, the sheet says it's waiting for review, and Rik has the review report | HUMAN-INTERRUPTED (5.4, 5.5) | 5 | 1–4 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0006.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md, decisions 0003–0005
   │
   ├── worker-1.2a → stages 1–3 (design, project + paths, dispatch), phases 1.1 → 3.3
   │        boss reviews (checklist items 1–11), at most two fix rounds
   │        boss posts 0006 to Rik in his decision format, keeps going (0006 stays proposed)
   │        boss pushes and opens the draft PR, so CI proves 2.3's Windows and macOS cases
   │
   ├── worker-1.2b → stage 4 (handshake types, channel, lifecycle, end-to-end), phases 4.1 → 4.4
   │        boss reviews, at most two fix rounds, pushes; CI proves 4.2–4.4 on Windows and macOS
   │
   └── Boss → stage 5: finish the PR, ask the review thread for the deep PR review (standard),
            apply the fix list through the worker, sheet, handoff
```

Two workers, one after the other: stage 4 builds on everything before it, and a fresh worker for the daemon keeps each worker's context small. Stages 2 and 3 touch the same crate, so they stay with one worker.

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0006 | [x] | Boss re-check 2026-12-14: 0006 Status proposed, 11 rules, template headings, five options, revisit list (commit 790d126). |
| 1.2 | Check the draft against the spec, 0003 rule 7 and 0005 rule 10 | [x] | Boss re-check: 22/22 terms found; Questions table present; no diff to spec, ROADMAP, phases or 0000-0005 vs main 44491aa. |
| 2.1 | Core crate dependencies (mechanical) | [x] | df3cd35 mechanical (Cargo.toml, core/Cargo.toml, Cargo.lock only). New lock names: uuid, tempfile and their trees (futures-* via uuid's wasm getrandom/js-sys, rustix/errno/linux-raw-sys/fastrand, windows-sys via tempfile). tokio and windows-sys added by worker-1.2b. |
| 2.2 | Project identity file | [x] | cargo test -p betterstudio-core --locked project:: → 14 passed, 0 failed. Schema in mechanical ebe0ba4; sdk drift test passes. |
| 2.3 | Path scoping | [x] | Linux: paths:: → 21 passed. CI run 49247194059 at 36d1a9a: windows-latest job 151507953552 shows all 17 paths::windows:: tests ok plus the 4 shared symlink tests ok; macos-latest job 151507953820 shows all 3 paths::macos:: tests ok. Both jobs success. |
| 3.1 | Operation registry | [x] | registry:: → 6 passed. Schema in mechanical 371974a. |
| 3.2 | Sessions and permission checks | [x] | session:: → 5 passed; permissions:: → 11 passed (run as two filters; cargo takes one). |
| 3.3 | Dispatcher: dry run, idempotency, result validation | [x] | dispatch:: → 22 passed. Boss full chain: fmt OK, clippy -D warnings clean, workspace 166 passed 0 failed, sdk preserve_order 22 passed. |
| 4.1 | Handshake and frame types, schemas | [x] | a35f63c + mechanical 9cecec3. protocol channel:: → 13 passed; gen-schemas reports 6 up to date; sdk drift test passes with and without preserve_order (27 passed). |
| 4.2 | Channel: socket and named pipe, same-user only, frame cap | [x] | Linux: channel:: 17 passed. CI run 49286809116 at a34a0ab: windows-latest job 151643529550 ok on all 5 channel::windows::tests (DACL, first-instance, SID) and 29 channel tests total; macos-latest job 151643529071 ok on 30 channel tests (unix + shared). unsafe only in channel/windows.rs with SAFETY on each block; no TCP. |
| 4.3 | Daemon binary and lifecycle | [x] | Linux 8 lifecycle_ passed. CI run 49286809116: macOS all 8 lifecycle_ ok; Windows the 5 named-pipe lifecycle_ tests ok (stale socket, SIGTERM and unsafe-folder cases are Unix-only). Every daemon is killed by a drop guard; no CI hang. |
| 4.4 | End-to-end: two clients, one daemon | [x] | Linux 7 e2e_ passed; CI run 49286809116: all 7 e2e_ ok on Windows and macOS. Test step time: macOS 13 s, Windows 68 s (limit 15 min). |
| 5.1 | Full local check and push | [x] | fmt OK, clippy clean (also msvc and darwin check-only), workspace 216 passed, preserve_order 27 passed; pushed a34a0ab. |
| 5.2 | Open the PR | [x] | PR #13 titled 1.2: Core service, base main; every template section filled with Where to look, 0006 and branch notes; Roadmap IDs bot lists 1.2; rust (windows-latest) and rust (macos-latest) success at a34a0ab (run 49286809116). |
| 5.3 | Boss review and deep PR review (standard) | [x] | Deep review at c36d470: changes required, 12 should-fix (/mnt/project-files/pr-reviews/pr-review_BetterStudio_13_c36d470.md). Fixes 2-6, 8-12 and the Unix part of 1 made (1280afa..4cbebeb); boss re-check 248 passed 0 failed, daemon tests 10/10 at 16 threads; CI run 49295100639 green on Windows and macOS. Fix 7 and the Windows part of fix 1 waited on Rik, who approved windows-sys in the sdk. Re-review at b07fe71: merge after small fixes. Final review at e0d8387: ready to merge |
| 5.4 | Update the progress sheet | [x] | Sheet Checklist row 1.2: Status Agent committed (waiting for review), Owner Rik, PR #13, Notes Made by: Rik. |
| 5.5 | Hand off to Tay and close out | [x] | 0006 accepted by Rik, 2026-12-14. Rik merged [PR #13](https://github.com/rbrusilovski/BetterStudio/pull/13) on 2026-12-14 (f0281a1) |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| after 1.2 (non-blocking) | Rik reads the boss's summary of 0006 and says accept, change or reject. Work continues on the proposed design meanwhile | A message in Rik's decision format: what it answers, what it decides, options weighed, costs accepted, calls that are Rik's |
| 5.4 | Rik OKs the sheet change if the boss can't write it | Row 1.2 reads "Agent committed (waiting for review)", Owner Rik, PR link |
| 5.5 | Rik or Tay accepts or rejects decision 0006; Tay reviews and merges | Decision status changed by a person; PR approved by the other person (0004 rule 8) |

## Conventions

- **Where code goes:** the daemon's logic is in `betterstudio-core` (`core/`): project identity, path scoping, sessions, permissions, the operation registry and dispatcher, and the server side of the channel. Its binary is `core/src/bin/betterstudio-daemon.rs`. Types that cross the channel (handshake frames, the project file's shape, operation descriptors) go in `betterstudio-protocol` (`sdk/protocol/`) and the schema registry, so a client in another language can read them (0003 rule 7). The client side of the channel goes in `betterstudio-sdk` as `betterstudio_sdk::client`, which does not depend on `core` (clients reach the daemon only through the channel). End-to-end tests live in `core/tests/` with `betterstudio-sdk` as a dev-dependency (no cycle: `sdk` never depends on `core`).
- **Decision number:** `0006` is reserved for this plan's design record.
- **Branch:** the boss runs on its own cloud session branch, started from this plan's branch (`claude/project-thread-8und7z`, which carries the plan files), not on `rik/1.2-core-service` as 0004 rule 7 asks, because a cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.2-core-service`.
- **PR title:** `1.2: Core service`, with `completes 1.2` in the description only if every phase in stages 1–4 passed, CI included.
- **Plan files:** workers never edit them. The boss keeps the status board current and commits it in `plan:` commits on the same branch, so the PR carries the plan and its evidence.
- **New dependencies** (named in the PR with purpose and license; nothing else without asking Rik):
  - `tokio` (MIT): async runtime, sockets and named pipes, signals (0003 rule 2). Features only as needed: `rt-multi-thread`, `macros`, `net`, `io-util`, `sync`, `time`, `signal`.
  - `uuid` (MIT OR Apache-2.0), feature `v4`: project and session IDs.
  - `windows-sys` (MIT OR Apache-2.0), Windows-only target dependency, which tokio pulls in on Windows anyway (use the version tokio resolves to): the named pipe's security descriptor and the current user's SID. Features only as needed.
  - `tempfile` (MIT OR Apache-2.0), dev-dependency: throwaway project folders and socket directories in tests.
  - `jsonschema` stays a dev-dependency. Operation inputs are checked by deserializing into each operation's typed input with unknown fields refused, not by a runtime schema validator.
- **Out of scope for 1.2:** anything that talks to Studio (1.3); CLI commands and exit codes (1.4); the MCP server and tool families (1.5); file sync and Git (1.6); revision formats and the conflict check (1.7, 1.8); evidence records and the SQLite binding (1.8); a localhost HTTP endpoint (F.2: 0006 must leave room for it, not build it); serialising writes from several agents (1.10); auto-starting the daemon from the CLI (0006 says who starts it; 1.4 builds it); deleting spikes (1.2 replaces none).

## Assumptions

Stated defaults, not yet settled by a person. Decision 0006 records each one and Rik or Tay accept or change it.

- **One daemon per user**, serving every project that user opens; a session names its project in the handshake. A daemon per project would multiply Studio connections, and 0003 rule 7 gives the daemon the single long-lived connection to Studio's server.
- **Channel:** a Unix domain socket on macOS and Linux, a named pipe on Windows, carrying newline-delimited JSON frames whose shapes are generated schemas. Not MCP over streamable HTTP: that would make every client an MCP client and open a TCP port on localhost, which any local process (or a web page through DNS rebinding) can reach. A localhost HTTP endpoint for a Studio plugin (F.2) can be added later as a second listener in front of the same dispatcher.
- **Who may connect:** only processes running as the same OS user. Unix: socket inside a directory only the user can open (mode 0700), plus a peer-credential check of the connecting UID. Windows: a security descriptor granting the pipe only to the current user's SID, with remote clients rejected.
- **Frame cap:** 16 MiB per frame by default, set in 0006 (0005 rule 10). An oversized frame gets an `invalid_request` result (where a request can still be identified) and the connection is closed.
- **Project identity** lives in the project folder, in `.betterstudio/project.json` (ID, format version, extra roots), so it moves with the project and Git can carry it. Creating that file is a write to the user's project, so it happens only through an explicit `init` call (1.4's `connect` asks the person first, §13.2). Where evidence and other project data live is still 1.8's call (0003 rule 8); 0006 only places the identity file.
- **Sessions** are one per connection, end when the connection closes and never survive a restart (0003 rule 8). Each session has an access level, `read_only` or `read_write`, asked for in the handshake and capped by the project file; anything needing a person's approval (upload, publish, irreversible change) is refused with `approval_required` in 1.2, since no approval flow exists yet.
- **Idempotency keys** are kept in memory, per project, for the daemon's lifetime, capped by count (oldest dropped first). A repeat with the same key and the same request gets the first result; the same key with a different request gets `invalid_request`. Not persisted: 0003 rule 8 doesn't list them among what must survive a restart, and no operation in 1.2 needs it.

## Revision log

| Date | Change | Reason |
|---|---|---|
| 2026-12-14 | Plan created | Rik asked for a plan and boss loop for 1.2, with a deep PR review at standard level once the PR is done |
| 2026-12-14 | Rik chose: refuse project roots that contain the home folder (0006 rule 6); add `windows-sys` (Windows-only) to `betterstudio-sdk` for the default pipe address and the pipe server SID check. `unsafe` now also in `sdk/src/windows.rs` | Deep PR review fixes 1 and 7 and re-review question |
| 2026-12-14 | Rik accepted decision 0006 after the final review (ready to merge at e0d8387) | Rik's request in the project thread |
