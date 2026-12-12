# Stage 2 · 0.1 Inventory of Motion, Grade and Forge

- **End-user goal:** Rik and Tay can read, in one page per skill, what Tay's existing Motion, Grade and Forge already do: their tools, the formats they read and write, their dependencies and licenses, and how each lines up with the spec. Phases 3.7 and 5.1 can then bring them in without rewriting them (§15).
- **Validation:** the 0.1 PR contains `docs/survey/0.1-inventory.md` and `docs/decisions/0002-import-motion-grade-forge.md`. Every capability in the inventory points to a file path at a pinned commit of Tay's code and says whether it was read in code or actually run. The decision record is `proposed` and changes no spec or roadmap file.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 2.1 needs Rik and Tay to say where the code lives and give read access. Running any of Tay's tools (Phase 2.2) needs Rik's approval through the boss.
- **Depends on:** stage 1.
- **Worker:** `worker-0.1`, branch `rik/0.1-inventory`. Brief: [`boss/briefs/0.1.md`](../boss/briefs/0.1.md).

---

## Phase 2.1 · Locate Tay's code and pin a version

**Goal:** the worker can read Tay's Motion, Grade and Forge at one fixed commit or snapshot, and the write-up records exactly which.

**Deliverables:**
- `docs/survey/0.1-inventory.md` with a `## Source` section: where each skill lives (repo URL, branch or folder), the commit hash or snapshot date, how access was given, and who owns the code

**Test case (Claude-driven, after Rik supplies the location):**
- *Setup:* Rik has told the boss where the code is, and Rik's GitHub account (or the worktree) can read it.
- *Action:* clone or fetch it read-only outside the BetterStudio worktree (for example to a temporary folder), then run `git rev-parse HEAD` (or record the snapshot date) and a file listing per skill.
- *Expected:* one pinned version per skill and a top-level file listing for each.
- *Pass signal:* the `## Source` table has a row for Motion, Grade and Forge, each with a location and a commit hash or date, and the listing output is pasted into the PR.

**Completion criteria:**
- [ ] All three skills located, or the missing one named
- [ ] Version pinned for each
- [ ] Tay's code not copied into the BetterStudio repo. The inventory reads it in place; importing is roadmap 3.7 and 5.1
- [ ] Tay named as owner, with whatever license or terms he states

**Status:** [ ]

**Notes:** If the code isn't somewhere the worker can read (for example only on Tay's computer), return `NEEDS RIK:` asking Tay to push it to a repo Rik can read.

---

## Phase 2.2 · Inventory each skill

**Goal:** a factual capability inventory for each of the three skills, the "establish a capability inventory" step that §15 asks for.

**Deliverables:**
- One section per skill in `docs/survey/0.1-inventory.md` with these subsections:
  - **What it does:** in Tay's words, from its docs or README
  - **Entry points:** how a person or agent starts it
  - **Tools:** each executable tool or script, with its path, inputs, outputs and side effects
  - **Formats:** in and out
  - **Dependencies:** with licenses
  - **Tests and fixtures**
  - **Standalone use:** can it be used outside BetterStudio today?
  - **Read or run:** for each capability, whether it was read in code or actually run, with output

**Test case (Claude-driven):**
- *Setup:* Phase 2.1 done.
- *Action:* read each skill's docs and code at the pinned version. Run its own tests or tools only if Rik approves through the boss and they run locally with no uploads, publishing or network writes.
- *Expected:* every tool listed has a source path that exists at the pinned commit.
- *Pass signal:* a check script confirms that every path cited in the inventory exists at the pinned commit (`git cat-file -e <commit>:<path>` per path), with zero misses; its output is pasted into the PR.

**Completion criteria:**
- [ ] All eight subsections filled for each of the three skills
- [ ] Every cited path exists at the pinned commit
- [ ] Every dependency has a license, or `unknown` (flagged)
- [ ] Nothing described as working unless it was run; the rest marked "read in code"

**Status:** [ ]

**Notes:**

---

## Phase 2.3 · Compare with the spec and propose how to import (decision 0002)

**Goal:** show what each skill already covers against spec §14.01–14.03 and §13.4, and propose how BetterStudio brings them in without rewriting them or breaking their standalone use (§15).

**Deliverables:**
- A `## Coverage against the spec` table in `docs/survey/0.1-inventory.md`. Columns: Skill · Spec capability (for example `rig.inspect`, `grade.apply`, `mesh.inspect`, `asset.import`) · Present / partial / missing · Evidence (path or run output)
- A `## Package contract gaps` list: what each skill needs to fit the §13.4 package (manifest, `SKILL.md` entry point, tool manifest, license and compatibility files) as a thin wrapper, without changing its code
- `docs/decisions/0002-import-motion-grade-forge.md` from [`docs/decisions/0000-template.md`](../../../../docs/decisions/0000-template.md), status `proposed`, Roadmap IDs `0.1, 3.7, 5.1`. Options considered, at least:
  - Tay's repo stays separate and BetterStudio pins a version (for example a git submodule or package dependency)
  - Copy the code into `skills/` with its history
  - Rewrite (listed to explain why not, given §15)

  Each option is judged on keeping standalone distribution, licensing, and how updates flow

**Test case (Claude-driven):**
- *Setup:* Phase 2.2 done.
- *Action:* fill the coverage table from the inventory, write the decision, then run `grep -n 'Status:\*\* proposed' docs/decisions/0002-*.md && grep -c '^## ' docs/decisions/0002-*.md && git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/`.
- *Expected:* every capability listed in spec §14.01–14.03 for the three skills has a row; the decision is `proposed` with at least 4 sections; the spec and roadmap are untouched.
- *Pass signal:* the coverage table has a row for each of the 17 capabilities named in §14.01–14.03 (Motion 6, Grade 5, Forge 6); the first grep prints a line; the section count is ≥ 4; the diff stat is empty.

**Completion criteria:**
- [ ] All 17 spec capabilities rated with evidence
- [ ] Wrapper gaps listed per skill
- [ ] Decision `proposed`, leaving acceptance to Rik and Tay (Tay owns the code, so his view is recorded)
- [ ] Spec and roadmap files untouched

**Status:** [ ]

**Notes:**

---

## Phase 2.4 · Open the 0.1 PR

**Goal:** one PR for 0.1 that follows `AGENTS.md` and the PR template.

**Deliverables:**
- Branch `rik/0.1-inventory` pushed; PR into `main` titled `0.1: Inventory of Motion, Grade and Forge`

**Test case (Claude-driven):**
- *Setup:* Phases 2.1–2.3 done.
- *Action:* push, open the PR with `gh pr create --base main --head rik/0.1-inventory --title ... --body-file ...`, then `gh pr view --json body,url`.
- *Expected:* body has every template section filled (What this does, Roadmap, Evidence, Made by: "Rik's agent"); Roadmap says `completes 0.1` if all three skills were inventoried, otherwise `progresses 0.1`; Evidence lists each check as PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE.
- *Pass signal:* `gh pr view` returns a URL, and the body contains `0.1`, `Evidence` and `Rik's agent`.

**Completion criteria:**
- [ ] PR open into `main`; nothing pushed to `main`
- [ ] Template fully filled; no new dependencies, and none of Tay's code copied in
- [ ] The Roadmap IDs check comments on the PR
- [ ] PR asks Tay to check the inventory of his own code for accuracy
- [ ] PR URL returned to the boss

**Status:** [ ]

**Notes:**
