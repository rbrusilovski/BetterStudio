# macOS live run 1 and recording check (2026-12-14)

- **Who / where:** Rik, macOS, Roblox Studio 0.750.0.7502041, server RobloxStudio 1.0.0, fixture copies `fixture-run-a.rbxlx` (run) and `fixture-run-b.rbxlx` (check), both `fixture-place/1`, Edit mode. Launch: default `StudioMCP`.
- **Branch under test:** `claude/project-thread-ayja3q` at the stage 6.1 head (3cd8b67 code).
- **Scrubbing:** Studio ids are `<studio-id>`, fixture instance UniqueIds `<unique-id>`, home paths `<home>`. Short JSON objects were joined onto one line and repeated error blocks written once as `[ERR]`; values are unchanged. The unabridged scrubbed text stayed on Rik's Mac.

## Result of run 1: FAIL (blocking)

`cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --skip live_offline` → `3 passed; 5 failed` (first run), `1 passed; 5 failed` (re-run of 6), `live_smoke` alone failed in 0.77 s.

- Every write came back `{"refused":{"reason":"recording_unavailable"},"template":"set_properties/1"}`: `ChangeHistoryService:TryBeginRecording` returns nil inside `execute_luau`. No write landed.
- Failed because of that: `live_smoke`, `live_error_texts` (F), `live_partial_and_conflict` (partial), `live_undo_cost`.
- `live_twins` failed separately: `inspect_instance` answers a duplicate path with `{"note":"Multiple instances found ...","count":2,"matches":[...]}` (both matches with `uniqueId`); the adapter mapped it to `capability_unavailable` instead of the ambiguous-path `invalid_request`.
- `live_atomicity` printed `ok` although its write was refused (test bug: it only asserted that the reply parsed).
- Passed and correct: `live_contract` (all 9 allowlisted tools `matches`, 47 tools listed), the probe in `live_smoke` (build, place, fixture version, all three operations `ready`), error texts C (`not_connected`) and D (`invalid_request`), the Rust-side conflict check (`stale_revision`, `found_by: inspect`, nothing applied), `live_player_input_probe` (playtest start, navigation, key E, server `OpenCount` 1, stop).
- Undo history: the last entry stayed `Assistant 9` after nothing, after a probe with a build read, and after a read: calls that change nothing add no undo step.
- Hands-on: Rik's Transparency edit landed after the 3 s freeze; one Undo reverted his own edit (no BetterStudio write had landed). `live_offline` was not run.
- The error text "is a playtest running?" was shown with no playtest running (misleading).

## Recording check on `fixture-run-b` (execute_luau, test-only, through Studio's MCP server on Rik's Mac)

Gate: `{"attributes":[],"isRunning":false,"value":"fixture-place/1","class":"StringValue","exists":true}`

Recording probe (verbatim):
`{"canUndo_before":{"ok":true,"type":"boolean","ret":"true"},"inProgress_nil":{"ok":true,"type":"boolean","ret":"true"},"inProgress_noarg_after":{"ok":true,"type":"boolean","ret":"true"},"inProgress_noarg":{"ok":true,"type":"boolean","ret":"true"},"canUndo_after":{"ok":true,"type":"boolean","ret":"true"},"tryBegin":{"ok":true,"type":"nil","ret":"nil"},"inProgress_bogusId":{"ok":true,"type":"boolean","ret":"false"}}`

Write with no recording of our own, one `execute_luau` (verbatim):
`{"new_Anchored":false,"inProgress_at_start":true,"old_Transparency":0,"new_Transparency":0.6000000238418579,"old_Anchored":true}`

Rik pressed Edit > Undo once (the Mac menu shows only "Undo", no step name; no toast). Read-back in a separate call (verbatim):
`{"canRedo":true,"Transparency":0,"redoName":"Assistant 1","inProgress":true,"Anchored":true,"undoName":"nil","canUndo":false}`

**Finding:** Studio's MCP server wraps every `execute_luau` call in its own "Assistant N" recording, already open when the chunk starts, so a nested `TryBeginRecording` always returns nil. That recording alone makes one write exactly one undo step: one Undo reverted both properties, and a call that changes nothing adds no step. Checked on macOS with one write; the Windows run checks it again.
- `live_twins.json`: run 1's scrubbed evidence file for `live_twins`, with Studio's full `inspect_instance` reply for the duplicate path in `details.studio_text` (key order as relayed; the reply was one JSON string).
