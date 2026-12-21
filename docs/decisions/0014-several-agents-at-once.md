# 0014. Several agents at once: reads side by side, live edits in turn, a baseline for each agent

- **Status:** proposed
- **Date:** 2026-12-20
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 1.10 (shapes 3.5, 4.1 and 4.6)
- **Supersedes:** none. Amends [0007](0007-studio-adapter.md) rule 3, [0009](0009-script-sync.md) rule 9, [0010](0010-conflict-and-reconnect.md) rules 2, 9 and 12, and [0011](0011-property-level-conflicts.md) rules 6, 11 and 14, once accepted (see "Amendments to apply on acceptance"). Roadmap 1.8's record is 0012 and 1.9's is 0013; both are being reviewed at the same time.

## Context

Roadmap 1.10: "Serialize conflicting live edits from multiple connected agents while letting reads run in parallel."

[The spec](../../BetterStudio_AI_Capability_Platform.md), §23: "Multiple external agents may connect to the same local service. Give each a session ID, scope and baseline. Serialise conflicting live-editor operations; permit parallel read-only operations and isolated filesystem work. Use worktrees or supported separate test environments for competing changes. Do not introduce a complex production scheduler before basic conflict handling works."

Earlier records leave this to 1.10 by name: 0003 rule 7 (the daemon owns "the queue that serialises writes from several agents"), 0006 rule 11, 0007 rule 13, 0009 rule 16 ("several agents writing at once beyond the per-project write lock"), 0010 rule 24 and 0011 rule 17 ("who goes first").

What `main` does today:

- **Nothing overlaps.** The adapter holds its connection lock until Studio has answered, so one agent's slow read, up to 30 s, holds up every call of every agent, reads included.
- **The second of two edits to one instance is refused** (`in_doubt`, `write_in_flight`), and its agent has to notice and try again.
- **An agent can overwrite another agent's change without either hearing of it.** A write with no `expected_revision` is checked against the instance's current baseline, which any agent's read or write moves. So a person's unseen edit stops the write, and another agent's doesn't. Turning today's refusal into a plain queue would make this more likely.
- **One agent's read hides a change from another.** `changed_since_last_read` means since any agent's last read.
- **A script write locks its whole project** while Studio is checked, up to 10 s, so two agents writing different files wait for each other, with no limit on the wait.

What Studio does was measured first ([evidence](../../roadmap/plans/phase-1-several-agents/evidence/windows-2026-12-20/studio-mcp-overlap.md)): its MCP server answers overlapping reads out of order and more than twice as fast; it runs Luau that never yields one chunk at a time; and when chunks do yield and overlap, one call's end closes the other's undo recording.

Binding decisions: 0005 (no new error code, status or change state, so `envelope_version` stays `1`), 0006 rules 4, 5 and 8 (one request at a time on a connection; stopping; sessions), 0007 rules 1, 3, 9 and 10, 0010 rules 9 to 16 and 22, 0011 rules 6 to 11.

## Decision

An agent building on this follows these rules. Each is a default Rik or Tay can accept or change on its own.

### Reads

1. **Reads run side by side.** A read is sent to Studio as soon as its operation makes the call: it waits for no other call, a live edit included. The connection's lock is held only while the server is started, checked or replaced, never while waiting for an answer. There is still one `StudioMCP` child (0007 rule 1); `rmcp` matches each answer to its call.

2. **A call that runs out of time stops the server only if the server has gone silent** (amends 0007 rule 3). It is stopped when no other call is waiting for an answer, which is always so for a single agent, or when it has owed an answer for the whole 30 s call cap without giving one to anybody. Otherwise only that call fails, with the same `timeout`, and the server stays for the others. Asking for the tool list again after the server said it changed (0007 rule 5) counts as a call here; until the list comes, nothing else is sent. A server that is stopped fails every call still waiting on it with `not_connected`, as 0007 rule 1 says.

3. **A read never records something older than what is recorded.** A read makes two calls, and meanwhile another agent's edit or read of the same instance may be recorded. What the read saw may then be the older of the two, and recording it would look like someone changed the instance back. So a read that was overtaken looks again, at most three times in all, then answers with what was recorded last. The usual read still makes two calls.

### Live edits

4. **One live edit at a time per Studio, first come first served.** A live edit is an operation that runs Luau in Studio's `Edit` data model. Each takes its Studio's **edit turn** and keeps it to its end: `studio.set_properties` from its checks to its readback, or its recovery when it is cut off (0010 rule 12), a dry run included, so that a dry run's answer is the one the write would get; and `studio.probe` with a `studio_id`, whose build read runs Luau and adds an undo waypoint. The next edit in line then starts its checks on what the first one left, so 0011 rule 6 decides whether it goes ahead or conflicts. Different Studios have different turns. An operation added later that edits a place or takes a Studio over (a playtest such as 1.9's `studio.run_tests`, an import) takes the same turn. The turn lives in the daemon (0003 rule 7); 0010 rule 9's claim stays in the adapter as the net under it.

5. **How long an edit waits: a third of the time it has left** (20 s for `studio.set_properties`, 10 s for `studio.probe`), so what remains is enough to send, read back and recover. An edit whose turn doesn't come is `failed` with `timeout`, `retriable: true`, `details.reason` `edit_turn`: nothing was sent and every change is left out of the result, since nothing was looked at. The probe reports it in its `studio` part only. An edit that waited 1 s or more says so in a warning. Once the daemon is stopping, edits still in line are refused at once with `not_connected`; the one that has the turn finishes as 0006 rule 5 says.

### Each agent's baseline

6. **An agent's baseline is the last revision BetterStudio gave its session for the instance:** by a `studio.read`, or as the `revision_after` of its own write. The daemon keeps it with the session, per Studio and path, with the instance it was for. It ends with the session, and nothing is persisted.

7. **A write with no `expected_revision` is checked as if it had named that baseline** (0011 rules 6 to 10): refused with `revision_moved` when a property it sets changed since, otherwise written on the current revision with a warning naming what did change. A given `expected_revision` always wins, and only a given one is echoed in `rebased_from`. If the instance at the path isn't the one the session was given, the write is refused with `instance_replaced`. A session that was given nothing for the instance, such as a CLI command, which is a session of its own, is checked against the revision the instance had when its write arrived: what changed while it waited in line still stops it, and what changed before can't be known. Such an agent passes `expected_revision`.

8. **A read says what changed for the agent that asks.** `changed_since_last_read` and `changed_properties` compare with the session's baseline instead of the daemon's. When the history no longer holds that revision, the read says `changed_since_last_read: true` and `since_revision_unknown: true` with no list. A session with no baseline for the instance gets the comparison 0011 rule 11 gives today.

### Script files

9. **One `sync.write_script` at a time per file, not per project** (amends 0009 rule 9). Its file check, its Studio check and its rename run in that file's turn; writes to other files don't wait. A write waits at most 10 s, then is `failed` with `timeout`, `retriable: true`, `details.reason` `file_turn`, and nothing is written. The wait for the sync tool still runs outside the turn.

10. **A script write that another write replaced while it waited says so.** When Studio shows a text the write doesn't know and the file has moved on from the revision it wrote, the result is `partially_applied` with `stale_revision`, reason `file_changed`, cause `while_waiting`, instead of blaming a person's edit in Studio (`studio_differs`).

### What this doesn't do

11. **Limits, said plainly.**
    - Agents that share one connection share one session, and so one baseline. The subagents of one Claude Code session do, through its one `betterstudio mcp`, whose calls also run one at a time (0006 rule 4). They pass `expected_revision`.
    - After a reconnect the new session starts with no baseline.
    - An edit in line still runs when its agent disconnects, like any other request (0010 rule 19 relies on that to find the result).
    - A person's edit, and the sync tool's, take no turn. They are found as before, when BetterStudio next looks (0010, 0011).
    - Nothing is merged. Two agents that want different versions of the same thing work in two Git worktrees, each with its own project, its own copy of the place and its own `betterstudio connect` (§23). `docs/setup.md` says how.
12. **Left to others:** priorities or reserving an instance across several edits; showing who is waiting; several calls at once from one agent; multi-client test runs (4.6); persisting any of this. Two more, by name:
    - **Reads during a playtest.** While 1.9's test run is on, the running game could answer a read, so reads have to wait for it. No operation here starts a playtest, so the second of 1.9 and 1.10 to be merged joins the two: the run takes its Studio's edit turn, lets the calls in flight finish, and keeps new ones back until it has ended.
    - **`sync.status` stays daemon-wide** for a Studio, though 0008 expected 1.8 or 1.10 to split it by project. Agents that share a Studio need to see everything that is in doubt there, whoever left it.
13. **Nothing new is sent to Studio, and nothing twice.** No new tool, no Luau, and at most one `execute_luau` per write (0010 rule 22). Only an overtaken read makes extra calls, and those only read.

### Proof

14. `core/tests/several_agents.rs` runs the rules through the daemon's dispatcher, one session per agent, against the fake Studio, which can now answer late or never while it goes on answering others. It ends with a storm: four agents reading and editing one instance at random, then every edit replayed in the order of its revision to check that none was lost or sent twice, no two overlapped, no agent replaced a value it hadn't seen without being told, and no read mixed two states. `sdk/cli/tests/several_agents.rs` runs two `betterstudio mcp` servers and a CLI command on one real daemon. The adapter's side is in `adapters/studio/tests/adapter/side_by_side.rs` and `agents.rs`. On a real Studio: the test `live_reads_side_by_side`, and the check by hand with two agents in [`core/LIVE.md`](../../core/LIVE.md#110-several-agents-at-once).

### Amendments to apply on acceptance

Written as Rik's records do it (0010, 0011): a header line in the older record, and each changed sentence replaced in place with the original kept. `<date>` is the day this is accepted.

- **[0007](0007-studio-adapter.md) rule 3:** "A call that runs out of time ends with error `timeout` (`retriable: true`), and the adapter kills that child when no other call is waiting for an answer or the child has owed one for the whole call cap without answering anybody (decision 0014 rule 2), since a server that stopped answering can't be trusted to answer the next call; the next call then starts a new one."
- **[0009](0009-script-sync.md) rule 9 step 5:** "Steps 2 to 5 run in the file's turn, one write at a time per file (decision 0014 rule 9), so two sessions can't interleave a check and a rename; the wait below runs outside it." Its results table gains a row: "While waiting, another write replaced the file | `partially_applied` | `written` | `stale_revision`, `details.reason` `file_changed`, `cause` `while_waiting` (decision 0014 rule 10)".
- **[0010](0010-conflict-and-reconnect.md) rule 2,** the `expected_revision` row: "when the request gave one, or the file check expected one, or the session's baseline stood in for it (decision 0014 rule 7)". **Rule 9:** "A write that finds another write to the same instance still running waits for its Studio's edit turn (decision 0014 rules 4 and 5); the refusal with `cause` `write_in_flight` remains for a caller that reaches the adapter without the turn." **Rule 12:** the recovery's first step starts a new `StudioMCP` only "if the old one is gone or was stopped (decision 0014 rule 2)".
- **[0011](0011-property-level-conflicts.md) rule 6,** its last paragraph: "A write with no `expected_revision` is checked from its session's baseline, or from the revision the instance had when the write arrived (decision 0014 rule 7)." **Rule 11:** "Without `since_revision`: `changed_properties` compares with the session's baseline (decision 0014 rule 8)". **Rule 14:** "If the second arrives while the first is still running, it waits its turn and is then rebased or refused as above (decision 0014 rule 4)."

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
  - **A. The whole Studio. Chosen.** It costs no speed, since Studio runs one piece of Luau at a time anyway. When Studio hangs, one write is left uncertain and the rest are told `timeout` with nothing sent. One rule covers later edits that yield or take the Studio over.
  - **B. One instance.** Edits to other instances wouldn't wait, but a hung Studio would leave every agent's edit uncertain, and the thing waited for is named by a path that can come to mean another instance during the wait.
  - **C. Refuse and let the agent retry (today).** Agents poll, and nobody is first in line.
- **What a write with no `expected_revision` is checked against**
  - **A. The daemon's current baseline (today).** The silent overwrite in Context.
  - **B. Require `expected_revision`.** Safest, but it breaks every caller that leaves it out, and 0005 rule 2 makes it optional.
  - **C. The revision the session was last given. Chosen.** The agent that read is protected without having to ask, and one that names a revision gets exactly that.
- **When a call times out**
  - **A. Always stop the server (today).** With calls overlapping, one agent's hung read would cut off another agent's edit and leave it in doubt.
  - **B. Never stop it.** A server that really died would then cost every later call its full timeout.
  - **C. Stop it when it has gone silent. Chosen.**
- **A read that was overtaken**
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
- Roblox ships compare-and-set for properties (0001's revisit list): the turn could shrink to the write itself.
