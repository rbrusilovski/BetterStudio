# 0014. Several agents at once: reads side by side, live edits in turn, a baseline for each agent

- **Status:** proposed
- **Date:** 2026-12-20
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 1.10 (shapes 3.5, 4.1 and 4.6)
- **Supersedes:** none. Once accepted, it amends [0006](0006-core-daemon-and-channel.md) rule 4, [0007](0007-studio-adapter.md) rules 1, 3, 6, 9 and 12, [0008](0008-cli-and-mcp-server.md) rule 14, [0009](0009-script-sync.md) rules 9 and 13, [0010](0010-conflict-and-reconnect.md) rules 2, 3, 4, 9 to 13 and 16, and [0011](0011-property-level-conflicts.md) rules 3, 6, 8, 11 and 14. Each changed sentence is written out under "Amendments to apply on acceptance". 0012 (roadmap 1.8) and 0013 (1.9) are taken by other pull requests.

## Context

Roadmap 1.10: "Serialize conflicting live edits from multiple connected agents while letting reads run in parallel."

[The spec](../../BetterStudio_AI_Capability_Platform.md), §23: "Multiple external agents may connect to the same local service. Give each a session ID, scope and baseline. Serialise conflicting live-editor operations; permit parallel read-only operations and isolated filesystem work. Use worktrees or supported separate test environments for competing changes. Do not introduce a complex production scheduler before basic conflict handling works."

0003 rule 7 already says that the daemon owns "the queue that serialises writes from several agents". Earlier records leave building it to 1.10 by name: 0006 rule 11, 0007 rule 13, 0008 rule 15, 0009 rule 16 ("several agents writing at once beyond the per-project write lock"), 0010 rule 24 and 0011 rule 17 ("who goes first").

What `main` does today:

- **Nothing overlaps.** The adapter holds its connection lock until Studio has answered, so one agent's slow read, up to 30 s, holds up every call of every agent, reads included.
- **The second of two edits to one instance is refused** (`in_doubt`, `write_in_flight`), and its agent has to notice and try again.
- **An agent can overwrite another agent's change without either hearing of it.** A write with no `expected_revision` is checked against the instance's current baseline, which any agent's read or write moves. So a person's unseen edit stops the write, and another agent's doesn't. Turning today's refusal into a plain queue would make this more likely.
- **One agent's read hides a change from another.** `changed_since_last_read` means since any agent's last read.
- **A script write locks its whole project** while Studio is checked, up to 10 s, so two agents writing different files wait for each other, with no limit on the wait.

What Studio does was measured first ([evidence](../../roadmap/plans/phase-1-several-agents/evidence/windows-2026-12-20/studio-mcp-overlap.md)): its MCP server answers overlapping reads out of order and more than twice as fast; it runs Luau that never yields one chunk at a time; and when chunks do yield and overlap, one call's end closes the other's undo recording. A call that is given up on leaves the server and the other calls alone, but Luau that has been sent still runs ([evidence](../../roadmap/plans/phase-1-several-agents/evidence/windows-2026-12-20/calls-given-up-on.md)).

Binding decisions: 0005 (no new error code, status or change state, so `envelope_version` stays `1`), 0006 rules 4, 5 and 8 (one request at a time on a connection; stopping; sessions), 0007 rules 1, 3, 9 and 10, 0010 rules 9 to 16 and 22, 0011 rules 6 to 11.

## Decision

An agent building on this follows these rules. Each is a default Rik or Tay can accept or change on its own.

### Reads

1. **Reads run side by side.** A read is sent to Studio as soon as its operation makes the call: it waits for no other call, a live edit included. The connection's lock is held only while the server is started, checked or replaced, never while waiting for an answer. New calls all go to one `StudioMCP` child (0007 rule 1); `rmcp` matches each answer to its call.

2. **A call that runs out of time gives its server up, and cuts nobody else off** (amends 0007 rules 1 and 3). Nothing new is sent to that server: the next call starts another one. The old one is killed as soon as no other call waits on it: at once for a single agent, and at most one call cap (30 s) later for several. (While Studio hangs, more than one server can be on its way out like that.) A connection that breaks is treated the same way. What follows from calls sharing a server:
    - **"It didn't land" waits for the old server.** Until it has gone, a write that ran out of time there may still be on its way to Studio. So no read says `not_landed` before 0010 rule 10's 5 s have passed since then, too. On Windows that is when `cmd.exe` has gone, the process BetterStudio starts and stops there; its `StudioMCP.exe` ends when its input closes (0007 rule 2), and one that hung so badly that it doesn't isn't waited for.
    - **Old answers don't pass for new ones.** Answers can be handled in another order than they were asked for, and a Studio needs a moment to attach to a new server (0010 rule 11). So an answer that says a Studio isn't there, or a probe's list without it, only makes BetterStudio forget what it knows of that Studio if nothing has been heard from it since the answer was asked for, through whichever server. "No Roblox Studio instances are connected", and a list, must also come from a server that the Studio had attached to, or had 5 s to.
    - **Luau waits for its Studio.** It is never sent twice, so on a new server it goes out only once that Studio is listed, has had its 5 s, or the operation has no more time to wait. If the server is lost or replaced meanwhile, the next one is waited for too, but no third: a server that dies of being asked would otherwise be started again and again.
    - **A check that lost its server is made again.** A server that exits fails every call waiting on it with `not_connected`, whichever of them it died of. So an edit's readback, a recovery's (0010 rule 12), a script write's check of Studio (0009 rule 9), `sync.check` and `sync.read_script` look once more, on a new server. Anything else fails as before, `retriable: true` when nothing was changed.
    - Asking for the tool list again after the server said it changed (0007 rule 5) counts as a call here. Until the list has come, nothing else is sent. An answer that isn't one MCP allows fails only its own call (`capability_unavailable`, reason `unreadable_answer`).

3. **Nothing older is recorded over something newer.** A read makes two calls, and an edit reads back after it lands; meanwhile another agent may look at the same instance and be recorded. What was seen may then be the older of the two, and recording it would look like someone changed the instance back. So a look is made again when, since it began, something else was recorded of that instance, another instance was found at its path, or a later look found that a value it saw has been taken back. It is made three times at most. If the last one was overtaken too, a read answers with what was recorded last. The usual read still makes two calls. An edit follows the same rule:
    - One whose last readback was overtaken, or lost, records only what it wrote, and not even that if a read has found yet another value of a property it set: then its result has no revision, and asks for a read. So does the recovery of a cut-off edit (0010 rule 12), which doesn't look again, since what overtook it has settled the edit already.
    - One that Studio refuses, because a value or the instance isn't what was read, keeps what was recorded since it was sent.
    - A look that began before an edit was cut off doesn't settle that edit (0010 rule 10).

### Live edits

4. **One live edit at a time per Studio, first come first served.** A live edit is an operation that runs Luau in Studio's `Edit` data model. Each takes its Studio's **edit turn**. `studio.set_properties` keeps it from its checks to its readback, or its recovery when it is cut off (0010 rule 12), a dry run included, so that a dry run's answer is the one the write would get. `studio.probe` with a `studio_id` takes it for the one Luau call that reads the Studio's build, which adds an undo waypoint. The next edit in line starts its checks on what the first one left, so 0011 rule 6 decides whether it goes ahead or conflicts. Edits of unrelated instances wait for each other too ("Options considered" says why); different Studios have different turns. An edit that can only be refused, whatever Studio holds (it is malformed, or sets a script's `Source`), is refused before it waits. An operation added later that edits a place or takes a Studio over (a playtest such as 1.9's `studio.run_tests`, an import) takes the same turn. The turn lives in the daemon (0003 rule 7); 0010 rule 9's claim stays in the adapter as the net under it.

5. **How long an edit waits: a third of the time it has left** (20 s for `studio.set_properties`, 10 s for `studio.probe`), so what remains is enough to send, read back and recover. An edit whose turn doesn't come is `failed` with `timeout`, `retriable: true`, `details.reason` `edit_turn`: nothing was sent and every change is left out of the result, since nothing was looked at. The probe reports it in its `studio` part only. An edit that waited 1 s or more says so in a warning. Once the daemon is stopping, edits still in line are refused at once with `not_connected` (exit 7 in the CLI, like every such result, 0008 rule 6); the one that has the turn finishes as 0006 rule 5 says.

### Each agent's baseline

6. **An agent's baseline is the last revision BetterStudio gave its session for the instance:** by a `studio.read`, or as the `revision_after` of its own write. The daemon keeps it with the session, per Studio and path, with the instance it was for. A read of some properties counts as a read of them all (rule 11). The baseline ends with the session, and nothing is persisted.

7. **A write with no `expected_revision` is checked as if it had named that baseline** (0011 rules 6 to 10): refused with `revision_moved` when a property it sets changed since, otherwise written on the current revision with a warning naming what did change. A given `expected_revision` always wins, and only a given one is echoed in `rebased_from`. If the instance at the path isn't the one the session was given, the write is refused with `instance_replaced`. A session that was given nothing for the instance, such as a CLI command, which is a session of its own, is checked against the revision the instance had when its write arrived: what changed while it waited in line still stops it, and what changed before can't be known. Such an agent passes `expected_revision`. If nobody had read the instance by then, the write is refused with `no_baseline`.

8. **A read says what changed for the agent that asks.** `changed_since_last_read` and `changed_properties` compare with the session's baseline instead of the daemon's. When the history no longer holds that revision, the read says `changed_since_last_read: true` and `since_revision_unknown: true` with no list. A session that replaced a broken one (rule 11) says the same at its first read of an instance, since what its agent saw before is gone. Any other session with no baseline for the instance gets the comparison 0011 rule 11 gives today.

### Script files

9. **One `sync.write_script` at a time per file, not per project** (amends 0009 rule 9). Its file check, its Studio check and its rename run in that file's turn; writes to other files don't wait. A write waits at most 10 s, then is `failed` with `timeout`, `retriable: true`, `details.reason` `file_turn`, and nothing is written. Once the daemon is stopping, writes still in line are refused at once with `not_connected`, as edits are. The wait for the sync tool still runs outside the turn.

10. **A script write whose file moves on while it waits says so.** Its text will never reach Studio then. So as soon as Studio doesn't show that text and the file is no longer at the revision the write left, whoever changed it, the wait ends: `partially_applied` with `stale_revision`, reason `file_changed`, cause `while_waiting`. That can be another agent's write, or an edit made in Studio that the sync tool saved to the file. `studio_differs` remains for an edit in Studio that the file doesn't hold.

### What this doesn't do

11. **Limits, said plainly.**
    - Agents that share one connection share one session, and so one baseline. The subagents of one Claude Code session do, through its one `betterstudio mcp`, whose calls also run one at a time (0006 rule 4). They pass `expected_revision`.
    - **A baseline ends with its connection.** When `betterstudio mcp` has to replace a broken one, the new session knows nothing of what its agent had read. Its `hello` says so (`reopened`, amends 0006 rule 4; a daemon from before this record doesn't know the word, and is asked again without it), and in that session a write with no `expected_revision` is refused with `no_baseline` until the agent has read the instance again, even if another agent has. That read says that BetterStudio can't tell what changed (rule 8). The refusal covers a write the server sends again by itself (0010 rule 19) when it has to run anew.
    - **Reading some of an instance's properties counts as reading them all.** A session's later reads list every property that changed since, asked for or not, but its first one has nothing to compare with. So an agent that never asked for a property isn't stopped from replacing what somebody set there before that read. It reads what it is about to set.
    - An edit in line still runs when its agent disconnects, like any other request (0010 rule 19 relies on that to find the result).
    - A person's edit, and the sync tool's, take no turn. They are found as before, when BetterStudio next looks (0010, 0011).
    - Nothing is merged. Two agents that want different versions of the same thing work in two Git worktrees, each with its own project, its own copy of the place and its own `betterstudio connect` (§23). `docs/setup.md` says how.
12. **Left to others:** priorities or reserving an instance across several edits; showing who is waiting; several calls at once from one agent; multi-client test runs (4.6); persisting any of this. Two more, by name:
    - **Reads during a playtest.** While 1.9's test run is on, the running game could answer a read, so reads have to wait for it. No operation here starts a playtest, so the second of 1.9 and 1.10 to be merged joins the two: the run takes its Studio's edit turn, lets the calls in flight finish, and keeps new ones back until it has ended.
    - **`sync.status` stays daemon-wide** for a Studio, though 0008 expected 1.8 or 1.10 to split it by project. Agents that share a Studio need to see everything that is in doubt there, whoever left it. Its `last_state` and `changed_since_last_check` for a script file stay the project's too: they follow whoever checked last.
13. **Nothing new is sent to Studio, and nothing twice.** No new tool, no Luau, and at most one `execute_luau` per write (0010 rule 22). Only looks that were overtaken or lost their server make extra calls, and those only read. A call that runs out of time is cancelled at the server (`notifications/cancelled`), as `rmcp` did before. Studio's server then doesn't answer it, but Luau it has been sent runs to its end, which is why such a write stays unknown until it is read back.

### Proof

14. `core/tests/several_agents.rs` runs the rules through the daemon's dispatcher, one session per agent, against the fake Studio, which can now answer late or never while it goes on answering others. It ends with a storm: four agents reading and editing one instance at random, then every edit replayed in the order of its revision to check that none was lost or sent twice, no two overlapped, no agent replaced a value it hadn't seen without being told, and no read mixed two states. `sdk/cli/tests/several_agents.rs` runs two `betterstudio mcp` servers and a CLI command on one real daemon. The adapter's side is in `adapters/studio/tests/adapter/side_by_side.rs` and `agents.rs`. On a real Studio: the test `live_reads_side_by_side`, and the check by hand with two agents in [`core/LIVE.md`](../../core/LIVE.md#110-several-agents-at-once).

### Amendments to apply on acceptance

Each older record gets the header line given here, after its other "Amended" lines, and each sentence below is replaced in place. The replacement is followed by `*[Updated <date> by decision 0014 rule N, accepted by <name>. The original text was: "…"]*`, as 0010 and 0011 did, or for a new row `*[Added <date> by decision 0014 rule N, accepted by <name>. This row is new; there was no original text.]*`. `<date>` is the day this record is accepted and `<name>` who accepts it. They belong in the same pull request as the code: without them `main` would hold code that contradicts accepted records.

- **[0006](0006-core-daemon-and-channel.md).** Header: "- **Amended <date> by [0014](0014-several-agents-at-once.md) rule 11 (accepted by <name>, <date>):** a `hello` may say that its session replaces one whose connection broke (`reopened`). The edited sentence in rule 4 is marked."
  - **Rule 4** (0014 rule 11). Was: "and optionally `scope` (a list of resource references, rule 8)." Becomes: "and optionally `scope` (a list of resource references, rule 8) and `reopened` (`true` when the session replaces one whose connection broke, so that its agent must read an instance again before a write that names no revision, decision 0014 rule 11)."
- **[0007](0007-studio-adapter.md).** Header: "- **Amended <date> by [0014](0014-several-agents-at-once.md) rules 1 to 4 and 8 (accepted by <name>, <date>):** calls to Studio overlap; a call that runs out of time gives its server up without cutting off the calls still waiting there; looks that another agent overtook are made again; a read says what changed since its own agent last saw the instance. The edited sentences and cells in rules 1, 3, 6, 9 and 12 and in the consequences are marked."
  - **Rule 1** (0014 rule 2). Was: "and the adapter holds **at most one `StudioMCP` child process** (0003 rule 7)." Becomes: "and the adapter sends its calls to **one `StudioMCP` child process** at a time (0003 rule 7). Any that it has given up on runs beside that one until its last call has ended, at most one call cap (decision 0014 rule 2)."
  - **Rule 1** (0014 rule 1). Was: "the call that sees it fails, and the **next call starts a new child**." Becomes: "every call waiting on it fails, and the **next call starts a new child**."
  - **Rule 3** (0014 rule 2). Was: "and the adapter kills that child, since a server that stopped answering can't be trusted to answer the next call; the next call starts a new one." Becomes: "and the adapter gives that child up, since a server that stopped answering can't be trusted to answer the next call: the next call starts a new one, and the old one is killed as soon as no other call waits on it (decision 0014 rule 2)."
  - **Rule 6** (0014 rule 2). Was: "and every baseline for that `studio_id` is dropped (0001 rule 5). A `studio_id` the probe no longer lists has its baselines dropped too." Becomes: "and every baseline for that `studio_id` is dropped (0001 rule 5). A `studio_id` the probe no longer lists has its baselines dropped too. Neither happens when the answer may only have missed the Studio: it has been heard from since the answer was asked for, or may not have attached to that server yet (decision 0014 rule 2)."
  - **Rule 9, second bullet** (0014 rule 8). Was: "(someone else changed it; the read says `changed_since_last_read: true` and lists them in `changed_properties`)." Becomes: "(someone else changed it; the read lists in `changed_properties` what changed since its own agent last saw the instance, decision 0014 rule 8), unless the instance was recorded again while the read ran: then it looks again (decision 0014 rule 3)."
  - **Rule 9, third bullet** (0014 rule 3). Was: "an acknowledged write: at least one property landed and the template's same-chunk readback confirmed it (rule 11)." Becomes: "an acknowledged write: at least one property landed and the template's same-chunk readback confirmed it (rule 11). Not one whose own readback was lost or overtaken, when a read has since found yet another value of a property it set (decision 0014 rule 3)."
  - **Rule 9, what drops a baseline** (0014 rule 2). Was: "or is missing from a probe's list (rule 6), its in-doubt writes moving to the lost list" Becomes: "or is missing from a probe's list (rule 6, with its exception), its in-doubt writes moving to the lost list"
  - **Rule 9, what a conflict drops** (0014 rule 3). Was: "(decision 0010 rule 11); a write on it stopped with `stale_revision` (someone else changed it)." Becomes: "(decision 0010 rule 11); a write on it stopped with `stale_revision` because its own look found that someone else changed it, unless another agent's read was recorded since that look (decision 0014 rule 3)."
  - **Rule 12's table, `studio.probe`, Cost** (0014 rule 4). Was: "one `execute_luau` call, so **one undo waypoint** in that Studio; without, none" Becomes: "one `execute_luau` call, sent in that Studio's edit turn (decision 0014 rule 4), so **one undo waypoint** in that Studio; without, none"
  - **Rule 12's table, `studio.read`, Cost** (0014 rule 3). Was: "two calls (`inspect_instance`, `search_game_tree`), no undo waypoint" Becomes: "two calls (`inspect_instance`, `search_game_tree`), up to six when other agents' reads and edits overtake them (decision 0014 rule 3), no undo waypoint"
  - **Rule 12's table, `studio.set_properties`, Cost** (0014 rule 3). Was: "one after, for the readback);" Becomes: "one after, for the readback, and up to two more when other agents' reads overtake it, decision 0014 rule 3);"
  - **Consequences** (0014 rule 3). Was: "Each read costs two calls, to catch ambiguous paths." Becomes: "Each read costs at least two calls, to catch ambiguous paths (decision 0014 rule 3)."
- **[0008](0008-cli-and-mcp-server.md).** Header: "- **Amended <date> by [0014](0014-several-agents-at-once.md) rules 6 to 8 and 12 (accepted by <name>, <date>):** each session has a baseline of its own, so what a read says has changed, and whether a write that names no revision is refused, can differ between two sessions; `sync status` stays daemon-wide. The edited sentences in rule 14 and in the consequences are marked."
  - **Rule 14** (0014 rule 6). Was: "Everything else must be equal." Becomes: "Everything else must be equal for two sessions that were told the same about an instance. Each has its own baseline (decision 0014 rules 6 to 8), so `changed_since_last_read`, `changed_properties`, `since_revision_unknown` and whether a write that names no revision is refused depend on what the session has read."
  - **Consequences** (0014 rule 12). Was: "`sync status` is daemon-wide for a Studio, not per project, until 1.8 or 1.10 adds per-project tracking." Becomes: "`sync status` is daemon-wide for a Studio, not per project: agents that share a Studio need to see all that is in doubt there (decision 0014 rule 12)."
- **[0009](0009-script-sync.md).** Header: "- **Amended <date> by [0014](0014-several-agents-at-once.md) rules 2, 9 and 10 (accepted by <name>, <date>):** script writes take turns per file instead of per project, and a write whose file moves on while it waits for Studio says so. The edited sentences and the new table rows in rules 9 and 13 are marked."
  - **Rule 9 step 3** (0014 rule 2). Was: "A Studio that can't be reached doesn't stop the write; the result warns that Studio wasn't checked." Becomes: "A Studio that can't be reached doesn't stop the write; the result warns that Studio wasn't checked. When the server goes away during the check, it is made once more on a new one (decision 0014 rule 2)."
  - **Rule 9 step 5** (0014 rule 9). Was: "Steps 2 and 5 run under one per-project lock in the daemon, so two sessions can't interleave a check and a rename;" Becomes: "Steps 2 to 5 run in the file's turn, one write at a time per file (decision 0014 rule 9), so two sessions can't interleave a check and a rename;"
  - **Rule 9, the results table** (0014 rule 10). Was: "While waiting, Studio's copy differs from both the new file and the text it replaced (an edit arrived in Studio)" Becomes: "While waiting, Studio's copy differs from both the new file and the text it replaced, and the file is still what this write left (an edit arrived in Studio)"
  - **Rule 9, the results table, two new rows before "Refused at steps 1–3"** (0014 rule 10):

    ```text
    | While waiting, the file is no longer what this write left, and Studio doesn't show this write's text (another write, or an edit made in Studio that the sync tool saved) | `partially_applied` | `written` | `stale_revision`, `details.reason` `file_changed`, `cause` `while_waiting` (decision 0014 rule 10) |
    | The file's turn didn't come within 10 s, or the daemon is stopping | `failed` | none | `timeout`, or `not_connected` when stopping, `details.reason` `file_turn`, `retriable: true` (decision 0014 rule 9) |
    ```

  - **Rule 13** (0014 rule 9). Was: "a timeout is `partially_applied`, so exit 4;" Becomes: "a timeout while waiting for Studio is `partially_applied`, so exit 4, and one while waiting for the file's turn is `failed`, so exit 1 (decision 0014 rule 9);"
- **[0010](0010-conflict-and-reconnect.md).** Header: "- **Amended <date> by [0014](0014-several-agents-at-once.md) rules 2 to 5, 7 and 9 to 11 (accepted by <name>, <date>):** an edit waits for its turn instead of being refused because another one runs; a write that names no revision is checked from the one its agent last saw; answers are judged by when they were asked for, and a cut-off write by whether its server is gone. The edited sentences and cells in rules 2, 3, 4, 9 to 13 and 16 are marked."
  - **Rule 2, the `expected_revision` row** (0014 rule 7). Was: "when the request gave one, or the file check expected one | What the agent expected |" Becomes: "when the request gave one, or the file check expected one, or another stood in for it: the one its agent was last given, or the one the instance had when the write arrived (decision 0014 rule 7) | What the write was checked from; with reason `file_changed` and `cause` `while_waiting`, the revision the write itself left (decision 0014 rule 10) |"
  - **Rule 3, `revision_moved`** (0014 rule 7). Was: "The request's `expected_revision` is from this daemon run, isn't the instance's current revision," Becomes: "The request's `expected_revision`, or what stood in for it (decision 0014 rule 7), is from this daemon run, isn't the instance's current revision,"
  - **Rule 3, `no_baseline`** (0014 rule 11). Was: "This daemon run has never read the instance (or its baseline was dropped), so nothing can be compared" Becomes: "This daemon run has never read the instance (or its baseline was dropped), or the write names no revision and nobody had read the instance when it arrived (decision 0014 rule 7), or its session replaced a broken one and hasn't read it (rule 11 there), so nothing can be compared"
  - **Rule 3, `file_changed`** (0014 rule 10). Was: "(or it exists and none was given, or doesn't and one was) |" Becomes: "(or it exists and none was given, or doesn't and one was); with `cause` `while_waiting`, the file is no longer what this write left (decision 0014 rule 10) |"
  - **Rule 4, the order** (0014 rule 7). Was: "(e) `instance_replaced`; (f) `values_changed`." Becomes: "(e) `instance_replaced`, which comes before (d) when the write names no revision and its agent was last given another instance's at that path (decision 0014 rule 7); (f) `values_changed`."
  - **Rule 4's table, two new rows before "a write to an instance in doubt"** (0014 rule 7):

    ```text
    | `sync.write_script` while waiting, once the file is no longer what it left (new, decision 0014 rule 10) | — | `file_changed` | `while_waiting` |
    | a write that names no revision, whose agent was last given another instance's at that path (new, decision 0014 rule 7) | — | `instance_replaced` | `unique_id_changed` |
    ```

  - **Rule 9** (0014 rule 4). Was: "A write that finds another write to the same instance still running is refused the same way before anything is sent," Becomes: "Writes to one Studio take turns in the daemon (decision 0014 rule 4), so this is a net under them: a write that finds another write to the same instance still running is refused the same way before anything is sent,"
  - **Rule 10, `not_landed`** (0014 rule 2). Was: "but only when the read starts at least **5 s** after the write was cut off (a cut-off write can land after an early read, D4; Studio answered a write in well under 1 s in every run);" Becomes: "but only when the read starts at least **5 s** after the write was cut off (a cut-off write can land after an early read, D4; Studio answered a write in well under 1 s in every run) and after the server it was sent to has gone (decision 0014 rule 2);"
  - **Rule 10, too early** (0014 rule 3). Was: "A read sooner than 5 s after the cut-off that finds a sent value at its baseline settles nothing:" Becomes: "A read sooner than that which finds a sent value at its baseline settles nothing, and nor does one that began before the cut-off (decision 0014 rule 3):"
  - **Rule 11, a new server** (0014 rule 2). Was: "So for a server process the adapter has just started, that reply means "not attached yet":" Becomes: "So for a call sent to a server process that the adapter has just started, before it saw that process attached to the Studio (decision 0014 rule 2), that reply means "not attached yet":"
  - **Rule 11, last but one sentence** (0014 rule 2). Was: "The same applies to the recovery readback (rule 12)." Becomes: "The same applies to the recovery readback (rule 12), and a probe's list from then drops no baseline (decision 0014 rule 2)."
  - **Rule 12 step 2** (0014 rule 2). Was: "Never `execute_luau` (so recovering adds **no undo waypoint**)," Becomes: "A readback whose server goes away under it is made once more (decision 0014 rule 2). Never `execute_luau` (so recovering adds **no undo waypoint**),"
  - **Rule 13, the revision** (0014 rule 3). Was: "(`revision_after`, acknowledgement `readback`, 0007 rule 9: independent inspection confirmed it); otherwise there is no `revision_after` (R12)" Becomes: "(`revision_after`, acknowledgement `readback`, 0007 rule 9: independent inspection confirmed it), unless another agent's read was recorded since that readback: that one has settled the write and is newer, so there is no `revision_after`, and a warning says to read (decision 0014 rule 3); otherwise there is no `revision_after` (R12)"
  - **Rule 16's table, `studio.set_properties`** (0014 rule 5). Was: "The calls up to and including the template get the time until 40 s;" Becomes: "The wait for its turn (at most 20 s, decision 0014 rule 5) and the calls up to and including the template get the time until 40 s;"
  - **Rule 16's table, `sync.write_script`** (0014 rule 9). Was: "the Studio check before the write gets at most 10 s, the write itself is local," Becomes: "the wait for the file's turn gets at most 10 s (decision 0014 rule 9), the Studio check before the write at most 10 s, the write itself is local,"
  - **Rule 16, at the deadline** (0014 rule 5). Was: "nothing sent yet is `failed` with `timeout` (`retriable: true`), every change `planned`;" Becomes: "nothing sent yet is `failed` with `timeout` (`retriable: true`), every change `planned`, or left out when the write's turn never came (decision 0014 rule 5);"
- **[0011](0011-property-level-conflicts.md).** Header: "- **Amended <date> by [0014](0014-several-agents-at-once.md) rules 2 to 4, 7 and 8 (accepted by <name>, <date>):** a write that names no revision is checked per property from the one its agent was last given; a read compares with what its own agent last saw; a second write waits its turn. The edited sentences and the cell in rules 3, 6, 8, 11 and 14 are marked."
  - **Rule 3** (0014 rule 3). Was: "by 0007 rule 9's drop rules, unchanged:" Becomes: "by 0007 rule 9's drop rules, with the exceptions of decision 0014 rules 2 and 3:"
  - **Rule 6, last paragraph** (0014 rule 7). Was: "A write with no `expected_revision` has nothing to look up at the first check and goes on as today; at the locked step it compares the revision it looked at with the current one the same way." Becomes: "A write with no `expected_revision` is checked the same way, both times, from the revision its agent was last given, or, if it was given none, from the one the instance had when the write arrived (decision 0014 rule 7)."
  - **Rule 8** (0014 rule 7). Was: "A dry run that would rebase reports the same `rebased_from` and warning, and plans every change." Becomes: "A dry run that would rebase reports the same `rebased_from` and warning, and plans every change. A write that named no revision gets the warning without `rebased_from` (decision 0014 rule 7)."
  - **Rule 11's table, Cost** (0014 rule 3). Was: "as v1: two calls (`inspect_instance`, `search_game_tree`), no undo waypoint" Becomes: "as v1: two calls (`inspect_instance`, `search_game_tree`), up to six when other agents' reads and edits overtake them (decision 0014 rule 3), no undo waypoint"
  - **Rule 11, without `since_revision`** (0014 rule 8). Was: "every property that changed between the previous baseline and the map this read found, whenever `changed_since_last_read` is true (that field stays, and is true exactly when the list is not empty). `before` is the previous baseline's value, `after` the value now." Becomes: "every property that changed between the revision the session was last given (decision 0014 rule 8; for a session that was given none, the previous baseline) and the map this read found, whenever `changed_since_last_read` is true. That field stays. It is true when the list is not empty, and also when the history no longer holds that revision: then there is no list, and `since_revision_unknown` is `true`. `before` is the value at that revision, `after` the value now."
  - **Rule 11, a read too early to settle** (0014 rule 8). Was: "and its `changed_properties` compares the kept baseline with what it found." Becomes: "and its `changed_properties` compares what the session was last given (decision 0014 rule 8) with what it found."
  - **Rule 14, the second write** (0014 rule 4). Was: "it is refused before anything is sent, reason `in_doubt`, `cause` `write_in_flight`, as 1.7 built (0010 rule 9: one write per instance at a time); sent again with the same `expected_revision` after the first answered, it is rebased and succeeds." Becomes: "it waits for its turn, and is then rebased and succeeds (decision 0014 rules 4 and 5)."
  - **Rule 14, last sentence** (0014 rule 4). Was: "Who goes first, queuing and fairness stay 1.10's." Becomes: "Who goes first, queuing and fairness are decision 0014's (rules 4 and 5)."

No other accepted rule is changed. These were checked and stay true: 0003 rules 4, 7 and 8 (a timeout on every call, every server confirmed gone on shutdown, everything in memory); 0005 (no new code, status or change state; optional fields only); 0006 rule 5 (stopping lets requests in flight finish; those still in line are refused at once), rule 8 and rule 10 (a resend with the same key gets the first result); 0007 rules 5, 7, 10 and 11; 0008 rules 8 and 12; 0009 rules 8 and 11; 0010 rules 14, 15, 17 to 19 and 22 (nothing is ever sent twice); 0011 rules 2, 7, 9, 10, 12 and 13.

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| Serialise conflicting live-editor operations | §23, roadmap 1.10, 0003 rule 7 | Rules 4, 5 |
| Permit parallel read-only operations | §23, roadmap 1.10 | Rules 1 to 3 |
| Permit isolated filesystem work | §23, 0009 rule 16 | Rule 9 |
| Give each agent a baseline (session ID and scope are 0006's) | §23 | Rules 6 to 8 |
| Worktrees or separate test environments for competing changes | §23 | Rule 11 |
| No complex production scheduler | §23 | Rules 4 and 12: a line per Studio, no priorities |
| Who goes first | 0010 rule 24, 0011 rule 17 | Rule 4 |
| May a second writer wait instead of being refused? | 0010 and 0011, "Revisit if" | Rule 4 |

## Options considered

- **What takes a turn**
  - **A. The whole Studio. Chosen**, though the roadmap asks only for *conflicting* edits. The price: edits of unrelated instances wait for each other. Studio runs their Luau one at a time anyway, but the two `inspect_instance` around it could have overlapped, and while one edit recovers (up to 20 s) the rest wait or are told `timeout`. What it buys: when Studio hangs, one edit is left uncertain instead of one per agent, and one rule covers later edits that yield or take the Studio over.
  - **B. One instance.** Edits of other instances wouldn't wait, but a hung Studio would leave every agent's edit uncertain, and the thing waited for is named by a path that can come to mean another instance during the wait.
  - **C. Refuse and let the agent retry (today).** Agents poll, and nobody is first in line.
- **What a write with no `expected_revision` is checked against**
  - **A. The daemon's current baseline (today).** The silent overwrite in Context.
  - **B. Require `expected_revision`.** Safest, but it breaks every caller that leaves it out, and 0005 rule 2 makes it optional.
  - **C. The revision the session was last given. Chosen.** The agent that read is protected without having to ask, and one that names a revision gets exactly that.
- **When a call times out**
  - **A. Kill the server at once (today).** With calls overlapping, one agent's hung read would cut off another agent's edit and leave it in doubt.
  - **B. Keep using it, and kill it once it has been silent for a whole call cap.** This pull request's first version. New calls kept going to a server that may be dead, one agent's timeout could still end another's recovery, and two calls that ran out together left nobody to stop it.
  - **C. Give it up: the others finish there, new calls go to a new one. Chosen.** The price is a second `StudioMCP` process, and more while Studio hangs, each for at most one call cap.
- **What an agent whose connection was replaced may do with no `expected_revision`**
  - **A. Go on as a session that was told nothing.** Its next edit could overwrite another agent's change unheard.
  - **B. The same, with a note in the tool's text.** It comes after the edit, and an MCP client may show only `structuredContent`.
  - **C. Read again first. Chosen.** One more read, after something rare.
- **A look that was overtaken**
  - **A. Make reads wait for edits.** Simple, but a hung edit would then stop every read, which is what 1.10 is asked to end.
  - **B. Look again. Chosen.** It costs one more look, and only when it happened.

## Consequences

- **Easier:** agents look while others edit; an agent whose edit meets another's waits a moment instead of failing; when two agents want the same property, one of them hears about it, with both values; a hung call is one agent's problem; 3.5 and 4.1 get a turn to take instead of inventing one.
- **Harder:**
  - Some writes that used to go through are now refused: those with no `expected_revision` whose session last saw another value. That is the point, and the report says what to read.
  - An edit can take up to 20 s longer to answer. It still answers within its 60 s.
  - Calls now overlap, so the order of lines in a log no longer says which operation made them.
  - The daemon keeps a revision per instance and session, in memory, until the session ends.

### Revisit if

- Agents often time out waiting for a turn, or a long edit such as an import holds one for minutes: then waiting needs to be visible, or edits need splitting.
- Studio's MCP server stops answering calls that overlap, or starts answering them in one line.
- Agents that share one connection turn out to be common enough to need a baseline each.
- With several Studios open, one turns out to attach to a new server later than another: it is then presumably told "the requested `studio_id` is not connected", which is taken at its word. On Windows three attached together, within 30 ms ([evidence](../../roadmap/plans/phase-1-several-agents/evidence/windows-2026-12-20/calls-given-up-on.md)).
- Roblox ships compare-and-set for properties (0001's revisit list): the turn could shrink to the write itself.
