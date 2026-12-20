# 1.11 macOS live run, 2026-12-19 (Rik)

Rik's run of `core/LIVE.md` "1.11 property-level conflicts" at `1c647f6`, through the one-shot Claude Code prompt in the project's `live-runs/1.11-macos-live-run-prompt.md`. Result: 12 of 12 steps PASS (`SUMMARY.md`, written on his Mac with Studio ids, home paths and user name scrubbed; the raw `d*.json` files stay on his Mac).

What the boss made of the differences:

- **D1, BrickColor next to Color:** correct behaviour, not a bug. Roblox derives `BrickColor` from `Color`, so both really changed, and keeping both is what stops an agent's `BrickColor` write from overwriting a person's `Color` edit. `core/LIVE.md` steps 3, 4 and 8 now expect both.
- **D2, how the edits were made:** Studio's window couldn't be clicked, so Rik's Claude Code made the "You" edits through Studio's MCP (`execute_luau`) on the `fixture-run-c` copy, and the Undo through `ChangeHistoryService:Undo()`. To the daemon these look the same as a Properties-panel edit (it sees them only through its reads and the write's check before sending). Each was its own undo step, and one Undo reverted exactly the agent's write.
- **D3, connect run non-interactively:** `connect --init` then `connect --studio`; behaviour from 1.4, outside 1.11.
- **D4, `revision_before` R4 while the warning names `:5`:** as decision 0011 rule 8 and 0007 rule 11 say: `revision_before` is the revision when the write started; the warning names the observed revision the write was built on. `core/LIVE.md` step 8 now says so.
- **D5, closing the place:** closed without saving; the file is unchanged.
