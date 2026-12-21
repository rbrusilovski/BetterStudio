# How Studio's MCP server handles calls that overlap

Measured before 1.10 was designed, on Windows 10 on 2026-12-20, Studio 0.751.0.7511598, on a throwaway copy of the fixture place. A script spoke to `StudioMCP` directly over stdio, without BetterStudio. The place was put back as it was and never saved.

| Question | What happened |
|---|---|
| Do reads overlap? | **Yes.** 8 `inspect_instance` of one part: one after another, median 100 ms (98 to 125); sent at once, median 42 ms (41 to 43). 10 rounds each |
| Are answers in the order the calls were sent? | **No.** In 8 of 10 rounds an answer came before an earlier call's |
| Does one slow call hold up others? | Not in the server. While a Luau chunk waited for 1 s (`task.wait`), two `inspect_instance` were answered in 11 and 12 ms |
| What if Studio's main thread is busy? | Everything that needs it waits: an `inspect_instance` sent during a 0.6 s busy loop was answered when the loop ended. `list_roblox_studios` still answered after 0.5 s, with `"responsive": false` |
| Do two Luau chunks that never yield overlap? | **No.** Two 0.4 s busy loops sent at once ran back to back: the second started 1 ms after the first ended |
| Do two chunks that yield overlap? | **Yes.** The second ran inside the first. When it ended, `ChangeHistoryService:IsRecordingInProgress()` turned `false` inside the first, which had begun with it `true`: one call's end closed the other's undo recording |
| Do two property writes sent at once share an undo step? | **No**, when neither yields: in 3 of 3 rounds each write was one undo step of its own, as when sent one after another |

What 1.10 takes from this (decision [0014](../../../../../docs/decisions/0014-several-agents-at-once.md)): reads can go out side by side and must be matched to their calls, not to their order; Studio runs one non-yielding edit at a time by itself, so what taking turns costs is the reads around an edit, which could have overlapped; and turns, not luck, are what keep one undo step per edit for any later template that yields.
