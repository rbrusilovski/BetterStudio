# betterstudio-cli

The `betterstudio` command: BetterStudio's CLI front door to the core daemon, for people and for any coding agent that reads machine-readable results (roadmap 1.4), and `betterstudio mcp`, its MCP server for agents such as Claude Code (roadmap 1.5; spec §13.2, §13.3, §26).

What it does, which commands only read and which change something, its JSON output and its exit codes are set by [decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md). Code both front doors share lives in `betterstudio_sdk::frontdoor`; this crate holds argument parsing, rendering, starting the daemon (`daemon::ensure_daemon`, and `daemon::ensure_session` for the MCP server), `connect`'s `init` and the MCP server (`src/mcp/`).

Install it with `cargo install --path sdk/cli --locked` from the repo root (see [`docs/setup.md`](../../docs/setup.md)).

`sync status` prints the project's script sync (the sync tool, each mapped script file with its revision, Git state and the state last seen while the file is unchanged), the Studio instances the daemon tracks, and what it isn't sure about: instances in doubt (with the `studio.read` that settles each) and lost writes, for the running daemon only. When changes of the last 7 days were never confirmed, before a daemon restart too, it adds `<n> change(s) never confirmed: run "betterstudio evidence list --result inconclusive"`. It never calls Studio. `sync map` declares a folder Roblox Studio's Script Sync keeps in step with a Studio instance: it checks the folder with core's path check, warns when the folder isn't named after the instance (Script Sync creates that folder inside the one you pick), refuses a mapping the loader would refuse (overlapping folders, or a Studio path already mapped, compared without case) and a `sync.json` that names Rojo, and asks before writing. `sync.check`, `sync.read_script` and `sync.write_script` are run with `op run` (`--write` for the write; `op run` speaks the newest version the daemon lists unless `--version` says otherwise; a timeout waiting for the sync tool is `partially_applied`, exit 4; a conflict exits 6, its `details` a conflict report whose `next` names `sync.read_script`). See [`docs/setup.md`](../../docs/setup.md) for setting up script sync.

`skills check <folder>` checks a skill package for whoever writes it ([decision 0019](../../docs/decisions/0019-skill-package-and-lock.md)): its files, `skill.toml`, `licenses.json`, token limits and the operations its pages name. It names the file, line and field of what is wrong and exits 2. Of the package's own text it prints only the ID and version, and in a refusal the paths of files whose names a package may have. It needs no daemon.

`skills list`, `skills inspect <id>`, `skills install <id> [--version V]`, `skills update <id>[@V]…`, `skills rollback <id>…` and `skills remove <id>` run the daemon's operations of the same names, so an agent gets the same answers over MCP. `list` shows each skill of the project with its state and, if it can't be used, why and what to do, then the skills that could be installed. `inspect` adds what the skill needs, conflicts with, may run and draws on, never its pages. `install` writes the exact version and checksum to `betterstudio.lock.json`, which belongs in Git. On a second computer the same command puts back exactly those files. `update` changes the skills it names to other versions in one step, and `rollback` goes back to the versions before that. Both are refused, and change nothing, if a version doesn't fit the other skills or the project's own changes in `betterstudio.overrides/`, which BetterStudio never writes. `--dry-run` says what would happen. Ways a skill can stop: [`toolkit/skill-store`](../../toolkit/skill-store/README.md).

`skills use <id>` starts a use of a skill and prints its entry page, `skills read <use> <path>` prints another part, and `skills report <use>` says what each page and each tool's answers cost. A use keeps its versions while others update the skill, and has token limits. `skills run <use> <tool> --input '{…}'` runs a tool that the skill declared and gives the tool's own answer, with the skill's name and version. `skills run-change` does the same for a tool that changes something. Nothing starts if the skill didn't declare the tool, or something that the tool needs or changes. `skills index --write` puts the list of the project's skills in its `AGENTS.md`, for agents without the MCP server, and later changes keep that list up to date.

**`skills install --folder <folder>` is for a person.** It shows what the package says it needs, may run and may change, and asks for a yes, which is a number that only the question shows. The yes is kept for that exact package on that computer. It needs a terminal for its input and everything it says, and has no option that says yes, so an agent that runs commands without one is refused (exit 5). It is no operation, so MCP doesn't have it. It doesn't use the daemon. **`skills update --folder <folder>`** does the same for another version of a skill of the project's own.

`evidence list [--file PATH] [--result RESULT] [--limit N]` prints the project's saved evidence records, newest first, one line each, with what it is about (the file's path, or the instance's Studio path and the property) and `stale` where a record is marked; it reads only the store and never says a record is current. A warning says how many records this version can't read, if any. `evidence inspect --id ID` prints one record (result, kind, time, operation, each check, each tested revision; its ID is in the text of the change's `op run` result) and then looks at the file and Studio again: `Now: CURRENT`, `Now: STALE (reason)` or `Now: UNCONFIRMED (reason)`. Both call the daemon's `evidence.list` and `evidence.inspect` (decision 0012 rule 14), never start the daemon, and change nothing in the project or the place; an unknown ID exits 2, no daemon 3, an unusable store or a record this version can't read 1. The records come from a file that travels with the project folder, so their control and invisible characters are printed as `\u{…}`. The MCP server has the same operations in a read-only tool, `evidence`, after `project`.

`betterstudio --help` lists every command under "Read-only" or "Changes something", with the exit codes. In short:

| Command | Kind | Starts the daemon? |
|---|---|---|
| `doctor` | read-only | never |
| `sync status` | read-only | never |
| `evidence list`, `evidence inspect --id ID` | read-only | never |
| `knowledge status`, `knowledge changes`, `knowledge leaks` | read-only: this computer's copy of the accepted Roblox docs, what an update that waits would change, and whether text from it got into a repository ([`knowledge/`](../../knowledge/README.md)) | never |
| `knowledge lookup <name>...` | read-only: exact Roblox API names in that copy, the same answer as `knowledge.lookup`; needs no daemon and no project | never |
| `knowledge search <question>`, `knowledge read <page>` | read-only: passages of that copy for a plain question, with our own findings, and a page of it, the same answers as `knowledge.search` and `knowledge.read`; need no daemon and no project | never |
| `knowledge check <file>` | read-only: made-up, misplaced and outdated Roblox names in one Luau script by that copy, and names that this kind of script may not use (`--kind`, where the file's name doesn't tell it), the same answer as `knowledge.check`; never runs it, needs no daemon and no project. Exits 0 whatever it finds, and 1 when it wasn't done after 4 s or broke down | never |
| `daemon status` | read-only | never |
| `op list`, `op describe <name>` | read-only | never |
| `tool list`, `tool describe <name>`, `tool run <name>` | the same as `op`, for tools only; `tool run` changes something only with `--write` (`asset.import`) | never |
| `skills check <folder>` | read-only | never |
| `skills list`, `skills inspect <id>`, `skills use <id>`, `skills read <use> <path>`, `skills run <use> <tool>`, `skills report <use>` | read-only | never |
| `skills run-change <use> <tool>` | changing: what the tool changes, such as the open place | never |
| `skills index` | read-only; with `--write` it writes the list of skills in the project's `AGENTS.md`. Needs no daemon | never |
| `skills install`, `skills update`, `skills rollback`, `skills remove <id>` | changing: writes `betterstudio.lock.json` and `.betterstudio/skills/`, and with `--folder` the person's own list of approvals | never |
| `op run <name>` | read-only; changing with `--write` (a `daemon.*` operation only if read-only: stop the daemon with `daemon stop`) | never |
| `connect` | changing: may write `.betterstudio/` (only with `--init` or a yes) | if none is running |
| `sync map <dir> <studio-path>` | changing: writes only `.betterstudio/sync.json` (only with `--yes` or a yes) | never |
| `blender use <program>` | changing: the person chooses which Blender the tools run; asks in a terminal, with no `--yes` and no `--json` | never |
| `asset approve-upload <file>` | changing: the person says yes to importing one file into Studio by hand, which uploads it to Roblox; writes only `.betterstudio/imports/` in their home folder; asks in a terminal, with no `--yes` and no `--json`; `--take-back` ends an earlier yes for the file instead ([`docs/upload-by-hand.md`](../../docs/upload-by-hand.md)) | never |
| `daemon start`, `daemon stop`, `daemon run` | changing | `start` and `run` do |
| `knowledge fetch`, `use`, `discard`, `back`, `remove-engine-data` | changing: only the knowledge snapshots, outside every project; `fetch` uses the internet, and its update waits until `use` | never |
| `mcp` | changing: its client may change Studio (unless `--read-only`) | if none is running |

Every command takes `--json` and then prints exactly one JSON value on stdout: the daemon's result envelope for `op run`, `sync status` and `evidence`, for `knowledge lookup`, `search`, `read` and `check` that operation's output (`op describe knowledge.lookup` has the schema), otherwise an object whose schema is in [`sdk/schemas/`](../schemas/).

## Exit codes

Every command but `daemon run` ends with one of these (decision 0008 rule 6). A code never changes meaning once 0008 is accepted.

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | failed for another reason: `timeout`, `cancelled` (a tool that Ctrl-C or the daemon's stop ended, [decision 0017](../../docs/decisions/0017-cancelling-a-tool.md)), `internal`, a file that couldn't be written |
| `2` | the request is wrong: bad arguments or `--input`, not a project, `invalid_request`, `unknown_operation`, `unsupported_version`, `path_outside_project` |
| `3` | the daemon isn't running or can't be reached: nothing was sent, or a read-only operation's connection broke |
| `4` | the outcome needs a readback: `partially_applied`, a change `unknown`, or an `op run --write` of a changing operation whose connection broke or timed out after it was sent (it may have applied; the CLI never sends it again, and the message names the read that settles it, built from the request: `studio.read` for a property write, `sync.check` for a script write, `studio.probe` for a test run, which shows whether the playtest is still going) |
| `5` | refused: `permission_denied` or `approval_required` (such as a changing operation without `--write`, or a changing `daemon.*` operation through `op run`) |
| `6` | conflict: `stale_revision` |
| `7` | Studio, or something else it needs, isn't available: `not_connected`, `capability_unavailable` (also `knowledge lookup`, `search`, `read` and `check` without a usable knowledge snapshot), or a remembered Studio it no longer knows |
| `8` | `doctor` found something not ready |
| `9` | `op run studio.run_tests`: the tests ran and at least one failed, or none ran ([decision 0013](../../docs/decisions/0013-second-agent-client.md) rule 7) |

`daemon run` is the daemon itself and exits like `betterstudio-daemon`: 0 stopped, 1 couldn't start, 3 already running. `mcp` exits 0 when its client closes stdin.

## The MCP server

`betterstudio mcp [--project <folder>] [--read-only]` is an MCP server over stdin and stdout only (no network listener), for an MCP client to start as a child process (decision 0008 rules 12–14). It is the same server for every client, but only Claude Code has run it so far. [`docs/setup.md`](../../docs/setup.md) has the steps for Claude Code, Codex, GitHub Copilot CLI and any other, each read in that client's own documentation. Pass `--project` so it doesn't depend on the folder the client starts it in.

- It answers `initialize` or `server/discover` without waiting for the daemon (at most 2 s, for a look at the project's skills), then opens **one daemon session** for its lifetime, `read_write` unless `--read-only`, never above the project's `max_access`, and starts the daemon if none answers. The first tool list waits at most 12 s for that and then says why it can't be given; later ones are answered at once, also while a call runs ([decision 0013](../../docs/decisions/0013-second-agent-client.md) rule 10). A daemon from before an update is named in the notes on stderr. The session carries the client's own name and version, so `betterstudio daemon status` shows which agents are connected (rule 8). It is one agent to the daemon, with its own baseline ([decision 0014](../../docs/decisions/0014-several-agents-at-once.md) rule 6); subagents that share the server share it. If the connection breaks, the next call opens a new session, whose `hello` says `reopened`: what the agent had read is gone with the old one, so the daemon asks it to read an instance again before an edit that names no revision (0014 rule 11). A read is sent once more on the new session. A change is sent with an idempotency key (the agent's, or one the server makes): if its connection breaks or no answer comes within the operation's deadline plus 10 s, the server opens a new session and compares the `welcome`'s `daemon_run`. The same daemon run gets the same request with the same key and answers with the first result (waiting while it still runs); a restarted daemon is never sent it: the answer is `not_connected`, outcome unknown, with a read of what is there now in `details.readback` (decision 0010 rule 19).
- It **never opens a control connection**, so it can't stop the daemon; `daemon.shutdown` is in no tool.
- stdout carries only MCP messages; its notes go to stderr, without inputs, Studio's text or paths.
- Its **instructions** put the rules an agent must not get wrong in the first 512 characters, all that Codex promises to read; some clients read none (rule 9), so the tool descriptions repeat them. After the rules they name the project's skills that are ready, with when to use each, so an agent finds a fitting one before it picks a tool ([decision 0019](../../docs/decisions/0019-skill-package-and-lock.md) rule 11). Those that aren't ready are only counted. The list is as the session starts, and takes at most 350 tokens.

Its tools, built from `daemon.operations` when the session opens:

| Tool | Operations | Hints |
|---|---|---|
| `project` | `daemon.status`, `project.info`, `sync.status`, `sync.check`, `sync.read_script` | read-only |
| `evidence` | `evidence.list`, `evidence.inspect` ([decision 0012](../../docs/decisions/0012-evidence-store.md) rule 14) | read-only |
| `scene_read` | `studio.probe`, `studio.read` | read-only |
| `scene_change` | `studio.set_properties`, `asset.import`: builds a model file as a new local model in a test place ([decision 0018](../../docs/decisions/0018-local-model-build.md)), `skills.run_change`: runs such a tool for a skill | not read-only, destructive, not idempotent |
| `script_change` | `sync.write_script`: writes a script file in the project, then waits for the person's sync tool to carry it into Studio ([decision 0009](../../docs/decisions/0009-script-sync.md) rule 14) | not read-only, destructive, not idempotent |
| `test_run` | `studio.run_tests`: runs a fixture copy's own unit tests in a playtest and stops it ([decision 0013](../../docs/decisions/0013-second-agent-client.md) rules 2–6) | not read-only, not destructive, not idempotent |
| `skills` | `skills.list`, `skills.inspect`, `skills.use`, `skills.read`, `skills.run`, `skills.report`; a skill's page comes as text alone, with no `structuredContent` ([decision 0019](../../docs/decisions/0019-skill-package-and-lock.md)) | read-only |
| `skills_change` | `skills.install` and `skills.update`, only of skills that come with BetterStudio, `skills.rollback` and `skills.remove` | not read-only, destructive, not idempotent |
| `knowledge` | `knowledge.lookup`: exact Roblox API names in this computer's copy of the reference; `knowledge.search`: a plain question; `knowledge.read`: a page it found; `knowledge.check`: a script's Roblox names ([`knowledge/`](../../knowledge/README.md)) | read-only |
| `tools` | every read-only tool ([`toolkit/README.md`](../../toolkit/README.md)) | read-only |
| `describe_operation` | any of the above: its full descriptor and schemas | read-only |

Every tool is closed-world (`openWorldHint: false`). A family tool that only reads takes `{ "operation", "input" }`. The others also take `"dry_run"?`, `"expected_revision"?` and `"idempotency_key"?`, but `test_run` neither a revision nor a key (decision 0013 rule 5), and `skills_change` no revision.

Every agent pays for this list and the instructions at the start of every session, so they are short ([decision 0019](../../docs/decisions/0019-skill-package-and-lock.md) rule 11). A description has the rules an agent must not get wrong, says once for the family whether it changes anything, what it needs and how long it may take, and gives a few words for each operation. Those words are in `src/mcp/tools.rs` (`WORDS`); an operation that isn't there gets the first sentence of its own description. The rest is in `describe_operation`. A test holds the size. A `studio_id` an operation requires, and `sync.check`'s, `sync.read_script`'s and `sync.write_script`'s optional one, is filled from `.betterstudio/studio.json` as the CLI fills it, also in the input of a tool that a skill runs. The result's `structuredContent` is the same envelope `op run --json` prints, its text the CLI's summary, and `isError` is true exactly when the status is `failed`. An operation a family doesn't hold is a protocol error naming the ones it does.

An auto-started daemon logs to `daemon.log` beside its socket (macOS, Linux) or in `%LOCALAPPDATA%\BetterStudio\` (Windows); stop it with `betterstudio daemon stop`.

## Tests

`cargo test -p betterstudio-cli --locked` runs the built `betterstudio` against a daemon on its own `BETTERSTUDIO_DAEMON_ADDR` per test, with the fake Studio MCP server (`betterstudio-cli-fake-studio-mcp`, built from the adapter's test source behind the `test-support` feature) in place of Studio. Nothing here starts the real `StudioMCP`. Each test stops what it started and checks the address no longer answers. Named pipes, Windows process flags and the macOS socket paths are proven by CI's Windows and macOS jobs.

The MCP tests (`tests/mcp.rs`) start the built `betterstudio mcp` with `rmcp`'s own client over the child's stdio, as a real client would, plus one raw JSON-RPC session that parses every stdout line. `tests/equivalence.rs` runs every operation the MCP server exposes both ways against one daemon and compares the envelopes (decision 0008 rule 14); it fails if an exposed operation has no comparison. `tests/agent_loop.rs` runs Phase 1's loop (test, read, fix, test again) as three scripted clients on one daemon, each seeing no more than what Codex, Claude Code or a shell shows its model, and holds the tool list to Codex's limits (decision 0013 rules 1 and 9). `tests/reconnect.rs` is the front doors' half of Phase 1's disconnect and conflict tests (decision 0010 rule 23, F1–F8, and the same for a test run): it cuts a daemon connection with the daemon's test-only hook (`BETTERSTUDIO_TEST_CUT`, compiled only with `test-support`) or kills and restarts a daemon, and checks nothing is applied twice. `tests/tools.rs` runs a test-only tool, `test.tool`, from the CLI and the MCP server and compares the envelopes; its program (`betterstudio-cli-stubborn`) can refuse to stop and start a second program. `tests/several_agents.rs` runs two MCP servers and a CLI command on one daemon and one Studio (decision 0014). A real MCP client and a real Studio are checked by hand with [`LIVE.md`](LIVE.md), and the loop with two real agents with [`LIVE-LOOP.md`](LIVE-LOOP.md).
