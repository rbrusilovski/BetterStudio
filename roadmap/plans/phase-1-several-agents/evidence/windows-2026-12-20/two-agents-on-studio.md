# Two agents on a real Studio, with a local patch

Windows 10 on 2026-12-20, Studio 0.751.0.7511598, at commit `TESTED_SHA`, on fresh throwaway copies of the fixture place that were never saved.

**This isn't BetterStudio as it ships.** This Studio requires `datamodel_type` in `inspect_instance` and `script_read`, which BetterStudio doesn't send yet, so it turns `studio.read` and `studio.set_properties` off. For these runs only, a scratch checkout was patched to send `"Edit"` and to expect that input in the tool contract. Nothing else was changed. The check as shipped is still to be done, by hand ([`core/LIVE.md`](../../../../../core/LIVE.md#110-several-agents-at-once)).

## The check in `core/LIVE.md`

A script followed its steps. Two `betterstudio mcp` servers, each in a folder of its own, stood in for the two Claude Code sessions; both edits of a pair were sent at the same moment.

| Step | Result | What happened |
|---|---|---|
| 1. Two edits set `Transparency` at once, from one revision | PASS | Exits 0 and 6. The refused one says that `Transparency` changed since the revision it was based on, with both values |
| 2. One sets `Transparency`, the other `Reflectance` | PASS | Exits 0 and 0. The later one is told that the other property changed |
| 4 to 6. Agents A and B read. A sets `Transparency`, B sets `Reflectance` | PASS | B's result warns that `Transparency` changed |
| 7. A sets `Reflectance`, naming no revision | PASS | `stale_revision`: `Reflectance: baseline 0.5, live 0.4` (B's value). Nothing sent |
| 3, done last. Undo, one press at a time | PASS | 5 edits landed, 5 presses took them back, each exactly one, in reverse order |

Eight `studio.read` by the two agents took about 200 ms in turn and 105 to 137 ms at once (5 rounds): each agent's own calls still wait for each other. The test `live_reads_side_by_side`, which sends all eight at once, passed: 199 to 224 ms in turn, 74 to 78 ms at once.

## A Studio that hangs

A Luau chunk from outside BetterStudio kept Studio busy for 40 s while the two agents worked. Times are from the start of the hang.

| Time | What happened |
|---|---|
| 0.5 s | A reads |
| 5.5 s | B reads |
| 30.5 s | A's read runs out of time: `timeout`, `retriable: true`. A sends an edit, which starts a second `StudioMCP`; the first one stays, since B still waits on it |
| 35.5 s | B's read runs out of time by itself, not cut off by A's. B reads again. Nobody waits on the first `StudioMCP` any more, and it is gone |
| 40.1 s | Studio is back. A's edit lands and is `verified`; B's read is answered |

Nothing was in doubt or lost afterwards, the daemon had one `StudioMCP` again, and none was left after `betterstudio daemon stop`.
