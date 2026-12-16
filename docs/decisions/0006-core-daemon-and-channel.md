# 0006. Core daemon: channel, sessions and project identity

- **Status:** accepted (by Rik, 2026-12-14)
- **Date:** 2026-12-14
- **Proposed by:** Rik
- **Roadmap IDs:** 1.2 (shapes 1.4, 1.5 and F.2)
- **Supersedes:** none
- **Amended 2026-12-16 by [0008](0008-cli-and-mcp-server.md) rule 3 (accepted by Rik, 2026-12-16):** rule 4's "Only a tool the person runs opens one: the CLI's `daemon stop` (1.4)" now covers more CLI commands. They open a control connection because they need no project: `doctor`'s daemon checks, `daemon start`, `daemon stop`, `daemon status`, the CLI's auto-start poll, `op list`, `op describe`, and `op run` of a read-only `daemon.*` operation. `op run` refuses every changing `daemon.*` operation, even with `--write`, so `daemon stop` is still the only command that changes anything over one. The MCP server and any other agent front door still never open one. The edited sentence in rule 4 is marked.

## Context

Roadmap 1.2 asks for a "local daemon with project identity, sessions, permissions and paths scoped to the project roots". Decision 0003 rule 7 makes the core one long-running local daemon and asks for a record, written at the start of 1.2 and accepted before 1.4 (CLI) and 1.5 (MCP server) are built, that decides the channel clients use, who may connect, one daemon per user or per project, and the lifecycle: who starts and stops it, and what `doctor` reports when it isn't running. This is that record.

Inputs:

- **Spec §13.1:** bootstrap resolves "project, session, Studio build, connection status and permissions". **§13.2:** onboarding writes configuration "only with permission". **§13.3:** one set of typed operations behind the CLI and MCP, whose descriptions give "cost, expected duration class, side effects, permissions and whether an interactive editor is needed"; the generic runner validates input before dispatch; CLI and MCP produce equivalent results. **§13.6:** scoped project paths, reject traversal outside configured roots, separate approval for uploads, publishing and irreversible changes. **§23:** "Multiple external agents may connect to the same local service. Give each a session ID, scope and baseline." **§26:** `core/` owns the local service, registry, permissions and project identity.
- **0003 rule 2** (tokio), **rule 7** (one daemon; messages defined by generated schemas so a client in another language stays possible; leave room for a localhost HTTP endpoint for a Studio plugin, F.2), **rule 8** (agent sessions don't survive a restart; where project data lives is 1.8's call).
- **0004 rule 3** (crates and the MSVC guard) and **rule 4** (one generated schema file per registry entry, checked by the drift test).
- **0005 rule 2** (1.2 decides how long idempotency keys are kept), **rule 10** (the envelope sets no size limit, so this record must cap a frame), **rule 11** (receivers parse with `from_json`; results are validated before sending), and its error codes. This record adds no error code, so `envelope_version` stays `1` (0005 rule 8).

## Decision

An agent follows these rules. Each one is a default Rik or Tay can accept or change on its own.

1. **How many daemons: one per user.** Each OS user runs at most one daemon, and it serves every project that user opens; a session names its project in the handshake (rule 4). Not one per project: 0003 rule 7 gives the daemon the single long-lived connection to Studio's server, and Studio is per user, so a daemon per project would mean several connections to one Studio and no single place to serialise their writes (§23, 1.10).

2. **Channel: a Unix domain socket on macOS and Linux, a named pipe on Windows,** carrying newline-delimited UTF-8 JSON, one frame per line (rule 4). Addresses:
   - **Linux:** `$XDG_RUNTIME_DIR/betterstudio/daemon.sock` when `XDG_RUNTIME_DIR` is set to an absolute path; otherwise `/tmp/betterstudio-<uid>/daemon.sock`.
   - **macOS:** `$TMPDIR/betterstudio/daemon.sock` (`TMPDIR` is a per-user folder such as `/var/folders/xx/…/T/`, about 50 bytes, so the path stays near 75 bytes); otherwise `/tmp/betterstudio-<uid>/daemon.sock`. A socket path must fit `sun_path`: 104 bytes on macOS, 108 on Linux. If the computed path doesn't fit, the daemon refuses to start and says to set `BETTERSTUDIO_DAEMON_ADDR`.
   - **Windows:** `\\.\pipe\betterstudio-<SID>`, where `<SID>` is the current user's SID in string form (`S-1-5-21-…`). A SID holds only letters, digits and hyphens, so it is safe in a pipe name and needs no hash, and it makes the name unique to the user.
   - **Override:** `BETTERSTUDIO_DAEMON_ADDR`, read by the daemon and by clients, replaces the address: a socket path on Unix, a full pipe name (`\\.\pipe\…`) on Windows. Tests use it to run daemons side by side.

   Every message type on the channel (handshake frames, the request and result envelopes) is a Rust type with a schema file generated into `sdk/schemas/` (0003 rule 5, 0004 rule 4), so a client in another language can speak it. The channel is not localhost HTTP and not MCP over streamable HTTP (see Options considered). **F.2**'s localhost endpoint for a Studio plugin can still be added later as a second listener in front of the same dispatcher, with its own authentication (a per-user token, since a TCP port can't tell users apart); nothing in this record has to change for it.

3. **Who may connect: the same OS user only.**
   - **Unix:** the socket's directory is created with mode 0700 and the socket with mode 0600. If the directory already exists, the daemon refuses to start unless it is a real directory (not a symlink), owned by the current user, with mode 0700. On every accept, the daemon reads the peer's credentials (`UnixStream::peer_cred`) and closes the connection without a reply if the peer's UID isn't its own.
   - **Windows:** the pipe is created with a security descriptor whose DACL grants access only to the current user's SID (not the default named pipe DACL, which also lets Everyone and anonymous users read), with `PIPE_REJECT_REMOTE_CLIENTS`, and the first instance with `FILE_FLAG_FIRST_PIPE_INSTANCE`. That flag only stops the daemon from joining a pipe someone else created; it doesn't stop another user from creating the name first and posing as the daemon, so clients check too.
   - **Clients check the server.** Before sending anything, a client checks that what answered is its own user's daemon, and refuses otherwise. **Unix:** the socket's folder must be a real folder owned by the user with mode 0700 (for the default address and for `BETTERSTUDIO_DAEMON_ADDR`), and the peer credentials of the connected socket must carry the user's own UID. **Windows:** the client checks the pipe server's user SID against its own: it gets the server's process ID with `GetNamedPipeServerProcessId`, opens that process with `PROCESS_QUERY_LIMITED_INFORMATION` and reads its token's user SID, then reads the process ID again so a reused ID can't pass. A server whose user can't be read is refused too, since a process of the client's own user can always be read this way. The daemon and clients share this code (`betterstudio_sdk::windows`).

4. **Frames and the handshake.** Each frame is one JSON object on one line, ended by `\n`. A frame may be at most **16 MiB** (16,777,216 bytes, not counting the `\n`). The sequence on a connection:
   1. The client sends one of two first frames:
      - **`hello`**, to open a project session: `type: "hello"`, `protocol_version` (the channel's version, `1`; separate from `envelope_version`), `client` (`name`, `version`), `project_root` (the project folder), `access` asked for (`read_only` or `read_write`), and optionally `scope` (a list of resource references, rule 8).
      - **`control_hello`**, to open a control connection: `type: "control_hello"`, `protocol_version` and `client`, and nothing else (no project, access or scope). A control connection is not a session: it has no project, isn't counted among the open sessions and may run only `daemon.*` operations (rule 8). Only a tool the person runs opens one: the CLI (1.4), for its commands that need no project: `daemon stop`, `daemon start`, `daemon status`, its auto-start poll, `doctor`'s daemon checks, `op list`, `op describe` and `op run` of a read-only `daemon.*` operation; only `daemon stop` sends a change over one. *[Updated 2026-12-16 by decision 0008 rule 3, accepted by Rik. The original text was: "Only a tool the person runs opens one: the CLI's `daemon stop` (1.4)."]* The MCP server (1.5) and any other agent front door never do. It is a separate frame type, not a field of `hello`, so neither frame has fields that only sometimes apply, and a daemon that predates it refuses it as "not a hello".

      A connection that sends neither within 10 seconds is answered `refused` (`invalid_request`) and closed.
   2. The daemon answers a `hello` with **`welcome`**: `type: "welcome"`, `protocol_version`, `session` (a new `SessionId`), `project` (the `ProjectId`), `access` granted, `envelope_version`, `daemon_version`, `max_frame_bytes` and `roots_outside_project` (the project's extra roots outside its folder, for the client to show the person, rule 6). It answers a `control_hello` with **`control_welcome`**: `type: "control_welcome"`, `protocol_version`, `connection` (a new ID for this connection, a `SessionId` in form but not a session), `envelope_version`, `daemon_version` and `max_frame_bytes`; it has no `project`, `session` or `access`, since there are none. Every request on a control connection carries `project: "daemon"` (the request envelope requires one) and `session` set to that `connection` ID. Or the daemon answers **`refused`** (`type: "refused"`, `error`: a 0005 error) and closes: `unsupported_version` for a protocol version it doesn't speak, `invalid_request` for a malformed first frame, a folder with no project file or a clashing project ID (rule 6), and `not_connected` (retriable) once the daemon is stopping (rule 5).
   3. Then the client sends request envelopes and the daemon answers each with one result envelope, in the order the requests arrived (0005). Requests on one connection run one at a time; a client that wants parallel work opens more connections.

   A line that isn't a valid request gets a `failed` result with `invalid_request` (or `unsupported_version` for another `envelope_version`), and the connection stays open. A frame longer than the cap gets a `failed` result with `invalid_request` and then the connection closes, because the daemon can't find where the next frame starts. A result for a request whose `operation` can't be read names the placeholder operation `daemon.unreadable_request`, version 1, since 0005 makes `operation` a required result field.

5. **Lifecycle.**
   - **Start:** in 1.2, someone starts it explicitly with `betterstudio-daemon run`, which runs in the foreground. 1.4's CLI may start it on `connect`; `doctor` never starts it, and reports "not running" when nothing answers at the address.
   - **One instance per address:** a second daemon that finds one of the same user already answering exits with exit code **3**. Other exit codes: **0** clean stop, **1** couldn't start (unsafe directory, address too long, bind failed, or the address held by another user). Where the daemon can tell, an address held by another user is reported as that, with exit 1, never as "already running": on Unix, a socket folder or socket file owned by another user, or a listener whose peer credentials carry another UID; on Windows, a pipe name the daemon can't create, which it then opens as a client and finds served by another user's process (rule 3's check), or which this user isn't allowed to open. A pipe whose every instance stays busy for one second is a busy daemon (exit 3), as on Unix.
   - **One lock per address (Unix):** before it probes, removes or binds anything, the daemon takes an exclusive lock (`File::try_lock`, an `flock`) on `<socket name>.lock` in the socket's 0700 folder (`daemon.sock.lock` for the default address) and holds it for its whole life. A lock held by another process means another daemon is running (exit 3). The OS drops the lock when the process dies, so a crash never leaves it held; the lock file itself is never removed.
   - **Stale socket:** with the lock held, a socket file left by a crash is detected (connecting is refused, `ECONNREFUSED`, or the file is gone, `ENOENT`) and removed before binding. Any other probe result leaves the file alone: a connection that isn't accepted within one second is a busy daemon (exit 3), and another error stops the start (exit 1). On Windows, the named pipe disappears with its process, so there is nothing to clean up.
   - **Stop:** on Ctrl-C, SIGTERM, or `daemon.shutdown` (rule 9) from a control connection (always), or from a `read_write` project session only while it is the only session open on the daemon, of any project (rule 8; Rik, 2026-12-14). Otherwise `daemon.shutdown` from a session gets `permission_denied`, saying how many other sessions are open, with `retriable: true`, and the daemon keeps running. The "only session" check and setting the stop happen under the session table's lock, and from then on the table refuses every new `hello` and `control_hello` (`not_connected`), so a session can't open between the check and the stop, and two sessions can never both find themselves alone. Stopping then stops accepting connections, lets in-flight requests finish for up to 10 seconds, ends every session, and removes the socket file.
   - **What the stop rule is for:** it guards against accidents (an agent stopping the daemon under another agent's work), not attacks. Any process of the same OS user can open a control connection, or simply kill the daemon; rule 3 is what keeps other users out.

6. **Project identity lives in the project folder,** in `.betterstudio/project.json`, so it moves with the folder. Git doesn't carry it: the whole `.betterstudio/` folder is ignored through its own `.betterstudio/.gitignore` (containing `*`), and each clone or worktree runs `init` and gets its own ID:

   | Field | Meaning |
   |---|---|
   | `format_version` | `1`. Any other value is refused |
   | `id` | The `ProjectId` (0005 rule 6), a v4 UUID when BetterStudio creates it |
   | `roots` | Extra roots: folders, relative to the project folder or absolute, that operations may also touch. The project folder itself is always the first root and isn't listed |
   | `max_access` | The highest access level an agent may get on this project: `read_only` or `read_write` (rule 8) |

   Unknown fields are refused. Opening a project fails, each with its own error, when the file is missing (the folder isn't initialised), malformed, has another `format_version`, has an invalid ID, or names an extra root that doesn't exist or isn't a folder. A project file can come from anyone's repository, so a root (the project folder included) is also refused when it is a whole file system (`/`, `C:\`), the user's home folder, or a folder that holds the home folder (such as `/home`, `/Users` or `C:\Users`, or `../..` from a project in the home folder: otherwise a cloned repository's project file could reach every home folder), and on Windows when it is spelled as a UNC or device path (checked before the file system is touched, so Windows never contacts the server a UNC root names). An extra root, as written, must also pass rule 7's Windows checks (so no verbatim `\\?\` path either) and, once its links are resolved, be on a local drive. Extra roots outside the project folder are allowed, but the welcome lists them (`roots_outside_project`, rule 4) so a client can show the person where the project file lets agents reach (1.4). The file is created only by an explicit `init` call, which refuses if one exists and writes through a temporary file and a rename so a crash never leaves half a file. `init` also writes `.betterstudio/.gitignore` containing `*` the same way, before the project file, so the folder ignores itself, this file included; an existing `.betterstudio/.gitignore` is left as it is, since the person may have changed it on purpose. `init` writes nothing outside `.betterstudio/`, so the project's own `.gitignore` is never touched. The folder is ignored as a whole, not committed, because: a committed ID would give every worktree of one game the same ID, and this rule's same-ID refusal would then stop two worktrees being open at once, which §23 asks agents to use; absolute extra roots are specific to one machine; and `roots` and `max_access` taken from someone else's repository are a trust risk, since they choose where agents may reach and how much they may change. Creating it is a write to the user's project, so 1.4's `connect` asks the person first (§13.2); the handshake on a folder without one is refused, never silently initialised. Copying the folder copies the ID: while a session is open on one folder, a handshake for another folder carrying the same ID is refused with `invalid_request`, saying to re-initialise the copy. The ID is stored inside the file, never used as a file or folder name (0005 rule 6). Where evidence and other project data live stays with 1.8 (0003 rule 8); this rule only places the identity file.

7. **Path scoping: one function.** Every path an operation touches goes through `ProjectRoots::resolve`, which returns a checked path inside a root, or the error `path_outside_project` (`invalid_request` for a malformed path: empty, a NUL byte, characters Windows can't hold in a name). Rules:
   - A relative path is relative to the project folder.
   - `..` is resolved by name, before links are followed. A `..` that leaves every root is refused, even if a later part comes back in (`a/../../proj/x`); this blocks traversal.
   - Links are followed: symlinks and Windows junctions are resolved, and the real target must be inside a root. A link whose target doesn't exist is refused.
   - A path that doesn't exist yet is checked through its nearest existing ancestor, which must be inside a root once its links are resolved.
   - On Windows, these are refused even when they would land inside a root: verbatim paths (`\\?\…`), device paths (`\\.\…`), UNC paths (`\\server\share\…`), drive-relative paths (`C:foo`), paths rooted on the current drive (`\foo`), an alternate data stream (`name:stream`), reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`, `CONIN$`, `CONOUT$`, also with an extension such as `nul.txt`), and names ending in a dot or a space.
   - Comparison follows the file system's case rules: case-insensitive on Windows and on macOS's default volumes. On macOS a root and a path are matched by file identity (device and inode) when their names differ only in case.

   The check runs right before the path is used. What it can't promise: a symlink swapped in between the check and the use (a race), and a hard link inside the project to a file outside it, which is the same file and can't be told apart. Operations hold the checked path, not the agent's string.

8. **Sessions and permissions.** One session per connection opened with a `hello` (a control connection has none, rule 4); it ends when the connection closes and never survives a restart (0003 rule 8). Access levels are **`read_only`** and **`read_write`**; the granted level is the lower of what the client asked for and the project's `max_access`. Before any handler runs, the daemon checks, in this order:
   - The request's `project` and `session` must be the connection's; otherwise `permission_denied`.
   - A `read_only` session running anything but a read-only operation gets `permission_denied`. `daemon.shutdown` from a `read_write` session also needs that session to be the only one open (rule 5); the handler checks that, under the session table's lock.
   - An operation whose side effects are `external` or `irreversible` gets `approval_required`: 1.2 has no approval flow, so these are always refused for now (§13.6).
   - **Control connections** (rule 4) are checked instead in this order: the request's `project` must be `daemon` and its `session` the connection's ID (`permission_denied`); the operation must be a `daemon.*` one (`permission_denied`: anything else needs a project session); an operation needing approval gets `approval_required`; the request may name no `scope` (`permission_denied`) and no `idempotency_key` (`invalid_request`: keys are kept per project, rule 10). There is no access level: a control connection may run every `daemon.*` operation, `daemon.shutdown` included.
   - A session's scope comes from the `hello` (empty means the whole project). A request's `scope` narrows the session's; it never widens it: an entry outside the session's scope gets `permission_denied`, and a `file` entry whose path is outside the project gets `path_outside_project`. Paths an operation touches must lie inside the request's scope (or the session's, when the request gives none).

9. **Operation registry.** Every operation is registered once, with name, version, a one-line description, side effects, duration class (`instant`, `seconds`, `minutes`), a cost note, whether an interactive editor is needed, the access it needs and whether it needs approval (both derived from its side effects), and its typed input and output, whose schemas are generated from the types with 0005 rule 9's settings so 1.5 can hand them to MCP unchanged. Side effects are one of `read_only`, `changes_daemon` (changes the daemon's own state, not the project; needs `read_write`), `changes_project`, `external` and `irreversible`. Inputs refuse unknown fields; registering an input type that doesn't, or a second operation with the same name and version, stops the daemon at startup. Both front doors list and call operations only through this registry (§13.3). The operations in 1.2: `daemon.status` (read-only; its session count leaves out control connections), `project.info` (read-only: project ID, roots, the session's access; needs a project session) and `daemon.shutdown` (`changes_daemon`: allowed on a control connection, or from the only `read_write` session open, rule 5; a dry run makes the same check and stops nothing). Test-only operations are registered only in tests.

10. **Idempotency keys** are kept in memory, per project, for the daemon's lifetime, at most **1,000 keys per project**, oldest finished key dropped first (a key whose request is still running is never dropped, so a duplicate can't slip in). A repeat with the same key and the same request gets the first result; the same key with a different request gets `invalid_request`. "The same request" compares the whole request except `session`, because a retry after a dropped connection comes from a new session, together with the sending session's granted access and its scope from the `hello`, so a session never gets a result computed under wider rights than its own; a retry from a session with other access or scope gets `invalid_request`. A key is recorded only once the operation's handler has run: a request refused before that (malformed, permission, bad input) can be fixed and resent with the same key. After the handler has run, only a `failed` result with no change applied or `unknown` and only `retriable` errors frees its key, so a retry runs again. Every other result keeps its key, including a `partially_applied` one with retriable errors and the `internal` failure that stands for a handler that panicked: those may have changed something, and a key means at most once (0005 rule 2). Dry runs neither check nor record keys. A key in use by a request that is still running gets `invalid_request` with `retriable: true`. Keys are lost on restart, so a retry after a restart runs again: a changing operation that must not run twice also sends `expected_revision`, so the second run stops with `stale_revision`, and operations that can't be retried safely (upload, publish) are never retried automatically (0005 rule 2, §13.3).

11. **What 1.2 leaves to later IDs:** CLI commands, auto-start and the CLI's exit codes (1.4); MCP tool families (1.5); the localhost HTTP endpoint (F.2); revisions, the conflict check and where project data lives (1.7, 1.8); serialising writes from several agents (1.10).

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| Which channel clients use to reach the daemon | 0003 rule 7 | Rule 2 |
| Who may connect | 0003 rule 7 | Rule 3 |
| One daemon per user or per project | 0003 rule 7 | Rule 1 |
| Who starts and stops it | 0003 rule 7 | Rule 5 |
| What `doctor` reports when it isn't running | 0003 rule 7 | Rule 5 (the wording is 1.4's) |
| Messages defined by generated schemas | 0003 rule 7, rule 5 | Rule 2 |
| Room for F.2's localhost endpoint | 0003 rule 7 | Rule 2 |
| One async runtime | 0003 rule 2 | tokio, for the channel and lifecycle (rules 2, 5) |
| Sessions don't survive a restart | 0003 rule 8 | Rule 8 |
| Frame size cap | 0005 rule 10 | Rule 4 |
| How long idempotency keys are kept | 0005 rule 2, rule 10 | Rule 10 |
| Receivers parse with `from_json`; results validated before sending | 0005 rule 11 | Rules 4 and 9; the dispatcher replaces a result that fails `validate()` with an `internal` error |
| Scoped project paths, reject traversal | §13.6 | Rule 7 |
| Separate approval for irreversible actions | §13.6 | Rule 8 |
| Write configuration only with permission | §13.2 | Rule 6 |
| Session ID and scope per agent | §23 | Rules 4 and 8 |
| Where the code goes | 0004 rules 3 and 4, 0005 rule 1 | Logic in `betterstudio-core`; types that cross the channel, the project file and operation descriptors in `betterstudio-protocol` with generated schemas |

## Options considered

- **Channel**
  - **A. Unix domain socket and named pipe. Chosen.** The OS checks who connects (rule 3), nothing is reachable from the network or a web page, and both are what tokio offers on each platform.
  - **B. Localhost HTTP.** Any local process, of any user, can reach a TCP port, and a web page can through DNS rebinding, so every request would need a token and the token a safe home. It is the right channel for F.2's Studio plugin, which can only use `HttpService`; it can be added then as a second listener.
  - **C. MCP over streamable HTTP as the only channel.** Has B's problems, and makes every client an MCP client: the CLI and a client in another language would need an MCP stack to call one operation. 1.5's MCP server is a client of the daemon instead, speaking MCP over stdio to the agent.
- **Daemons**
  - **A. One per user. Chosen** (rule 1).
  - **B. One per project.** Simpler isolation, but several connections to one Studio and no single place to serialise writes.
- **Project identity**
  - **A. In the project folder. Chosen** (rule 6). Moves with the folder; the folder ignores itself in Git, so each clone or worktree gets its own ID when it runs `init`.
  - **B. In a per-user folder, keyed by the project's path.** Writes nothing to the project, but moving or cloning the folder loses the ID, and the path becomes the identity, which §23 says is not enough.

## Consequences

- **Easier:** clients in any language speak a documented, schema-checked line protocol; the OS keeps other users out; one dispatcher serves the CLI, MCP and, later, F.2; every path check and permission check sits in one place.
- **Harder:**
  - Two transports (Unix sockets, named pipes), each with its own security code and tests; Windows' pipe security descriptor needs `windows-sys`.
  - The project folder gets a `.betterstudio/` folder that ignores itself in Git (rule 6), so nothing in it is shared through the repository: each clone or worktree runs `init` and gets its own project ID, roots and `max_access`, and the same game on two machines, or in two worktrees, is two projects to BetterStudio. This keeps two worktrees of one game openable at once despite rule 6's same-ID refusal (§23), keeps machine-specific absolute roots out of the repository, and stops a repository from choosing roots or `max_access` for whoever clones it.
  - Idempotency keys don't survive a restart (rule 10), so retries across a restart rely on `expected_revision`.
  - A `read_write` session can stop the daemon only while it is the only session open, so one agent can't stop it under another's work by accident; to stop it with sessions open, the person uses the CLI's `daemon stop`, which opens a control connection (rules 4, 5 and 8). This guards against accidents, not attacks: any process of the same OS user can open a control connection or kill the daemon.
  - A second kind of connection exists, mainly to stop the daemon: control connections, limited to `daemon.*` operations. The MCP server must never open one, and nothing in the channel enforces that but this rule and review.
  - Path checks follow links at check time only (rule 7).

### What would make us revisit

Write a superseding record if any of these happen:

- A client that matters can't open a Unix socket or named pipe (for example a sandboxed agent host).
- F.2 needs more than a second listener in front of the same dispatcher.
- 1.10 or 1.8 needs sessions or idempotency keys to survive a restart.
- 1,000 keys per project or 16 MiB per frame proves too small or too large in use.
- Several people share one OS account, or one person runs agents under several accounts, so "same user" no longer means "trusted".
- `max_access` and two access levels turn out to be too coarse for §23's per-agent scope.
- A later ID needs a project ID shared across machines or clones (for example to match evidence or history from two checkouts of one game), which a self-ignoring `.betterstudio/` doesn't give.
