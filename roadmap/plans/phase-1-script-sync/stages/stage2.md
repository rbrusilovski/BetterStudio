# Stage 2 · Live diagnostic on Rik's Mac

- **End-user goal:** Rik has seen, on his own Studio with a fixture copy, what reading a script back returns and how quickly a file change reaches Studio through Script Sync, so the Studio side (stage 4) is built on what Studio really does rather than on what its tool list suggests. 1.3's first live run found that every write failed for a reason no document mentioned; this stage looks for that kind of surprise before code depends on it.
- **Validation:** `evidence/diagnostic-macos-<date>/` holds the diagnostic test's JSON output and Rik's notes on the Script Sync steps; Phase 2.3's Notes answer each question D1–D7 below with PASS, FAIL or INCONCLUSIVE and a quote from the evidence; 0009 is revised where an answer differs from its default, and the Revision log says so.
- **Testing layer:** HUMAN-INTERRUPTED (2.2: a person runs Studio and Script Sync and watches Studio's Explorer and script editor). It blocks stage 4, not stage 3.
- **Depends on:** stage 1.

The questions the diagnostic answers:

| # | Question | Why it matters |
|---|---|---|
| D1 | What does `script_read` return for `ServerScriptService.FixtureDoorLogic` with `should_read_entire_file: true`: the raw source, or text with line numbers or a header? Trailing newline? Line endings? | The comparison rule (0009) and the parser (4.1) |
| D2 | Does `script_read` address scripts by the same dot path as `inspect_instance`, and what does it answer for a missing path, a non-script and an ambiguous path? | Error mapping in `errors.rs` (0007 rule 7) |
| D3 | Does `script_read` show the script editor's unsaved text or the saved `Source`? (Open the script in Studio's editor, type without closing the tab, read again) | Whether a person's typing counts as "Studio differs" |
| D4 | Does `script_read` add an undo waypoint? (Count Studio's undo history before and after, as 0.2's `history-probe` did) | The operations' cost text, and whether `sync.check` is free to run often |
| D5 | Does `inspect_instance` return `ClassName`, `Enabled` and `RunContext` for a `Script`, and is `Source` among its properties? | The integration check (4.2), and whether `inspect_instance` could replace `script_read` |
| D6 | With Script Sync on for a fixture folder: how long from saving a file on disk to `script_read` returning the new text, in edit mode, with Studio in the background? What did the first sync dialog ask, and what happens on Keep Studio? | `wait_seconds`' default; LIVE.md's setup steps |
| D7 | Can Script Sync map a service (`ServerScriptService`) directly, or only a folder inside one? What does it do with the fixture's disabled `UnitTestRunner`? | The `sync.json` shape and LIVE.md's mapping step |

Optional, if Rik installs Rojo (his call): D8, the same timing as D6 through `rojo serve` and its plugin with a minimal `default.project.json`.

---

## Phase 2.1 · Live diagnostic test and steps

**Goal:** one opt-in test that records `script_read` and `inspect_instance` replies verbatim, and a one-page set of steps for the parts only a person can do.

**Deliverables:**
- `adapters/studio/tests/live.rs` (or a new `adapters/studio/tests/live_scripts.rs`): one test `live_script_diagnostic`, `#[ignore = "needs live Studio"]`, that goes **through the adapter's allowlisted call path** (no new client, no tool off the allowlist): `list_roblox_studios`; refuses unless the place name starts with `fixture-run-`; then `script_read` on `ServerScriptService.FixtureDoorLogic`, `ServerScriptService.FixtureDoor`, a missing path, `Workspace.FixtureLab` (not a script) and `Workspace.FixtureLab.Twins.Twin` (ambiguous); `inspect_instance` on the two scripts and `ServerScriptService.UnitTestRunner`; and writes every raw reply to a JSON file under a folder given by `BETTERSTUDIO_DIAGNOSTIC_OUT`, with Studio ids replaced by `<studio_id>` before writing. It never calls `execute_luau` and never writes to the place
- The smallest adapter change that lets a test send an allowlisted tool call it already knows (for example a `test-support`-gated function), with no new operation and nothing reachable from the daemon
- `roadmap/plans/phase-1-script-sync/evidence/DIAGNOSTIC.md`, written by the worker but committed by the boss: how to make the `fixture-run-*` copy (point to `fixtures/roblox/README.md`), the exact `cargo test` command, then the person-only steps for D3, D4, D6 and D7 (where to click, what to time, what to write down), and what to send back. D8 is marked optional

**Test case (Claude-driven):**
- *Setup:* none (no Studio here).
- *Action:* `cargo test -p betterstudio-adapter-studio --locked -- --list --ignored | grep live_script_diagnostic` and `cargo clippy --workspace --all-targets --locked -- -D warnings`; `grep -n -E 'execute_luau|set_properties' <the test file's new test>`.
- *Expected:* the test is listed as ignored; clippy is clean; the test body names no `execute_luau` call.
- *Pass signal:* `live_script_diagnostic: test` appears in the ignored list, clippy exits 0, and the grep over the new test finds nothing.

**Completion criteria:**
- [x] Test passes
- [x] The test refuses a place whose name doesn't start with `fixture-run-` (a unit test of the name check, run here)
- [x] DIAGNOSTIC.md covers D1–D7 and says what to send back
- [x] No new operation, and no tool outside 0007's allowlist is reachable

**Status:** [x] PASS (boss re-ran 2026-12-16: fmt, clippy -D warnings, `--test live_scripts` 5 passed 1 ignored; worker-1.6a commits 589867a, 05677dd)

**Notes:**

---

## Phase 2.2 · Rik runs the diagnostic on his Mac

**Goal:** the diagnostic's output and Rik's Script Sync observations, from a real Studio.

**Deliverables:**
- The boss's message to Rik with DIAGNOSTIC.md's steps, the branch to pull, and what to send back (sent with the 0009 summary, so it's one message)
- `evidence/diagnostic-macos-<date>/`: the test's JSON files and `NOTES.md` with Rik's answers for D3, D4, D6, D7 (and D8 if run), Studio's version and the OS, scrubbed of Studio ids, user names and home paths

**Test case (Claude-driven, human-run):**
- *Setup:* Rik's Mac, Studio with a `fixture-run-*` copy open and its MCP server on; this branch checked out.
- *Action:* Rik runs `BETTERSTUDIO_DIAGNOSTIC_OUT=<folder> cargo test -p betterstudio-adapter-studio --locked -- --ignored live_script_diagnostic`, then the person steps in DIAGNOSTIC.md.
- *Expected:* the test passes and writes one JSON file per call; Rik's notes give a time for D6 and an answer for each other question.
- *Pass signal:* `test result: ok. 1 passed`, the JSON files exist, and NOTES.md has an entry for each of D3, D4, D6 and D7.

**Completion criteria:**
- [x] Test passes on Rik's Mac (his output pasted or attached)
- [x] Evidence committed by the boss, scrubbed
- [x] Studio version and OS recorded

**Status:** [x] PASS 2026-12-15, Studio 0.750.0.7502041 (arm64), macOS 27.2.1; `evidence/diagnostic-macos-2026-12-15/` (3f2cbc3). Plain run `1 passed`, 14 files; D8 skipped (Rojo not yet installed).

**Notes:**

---

## Phase 2.3 · Record findings and revise 0009

**Goal:** each diagnostic answer written down, and 0009 changed wherever the facts differ from its defaults, before worker-1.6c starts.

**Deliverables:**
- This phase's Notes: D1–D7 (and D8), each PASS (matches 0009), FAIL (differs: what 0009 now says) or INCONCLUSIVE (what's still unknown and how stage 6 will settle it), with a quote or file name from the evidence
- A commit on 0009 for each changed rule, plus a Revision log line in PLAN.md
- A short message to Rik listing what changed in 0009, if anything did
- If `script_read` can't serve as the readback (for example it returns the editor's unsaved text with no way to tell), a stop: the boss asks Rik before stage 4, with the options (for example `inspect_instance`'s `Source`, if D5 shows it)

**Test case (Claude-driven):**
- *Setup:* the evidence from 2.2.
- *Action:* `grep -c -E '^- \*\*D[1-7]' roadmap/plans/phase-1-script-sync/stages/stage2.md` and `git log --oneline -- docs/decisions/0009-script-sync.md`.
- *Expected:* seven answered items in Notes; one commit per changed rule (or none, if every answer matched).
- *Pass signal:* the grep counts 7, and each FAIL item names the commit that changed 0009.

**Completion criteria:**
- [x] Test passes
- [x] Every FAIL item has a matching 0009 change and Revision log line
- [x] Rik told about any change; any blocking question asked before stage 4 starts

**Status:** [x] PASS (7 answered below; 0009 commits 37a58cd, 77f5c78)

**Notes:**

- **D1 FAIL** (0009 rule 7, 37a58cd): `script_read`'s reply is line-numbered, `"     1→--!strict\n     2→…\n    23→"` (`1-plain/02-script_read-FixtureDoorLogic-entire.json`); stripped and LF-joined it equals `inspect_instance`'s `Source` byte for byte. Sending a line range with the entire-file flag is refused (`04-…`). LF line endings, trailing LF shown as an empty last numbered line.
- **D2 FAIL** (0009 rule 7, 37a58cd): same dot path as `inspect_instance`. Missing: "Script not found at path: …" (`06-…`); non-script: "Object at path is not a script type. Found: Folder" (`07-…`); ambiguous `Twins.Twin` silently resolved to one Part (`08-…`), so the adapter's own ambiguity check is required.
- **D3 PASS** (matches default; wording sharpened in 37a58cd): the reply follows the editor's live text keystroke by keystroke ("-- typing te--!strict" at 5748 ms, `2-d3/13-watch.json`); closing the tab changed nothing more. No separate saved state, so typing = `studio_differs`. Not a stop case.
- **D4 PASS**: no undo waypoint. macOS's Edit menu shows only "Undo" both times, but one Undo after the run reverted Rik's own Transparency change (NOTES.md).
- **D5 PASS**: `inspect_instance` gives `className`, `Enabled`, `Disabled`, `RunContext` as `"Enum.RunContext.Legacy"`, and `Source` for Script and ModuleScript (`09`–`11-…`).
- **D6 PASS**: 731 ms from save (1797401026928) to changed reply (1797401027659), poll ~300 ms (`3-d6/13-watch.json`). No dialog on an empty folder; stopping sync shows "Script Sync Disabled" with Done / Delete Folder(s). Default `wait_seconds` 10 kept.
- **D7 FAIL** (0009 rule 3, 77f5c78): a service can be synced (menu "Script Sync > Sync to…", picker button "Save to Folder"); the synced instance's own name appears as a subfolder (`/tmp/bs-sync/server/ServerScriptService/FixtureDoorLogic.luau`); Legacy-RunContext scripts are `.legacy.luau`; disabled `UnitTestRunner` has no mark in its name.
- **D8**: skipped; Rik will install Rojo for stage 6.
- Rik's note: the D3 typing and D6 edit were driven by automation on his Mac, so timings reflect Studio. During cleanup FixtureDoorLogic was deleted and restored with one Undo, after D3 and before D6; no effect on answers.
