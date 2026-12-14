# betterstudio-core

The BetterStudio core: the local daemon, its operation registry, sessions, permissions, project identity and path scoping (spec §26, decision [0006](../docs/decisions/0006-core-daemon-and-channel.md)).

## Running the daemon

```sh
cargo run -p betterstudio-core --bin betterstudio-daemon -- run
```

It runs in the foreground, logs to stderr and stops on Ctrl-C, on SIGTERM (macOS, Linux) or when a `read_write` session sends `daemon.shutdown`. One daemon serves every project of one OS user. `betterstudio-daemon --help` prints the usage.

Exit codes: `0` stopped cleanly, `1` couldn't start (unsafe socket folder, address too long, bind failed, bad arguments, or the address held by another user), `3` another daemon of this user already answers at the address. On macOS and Linux a socket folder, socket file or listener that belongs to another user is logged as "held by another user" with exit `1`.

## Where it listens

Only the current OS user can connect (0006 rule 3). Clients check the other way too: `betterstudio_sdk::client` refuses to send anything unless the socket's folder is the user's own with mode 0700 and the listening process runs as the same user (macOS, Linux; the Windows check of the pipe server's SID isn't built yet).

| OS | Address |
|---|---|
| Linux | `$XDG_RUNTIME_DIR/betterstudio/daemon.sock`, or `/tmp/betterstudio-<uid>/daemon.sock` when `XDG_RUNTIME_DIR` isn't set |
| macOS | `$TMPDIR/betterstudio/daemon.sock`, or `/tmp/betterstudio-<uid>/daemon.sock` when `TMPDIR` isn't set |
| Windows | the named pipe `\\.\pipe\betterstudio-<SID>`, where `<SID>` is the current user's SID |

`BETTERSTUDIO_DAEMON_ADDR` replaces the address, for the daemon and for clients: a socket path on macOS and Linux, a full pipe name (`\\.\pipe\…`) on Windows. On Unix the socket's folder must be the user's own with mode 0700; the daemon creates it if it is missing, and holds a lock on `<socket name>.lock` there (`daemon.sock.lock`) while it runs, so two daemons starting at once can't both take the address.

On Windows, SDK clients (`betterstudio_sdk::client`) need `BETTERSTUDIO_DAEMON_ADDR` set to the daemon's pipe name for now: the default pipe name holds the user's SID, which the SDK can't read until it has a Windows API dependency, and adding `windows-sys` to the SDK is waiting on a decision. The daemon computes the default pipe name itself.

The channel carries newline-delimited JSON: a `hello` (schema `sdk/schemas/channel-hello.schema.json`), the daemon's `welcome` or `refused` (`channel-welcome.schema.json`), then request and result envelopes (decision 0005), at most 16 MiB per frame. The `welcome` lists the project's roots outside its folder in `roots_outside_project`; a client shows them to the person, since a project file from someone else's repository chooses them.

## Operations

| Operation | Access | What it does |
|---|---|---|
| `daemon.status` | read-only | The daemon's version, envelope version, open session count and uptime |
| `project.info` | read-only | The session's project ID, its roots, the session's access and the project's `max_access` |
| `daemon.shutdown` | `read_write` | Stops the daemon after in-flight requests finish (at most 10 s), ending every session of every project |

## Clients

Don't talk to the daemon by hand. The CLI (roadmap 1.4) and the MCP server (1.5) are the real front doors; both build on `betterstudio_sdk::client`, which connects, sends the `hello` and reads results with a timeout. 1.2 adds no CLI commands and no auto-start.

## Tests

```sh
cargo test -p betterstudio-core --locked                       # everything
cargo test -p betterstudio-core --locked channel::             # the channel, in-process
cargo test -p betterstudio-core --locked --test daemon lifecycle_   # the real binary: start, stop, refusals
cargo test -p betterstudio-core --locked --test daemon e2e_         # two clients on one daemon
```

`channel::windows::` tests run only on Windows and `channel::unix::` tests only on macOS and Linux; CI runs both.
