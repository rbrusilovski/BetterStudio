# Stage 5 · The MCP server

- **End-user goal:** an MCP client such as Claude Code can start `betterstudio mcp`, see a few tool families whose descriptions say what each operation costs and changes, and run the same operations with the same results as the CLI.
- **Validation:** `cargo test -p betterstudio-cli --locked mcp_` passes on Linux here and on Windows and macOS in CI, including a test that drives `betterstudio mcp` with `rmcp`'s own client over stdio (as a real client would launch it) and compares every exposed operation's result with `betterstudio op run --json` for the same request.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI). A real client (Claude Code) is Stage 6.
- **Depends on:** stages 1–4.

---

## Phase 5.1 · `rmcp` server features (mechanical)

**Goal:** the CLI crate can build an MCP server, with no new crate beyond `rmcp`'s own feature tree.

**Deliverables:**
- `sdk/cli/Cargo.toml`: `rmcp` (workspace, still `=3.13.0`) with features `server` and `transport-io`; dev-dependency `rmcp` with `client` and `transport-child-process`; any `tokio` features PLAN.md names
- `Cargo.lock` updated; one commit starting `mechanical:`

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo build -p betterstudio-cli --locked` and `git diff <before>..<after> -- Cargo.lock | grep '^+name'`; `grep -n 'rmcp' Cargo.toml`
- *Expected:* builds; new lockfile names, if any, are only crates `rmcp`'s `server` or `transport-io` features pull in; the workspace pin is still `=3.13.0`.
- *Pass signal:* build exit 0, the pin line unchanged, and each `+name` traced to `rmcp` with `cargo tree -i` (the worker lists them).

**Completion criteria:**
- [x] Builds; `rmcp` still exactly `=3.13.0`
- [x] Only `rmcp`'s feature tree is new, each named with version and license
- [x] Commit is `mechanical:`

**Status:** [x]

**Notes:** PASS: rmcp stays =3.13.0 (Cargo.toml:20); sdk/cli adds server, transport-io (dev: client, transport-child-process). Lock adds only pastey 0.2.3 (MIT OR Apache-2.0) via rmcp server. Commit mechanical.

---

## Phase 5.2 · `betterstudio mcp`: stdio server and session

**Goal:** an MCP client can start the server for a project and it holds one daemon session for its lifetime.

**Deliverables:**
- `betterstudio mcp [--project <folder>] [--read-only]` in `sdk/cli/src/mcp/`: an `rmcp` `ServerHandler` implemented by hand (no `macros`), serving over stdin/stdout; nothing else ever written to stdout; logs to stderr without request inputs, Studio text or full home paths
- At start: `ensure_daemon()` if 0008 rule 12 keeps auto-start (else none), then a `hello` session (`read_write` unless `--read-only`, never above `max_access`); `initialize` reports server name `betterstudio`, the CLI version, and instructions that are BetterStudio's own text
- If the daemon connection breaks, the next tool call opens a new session (and starts the daemon again only if auto-start is kept); the call that saw the break returns `not_connected`
- Never a `control_hello`; `daemon.shutdown` unreachable (asserted)
- On stdin close, the server exits and closes its daemon connection
- Tests with `rmcp`'s client launching `CARGO_BIN_EXE_betterstudio mcp --project <tmp>`: initialize succeeds; the daemon shows one session for the project while the server runs and none after the client closes; `--read-only` gives a `read_only` session; killing the test daemon and starting a new one, the next call succeeds on a new session

**Test case (Claude-driven):**
- *Setup:* test daemon address, fake Studio server, initialised temp project with `studio.json`.
- *Action:* `cargo test -p betterstudio-cli --locked mcp_session`
- *Expected:* the cases above; no process left after any test.
- *Pass signal:* `test result: ok`, with the session counts from `daemon.status` asserted.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS in CI
- [x] stdout carries only MCP frames (a test feeds a full session and parses every stdout line as JSON-RPC)
- [x] No control connection is ever opened (asserted with the daemon's connection counts or a code search that finds no `control_handshake` under `sdk/cli/src/mcp/`)

**Status:** [x]

**Notes:** Linux PASS: one session per server, --read-only, auto-start via project hello (never a control connection), reconnect after daemon restart, stdout only JSON-RPC, exit 0 on stdin close. CI run 49694077598 at 035ea79: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; every mcp_session_*, mcp_tools_* and equivalence_* test shows ok on both (18 of 18).

---

## Phase 5.3 · Tool families and descriptions

**Goal:** a few small, discoverable tools built from the daemon's registry, each honest about cost, duration, side effects, permissions and editor need.

**Deliverables:**
- `list_tools` built from `daemon.operations` at session start: 0008 rule 13's families (`project`, `scene_read`, `scene_change`, `describe_operation`), each with input `{operation, input, expected_revision?, dry_run?, idempotency_key?}`, `operation` an enum of the family's operations, and a description that lists, per operation, its one-line description, side effects, duration class, cost note, access needed and whether an editor is needed, all from the descriptor
- MCP tool annotations: `readOnlyHint` true for `project`, `scene_read` and `describe_operation`; `destructiveHint` true and `readOnlyHint` false for `scene_change`; `openWorldHint` false for all
- `call_tool` runs the operation through `frontdoor` (same request building and `studio_id` filling as the CLI), returns the result envelope as `structuredContent`, the CLI's human summary as text, and `isError` exactly when the status is `failed`
- An operation in no family is not exposed; `daemon.shutdown` is in no family; an unknown `operation` value gets an MCP error naming the family's valid ones
- Tests: the tool list has exactly those four tools; each description contains every one of its operations' side effects and duration classes (asserted against the descriptors); no description contains text from the fake server's tool descriptions (R27); `scene_change` from a `--read-only` server returns `permission_denied` with `isError` true; `describe_operation` returns the same schemas as `daemon.operations`

**Test case (Claude-driven):**
- *Setup:* as Phase 5.2.
- *Action:* `cargo test -p betterstudio-cli --locked mcp_tools`
- *Expected:* the cases above.
- *Pass signal:* `test result: ok`, with the four tool names, the annotations and the description contents asserted.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS in CI
- [x] Every description's facts come from `daemon.operations`; no hand-written duplicate of a descriptor
- [x] `sdk/tests/mcp_compat.rs` still passes (the schemas still suit MCP)

**Status:** [x]

**Notes:** Linux PASS: tools exactly project, scene_read, scene_change, describe_operation with rule 13 hints; descriptions from daemon.operations; no Studio tool text; daemon.shutdown excluded; isError iff failed. CI run 49694077598 at 035ea79: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; every mcp_session_*, mcp_tools_* and equivalence_* test shows ok on both (18 of 18).

---

## Phase 5.4 · CLI and MCP equivalence, client registration docs

**Goal:** proof that both front doors give the same results, and a person can register the server in Claude Code from the docs alone.

**Deliverables:**
- `sdk/cli/tests/equivalence.rs`: against one test daemon and the fake server, for every operation exposed over MCP, the same request sent through `betterstudio op run --json` (with `--write` for changing ones) and through the MCP tool, results compared as JSON after removing only the fields 0008 rule 14 names; includes a failure (`stale_revision`), a refusal (`permission_denied` from a read-only session on both sides) and a dry run
- Docs: `sdk/cli/README.md` (commands, `--json`, the exit code table, read-only vs changing, the MCP server and its families); `docs/setup.md` gains "Install the CLI" (`cargo install --path sdk/cli --locked`) and "Register the MCP server in Claude Code", using Claude Code's documented command (the worker checks Claude Code's current docs and quotes the source in the report; §13.2 says check the client's current capabilities, don't assume)
- No other client's registration (1.9)

**Test case (Claude-driven):**
- *Setup:* as Phase 5.2.
- *Action:* `cargo test -p betterstudio-cli --locked equivalence`
- *Expected:* every compared pair equal; the test names each operation it compared.
- *Pass signal:* `test result: ok`, and the test fails if an exposed operation is missing from its comparison list (it reads the list from `daemon.operations`).

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS in CI
- [x] Every exposed operation compared, including a failure, a refusal and a dry run
- [x] Setup docs name the exact registration command and its source

**Status:** [x]

**Notes:** Linux PASS: every exposed operation compared CLI vs MCP. Docs: sdk/cli/README.md, docs/setup.md (install, Claude Code registration). CI run 49694077598 at 035ea79: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; every mcp_session_*, mcp_tools_* and equivalence_* test shows ok on both (18 of 18).
