# Stage 2 · 0.1 Inventory of Motion, Grade and Forge

- **End-user goal:** Rik and Tay can read, in one page, whether any Motion, Grade or Forge implementation exists, which outside tools could be built on instead (each with its license), and a proposed change to the spec and roadmap if nothing exists.
- **Validation:** the 0.1 PR contains `docs/survey/0.1-inventory.md` and `docs/decisions/0002-build-motion-grade-forge.md`. Every claim in the inventory names how it was checked. Every reusable tool has a license and a working source link. The decision record is `proposed` and lists the exact spec and roadmap lines it would change, without changing them.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 2.1 needs Tay's answer, relayed by Rik through the boss. Everything else the worker can check itself.
- **Depends on:** stage 1.
- **Worker:** `worker-0.1`, branch `rik/0.1-inventory`. Brief: [`briefs/0.1.md`](briefs/0.1.md).

---

## Phase 2.1 · Confirm what exists

**Goal:** a recorded answer to "do Motion, Grade or Forge exist, and where?", with how each place was checked.

**Deliverables:**
- `docs/survey/0.1-inventory.md`, sections `## What we looked for`, `## Where we looked`, `## Result`

**Test case (Claude-driven):**
- *Setup:* worktree on `rik/0.1-inventory`.
- *Action:* search the repo (`git grep -n -i -E "motion|grade|forge"` outside the spec and roadmap), list any `skills/` or `toolkit/` folders, and record Rik's answer (none) and Tay's answer (from the boss, or `pending`).
- *Expected:* the `## Where we looked` table has one row per place: repo, Rik, Tay, Roblox's built-in Studio MCP `skill` tool (checked through docs only). Each row gives the method and the result.
- *Pass signal:* `grep -c '^| ' docs/survey/0.1-inventory.md` is at least 5 (header plus 4 rows), and the Tay row says either his answer or `pending`.

**Completion criteria:**
- [ ] Repo search command and its output pasted into the write-up
- [ ] Rik's answer recorded
- [ ] Tay's answer recorded, or `pending` and flagged to the boss as a blocker for `completes 0.1`
- [ ] Result stated in one sentence

**Status:** [ ]

**Notes:** If Tay has implementations, stop after this phase and return BLOCKED with where they are. The plan gets revised to inventory them instead.

---

## Phase 2.2 · Survey reusable outside capabilities

**Goal:** a table of existing tools that Forge, Motion or Grade could build on, so later phases import instead of rewrite (§15's intent).

**Deliverables:**
- `## Reusable capabilities` section in `docs/survey/0.1-inventory.md`, a table with columns: Name · What it does · Helps which skill · License · Source link · How it was checked

**Test case (Claude-driven):**
- *Setup:* Phase 2.1 done.
- *Action:* research at least these groups:
  - Roblox Studio's built-in MCP tools relevant to the three skills (`generate_mesh`, `generate_material`, `generate_animation`, `screen_capture`, `insert_asset`, `skill`) from <https://create.roblox.com/docs/studio/mcp>
  - Studio's supported 3D importer and the formats it accepts
  - Open-source Blender→Roblox export tools
  - Roblox's own lighting and animation documentation that Grade and Motion would rely on

  Fetch each source link and record its HTTP status.
- *Expected:* every row has a license (or `unknown`, flagged) and a source link that returned 200.
- *Pass signal:* the table has at least 6 rows; no row has an empty License or Source cell; the worker's link-check output (URL → status) is pasted into the PR.

**Completion criteria:**
- [ ] At least 6 rows
- [ ] License filled for every row (`unknown` counts as filled but is flagged)
- [ ] Every link checked, with statuses in the PR evidence
- [ ] No tool described as working unless the worker ran it; doc-only findings say "docs only"

**Status:** [ ]

**Notes:**

---

## Phase 2.3 · Propose the plan change (decision 0002)

**Goal:** a proposed decision record that switches Motion, Grade and Forge from "import existing" to "build new", naming every spec and roadmap line affected.

**Deliverables:**
- `docs/decisions/0002-build-motion-grade-forge.md` from [`docs/decisions/0000-template.md`](../../../docs/decisions/0000-template.md), status `proposed`, Roadmap IDs `0.1, 3.7, 5.1`
- A `## Proposed text changes` section in the decision listing each affected line with current and proposed wording. At least: spec §15 (second sentence), the spec §27 table row for directive 004, roadmap `0.1` description, `3.7` description, `5.1` description, and the matching progress-sheet descriptions

**Test case (Claude-driven):**
- *Setup:* Phases 2.1–2.2 done, and 2.1's result is "none exist".
- *Action:* write the decision, then run `grep -n 'Status:\*\* proposed' docs/decisions/0002-*.md && grep -c '^## ' docs/decisions/0002-*.md && git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/`.
- *Expected:* status line found; at least 5 `##` sections (Context, Decision, Options considered, Consequences, Proposed text changes); no changes to the spec or roadmap files.
- *Pass signal:* the first grep prints one line, the count is ≥ 5, and the diff stat is empty.

**Completion criteria:**
- [ ] Decision record uses the template and is `proposed`
- [ ] Every affected line listed with current and proposed wording
- [ ] Spec and roadmap files untouched (changes happen in a follow-up PR after Rik and Tay accept)
- [ ] Options considered include "wait for Tay's code" and "build new"

**Status:** [ ]

**Notes:** If Tay has implementations, this phase is replaced by a compatibility-wrapper plan; see Phase 2.1's notes.

---

## Phase 2.4 · Open the 0.1 PR

**Goal:** one PR for 0.1 that follows `AGENTS.md` and the PR template.

**Deliverables:**
- Branch `rik/0.1-inventory` pushed; PR into `main` titled `0.1: Inventory of Motion, Grade and Forge`

**Test case (Claude-driven):**
- *Setup:* Phases 2.1–2.3 done.
- *Action:* push, open the PR with `gh pr create --base main --head rik/0.1-inventory --title ... --body-file ...`, then `gh pr view --json body,url`.
- *Expected:* body has every template section filled (What this does, Roadmap, Evidence, Made by: "Rik's agent"); Roadmap says `completes 0.1` if Tay's answer is in, otherwise `progresses 0.1`; Evidence lists each check as PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE.
- *Pass signal:* `gh pr view` returns a URL, and the body contains `0.1`, `Evidence` and `Rik's agent`.

**Completion criteria:**
- [ ] PR open into `main`; nothing pushed to `main`
- [ ] Template fully filled; no new dependencies
- [ ] The Roadmap IDs check comments on the PR
- [ ] PR URL returned to the boss

**Status:** [ ]

**Notes:**
