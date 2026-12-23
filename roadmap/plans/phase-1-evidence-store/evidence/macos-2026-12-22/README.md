# 1.8 macOS live runs (2026-12-21 and 2026-12-22): PASS

Rik's Mac, macOS 27.2.1, Studio 0.751.0.7511598, `fixture-place/1` copies that were never saved. The steps are [`verification/LIVE.md`](../../../../../verification/LIVE.md)'s, run by Claude Code.

## Run 1, 2026-12-21: 13 of 15 steps passed (`run-1/`)

Code under test: 4ae32fa merged locally with `main` 478e9ed. Claude Code 2.1.350.

- **Step 7 FAIL:** `daemon start` right after `daemon stop` exited 3, because the old daemon was still shutting down. Fixed in 8548f10. e7g, e7h and e7i are the failed start and the two commands after it. A second start 13 minutes later worked (e7g2), and the evidence then read as expected (e7h2 `unconfirmed`, `daemon_restarted`; e7i2 `current`).
- **Step 9 FAIL as then written, PASS by Rik's later call:** Claude Code (claude-opus-5-5, one try per prompt, with Rik's own instructions, hooks and plugins loaded) called `scene_read`, not the `evidence` tool the step asked for. Both answers were right (`step9-2.jsonl`, `step9-3.jsonl`). Rik decided afterwards that a fresh, correct read is good enough, and the step now accepts either tool.
- Every check of the evidence store itself passed:
  - **Steps 1 to 4:** the property write is `verified` with a passing record (e1b, e2). After a change by hand it is `stale`, `changed_outside`, and stays so when the value is put back (e3, e4, e4l).
  - **Steps 5 and 6:** the script write is `integrated`, never `verified` (e5b, e5c), and `stale` once the script is disabled (e6).
  - **Step 8:** the daemon was killed during a script write. The write exits 4 (e8a), and after a restart it is one `inconclusive` record (e8c to e8f). The line was in the file once.
  - **Step 10:** one Undo took Transparency from 0.25 back to 0.5.
- **Different from LIVE.md:** Claude Code did the "You" steps with computer use, and Undo came from the Edit menu, not Cmd+Z. Studio had been started once since its update, not twice; no operation was off (s0).

## Run 2, 2026-12-22: step 7 repeated, PASS (`run-2/`)

Code under test: 15db411, whose product code differs from run 1's only by the step 7 fix (and rewrapped comments). Only Setup, step 7, three more restarts and the clean-up were run.

- Every command exited 0 (`exits.txt`; `r1` to `r3` are the extra restarts: a `studio.probe`, `daemon stop`, `daemon start`).
- e7e `current` before the restart. After it, e7h (the property) `unconfirmed`, `daemon_restarted`, and e7i (the script) `current`.
- In all four restarts the new daemon first met the old one's lock, as in run 1, and `daemon start` waited and succeeded (`daemon-log.txt`; its first "couldn't listen" is run 1's failure).
- Claude Code, not Rik, did the Studio steps: it opened the copy with Studio MCP's `open_place`, and turned on Script Sync and closed the place without saving through computer use.

**Scrubbing:** Studio IDs `<studio-id>`; instance, project and session IDs `<unique-id>`; the temporary folder `<temp>`. The JSON is re-indented. `step9-*.jsonl` hold only the BetterStudio tools, tool calls, results and replies. Outputs that show nothing more (plain reads, `daemon stop`) are left out.

**Not run:** anything on Windows with a real Studio.
