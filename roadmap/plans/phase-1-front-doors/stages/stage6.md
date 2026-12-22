# Stage 6 · Live runs: the CLI and a real MCP client on a real Studio

- **End-user goal:** Rik, and whoever runs Windows, has seen the `betterstudio` CLI and Claude Code (through `betterstudio mcp`) probe, read and change a real Studio's fixture copy, with the evidence saved in the repo.
- **Validation:** every step in `sdk/cli/LIVE.md` gives the output and exit code it lists, on macOS (6.2) and on Windows (6.3), and the evidence is committed under `evidence/<os>-<date>/`.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 6.1 is AUTONOMOUS (writing the checklist). Phases 6.2 and 6.3 need a person: a real Studio with a `fixture-run-*` copy open and its MCP server on, and a real Claude Code session with the server registered. Claude can't observe either from a cloud session, so the boss waits for the person's output.
- **Depends on:** stages 1–5.

---

## Phase 6.1 · Live checklist written (`sdk/cli/LIVE.md`)

**Goal:** a person can run the whole live check from one page, and it refuses anything but a fixture copy.

**Deliverables:**
- `sdk/cli/LIVE.md`, written by worker-1.5, with: what to install (`cargo install --path sdk/cli --locked`, or the built binary's path); how to open a `fixture-run-*` copy of the fixture place with Studio's MCP server on (pointing at `fixtures/roblox/README.md`, never the original file, never a real game); a throwaway project folder (a new empty folder, not a real game repo); then numbered steps, each with the exact command, the exit code and the key JSON fields to expect, and what to copy back:
  1. `betterstudio doctor --json` before anything (exit 3: daemon not running)
  2. `betterstudio connect --init` in the throwaway folder, choosing the fixture copy's Studio from the list
  3. **Fixture check:** `betterstudio op run studio.probe --input <file with the studio_id> --json` shows the fixture marker `fixture-place/1`; if it doesn't, **stop**
  4. `betterstudio doctor --json` (exit 0)
  5. `betterstudio op run studio.read` on `Workspace.FixtureLab.RoundTrip`, then `op run studio.set_properties --write` of one property, then `betterstudio sync status --json` listing it with the write's revision
  6. `betterstudio op run studio.set_properties` **without** `--write` (exit 5)
  7. Register `betterstudio mcp --project <folder>` in Claude Code with the command from `docs/setup.md`, start a new Claude Code session in that folder, and give it three prompts: "List the BetterStudio tools and say which ones change things", "Probe Studio and read Workspace.FixtureLab.RoundTrip", "Set RoundTrip's <property> to <value> and read it back"
  8. `betterstudio daemon stop` (exit 0) and `betterstudio daemon status` (exit 3)
- What to send back: each step's stdout (JSON) and exit code, Claude Code's tool calls and replies for step 7 (copied text or screenshots), the Studio build from step 3, and the OS
- A note on scrubbing: Studio ids, user names and home paths are replaced before the boss commits anything

**Test case (Claude-driven):**
- *Setup:* stages 1–5 done.
- *Action:* the boss reads LIVE.md and checks each step names a command, an exit code and expected fields, and that step 3's stop rule comes before any write.
- *Expected:* 8 steps, every command one that exists in the built CLI (`betterstudio --help` and `op list` name them), step 3 before step 5.
- *Pass signal:* the boss's review in its report lists the 8 steps with their exit codes and confirms the order.

**Completion criteria:**
- [x] LIVE.md has all 8 steps with commands, exit codes and expected fields
- [x] The fixture check comes before any write and says to stop
- [x] Nothing in it touches a non-fixture place or a real game folder

**Status:** [x]

**Notes:** PASS: 8 steps (5 and 8 split), fixture stop rule before any write (step 3), Claude Code registration + three prompts, what to send back, scrub rules. Step 1 expects exit 8 per 0008 rules 6 and 9 (stage text said 3). Worker ran every CLI step against the fake server. After the deep review (c8508bc) LIVE.md has a new step 8 (a daemon started by `betterstudio mcp` outlives Claude Code) and the old 8a/8b are 9a/9b. Rik's and Tay's runs predate it; step 8 on Windows is pending with Tay (review C12), unproven meanwhile by Rik's call. Answered 2026-12-20 by Tay's 1.9 runs: the daemon outlives a headless Claude Code on Windows (PLAN.md, Revision log).

---

## Phase 6.2 · Live run on macOS (Rik)

**Goal:** the front doors work end to end on Rik's Mac with real Studio and real Claude Code.

**Deliverables:** Rik's output for steps 1–8; the boss scrubs it and commits it under `evidence/macos-<date>/` with a `README.md` (Studio build, Claude Code version, the branch commit, each step PASS/FAIL) in a `plan:` commit.

**Test case (human):**
- *Setup:* Rik's Mac, the branch checked out (or `cargo install` from it), Studio with a `fixture-run-*` copy open and its MCP server on. The boss may offer to run steps 1–6 and 8 through a Remote Control session on his Mac once he has the fixture copy open; step 7 is Rik's (a new Claude Code session with the server registered).
- *Action:* Rik follows LIVE.md.
- *Expected:* every step's exit code and key fields as LIVE.md lists; in step 7 Claude Code calls `scene_read` and `scene_change` (not some other route), the write lands and reads back, and it names `scene_change` as the tool that changes things.
- *Pass signal:* Rik's output shows every step matching; the boss records each step PASS/FAIL in the evidence README.

**Completion criteria:**
- [x] Steps 1–8 PASS, from Rik's output
- [x] Evidence committed, scrubbed of Studio ids, user names and home paths
- [x] Any failure sent to the owning worker, fixed, and the failing step re-run by Rik

**Status:** [x]

**Notes:** PASS (Rik, 2026-12-15 local, at 035ea79; Claude Code 2.1.346). Every exit code matched LIVE.md: 1→8, 2→0, 3→0 (fixture-place/1, fixture-run-a.rbxlx), 4→0, 5a/5b/5c→0 (verified readback 0.5; sync status revision = revision_after), 6→5 permission_denied, 8a→0, 8b→3. Claude Code listed the four tools and named scene_change as the only changing one, probed and read (0.5), set 0.25 against revision :2 → :3 with readback, and read 0.25 back. Differences (none a defect): place_name includes .rbxlx; a zsh `#` comment broke the pre-run daemon stop (no effect); /mcp tool count and tool names in prompt 3 not captured on screen. Evidence scrubbed of Studio id, project id and home path.

---

## Phase 6.3 · Live run on Windows

**Goal:** the same on Windows, where the daemon is a named pipe, auto-start uses Windows process flags and Studio's server starts through `mcp.bat`.

**Deliverables:** the person's output for steps 1–8; evidence under `evidence/windows-<date>/` as in 6.2.

**Test case (human):**
- *Setup:* a Windows machine (Tay, or Rik on Windows), same as 6.2.
- *Action:* follows LIVE.md.
- *Expected:* as 6.2; also no console window flashes up when the daemon auto-starts, and `daemon stop` leaves no `betterstudio.exe` in Task Manager.
- *Pass signal:* as 6.2.

**Completion criteria:**
- [x] Steps 1–8 PASS, from the person's output
- [x] Evidence committed and scrubbed
- [x] If Rik chooses to merge before this run (as he did for 1.3), this phase stays `[ ]` with his call recorded here, the PR says `progresses 1.4, 1.5`, and the evidence goes in a follow-up PR

**Status:** [x]

**Notes:** PASS (Tay, at 1b3caf2; PowerShell 5.1; Claude Code 2.1.334). Every exit code matched LIVE.md: pre-stop 3, 1→8, 2→0, 3→0 (fixture-place/1), 4→0, 5a/5b/5c→0 (verified 0.5), 6→5, 8a→0, 8b→3 with no betterstudio process left. Claude Code (headless claude -p, one resumed session) listed 4 tools, used scene_read then scene_change with expected_revision :2 → verified 0.25, read 0.25 at :3. After Claude Code exited, daemon status 0 (same daemon, 0 sessions, no mcp process left). No console window from the daemon (re-checked with daemon start). Two step notes fixed in the 1.5 docs commit: full TEMP path in PS 5.1; .cargo\bin not on PATH. Per-step files not attached; summary committed scrubbed.
