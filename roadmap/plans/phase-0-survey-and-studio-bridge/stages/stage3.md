# Stage 3 · 0.2 Studio bridge spike

- **End-user goal:** anyone on the team can run one script from a terminal, outside Studio, that reads a test place's instance tree, changes one property and reads the change back, with evidence that it works repeatedly and fails clearly.
- **Validation:** `spikes/studio-bridge/roundtrip` (in whichever language the worker picks) runs 10 read → write → independent read-back cycles against the throwaway place, with 10/10 matches and the original value restored. The failure-mode runs in Phase 3.4 each produce a distinct, named error. All raw output is saved under `spikes/studio-bridge/evidence/` and summarized in `docs/survey/0.2-studio-bridge-spike.md`.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 3.1: Rik opens Studio with the throwaway place. Phase 3.4: Rik toggles the MCP server and closes and reopens Studio when asked. The rest the worker runs and checks itself.
- **Depends on:** stage 1.
- **Worker:** `worker-0.2`, branch `rik/0.2-studio-bridge-spike`. Brief: [`boss/briefs/0.2.md`](../boss/briefs/0.2.md).
- **Safety:** edits only in the throwaway place, never saved and never published. No asset uploads, no `insert_asset`, no `upload_image`, no Studio save dialog.

---

## Phase 3.1 · Preflight: an outside script reaches Studio

**Goal:** a script started from a terminal launches Studio's MCP server over stdio, lists its tools and finds the throwaway place.

**Deliverables:**
- `spikes/studio-bridge/README.md`: what this is, that it's throwaway, how to run it, which runtime and MCP client library it uses and their licenses
- `spikes/studio-bridge/preflight.*`: starts `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP`, calls `tools/list` and `list_roblox_studios`, prints JSON
- `spikes/studio-bridge/evidence/preflight.json`

**Test case (Claude-driven, needs Studio open):**
- *Setup:* Studio open with the throwaway place and the MCP server on (Rik confirms through the boss). Runtime chosen: Node ≥ 18 with the official MCP TypeScript SDK if `node --version` works, otherwise Python ≥ 3.10 with the official MCP Python SDK.
- *Action:* run the preflight script.
- *Expected:* JSON with the tool list (including `search_game_tree`, `inspect_instance` and `execute_luau`) and at least one Studio instance whose place matches the throwaway place.
- *Pass signal:* exit code 0, and `evidence/preflight.json` contains `"execute_luau"` and the throwaway place's name.

**Completion criteria:**
- [x] Script exits 0 and saves `preflight.json`
- [x] Tool list and Studio build or version (if exposed) recorded
- [x] Recorded whether the script can connect while Rik's Claude Code session is also connected
- [x] New dependency named with purpose and license in the README (for the PR)

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/2, merged to `main` as bbb6a23. Files under `spikes/studio-bridge/evidence/`; write-up `docs/survey/0.2-studio-bridge-spike.md`.

---

## Phase 3.2 · Read the instance tree

**Goal:** the script reads the place's structure and one object's properties without changing anything.

**Deliverables:**
- `spikes/studio-bridge/read.*`: calls `search_game_tree` for the top of the data model and `inspect_instance` on `Workspace.Baseplate`
- `spikes/studio-bridge/evidence/read-tree.json`, `evidence/read-baseplate.json`

**Test case (Claude-driven):**
- *Setup:* Phase 3.1 passed.
- *Action:* run the read script twice, 5 seconds apart.
- *Expected:* the tree includes `Workspace`, `Lighting` and `ServerScriptService`; the Baseplate's properties include `Transparency` and `Size`; both runs return the same values.
- *Pass signal:* exit 0 both times, and a diff of the two Baseplate reads, ignoring timestamps, is empty.

**Completion criteria:**
- [x] Tree and property reads saved as evidence
- [x] Recorded which identifiers come back for instances (path, debug ID, other), since Phase 1 needs stable IDs (§23)
- [x] Recorded whether any revision or change counter is exposed (§13.3 needs an expected revision)

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/2, merged to `main` as bbb6a23. Files under `spikes/studio-bridge/evidence/`; write-up `docs/survey/0.2-studio-bridge-spike.md`.

---

## Phase 3.3 · Edit one property and read it back

**Goal:** the script changes one property through a supported tool, confirms the change through a different tool, and restores it, reliably.

**Deliverables:**
- `spikes/studio-bridge/roundtrip.*`: for N cycles: read `Workspace.Baseplate.Transparency` with `inspect_instance` → set a new value with `execute_luau` in the Edit data model → read back with `inspect_instance` → compare → restore the original → confirm the restore
- `spikes/studio-bridge/evidence/roundtrip-10.json` with per-cycle values, match result and timings

**Test case (Claude-driven):**
- *Setup:* Phase 3.2 passed.
- *Action:* run `roundtrip` with N = 10.
- *Expected:* every cycle's read-back equals the written value; the final value equals the original.
- *Pass signal:* the summary line reports `matches: 10/10` and `restored: true`, and the script exits 0.

**Completion criteria:**
- [x] 10/10 matches and original value restored
- [x] Median and maximum cycle time recorded
- [x] The write goes through `execute_luau`, since there is no dedicated set-property tool, and the write-up says so
- [x] Rik's view in Studio unchanged at the end (the boss asks him to glance at the Baseplate)

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/2, merged to `main` as bbb6a23. Files under `spikes/studio-bridge/evidence/`; write-up `docs/survey/0.2-studio-bridge-spike.md`.

---

## Phase 3.4 · Failure modes

**Goal:** know how the bridge fails, because spec §23 requires the adapter to tell "capability unavailable", "permission denied", "not connected", "incompatible revision" and "partial failure" apart.

**Deliverables:**
- `spikes/studio-bridge/evidence/failures/*.json`, one file per case
- A failure table in the write-up with columns: Case · How triggered · What the script saw · Spec §23 category it maps to · Distinguishable? (yes/no)

**Test case (Claude-driven; cases A and B need Rik):**
- *Setup:* Phase 3.3 passed.
- *Action:* run the preflight or roundtrip for each case:
  - **A.** MCP server toggled off in Studio (Rik)
  - **B.** Studio quit (Rik), then reopened with a new throwaway Baseplate
  - **C.** A made-up `studio_id`
  - **D.** An instance path that doesn't exist
  - **E.** A property name that doesn't exist
  - **F.** Luau that errors halfway through a two-step change, to see whether a partial change is reported
- *Expected:* each case fails without hanging (timeout ≤ 30 s), and the saved output says what went wrong.
- *Pass signal:* 6 files in `evidence/failures/`, each with a non-zero exit code or an error field, and no case runs longer than its timeout.

**Completion criteria:**
- [x] All six cases run, or marked BLOCKED with a reason
- [x] Each case mapped to a §23 category, or "can't tell"
- [x] The throwaway place is back to its original state after case F
- [x] Studio left open with the MCP server on

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/2, merged to `main` as bbb6a23. Files under `spikes/studio-bridge/evidence/`; write-up `docs/survey/0.2-studio-bridge-spike.md`.

---

## Phase 3.5 · Playtest probe (optional)

**Goal:** an early look at Studio's playtest tools, because roadmap item 4.2 calls playtest automation the riskiest piece and asks for a Phase 0 probe.

**Deliverables:**
- `spikes/studio-bridge/evidence/playtest-probe.json`
- A short "Playtest probe" section in the write-up

**Test case (Claude-driven):**
- *Setup:* Phase 3.4 done; Rik told through the boss that a playtest will start and stop.
- *Action:* `get_studio_state` → `start_stop_play` (start) → wait for play mode → `get_console_output` → `screen_capture` → `start_stop_play` (stop) → `get_studio_state`.
- *Expected:* state goes edit → play → edit; console output and one capture are returned.
- *Pass signal:* the saved JSON shows the edit → play → edit transitions and a non-empty capture.

**Completion criteria:**
- [x] Probe run, or marked NOT RUN with a reason (this phase doesn't block 0.2)
- [x] Studio back in edit mode
- [x] Findings feed Phase 4.2

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/2, merged to `main` as bbb6a23. Files under `spikes/studio-bridge/evidence/`; write-up `docs/survey/0.2-studio-bridge-spike.md`.

---

## Phase 3.6 · Write up and open the 0.2 PR

**Goal:** one PR for 0.2 with code, evidence and a write-up that 0.3, Tay's 0.4 and Phase 1 can build on.

**Deliverables:**
- `docs/survey/0.2-studio-bridge-spike.md` with sections: Route tested · How to run · Results (read, round trip, failures, playtest) · What Phase 1 can rely on · Gaps and open questions · Re-run on Tay's fixture place (to do when 0.6 lands)
- Branch `rik/0.2-studio-bridge-spike` pushed; PR titled `0.2: Studio bridge spike`

**Test case (Claude-driven):**
- *Setup:* Phases 3.1–3.4 done (3.5 optional).
- *Action:* push, open the PR, run `gh pr view --json body,url,files`.
- *Expected:* Roadmap says `completes 0.2` if 3.1–3.4 passed, otherwise `progresses 0.2`; Evidence lists each phase as PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE with the command and an output excerpt; the new dependency is named with its license; nothing under `evidence/` contains tokens, cookies or account data.
- *Pass signal:* `gh pr view` returns a URL; the body contains `0.2`, `Evidence`, the dependency's license and `Rik's agent`; `git grep -n -i -E "token|cookie|password|secret" -- spikes/` finds nothing sensitive.

**Completion criteria:**
- [x] PR open into `main`; template fully filled
- [x] Mechanical files (lockfiles, generated output) in their own commit, labelled mechanical
- [x] Write-up says the test ran on a throwaway place and must be re-run on the 0.6 fixture place
- [x] PR URL returned to the boss

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/2, merged to `main` as bbb6a23. Files under `spikes/studio-bridge/evidence/`; write-up `docs/survey/0.2-studio-bridge-spike.md`.
