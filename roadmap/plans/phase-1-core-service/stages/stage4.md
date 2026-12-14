# Stage 4 · The daemon, its channel and a client

- **End-user goal:** two clients can connect to one running daemon at the same time, each gets its own session and can run `project.info`; a process of another user, an oversized frame, a malformed line and a second daemon are each turned away cleanly; Ctrl-C or `daemon.shutdown` stops it and leaves nothing behind.
- **Validation:** `cargo test -p betterstudio-core --locked --test daemon` passes on Linux locally, and the same tests pass in the PR's CI on `windows-latest` (named pipe) and `macos-latest` (Unix socket), read from the job logs by the boss.
- **Testing layer:** AUTONOMOUS. The other-user case can't be set up on a CI runner, so it is tested at the level below (the check function given a different UID or SID) and the record says so; no person is needed.
- **Depends on:** stages 1–3.

---

## Phase 4.1 · Handshake and frame types, schemas

**Goal:** every message that crosses the channel has a type in `betterstudio-protocol` and a generated schema, so a client in another language can speak it (0003 rule 7).

**Deliverables:**
- `sdk/protocol/src/channel.rs`: `Hello`, `Welcome`, `Refusal` (a 0005 error), the protocol version constant, the frame cap constant, and the default-address function for each OS from 0006 rule 2 (std only, no tokio: `betterstudio-protocol` keeps 0005 rule 1's dependency list)
- Registered in the schema registry; `sdk/schemas/channel-hello.schema.json`, `channel-welcome.schema.json` (and a refusal file if it isn't just the welcome's other variant) generated in a `mechanical:` commit
- Golden examples in `sdk/protocol/examples/` (valid and invalid hello, welcome), checked against the schema files like 1.1's `schema_files` test

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-protocol --locked channel::` and `cargo test -p betterstudio-sdk --locked`
- *Pass signal:* both `test result: ok`; the drift check passes; the address function's tests show a socket path under 104 bytes for a long `TMPDIR` and a pipe name starting `\\.\pipe\` (Windows test, seen in CI).

**Completion criteria:**
- [x] Tests pass; schema files generated, not hand-written
- [x] `sdk/protocol/Cargo.toml` dependencies unchanged

**Status:** [x]

**Notes:** a35f63c + mechanical 9cecec3. protocol channel:: → 13 passed; gen-schemas reports 6 up to date; sdk drift test passes with and without preserve_order (27 passed).

---

## Phase 4.2 · Channel: socket and named pipe, same-user only, frame cap

**Goal:** the daemon side accepts connections only from the same user, reads newline-delimited frames up to the cap, runs the handshake, and hands each request to the stage 3 dispatcher.

**Deliverables:**
- `core/src/channel/` with `unix.rs` (`#[cfg(unix)]`: create the 0700 directory, bind, chmod 0600, check `peer_cred().uid()` on each accept) and `windows.rs` (`#[cfg(windows)]`: named pipe created with `first_pipe_instance(true)`, `reject_remote_clients(true)` and a security descriptor granting only the current user's SID, built with `windows-sys`), and a shared connection loop: handshake (refuse anything but `Hello` first; refuse a folder with no project file; open a session; reply `Welcome`), then one result per request line, frames over the cap refused per 0006 rule 4, a malformed line answered with `invalid_request`, session closed when the connection ends
- The peer check as a pure function (`fn peer_allowed(own: UserId, peer: UserId) -> bool` or equivalent) so the other-user case has a unit test
- `betterstudio_sdk::client`: connect to an address, send `Hello`, get `Welcome` or `Refusal`, send requests, read results, with a timeout on each read. Depends on `betterstudio-protocol` and `tokio` only, not on `core`

**Test case (Claude-driven):**
- *Setup:* stage 3 done; tests start the server in-process on a temporary address (`BETTERSTUDIO_DAEMON_ADDR` or a constructor argument).
- *Action:* `cargo test -p betterstudio-core --locked channel::` locally; CI on the PR.
- *Expected:* handshake works; a request before `Hello` is refused and the connection closed; a folder with no project file is refused; a frame of cap + 1 bytes is refused and the connection closed, while a frame of exactly the cap is read; a malformed line gets `invalid_request` and the next good request still works; `peer_allowed` refuses a different UID (Unix) or SID (Windows); Unix: the socket directory is 0700 and the socket 0600 (read back with `metadata().permissions().mode()`); Windows: the pipe's DACL read back with `GetSecurityInfo` has exactly one allow entry, for the current user's SID, and a second server on the same name fails because of `first_pipe_instance`.
- *Pass signal:* `test result: ok` locally; CI logs show `channel::windows::` and `channel::unix::` tests all `ok` on their OS.

**Completion criteria:**
- [x] Tests pass locally and in CI on both OSes
- [x] No `unsafe` outside `channel/windows.rs` (and, since review fix 1, `sdk/src/windows.rs`), and each `unsafe` block has a `// SAFETY:` comment
- [x] New `windows-sys` features named in the worker's report

**Status:** [x]

**Notes:** Linux: channel:: 17 passed. CI run 49286809116 at a34a0ab: windows-latest job 151643529550 ok on all 5 channel::windows::tests (DACL, first-instance, SID) and 29 channel tests total; macos-latest job 151643529071 ok on 30 channel tests (unix + shared). unsafe only in channel/windows.rs with SAFETY on each block; no TCP.

---

## Phase 4.3 · Daemon binary and lifecycle

**Goal:** `betterstudio-daemon run` starts, refuses to run twice on one address, recovers from a stale socket file, and stops cleanly.

**Deliverables:**
- `core/src/bin/betterstudio-daemon.rs`: `run` (and `--help`), the address from 0006 rule 2, logging to stderr with no secrets and no full home paths, stable exit codes listed in 0006 (0 clean stop, a distinct code for "already running", a distinct code for "can't bind")
- Shutdown on Ctrl-C, SIGTERM (Unix) and `daemon.shutdown`: stop accepting, let in-flight requests finish up to a time limit, close sessions, remove the socket file
- Stale socket detection: a socket file nobody answers on is removed and replaced; one somebody answers on means "already running"

**Test case (Claude-driven):**
- *Setup:* Phase 4.2 done; tests run the real binary through `env!("CARGO_BIN_EXE_betterstudio-daemon")` with `BETTERSTUDIO_DAEMON_ADDR` set to a temporary address.
- *Action:* `cargo test -p betterstudio-core --locked --test daemon lifecycle_`
- *Expected:* start then connect works; a second start on the same address exits with the "already running" code within 5 s; a leftover socket file from a killed daemon (Unix) is replaced and the new daemon accepts connections; `daemon.shutdown` from a `read_write` session stops it with exit code 0 and removes the socket file; the same from a `read_only` session gets `permission_denied` and the daemon keeps running; SIGTERM (Unix) stops it with exit code 0.
- *Pass signal:* `test result: ok` with at least 5 `lifecycle_` tests locally; CI logs show them `ok` on both OSes (Unix-only ones on macOS).

**Completion criteria:**
- [x] Tests pass locally and in CI
- [x] Every test that starts a daemon stops it, even when the test fails (a guard that kills the child on drop), so CI never hangs to its 15-minute limit

**Status:** [x]

**Notes:** Linux 8 lifecycle_ passed. CI run 49286809116: macOS all 8 lifecycle_ ok; Windows the 5 named-pipe lifecycle_ tests ok (stale socket, SIGTERM and unsafe-folder cases are Unix-only). Every daemon is killed by a drop guard; no CI hang.

---

## Phase 4.4 · End-to-end: two clients, one daemon

**Goal:** the shape of the Phase 1 gate's first half, without Studio: two clients connected at once, each with its own session, reading the same project.

**Deliverables:**
- `core/tests/daemon.rs` end-to-end tests using `betterstudio_sdk::client` against the real binary
- A short section in `core/README.md` (create it if missing): how to start the daemon, where its address is, what the three operations do, and that the CLI (1.4) and MCP server (1.5) are the real front doors

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-core --locked --test daemon e2e_`
- *Expected:* two clients connect to one daemon at the same time and get different session IDs and the same project ID; both run `project.info` and get equal outputs; one asks `read_only` and is refused a changing operation while the other, `read_write`, is allowed; closing one client leaves the other working; a request carrying the other client's session ID is refused with `permission_denied`; every result passes `validate()` on the client side (`OperationResult::from_json`).
- *Pass signal:* `test result: ok` with at least 5 `e2e_` tests locally; CI logs show them `ok` on both OSes.

**Completion criteria:**
- [x] Tests pass locally and in CI on both OSes
- [x] Full chain passes: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo test -p betterstudio-sdk --locked --features test-preserve-order`
- [x] CI time for the Test step on each OS is reported, and neither job is near its 15-minute limit

**Status:** [x]

**Notes:** Linux 7 e2e_ passed; CI run 49286809116: all 7 e2e_ ok on Windows and macOS. Test step time: macOS 13 s, Windows 68 s (limit 15 min).
