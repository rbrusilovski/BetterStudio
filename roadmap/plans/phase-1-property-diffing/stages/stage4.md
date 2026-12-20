# Stage 4 · Live run on Rik's Mac

- **End-user goal:** Rik has seen, on his own Studio, a person's edit to one property not stop an agent's write to another, an edit to the same property stop it with a report naming that property and both values, `studio.read` list what changed, and one Undo revert only the agent's write.
- **Validation:** every step in the 1.11 section of `core/LIVE.md` matches on real Studio, with Rik's output saved under `evidence/macos-<date>/`.
- **Testing layer:** HUMAN-INTERRUPTED (4.2: Rik's hands in Studio; Claude can't see Studio's undo history or make a person's edit).
- **Depends on:** stages 1–3.

---

## Phase 4.1 · Live steps written

**Goal:** Rik can run the check in about ten minutes from one page.

**Deliverables:**
- A new section in `core/LIVE.md`, "1.11 property-level conflicts", following the file's existing format (Before you start, Setup, Steps, What to send back). Steps, on a `fixture-run-*` copy with Studio's MCP server on:
  1. `betterstudio op run studio.read` on `Workspace.FixtureLab.RoundTrip` (a Part in the fixture); note the revision R1
  2. **Rik** changes the Part's `Color` in Studio's Properties panel
  3. `studio.read` again → `changed_properties` lists `Color` (before, after), revision R2
  4. `studio.set_properties` `Size` with `--expected-revision R1` → `succeeded`, `rebased_from: R1`, warning names `Color`; exit 0
  5. Note step 4's revision R3. **Rik** changes `Size` in Studio; `studio.read` sees it (R4); `studio.set_properties` `Size` with `--expected-revision R3` → `stale_revision`, exit 6, report `properties` = `Size` with the value at R3 and the value now, hint names `Size`
  6. `studio.set_properties` with `conflict_scope: "instance"` and an older revision → refused as before 1.11
  7. **Rik** presses Undo once → only step 4's `Size` write reverts; `Color` stays as Rik set it
  8. One Claude Code prompt (MCP): "Read <Part>, then set its Transparency to 0.5 using the revision you read" while Rik changes `Color` between the two → the write succeeds and Claude Code reports the warning
- The Studio-free part (the fake server) re-run on Linux by the worker, exit codes matching the table

**Test case (Claude-driven):**
- *Setup:* the fake server.
- *Action:* run the section's Studio-free commands as written, record each exit code.
- *Expected:* each exit code and the shape of each JSON answer match the section's table.
- *Pass signal:* every row matches; the report lists each command, its exit code and the expected one.

**Completion criteria:**
- [x] Test passes
- [x] No real Studio id, user name or home path in the section
- [x] The section names the fixture Part and properties that exist in `fixtures/roblox/` (checked against the fixture's README)

**Status:** [x]

**Notes:** 4.1 written by worker-1.11b (81f79c5). 4.2: Rik's run 2026-12-19 at 1c647f6, 12 of 12 PASS, `evidence/macos-2026-12-19/`; LIVE.md updated for BrickColor and step 8's revisions (7b723b7).

---

## Phase 4.2 · Live run on macOS (Rik)

**Goal:** real Studio does what the fake does.

**Deliverables:**
- Rik's output for steps 1–8, saved by the boss under `evidence/macos-<date>/` (scrubbed of Studio ids, user names, home paths) in a `plan:` commit
- Each step recorded PASS or FAIL in this phase's Notes, with the Studio version

**Test case (Claude-driven, handed to Rik):**
- *Setup:* Rik's Mac, a `fixture-run-*` copy open, Studio's MCP server on, the branch built (`cargo build --locked -p betterstudio-cli`).
- *Action:* Rik follows the 1.11 section of `core/LIVE.md` and sends back the JSON and exit codes (or lets the boss run the CLI steps through a Remote Control session while he does the Studio edits and the Undo).
- *Expected:* every step as written.
- *Pass signal:* the boss reads all 8 steps' output and each matches; Rik confirms step 7 (Undo reverted only the write) in words.

**Completion criteria:**
- [x] Every step PASS, or a failure fixed by the owning worker and the failing step re-run by Rik
- [x] Evidence committed and scrubbed
- [x] Studio version recorded

**Status:** [x]

**Notes:** 4.1 written by worker-1.11b (81f79c5). 4.2: Rik's run 2026-12-19 at 1c647f6, 12 of 12 PASS, `evidence/macos-2026-12-19/`; LIVE.md updated for BrickColor and step 8's revisions (7b723b7).
