# Stage 5 · Agents and the daemon: restarts, broken connections, the gate suite

- **End-user goal:** when an agent's connection to the daemon breaks or the daemon restarts in the middle of a change, the agent gets the real outcome (same daemon) or a readback of what is there now (new daemon), never a silent second change; `sync status` shows what is in doubt or was lost; and the phase gate's "disconnect and conflict tests" exist and pass from the CLI and from MCP alike.
- **Validation:** `core/tests/conflict_reconnect.rs` and `sdk/cli/tests/reconnect.rs` pass on Windows and macOS in CI, each case named after the 0010 rule it proves; the equivalence test still passes with every new or changed operation; and in no test does a changing request reach a restarted daemon twice.
- **Testing layer:** AUTONOMOUS (Windows and macOS through CI).
- **Depends on:** stages 1–4.

---

## Phase 5.1 · The daemon's run in `welcome`; front doors wait the operation's deadline

**Goal:** a front door can tell a restarted daemon from a broken connection, and waits as long as the daemon may take.

**Deliverables:**
- `welcome` gains `daemon_run` (0006 rule 4 as 0010 amends it; the channel's `protocol_version` changes only if 0010 says so), the same UUID the adapter's revisions carry (0007 rule 9); `daemon.status` shows it; schemas regenerated in a `mechanical:` commit
- `sdk/src/frontdoor/`: `read_timeout` uses the operation's `deadline_seconds` plus 10 s from the descriptor (the front door gets the descriptor it already lists, or the daemon's answer to `op describe`), replacing 1.6's `sync.write_script` special case and its `MAX_SCRIPT_WAIT_SECONDS` copy, with a test that the two agree for every registered operation
- Tests: two daemons started one after the other at the same address give different `daemon_run`s; the front door's wait equals the descriptor's deadline plus 10 s for every operation

**Test case (Claude-driven):**
- *Setup:* test daemons on their own addresses.
- *Action:* `cargo test --workspace --locked daemon_run`; `cargo test -p betterstudio-sdk --locked read_timeout`.
- *Expected:* both pass.
- *Pass signal:* `0 failed` in both.

**Completion criteria:**
- [x] Test passes
- [x] An older client that doesn't know `daemon_run` still reads the `welcome` (a test with the old type, if 0010 keeps the field optional to readers)
- [x] The schema commit is `mechanical:`

**Status:** [x]

**Notes:**

---

## Phase 5.2 · Safe resend and readback after a broken change (MCP and CLI)

**Goal:** a broken changing call ends in the real answer or a readback, never a guess and never a double change.

**Deliverables:**
- `sdk/cli/src/mcp/session.rs` and `tools.rs` (0008 rule 12 as 0010 amends it): every changing call carries an idempotency key (the agent's, else a fresh UUID the server makes); after a broken connection it reconnects and compares `daemon_run`: **same** → sends the same request with the same key and returns that result (waiting and asking again while the daemon says the key is still running, within the deadline); **new** → never resends, returns `not_connected` "outcome unknown" (exit 4's meaning) with a readback attached in `details.readback`: `studio.read` of the same `studio_id`, path and properties, or `sync.check` of the file, run on the new session (a read, so safe); if the readback fails too, says so. Read-only calls keep 0008 rule 12's single resend
- The server's instructions to its client and the `script_change` and scene tool descriptions say this in a sentence each
- `sdk/cli/src/op.rs` and `frontdoor`'s hint: a broken changing `op run` exits 4 and names the readback to run (`sync.check --input '{"paths":[…]}'` for a script write, `studio.read …` for a property write), filled from the request, never from Studio text
- Tests (`sdk/cli/tests/reconnect.rs`): the MCP server's daemon connection closed mid-write (a test hook in the test daemon closes the connection after the handler finishes) → same `daemon_run`, one handler run, the agent gets the first result; the daemon killed mid-write and restarted → new `daemon_run`, no second handler run (the fake's log has one `luau set_properties` line; the script file's bytes written once), the answer carries a readback; the same for the CLI's exit 4 and hint

**Test case (Claude-driven):**
- *Setup:* test daemons started and killed by handle, the fake server with a world file, a temporary project folder.
- *Action:* `cargo test -p betterstudio-cli --locked --test reconnect`.
- *Expected:* each case passes; the fake's log and the file's write count show at most one application.
- *Pass signal:* `0 failed`, and the double-change assertions are in the passing tests' names (`never_applies_twice_*`).

**Completion criteria:**
- [x] Test passes
- [x] The MCP server still never opens a control connection (the 1.5 test still passes)
- [x] Nothing resends a changing request to a new `daemon_run` (code search in the report: every send of a changing request goes through one function that checks it)

**Status:** [x]

**Notes:**

---

## Phase 5.3 · `sync status`: in doubt and lost

**Goal:** a person or agent can see what BetterStudio isn't sure about.

**Deliverables:**
- `sync.status` v3 (v2 removed, 0008 rule 13): `in_doubt` and `lost` lists from the adapter's memory (never calling Studio, 0008 rule 10), each entry with `studio_id`, path, resource, the properties, when, and for `lost` why (the Studio went away); a line saying nothing from before the daemon's start is known (`daemon_run` and start time)
- `betterstudio sync status` prints both, and says what to run (`studio.read` for in doubt; for lost, check the place by hand, since the Studio that had it is gone)
- Schemas regenerated in a `mechanical:` commit; `sdk/cli/tests/sync_status.rs` extended

**Test case (Claude-driven):**
- *Setup:* the fake server with `write_hang` (in doubt) and `restart_new_id` (lost).
- *Action:* `cargo test -p betterstudio-cli --locked --test sync_status`.
- *Expected:* both lists shown in JSON and text; empty after a daemon restart.
- *Pass signal:* `0 failed`.

**Completion criteria:**
- [x] Test passes
- [x] `sync.status` makes no Studio call (the fake's log)
- [x] Nothing shown as synced or verified that no operation acknowledged

**Status:** [x]

**Notes:**

---

## Phase 5.4 · The disconnect and conflict test suite, equivalence, docs

**Goal:** Phase 1's gate has a named suite, and the docs say how to read conflicts and recover.

**Deliverables:**
- `core/tests/conflict_reconnect.rs`: the adapter and daemon cases from stages 3 and 4 that prove each spec sentence (one test per 0010 gate-suite row, calling into the same helpers, not copies of earlier tests where a call to them will do), and `sdk/cli/tests/reconnect.rs` from 5.2; 0010's gate-suite table lists every test by name with its spec sentence
- `sdk/cli/tests/equivalence.rs` and `mcp*.rs` cover `sync.read_script`, `sync.write_script` v2, `studio.read` v2 and `sync.status` v3, ignoring only 0008 rule 14's fields (plus `daemon_run` where echoed)
- Docs: `docs/setup.md` or the page 0010 names gains "When a change conflicts or a connection breaks" (what an agent sees, what to run, exit codes 4 and 6); `sdk/cli/LIVE.md` and `adapters/filesystem/LIVE.md` updated where a version or an output changed

**Test case (Claude-driven):**
- *Setup:* the full workspace.
- *Action:* `cargo test --workspace --locked --test conflict_reconnect --test reconnect --test equivalence`.
- *Expected:* all pass.
- *Pass signal:* `0 failed` for the three test files, and the count of tests in `conflict_reconnect.rs` plus `reconnect.rs` equals the rows in 0010's gate-suite table.

**Completion criteria:**
- [x] Test passes
- [x] Every row of the gate-suite table names a passing test
- [x] No test skipped, ignored or weakened (`git grep -n "#\[ignore" core sdk adapters` shows only `needs live Studio` tests)

**Status:** [x]

**Notes:**

Boss (5.x): `sync.status` stays v2 with optional `daemon_run`, `daemon_started`, `in_doubt`, `lost` (0010 rule 17). The MCP server's reconnect may auto-start a daemon, which is always a new `daemon_run`, so never resent. MCP idempotency keys came from std's RandomState at first; after the PR 17 review they are `mcp-` plus a v4 UUID (the workspace's existing `uuid` crate), as 0010 rule 19 says. `BETTERSTUDIO_TEST_CUT` is absent from release `betterstudio` and `betterstudio-daemon` (`strings | grep -c` = 0). Boss re-ran: fmt, clippy clean; workspace 775 passed, 0 failed, 13 ignored (one unidentified failure in a first run, not seen in 4 reruns: watch CI); preserve_order 51 passed. Stage 4 CI (918fd3f) green on Windows and macOS.
