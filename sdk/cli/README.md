# betterstudio-cli

The `betterstudio` command: BetterStudio's CLI front door to the core daemon, for people and for any coding agent that reads machine-readable results (roadmap 1.4), and `betterstudio mcp`, its MCP server for agents such as Claude Code (roadmap 1.5; spec §13.2, §13.3, §26).

What it does, which commands only read and which change something, its JSON output and its exit codes are set by [decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md). Code both front doors share lives in `betterstudio_sdk::frontdoor`; this crate holds argument parsing, rendering, starting the daemon (`daemon::ensure_daemon`, and `daemon::ensure_session` for the MCP server), `connect`'s `init` and the MCP server (`src/mcp/`).

Install it with `cargo install --path sdk/cli --locked` from the repo root (see [`docs/setup.md`](../../docs/setup.md)).

`sync status` prints the project's script sync (the sync tool, each mapped script file with its revision, Git state and the state last seen while the file is unchanged) and the Studio instances the daemon tracks; it never calls Studio. `sync map` declares a folder Roblox Studio's Script Sync keeps in step with a Studio instance: it checks the folder with core's path check, warns when the folder isn't named after the instance (Script Sync creates that folder inside the one you pick), refuses a mapping the loader would refuse (overlapping folders, or a Studio path already mapped, compared without case) and a `sync.json` that names Rojo, and asks before writing. `sync.check`, `sync.read_script` and `sync.write_script` are run with `op run` (`--version 2 --write` for the write; a timeout waiting for the sync tool is `partially_applied`, exit 4; a conflict exits 6, its `details` a conflict report whose `next` names `sync.read_script`). See [`docs/setup.md`](../../docs/setup.md) for setting up script sync.

`betterstudio --help` lists every command under "Read-only" or "Changes something", with the exit codes. In short:

| Command | Kind | Starts the daemon? |
|---|---|---|
| `doctor` | read-only | never |
| `sync status` | read-only | never |
| `daemon status` | read-only | never |
| `op list`, `op describe <name>` | read-only | never |
| `op run <name>` | read-only; changing with `--write` (a `daemon.*` operation only if read-only: stop the daemon with `daemon stop`) | never |
| `connect` | changing: may write `.betterstudio/` (only with `--init` or a yes) | if none is running |
| `sync map <dir> <studio-path>` | changing: writes only `.betterstudio/sync.json` (only with `--yes` or a yes) | never |
| `daemon start`, `daemon stop`, `daemon run` | changing | `start` and `run` do |
| `mcp` | changing: its client may change Studio (unless `--read-only`) | if none is running |

Every command takes `--json` and then prints exactly one JSON value on stdout: the daemon's result envelope for `op run` and `sync status`, otherwise an object whose schema is in [`sdk/schemas/`](../schemas/).

## Exit codes

Every command but `daemon run` ends with one of these (decision 0008 rule 6). A code never changes meaning once 0008 is accepted.

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | failed for another reason: `timeout`, `internal`, a file that couldn't be written |
| `2` | the request is wrong: bad arguments or `--input`, not a project, `invalid_request`, `unknown_operation`, `unsupported_version`, `path_outside_project` |
| `3` | the daemon isn't running or can't be reached: nothing was sent, or a read-only operation's connection broke |
| `4` | the outcome needs a readback: `partially_applied`, a change `unknown`, or an `op run --write` of a changing operation whose connection broke or timed out after it was sent (it may have applied: read back, for example with `studio.read`, before trying again) |
| `5` | refused: `permission_denied` or `approval_required` (such as a changing operation without `--write`, or a changing `daemon.*` operation through `op run`) |
| `6` | conflict: `stale_revision` |
| `7` | Studio isn't available: `not_connected`, `capability_unavailable`, or a remembered Studio it no longer knows |
| `8` | `doctor` found something not ready |

`daemon run` is the daemon itself and exits like `betterstudio-daemon`: 0 stopped, 1 couldn't start, 3 already running. `mcp` exits 0 when its client closes stdin.

## The MCP server

`betterstudio mcp [--project <folder>] [--read-only]` is an MCP server over stdin and stdout only (no network listener), for an MCP client to start as a child process (decision 0008 rules 12–14). Register it in Claude Code with the command in [`docs/setup.md`](../../docs/setup.md); pass `--project` so it doesn't depend on the folder the client starts it in.

- It opens **one daemon session** for its lifetime, `read_write` unless `--read-only`, never above the project's `max_access`, and starts the daemon if none answers. If the daemon restarts, the next call opens a new session (new session ID and baseline; idempotency keys are lost): a read is sent again on the new session, a change answers `not_connected` and is never sent twice.
- It **never opens a control connection**, so it can't stop the daemon; `daemon.shutdown` is in no tool.
- stdout carries only MCP messages; its notes go to stderr, without inputs, Studio's text or paths.

Its tools, built from `daemon.operations` when the session opens:

| Tool | Operations | Hints |
|---|---|---|
| `project` | `daemon.status`, `project.info`, `sync.status`, `sync.check` | read-only |
| `scene_read` | `studio.probe`, `studio.read` | read-only |
| `scene_change` | `studio.set_properties` | not read-only, destructive, not idempotent |
| `script_change` | `sync.write_script`: writes a script file in the project, then waits for the person's sync tool to carry it into Studio ([decision 0009](../../docs/decisions/0009-script-sync.md) rule 14) | not read-only, destructive, not idempotent |
| `describe_operation` | any of the above: its full descriptor and schemas | read-only |

Every tool is closed-world (`openWorldHint: false`). A family tool takes `{ "operation", "input", "expected_revision"?, "dry_run"?, "idempotency_key"? }`; its description lists, per operation, the description, side effects, duration, access needed, whether Studio must be open and the cost, all from the operation's descriptor. A `studio_id` an operation requires, and `sync.check`'s, `sync.read_script`'s and `sync.write_script`'s optional one, is filled from `.betterstudio/studio.json` as the CLI fills it. The result's `structuredContent` is the same envelope `op run --json` prints, its text the CLI's summary, and `isError` is true exactly when the status is `failed`. An operation a family doesn't hold is a protocol error naming the ones it does.

An auto-started daemon logs to `daemon.log` beside its socket (macOS, Linux) or in `%LOCALAPPDATA%\BetterStudio\` (Windows); stop it with `betterstudio daemon stop`.

## Tests

`cargo test -p betterstudio-cli --locked` runs the built `betterstudio` against a daemon on its own `BETTERSTUDIO_DAEMON_ADDR` per test, with the fake Studio MCP server (`betterstudio-cli-fake-studio-mcp`, built from the adapter's test source behind the `test-support` feature) in place of Studio. Nothing here starts the real `StudioMCP`. Each test stops what it started and checks the address no longer answers. Named pipes, Windows process flags and the macOS socket paths are proven by CI's Windows and macOS jobs.

The MCP tests (`tests/mcp.rs`) start the built `betterstudio mcp` with `rmcp`'s own client over the child's stdio, as a real client would, plus one raw JSON-RPC session that parses every stdout line. `tests/equivalence.rs` runs every operation the MCP server exposes both ways against one daemon and compares the envelopes (decision 0008 rule 14); it fails if an exposed operation has no comparison. A real MCP client and a real Studio are checked by hand with [`LIVE.md`](LIVE.md).
