# 1.7 diagnostic, macOS, 2026-12-15 / 2026-12-16

- Studio version: 0.751.0.7511587 for run2 (read from the running Studio's crash-handler annotation). Run1 was on the build before it; see "Studio update" below.
- macOS version: 27.2.1
- Run: run1 passed (D1–D6, all steps). run2 re-ran D4 only (`BETTERSTUDIO_DIAG_STEPS=D4`) and passed: `test result: ok. 1 passed`. Run1's D4 recorded no Undo presses (`"undo_presses": []`), which is why D4 was re-run.
- D2: what Studio showed while the MCP server was off: _(Rik: fill in from run1)_
- D3: did Studio ask anything when closing or opening? Did the MCP server stay on? _(Rik: fill in from run1)_
- D4 (run2, fresh copy `fixture-run-c`, not saved):
  - The Undo item before the first press: the macOS menu bar's Edit menu says only "Undo". Studio 0.751 shows no step name there.
  - The three cut-off writes (0.15, 0.35, 0.55): the readback ~110 ms later found the first two "not_landed", but each had landed by the next write's "before" read (0 → 0.15 → 0.35). The third read back as "landed" (0.55). So all three landed, two of them after the readback.
  - Undo presses (Edit > Undo with the 3D view focused, one per prompt):
    1. 0.55 → 0.35 (undid write 3)
    2. 0.35 → 0.15 (undid write 2)
    3. 0.15 → 0 (undid write 1, back to the original)
  - Each write left exactly one undo step. No press was spent on a do-nothing step from the check's `return version()` call: either it leaves no step Undo stops on, or it comes before the writes.
- Anything surprising:
  - **Studio update broke the contract check.** Studio 0.751 added an optional `timeout` to `execute_luau` and a required `datamodel_type` (Edit/Client) to `screen_capture`. Under the old snapshot, `studio.probe/build` and `studio.set_properties` turned off, and the diagnostic refused at start. Fixed in commit 084bd9d on `rik/1.7-diag`: a new live recording, `tests/fixtures/tools/0.751-macos.json`, and a regenerated snapshot.
  - `live_contract` can't report this kind of change itself: its start-up guard needs `studio.probe/build`, which the mismatch turns off. The list was recorded by hand straight from `StudioMCP` (evidence: `roadmap/plans/phase-1-conflict-reconnect/evidence/macos-2026-12-16-tools/tools-list.json`).
  - `list_roblox_studios` listed two Studio ids while only one Studio process was running and no place was open.
  - D4 "not_landed" at ~110 ms isn't final: a write can still land after the readback. Run1 showed the same thing (its third try's "before" read 0.35).
