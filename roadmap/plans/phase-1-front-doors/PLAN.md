# Plan: CLI and MCP server, the front doors (1.4 + 1.5)

- **Owner:** Rik
- **Roadmap IDs:** `1.4` CLI (Pivotal, Shared) and `1.5` MCP server (Pivotal, Shared), built together as the sheet's "Front doors" group
- **Phase file:** [`roadmap/phases/phase-1-core-service.md`](../../phases/phase-1-core-service.md)
- **Spec sections:** §13.1 (bootstrap resolves project, session, Studio build, connection status and permissions; never assume the focused Studio window is the target), §13.2 (onboarding order: choose project and Studio, read-only smoke test, write configuration only with permission, non-destructive probe that shows ready, unavailable and needs-approval; register the MCP server through each client's documented configuration; CLI with machine-readable results for any other agent), §13.3 (JSON output mode, explicit project and session selection, stable exit codes, read-only commands distinguishable from changes, no implicit publish or purchase; small discoverable MCP families whose descriptions give cost, duration class, side effects, permissions and whether an editor is needed; CLI and MCP on the same typed operations with equivalent results), §13.6 (keep reads working when a dependency is unavailable; separate approval for irreversible actions), §23 (session ID, scope and baseline per agent), §26 (`sdk/`: CLI, MCP, client integration, schemas) of [the spec](../../../BetterStudio_AI_Capability_Platform.md)
- **Decisions that bind this work:** [0003](../../../docs/decisions/0003-core-service-stack.md) rules 2, 3, 5 and 7 (tokio; `rmcp` pinned `=3.13.0`, `server` side for BetterStudio's own MCP server; schemas from Rust types; the CLI and the MCP server are clients of the one daemon, never their own core); [0004](../../../docs/decisions/0004-repo-layout-and-conventions.md) rules 3, 4 and 6 (a crate may split inside its §26 folder without a record; generated schemas; CI); [0005](../../../docs/decisions/0005-operation-envelope.md) (error codes, statuses, R1–R12; no new error code); [0006](../../../docs/decisions/0006-core-daemon-and-channel.md) rules 4–10 (`hello` and `control_hello`, `doctor` never starts the daemon, `connect` may, `init` only with the person's permission, `daemon stop` over a control connection that MCP never opens, both front doors list and call operations only through the registry); [0007](../../../docs/decisions/0007-studio-adapter.md) rules 6 and 12 (every `studio.*` operation but the probe names its `studio_id`; `connect` asks the person which Studio)
- **Created:** 2026-12-16
- **How it runs:** a boss Claude Code session runs three worker subagents one after the other, reviews each against the checklist in [`boss/BOSS.md`](boss/BOSS.md), pushes, opens the PR, hands Rik the live checklist for Stage 6, and then hands the PR to a separate review thread for the deep PR review. Stages 1–5 need no Studio and run in a cloud session against the 1.3 fake Studio MCP server; Windows and macOS behaviour is proven by CI on the PR. Stage 6 needs a real Studio and a real MCP client (Claude Code) on Rik's Mac, and on Windows.

## How to read this plan

| File | What's in it | Read it when |
|---|---|---|
| `PLAN.md` (this file) | Goal, stages, status board, checkpoints, conventions | Always first |
| [`stages/stage1.md`](stages/stage1.md) | The design, written as proposed decision 0008 | Building or reviewing the design |
| [`stages/stage2.md`](stages/stage2.md) | Daemon-side additions: the daemon entry point in the core library, `daemon.operations`, `sync.status` | Building or reviewing the core changes |
| [`stages/stage3.md`](stages/stage3.md) | The `betterstudio` binary, the shared front-door layer, exit codes, `op` and `daemon` commands, auto-start | Building or reviewing the CLI's base |
| [`stages/stage4.md`](stages/stage4.md) | `doctor`, `connect`, `sync status` | Building or reviewing 1.4's named commands |
| [`stages/stage5.md`](stages/stage5.md) | `betterstudio mcp`: stdio MCP server, tool families, equivalence with the CLI, client registration docs | Building or reviewing 1.5 |
| [`stages/stage6.md`](stages/stage6.md) | Live runs: the CLI and Claude Code through the MCP server on a real Studio, macOS and Windows | Preparing or running the live checks |
| [`stages/stage7.md`](stages/stage7.md) | PR, boss review, deep PR review, sheet, handoff | Closing the plan out |
| [`boss/BOSS.md`](boss/BOSS.md) | How the boss runs the loop, the review checklist, the worker rules | Running the boss or judging the PR |
| [`boss/briefs/1.4-design-core.md`](boss/briefs/1.4-design-core.md) | Brief for `worker-1.4a` (stages 1–2) | Starting or debugging that worker |
| [`boss/briefs/1.4-cli.md`](boss/briefs/1.4-cli.md) | Brief for `worker-1.4b` (stages 3–4) | Starting or debugging that worker |
| [`boss/briefs/1.5-mcp.md`](boss/briefs/1.5-mcp.md) | Brief for `worker-1.5` (stage 5 and Phase 6.1) | Starting or debugging that worker |
| `evidence/` | Live-run output from Stage 6 (created by that stage) | Checking what the real client and Studio did |

## Goal

When this plan is done, one pull request is waiting for Tay's review. It gives a person and any coding agent the two ways in to BetterStudio that 1.6–1.9 and every later phase build on, both clients of the 1.2 daemon and both calling only its registry:

1. **Proposed decision 0008**, the record for the front doors: where the code lives (a new `betterstudio-cli` crate in `sdk/cli/`, one `betterstudio` binary), the command set and which commands only read, JSON output, the stable exit code table, how and when the daemon is started, how `connect` initialises a project with the person's permission and remembers the chosen Studio, what `sync status` reports before 1.6 exists, the MCP transport and session, the tool families and what their descriptions carry, how CLI and MCP results stay equivalent, and the two new core operations. It amends 0007 rule 6's "remembers the choice in the session" (a CLI session lasts one command), so Rik must OK that part.
2. **Two new daemon operations** (core): `daemon.operations` lists every registered operation with its descriptor and generated input and output schemas, so both front doors build their lists from the daemon (0006 rule 9); `sync.status` reports what the daemon knows about a project's sync today: the Studio instances the adapter tracks, their revisions and baselines, and script sync as `not_available` until 1.6.
3. **The `betterstudio` CLI (1.4):** `doctor`, `connect`, `sync status`, `daemon run|start|stop|status`, and `op list|describe|run` for every registered operation, each with `--json`, explicit `--project` (default: the current folder), stable exit codes, and read-only commands kept apart from changing ones.
4. **The MCP server (1.5):** `betterstudio mcp`, an `rmcp` stdio server that a client such as Claude Code starts, which opens one daemon session for its project and exposes a few tool families built from `daemon.operations`, with cost, duration class, side effects, permissions and editor need in every description, and results equal to the CLI's `--json` output.
5. **Proof on a real setup** (Stage 6): Rik runs `doctor`, `connect` and `sync status` against a real Studio with a fixture copy open, then registers `betterstudio mcp` in Claude Code and has it probe, read and change a fixture instance; the same on Windows.

1.4 and 1.5 sit on 1.2 and 1.3 (both Complete). 1.6 (script sync), 1.7 (conflicts), 1.8 (evidence) and 1.9 (second agent client) build on these front doors.

## Stages

| # | End-user goal | Testing layer | Phases | Depends on |
|---|---|---|---|---|
| [1](stages/stage1.md) | Rik and Tay can read and accept or reject one page that says what the CLI and the MCP server do, which commands change things, what each exit code means and how CLI and MCP results stay the same | AUTONOMOUS (acceptance happens in stage 7) | 2 | none |
| [2](stages/stage2.md) | Any client of the daemon can ask it for every operation with its schemas, and for a project's sync state, and the daemon can be started from a library call | AUTONOMOUS (Windows and macOS through CI) | 3 | 1 |
| [3](stages/stage3.md) | A person can run `betterstudio op run <name>` and `betterstudio daemon start|stop|status`, get one JSON result and a stable exit code, and never change anything without saying so | AUTONOMOUS (Windows and macOS through CI) | 4 | 1, 2 |
| [4](stages/stage4.md) | A person can run `betterstudio doctor`, `betterstudio connect` and `betterstudio sync status` on a game folder and see what's ready, set the project up with permission, and choose a Studio | AUTONOMOUS (Windows and macOS through CI) | 3 | 1–3 |
| [5](stages/stage5.md) | An MCP client can start `betterstudio mcp`, list a few tool families, and run the same operations with the same results as the CLI | AUTONOMOUS (Windows and macOS through CI) | 4 | 1–4 |
| [6](stages/stage6.md) | Rik (and whoever has Windows) has seen the CLI and Claude Code, through the MCP server, probe, read and change a real Studio's fixture copy, with the evidence saved | HUMAN-INTERRUPTED (6.2, 6.3) | 3 | 1–5 |
| [7](stages/stage7.md) | Tay has one reviewed PR for 1.4 and 1.5, the sheet says it's waiting for review, and Rik has the review report | HUMAN-INTERRUPTED (7.4, 7.5) | 5 | 1–6 |

**First phase to run:** Phase 1.1 in [`stages/stage1.md`](stages/stage1.md), drafting decision 0008.

## Execution order

```text
Boss reads PLAN.md, BOSS.md, AGENTS.md, decisions 0003–0007
   │
   ├── worker-1.4a → stages 1–2 (design 0008, core: daemon entry in the library,
   │        daemon.operations, sync.status), phases 1.1 → 2.3
   │        boss reviews (checklist items 1–11), at most two fix rounds
   │        boss posts 0008 to Rik in his decision format, keeps going (0008 stays proposed)
   │        boss pushes and opens the draft PR, so CI proves stage 2 on Windows and macOS
   │
   ├── worker-1.4b → stages 3–4 (the betterstudio binary, front-door layer, exit codes,
   │        op and daemon commands, auto-start, doctor, connect, sync status), phases 3.1 → 4.3
   │        boss reviews, at most two fix rounds, pushes; CI proves 3.x and 4.x on Windows and macOS
   │
   ├── worker-1.5 → stage 5 and Phase 6.1 (MCP server, families, equivalence, docs, LIVE.md)
   │        boss reviews, at most two fix rounds, pushes; CI proves 5.x on Windows and macOS
   │
   ├── Boss → stage 6: posts Rik the live checklist for his Mac and asks who runs Windows;
   │        waits; reads the evidence; live failures go back to the owning worker,
   │        then the person re-runs the failing step
   │
   └── Boss → stage 7: finish the PR, ask the review thread for the deep PR review (standard),
            apply the fix list through the owning worker, sheet, handoff
```

Three workers: the design and the daemon-side operations are one small body of work in `core/` (worker-1.4a); the CLI is the biggest new code and sets the shared front-door layer the MCP server reuses (worker-1.4b); the MCP server builds on that layer and owns the live checklist (worker-1.5). A fresh worker per step keeps each worker's context small.

## Status board

The boss updates this table and the matching phase in `stages/stage#.md` in the same edit, with evidence. Status tokens: `[ ]` not started · `[~]` in progress · `[x]` done · `[!]` blocked.

| Phase | Title | Status | Evidence |
|---|---|---|---|
| 1.1 | Draft decision 0008 | [x] | docs/decisions/0008 at 9033013; status proposed, 15 rules, template headings match |
| 1.2 | Check the draft against the spec and 0003–0007 | [x] | 26/26 terms found (worker-1.4a report); no accepted record changed |
| 2.1 | Daemon entry point in the core library (mechanical move) | [x] | 293a02d mechanical move; `--test daemon` 20 passed before and after |
| 2.2 | `daemon.operations` | [x] | eb74336; Linux PASS; CI run 49687252974 (5b7e371) Windows + macOS PASS |
| 2.3 | `sync.status` | [x] | 4b3497b, 5dbbcf4; Linux PASS; CI run 49687252974 (5b7e371) Windows + macOS PASS |
| 3.1 | `betterstudio-cli` crate and `clap` (mechanical) | [x] | f98604b mechanical scaffold + clap 4.6.10; `betterstudio --help` exit 0 |
| 3.2 | Shared front-door layer and exit codes | [x] | d911b8f; Linux PASS (`frontdoor` 11 passed); CI run 49691292221 (7ce36dd) Windows + macOS PASS |
| 3.3 | `op list`, `op describe`, `op run` | [x] | adc2d97; Linux PASS (`op_` 14 passed); CI run 49691292221 (7ce36dd) Windows + macOS PASS |
| 3.4 | `daemon run|start|stop|status` and auto-start | [x] | adc2d97; Linux PASS (`daemon_` 6 passed); CI run 49691292221 (7ce36dd) Windows + macOS PASS |
| 4.1 | `doctor` | [x] | d47d166; Linux PASS (`doctor_` 6 passed); CI run 49691292221 (7ce36dd) Windows + macOS PASS |
| 4.2 | `connect` | [x] | e0ed0d4; Linux PASS (`connect_` 9 passed); CI run 49691292221 (7ce36dd) Windows + macOS PASS |
| 4.3 | `sync status` | [x] | 65f2a68; Linux PASS (`sync_status_` 4, onboarding_end_to_end 1); CI run 49691292221 (7ce36dd) Windows + macOS PASS |
| 5.1 | `rmcp` server features (mechanical) | [x] | 3c279a6 mechanical; rmcp =3.13.0 + server, transport-io; only new crate pastey (rmcp tree) |
| 5.2 | `betterstudio mcp`: stdio server and session | [x] | 511913e, 9af747a; Linux PASS (`mcp_session` 6+1); CI run 49694077598 (035ea79) Windows + macOS PASS |
| 5.3 | Tool families and descriptions | [x] | 511913e; Linux PASS (`mcp_tools` 7+2); CI run 49694077598 (035ea79) Windows + macOS PASS |
| 5.4 | CLI and MCP equivalence, client registration docs | [x] | eda9904; Linux PASS (`equivalence` 2); CI run 49694077598 (035ea79) Windows + macOS PASS |
| 6.1 | Live checklist written (`sdk/cli/LIVE.md`) | [x] | sdk/cli/LIVE.md at 6439222; boss reviewed |
| 6.2 | Live run on macOS (Rik) | [x] | evidence/macos-2026-12-15/RESULTS.md; Rik, macOS 27.2.1 arm64, Studio 0.750.0.7502041, at 035ea79: all steps PASS |
| 6.3 | Live run on Windows | [x] | evidence/windows-2026-12-16/RESULTS.md; Tay, Windows 10 19045, Studio 0.750.0.7502041, at 1b3caf2: all steps PASS. That run predates LIVE.md step 8; its question was answered on 2026-12-20 (Revision log) |
| 7.1 | Full local check and push | [x] | CHAIN-OK at ea4eb1a (Linux); pushed |
| 7.2 | Open the PR | [x] | PR 15, title and base main; bot lists completes 1.4, 1.5; CI green at 3e83b02 (Windows, macOS, fixtures) |
| 7.3 | Boss review and deep PR review (standard) | [x] | Checklist 12/12 PASS at 3e83b02. Deep review (standard) at ddffb8a: changes required. Re-review at 1635950: merge after small fixes, done at f6fc509 |
| 7.4 | Update the progress sheet | [x] | Rows 1.4, 1.5: Agent committed (waiting for review), Owner Rik, PR 15, Dec 16, 2026; read back |
| 7.5 | Hand off to Tay and close out | [x] | 0008 accepted by Rik, 2026-12-16. Rik merged [PR #15](https://github.com/rbrusilovski/BetterStudio/pull/15) on 2026-12-16 (e55fe19) |

## Human checkpoints

| Phase | What a person does | What they should see |
|---|---|---|
| after 1.2 (non-blocking) | Rik reads the boss's summary of 0008 and says accept, change or reject, including the 0007 rule 6 amendment and the calls listed under Assumptions. Work continues on the proposed design meanwhile | A message in Rik's decision format: what it answers, what it decides, options weighed, costs accepted, calls that are Rik's |
| 6.2 | Rik, on his Mac with a fixture copy open in Studio and its MCP server on: runs the CLI steps in `sdk/cli/LIVE.md`, then registers `betterstudio mcp` in Claude Code and gives it the three prompts in LIVE.md | Each CLI step's JSON and exit code match LIVE.md; Claude Code lists the BetterStudio tools, probes, reads and changes `Workspace.FixtureLab.RoundTrip` and reads back the change; evidence under `evidence/macos-<date>/` |
| 6.3 | Whoever has Windows (Tay, or Rik on a Windows machine) does the same on Windows | Same, under `evidence/windows-<date>/` |
| 7.4 | Rik OKs the sheet change if the boss can't write it | Rows 1.4 and 1.5 read "Agent committed (waiting for review)", Owner Rik, PR link |
| 7.5 | Rik or Tay accepts or rejects decision 0008; Tay reviews and merges | Decision status changed by a person; PR approved by the other person (0004 rule 8) |

## Conventions

- **Where code goes:** a new crate `betterstudio-cli` in `sdk/cli/` (0004 rule 3 lets a crate split inside its §26 folder with no new record), holding the `betterstudio` binary with modules for the CLI commands and the MCP server (`betterstudio mcp`). It depends on `betterstudio-sdk` (the daemon client), `betterstudio-protocol` and `betterstudio-core` (only for `Project::init` and the daemon entry point; the sdk can't depend on core, because core depends on the sdk on Windows). Code both front doors use, which a later client (1.9) could reuse without core, goes in `betterstudio-sdk` as a `frontdoor` module: turning an invocation into a request envelope, filling the remembered `studio_id`, opening the session, and the exit-code map. Logic that needs the daemon's state (registry listing, sync state) is a core operation, never computed in a front door.
- **One binary:** `betterstudio daemon run` runs the daemon from the same executable, through a core library function that `betterstudio-daemon run` also calls (moving `serve()` from the daemon binary into `core/src/daemon.rs` is a `mechanical:` move), so auto-start spawns the CLI's own executable (`std::env::current_exe()`) and never searches `PATH`. `betterstudio-daemon` stays, unchanged in behaviour and exit codes (0006 rule 5).
- **Auto-start:** only `connect`, `daemon start` and (if 0008 keeps it, see Assumptions) `betterstudio mcp` start the daemon; `doctor`, `sync status`, `op` and `daemon status` never do and report the daemon as not running (0006 rule 5). Starting means spawning `betterstudio daemon run` detached from the terminal, with stdin and stdout closed and stderr to a log file in a per-user folder (no secrets, no full home paths in its lines), then polling the address for up to 10 seconds. A second starter racing the first gets exit 3 from its daemon and connects to the winner.
- **The fake Studio server:** CLI and MCP tests reach Studio only through the daemon with `BETTERSTUDIO_STUDIO_MCP` pointing at 1.3's fake server (built from `adapters/studio/tests/support/fake_studio_mcp.rs`, no copy; `sdk/cli/Cargo.toml` gets a test-only `[[bin]]` like `core`'s, behind a `test-support` feature). Every test daemon uses its own `BETTERSTUDIO_DAEMON_ADDR` and a drop guard that stops it, like 1.2's tests.
- **Decision number:** `0008` is reserved for this plan's design record.
- **Branch:** the boss runs on its own cloud session branch, started from this plan's branch (`claude/project-thread-mh7tfx`, which carries the plan files), not on `rik/1.4-1.5-front-doors` as 0004 rule 7 asks, because a cloud session may push only to its own branch. The PR says so. A run on Rik's Mac uses `rik/1.4-1.5-front-doors`.
- **PR title:** `1.4, 1.5: CLI and MCP server`, with `completes 1.4, 1.5` in the description only if every phase in stages 1–6 passed, CI and both live runs included; otherwise `progresses 1.4, 1.5` (Rik may choose to merge with the Windows run pending, as he did for 1.3).
- **Plan files:** workers never edit them. The boss keeps the status board current and commits it in `plan:` commits on the same branch, so the PR carries the plan and its evidence. Stage 6's evidence files go under this plan's `evidence/` folder, committed by the boss.
- **Generated schemas:** any new type in the schema registry (for example `daemon.operations`' output or `sync.status`' output, if a client must read them beyond the operation schemas) is regenerated with `cargo run -p betterstudio-sdk --bin gen-schemas` and committed in its own `mechanical:` commit.
- **New dependencies** (named in the PR with purpose and license; nothing else without asking Rik):
  - `clap` `4` (latest 4.x when built; 4.6.10 today), MIT OR Apache-2.0, features `derive` and the defaults it needs: argument parsing, help text and usage errors for `betterstudio`. Alternative if Rik says no: hand-parsed arguments like `betterstudio-daemon`'s, which 0008 lists as the rejected option.
  - `rmcp` `=3.13.0` (already in the workspace, Apache-2.0), new features for `betterstudio-cli` only: `server` and `transport-io` (stdio) for the MCP server; tests add `client` and `transport-child-process` (already used by the adapter) to drive `betterstudio mcp` as a real MCP client would. No `macros`: tools are built at run time from `daemon.operations`, so the handler implements `list_tools` and `call_tool` by hand. No rmcp upgrade (0003 rule 3).
  - `tokio` (already in the workspace), new features for the CLI only as needed: `rt-multi-thread`, `macros`, `io-std`, `process`, `time`.
  - `tempfile` (already a workspace dev-dependency) for tests.
- **Out of scope for 1.4 and 1.5:** script sync, Rojo, Script Sync and Git, so `sync status` reports scripts as `not_available` (1.6); reconnect-then-readback flows and conflict handling beyond what the operations already report (1.7); `evidence inspect` and evidence records (1.8); setting up and proving a second agent client such as Codex (1.9; 1.5 documents Claude Code's registration only, and its tests use rmcp's client); a write queue for several agents (1.10); `skills`, `knowledge`, `context`, `tool`, `port`, `test` and `directive` commands and their MCP families (phases 2–6); an approval flow for `external` and `irreversible` operations (they stay refused, 0006 rule 8); MCP over streamable HTTP and any TCP listener; an installer, PATH setup or signed binaries (packaging; 1.5 documents `cargo install --path sdk/cli --locked`); new `studio.*` operations or any change to the adapter beyond the read-only accessor `sync.status` needs; deleting `spikes/stack-0.4/`.

## Assumptions

Stated defaults, not yet settled by a person. Decision 0008 records each one and Rik or Tay accept or change it. The ones marked **Rik's call** go into the boss's 0008 summary as questions.

- **Commands in 1.4:** `doctor`, `connect`, `sync status` (the roadmap's three), plus `daemon run|start|stop|status` (0006 rule 4 names `daemon stop` as 1.4's) and `op list|describe|run` (§13.3's `tool describe` / `tool run` pattern applied to operations), so every registered operation is reachable from the CLI and the MCP-equivalence test has a CLI side for each. `init` is not its own command: `connect` does it with permission (0006 rule 6). The other §13.3 commands wait for their phases.
- **Read-only vs changing, kept apart three ways:** help lists commands under "Read-only" and "Changes something"; every `--json` result carries the operation's side effects from its descriptor; and a changing operation needs `--write` on `op run` (the CLI opens a `read_only` session otherwise, so the daemon refuses with `permission_denied`, exit 5). `connect`, `daemon start` and `daemon stop` are changing commands by name and say so in help.
- **Output:** without `--json`, short human text on stdout and problems on stderr. With `--json`, exactly one JSON value on stdout: for `op run`, the result envelope as the daemon sent it (0005), unchanged; for `doctor`, `connect`, `sync status`, `daemon status` and `op list|describe`, a documented object whose schema is generated into `sdk/schemas/` (0004 rule 4). Logs never go to stdout in `--json` mode.
- **Exit codes** (0008 fixes the table; this is the starting point): `0` success (`succeeded`, or `doctor` with nothing failing); `1` the operation failed for a reason not listed below (`timeout` with nothing sent, `internal`); `2` the request itself is wrong: bad arguments, malformed `--input`, or the daemon's `invalid_request`, `unknown_operation`, `unsupported_version` or `path_outside_project`; `3` the daemon isn't running or can't be reached; `4` the outcome needs a readback (`partially_applied`, or any change `unknown`); `5` refused: `permission_denied` or `approval_required`; `6` `stale_revision` (conflict); `7` Studio isn't available: `not_connected` or `capability_unavailable` from a `studio.*` operation; `8` `doctor` found something not ready (degraded, not failed). Codes never change meaning once 0008 is accepted; new ones are added at the end.
- **Choosing and remembering a Studio (amends 0007 rule 6, Rik's call):** a CLI process's session ends with the command, so "remember the choice in the session" can't carry from `connect` to the next command. `connect` writes the chosen `studio_id` and the place name it saw into `.betterstudio/studio.json` (inside the folder that ignores itself, 0006 rule 6; written through a temporary file and a rename). Both front doors fill `studio_id` from it when a `studio.*` request leaves it out, so the daemon and adapter still always receive an explicit `studio_id`. A remembered id Studio no longer knows gives `not_connected` (exit 7) with "run `betterstudio connect` to choose a Studio again"; nothing ever picks a Studio on its own. The rejected option: keep the choice in daemon memory per project (lost on every daemon restart).
- **`connect` asks before it writes:** if the folder has no project file, `connect` asks "Initialise BetterStudio in <folder>? It writes only .betterstudio/" on a terminal, or needs `--init` when not interactive or with `--json`; it never initialises silently. Studio choice: `--studio <id>`, or a numbered list on a terminal; with `--json` and no `--studio`, it fails with exit 2 and lists the Studios in the output. It prints `roots_outside_project` from the welcome (0006 rule 6) and the probe's ready/unavailable/needs-approval list (§13.2).
- **`doctor` adds nothing to Studio's undo history:** it never starts the daemon, and it runs `studio.probe` without a `studio_id` (no `execute_luau`, so no undo waypoint, 0007 rule 12); it reports the remembered Studio as listed or not. Checks: the `betterstudio` version, daemon reachable and its version, protocol and envelope versions match, the project file valid, roots outside the project, the remembered Studio, Studio's server and contract, and each operation's readiness.
- **`sync status` before 1.6:** reports the project, the daemon, the remembered Studio, every Studio instance the adapter tracks in this daemon run with its revision (read-only accessor on the adapter; nothing persisted, 1.8), and `scripts: not_available` with "script sync arrives in roadmap 1.6". It never shows anything as synced or verified that no operation acknowledged (§23).
- **MCP transport and session:** stdio only (`transport-io`), started by the client as `betterstudio mcp [--project <folder>] [--read-only]`, project defaulting to the folder the client starts it in. It opens one `hello` session for the server's lifetime, `read_write` unless `--read-only` (and never above the project's `max_access`), and reconnects with a new session if the daemon restarts. It never opens a control connection (0006 rule 4), so it can't stop the daemon. **Rik's call:** whether `betterstudio mcp` starts the daemon when none is running (default: yes, the same way `connect` does, because an agent's MCP client starts the server at session start and otherwise every tool fails until a person runs `connect`; the other option is to fail each call with exit-7-style "run `betterstudio connect`").
- **MCP tool families:** one tool per family and side-effect class, so an MCP client's read-only and destructive hints are always true for the whole tool: `project` (`project.info`, `daemon.status`, `sync.status`), `scene_read` (`studio.probe`, `studio.read`), `scene_change` (`studio.set_properties`), plus `describe_operation`, which returns one operation's descriptor and full input and output schemas. Each tool's input is `{operation, input, expected_revision?, dry_run?, idempotency_key?}` with `operation` an enum of the family's operations; the daemon validates `input` (inputs refuse unknown fields, 0006 rule 9). Each description lists, per operation, its one-line description, side effects, duration class, cost note, access needed and whether an editor is needed, all taken from `daemon.operations`, never from Studio's tool text (0007 R27). Families are built at start from the daemon's list, so a new operation in a known family appears without code changes; an operation in no family is not exposed and `doctor` lists it. `daemon.shutdown` is in no MCP family.
- **Equivalent results:** an MCP tool result's `structuredContent` is the same result envelope `betterstudio op run --json` prints for the same request, `isError` is true exactly when the status is `failed`, and its text content is the CLI's human summary. A test runs every exposed operation both ways against one daemon and compares the envelopes, ignoring only `session` and timing fields 0008 names.

## Revision log

| Date | Change | Why |
|---|---|---|
| 2026-12-16 | Plan created | Rik asked for a plan for 1.4 and 1.5 and a boss loop to build it |
| 2026-12-16 | Rik's call on 0008: remember the chosen Studio in `.betterstudio/studio.json` (amends 0007 rule 6 once 0008 is accepted). Already built that way; no code change | Rik chose "Save it in studio.json" |
| 2026-12-16 | Rik's call on 0008: `betterstudio mcp` starts the daemon when none is running. Already built that way; no code change | Rik chose "Yes, auto-start" |
| 2026-12-16 | Rik's call on 0008: `clap` 4 approved as a new dependency. Already built that way; no code change | Rik chose "Add clap" |
| 2026-12-16 | Rik's call on 0008: the exit code table approved as proposed. All four calls answered; 0008 stays `proposed` until Rik or Tay accept it | Rik chose "Approve as proposed" |
| 2026-12-16 | Go to review with the Windows live run (6.3) pending; PR says `progresses 1.4, 1.5` | Rik: "I'll give Tay's windows run later. finish up the pr and continue on to the review" |
| 2026-12-16 | Tay's Windows run (6.3) arrived, all PASS; LIVE.md and setup.md fixed for the two Windows notes; PR now `completes 1.4, 1.5` | Rik sent Tay's report |
| 2026-12-16 | Deep review at ddffb8a: changes required. Fixes: `op run` refuses every changing `daemon.*` op (575e14a); MCP retry text, `wait_sessions`, a partially_applied MCP test, LIVE.md step 8 and a setup.md note (d1b78fc, a47076b, c8508bc); 0008 brought in line with the build and amends 0006 rule 4 (1ae2746) | Report pr-review_BetterStudio_15_ddffb8a.md |
| 2026-12-16 | Rik's call: a changing request whose connection broke or timed out after sending exits 4 (needs readback), not 3 (9d66161) | Rik chose "4: needs a readback" (review C19) |
| 2026-12-16 | Whether a daemon started by `betterstudio mcp` survives Claude Code exiting on Windows (review C12) is marked unproven until Tay runs LIVE.md step 8 | Rik: mark it unproven and move on; short steps in the project's live-runs/1.4-1.5-windows-mcp-daemon-check-for-Tay.md |
| 2026-12-16 | Decision 0008 accepted by Rik (amends 0006 rule 4 and 0007 rule 6); Tay's Windows `mcp`-started daemon check stays unproven | Rik: "accept decision 0008, keep Tays windows check as unproven" |
| 2026-12-16 | Rik chose Tay for the Windows run (6.3) | Rik's answer on the decision card |
| 2026-12-16 | PR 15 also carries 1.3's Windows live-run fixes (test-only, `adapters/studio/tests/`) and its record (1.3 stage 6.3) | Rik asked that the changes from Tay's 1.3 run go on PR 15 |
| 2026-12-21 | Review C12 answered, no longer unproven: on Windows, a daemon that `betterstudio mcp` started keeps running after Claude Code exits | Tay's 1.9 runs of 2026-12-20 ([PR #22](https://github.com/rbrusilovski/BetterStudio/pull/22), [`claude-code.md`](../phase-1-second-agent/evidence/windows-2026-12-20/claude-code.md)): in 2 of 2 recorded runs no daemon was running before, and the one Claude Code 2.1.334 started outlived it. Those runs were headless (`claude -p`) and on the fake Studio; step 8 as written, an interactive session closed with `/exit`, is NOT RUN on Windows |
