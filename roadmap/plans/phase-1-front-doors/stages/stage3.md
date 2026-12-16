# Stage 3 · The `betterstudio` binary, its shared layer and its base commands

- **End-user goal:** a person can run `betterstudio op run <name>` and `betterstudio daemon start|stop|status`, get one JSON result and a stable exit code, and can't change anything without saying so on the command line.
- **Validation:** `cargo test -p betterstudio-cli --locked` and `cargo test -p betterstudio-sdk --locked` pass on Linux here and on Windows and macOS in CI, including an end-to-end test that starts the daemon with `betterstudio daemon start`, runs a read-only and a changing operation through `op run`, checks each exit code against 0008's table, and stops the daemon with `betterstudio daemon stop`.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI).
- **Depends on:** stages 1 and 2.

---

## Phase 3.1 · `betterstudio-cli` crate and `clap` (mechanical)

**Goal:** an empty-but-building `betterstudio` binary in the workspace, with the new dependencies, in a commit with no logic.

**Deliverables:**
- `sdk/cli/Cargo.toml` (package `betterstudio-cli`, binary `betterstudio`), `sdk/cli/src/main.rs` with the `compile_error!` guard 0004 rule 3 asks for and a `--help` that prints the crate's one-line description, `sdk/cli/README.md` (what the crate is, pointing at 0008)
- Root `Cargo.toml`: `sdk/cli` added to `members`; `clap` added to `[workspace.dependencies]` with a comment naming its purpose (PLAN.md's dependency list)
- `sdk/cli/Cargo.toml` depends on `betterstudio-sdk`, `betterstudio-protocol`, `betterstudio-core`, `clap` (`derive`), `serde_json`, `tokio` (features PLAN.md names), and, test-only, the fake Studio server as a `[[bin]]` behind a `test-support` feature, built from `adapters/studio/tests/support/fake_studio_mcp.rs` with no copy (like `core/Cargo.toml`)
- `Cargo.lock` updated; one commit starting `mechanical:`

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo build -p betterstudio-cli --locked && ./target/debug/betterstudio --help; echo "exit=$?"` and `git diff main -- Cargo.lock | grep '^+name'`
- *Expected:* builds; help prints; exit 0; the new lockfile names are `clap` and its tree only.
- *Pass signal:* `exit=0`, and every `+name` line is `clap` or a crate `cargo tree -p betterstudio-cli -i <name>` shows comes in through `clap` (the worker lists them).

**Completion criteria:**
- [x] Builds and prints help, exit 0
- [x] Only `clap`'s tree is new in `Cargo.lock`; each named in the report with version and license
- [x] Commit is `mechanical:` and has no logic beyond `--help`

**Status:** [x]

**Notes:** PASS: `cargo build -p betterstudio-cli --locked && ./target/debug/betterstudio --help` exit 0. New lock entries only clap, clap_builder, clap_derive, clap_lex, anstyle (MIT OR Apache-2.0), plus betterstudio-cli. Commit f98604b is mechanical (Cargo.toml, sdk/cli scaffold only).

---

## Phase 3.2 · Shared front-door layer and exit codes

**Goal:** one place, usable by the CLI now and by the MCP server in stage 5, that turns an invocation into a request, fills the remembered Studio, opens the right connection, and maps a result to 0008's exit code.

**Deliverables:**
- `sdk/src/frontdoor.rs` (module `betterstudio_sdk::frontdoor`), with at least:
  - `Invocation { operation, version, input, dry_run, expected_revision, idempotency_key, scope }` → `Request` through the existing `Client::request`
  - reading `.betterstudio/studio.json` (0008 rule 8's shape) and filling `studio_id` into a `studio.*` input that leaves it out, never overriding one the caller gave, and never for `studio.probe` unless 0008 says so
  - `exit_code(&OperationResult) -> u8` and `exit_code_for(&ClientError) -> u8` implementing 0008 rule 6's table, as one `match` over every `Status` and `ErrorCode` with no wildcard arm, so a new 0005 code fails to compile until it is mapped
  - opening a session (`hello`) with the requested access, or a control connection (`control_hello`) for `daemon.*` commands that need one
- The `studio.json` type in `betterstudio-protocol` with a generated schema (separate `mechanical:` schema commit), refusing unknown fields like the project file
- Unit tests: every `Status`×`ErrorCode` pair maps to the table's code; `studio_id` filling (absent file, present file, caller's own id kept, malformed file is `invalid_request` with the path shown relative to the project)

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo test -p betterstudio-sdk --locked frontdoor`
- *Expected:* every mapping and filling case passes.
- *Pass signal:* `test result: ok`, and `grep -n "_ =>" sdk/src/frontdoor.rs` finds no wildcard arm in the exit-code `match`es.

**Completion criteria:**
- [x] Test passes; exit-code mapping is exhaustive with no wildcard
- [x] `frontdoor` has no dependency on `betterstudio-core` (the sdk still doesn't depend on core on any OS: `cargo tree -p betterstudio-sdk | grep betterstudio-core` prints nothing)
- [x] Generated schema committed separately and up to date

**Status:** [x]

**Notes:** Linux PASS: `cargo test -p betterstudio-sdk --locked frontdoor` 11 passed; no catch-all in exit map; sdk does not depend on core (also for windows-msvc target). Schemas in mechanical c27acc7. CI run 49691292221 at 7ce36dd: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; the phase tests (incl. daemon_start_status_second_start_stop_status, daemon_two_concurrent_starts_end_with_exactly_one_daemon, onboarding_end_to_end, connect_*) show ok on both.

---

## Phase 3.3 · `op list`, `op describe`, `op run`

**Goal:** every registered operation is reachable from the CLI, read-only by default, with JSON output equal to the daemon's result envelope.

**Deliverables:**
- `betterstudio op list [--json]`: from `daemon.operations`, each operation's name, version, side effects and one-line description, grouped "Read-only" and "Changes something"
- `betterstudio op describe <name> [--version N] [--json]`: one operation's descriptor and its input and output schemas
- `betterstudio op run <name> [--version N] [--input <file>|-] [--dry-run] [--expected-revision R] [--idempotency-key K] [--write] [--project <folder>] [--json]`: opens a `read_only` session unless `--write` is given; with `--json` prints the result envelope exactly as received, one line; exit code from `frontdoor`
- `--project` defaults to the current folder; project-free operations (`daemon.*`) don't need one
- Clap help that lists every command under "Read-only" or "Changes something" (0008 rule 3)
- Integration tests in `sdk/cli/tests/` that run the built `betterstudio` (`CARGO_BIN_EXE_betterstudio`) against a test daemon with the fake Studio server

**Test case (Claude-driven):**
- *Setup:* a test daemon on its own address with the fake server; a temp project initialised with `Project::init`; a `studio.json` naming the fake server's Studio.
- *Action:* `cargo test -p betterstudio-cli --locked op_`
- *Expected:* `op run project.info --json` prints one JSON line that parses as a result envelope with `succeeded`, exit 0; `op run studio.set_properties` without `--write` exits 5 with `permission_denied`; with `--write` after `op run studio.read`, exit 0 and the change `verified`; a stale `--expected-revision` exits 6; malformed `--input` exits 2; `op run` with no daemon running exits 3 and starts nothing (no process left, address still unanswered).
- *Pass signal:* `test result: ok`, with each exit code asserted by number.

**Completion criteria:**
- [x] Test passes on Linux; CI's Windows and macOS jobs pass it
- [x] Without `--write`, no changing operation can succeed
- [x] `--json` output is exactly one JSON value and equals the envelope the daemon sent (asserted by parsing both)

**Status:** [x]

**Notes:** Linux PASS: `cargo test -p betterstudio-cli --locked op_` 14 passed, exit codes 0/2/3/4/5/6/7 asserted by number. Boss spot-check: `betterstudio --json op run` prints one JSON error object, exit 2. Deviation: project-free daemon.* ops use a control connection (0008 now amends 0006 rule 4). After the deep review, `op run` refuses every changing daemon.* op even with --write (exit 5, 575e14a); `daemon stop` is the only way to stop the daemon. CI run 49691292221 at 7ce36dd: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; the phase tests (incl. daemon_start_status_second_start_stop_status, daemon_two_concurrent_starts_end_with_exactly_one_daemon, onboarding_end_to_end, connect_*) show ok on both.

---

## Phase 3.4 · `daemon run|start|stop|status` and auto-start

**Goal:** a person can start, check and stop the daemon from the CLI, and other commands start it only where 0008 allows.

**Deliverables:**
- `betterstudio daemon run`: calls `betterstudio_core::daemon::run()` (Phase 2.1) in the foreground; same exit codes as `betterstudio-daemon run`, as 0008 rule 6 maps them
- `betterstudio daemon start`: if nothing answers, spawns `current_exe() daemon run` detached (Unix: own process group, stdin/stdout null, stderr to the log file; Windows: no console window, detached, same redirection), polls the address for up to 10 seconds, then reports the daemon's version; if one is already running, says so and exits 0
- `betterstudio daemon stop`: a control connection (`control_hello`) sending `daemon.shutdown` (0006 rule 4); waits until the address stops answering, up to 15 seconds; exit 3 when nothing was running
- `betterstudio daemon status [--json]`: `daemon.status` over a control connection, never starting anything
- A shared `ensure_daemon()` in the CLI crate that `connect` (stage 4) and `mcp` (stage 5, if kept) call
- The log file's folder and name, from 0008 rule 7, created with user-only permissions
- Integration tests: start → status → second start (already running, exit 0, still one daemon) → stop → status (exit 3); two concurrent `daemon start` calls end with exactly one daemon; `daemon status` with nothing running exits 3 and starts nothing

**Test case (Claude-driven):**
- *Setup:* a fresh `BETTERSTUDIO_DAEMON_ADDR` per test.
- *Action:* `cargo test -p betterstudio-cli --locked daemon_`
- *Expected:* the sequences above; after every test, no `betterstudio` daemon process is left (each test's guard stops it and the test checks the address no longer answers).
- *Pass signal:* `test result: ok` on Linux, and CI's Windows and macOS jobs show the same tests `ok` (the boss reads the logs).

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS in CI
- [x] `daemon status`, `op` and read-only commands never start the daemon (asserted)
- [x] No orphaned daemon after any test, on any OS
- [x] The log file holds no request inputs, Studio reply text or full home paths (a test greps it)

**Status:** [x]

**Notes:** Linux PASS: start/status/second start/stop/status; two concurrent starts leave one daemon (start lock added beyond 0008 rule 7); log 0600 in 0700 folder without inputs or home paths. CI run 49691292221 at 7ce36dd: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; the phase tests (incl. daemon_start_status_second_start_stop_status, daemon_two_concurrent_starts_end_with_exactly_one_daemon, onboarding_end_to_end, connect_*) show ok on both.
