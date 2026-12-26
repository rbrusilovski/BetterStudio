# betterstudio-core

The BetterStudio core: the local daemon, its operation registry, sessions, permissions, project identity and path scoping (spec §26, decision [0006](../docs/decisions/0006-core-daemon-and-channel.md)).

## Running the daemon

```sh
cargo run -p betterstudio-core --bin betterstudio-daemon -- run
```

It runs in the foreground, logs to stderr and stops on Ctrl-C, on SIGTERM (macOS, Linux) or on `daemon.shutdown` from a control connection, or from a `read_write` session that is the only session open (see [Stopping it](#stopping-it)). One daemon serves every project of one OS user. `betterstudio-daemon --help` prints the usage.

Exit codes: `0` stopped cleanly, `1` couldn't start (unsafe socket folder, address too long, bind failed, bad arguments, or the address held by another user), `3` another daemon of this user already answers at the address. A socket folder, socket file or listener (macOS, Linux), or a named pipe (Windows), that belongs to another user is logged as "held by another user" with exit `1`.

## Where it listens

Only the current OS user can connect (0006 rule 3). Clients check the other way too: `betterstudio_sdk::client` refuses to send anything unless the socket's folder is the user's own with mode 0700 and the listening process runs as the same user (macOS, Linux), or the process serving the pipe runs as the same user, compared by SID (Windows).

| OS | Address |
|---|---|
| Linux | `$XDG_RUNTIME_DIR/betterstudio/daemon.sock`, or `/tmp/betterstudio-<uid>/daemon.sock` when `XDG_RUNTIME_DIR` isn't set |
| macOS | `$TMPDIR/betterstudio/daemon.sock`, or `/tmp/betterstudio-<uid>/daemon.sock` when `TMPDIR` isn't set |
| Windows | the named pipe `\\.\pipe\betterstudio-<SID>`, where `<SID>` is the current user's SID |

`BETTERSTUDIO_DAEMON_ADDR` replaces the address, for the daemon and for clients: a socket path on macOS and Linux, a full pipe name (`\\.\pipe\…`) on Windows. On Unix the socket's folder must be the user's own with mode 0700; the daemon creates it if it is missing, and holds a lock on `<socket name>.lock` there (`daemon.sock.lock`) while it runs, so two daemons starting at once can't both take the address.

The daemon and `betterstudio_sdk::client` compute the same default address; on Windows both read the user's SID through `betterstudio_sdk::windows`.

The channel carries newline-delimited JSON: a `hello` (schema `sdk/schemas/channel-hello.schema.json`), the daemon's `welcome` or `refused` (`channel-welcome.schema.json`), then request and result envelopes (decision 0005), at most 16 MiB per frame. The `welcome` lists the project's roots outside its folder in `roots_outside_project`; a client shows them to the person, since a project file from someone else's repository chooses them.

### Control connections

A connection may open with a `control_hello` instead (`channel-control-hello.schema.json`): protocol version and client, no project. The daemon answers `control_welcome`, which carries the connection's ID in `connection` and no project, session or access fields. A control connection:

- is not a session: it has no project, isn't in the session table and isn't counted by `daemon.status`;
- may run only `daemon.*` operations; anything else gets `permission_denied`;
- sends every request with `project` set to `daemon` and `session` set to its `connection` ID, and no `scope` or `idempotency_key`.

`betterstudio_sdk::client::Client::connect_control` opens one. It is for the CLI commands a person runs that need no project, such as `daemon start`, `daemon status`, `daemon stop`, `doctor` and `op list` ([decision 0008](../docs/decisions/0008-cli-and-mcp-server.md) rule 3). **The MCP server (1.5) must never open one**: agents work through project sessions.

### Stopping it

`daemon.shutdown` is allowed (decision 0006 rules 5 and 8):

- always from a control connection, whatever sessions are open;
- from a `read_write` project session only while it is the only session open on the daemon (sessions of every project count). Otherwise it gets `permission_denied` saying how many other sessions are open, with `retriable: true`, and the daemon keeps running;
- never from a `read_only` session.

**Answers while it stops.** Requests in flight have 10 s. A change also has to save its running note before and its evidence after, which on a slow disk can take longer than that. So a change that still waits for the disk when the 10 s are up is answered with what is true then (`early.rs`):

- Its work is done, but its evidence isn't saved: the finished result, as for any evidence that couldn't be saved (decision 0012 rule 7), with nothing `verified` and a warning.
- It hadn't started: `failed`, `capability_unavailable`, reason `daemon_stopping`, `retriable`. It then never starts.
- Its own work still goes on: nobody can say what became of it. The connection closes without an answer, and the front doors say that the outcome is unknown.

The rest of the stop doesn't wait for that. Saving goes on for up to 11 s after the stop, answered or not. A client that is told something and doesn't read it is waited for at the very end, for 0.5 s at most; those come off the 1 s that work which still goes on then has.

The "only session" check and the stop happen under the session table's lock, and once the daemon is stopping it refuses every new `hello` and `control_hello` (`not_connected`), so two sessions can't both find themselves alone. This guards against accidents, such as one agent stopping the daemon under another; it isn't a defence against attacks: any process of the same OS user can open a control connection or kill the daemon.

## Operations

| Operation | Access | What it does |
|---|---|---|
| `daemon.status` | read-only | The daemon's version, envelope version, open session count, uptime and run (`daemon_run`, decision 0010 rule 17). On a control connection, which `betterstudio daemon status` opens for a person, also `clients`: the name, version and access of each open session, as the client gave them ([decision 0013](../docs/decisions/0013-second-agent-client.md) rule 8) |
| `project.info` | read-only | The session's project ID, its roots, the session's access and the project's `max_access` |
| `daemon.operations` | read-only, also from a control connection | Every registered operation's descriptor, sorted by name then version, with its input and output schemas; both front doors build their lists from it ([decision 0008](../docs/decisions/0008-cli-and-mcp-server.md) rule 11) |
| `daemon.shutdown` | a control connection, or the only `read_write` session open | Stops the daemon after in-flight requests finish (at most 10 s), ending every session of every project |
| `studio.probe` | read-only | Studio's MCP server, the contract check, the open Studios and which `studio.*` operations are ready; with a `studio_id`, that Studio's build, place and fixture marker ([decision 0007](../docs/decisions/0007-studio-adapter.md) rule 12), read in that Studio's edit turn, since it runs Luau ([decision 0014](../docs/decisions/0014-several-agents-at-once.md) rule 4) |
| `studio.read` v2 | read-only | One instance's properties by dot path in a named Studio, with its revision; records the baseline writes are checked against. Lists each property that changed since this session last read or edited the instance (0014 rule 8), with its value before and after (`changed_properties`), or since a named `since_revision` (`since_revision_unknown` when this daemon run no longer holds it) ([decision 0011](../docs/decisions/0011-property-level-conflicts.md) rule 11). v1 is gone |
| `studio.set_properties` v2 | `read_write` | Sets properties of one instance read in this run; `stale_revision` if anyone, another agent included, changed a property it sets since `expected_revision` (left out: since this session last read or edited the instance, 0014 rule 7), otherwise written on the current revision with a warning naming what else changed, and `rebased_from` if the request named the older one (`conflict_scope` `"instance"` stops on any change; decision 0011 rules 5–10); per-property `synced` or `verified`; a script's `Source` or `LinkedSource` is refused (`permission_denied`): `sync.write_script` changes a script through its file. Waits its turn behind the other live edits in that Studio, at most 20 s (0014 rules 4 and 5). v1 is gone |
| `studio.run_tests` | `read_write` | Runs the open fixture copy's own unit tests in a playtest and stops it: `pass`, `fail` or `not_run`, with each test's name and failure message. `permission_denied` in any place that isn't a local `fixture-run-*` copy; `capability_unavailable` (`playtest_running`) while Studio is already playing, which it leaves alone; says so when it can't confirm the playtest stopped. It takes its turn like a live edit, waits up to 5 s for the calls to that Studio that are out, and other operations in that Studio wait while it runs (0014 rule 4); a daemon asked to stop ends it first. Takes no revision. Changes nothing in the place, so it reports no change and nothing as verified ([decision 0013](../docs/decisions/0013-second-agent-client.md) rules 2–5) |
| `sync.status` v2 | read-only, project session only | The Studio instances the adapter tracks in this daemon run (for one `studio_id`, or all), each with its current revision and the properties its baseline holds; and the scripts section: the sync tool and mapping source, Git `HEAD`, and each mapped script file (at most 500) with its revision, Git state and the state `sync.check` or `sync.write_script` last saw while the file is unchanged (`changed_since_last_check` once it isn't). Never calls Studio and never reports anything as verified ([decision 0009](../docs/decisions/0009-script-sync.md) rule 11). Also the instances in doubt and the lost writes, with the daemon's run and start time: this daemon run only ([decision 0010](../docs/decisions/0010-conflict-and-reconnect.md) rule 21). And `unknown_outcomes`: how many changes of the last 7 days were never confirmed and aren't marked stale since, with the newest 5 evidence IDs. These outlive a daemon restart; the field is left out, with a warning, when the count would be incomplete. For them it reads `.betterstudio/evidence.db`, where it may also save the records of changes another daemon run left without an outcome ([decision 0012](../docs/decisions/0012-evidence-store.md) rule 12). v1 is gone |
| `asset.import` | `read_write` | A tool. Builds a `.glb` file from inside the roots as one new local model in an open test place (`fixture-run-*`, Edit), then reads it back: `verified` only when names, parents, positions, sizes, triangles, collision and materials match the file; otherwise what landed, is missing or differs. Prepare calls, then one add that never waits; it holds that Studio's edit turn throughout, at most 120 s. Refuses a taken name, a mesh Studio can't hold and `expected_revision`. A lost answer is settled by reading, never by sending again. Can be cancelled until it starts to send the add; after that it finishes, and says what is there or that nobody can tell (an amendment of [decision 0017](../docs/decisions/0017-cancelling-a-tool.md) that Rik accepted on 2026-12-24). Uploads nothing ([decision 0018](../docs/decisions/0018-local-model-build.md)) |
| `asset.check` | read-only | A tool. Compares a model `asset.import` built with its file, as it is in Studio now: `matches`, `differs`, `empty` (after the place was saved and reopened) or `not_there`. A list over 20 long is cut in the answer, and the saved file has all of it. Runs Luau, so it takes that Studio's edit turn |
| `asset.import_by_hand` | read-only | A tool. For a prop to keep, which a person imports with Studio's own importer: `approval_required` without their yes for this version of this file (`betterstudio asset approve-upload`, no operation), then the steps, then what arrived, told by the name of the approved copy and by asset IDs that weren't in the place before. Only `done: true` means it is there. Uploads nothing, and changes nothing in the project or the place; it notes what became of the yes in `.betterstudio/imports/` in the person's home folder ([`docs/upload-by-hand.md`](../docs/upload-by-hand.md)) |
| `evidence.list` | read-only | The project's evidence records from `.betterstudio/evidence.db`, newest first (filters `file`, `result`, `limit` 1 to 200, default 20), each with its stale mark when it has one. A record this version can't read is left out, with a warning. Reads only the store; never says a record is current ([decision 0012](../docs/decisions/0012-evidence-store.md) rules 10, 14). CLI `evidence list`, MCP tool `evidence` |
| `evidence.inspect` | read-only | One record by ID, looked at again: the files it tested are hashed, each Studio instance is checked with at most one `inspect_instance`; the answer is `current`, `stale` (the mark is saved) or `unconfirmed`. No `execute_luau`; changes nothing in the project or the place (rule 11, 14). CLI `evidence inspect`, MCP tool `evidence` |
| `knowledge.lookup` | read-only | Up to 20 exact Roblox API names in this computer's snapshot of Roblox's reference: signature, security, inheritance, deprecation and source, or that a name is misplaced or isn't there ([`knowledge/`](../knowledge/README.md)). `capability_unavailable` without a snapshot it can trust. Never downloads |
| `knowledge.search` | read-only | A plain question: passages of the accepted docs that share its words, each with source and date or Studio build, what BetterStudio measured itself, and where sources are known to disagree. Says so when nothing fits. Refuses and downloads as `knowledge.lookup` does |
| `knowledge.read` | read-only | A page that `knowledge.search` found, a part at a time |
| `knowledge.check` | read-only | One Luau script, by its path in the project or as text (1 MB at most): which uses of Roblox's API are mistakes or outdated by the snapshot, and which the text can't settle. `kind` says what kind of script it is, where the file's name doesn't. Never runs the script. Reads it in a program of its own, for 4 s at most, and can be cancelled as a [tool](../toolkit/README.md) can, though it is in `knowledge`. Refuses and downloads as `knowledge.lookup` does |
| `sync.check` | read-only | Each mapped script file's state against the named Studio: `integrated`, `synced` (with `disabled`, `wrong_class` or `wrong_run_context`), `written`, `studio_differs`, `missing_in_studio`, `unmapped` or `not_checked`, with revisions and Git state; per script one `script_read`, one `inspect_instance` and one `search_game_tree`, no `execute_luau` (rules 7, 8, 11) |
| `sync.read_script` | `read_only` | Both sides of one mapped script: the file's text and revision, Studio's text and text revision (`studio:sha256:…`), and whether they are equal, behind, differ or one is missing; no `execute_luau` ([decision 0010](../docs/decisions/0010-conflict-and-reconnect.md) rule 7) |
| `sync.write_script` v2 | `read_write` | Writes one script file inside the roots (atomic, checked against `expected_revision` and against Studio first, or against `expected_studio_revision` to write past a Studio edit the agent has read, decision 0010 rule 8), then waits up to `wait_seconds` (default 10, at most 30) for the sync tool to carry it into Studio: `synced` with an acknowledgement readback, then the integration check; if Studio hasn't got it by then, `partially_applied` with `timeout`. One write at a time per file (0014 rule 9): one whose turn doesn't come within 10 s is `failed` with `timeout`, `file_turn`, and nothing is written. One whose file is changed again before Studio got the text is `partially_applied` with `file_changed` (rule 10). If BetterStudio had Studio for a test run all the time the check may take, nothing is written (`studio_busy`, [decision 0013](../docs/decisions/0013-second-agent-client.md) rule 4). Never writes Studio itself and never reports `verified` (rule 9) |

The `studio.*` operations go through the daemon's one Studio adapter (`adapters/studio/`). Studio's MCP server starts on the first `studio.*` request, never at daemon start, and stops with the daemon, which confirms it exited before removing its socket. `BETTERSTUDIO_STUDIO_MCP` replaces the server's launch command (tests point it at a fake server).

### Several agents at once

Each session counts as one agent ([decision 0014](../docs/decisions/0014-several-agents-at-once.md)):

- **Reads run side by side.** None waits for another call, a live edit included. Only a test run in the same Studio (`studio.run_tests`) holds them up, until its playtest is over.
- **Live edits in one Studio take turns**, first come first served (`src/turns.rs`). An operation that runs Luau in a place, or takes a Studio over, starts with `ctx.edit_turn(studio_id)?`, keeps what it gets until it has read its result back, and adds that turn's `warning()` to its own. The call returns the error to report when the turn doesn't come: nothing was sent.
- **Script writes take turns per file** the same way, inside `sync.write_script` (`ScriptMemory::file_turn`).
- **Each session has its own baseline** (`Session::revisions`): the revision it was last given for each instance. An edit is matched to it with `StudioAdapter::arrive` **before** it waits for its turn, so what lands during the wait counts as a change. A session whose `hello` says `reopened` replaces a broken one, so its edits that name no revision need a read of its own first.

[`docs/setup.md`](../docs/setup.md) says what people and agents see of this.

## Clients

Don't talk to the daemon by hand. The CLI and its MCP server ([`sdk/cli/`](../sdk/cli/README.md)) are the real front doors; both build on `betterstudio_sdk::client`, which connects, sends the `hello` and reads results with a timeout. Only the CLI opens control connections. `connect`, `daemon start` and `mcp` start the daemon when none is running.

## Tests

```sh
cargo test -p betterstudio-core --locked                       # everything
cargo test -p betterstudio-core --locked channel::             # the channel, in-process
cargo test -p betterstudio-core --locked --test daemon lifecycle_   # the real binary: start, stop, refusals
cargo test -p betterstudio-core --locked --test daemon e2e_         # two clients on one daemon
cargo test -p betterstudio-core --locked --test studio              # studio.* through the daemon, on a fake Studio server
cargo test --workspace --locked --test several_agents               # several agents at once: turns, baselines, a storm of five agents (decision 0014)
cargo test --workspace --locked --test conflict_reconnect           # Phase 1's disconnect and conflict tests, C1–C6 and R1–R10 (decision 0010 rule 23)
```

`--features test-support` (on for this crate's own tests and the CLI's) also builds a test-only hook that cuts a session's connection around one request (`BETTERSTUDIO_TEST_CUT=<operation>:after|during`), for the front doors' resend tests; no shipped daemon has it.

`BETTERSTUDIO_STORM_SEED=<n>` runs the storm in `several_agents` with one seed of your own.

A real Studio, a killed `StudioMCP`, a reopened place, Rojo, Claude Code and two agents at once are checked by hand with [`LIVE.md`](LIVE.md).

`channel::windows::` tests run only on Windows and `channel::unix::` tests only on macOS and Linux; CI runs both.
