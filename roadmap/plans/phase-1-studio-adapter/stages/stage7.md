# Stage 7 · Retire the 0.2 Studio bridge spike

- **End-user goal:** the fixture checker runs from its new home next to the fixture place with the same commands and exit codes, CI checks the fixtures on every PR that touches them, every link to the spike's evidence still opens, and `spikes/studio-bridge/` is gone (0004 rule 2: the Phase 1 PR that replaces a spike deletes it; 1.3 replaces this one).
- **Validation:** the new CI job is green on the PR; `node --test` passes in the checker's new folder; a link check finds no relative link into `spikes/studio-bridge/` and every pinned link's file exists at its commit.
- **Testing layer:** AUTONOMOUS. CI runs the fixture tests. The checker's live use against Studio is unchanged code, so it is not re-run against Studio here (the PR says so).
- **Depends on:** stage 6 (the live runs finish first, so the spike's scripts stay at hand while live failures are chased; the recorded replies stage 2 copied out of it are already in `adapters/studio/tests/fixtures/`).

Follow `spikes/studio-bridge/README.md`, "Before deleting this folder", steps 1–3, in order. `spikes/stack-0.4/` is not touched (PLAN.md, Out of scope).

---

## Phase 7.1 · Move the fixture checker, pin evidence links, CI job

**Goal:** nothing outside `spikes/studio-bridge/` needs that folder any more.

**Deliverables:**
- **Move (mechanical commit, `git mv`, no content change):** `fixture-check.mjs`, `fixture-lib.mjs`, `fixture-check.test.mjs`, `fixture-lib.test.mjs`, `lib.mjs`, `package.json` and `package-lock.json` to `fixtures/roblox/checker/`. Then, in a second commit: the import paths and the manifest path they compute, `package.json`'s name and description (no dependency change: `@modelcontextprotocol/sdk` 1.32.2 stays), the default evidence folder (no longer the spike's `evidence/`; `EVIDENCE_DIR` still works), and a short `fixtures/roblox/checker/README.md` (what it is, how to run, its one dependency and license)
- `fixtures/roblox/README.md`: the "Check a copy" commands point at `fixtures/roblox/checker/`; the "still lives in the 0.2 spike folder" warning removed
- **Pinned links:** every Markdown link outside `spikes/` and outside `roadmap/plans/phase-0-*` (historical plan text) that points into `spikes/studio-bridge/` becomes a permalink to the same file at `f0281a1b84b3cf6f9cc0ce7c7d86dcc7dbf09645` (`main` when this plan was written; every file is there), in `https://github.com/rbrusilovski/BetterStudio/blob/<sha>/…` form (`tree/` for folders). This covers `docs/survey/0.2-studio-bridge-spike.md` (the 0.2 and 0.6 sections), decision 0001's 2026-12-13 note and `fixtures/roblox/README.md`. Decision text is otherwise unchanged; the PR lists each edited line. Links already pinned to `bbb6a23` stay as they are.
- `roadmap/phases/phase-1-core-service.md`: the "Before deleting a spike" paragraph updated to say the 0.2 spike was retired by 1.3 and `spikes/stack-0.4/` remains (the one roadmap edit this plan allows a worker)
- `AGENTS.md`, "Verify your work": the sentence naming `spikes/studio-bridge/`'s README as a list of tests points at `fixtures/roblox/checker/` instead, and names the new CI job. AGENTS.md changes only through a PR the other person reviews; this PR is Tay's to review, and its body calls this edit out
- `.github/workflows/ci.yml`: one `ubuntu-latest` job, `fixtures`, with a 15-minute limit, run on PRs and pushes to `main` only when `fixtures/**` or `.github/workflows/ci.yml` change (a paths filter, or a first step that checks the diff, whichever keeps the Rust jobs unaffected), running `python3 -m unittest discover -s fixtures/roblox -p "test_*.py"`, the same for `fixtures/blender`, and `npm ci && node --test` in `fixtures/roblox/checker/`, with Node pinned to a stated major version. Actions pinned as the existing job pins them

**Test case (Claude-driven):**
- *Action:* locally, `python3 -m unittest discover -s fixtures/roblox -p "test_*.py" && python3 -m unittest discover -s fixtures/blender -p "test_*.py" && (cd fixtures/roblox/checker && npm ci && node --test)`; then `git grep -n -E "\]\((\.\./)*spikes/studio-bridge|\]\(spikes/studio-bridge" -- '*.md' ':!spikes' ':!roadmap/plans/phase-0-*'`; then, for each pinned link, `git cat-file -e f0281a1b84b3cf6f9cc0ce7c7d86dcc7dbf09645:<path>`; then push and read the `fixtures` job.
- *Expected:* all three suites pass; the grep prints nothing; every `cat-file` exits 0; the CI `fixtures` job is `success`.
- *Pass signal:* local suites `OK` / `pass`, an empty grep, zero failed `cat-file` checks (the worker prints the count checked), and the job's conclusion `success` read with `gh api repos/rbrusilovski/BetterStudio/actions/runs/<run>/jobs`.

**Completion criteria:**
- [x] Move commit is mechanical (`git show --stat` shows renames only)
- [x] Suites pass locally and in CI; no Rust job slowed or skipped
- [x] No relative link into the spike remains; every pinned link's file exists at the commit
- [x] No new npm or Python dependency

**Status:** [x]

**Notes:** PASS: c3120cb (mechanical move, 7 renames, 0 lines), 17d1422, d0c164a, 305f0be (links pinned to f0281a1, 33 paths checked with git cat-file), 17a87f6 (CI fixtures job), 121d9fc. CI run at cde895a: fixtures job success (Roblox 3 tests OK, Blender 6 OK, checker node --test 25 pass 0 fail); rust (windows-latest) and rust (macos-latest) success.

---

## Phase 7.2 · Delete `spikes/studio-bridge/`

**Goal:** the spike is gone and nothing breaks.

**Deliverables:** one commit, `mechanical: delete the 0.2 Studio bridge spike (replaced by 1.3)`, removing `spikes/studio-bridge/` entirely.

**Test case (Claude-driven):**
- *Action:* `test ! -e spikes/studio-bridge && git grep -n "spikes/studio-bridge" -- ':!roadmap/plans/phase-0-*' ':!roadmap/plans/phase-1-studio-adapter' ':!docs/survey/0.1-evidence'` and the full chain `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo metadata --manifest-path spikes/stack-0.4/rmcp-preflight/Cargo.toml --format-version 1 --no-deps > /dev/null && echo CHAIN-OK`
- *Expected:* the folder is gone; the grep shows only permalinks (each line contains `blob/` or `tree/`) and prose that names the old folder as history; the chain prints `CHAIN-OK`; the next CI run is green, `fixtures` job included.
- *Pass signal:* `CHAIN-OK`, and the grep output has no relative path (the worker quotes it).

**Completion criteria:**
- [x] Folder deleted in one mechanical commit
- [x] Chain and CI green
- [x] `docs/survey/0.1-evidence/2.1-git-grep.txt` left as it is (a recorded command output, not a link)

**Status:** [x]

**Notes:** PASS: cde895a (mechanical delete, 65 files); spikes/stack-0.4 untouched; no relative link into spikes/studio-bridge left; worker chain 401 passed, 0 failed, 9 ignored; CI green at cde895a on all three jobs. e95689a fixes the Twins row in fixtures/roblox/README.md from live run 2.
