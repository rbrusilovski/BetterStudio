# Stage 2 · 0.1 Inventory of Motion, Grade and Forge

- **End-user goal:** Rik and Tay can read, in one page, that no Motion, Grade or Forge implementation exists, what licensed tools and knowledge they can build the three skills on instead, how much each of the 17 spec capabilities would take to build, and the exact spec and roadmap wording to change because of it.
- **Validation:** the 0.1 PR contains `docs/survey/0.1-inventory.md` and `docs/decisions/0002-build-motion-grade-forge.md` (status `proposed`). The inventory has a 4-row "Where we looked" table, a "Reusable starting points" table of 8 or more rows with a license and a checked link in every row, and a 17-row coverage table. The decision proposes current → proposed wording for the spec and roadmap and changes no spec, roadmap or sheet content itself.
- **Testing layer:** AUTONOMOUS. Rik and Tay confirmed on 2026-12-12 that no code exists, so the worker needs no one during the stage. Tay is asked in the PR to confirm the "nothing exists" row and review decision 0002.
- **Depends on:** stage 1.
- **Worker:** `worker-0.1`, branch `rik/0.1-inventory`. Brief: [`boss/briefs/0.1.md`](../boss/briefs/0.1.md).

---

## Phase 2.1 · Confirm nothing exists

**Goal:** a recorded, checkable answer to "do Motion, Grade or Forge implementations exist anywhere we can import from?"

**Deliverables:**
- `docs/survey/0.1-inventory.md` with a `## Where we looked` table. Columns: Where · Method · Result. Rows:
  - this repo: the `git grep` command run and its output
  - Rik: none
  - Tay: none, confirmed 2026-12-12
  - Roblox Assistant's built-in skills: docs only
- A one-sentence result under the table saying no implementations exist

**Test case (Claude-driven):**
- *Setup:* worktree on `rik/0.1-inventory`, branched from `origin/main`.
- *Action:* run `git grep -n -i -E "motion|grade|forge" -- ':!BetterStudio_AI_Capability_Platform.md' ':!roadmap/' ':!docs/'` (or a tighter variant, recorded exactly) and paste the command and output; read the Roblox docs page that describes Assistant's built-in skills.
- *Expected:* no implementation of any of the three skills turns up.
- *Pass signal:* the table has those 4 rows, each with a method and a result, and the one-sentence result is present.

**Completion criteria:**
- [x] 4 rows, each with method and result
- [x] The `git grep` command and its output pasted
- [x] One-sentence result: no implementations exist

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/6, merged to `main` as b44d5b7.

---

## Phase 2.2 · Survey what we can build on

**Goal:** a licensed, checked list of tools and knowledge the three skills can start from instead of an existing implementation.

**Deliverables:**
- A `## Reusable starting points` table in the inventory. Columns: Name · What it covers · Helps Motion/Grade/Forge · Knowledge-only or working tool · License (SPDX) · Link · How checked. At least these rows:
  - Studio's built-in MCP tools (`generate_mesh`, `generate_material`, `screen_capture` and others)
  - Studio's 3D Importer
  - Roblox Assistant's built-in skills
  - `nonlooped/roblox-suite` (roblox-animation)
  - `TabooHarmony/roblox-brain` (roblox-lighting, roblox-building)
  - `roble3/cc-blender-skill` (blender-export)
  - two or more Blender-side tools for rigs or export

**Test case (Claude-driven):**
- *Setup:* Phase 2.1 done.
- *Action:* read each repository's LICENSE file and each source page; check every link and record URL → status.
- *Expected:* every row has a license, or "none: can't reuse" (flagged), and a link that returned 200.
- *Pass signal:* 8 or more rows; no empty License or Link cell; the link-check output (URL → status) is saved and pasted into the PR.

**Completion criteria:**
- [x] 8 or more rows
- [x] Every License cell an SPDX ID, or "none: can't reuse", flagged
- [x] Only MIT, Apache-2.0, BSD or similar called reusable
- [x] Link-check output saved for the PR

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/6, merged to `main` as b44d5b7.

---

## Phase 2.3 · Spec coverage and decision 0002

**Goal:** show what each spec capability would take to build, and propose how to build the three skills and how to fix the spec and roadmap.

**Deliverables:**
- A `## Coverage against the spec` table in the inventory: one row for each of the 17 executable capabilities in spec §14.01–14.03 (Motion 6, Grade 5, Forge 6). Columns: Skill · Capability · Starting point that helps (or none) · Build effort (S/M/L, labelled as an estimate)
- `docs/decisions/0002-build-motion-grade-forge.md` from [`docs/decisions/0000-template.md`](../../../../docs/decisions/0000-template.md), status `proposed`, Roadmap IDs `0.1, 3.7, 5.1`, with:
  - options: build from scratch / build on licensed open-source knowledge / wait
  - how it fits decision 0001 (Studio through the built-in MCP) and decision 0003 (Rust core, Blender Python for geometry), saying whether each is accepted or proposed
  - a `## Proposed text changes` section, current → proposed wording, for: the spec overview line "Motion, Grade, and Forge are the starting point", §15's "Existing Motion, Grade and Forge implementations must be inspected and imported…", §27 directive 004's row, roadmap items 0.1, 3.7 and 5.1, and the matching progress-sheet descriptions

**Test case (Claude-driven):**
- *Setup:* Phase 2.2 done.
- *Action:* write the table and the decision, then run `grep -n 'Status:\*\* proposed' docs/decisions/0002-*.md && git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/`.
- *Expected:* 17 rows; the decision is `proposed`; the spec, roadmap and sheet are untouched.
- *Pass signal:* 17 coverage rows; the grep prints a line; the diff stat prints nothing.

**Completion criteria:**
- [x] 17 capabilities rated, efforts labelled as estimates
- [x] Decision `proposed`, with the three options and fit with 0001 and 0003
- [x] Proposed text changes cover all the listed places
- [x] Spec, roadmap files and sheet untouched

**Status:** [x]

**Notes:** Rik accepted decision 0002 on 2026-12-12. Its proposed wording was applied to the spec, the roadmap (0.1, 3.7, 5.1) and the sheet in the same PR, after the worker's checks passed. Evidence in https://github.com/rbrusilovski/BetterStudio/pull/6, merged to `main` as b44d5b7.

---

## Phase 2.4 · Open the 0.1 PR

**Goal:** one PR for 0.1 that follows `AGENTS.md` and the PR template.

**Deliverables:**
- Branch `rik/0.1-inventory` pushed; PR into `main` titled `0.1: Inventory of Motion, Grade and Forge`

**Test case (Claude-driven):**
- *Setup:* Phases 2.1–2.3 done.
- *Action:* push, open the PR with `gh pr create --base main --head rik/0.1-inventory --title ... --body-file ...`, then `gh pr view --json body,url`.
- *Expected:* every template section filled (What this does, Roadmap, Evidence, Made by: "Rik's agent"); Roadmap says `completes 0.1`; Evidence lists each check as PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE.
- *Pass signal:* `gh pr view` returns a URL, and the body contains `0.1`, `Evidence`, `0002` and `Rik's agent`.

**Completion criteria:**
- [x] PR open into `main`; nothing pushed to `main`
- [x] Template fully filled; no new dependencies; no third-party text copied in
- [x] The Roadmap IDs check comments on the PR
- [x] PR asks Tay to confirm the "nothing exists" row and review decision 0002
- [x] PR URL returned to the boss

**Status:** [x]

**Notes:** Evidence in https://github.com/rbrusilovski/BetterStudio/pull/6, merged to `main` as b44d5b7.
