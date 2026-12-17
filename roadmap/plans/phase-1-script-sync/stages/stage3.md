# Stage 3 · The filesystem adapter

- **End-user goal:** given a game folder, BetterStudio can say which Studio script each script file becomes (for a Rojo project or a declared Script Sync mapping), what revision each file is at, and what Git thinks of it, and it can write a script file safely inside the project's roots, refusing anything that reaches outside.
- **Validation:** `cargo test -p betterstudio-adapter-filesystem --locked` passes on Linux here and on Windows and macOS in CI, over the fixture game folders in `adapters/filesystem/tests/fixtures/`; `cargo clippy --workspace --all-targets --locked -- -D warnings` is clean.
- **Testing layer:** AUTONOMOUS (Windows and macOS through the PR's CI).
- **Depends on:** stage 1 (0009 as proposed; stage 2 doesn't change this stage's code unless 2.3 says so).

---

## Phase 3.1 · `betterstudio-adapter-filesystem` crate (mechanical)

**Goal:** an empty crate in `adapters/filesystem/` that builds on every OS CI runs.

**Deliverables:**
- `adapters/filesystem/Cargo.toml` (name `betterstudio-adapter-filesystem`, workspace package fields, depends on `betterstudio-protocol`, `serde`, `serde_json`, `schemars`, and `sha2` `0.11` with default features off), `src/lib.rs` with the MSVC guard other crates start with (0004 rule 3), workspace `members` updated
- `adapters/filesystem/README.md` rewritten from "Empty until…" to one paragraph on what the crate owns and a link to 0009
- One commit starting `mechanical:`

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo build -p betterstudio-adapter-filesystem --locked` and `git diff origin/main -- Cargo.lock | grep '^+name'`.
- *Expected:* builds; the only new package in the lock file is `betterstudio-adapter-filesystem` itself (`sha2` is already there through `rmcp`).
- *Pass signal:* exit 0, and the grep prints exactly `+name = "betterstudio-adapter-filesystem"`.

**Completion criteria:**
- [x] Test passes
- [x] Commit is `mechanical:` and holds no logic
- [x] `sha2` named in the worker's report with version, purpose, license

**Status:** [x] PASS (Linux re-run by boss: 567 passed; CI run 49726793678 green on Windows and macOS)

**Notes:**

---

## Phase 3.2 · Mappings: Rojo project file and Script Sync `sync.json`

**Goal:** from a project folder, a list of every script file with its Studio path and class, for either tool, and the reverse lookup from a Studio path to its file.

**Deliverables:**
- `src/mapping.rs` (or `mapping/`): `Mapping::load(project_root, roots) -> Result<Mapping, MappingError>` that reads `.betterstudio/sync.json` if present (its shape per 0009; unknown fields refused), else `default.project.json` if present (Rojo), else reports `no_sync_tool`
- Rojo: parse the `tree` (`$path` to a folder or file, nested names, `$className` for folders), ignore `$properties` and `$ignoreUnknownInstances` with a warning, and list unsupported entries (for example `$path` to a `.rbxm` or `.model.json`) as warnings, not errors
- File naming per tool exactly as 0009's tables say (`.server.luau`, `.client.luau`, `.local.luau`, `.legacy.luau`, `.luau`, `.lua`, `init.*`), each mapped to `(studio_path, class_name, run_context?)`; names that the tool can't sync (duplicates after stripping the suffix, characters Script Sync refuses) reported as `unmapped` with a reason
- Every path a mapping names resolved and checked against the roots with the rules core's `paths.rs` already applies (0006 rule 7); an entry that reaches outside is refused for that entry (`path_outside_project`), the rest still loads. The crate doesn't reimplement those checks: it defines a small `RootCheck` trait (resolve a project-relative path, or refuse it), core implements it over `paths.rs`, and tests use a simple implementation over a temporary folder plus one test in core over the real one. Never copy the checks, and never move them into `betterstudio-protocol` (0005 rule 1 keeps that crate to serde and schemars)
- Fixture folders under `tests/fixtures/`: `rojo-basic/`, `rojo-outside-root/`, `script-sync-basic/`, `script-sync-bad-names/`
- Tests: one per naming rule per tool, the outside-root refusal, the reverse lookup, Windows path separators and a case-only name clash

**Test case (Claude-driven):**
- *Setup:* the fixture folders.
- *Action:* `cargo test -p betterstudio-adapter-filesystem --locked mapping`
- *Expected:* `rojo-basic` maps `src/server/Door.server.luau` to `ServerScriptService.Door` class `Script`, `src/shared/Config.luau` to `ReplicatedStorage.Shared.Config` class `ModuleScript`, and an `init.server.luau` to its folder's path; `script-sync-basic` maps `.client.luau` to `Script` with run context `Client` and `.local.luau` to `LocalScript`; `rojo-outside-root` loads with one entry refused as `path_outside_project`; bad names are `unmapped` with reasons.
- *Pass signal:* `test result: ok`, with assertions on exact paths and classes (not counts).

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS read from CI
- [x] No path check duplicated from core (`RootCheck` implemented once in core over `paths.rs`)
- [x] Nothing runs Rojo or any program a mapping names

**Status:** [x] PASS (Linux re-run by boss: 567 passed; CI run 49726793678 green on Windows and macOS)

**Notes:**

---

## Phase 3.3 · File revisions, safe writes, path checks

**Goal:** a file's revision from its bytes, and an atomic script write that refuses stale or out-of-root paths.

**Deliverables:**
- `src/revision.rs`: `file_revision(bytes) -> Revision` (`file:sha256:<64 lowercase hex>`, a valid 0005 `Revision`); `normalise_for_compare(text)` per 0009's comparison rule (one function; core's sync operations call it on both the file and Studio's text, since the Studio adapter can't depend on this crate)
- `src/write.rs`: `write_script(root_checks, path, content, expected: Option<Revision>) -> WriteOutcome` that resolves and checks the path, refuses a non-script or unmapped path, compares the current revision with `expected` (absent file and no `expected`: create; present file and no `expected`: refuse as stale, so nothing is overwritten blind), writes to a temporary file in the same folder and renames over (on Windows, replacing an existing file), re-reads the file and returns the new revision; creates missing parent folders only inside the roots
- Tests: create, modify, stale refusal (no write happens: the file's bytes and modification time are unchanged), outside-root and `..` refusal, a symlink or junction that leads outside refused, CRLF content kept byte for byte, a read-only file reported as `permission_denied`

**Test case (Claude-driven):**
- *Setup:* a temporary project folder per test (`tempfile`).
- *Action:* `cargo test -p betterstudio-adapter-filesystem --locked write revision`
- *Expected:* every case behaves as listed; `file_revision(b"")` and `file_revision(b"print(1)\n")` equal the SHA-256 digests in the test.
- *Pass signal:* `test result: ok`, and the stale-refusal test asserts the file is byte-identical afterwards.

**Completion criteria:**
- [x] Test passes on Linux; Windows (rename over an existing file, junctions) and macOS read from CI
- [x] A temporary file is never left behind after a failed write (asserted)
- [x] The revision string passes `Revision::new`

**Status:** [x] PASS (Linux re-run by boss: 567 passed; CI run 49726793678 green on Windows and macOS)

**Notes:**

---

## Phase 3.4 · Git status, read-only

**Goal:** each script file's Git state and the repository's `HEAD`, from the person's `git`, with nothing written.

**Deliverables:**
- `src/git.rs`: runs `git rev-parse HEAD` and `git status --porcelain=v2 -z --ignored=matching -- <paths>` (exact argument lists in one constant each) as a tokio child process with no shell, the project folder as working directory, `GIT_OPTIONAL_LOCKS=0` and `GIT_TERMINAL_PROMPT=0` set, stdin closed, a 5-second timeout (kill and wait on expiry) and a 1 MiB output cap; parses into `GitState::{Tracked, Modified, Untracked, Ignored}` per file and `head: Option<String>`
- `git` missing, not a repository, timeout or unparseable output each give `GitReport::NotAvailable { reason }`, never an error that stops the caller
- Tests in a temporary repository made by the test with `git init` (skip with a clear message only if `git` is absent on the runner, and the report says which runners have it: CI's Windows and macOS images do), covering each state, a path with spaces and non-ASCII, a non-repository folder, and `PATH` without `git` (simulated)

**Test case (Claude-driven):**
- *Setup:* temporary repository with one committed file, one modified, one new, one ignored.
- *Action:* `cargo test -p betterstudio-adapter-filesystem --locked git`
- *Expected:* the four files report their four states; `head` equals `git rev-parse HEAD` in the test; the non-repository case is `NotAvailable`.
- *Pass signal:* `test result: ok`; `git grep -n -E '"(commit|checkout|add|reset|stash|push|pull|merge|rebase)"' adapters/filesystem/src` prints nothing.

**Completion criteria:**
- [x] Test passes on Linux; Windows and macOS read from CI
- [x] No Git write anywhere (the grep above), and no `sh -c` or `cmd /c`
- [x] Every child process is waited for, also on timeout (asserted)

**Status:** [x] PASS (Linux re-run by boss: 567 passed; CI run 49726793678 green on Windows and macOS)

**Notes:**
