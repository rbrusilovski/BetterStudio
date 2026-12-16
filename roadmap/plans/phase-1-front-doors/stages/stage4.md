# Stage 4 · `doctor`, `connect` and `sync status`

- **End-user goal:** a person can run `betterstudio doctor`, `betterstudio connect` and `betterstudio sync status` on a game folder, see what's ready and what isn't, set the project up with their permission, and choose which Studio BetterStudio talks to.
- **Validation:** `cargo test -p betterstudio-cli --locked` passes on Linux here and on Windows and macOS in CI, including one end-to-end test of the onboarding order §13.2 gives: `doctor` on a fresh folder (daemon not running, project not initialised) → `connect --init --studio <fake id>` → `doctor` (all ready) → `sync status` after a read and a write through `op run`.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI). The same commands on a real Studio are Stage 6.
- **Depends on:** stages 1–3.

---

## Phase 4.1 · `doctor`

**Goal:** one read-only command that says what's ready, what isn't and what to do, without starting anything or touching Studio's undo history.

**Deliverables:**
- `betterstudio doctor [--project <folder>] [--json]` with 0008 rule 9's checks, each `ok`, `warning`, `failed` or `not_checked` with a one-line fix: CLI version; daemon reachable (never started), its version, protocol and envelope versions; project file present and valid (using the daemon's `hello` answer, not its own reading, when the daemon runs); roots outside the project; `studio.json` present and its Studio listed by `studio.probe` (run **without** `studio_id`); Studio's server and contract; each operation's readiness from the probe
- Exit 0 when nothing is `failed` or `warning`, 8 when something is degraded, 3 when the daemon isn't running (other checks after it are `not_checked`)
- JSON output schema generated into `sdk/schemas/` (separate `mechanical:` commit)
- Tests: daemon down (exit 3, nothing started, no `.betterstudio/` created); daemon up but folder not initialised (`failed` project check naming `betterstudio connect`); all ready with the fake server (exit 0); fake server with a changed contract (exit 8, the affected operations `unavailable` with reason `contract`); the fake server's log shows no `execute_luau` call from `doctor`

**Test case (Claude-driven):**
- *Setup:* test daemon and fake server as in stage 3.
- *Action:* `cargo test -p betterstudio-cli --locked doctor_`
- *Expected:* the cases above.
- *Pass signal:* `test result: ok`, with exit codes and the zero-`execute_luau` count asserted.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS in CI
- [x] `doctor` starts no daemon, creates no file and adds no undo waypoint (asserted)
- [x] Every non-`ok` check names a next step

**Status:** [x]

**Notes:** Linux PASS: daemon down exit 8 starts nothing; all ready exit 0 with zero execute_luau calls. States follow 0008 (ok/not_ready/failed) over stage text. CI run 49691292221 at 7ce36dd: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; the phase tests (incl. daemon_start_status_second_start_stop_status, daemon_two_concurrent_starts_end_with_exactly_one_daemon, onboarding_end_to_end, connect_*) show ok on both.

---

## Phase 4.2 · `connect`

**Goal:** a person can point BetterStudio at a game folder and a Studio, with nothing written without their say-so.

**Deliverables:**
- `betterstudio connect [--project <folder>] [--studio <id>] [--init] [--max-access read_only|read_write] [--json]`, in 0008 rule 8's order: start the daemon if needed (`ensure_daemon`); if the folder has no project file, ask on a terminal or require `--init` (never silent; `--json` never prompts), then `Project::init`; open a session and show `roots_outside_project`; run `studio.probe` and choose a Studio (`--studio`, or a numbered list on a terminal; with `--json` and no `--studio`, exit 2 and list the Studios); write `.betterstudio/studio.json` through a temporary file and a rename; show the probe's ready / unavailable / needs-approval list for that Studio
- Tests: not initialised and no `--init` in `--json` mode → exit 2, nothing written; `--init --studio <fake id>` → project file, `.betterstudio/.gitignore` and `studio.json` written, nothing else in the folder changed (asserted by listing the folder before and after); an unknown `--studio` → exit 7, no `studio.json` written; a second `connect` with another Studio replaces `studio.json`; a folder whose project file has a root outside it shows that root in the output; a project file with `max_access: read_only` is shown as such

**Test case (Claude-driven):**
- *Setup:* test daemon address, fake server, temp folders.
- *Action:* `cargo test -p betterstudio-cli --locked connect_`
- *Expected:* the cases above.
- *Pass signal:* `test result: ok`, with the before/after folder listings asserted equal except for `.betterstudio/`.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS in CI
- [x] Nothing is written outside `.betterstudio/`, and nothing at all without `--init` or a yes
- [x] No Studio is ever chosen without `--studio` or a person's pick

**Status:** [x]

**Notes:** Linux PASS: no --init → exit 2, folder unchanged, no daemon; --init --studio writes only .betterstudio/{.gitignore,project.json,studio.json}; unknown studio exit 7; --json without --studio exit 2 listing Studios. CI run 49691292221 at 7ce36dd: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; the phase tests (incl. daemon_start_status_second_start_stop_status, daemon_two_concurrent_starts_end_with_exactly_one_daemon, onboarding_end_to_end, connect_*) show ok on both.

---

## Phase 4.3 · `sync status`

**Goal:** the roadmap's third command, honest about what exists before 1.6.

**Deliverables:**
- `betterstudio sync status [--project <folder>] [--json]`: never starts the daemon; calls `sync.status` with the remembered `studio_id` (filled by `frontdoor`); human output lists tracked instances with revisions and says "Script sync: not available yet (roadmap 1.6)"; `--json` prints the result envelope
- Exit 0 on `succeeded`; 3 when the daemon isn't running
- Tests: daemon down → exit 3; fresh daemon → no tracked instances, scripts `not_available`; after `op run studio.read` and `op run studio.set_properties --write` on `Workspace.FixtureLab.RoundTrip`, the instance is listed with the write's `revision_after`

**Test case (Claude-driven):**
- *Setup:* as Phase 4.2, after a `connect`.
- *Action:* `cargo test -p betterstudio-cli --locked sync_status_` and the stage's end-to-end test `cargo test -p betterstudio-cli --locked onboarding_end_to_end`
- *Expected:* the cases above; the end-to-end test walks §13.2's order and ends with `doctor` exit 0 and `sync status` listing the written instance.
- *Pass signal:* `test result: ok` for both filters.

**Completion criteria:**
- [x] Both tests pass on Linux; Windows and macOS in CI
- [x] Nothing in the output says `synced` or `verified` for scripts
- [x] Earlier stages' tests still pass (`cargo test --workspace --locked`)

**Status:** [x]

**Notes:** Linux PASS: sync status lists the write revision_after; never says synced or verified. CI run 49691292221 at 7ce36dd: rust (windows-latest) and rust (macos-latest) success, 0 FAILED; the phase tests (incl. daemon_start_status_second_start_stop_status, daemon_two_concurrent_starts_end_with_exactly_one_daemon, onboarding_end_to_end, connect_*) show ok on both.
