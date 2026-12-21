# What becomes of a call that is given up on

Measured on Windows 10 on 2026-12-20, Studio 0.751.0.7511598, on a throwaway copy of the fixture place, twice, with the same results. A script spoke to `StudioMCP` directly over stdio, without BetterStudio. Each Luau chunk left a mark on `workspace` when it ran, which was then read back. The place was never saved.

When a call runs out of time, `rmcp` sends `notifications/cancelled` for it, and BetterStudio starts a new server for the next call (decision [0014](../../../../../docs/decisions/0014-several-agents-at-once.md) rule 2). So:

| Question | What happened |
|---|---|
| Is a cancelled call answered? | **No.** 5 of 5 cancelled `inspect_instance` and both cancelled Luau chunks got no answer |
| Are other calls on that server affected? | No. The read sent right after each cancelled one was answered (5 of 5). While a chunk was being cancelled, a read beside it took 12 ms and another waiting chunk finished as usual. The server went on answering afterwards |
| Does a chunk stop when its call is cancelled? | **No.** Cancelled 0.3 s into a 1 s `task.wait`, it still ran to its end |
| Does a chunk still run if it was cancelled while it waited behind another? | **Yes.** Cancelled while a 1.5 s busy loop ran before it, it ran once the loop was over |
| And if the server is killed instead? | The same: the waiting chunk ran, though its server was gone. Another server saw its mark 1.1 s after the kill, as soon as the loop was over |
| Do all open Studios attach to the next server together? | Here, yes: with three open, the first list of a new server had all three, 20 to 30 ms after its start, and each then answered (6 of 6 starts). But two more `StudioMCP` were running, those of another program. With none, a Studio took about a second on macOS (1.7's live run, step 3), and whether several still attach together then wasn't measured |

What 1.10 takes from this: giving up on a call, or on its server, never takes back Luau that has been sent. So a write that ran out of time is unknown until it is read back (decision 0010 rules 12 and 13), and "it didn't land" can only be said some time after the server it went to has gone. And a server that was given up on can finish the other agents' calls.
