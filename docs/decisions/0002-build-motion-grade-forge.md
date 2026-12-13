# 0002. Build Motion, Grade and Forge as new skills on licensed starting points

- **Status:** accepted
- **Date:** 2026-12-12
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 0.1, 3.7, 5.1
- **Supersedes:** none

## Context

The spec assumes Motion, Grade and Forge already exist and only need importing:

- Overview (§2): "Motion, Grade, and Forge are the starting point for this library."
- §15: "Existing Motion, Grade and Forge implementations must be inspected and imported rather than discarded or rewritten solely to fit a new folder convention."
- §10 directive table and §27 directive 004: "Motion, Grade, and Forge integration" / "Integrate existing Motion, Grade and Forge without removing their useful standalone capabilities."
- Roadmap 0.1 ("so they get imported rather than rewritten"), 3.7 ("Bring the existing Forge into the package format") and 5.1 ("Finish directive 004").

The 0.1 inventory ([`docs/survey/0.1-inventory.md`](../survey/0.1-inventory.md)) found that **no implementation exists**: nothing in this repo, nothing with Rik, nothing with Tay (confirmed 2026-12-12), and no Motion, Grade or Forge among Roblox Assistant's built-in skills. It lists 15 starting points (10 reusable under MIT, Apache-2.0, MIT OR Apache-2.0 or CC-BY-4.0; 5 flagged as proprietary or copyleft) and rates all 17 capabilities in spec §14.01–14.03: Motion 1 S, 3 M, 2 L; Grade 3 S, 2 M; Forge 5 M, 1 L (estimates).

What still holds from the spec: §14.01–14.03 define what each skill must do, §13.4 defines the package contract (including `license_manifest`), §13.4 and §19 put shared logic in `toolkit/`, and §14 requires fixtures, negative fixtures and a held-out task for each skill. None of that depends on an earlier implementation.

## Decision

Build Motion, Grade and Forge as **new** BetterStudio skill packages (§13.4), starting from the licensed sources in the 0.1 inventory:

1. **Knowledge packages** are written by us, citing and drawing on MIT and CC-BY-4.0 sources (inventory rows #4, #5, #6, #15). Third-party text is not pasted in; where a passage is adapted, the source and license go in the package's `licenses.json`.
2. **Executable capabilities** are toolkit operations (§13.4, §19). Studio-side operations call Studio's built-in MCP tools through the decision 0001 adapter. Geometry and rig operations run as Blender Python. Core-side analysis (image statistics, file reading, mesh statistics) uses permissive libraries (#7, #11–#14), each named as a dependency with its license in the PR that adds it.
3. **Copyleft and proprietary sources** (#1–#3, #9, #10) are never copied. Roblox services are called at runtime; Rigify may be driven inside the user's own Blender; the GPL Roblox animation add-on is background reading only.
4. **Order:** Forge first, because roadmap 3.7 and the MVP slice need it; within Forge, `asset.export`, `mesh.inspect` and `asset.compare` before `asset.import`. Then Grade (cheapest: 3 S, 2 M), then Motion. `animation.retarget`, `animation.contact_analysis` and `asset.import` start as preview capabilities until their gates pass.
5. **Uploads:** `asset.import` routes that upload to Roblox (Open Cloud, `rbx-import-asset`, the Roblox Blender plugin) stay off by default and need Rik's approval per use, as AGENTS.md and spec §13.6 require.
6. **Standalone use:** each of the three packages is designed so it can also be distributed on its own where practical, which keeps the intent of directive 004.

## Options considered

| Option | What it means | Why chosen or not |
|---|---|---|
| A. Build from scratch | Write all knowledge and tools ourselves, ignoring outside sources | Not chosen. Same end result as B but slower, and throws away checked MIT/Apache-2.0 work (glTF exporter, meshoptimizer, xatlas, rbx-dom, `image`) and well-sourced knowledge. |
| **B. Build on licensed open-source knowledge and tools (chosen)** | New packages; reuse only permissive sources; call Roblox's own tools through the 0001 adapter | Chosen. 15 of 17 capabilities have a named starting point (`animation.contact_analysis` and `grade.compare` have none ready); the three L items are known up front. Keeps the license trail §13.4 asks for. |
| C. Wait | Hold 3.7 and 5.1 until an implementation appears (from Tay, a third party, or Roblox adding these skills to Assistant) | Not chosen. Rik and Tay confirmed nothing exists; nothing is known to be coming, and 3.7 is on the MVP path (Phase 3 gate). Revisit only if Roblox ships equivalent built-in skills before Phase 3 starts. |

## Fit with other decisions

- **0001 (accepted): Studio only through the built-in Studio MCP, behind a BetterStudio adapter.** Fits. Every Studio-side capability in the inventory's coverage table uses built-in tools (`inspect_instance`, `execute_luau`, `screen_capture`, `video_capture`, `start_stop_play`, `insert_asset`, `generate_animation`), called through the adapter, never directly from a skill. 0001's gaps carry over: writes such as `grade.apply` go through `execute_luau` with a separate readback, and there is no revision counter, so the adapter's conflict check applies.
- **0003 (accepted in [PR #5](https://github.com/rbrusilovski/BetterStudio/pull/5)): Rust core service, Blender Python for geometry.** Fits: rbx-dom and `image` are Rust; meshoptimizer and xatlas are C/C++ libraries usable from Rust (a binding crate would be a new dependency, named when added); mesh, UV, rig and bake work runs as Blender Python. If a later record supersedes 0003, only the core-side libraries in rows #11–#14 need replacing; the Blender-side and Studio-side plans are unaffected.

## Proposed text changes

Rik or Tay make these edits; this PR changes none of them. Spec line numbers are from `origin/main` at `c676d19`.

**Applied:** after Rik accepted this decision, items 1–7 were made later in the same PR ([PR #6](https://github.com/rbrusilovski/BetterStudio/pull/6), commit `1ac1a24`) and item 8 in the progress sheet, both on 2026-12-12. The "Current" text quoted below no longer exists.

### Spec (`BetterStudio_AI_Capability_Platform.md`)

1. **§2, line 31**
   - Current: "Motion, Grade, and Forge are the starting point for this library."
   - Proposed: "Motion, Grade, and Forge are the first skills built for this library. No earlier implementation exists (roadmap 0.1, decision 0002); they are built new on the shared toolkit, Studio's built-in MCP tools and permissively licensed knowledge and libraries."
2. **§15, line 973**, second to fourth sentences
   - Current: "Existing Motion, Grade and Forge implementations must be inspected and imported rather than discarded or rewritten solely to fit a new folder convention. Establish a capability inventory and compatibility wrappers. Preserve their standalone distribution where practical."
   - Proposed: "No earlier Motion, Grade or Forge implementation exists (roadmap 0.1). Build them as new packages on the shared toolkit, reusing only permissively licensed tools and knowledge from the 0.1 capability inventory and recording each source in the package's license manifest. Keep the inventory current; compatibility wrappers apply to third-party tools a skill wraps. Design each of the three so it can also be distributed standalone where practical."
3. **§10 directive table, line 326**
   - Current: "| 004 | Motion, Grade, and Forge integration |"
   - Proposed: "| 004 | Motion, Grade, and Forge build |"
4. **§27 directive 004 row, line 1416**, "Build work" cell (exit gate unchanged)
   - Current: "Integrate existing Motion, Grade and Forge without removing their useful standalone capabilities."
   - Proposed: "Build Motion, Grade and Forge as new packages on the shared toolkit from the 0.1 inventory's licensed starting points; keep each usable standalone where practical."

### Roadmap

5. **0.1** in `roadmap/phases/phase-0-survey.md` (table row line 20, heading line 28, description line 32) and `roadmap/ROADMAP.md` (ID index line 54)
   - Current title: "Inventory existing Motion, Grade and Forge"
   - Proposed title: "Inventory starting points for Motion, Grade and Forge"
   - Current description: "List what each already does, its tools, formats and licenses, so they get imported rather than rewritten (§15)."
   - Proposed description: "Confirm whether any implementation exists, list the licensed tools and knowledge each skill can be built on, and estimate the effort for each capability in §14.01–14.03 (§15)."
6. **3.7** in `roadmap/phases/phase-3-mvp-slice.md` (table row line 26, heading line 68, description line 72) and `roadmap/ROADMAP.md` (ID index line 101)
   - Current title: "Forge packaged as a skill"
   - Proposed title: "Forge built as a skill"
   - Current description: "Bring the existing Forge into the package format with fixtures and negative cases."
   - Proposed description: "Build Forge in the package format from the 0.1 starting points, with fixtures and negative cases. Upload-based import stays off unless Rik approves it."
7. **5.1** in `roadmap/phases/phase-5-skill-library.md` (description line 35); title "Motion and Grade" unchanged
   - Current description: "Finish directive 004: rig-aware animation and reference-driven lighting, each with its tools."
   - Proposed description: "Finish directive 004: build rig-aware animation (Motion) and reference-driven lighting (Grade) from the 0.1 starting points, each with its tools."

### Progress sheet

8. Rows **0.1**, **3.7** and **5.1**: set the title and description cells to the proposed roadmap text in items 5–7 above. Current sheet wording was not read (the agent has no sheet access); it is assumed to copy the roadmap text quoted above. Status and Owner are not part of this change.

## Consequences

- Easier: the plan matches reality. 3.7 and 5.1 become build tasks with named starting points and estimates instead of import tasks with nothing to import. Every reused source is permissively licensed and recorded.
- Harder: three skills are built rather than wrapped, so Phase 3 and Phase 5 carry more work than the roadmap implied, especially the L items (`animation.retarget`, `animation.contact_analysis`, `asset.import`).
- `asset.import` depends on an approval question: every automated route found uploads permanent assets to Roblox.
- Revisit if: an implementation turns up after all (then §15's import rule applies again), Roblox ships built-in skills that cover these capabilities, or a later record supersedes 0003 (accepted unchanged in PR #5).
