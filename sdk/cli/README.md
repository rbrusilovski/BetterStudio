# betterstudio-cli

The `betterstudio` command: BetterStudio's CLI front door to the core daemon, for people and for any coding agent that reads machine-readable results (roadmap 1.4, spec §13.3, §26).

What it does, which commands only read and which change something, its JSON output and its exit codes are set by [decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md). Code both front doors share lives in `betterstudio_sdk::frontdoor`; this crate holds argument parsing, rendering, starting the daemon (`daemon::ensure_daemon`) and `connect`'s `init`.

`betterstudio --help` lists every command under "Read-only" or "Changes something", with the exit codes. In short:

| Command | Kind | Starts the daemon? |
|---|---|---|
| `doctor` | read-only | never |
| `sync status` | read-only | never |
| `daemon status` | read-only | never |
| `op list`, `op describe <name>` | read-only | never |
| `op run <name>` | read-only; changing with `--write` | never |
| `connect` | changing: may write `.betterstudio/` (only with `--init` or a yes) | if none is running |
| `daemon start`, `daemon stop`, `daemon run` | changing | `start` and `run` do |

Every command takes `--json` and then prints exactly one JSON value on stdout: the daemon's result envelope for `op run` and `sync status`, otherwise an object whose schema is in [`sdk/schemas/`](../schemas/).

An auto-started daemon logs to `daemon.log` beside its socket (macOS, Linux) or in `%LOCALAPPDATA%\BetterStudio\` (Windows); stop it with `betterstudio daemon stop`.

## Tests

`cargo test -p betterstudio-cli --locked` runs the built `betterstudio` against a daemon on its own `BETTERSTUDIO_DAEMON_ADDR` per test, with the fake Studio MCP server (`betterstudio-cli-fake-studio-mcp`, built from the adapter's test source behind the `test-support` feature) in place of Studio. Nothing here starts the real `StudioMCP`. Each test stops what it started and checks the address no longer answers. Named pipes, Windows process flags and the macOS socket paths are proven by CI's Windows and macOS jobs.
