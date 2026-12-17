# 0008. Front doors: the `betterstudio` CLI and MCP server

- **Status:** accepted (by Rik, 2026-12-16)
- **Date:** 2026-12-16
- **Proposed by:** Rik
- **Roadmap IDs:** 1.4, 1.5 (shapes 1.6, 1.7, 1.8 and 1.9)
- **Supersedes:** none. Amends [0006](0006-core-daemon-and-channel.md) rule 4 ("only the CLI's `daemon stop` opens a control connection"; see rule 3) and [0007](0007-studio-adapter.md) rule 6 ("remembers the choice in the session"; see rule 8). Both amendments took effect when Rik accepted this record on 2026-12-16; 0006 rule 4 and 0007 rule 6 were updated in place on 2026-12-16, at Rik's request, with each edit marked and the original text kept.
- **Amended 2026-12-16 by [0009](0009-script-sync.md) rules 12 and 14 (accepted by Rik, 2026-12-16):** the front doors now also fill `studio_id` from `studio.json` for `sync.check` and `sync.write_script`, whose `studio_id` is optional, because neither calls `execute_luau` (rule 12); and the MCP family table gains a `script_change` tool for `sync.write_script` (rule 14). The edited sentence in rule 8 and the new row in rule 13 are marked.

## Context

Roadmap 1.4 asks for a CLI with "`doctor`, `connect` and `sync status` with JSON output and stable exit codes. Read-only and changing commands are clearly separate." Roadmap 1.5 asks for an MCP server with "a few small tool families on the same operations as the CLI, each describing cost, side effects and permissions." These are the two front doors a person and any coding agent use to reach the 1.2 daemon. 1.6–1.9 and every later phase build on them. This record says what they are, where their code lives and how they behave.

Inputs:

- **Spec §13.1:** bootstrap resolves "project, session, Studio build, connection status and permissions. Never assume the focused Studio window is the target." **§13.2:** onboard by choosing the project and Studio, running a read-only smoke test, writing configuration "only with permission", and running a non-destructive probe that shows what is ready, unavailable or needs approval; register the MCP server through each client's documented configuration; give any other agent "a CLI with machine-readable results". **§13.3:** every command has a JSON output mode, explicit project and session selection and stable exit codes; read-only commands are distinguishable from changes; nothing publishes or buys implicitly; MCP exposes "small discoverable families" whose descriptions give "cost, expected duration class, side effects, permissions and whether an interactive editor is needed"; CLI and MCP "use the same underlying typed operations and produce equivalent results". **§13.6:** keep reads working when a dependency is unavailable; uploads, publishing and irreversible changes need separate approval. **§23:** each agent gets a session ID, scope and baseline; nothing is reported as synchronised or verified that wasn't acknowledged. **§26:** `sdk/` holds the CLI, MCP, client integration and schemas.
- **[0003](0003-core-service-stack.md)** rule 2 (tokio), rule 3 (`rmcp` pinned `=3.13.0`; its `server` side is for BetterStudio's own MCP server), rule 5 (schemas from Rust types), rule 7 (the CLI and the MCP server are clients of the one daemon, never their own core).
- **[0004](0004-repo-layout-and-conventions.md)** rule 3 (a crate may split inside its §26 folder without a record), rule 4 (generated schemas and the drift test), rule 6 (CI on Windows and macOS).
- **[0005](0005-operation-envelope.md):** the envelope, its statuses and error codes, R1–R12. This record adds no error code and no status, so `envelope_version` stays `1`.
- **[0006](0006-core-daemon-and-channel.md)** rules 4–10: `hello` and `control_hello`; `doctor` never starts the daemon and `connect` may; `init` only with the person's permission; only the CLI's `daemon stop` opens a control connection and the MCP server never does (this record amends that first half, rule 3: more CLI commands open one, and still only `daemon stop` sends a changing operation over it); both front doors list and call operations only through the registry.
- **[0007](0007-studio-adapter.md)** rule 6 (every `studio.*` operation but the probe names its `studio_id`; 1.4's `connect` asks the person which Studio and "remembers the choice in the session") and rule 12 (a probe with a `studio_id` adds one undo waypoint; without, none).

What 1.2 and 1.3 left that shapes this record:

- `Project::init` lives in `betterstudio-core`. The sdk can't depend on core, because core depends on the sdk on Windows for the SID helpers (0006 rule 3).
- The Studio adapter tracks revisions and baselines per daemon, keyed by `(studio_id, uniqueId)`, not per project (0007 rules 8 and 9).
- A CLI process lives for one command, and a session ends with its connection (0006 rule 8), so nothing in a session outlives the command that opened it.

## Decision

An agent building or extending the CLI or the MCP server follows these rules. Each one is a default Rik or Tay can accept or change on its own. The calls that are Rik's are listed after the rules.

1. **Where the code lives.** A new crate, **`betterstudio-cli`**, in `sdk/cli/`, holds the one binary, **`betterstudio`**, with a module for the CLI's commands and one for the MCP server (`betterstudio mcp`). 0004 rule 3 lets a crate split inside its §26 folder, here `sdk/`, with no new record. It depends on `betterstudio-sdk` (the daemon client), `betterstudio-protocol`, `clap` 4 for its arguments, help and usage errors (a new dependency, Rik's call), and `betterstudio-core` only for `Project::open` and `Project::init` (`connect` and `doctor` read the project file, and `connect` initialises it) and the daemon's entry point (rule 2). What both front doors share, and a later client (1.9) could reuse without core, goes in a **`frontdoor`** module of `betterstudio-sdk`: turning an invocation into a request envelope, filling the remembered `studio_id` (rule 8), opening the session, and the exit-code map (rule 6). The sdk may not depend on core: core already depends on the sdk on Windows, so that would be a cycle. Logic that needs the daemon's state (listing the registry, a project's sync state) is a core operation (rule 11), never worked out in a front door.

2. **One binary and the daemon.** `serve()`, the signal handling and the runtime setup move from `core/src/bin/betterstudio-daemon.rs` into a public `betterstudio_core::daemon` module. `betterstudio daemon run` and `betterstudio-daemon run` both call `betterstudio_core::daemon::run()`, so they are the same code. `betterstudio-daemon` stays, with its usage text, log lines and exit codes unchanged (0006 rule 5: 0 clean stop, 1 couldn't start, 3 already running). Auto-start (rule 7) spawns the CLI's own executable (`std::env::current_exe()`) with `daemon run`, never a program found on `PATH`.

3. **Commands.** Each is read-only or changing, and help lists them under those two headings. What each sends:

   | Command | Kind | Connection | What it sends to the daemon |
   |---|---|---|---|
   | `doctor` | read-only | a `control_hello`; if a daemon answers, then a `hello`, `read_only` (it never starts one) | over the control connection, `daemon.operations` (the welcome gives the daemon's versions); in the session, `studio.probe` without a `studio_id` (rule 9; the welcome gives the project and its roots) |
   | `connect` | changing | a `control_hello` to see whether a daemon answers, starting one if not (rule 7); then a `hello`, `read_only` | `Project::init` in-process, only with permission (rule 8); `project.info`; `studio.probe` without a `studio_id`, then with the chosen one; writes `.betterstudio/studio.json` |
   | `sync status` | read-only | `hello`, `read_only` | `sync.status` with the remembered `studio_id` (rule 10) |
   | `daemon run` | changing | none: it is the daemon | runs the daemon in the foreground (rule 2) |
   | `daemon start` | changing | a `control_hello` to see whether a daemon answers; if not, spawns one and polls with `control_hello` until it answers (rule 7) | nothing: spawns `betterstudio daemon run` detached |
   | `daemon stop` | changing | `control_hello` | `daemon.shutdown` |
   | `daemon status` | read-only | `control_hello`, if a daemon answers | `daemon.status` |
   | `op list` | read-only | `control_hello` | `daemon.operations` |
   | `op describe <name>` | read-only | `control_hello` | `daemon.operations`, then shows one entry |
   | `op run <name>` | read-only or changing, by the operation's side effects | for a `daemon.*` operation, `control_hello`; otherwise `hello`, `read_only`, or `read_write` with `--write` | the operation, with `--input` (a JSON object or `@file`), `--version`, `--dry-run`, `--expected-revision`, `--idempotency-key`; a `daemon.*` operation only if the daemon lists it as `read_only` (below) |
   | `mcp` | changing (it can run changing operations for its client) | `hello`, `read_write` unless `--read-only`; never a `control_hello` (rule 12) | rule 12 |

   **Control connections (this amends 0006 rule 4).** 0006 rule 4 says only the CLI's `daemon stop` opens a control connection. The CLI opens one in more places, all commands a person or an agent runs from a terminal: `op list`, `op describe`, `op run` of a read-only `daemon.*` operation, `doctor`'s daemon checks, `daemon status`, `daemon start`, `daemon stop`, and the poll that `connect` and `daemon start` use to see whether a daemon answers and to wait for one they started (rule 7). They use a control connection because what they ask needs no project: the daemon's version and its list of operations are the same for every project, so `op list` works in any folder, and `doctor` can report the daemon before it knows the folder is a project. A control connection may still run only `daemon.*` operations (0006 rule 8). **`op run` refuses every `daemon.*` operation that isn't `read_only`, even with `--write`,** and any the daemon doesn't list, with `permission_denied` (exit 5) and "to stop the daemon, run `betterstudio daemon stop`": a control connection skips 0006 rule 5's "only session open" check that guards `daemon.shutdown` from a project session, so **`daemon stop` is the only way to stop the daemon** from a front door, and a person runs it on purpose. **The MCP server still never opens a control connection** (rule 12).

   `init` is not its own command: `connect` does it with permission (0006 rule 6). `op list`, `op describe` and `op run` apply §13.3's `tool describe` / `tool run` pattern to operations, so every registered operation is reachable from the CLI, and the MCP equivalence test (rule 14) has a CLI side for each. The other §13.3 commands (`skills`, `knowledge`, `context`, `tool`, `port`, `test`, `evidence`, `directive`) arrive with their phases (rule 15). No command publishes a place or buys anything, and none ever will implicitly (§13.3): an `external` or `irreversible` operation is refused by the daemon with `approval_required` (0006 rule 8).

4. **Project and session selection.** Every command that opens a project session takes **`--project <folder>`**, defaulting to the current folder; the CLI resolves it to an absolute path before the `hello`. Each CLI command opens **one session** and closes it when the command ends. The session is `read_only` unless the command needs `read_write`: `op run --write`, or `mcp` without `--read-only`. A `read_only` session asked to run a changing operation is refused by the daemon with `permission_denied` (exit 5), so a changing operation never runs without `--write`. The granted access is the lower of what was asked and the project's `max_access` (0006 rule 8), and the CLI shows the granted level. **`--session` is not offered:** a session ends with its connection and never outlives it (0006 rule 8), so there is no session to name from another process. Selecting a project is selecting a session's scope; a per-request `--scope` can come later if a phase needs it.

5. **Output.** Without `--json`: short human text on stdout, problems on stderr. With **`--json`**: exactly **one JSON value** on stdout, and nothing else there, logs included. For `op run` and `sync status` it is the result envelope exactly as the daemon sent it (0005), unchanged (for `sync status`, `sync.status`' envelope, whose output rule 11 describes). For `doctor`, `connect`, `daemon status`, `daemon start`, `daemon stop`, `op list` and `op describe` it is a documented object whose Rust type is in `betterstudio-protocol` (`op list`'s `OperationList`, `op describe`'s `OperationDescriptor`) or `betterstudio-sdk`'s `frontdoor` module, with its schema generated into `sdk/schemas/` (0004 rule 4). Each says what could change, so a reader can see it without reading code: the reports of `doctor`, `connect` and the `daemon` commands carry the command's side effects, and `op list` and `op describe` give each operation's descriptor with its own. A usage error with `--json` still prints one JSON object (`{"error": {"code": "invalid_request", "message": …}}`) and exits 2.

6. **Exit codes.** One table for every `betterstudio` command except `daemon run` (below):

   | Code | Meaning | When |
   |---|---|---|
   | `0` | Success | `succeeded`; `doctor` with nothing not ready |
   | `1` | Failed for another reason | `failed` with `timeout` (no change `unknown`) or `internal`; a local failure such as a file the CLI couldn't write |
   | `2` | The request is wrong | bad arguments or usage; malformed `--input`; a folder with no project file (except for `doctor` and `connect`); the daemon's `invalid_request`, `unknown_operation`, `unsupported_version` or `path_outside_project`; `connect --json` without `--studio` (rule 8) |
   | `3` | The daemon isn't running or can't be reached | nothing answers at the address; the connection broke or timed out before the request was sent, or while waiting on a read-only request; the handshake was refused with `not_connected` (the daemon is stopping) |
   | `4` | The outcome needs a readback | `partially_applied`, or any change `unknown`, whatever the error; a **changing request whose connection broke or timed out after it was sent** (Rik's call, 2026-12-16) |
   | `5` | Refused | `permission_denied` or `approval_required` |
   | `6` | Conflict | `stale_revision` |
   | `7` | Studio isn't available | `not_connected` or `capability_unavailable` (in practice from a `studio.*` operation); no Studio to choose in `connect`; a remembered `studio_id` Studio no longer knows |
   | `8` | `doctor` found something not ready | degraded, not failed: the daemon not running, a project not initialised, a remembered Studio not listed, an operation `unavailable` |

   A result is mapped in this order: any `unknown` change or `partially_applied` gives 4; otherwise `succeeded` gives 0; otherwise the **first** error's code decides. When no result arrives: a request is *changing* when its operation's side effects aren't `read_only` and its session is `read_write` (the daemon refuses a change in a `read_only` session, so nothing else can have applied). A changing request whose connection broke or timed out after it was sent may have applied, so it exits **4**, not 3, with `not_connected` and a message saying the outcome is unknown and to read back (for example with `studio.read`) before trying it again; it is never sent again on its own. Exit 3 stays for a request that was never sent and for every read-only request, which is safe to send again. `doctor` exits 0 or 8 (or 1 or 2 for its own failures), never 3: it reports a missing daemon instead of failing on it. A code **never changes meaning** once this record is accepted; new codes are added after 8. `betterstudio daemon run` is the daemon itself, not a client, so it exits with `betterstudio-daemon`'s own codes, unchanged (0006 rule 5: 0 stopped cleanly, 1 couldn't start, 3 already running): auto-start reads its 3 as "lost the race, connect to the winner" (rule 7). That 3 is the one place the code means something else, and `daemon run`'s help says so.

7. **Starting the daemon.** Only **`connect`**, **`daemon start`** and **`mcp`** (Rik's call) start it. `doctor`, `sync status`, `op`, `daemon status` and `daemon stop` never do, and report the daemon as not running (0006 rule 5). Starting means: spawn the CLI's own executable as `betterstudio daemon run`, detached from the terminal (its own process group on Unix, `DETACHED_PROCESS` and a new process group on Windows), with stdin and stdout closed and stderr appended to a log file in a per-user folder (beside the default socket on Unix, under `%LOCALAPPDATA%\BetterStudio\` on Windows; the daemon's log lines already hold no secrets or full home paths). Before spawning, a starter takes an exclusive lock on **`daemon-start.lock`**, a file beside the log (an OS file lock, so a starter that crashes releases it), waiting for another starter's lock for up to 15 seconds (exit 3 if it is still held), then asks again whether a daemon answers and spawns only if none does: two `betterstudio` processes never both spawn a daemon. Then poll the address every 50 ms for up to **10 seconds**, each try waiting up to 2 seconds for an answer. The CLI's commands poll, and ask before spawning, with a `control_hello` (rule 3); **`mcp` polls with its own project `hello`** instead and keeps the session it opens, so it never opens a control connection (rule 12), and a `hello` the daemon refuses for another reason than starting up (no project file, say) fails at once with that refusal. If the spawned daemon exits 3, a daemon started some other way (such as `betterstudio-daemon run` by hand) won the race: the starter connects to the winner. If it exits otherwise, or nothing answers in 10 seconds, the command fails with exit 3 and the last lines of the log. The daemon address follows 0006 rule 2 (and `BETTERSTUDIO_DAEMON_ADDR`), passed to the child unchanged.

8. **`connect`.** In order:
   - **Initialise only with permission.** If `--project` has no project file, `connect` asks "Initialise BetterStudio in <folder>? It writes only .betterstudio/" on a terminal, or needs **`--init`** when stdin isn't a terminal or with `--json`; without either it exits 2 and says to pass `--init`. It never initialises silently (§13.2, 0006 rule 6), and it calls `Project::init` in-process, before starting or connecting to the daemon.
   - Start the daemon if needed (rule 7), open a `read_only` session and show **`roots_outside_project`** from the welcome, so the person sees where the project file lets agents reach (0006 rule 6).
   - **Choose a Studio, never on its own** (§13.1, 0007 rule 6). Run `studio.probe` without a `studio_id` and list the Studios it reports. `--studio <id>` chooses one, which must be listed; otherwise, on a terminal, a numbered list asks the person, even when only one Studio is open. With `--json` and no `--studio`, it exits 2 and its output lists the Studios to choose from. No Studio listed: exit 7.
   - **Remember the choice in `.betterstudio/studio.json`:** `format_version` `1`, `studio_id`, and the Studio name and place name the probe showed, for people. Unknown fields are refused. It is written through a temporary file and a rename, inside the folder that ignores itself (0006 rule 6), and its schema is generated into `sdk/schemas/` as `studio-choice`.
   - Run `studio.probe` **with** the chosen `studio_id` (it costs one undo waypoint in that Studio, 0007 rule 12, and `connect` says so) and show its **ready / unavailable / needs approval** list per operation, with each reason (§13.2).

   **This amends 0007 rule 6**, which says `connect` "remembers the choice in the session, not the adapter". A CLI session lasts one command (rule 4), so a choice kept in the session would be gone before the next command. Both front doors fill `studio_id` from `studio.json` when a request to an operation whose input **requires** `studio_id`, or to `sync.check` or `sync.write_script` (decision 0009 rule 12), leaves it out; `studio.probe`'s is optional and is never filled, so no command adds a hidden undo waypoint. *[Updated 2026-12-16 by decision 0009 rule 12, accepted by Rik. The original text was: "Both front doors fill `studio_id` from `studio.json` when a request to an operation whose input **requires** `studio_id` leaves it out; `studio.probe`'s is optional and is never filled, so no command adds a hidden undo waypoint."]* The daemon and the adapter still always receive an explicit `studio_id`, and the adapter still never picks a Studio. A remembered id Studio no longer knows gives `not_connected` (exit 7), and the front door adds "run `betterstudio connect` to choose a Studio again". Nothing ever picks a new Studio on its own. This is a call that is Rik's.

9. **`doctor`.** It never starts the daemon and adds nothing to Studio's undo history: it runs `studio.probe` **without** a `studio_id` (no `execute_luau`, so no undo waypoint, 0007 rule 12) and reports the remembered Studio only as listed or not listed. Checks, each `ok`, `not_ready` or `failed` with a one-line reason: the `betterstudio` version; the daemon reachable, and its version; the channel's `protocol_version` and the `envelope_version` match this build; the project file valid (or not initialised, with "run `betterstudio connect`"); roots outside the project; the remembered Studio; Studio's MCP server, its contract report and its instances; and each registered operation's readiness from the probe, plus any operation in no MCP family (rule 13). With `--json` its output is `{ "betterstudio_version", "project", "checks": [ { "name", "state", "reason", "details" } ], "operations": [ { "operation", "status", "reason" } ] }`, schema `doctor-report` in `sdk/schemas/`. A failing check never stops the others (§13.6: keep reads working). Exit 0 when every check is `ok`, 8 otherwise.

10. **`sync status`.** Before 1.6, `sync status` reports what the daemon knows and nothing more: the project; the daemon; the remembered Studio; every Studio instance the adapter tracks for that Studio in this daemon run, with its path, class, `uniqueId` (when Studio gave one), resource and current revision, and the property names its baseline holds; and **scripts as `not_available`**, "script sync arrives in roadmap 1.6". The adapter tracks instances per daemon, not per project (0007 rules 8 and 9), so `sync status` shows every instance any session of this daemon read or wrote in that Studio, which the human text says. Nothing is persisted: after a daemon restart the list is empty until something reads again (1.8 decides what to keep). It **never shows anything as synced or verified** that no operation acknowledged (§23): it has no per-instance sync state at all, only the revision and baseline the adapter holds because a read or an acknowledged write gave them. With no remembered Studio it lists every Studio's tracked instances and says no Studio was chosen.

11. **New daemon operations.** Registered in `core/src/ops/` as 0006 rule 9 says, so both front doors build their lists from the daemon:

    | Operation | Side effects | Caller | Input | Output | Duration | Cost | Editor |
    |---|---|---|---|---|---|---|---|
    | `daemon.operations` v1 | `read_only` | a project session (any access) or a control connection | `{}` | `{ "operations": [ OperationDescriptor ] }`, sorted by name then version. Each descriptor is the registry's own, carrying its name, version, description, side effects, required access, approval, duration, cost, editor need and its generated **input and output schemas**, unchanged (0006 rule 9), so 1.5 hands them to MCP as they are | `instant` | none: reads the registry | no |
    | `sync.status` v1 | `read_only` | a project session only; a control connection gets `permission_denied` | `{ "studio_id"?: string }` | `{ "project", "studio_id"?, "instances": [ { "studio_id", "path", "class_name", "unique_id"?, "resource", "revision", "baseline_properties" } ], "scripts": { "state": "not_available", "reason": "script sync arrives in roadmap 1.6" } }`; without a `studio_id`, every Studio's tracked instances | `instant` | none: reads the adapter's memory; never starts `StudioMCP` and never calls Studio | no |

    `daemon.operations`' output type, `OperationList`, lives in `betterstudio-protocol` beside `OperationDescriptor`, so the sdk's `frontdoor` can read it without core; its schema reaches clients through `daemon.operations`' own descriptor, and `operation-descriptor.schema.json` already covers its entries. `sync.status` lives in a new `core/src/ops/sync.rs`, which 1.6 extends with script sync; it reads the adapter through one read-only accessor that touches no Studio. Test-only operations stay out of `daemon.operations` in a normal daemon, because they are registered only in tests (0006 rule 9).

12. **The MCP server.** `betterstudio mcp [--project <folder>] [--read-only]`, an `rmcp` server over **stdio** only (`server` and `transport-io` features). A client such as Claude Code starts it as a child process and speaks MCP on its stdin and stdout; the server writes nothing but MCP frames to stdout and logs to stderr. The project defaults to the folder the client starts it in. It opens **one `hello` session** for its lifetime, `read_write` unless `--read-only`, and never above the project's `max_access` (0006 rule 8). If the daemon restarts, the next tool call opens a new session (a new session ID and baseline; idempotency keys are lost, 0006 rule 10). A call in flight when the connection broke: a **read-only** one (its operation's side effects are `read_only`) whose connection closed before any answer came (not one that timed out) is sent **once more** on a new session, because sending a read again changes nothing; if that fails too, it fails with `not_connected` (exit 3's meaning). A **changing** one (in a `read_write` session) is **never sent again**: its result is an error with `not_connected` whose text says the outcome is unknown, the change may have applied, and to read back with `scene_read` before trying it again (exit 4's meaning, rule 6). The server's instructions to its client say the same: only the read-only tools may simply be called again. It **never opens a control connection**, not even to start or wait for the daemon (rule 7), so it can't stop the daemon or reach `daemon.shutdown`; this part of 0006 rule 4 is unchanged. **Whether it starts the daemon** when none is running is a call that is Rik's; the default is **yes**, the same way `connect` does (rule 7), because an MCP client starts its servers when the agent's session starts, and otherwise every tool would fail until a person ran `connect`. The other option is to answer every tool call with "run `betterstudio connect`" until a daemon is running. No HTTP, no TCP listener (rule 15).

13. **MCP tool families.** One MCP tool per **family and side-effect class**, so a tool's read-only and destructive hints are true for everything it can run:

    | Tool | Operations | Hints |
    |---|---|---|
    | `project` | `project.info`, `daemon.status`, `sync.status` | `readOnlyHint: true` |
    | `scene_read` | `studio.probe`, `studio.read` | `readOnlyHint: true` |
    | `scene_change` | `studio.set_properties` | `readOnlyHint: false`, `destructiveHint: true` (it overwrites property values in the open place; Studio can undo it, BetterStudio can't), `idempotentHint: false` |
    | `script_change` | `sync.write_script` | `readOnlyHint: false`, `destructiveHint: true`, `idempotentHint: false` *[Added 2026-12-16 by decision 0009 rule 14, accepted by Rik. This row is new; there was no original text.]* |
    | `describe_operation` | `daemon.operations`, one entry | `readOnlyHint: true` |

    Every tool has `openWorldHint: false`. Each family tool's input is `{ "operation", "input", "expected_revision"?, "dry_run"?, "idempotency_key"? }`, with `operation` an enum of the family's operations; the daemon validates `input` against the operation's schema (inputs refuse unknown fields, 0006 rule 9). A family tool runs the **newest version** of the named operation the daemon lists, and its `operation` enum names each operation once. `describe_operation` takes `{ "operation", "version"? }`, with `operation` an enum of **every exposed operation** (all families') and `version` defaulting to the newest, and returns that operation's descriptor with its full input and output schemas, so a family's tool list stays small (§13.3: no "enormous initial tool list"). Its **`structuredContent` is the descriptor itself, not a result envelope** (the same object `op describe --json` prints), and its text is `op describe`'s. Each tool's **description** lists, per operation, its one-line description, **side effects**, **duration** class, cost note, the access it needs and whether an editor is needed, all taken from `daemon.operations`. The text comes **only from the registry**, never from Studio's tool descriptions or replies (0007 rule 7, R27). Families are built from the daemon's list when the session opens: a new **read-only** `project.*` or `sync.*` operation joins `project`, and a new `studio.*` operation joins `scene_read` or `scene_change` by its side effects, without code changes. **Only `studio.*` splits by side effects on its own:** a changing `project.*` or `sync.*` operation (1.6's script sync, say), and any operation under another name, is in no family until a family entry for it is added to the front door's family map (`frontdoor`'s `mcp_family`). An operation in no family is not exposed, and `doctor` lists it. **`daemon.shutdown` is in no family**, and neither is any `external` or `irreversible` operation until an approval flow exists. Each family tool's result is rule 14's; a front door's own failure (no session, a broken connection) is an error result whose `structuredContent` is rule 5's JSON error object.

14. **Equivalent results.** For the same request against the same daemon, an MCP family tool result's **`structuredContent`** is the same result envelope `betterstudio op run --json` prints: the daemon's, unchanged. **`isError`** is `true` exactly when the envelope's status is `failed`; a `partially_applied` result is not an error to MCP, and its changes say what happened. The text content is the CLI's human summary of the same envelope. A test runs every exposed operation both ways against one daemon and compares the envelopes, ignoring only these fields, which differ per session or per run by design: the request's `session` where echoed, `revision`s issued by different reads (`output.revision`, `revision_before`, `revision_after`, and `revision` in `sync.status` entries), `uptime_seconds` and `sessions` in `daemon.status`, and `session` and `access` in `project.info` (the MCP session may be `read_write` where the CLI's is `read_only`). Everything else must be equal.

15. **What 1.4 and 1.5 leave to later IDs.** Script sync, Rojo, Script Sync and Git (1.6), so `sync status` reports scripts as `not_available`; reconnect-then-readback flows and conflict handling beyond what operations already report (1.7); `evidence inspect` and evidence records, and persisting revisions (1.8); setting up and proving a second agent client such as Codex (1.9: 1.5 documents Claude Code's registration only, and its tests use `rmcp`'s client); a write queue for several agents (1.10); the `skills`, `knowledge`, `context`, `tool`, `port`, `test` and `directive` commands and their MCP families (phases 2–6); an approval flow for `external` and `irreversible` operations (they stay refused, 0006 rule 8); MCP over streamable HTTP and any TCP listener; an installer, `PATH` setup or signed binaries (packaging: 1.5 documents `cargo install --path sdk/cli --locked`); new `studio.*` operations, or any adapter change beyond `sync.status`'s read-only accessor.

### Calls that are Rik's

- **The 0006 rule 4 amendment** (rule 3): the CLI opens control connections for `op list`, `op describe`, `op run` of a read-only `daemon.*` operation, `doctor`'s daemon checks, `daemon status`, `start` and `stop`, and the auto-start poll, because they need no project; `op run` refuses every changing `daemon.*` operation even with `--write`, so `daemon stop` is the only way to stop the daemon; the MCP server still never opens one. Accepting this record amends 0006 rule 4; 0006 itself is edited then, by a person, not by this PR. Open until Rik or Tay accept this record.
- **The 0007 rule 6 amendment** (rule 8): remember the chosen Studio in `.betterstudio/studio.json`, not in the session, because a CLI session lasts one command. Accepting this record amends 0007 rule 6; 0007 itself is edited then, by a person, not by this PR. *(0007 rule 6 was updated on 2026-12-16 at Rik's request, with the edit marked.)* **Rik chose this on 2026-12-16.**
- **Whether `betterstudio mcp` starts the daemon** (rules 7 and 12). Default: yes. **Rik chose yes on 2026-12-16.**
- **`clap` as a new dependency** (Options considered): MIT OR Apache-2.0, features `derive`. The other option is hand-parsed arguments like `betterstudio-daemon`'s. **Rik approved `clap` on 2026-12-16.**
- **The exit code table** (rule 6). **Rik approved it as proposed on 2026-12-16.**
- **Exit 4 for a broken changing request** (rule 6, from the PR review): a changing request whose connection broke or timed out after it was sent exits 4 (needs a readback), not 3, because the change may have applied; 3 stays for a request never sent and for read-only requests. The MCP server says the same in a broken `scene_change`'s result (rule 12). **Rik decided this on 2026-12-16.**

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| A CLI with `doctor`, `connect` and `sync status` | roadmap 1.4 | Rules 3, 8, 9, 10 |
| JSON output mode | roadmap 1.4, §13.3 | Rule 5 |
| Stable exit codes | roadmap 1.4, §13.3 | Rule 6 |
| Read-only and changing commands clearly separate | roadmap 1.4, §13.3 | Rules 3, 4, 5 |
| Explicit project and session selection | §13.3 | Rule 4 |
| No implicit publish or purchase | §13.3 | Rule 3 |
| A few small MCP tool families | roadmap 1.5, §13.3 | Rule 13 |
| Descriptions give cost, duration, side effects, permissions and editor need | roadmap 1.5, §13.3 | Rule 13 (from rule 11's `daemon.operations`) |
| CLI and MCP on the same typed operations, with equivalent results | roadmap 1.5, §13.3 | Rules 1, 3, 14 |
| Discovery returns capability-specific schemas | §13.3 | Rules 11, 13 (`describe_operation`) |
| Bootstrap resolves project, session, Studio, connection and permissions; never the focused window | §13.1 | Rules 4, 8, 9 |
| Onboarding order; configuration only with permission; ready / unavailable / needs approval | §13.2 | Rule 8 |
| Register the MCP server through the client's documented configuration; a CLI with machine-readable results for other agents | §13.2 | Rules 5, 12 (1.5 documents Claude Code's registration; others are 1.9's) |
| Keep reads working when a dependency is unavailable | §13.6 | Rules 9, 10 |
| Separate approval for irreversible actions | §13.6 | Rules 3, 13 |
| Session ID, scope and baseline per agent; nothing reported synchronised that wasn't acknowledged | §23 | Rules 4, 10, 12 |
| Where the code goes | §26, 0004 rule 3 | Rule 1 |
| The CLI and the MCP server are clients of the daemon, never their own core | 0003 rule 7 | Rules 1, 2, 11 |
| `rmcp`'s `server` side, pinned | 0003 rule 3 | Rule 12 |
| `hello` and `control_hello`; which front doors open a control connection (amended); the MCP server never does | 0006 rule 4 | Rules 3, 7, 12 |
| `doctor` never starts the daemon; `connect` may; `daemon stop` is 1.4's | 0006 rule 5 | Rules 3, 6, 7, 9 |
| `init` only with the person's permission; `roots_outside_project` shown | 0006 rule 6 | Rule 8 |
| Both front doors list and call operations only through the registry | 0006 rule 9 | Rules 11, 13 |
| `connect` asks which Studio and remembers it | 0007 rule 6 | Rule 8 (amended) |
| A probe with a `studio_id` adds an undo waypoint | 0007 rule 12 | Rules 8, 9 |

## Options considered

- **Where the CLI lives**
  - **A. In the `betterstudio-sdk` crate.** One crate fewer, but `connect` needs `Project::init` and `daemon run` needs the daemon's entry point, both in core, and the sdk can't depend on core (core depends on the sdk on Windows). It would also pull `clap` and the MCP server into every user of the client library.
  - **B. A new `betterstudio-cli` crate in `sdk/cli/`. Chosen** (rule 1). It can depend on core; shared front-door code stays in the sdk for 1.9.
  - **C. In `core`.** Puts the CLI and the MCP server inside the service, against §26 (`sdk/` holds the CLI and MCP) and 0003 rule 7's "clients of the daemon".
- **Argument parsing**
  - **A. `clap` 4 with `derive`. Chosen** (Rik's call). Help text, usage errors and subcommands for a dozen commands and their flags, generated from types.
  - **B. Hand-parsed arguments, like `betterstudio-daemon`'s.** No new dependency, but a dozen commands with shared flags, help grouped by read-only and changing, and consistent usage errors is a lot of hand-written parsing to get right on three OSes.
- **Which daemon executable auto-start runs**
  - **A. `betterstudio-daemon` found on `PATH`.** Could find another version, or another user's planted program.
  - **B. `betterstudio-daemon` next to the CLI's executable.** Two binaries to install and keep in step.
  - **C. The CLI's own executable, `betterstudio daemon run`. Chosen** (rule 2). Always the same version as the CLI; nothing is searched.
- **Where the chosen Studio is remembered**
  - **A. In `.betterstudio/studio.json`. Chosen** (rule 8). Survives between commands and daemon restarts; per project folder; ignored by Git with the rest of `.betterstudio/`.
  - **B. In the daemon's memory, per project.** Needs no file, but is lost on every daemon restart, and needs a new operation to set it.
  - **C. Asked every time (`--studio` on every command).** Never stale, but every command and every MCP call would need the person, or the agent would guess, which §13.1 forbids.
- **How operations map to MCP tools**
  - **A. One tool per operation.** Simple, but the list grows with every phase into the "enormous initial tool list" §13.3 warns against.
  - **B. One tool per family.** Small, but a family mixing reads and writes can't carry honest read-only or destructive hints.
  - **C. One tool per family and side-effect class, plus `describe_operation`. Chosen** (rule 13).
- **Whether the MCP server starts the daemon**
  - **A. Yes, as `connect` does. Default** (Rik's call). Tools work from the agent's first call.
  - **B. No; every call says to run `betterstudio connect`.** Only the person starts it, but an agent session started before `connect` is stuck until restarted.
- **MCP transport**
  - **A. stdio. Chosen** (rule 12). What MCP clients start local servers with; nothing listens on the network.
  - **B. Streamable HTTP.** A TCP port any local user, and a web page through DNS rebinding, can reach (0006's reasons against localhost HTTP), and the server would outlive the client.

## Consequences

- **Easier:** a person and any agent get one binary with machine-readable results and exit codes they can branch on; MCP tools describe themselves from the same registry the CLI reads, so the two can't drift; a new `studio.*` operation, or a read-only `project.*` or `sync.*` one, reaches both front doors without front-door code (others need a family entry, rule 13); `sync status` exists now with an honest "not available" for scripts, so 1.6 only fills it in.
- **Harder:**
  - Three crates depend on each other in a fixed direction (cli → sdk, protocol, core; core → sdk on Windows only), and shared front-door code must stay free of core.
  - `.betterstudio/studio.json` goes stale whenever the Studio window's `studio_id` changes (its place closes, Studio restarts, 0007 rule 6), and the person runs `connect` again each time.
  - Each family tool's `input` is free-form JSON checked by the daemon, not by the MCP client, so a client shows a looser schema than the operation's; `describe_operation` gives the exact one.
  - `sync status` is daemon-wide for a Studio, not per project, until 1.8 or 1.10 adds per-project tracking.
  - Auto-start leaves a daemon running after the command that started it; the person stops it with `betterstudio daemon stop`.
  - `daemon run`'s exit code 3 means "already running", unlike every other command's 3.

### What would make us revisit

Write a superseding record if any of these happen:

- An MCP client that matters can't handle the family input shape (`operation` plus free-form `input`), or ignores `structuredContent`.
- The number of operations outgrows per-family enums, so a family's description gets too long to be useful.
- Studio ids change so often in use that `studio.json` is usually stale when a command runs.
- A second client (1.9) needs a CLI behaviour this record doesn't give, such as a session that outlives one command.
- `doctor`'s exit 8 or `daemon run`'s exit 3 confuses agents in practice.
- Someone needs the MCP server over HTTP (a sandboxed or remote agent host).
