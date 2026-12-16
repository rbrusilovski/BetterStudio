# Stage 2 · Connection to Studio's server, contract and allowlist

- **End-user goal:** code can start Studio's MCP server (or the test stand-in), keep one connection to it, survive it hanging or dying, refuse to call any tool off the allowlist, and say exactly which operations are off when the server's tools no longer match what BetterStudio was built against.
- **Validation:** `cargo test -p betterstudio-adapter-studio --locked` passes on Linux against the fake server, and the same tests pass in the PR's CI on `windows-latest` and `macos-latest`, read from the job logs by the boss. No test leaves a server process running.
- **Testing layer:** AUTONOMOUS. Every case runs against the fake server; the real `StudioMCP` is stage 6's.
- **Depends on:** stage 1.

---

## Phase 2.1 · Adapter crate dependencies (mechanical)

**Goal:** `betterstudio-adapter-studio` has the dependencies PLAN.md names and nothing else.

**Deliverables:**
- `adapters/studio/Cargo.toml`: `betterstudio-protocol` (path), `rmcp = { version = "=3.13.0", default-features = false, features = ["client", "transport-child-process"] }` (check which default features the client needs and list them), `tokio` (workspace, features as needed), `serde`, `serde_json`, `schemars`, `uuid` (workspace) if 0007 uses it; dev: `tempfile`
- `rmcp` added to `[workspace.dependencies]` pinned `=3.13.0` with a comment naming 0003 rule 3
- `Cargo.lock` updated; one commit starting `mechanical:`

**Test case (Claude-driven):**
- *Action:* `cargo build -p betterstudio-adapter-studio --locked && git show --stat HEAD && git diff origin/main -- Cargo.lock | grep '^+name' | sort`
- *Expected:* builds; the commit touches only `Cargo.toml`, `adapters/studio/Cargo.toml` and `Cargo.lock`; new lock names are `rmcp` and its tree.
- *Pass signal:* build exits 0, and the worker's report lists every new lock name under the crate that pulls it in.

**Completion criteria:**
- [x] Builds; mechanical commit with only those three files
- [x] Every new crate in the lock named in the report with its license (rmcp Apache-2.0; others from `cargo metadata`)

**Status:** [x]

**Notes:** PASS, 74875b9 (mechanical, Cargo.toml, adapters/studio/Cargo.toml, Cargo.lock only): rmcp =3.13.0 Apache-2.0, default-features off, client + transport-child-process; 46 new lock entries, all rmcp's tree, licenses MIT/Apache-2.0/Unlicense/Zlib/Unicode-3.0 listed in the worker report.

---

## Phase 2.2 · Fake Studio MCP server and recorded replies

**Goal:** a stand-in for `StudioMCP` that tests can start like the real one and make misbehave, plus the real replies it replays.

**Deliverables:**
- `adapters/studio/tests/fixtures/` (mechanical commit): the 0.2 and 0.6 tool lists (`preflight.json`, `failures/AB-recovery-preflight.json`, `fixture-0.6-windows/preflight.json`), and each failure case's reply text (A, B, B-followup, C, D, E, F, G) and a round-trip read reply, as small JSON files each naming its source path and commit (`bbb6a23` for 0.2 files, the current `main` commit for 0.6 files). Place names, Studio ids and user names stay replaced as the spikes had them.
- The fake server (PLAN.md Conventions): newline JSON-RPC over stdio, answers `initialize`, `tools/list` and `tools/call` from a scenario chosen by an environment variable or argument; scenarios at least: `normal`, `hang` (never answers a call), `die_after_initialize`, `die_mid_call`, `garbage` (non-JSON line), `tools_changed` (one allowlisted tool's schema altered), `tool_missing` (`execute_luau` absent), `list_changed` (sends `notifications/tools/list_changed` after the first call, then the altered list), `no_studios` (case A's reply), and replay of each recorded failure text. It logs nothing to stdout except protocol frames.
- A test helper that launches it through `BETTERSTUDIO_STUDIO_MCP` (or the connection's constructor) and kills it on drop

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked fake::`
- *Expected:* a self-test starts the fake in `normal`, runs `initialize` and `tools/list` with `rmcp`'s client, and gets the 0.2 tool names; every fixture file parses and names its source.
- *Pass signal:* `test result: ok`, and `git show --stat <fixtures commit>` shows only files under `adapters/studio/tests/fixtures/` in a `mechanical:` commit.

**Completion criteria:**
- [x] Fake server and fixtures in place; fixtures commit is mechanical
- [x] No real Studio id, place name, user name or home path in any fixture (`git grep -n -E "/Users/|C:\\\\Users|/home/" adapters/studio/tests/fixtures` prints nothing)

**Status:** [x]

**Notes:** PASS, b34c503 (mechanical, 20 fixture files) and b1a3361: fake:: tests 2 passed; fixture grep for home paths prints nothing.

---

## Phase 2.3 · Connection: launch, timeouts, restart, shutdown

**Goal:** one long-lived connection to the server, started when first needed, every call capped, restarted after the server dies, and shut down with proof that the process is gone.

**Deliverables:**
- `adapters/studio/src/connection.rs` (or a `connection/` module): the launch command per OS from 0007 rule 2 (built by a pure function with unit tests for each OS's command line, including the Windows `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat` expansion and a `LOCALAPPDATA` that is unset), the override, lazy start, a timeout on `initialize`, `tools/list` and every `tools/call` (0007 rule 3), a restart on the next call after the child exits, a clean shutdown that waits for the child and kills it if it hasn't exited within a few seconds
- Errors from this layer already carry their 0005 code: a missing binary is `not_connected` with a message naming the path (0.2 case G), a timeout is `timeout`, a dead child is `not_connected` and `retriable`

**Test case (Claude-driven):**
- *Setup:* Phase 2.2's fake server.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked connection::`
- *Expected:* `normal`: connects once and reuses the connection for 3 calls (the fake counts `initialize`s: 1); `hang`: the call returns `timeout` within the cap plus 1 s; `die_mid_call`: the call returns `not_connected`, the next call starts a new child and succeeds; missing binary: `not_connected` naming the path; `garbage`: `not_connected` or a protocol error mapped per 0007, never a panic; shutdown: after `shutdown().await`, the child's process ID no longer exists (checked with `try_wait` returning `Some`).
- *Pass signal:* `test result: ok` locally; CI logs show every `connection::` test `ok` on Windows and macOS.

**Completion criteria:**
- [x] Tests pass locally and in CI on both OSes
- [x] Every test that starts a child kills it on drop; the CI job finishes well inside its 15-minute limit
- [x] Launch-command tests cover macOS, Windows and Linux

**Status:** [x]

**Notes:** PASS on all three OSes: Linux locally; CI run 49417870661 at f3420d4, rust (windows-latest) and rust (macos-latest): every connection:: test ok (launch unit tests 39 passed; integration 30 passed incl. hung call timeout, dies mid-call restart, shutdown confirms exit), 0 FAILED.

---

## Phase 2.4 · Contract snapshot and tool allowlist

**Goal:** the adapter can only name allowlisted tools, and at every connect it knows which of its operations the server still supports.

**Deliverables:**
- `adapters/studio/src/tools.rs`: an enum (or equivalent closed type) of the allowlisted tools from 0007 rule 4; the only function that sends `tools/call` takes that type, so `save_place`, `upload_image` and the rest can't be named. A test lists the enum's names and checks none of the excluded tools is among them
- `adapters/studio/contract/studio-mcp-tools.json`: names and input schemas of the allowlisted tools from the recorded tool lists (PLAN.md Conventions), with a header naming the sources; the report says where macOS and Windows differed
- `adapters/studio/src/contract.rs`: on every connect (and on `notifications/tools/list_changed`), compare the live tool list with the snapshot; produce a `ContractReport` (per tool: `matches`, `missing`, `schema_changed`) and the set of operations it turns off (0007 rule 5); description changes don't turn anything off but are listed
- A test-only way to regenerate the snapshot from a live tool list, used in stage 6 if Studio changed (never run in CI)

**Test case (Claude-driven):**
- *Action:* `cargo test -p betterstudio-adapter-studio --locked contract:: tools::`
- *Expected:* `normal` → every allowlisted tool `matches`, nothing off; `tools_changed` → that tool `schema_changed`, and exactly the operations that use it off; `tool_missing` (`execute_luau`) → `studio.set_properties` and the probe's build read off, `studio.read` still on; `list_changed` → the report updates without a reconnect; the snapshot contains no excluded tool.
- *Pass signal:* `test result: ok`, and the report quotes the `ContractReport` for `tools_changed`.

**Completion criteria:**
- [x] Tests pass
- [x] No code path can send a tool name that isn't in the allowlist type (checked by review: `grep -n "tools/call\|call_tool" adapters/studio/src` shows one call site)
- [x] Snapshot has only allowlisted tools and names its sources

**Status:** [x]

**Notes:** PASS, b7f93ef: contract:: and tools:: 10 unit + 4 integration ok; one call_tool site (connection/mod.rs, takes StudioTool); snapshot has the 9 allowlisted tools and names its 3 sources; the macOS and Windows tool lists have identical schemas for all 9.
