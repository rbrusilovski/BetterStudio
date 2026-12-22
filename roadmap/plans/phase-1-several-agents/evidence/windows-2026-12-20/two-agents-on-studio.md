# Several agents on a real Studio, with a local patch

Windows 10, in the night of 2026-12-20, Studio 0.751.0.7511598, at commit `f715c96` (with 1.9 merged in), on fresh throwaway copies of the fixture place that were never saved.

**This isn't BetterStudio as it ships.** This Studio requires `datamodel_type` in `inspect_instance` and `script_read`, which BetterStudio doesn't send yet, so it turns `studio.read` and `studio.set_properties` off. For these runs only, a scratch checkout was patched to send `"Edit"` and to expect that input in the tool contract. Nothing else was changed. The check as shipped is still to be done, by hand ([`core/LIVE.md`](../../../../../core/LIVE.md#110-several-agents-at-once)).

**Update, 2026-12-22:** [PR 24](https://github.com/rbrusilovski/BetterStudio/pull/24) has since made the change that the local patch made: reads send `"Edit"`, and the tool contract expects it. The rest of what it changed in BetterStudio's code is messages and comments, so this run isn't repeated by hand. `live_reads_side_by_side` and `live_run_tests` have since passed without a patch on macOS ([evidence](../../../phase-1-studio-adapter/evidence/macos-2026-12-21/README.md)). Still not covered: two real Claude Code sessions, whose place a script took here.

## The check in `core/LIVE.md`

A script followed its steps. Two `betterstudio mcp` servers, each in a folder of its own, stood in for the two Claude Code sessions; both edits of a pair were sent at the same moment.

| Step | Result | What happened |
|---|---|---|
| 1. Two edits set `Transparency` at once, from one revision | PASS | Exits 0 and 6. The refused one says that `Transparency` changed since the revision it was based on, with both values |
| 2. One sets `Transparency`, the other `Reflectance` | PASS | Exits 0 and 0. The later one is told that the other property changed |
| 4 to 6. Agents A and B read. A sets `Transparency`, B sets `Reflectance` | PASS | B's result warns that `Transparency` changed |
| 7. A sets `Reflectance`, naming no revision | PASS | `stale_revision`: `Reflectance: baseline 0.5, live 0.4` (B's value). Nothing sent |
| 3, done last. Undo, one press at a time | PASS | 5 edits landed, 5 presses took them back, each exactly one, in reverse order |

Eight `studio.read` by the two agents took 197 to 210 ms in turn and 104 to 124 ms at once (5 rounds): each agent's own calls still wait for each other. The test `live_reads_side_by_side`, which sends all eight at once, passed: 199 to 215 ms in turn, 73 to 78 ms at once.

## A test run beside other agents

Agent A ran the place's tests (`studio.run_tests`) while agent B read `RoundTrip` without a pause and a CLI command edited it. Another program asked Studio for its mode every 50 ms meanwhile. Times are from the start of the check.

| Time | What happened |
|---|---|
| 2.0 s | A sends its test run. B's next read goes in just after it |
| 2.6 s | Studio leaves Edit mode |
| 3.0 s | The edit is sent |
| 5.5 s | Studio is back in Edit mode |
| 6.0 s | A hears `pass`, 5 of 5, `playtest` `stopped`. B's read is answered, and the edit lands, `verified`, with a warning that it waited 2.9 s for its turn |

B's 44 reads all succeeded, usually in 30 ms. None was answered between 2.6 s and 5.5 s: the one that was sent at 2.1 s waited for the whole run.

Then both agents ran the tests at the same moment. Both heard `pass`, after 3.9 s and 7.8 s, and Studio played twice, one playtest after the other. The second result says that it waited 3.9 s for its turn. Nothing was in doubt or lost afterwards. 1.9's own live test, `live_run_tests`, passed too.

## A test run in one of two Studios

Two copies were open in two windows, with one daemon. Agent A ran the tests in the first, agent B read `RoundTrip` in the second without a pause, and a third agent kept asking for the open Studios (`studio.probe` with no `studio_id`).

| What | Result |
|---|---|
| The test run, 4.0 s | `pass`, `stopped` |
| B's 149 reads in the other Studio meanwhile | All succeeded, usually in 30 ms, as before the run. The longest took 50 ms |
| The probes meanwhile | Answered, and they show the first Studio in `Play` |
| The same with the second Studio hung for 12 s, and B's read hanging in it | The tests passed in 5.7 s. A read in the first Studio right after them took 20 ms. B's read was answered when its Studio was back |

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
