# Stage 5 · Operations and front doors

- **End-user goal:** an agent can ask "has Studio got my script change?" (`sync.check`), write a script with a conflict check and see how far the change got (`sync.write_script`), and see script sync in `sync status`, from the CLI and from MCP with the same results; a person can declare a Script Sync mapping with `betterstudio sync map`.
- **Validation:** `cargo test --workspace --locked` passes on Linux here and on Windows and macOS in CI, including daemon tests that run each operation through a real channel connection against the fake server and its fake sync tool, a CLI test per command, and the CLI/MCP equivalence test extended to the new operations; every result passes `validate()`.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI).
- **Depends on:** stages 1–4.

---

## Phase 5.1 · `sync.check`

**Goal:** a read-only operation that reports, per script file, how far it has got: written, synced, integrated, or where it stopped.

**Deliverables:**
- `sync.check` v1 in `core/src/ops/sync.rs` as 0009 says: input `{studio_id?, paths?}` (inputs refuse unknown fields; `studio_id` filled by the front doors from `studio.json` as for `studio.*` operations whose input needs it, 0008 rule 8, so `frontdoor`'s filling rule is extended to this operation by name or by a descriptor flag, whichever 0009 picks); output per file as 0009 lists; side effects `read_only`, duration `seconds`, editor needed
- Joins the two adapters: mapping and revisions from the filesystem adapter (core's `RootCheck` over `paths.rs`), source and integration from the Studio adapter; Git state per file
- Remembers each file's last observed state, revision and time in daemon memory (per project, nothing persisted) for `sync.status`
- No Studio reachable: every file `not_checked` with the error's code as reason, Git and revisions still reported, status `succeeded` with a warning (reads keep working, §13.6). Cap at 500 files with a warning
- Generated schemas for its input and output in a `mechanical:` commit
- Tests: each state through the fake sync tool; `sync_never` → `written`; `studio_edit` → `studio_differs`; a disabled script → `synced` with reason `disabled`; a file with no Studio script → `missing_in_studio`; no mapping → every file `unmapped` and a warning; Studio unreachable → `not_checked`

**Test case (Claude-driven):**
- *Setup:* test daemon on its own address, fake server with `FAKE_STUDIO_SYNC` over a copy of `rojo-basic`.
- *Action:* `cargo test -p betterstudio-core --locked sync_check`
- *Expected:* every case above, each result `succeeded`, `changes` empty (it changes nothing), `validate()` passes.
- *Pass signal:* `test result: ok`, with assertions on each file's state and reason.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] No undo waypoint: the fake server's call log shows no `execute_luau` during `sync.check` (asserted)
- [x] Schemas regenerated in their own commit

**Status:** [x] PASS (boss re-ran Linux: 636 passed, preserve_order ok, schemas up to date; CI run 49766903484 green on Windows and macOS)

**Notes:**

---

## Phase 5.2 · `sync.write_script`

**Goal:** a changing operation that writes one script file after a conflict check, waits for Studio, and reports the change in the state it reached.

**Deliverables:**
- `sync.write_script` v1 as 0009 says: side effects `changes_project`, duration `seconds`, editor needed; input `{studio_id?, path, content, wait_seconds?}` with the envelope's `expected_revision`, `dry_run`, `idempotency_key` (0006 rule 10)
- Order: resolve and check the path and mapping → conflict check (file revision vs `expected_revision`; Studio's copy vs the file's current bytes when Studio answers) → dry run stops here with the change `planned` → write (`written`) → poll every 250 ms up to `wait_seconds` for `synced` → integration check (`integrated`)
- Result per 0005: one change `{resource: {kind: "file", id: <relative path>}, kind: created|modified, state}`; `revision_before` / `revision_after` file revisions (`revision_after` only once `written`, with acknowledgement `readback` once `synced`, else `destination`, since the disk itself confirmed the bytes); not synced in time → `partially_applied` + `timeout` (`retriable: true`); synced but not integrated → `succeeded` with a warning naming the reason (the write and the sync both happened; integration is the script's own state); Studio unreachable after the write → `partially_applied` + `not_connected`, change `written`
- Stale → `failed` + `stale_revision`, nothing written; a session without write access → `permission_denied` before anything (0006 rule 8)
- Generated schemas in a `mechanical:` commit
- Tests for every branch above, an idempotent repeat answering the first result, and a check that the file is untouched after every refusal

**Test case (Claude-driven):**
- *Setup:* as 5.1, with scenarios per test.
- *Action:* `cargo test -p betterstudio-core --locked sync_write`
- *Expected:* happy path reaches `integrated` with acknowledgement `readback`; `sync_never` gives `partially_applied` + `timeout` with the change `written`; `studio_edit` gives `failed` + `stale_revision` and the file unchanged; a wrong `expected_revision` the same; dry run `planned`, nothing written; every result passes `validate()`.
- *Pass signal:* `test result: ok`, and each refusal test asserts the file's bytes are unchanged.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] Never sets `verified` (a test asserts no result from this operation has a `verified` change)
- [x] Never calls `execute_luau` (fake server call log)

**Status:** [x] PASS (boss re-ran Linux: 636 passed, preserve_order ok, schemas up to date; CI run 49766903484 green on Windows and macOS)

**Notes:**

---

## Phase 5.3 · `sync.status` v2, CLI `sync status` and `sync map`

**Goal:** `sync status` shows script sync from what the daemon already knows, and a person can declare a Script Sync mapping.

**Deliverables:**
- `sync.status` v2 replacing v1 (0009): v1's fields plus `scripts: {tool, mapping_source, warnings, git_head?, files: [{path, studio_path, class_name, revision, git_state, last_state?, last_checked?}]}`; still `instant` and never calls Studio (file revisions and Git are read from disk; states only from memory); no file "synced" that no check or write in this daemon run saw (§23)
- `sdk/cli/src/sync.rs`: `betterstudio sync status` prints the scripts section (human text and `--json`); new `betterstudio sync map <dir> <studio-path> [--tool script_sync] [--yes]`: a changing command (listed under "Changes something" in help, 0008 rule 3), asks before writing `.betterstudio/sync.json` on a terminal, needs `--yes` with `--json` or no terminal (exit 2 otherwise), refuses a `<dir>` outside the roots, merges with an existing file, writes through a temporary file and a rename; never starts the daemon (it writes a local file)
- CLI JSON schemas for any new output object in `sdk/schemas/` (`mechanical:` commit)
- Tests: `sync status` before and after a `sync.check`; `sync map` with and without `--yes`, outside-root refusal, merge, and `.betterstudio/sync.json`'s exact content

**Test case (Claude-driven):**
- *Setup:* a temporary project initialised with `connect --init`, fake server and fake sync tool.
- *Action:* `cargo test -p betterstudio-cli --locked sync_`
- *Expected:* `sync status --json` lists the mapped files with revisions and no `last_state` before a check, and the checked states after; `sync map --json` without `--yes` exits 2 and writes nothing; with `--yes` writes exactly the expected JSON.
- *Pass signal:* `test result: ok`, and the no-`--yes` test asserts `.betterstudio/sync.json` doesn't exist.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] `sync status` and `sync.status` call no Studio tool (fake server call log empty)
- [x] `sync map` never writes outside `.betterstudio/`

**Status:** [x] PASS (boss re-ran Linux: 636 passed, preserve_order ok, schemas up to date; CI run 49766903484 green on Windows and macOS)

**Notes:**

---

## Phase 5.4 · MCP `script_change` family, equivalence, docs

**Goal:** MCP clients see `sync.write_script` in its own family with honest hints, get the same results as the CLI, and the docs tell a person how to set up script sync.

**Deliverables:**
- `mcp_family` in `sdk/src/frontdoor/mod.rs` maps `sync.write_script` to `script_change` (and any future changing `sync.*` operation stays unmapped until named); the tool's annotations: `readOnlyHint: false`, `destructiveHint` as 0008's rule for `changes_project` says, `openWorldHint: false`; `sync.check` appears in `project` without code changes (assert it)
- The equivalence test (`sdk/cli/tests/equivalence.rs`) runs `sync.check` and `sync.write_script` both ways against one daemon and compares the envelopes, ignoring only the fields 0008 names
- `docs/setup.md` (or `adapters/filesystem/README.md`): how to turn on Script Sync for a folder and run `betterstudio sync map`, or point at a Rojo project; what each state means; that BetterStudio doesn't install or run either tool
- `sdk/cli/README.md` / `sdk/cli/MCP.md` updated for the new family and commands (whichever files 1.5 created)

**Test case (Claude-driven):**
- *Setup:* as 5.3.
- *Action:* `cargo test -p betterstudio-cli --locked mcp_tools equivalence`
- *Expected:* the tool list has four family tools (`project`, `scene_read`, `scene_change`, `script_change`) plus `describe_operation`, `script_change` lists only `sync.write_script` with its side effects, duration, cost and editor need; the two front doors' envelopes are equal for both new operations.
- *Pass signal:* `test result: ok`, with assertions on the family names and on envelope equality.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS from CI
- [x] No Studio tool text in any MCP description (0007 R27)
- [x] Docs name both tools and say what BetterStudio does and doesn't do

**Status:** [x] PASS (boss re-ran Linux: 636 passed, preserve_order ok, schemas up to date; CI run 49766903484 green on Windows and macOS)

**Notes:**
