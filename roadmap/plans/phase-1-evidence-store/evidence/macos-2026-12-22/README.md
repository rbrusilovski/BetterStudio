# 1.8 macOS live runs (2026-12-21 and 2026-12-22): PASS

Rik's Mac, macOS 27.2.1, Studio 0.751.0.7511598, `fixture-place/1` copies that were never saved. The steps are [`verification/LIVE.md`](../../../../../verification/LIVE.md)'s, run by Claude Code.

## Run 1, 2026-12-21: 13 of 15 steps passed

Code under test: 4ae32fa merged locally with `main` 478e9ed. Claude Code 2.1.350. This part is from Rik's written findings; the run's own files aren't in this folder.

- **Step 7 FAIL:** `daemon start` right after `daemon stop` exited 3, because the old daemon was still shutting down. Fixed in 8548f10.
- **Step 9 FAIL as then written, PASS by Rik's later call:** Claude Code (claude-opus-5-5, one try per prompt, with Rik's own instructions, hooks and plugins loaded) called `scene_read`, not the `evidence` tool the step asked for. Both answers were right. Rik decided afterwards that a fresh, correct read is good enough, and the step now accepts either tool.
- Every check of the evidence store itself passed.

## Run 2, 2026-12-22: step 7 repeated, PASS

Code under test: 15db411, whose product code differs from run 1's only by the step 7 fix (and rewrapped comments). Only Setup, step 7, three more restarts and the clean-up were run.

- Every command exited 0 (`exits.txt`; `r1` to `r3` are the extra restarts: a `studio.probe`, `daemon stop`, `daemon start`).
- e7e `current` before the restart. After it, e7h (the property) `unconfirmed`, `daemon_restarted`, and e7i (the script) `current`.
- In all four restarts the new daemon first met the old one's lock, as in run 1, and `daemon start` waited and succeeded (`daemon-log.txt`; its first "couldn't listen" is run 1's failure).
- Claude Code, not Rik, did the Studio steps: it opened the copy with Studio MCP's `open_place`, and turned on Script Sync and closed the place without saving through computer use.

**Scrubbing:** Studio IDs `<studio-id>`, the instance ID `<unique-id>`, the temporary folder `<temp>`; the JSON is re-indented.

**Not run:** anything on Windows with a real Studio.
