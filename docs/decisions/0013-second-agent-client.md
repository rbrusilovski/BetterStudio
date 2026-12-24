# 0013. A second agent client, and the loop that proves it

- **Status:** accepted (by Rik, 2026-12-21)
- **Date:** 2026-12-20
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 1.9 (shapes 1.10, 4.1, 4.2, 4.4 and 7.1)
- **Supersedes:** none. Amends [0005](0005-operation-envelope.md) rules 2 and 5, [0006](0006-core-daemon-and-channel.md) rules 5 and 9, [0007](0007-studio-adapter.md) rules 3, 5, 7, 12 and 13, [0008](0008-cli-and-mcp-server.md) rules 3, 6, 9 and 12 to 15, [0009](0009-script-sync.md) rule 9, and [0010](0010-conflict-and-reconnect.md) rules 11, 16, 19 and 20. The text of each amendment is written out under "Amendments to apply on acceptance". All of them took effect when Rik accepted this record on 2026-12-21, and each older record was updated in place the same day, with an "Amended" header line and each edited sentence marked, keeping the original text. The number 0012 is held by roadmap 1.8's evidence store and 0014 by 1.10's several agents, both built at the same time.
- **Amended 2026-12-21 by [0014](0014-several-agents-at-once.md) rule 4 (accepted by Tay, 2026-12-21):** a test run takes its Studio's edit turn and waits for the calls that are out there before it has that Studio, and only that one, to itself; a second run there waits instead of being refused. The edited cells in rules 2 and 5 and the edited sentences in rule 4 are marked.
- **Amended 2026-12-21 (asked for by Rik in [PR 24](https://github.com/rbrusilovski/BetterStudio/pull/24); wording confirmed by Rik, 2026-12-22):** BetterStudio's tool list now follows Studio 0.751.0.7511598, so rule 13's last sentence no longer says reads and property writes are off on that Studio. The edited text in rule 13 is marked.
- **Amended 2026-12-22 (approved by Rik):** rule 10's 12 seconds cover a new daemon's start only. A start that waits for an old daemon to shut down can take longer, and then the client asks again. The edited text in rule 10 is marked.
- **Amended 2026-12-21 (Rik's call):** saving test runs as evidence, and marking them stale, is left to phase 4, not 1.8. Until then a run's results are reported and not saved. The edited texts in rules 5 and 13 are marked.
- **Amended 2026-12-24 in [PR 82](https://github.com/rbrusilovski/BetterStudio/pull/82) (proposed by Rik's agent; accepted when Rik or Tay merges it into `main`, and not before):** `studio.probe` says `busy` of a test run also when a named Studio is still starting, or, with none named, when a listed Studio doesn't answer and none of the others has a place open that is or may be a copy, and `not_known` when Studio leaves out whether the place is stored on Roblox. The edited sentences in rule 5 are marked.

## Context

Roadmap 1.9: "The spec's exit gate uses two clients: confirm Codex or another agent runs the same loop through the CLI or MCP." Phase 1 closes when "two agent clients each complete a read → edit → test loop on the fixture place, and disconnect and conflict tests pass".

Two things stood in the way:

- **There was no test step.** BetterStudio could read and change a place, but had no way to run its tests. The only recorded unit-test run (0.6, Windows) called Studio's MCP server directly. 0007 rule 13 left playtests to 3.5 and 4.1 to 4.3, after Phase 1 closes, so no agent could finish the loop its exit gate asks for.
- **Only Claude Code had been tried.** Another client passes on different parts of a result, waits different times and allows different tools (rule 9). BetterStudio's own tests drive the MCP server with `rmcp`'s client, which has none of those habits.

Inputs:

- **Spec §13.1:** never assume the focused Studio window is the target. **§13.2:** register the server through each client's documented configuration; for any other terminal agent, `AGENTS.md` and a CLI with machine-readable results; "check each client's current capabilities"; "do not assume one configuration file or event-delivery mechanism works for all clients". **§13.3:** CLI and MCP give equivalent results; a `test` family. **§23:** each agent has its own session, scope and baseline. **§24:** tests run in fixtures, never against live player data; tell PASS, FAIL, NOT RUN, BLOCKED and INCONCLUSIVE apart. **§27**, row 001: "Two compatible external agent clients complete a read/edit/test loop on a fixture". The paragraph under that table: "Do not postpone basic verification until 010: every earlier directive needs its own fixture and acceptance checks."
- **[0001](0001-studio-bridge-route.md)** rule 2 (the tool allowlist, which already holds `start_stop_play`), R28 (tests run only on fixture places).
- **[0008](0008-cli-and-mcp-server.md)** rule 15 leaves "setting up and proving a second agent client such as Codex" to 1.9. **[0010](0010-conflict-and-reconnect.md)** rule 24: 1.9 follows rule 19's resend rule.

What a real Studio does around a playtest, recorded on Windows with Studio 0.751.0.7511598 on 2026-12-20, on a fixture copy (the replies in `playtest-windows.json` and `playtest-overlaps-windows.json` in `adapters/studio/tests/fixtures/replies/`, the reads and times in [`playtest-overlaps.json`](../../roadmap/plans/phase-1-second-agent/evidence/windows-2026-12-20/playtest-overlaps.json)):

- `start_stop_play` with `is_start: true` answers "Game Started" **even when a playtest is already running**, and with `false` answers "Game Stopped" even in Edit mode. Neither answer says who started it.
- **Studio carries a start out even when the server that asked for it is gone.** A start takes about 2.3 seconds. Until it has finished, Studio refuses every other start and stop ("Start play hasn't finished yet", `isError`) and does nothing. Its list says `Edit` for the first half second, then `Play`, and then for a second or more that the window doesn't answer (`responsive: false`), with neither its mode nor its file. While a stop is going, about a second, a start is refused the same way.
- `list_roblox_studios` gives each Studio's `mode`, `Edit` or `Play`, and says which place is a local file and which is stored on Roblox (`persistedToCloud`).
- **A read during a playtest can be answered by the running game.** `inspect_instance` that names no data model, as `studio.read` calls it, then gives the game's value and a `uniqueId` of zeros.
- In the `Server` data model, a chunk may `require` the place's modules and yield, and `LogService:GetLogHistory()` holds the output of that playtest.
- A playtest stopped while a chunk runs ends the chunk with "Target is closed (…)". Asked for in Edit mode, the server data model "is not available in Edit mode".

## Decision

An agent building on this follows these rules. Each is a default Rik or Tay can accept or change on its own.

### The loop

1. **What proves 1.9.** On a `fixture-run-*` copy with one bug planted in `ServerScriptService.FixtureDoorLogic` (its `<= maxDistance` becomes `< maxDistance`, so exactly one of the fixture's five unit tests fails), an agent gets **one prompt** and only BetterStudio's tools. It runs the tests and sees the failure, reads the script, writes the fix against the revision it read, and runs the tests again until all five pass. **Two different agent clients each do this.** Codex is the intended second one; "another agent" (the roadmap's words) may take its place. [`sdk/cli/LIVE-LOOP.md`](../../sdk/cli/LIVE-LOOP.md) is the script.
   - **BetterStudio's state decides, never what the agent says:** afterwards a person runs the tests, `sync.check` and a look at the file, and reads the agent's transcript for the four steps.
   - This is the first half of Phase 1's exit gate. The second half, "disconnect and conflict tests pass", is `core/tests/conflict_reconnect.rs` and `sdk/cli/tests/reconnect.rs` (0010 rule 23).
   - CI runs the same loop as three scripted clients against the fake Studio (`sdk/cli/tests/agent_loop.rs`). That proves BetterStudio's side of it, not an agent's.

### Running the tests

2. **`studio.run_tests` v1** runs the open fixture copy's own unit tests in a playtest and reports them. In 0007 rule 12's form:

   | Operation | Side effects | Input | Output | Duration | Cost | Editor |
   |---|---|---|---|---|---|---|
   | `studio.run_tests` v1 | `changes_project` (it takes over that Studio for a few seconds and runs the place's code; it changes nothing in the place, and saves nothing) | `studio_id` | `studio_id`, `place_name`, `fixture_version`, `outcome`, `run`, `passed`, `failed`, `cases` (name, outcome, message), `playtest` | `seconds` | one playtest started and stopped, and two `execute_luau` calls, one of which adds one undo waypoint; it waits its turn behind live edits and other test runs there, at most a third of its time (decision 0014 rules 4 and 5), and other operations in that Studio wait for it meanwhile; a dry run calls nothing *[Updated 2026-12-21 by decision 0014 rule 4, accepted by Tay. The original text was: "one of which adds one undo waypoint; other operations wait for it meanwhile; a dry run calls nothing"]* | yes |

   It needs `list_roblox_studios`, `execute_luau` and `start_stop_play`: a fifth row, feature `studio.run_tests`, in 0007 rule 5's table. Its `deadline_seconds` is **50** (0010 rule 16): 25 for the tests, so that all five may run into their 4-second limit; 12 kept for stopping; the rest for the checks and the start.

3. **Fixture copies only.** It runs only where Studio's list says the open place is **a file on this computer** named `fixture-run-<something>.rbxl` or `.rbxlx`, the place's own name starts `fixture-run-`, **and** `Workspace.BetterStudioFixture` starts `fixture-place/`. All of it is checked before anything starts; the marker is checked again inside the playtest, with the place's Roblox IDs, which a local file doesn't have. What Studio doesn't say counts as no. Anything else is `permission_denied`, reason `not_a_fixture`. A playtest runs a game's own code, which can reach live player data; what may run in a real game is 4.1's to decide.

4. **The order of work.** A run takes that Studio's edit turn, in line with live edits and other test runs, and then waits, at most 5 s, for the calls that are out there (decision 0014 rule 4). From then to its last step it has that Studio to itself. Every other operation's call to it waits, for as long as its own deadline allows, *[Updated 2026-12-21 by decision 0014 rule 4, accepted by Tay. The original text was: "From the first step to the last, a run has Studio's MCP server to itself. Every other operation's call waits, for as long as its own deadline allows,"]* because a read during the playtest could be answered by the running game. A script write that gets no look at Studio in that time is refused (`studio_busy`) and writes nothing, since a person may have edited the script there.
   1. This daemon isn't stopping, and isn't already running tests in that Studio: another run there has ended by the time this one has its turn (decision 0014 rule 4). *[Updated 2026-12-21 by decision 0014 rule 4, accepted by Tay. The original text was: "This daemon isn't already running tests in that Studio, and isn't stopping."]*
   2. Studio lists the place in `Edit` mode, and it is a fixture copy (rule 3). A server that has just started may not see Studio yet (0010 rule 11), and a Studio that is starting a playtest may not answer: the list is asked again until it does, for up to 5 seconds. One that still doesn't answer is `studio_busy`, never a guess.
   3. **The list is asked again, as the last call before the start.** "Game Started" can't say whose playtest it is, but this check can, together with Studio's refusal of a start while someone else's start or stop is still going. Either way it is `playtest_running`, and nothing is started.
   4. Start the playtest, but only with at least 5 seconds left, since Studio needs 2 to 3. Then run the adapter's own template, `adapters/studio/luau/run_tests.luau`, in the `Server` data model. It calls the place's runner, `ServerStorage.UnitTest.RunUnitTest`, and answers in JSON. Nothing from the request reaches Luau.
   5. **Stop the playtest, whenever a start may have reached Studio, whatever happened after it.** Up to 12 of the 50 seconds are kept for this. It has stopped when Studio answers a stop with "Game Stopped" **and** then lists `Edit`: `Edit` alone proves nothing, because a start Studio hasn't finished shows it too. A stop Studio refuses, or doesn't answer within 4 seconds, is sent again.

   **What this promises:**
   - **It doesn't stop a playtest it didn't start.** No stop is sent when no start reached Studio, or once Studio said that BetterStudio's playtest is over. What is left is the instant between the last list and the start, and even then Studio refuses a start while someone else's is still going, which takes it 2 seconds. That was recorded with a second MCP server as the other person; pressing the Play button itself wasn't tried. And if Studio never answers a start, BetterStudio can't know whose playtest it finds afterwards, so it stops that one.
   - **It stops the one it did start, or says that it couldn't.** If 12 seconds aren't enough, the result says `playtest` `left_running` and asks the person to press Stop in Studio. The next run is refused with the same words until Studio is back in Edit.
   - **A daemon asked to stop ends the run first.** The tests end where they are, reason `daemon_stopping`, and the playtest is stopped before Studio's MCP server is closed, because afterwards nothing could. A run that is still waiting for its turn, or checking the place, starts nothing. If the playtest can't be stopped, the daemon's log says so.
   - **A daemon that is killed leaves the playtest running.** The answer the agent gets then names the read that shows it (rule 5).

5. **What it reports.**
   - `outcome` uses the spec's words: **`pass`** when at least one test ran and none failed, **`fail`** when any failed or timed out, **`not_run`** when none ran (and in a dry run). It is **never `pass` when nothing ran**, and a runner that raises an error, or whose counts don't add up, is an error, not an outcome.
   - The envelope's status is `succeeded` for all three: the operation did its job, as 0005 has no word for a failed test. So a failed test also adds a warning naming the failed tests, ten at most, which both front doors print. The names are the place's own words, so they are cleaned and put in quotes.
   - `cases` come from the runner's own output lines (`[PASS]`, `[FAIL]`, `[TIMEOUT]`), after a mark unique to the run. The counts come from the runner's return value. If the lines don't match the counts, the counts stand and a warning says so.
   - It reports no change and no revision, and says nothing is `verified`. Saving a run as `test` evidence is left to phase 4. *[Updated 2026-12-21 at Rik's call. The original text was: "Saving a run as `test` evidence is for 1.8's store, once both are merged."]*
   - **A test run is never repeated by itself.** Once a start may have reached Studio, no error is `retriable`, so asking the same daemon for a lost answer (0010 rule 19) gives the first one, not a second playtest.
   - **It takes no `idempotency_key` from an agent and no `expected_revision`.** Its request is the same every time, so a key used again would answer with an earlier run's result, even after the script changed; and it has no revision to compare. `test_run`'s schema offers neither and both front doors refuse them; the daemon refuses a revision too.
   - **After a lost answer the question is whether a playtest is still going,** so both front doors say that, and name `studio.probe` of that Studio, whose `mode` answers it. The MCP server attaches it after a daemon restart.

   | `details.reason` | Code | When | In §24's words |
   |---|---|---|---|
   | `playtest_running` | `capability_unavailable`, retriable | Rule 4 steps 1 to 3 | BLOCKED |
   | `studio_busy` | `capability_unavailable`, retriable | Studio lists that window, but it doesn't answer (rule 4 step 2), or another call to it has been out for 5 s (decision 0014 rule 4) *[Updated 2026-12-21 by decision 0014 rule 4, accepted by Tay. The original text was: "Studio lists that window, but it doesn't answer (rule 4 step 2)"]* | BLOCKED |
   | `not_a_fixture` | `permission_denied` | Rule 3 | BLOCKED |
   | `no_test_runner` | `invalid_request` | The place has no `ServerStorage.UnitTest.RunUnitTest` | BLOCKED |
   | `test_runner_failed` | `capability_unavailable` | The runner raised an error, or its counts don't add up | INCONCLUSIVE |
   | `playtest_ended` | `capability_unavailable` | The playtest ended while the tests ran, for example because a person pressed Stop | INCONCLUSIVE |
   | `tests_timed_out` | `timeout` | The tests ran past the time left | INCONCLUSIVE |
   | `daemon_stopping` | `capability_unavailable` | The daemon was asked to stop | INCONCLUSIVE |

   `studio.probe` says it beforehand. The reasons that hold for every operation (0007 rule 12) come first, among them `busy` when the named Studio doesn't answer or is still starting. Then it goes by the named Studio, or, with none named, by all listed ones together, and the first of these that is true counts for `studio.run_tests`: `ready` when a fixture copy is open in Edit mode; `playing` when one is in a playtest; `not_known` when a place named like a copy is open and Studio leaves out whether it is stored on Roblox (rule 3 still refuses the run there); `busy`, only with none named, when a listed Studio doesn't answer, so that it may have a copy open; and otherwise `not_a_fixture`. A probe that names a Studio also reads its place, and says `not_a_fixture` if that lacks what rule 3 asks for, such as the marker. *[Updated 2026-12-24 in [PR 82](https://github.com/rbrusilovski/BetterStudio/pull/82), accepted by its merge into `main`. The text before was: "`studio.probe` says it beforehand: `studio.run_tests` is `unavailable`, reason `not_a_fixture`, when no fixture copy is open, `playing` while the copy is in a playtest, and `busy` when the named Studio doesn't answer."]* `doctor` shows `not_a_fixture` without counting it as something not ready: in a real game, that is how it should be. It does the same with `not_known`. It names no Studio, so `ready`, `playing` and `not_known` can come from another open Studio than the chosen one (0008 rule 9). The run itself goes by the chosen one alone, and is refused there if need be. *[Updated 2026-12-24 in [PR 82](https://github.com/rbrusilovski/BetterStudio/pull/82), accepted by its merge into `main`. The text before was: "`doctor` shows the first without counting it as something not ready: in a real game, that is how it should be."]*

6. **The `test_run` tool.** One more MCP tool, holding `studio.run_tests` alone (0008 rule 13, §13.3's `test` family): not read-only, **not destructive**, not idempotent, closed-world. `studio.*` operations otherwise join `scene_read` or `scene_change` by their side effects; this one is named in `mcp_family`, because calling it read-only or destructive would be untrue. Clients act on these hints: **Codex asks a person before `scene_change` and `script_change`, and starts `test_run`'s short playtest without asking**, in a fixture copy only (rule 3). [`docs/setup.md`](../setup.md) says how to be asked.

   **It is listed in every project**, although it can only refuse outside a fixture copy. The server can't know which place will be open when a client lists the tools, once, at the start. It costs every agent about 2,300 characters, an eighth of the tool list.

7. **Exit code 9:** the tests ran and at least one failed, or none ran (0008 rule 6 lets new codes follow 8). A dry run exits 0. A command that runs tests and exits 0 when they fail would mislead every script and every agent that reads exit codes.

### Fitting more than one client

8. **The daemon knows which agent is connected.** `betterstudio mcp` puts the MCP client's own `clientInfo` name and version in its `hello` (0006 rule 4's `client`), instead of `betterstudio-cli` for every agent. They come from `initialize`, or from each request for a client on MCP 2026-07-28, which has no `initialize`. The name is what the client says it is, for people to read, and grants nothing. Only letters and digits of any script, printable ASCII and spaces are kept, 64 characters at most, and an empty name becomes `betterstudio-mcp`. `daemon.status` gains `clients`, the name, version and access of each open session, **on a control connection only**, which is what `betterstudio daemon status` opens for a person: a name is the client's own text, so no agent is given the others'.

9. **Nothing an agent needs may live in only one place.** Clients drop different halves of the same answer. The facts below were read on 2026-12-20: Codex's in its source, on the `main` branch, when `rust-v0.179.0` was the newest release; Claude Code's in its documentation ([variables][claude-env], [servers][claude-mcp]):

   | What | Codex | Claude Code | GitHub Copilot CLI 1.0.112 | What BetterStudio does |
   |---|---|---|---|---|
   | A result the model sees | `structuredContent` only, when there is any ([`models.rs`]) | `structuredContent` for a success, the text only for an error (seen with 2.1.334) | not checked | Both halves carry each error's code and message, and a conflict's report (0008 rule 14, unchanged) |
   | The server's instructions | used; "keep the first 512 characters self-contained" ([docs][codex-mcp]) | used | left out unless `--allow-all-mcp-server-instructions` (`copilot --help`) | The rules an agent must follow come first, in 512 characters, and the tool descriptions repeat them; a test checks both |
   | How much of a text | that first part is promised; more isn't said | 4,096 characters of the instructions and of a tool it loads at the start, 16,384 of one its tool search finds (2,048 before 2.1.296); the rest is cut without a word ([docs][claude-mcp]) | not checked | Each description opens with what matters most, and a test holds every one, and the instructions, to 4,096 |
   | Changing tools, with no person to ask | refused unless allowed in the config: a tool that is destructive or open-world needs approval, and `codex exec` can't ask ([`mcp_tool_call.rs`]) | refused unless allowed (`--allowedTools`) | refused unless allowed (`copilot --help`) | Honest hints (rule 6); setup says exactly what to allow |
   | Time to start | 30 s ([`rmcp_client.rs`]; 10 s in older versions, such as `rust-v0.98.0`, and still in [the docs][codex-mcp], which add that an optional server not ready in 1 s misses the first turn) | 30 s ([docs][claude-env]) | not checked | Rule 10; setup marks the server required |
   | Time for one call | 300 s ([`rmcp_client.rs`]; 60 s in `rust-v0.98.0` and still in the docs, 120 s in `rust-v0.120.0`) | about 28 hours ([docs][claude-env]) | set with `--timeout` | The longest answer takes about 140 s (0010 rules 16 and 19); setup gives Codex 300 whatever its version |
   | Environment passed to the server | a short fixed list ([`utils.rs`]) | everything ([docs][claude-env]) | `PATH` and "a small set of platform-specific" ones ([docs][copilot-mcp]) | Besides the system's own (`PATH`, `SYSTEMROOT`), it needs `LOCALAPPDATA` on Windows and `TMPDIR` on macOS. Codex passes both. `agent_loop.rs` runs the loop with Codex's list plus the test's own daemon address and fake Studio, and checks apart that Codex's list alone gives the same address as a terminal |
   | Folder the server starts in | the folder Codex works in ([`stdio_server_launcher.rs`]) | the project folder | not checked | Setup passes `--project` and keeps the entry in the game's own config |

   **A client that doesn't pass `TMPDIR` on macOS gets a daemon of its own.** The daemon's address there is under `TMPDIR` (0006 rule 2), so without it `betterstudio mcp` would start a second daemon in `/tmp`, and `daemon status` in a terminal wouldn't show that agent. Setup passes `TMPDIR` by hand for Copilot CLI and unknown clients. Asking macOS itself for the folder would close this for good; it needs a Mac to prove, so it is left to a change of its own.

   **Only the person picks a Studio** (0008 rule 8). When the remembered Studio is gone, the hint to run `betterstudio connect` was in the text half only, so Codex's model would see just "run studio.probe for the open Studios" and could pick one itself. The rule is now in the instructions' first 512 characters and in `scene_read`'s description.

10. **`initialize` is answered at once.** `betterstudio mcp` used to open its daemon session first, starting the daemon if needed, which can take 10 seconds when the daemon can't start, as long as older Codex versions wait. The person then saw the client's timeout instead of BetterStudio's reason. Now it answers `initialize`, then opens the session in the background, knowing the client's name (rule 8).
    - **The first tool list waits for that session, for at most 12 seconds:** longer than the 10 a new daemon gets to answer (0008 rule 7), so the daemon's own reason gets through, and shorter than the 30 that Claude Code and Codex wait. Then it fails and says why. A start that waits for an old daemon to shut down, or for another starter, can take longer than 12 seconds: the list then fails, the start goes on, and a client that asks again gets the tools. *[Updated 2026-12-22, approved by Rik. The original text was: "longer than the 10 a daemon gets to start (0008 rule 7), so the daemon's own reason gets through, and shorter than the 30 that Claude Code and Codex wait. Then it fails and says why."]*
    - **Later lists never wait.** A call holds the session until it is answered, up to a minute for a test run, and a client may ask for the tools meanwhile. It gets them as they were last listed.
    - A start that takes longer goes on, so the daemon is there for the next call or the next server. A client that closes stdin meanwhile waits about a second for the server to end, or about six if a request of its own was still open.
    - A daemon from before an update lacks the newer operations. The server's log says so, and a call to a tool it has nothing for says to run `betterstudio daemon stop`.

11. **Registration follows each client's own documentation** (§13.2) and is written down in [`docs/setup.md`](../setup.md): Claude Code (1.5), Codex and Copilot CLI. BetterStudio never edits a client's configuration itself (7.1 may, with permission). Codex keeps one configuration for every folder by default, so setup puts BetterStudio's entry in the game's own `.codex/config.toml`: an entry naming one game in the shared file would let an agent working anywhere change that game's Studio.

12. **Any other terminal agent uses the CLI.** `docs/setup.md` has a block to paste into a game's `AGENTS.md`: the commands of the loop, and what each exit code asks the agent to do. The loop runs through the CLI alone in CI (rule 1). An agent that runs its shell commands in a sandbox may not reach the daemon from there; its MCP server isn't sandboxed, so MCP comes first where a client has it.

13. **What 1.9 leaves to others.** Scenarios, readiness signals, player input and captures (4.1 to 4.3); tests in real games, and approval for them (4.1); saving test runs as evidence, and marking them stale (phase 4) *[Updated 2026-12-21 at Rik's call. The original text was: "(1.8, 4.4)"]*; setting clients up from an installer (7.1); skills for clients that support them (phase 2). **Ordering several agents' edits is 1.10's** (0014): its edit turn takes the place of rule 4's hold for edits, but a read must still wait while a playtest runs. **Studio's changed tool contract is 1.3's** (0.751.0.7511598 requires `datamodel_type` for `inspect_instance` and `script_read`, [PR 20](https://github.com/rbrusilovski/BetterStudio/pull/20)): PR 24 follows it, and those operations worked on that Studio on macOS on 2026-12-21, so this record's live check needs that build or newer. PR 24's own code hasn't run on a Windows Studio yet; reads and property edits worked there on 2026-12-20 with an equivalent local patch ([1.10's evidence](../../roadmap/plans/phase-1-several-agents/evidence/windows-2026-12-20/two-agents-on-studio.md)). *[Updated 2026-12-21 in PR 24. The original text was: "until it is re-recorded, `studio.read`, `studio.set_properties` and script readback are off on that Studio, and so is this record's live check."]*

### Calls for Rik and Tay

Rik accepted this record as written on 2026-12-21, so each default below stands.

- **A playtest operation in Phase 1** (rules 2 to 5), which amends 0007 rule 13. The spec's gate asks for a test, and nothing else in Phase 1 provides one. The alternatives are under Options. Default: yes.
- **Fixture copies only** (rule 3). Default: yes.
- **`test_run` starts a playtest without Codex asking first** (rule 6), because it is marked not destructive. 0008 rule 13 marks every other changing tool destructive. The alternatives: mark it destructive too, so every client asks, and `codex exec` refuses it until it is allowed by name; or keep the hint and have setup make Codex ask (`default_tools_approval_mode = "writes"`). Default: not destructive, with setup saying how to be asked.
- **`test_run` is listed in every project** (rule 6), not only where a fixture copy is open. The alternative is a flag on `betterstudio mcp` that turns it on. Default: everywhere.
- **Exit code 9** (rule 7). Default: yes.
- **The session opens after `initialize`** (rule 10), which amends 0008 rule 12. Default: yes.
- **Which agent counts as the second** (rule 1): Codex, or another in its place. Default: Codex.

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| Confirm Codex or another agent runs the same loop through the CLI or MCP | roadmap 1.9 | Rules 1, 11, 12 |
| Two agent clients complete a read, edit, test loop on a fixture | §27 row 001, Phase 1's gate | Rules 1 to 5 |
| Tests run in fixtures, never with live player data | §24, 0001 R28 | Rules 3, 13 |
| PASS, FAIL, NOT RUN, BLOCKED and INCONCLUSIVE kept apart | §24 | Rules 5, 7 |
| A `test` family whose description gives cost, side effects and editor need | §13.3 | Rule 6 |
| Register each client through its documented configuration | §13.2 | Rule 11 |
| `AGENTS.md` and a CLI with machine-readable results for other agents | §13.2 | Rule 12 |
| Don't assume one mechanism works for all clients | §13.2 | Rules 9, 10 |
| Never assume the focused Studio is the target | §13.1 | Rule 9 |
| A session per agent | §23 | Rule 8 |
| The resend rule for a second client | 0010 rule 24 | 0010 rule 19 holds for every client; rule 5 says what it means for a test run |

## Options considered

- **How the loop tests**
  - **A. A small fixture-only operation now. Chosen** (rules 2 to 5). The gate can be met through BetterStudio, and Phase 4 starts from something that has run on a real Studio.
  - **B. Count BetterStudio's own readback as the test.** No new operation, but §24 and §27 name testing and readback separately, and a readback can't see that a script's logic is wrong.
  - **C. The agent runs the tests through Roblox's own Studio MCP server.** No new operation either, but `execute_luau` there can change anything, past every check BetterStudio makes, and the loop would no longer be "through the CLI or MCP".
  - **D. Wait for 4.1's scenario runner.** Phase 4 unlocks only after Phase 1 closes, and Phase 1 can't close without a test.
- **Where the tests run**
  - **A. In a playtest's server data model. Chosen.** Fresh every run.
  - **B. In Edit mode.** No playtest, but Studio keeps a module's first `require` result for as long as the place is open, so a run after a fix could test the old code.
- **How a failed test looks to a program**
  - **A. `succeeded`, with `outcome` `fail`, a warning and exit 9. Chosen.** No envelope change.
  - **B. A new error code.** `failed` would say the operation didn't work when it did, and 0005 would need a new version.
- **How to know a playtest is over**
  - **A. Studio's "Game Stopped", then `Edit`. Chosen** (rule 4).
  - **B. `Edit` alone.** A start Studio hasn't finished yet looks the same, so a run could say "stopped" and leave a playtest that begins a moment later.
  - **C. Wait a fixed time after a lost start.** Slower every time, and too short on a slow computer.
- **How the daemon learns the agent's name**
  - **A. From MCP itself. Chosen** (rule 8). Every MCP client names itself.
  - **B. A flag on `betterstudio mcp`.** One more thing to set up, and to get wrong.
- **Where Codex's entry goes**
  - **A. The game's own `.codex/config.toml`. Chosen** (rule 11).
  - **B. `codex mcp add`, which writes the shared `~/.codex/config.toml`.** One command, but the entry then applies in every folder. Setup mentions it with that warning.

## Consequences

- **Easier:** an agent can check its own work; Phase 1's gate can be met; a person can see which agents are connected; a client that starts BetterStudio while the daemon is broken gets the reason; adding a third client is a setup section and a row in rule 9.
- **Harder:**
  - A playtest takes over the person's Studio for a few seconds, and every other agent's Studio call waits for it, up to 50 seconds when the tests hang.
  - A daemon killed in the middle leaves the playtest running.
  - Rule 9's table describes other people's programs and will go out of date. Setup sections carry the date they were read.
  - The fixture's unit-test layout and its runner's output lines are now part of an operation: moving `ServerStorage.UnitTest.RunUnitTest`, or changing what it prints or returns, needs a new template version ([`fixtures/roblox/README.md`](../../fixtures/roblox/README.md), "Change the fixture").
  - `clients` in `daemon.status` is what each client calls itself. It must never be used to allow anything.

### What would make us revisit

Write a superseding record if any of these happen:

- 4.1 lands: it decides whether `studio.run_tests` becomes a scenario, or goes.
- Tests are wanted outside fixture places.
- A client that matters shows its model neither the structured content nor the text, or stops naming itself.
- Studio's `start_stop_play` starts saying whether it started anything, or stops refusing a start while another one is still going: rule 4 leans on both.

## Amendments to apply on acceptance

Each is written in Rik's format (0007 rules 5, 6 and 13; 0010's and 0011's amendments): a header line added to the older record, and each changed sentence replaced in place with an inline note keeping the original text. `<date>` is the day this record is accepted and `<name>` who accepts it. A person applies them, or an agent at their request. Applied on 2026-12-21, after 0014's, with these differences in form: in 0007 rule 3 and 0009 rule 9 step 3, which 0014 had already edited, the text is the combined one that 0014 gives, with each record's part marked on its own; a new table row has its note inside its last cell; and 0007 rule 12's new row has the wording of rule 2 as 0014 amended it.

- **[0005](0005-operation-envelope.md).** Header: "- **Amended <date> by [0013](0013-second-agent-client.md) rule 5 (accepted by <name>, <date>):** an operation with no revision to compare refuses a request that gives one, and `retriable` also says that a repeat is safe. The new sentence in rule 2 and the edited one in rule 5 are marked."
  - **Rule 2, the `expected_revision` row's Meaning, a new last sentence**: "An operation that has no revision to compare it with refuses it with `invalid_request` instead of leaving it unread (`studio.run_tests`, decision 0013 rule 5). *[Added <date> by decision 0013 rule 5, accepted by <name>. This sentence is new; there was no original text.]*"
  - **Rule 5**: "`retriable` (default `false`) says whether sending the same request again might succeed, and may be done without asking anyone. `studio.run_tests` says `false` once its playtest may have started: another run might succeed, but each one takes over the person's Studio (decision 0013 rule 5). *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "`retriable` (default `false`) says whether sending the same request again might succeed."]*"
- **[0006](0006-core-daemon-and-channel.md).** Header: "- **Amended <date> by [0013](0013-second-agent-client.md) rules 4 and 8 (accepted by <name>, <date>):** a daemon asked to stop ends a test run first, and `daemon.status` tells a control connection who opened each session. The new sentence in rule 5 and the edited one in rule 9 are marked."
  - **Rule 5, Stop, a new last sentence**: "A `studio.run_tests` in flight ends its tests at once and stops its playtest; if that takes longer than those 10 seconds, the daemon waits up to 12 more before it closes Studio's MCP server, because afterwards nothing could stop it (decision 0013 rule 4). *[Added <date> by decision 0013 rule 4, accepted by <name>. This sentence is new; there was no original text.]*"
  - **Rule 9, the operations in 1.2**: "`daemon.status` (read-only; its session count leaves out control connections, and on a control connection it also gives `clients`, the name, version and access of each open session, decision 0013 rule 8) *[Updated <date> by decision 0013 rule 8, accepted by <name>. The original text was: "`daemon.status` (read-only; its session count leaves out control connections)"]*"
- **[0007](0007-studio-adapter.md).** Header: "- **Amended <date> by [0013](0013-second-agent-client.md) rules 2 to 5 (accepted by <name>, <date>):** `studio.run_tests` runs a fixture copy's own unit tests in a playtest, and `studio.probe` says where it can. The new rows in rules 5, 7 and 12 and the edited texts in rules 3, 7, 12 and 13 are marked."
  - **Rule 3**: "A call that runs out of time ends with error `timeout` (`retriable: true`, but `false` in `studio.run_tests` once its playtest may have started, decision 0013 rule 5), and the adapter kills that child, *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "A call that runs out of time ends with error `timeout` (`retriable: true`), and the adapter kills that child,"]*"
  - **Rule 5's table, a new row**: "| `studio.run_tests` | `list_roblox_studios`, `execute_luau`, `start_stop_play` | *[Added <date> by decision 0013 rule 2, accepted by <name>. This row is new; there was no original text.]*"
  - **Rule 7's table, a new row**: "| `studio.run_tests` refuses, or its tests can't be judged | 1.9's recordings; decision 0013 rule 5 | the codes and reasons in decision 0013 rule 5's table | as there | *[Added <date> by decision 0013 rule 5, accepted by <name>. This row is new; there was no original text.]*"
  - **Rule 7, a new sentence before "An agent that gets `not_connected`"**: "In `studio.run_tests` it is always `false` once the playtest may have started, whatever this table says of the same failure elsewhere (decision 0013 rule 5). *[Added <date> by decision 0013 rule 5, accepted by <name>. This sentence is new; there was no original text.]*"
  - **Rule 12's table, a new row**: "decision 0013 rule 2's row *[Added <date> by decision 0013 rule 2, accepted by <name>. This row is new; there was no original text.]*"
  - **Rule 12's table, the `studio.probe` row's Output**: "per operation `ready`, `unavailable` (reason `os`, `contract`, `no_studio`, `not_connected`, and for `studio.run_tests` also `not_a_fixture`, `playing` or `busy`, decision 0013 rule 5) or `needs_approval` *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "per operation `ready`, `unavailable` (reason `os`, `contract`, `no_studio`, `not_connected`) or `needs_approval`"]*"
  - **Rule 13**: "playtest, console and capture operations (3.5, 4.1–4.3; stage 6 uses the playtest only in its test-only probe), except `studio.run_tests`, for fixture copies only (decision 0013 rules 2 to 5) *[Updated <date> by decision 0013 rule 2, accepted by <name>. The original text was: "playtest, console and capture operations (3.5, 4.1–4.3; stage 6 uses the playtest only in its test-only probe)"]*"
- **[0008](0008-cli-and-mcp-server.md).** Header: "- **Amended <date> by [0013](0013-second-agent-client.md) rules 5 to 8 and 10 (accepted by <name>, <date>):** exit code 9 for tests that didn't pass; the MCP server opens its session after `initialize`, named for its client; and a sixth tool, `test_run`. The edited sentences, cells and rows in rules 3, 6, 9 and 12 to 15 are marked."
  - **Rule 3's table, the `op run` row's options**: "`--dry-run`, `--expected-revision`, `--idempotency-key` (neither of these two for `studio.run_tests`, decision 0013 rule 5); a `daemon.*` operation only if the daemon lists it as `read_only` (below) *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "`--dry-run`, `--expected-revision`, `--idempotency-key`; a `daemon.*` operation only if the daemon lists it as `read_only` (below)"]*"
  - **Rule 6's table, the `0` row's When**: "`succeeded`, unless code 9 says otherwise; `doctor` with nothing not ready *[Updated <date> by decision 0013 rule 7, accepted by <name>. The original text was: "`succeeded`; `doctor` with nothing not ready"]*"
  - **Rule 6's table, the `8` row's When**: "degraded, not failed: the daemon not running, a project not initialised, a remembered Studio not listed, an operation `unavailable` (but not `studio.run_tests` where no fixture copy is open, decision 0013 rule 5) *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "degraded, not failed: the daemon not running, a project not initialised, a remembered Studio not listed, an operation `unavailable`"]*"
  - **Rule 6's table, a new row**: "| `9` | The tests didn't pass | `op run studio.run_tests` whose `outcome` is `fail` or `not_run`, except a dry run | *[Added <date> by decision 0013 rule 7, accepted by <name>. This row is new; there was no original text.]*"
  - **Rule 6, the order**: "any `unknown` change or `partially_applied` gives 4; otherwise a `succeeded` `studio.run_tests` that wasn't a dry run and whose `outcome` isn't `pass` gives 9 (decision 0013 rule 7); otherwise `succeeded` gives 0; otherwise the **first** error's code decides. *[Updated <date> by decision 0013 rule 7, accepted by <name>. The original text was: "any `unknown` change or `partially_applied` gives 4; otherwise `succeeded` gives 0; otherwise the **first** error's code decides."]*"
  - **Rule 9**: "and each registered operation's readiness from the probe (`studio.run_tests` where no fixture copy is open is shown and still counts as `ok`, decision 0013 rule 5), plus any operation in no MCP family (rule 13). *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "and each registered operation's readiness from the probe, plus any operation in no MCP family (rule 13)."]*"
  - **Rule 12, the session**: "It answers `initialize` at once and then opens **one `hello` session** for its lifetime, named for the MCP client that started it, `read_write` unless `--read-only`, and never above the project's `max_access` (0006 rule 8). The first tool list waits for that session for at most 12 seconds and then fails with the reason; later ones don't wait for a call that is still running (decision 0013 rules 8 and 10). *[Updated <date> by decision 0013 rules 8 and 10, accepted by <name>. The original text was: "It opens **one `hello` session** for its lifetime, `read_write` unless `--read-only`, and never above the project's `max_access` (0006 rule 8)."]*"
  - **Rule 12, a change after a restarted daemon**: "its result is an error with `not_connected` whose text says the outcome is unknown and the change may have applied (after a test run, that the playtest may still be running), with a readback attached (`studio.read` of the written properties, `sync.check` of the script file, or `studio.probe` of the Studio the tests ran in; decisions 0010 rule 19 and 0013 rule 5). *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "its result is an error with `not_connected` whose text says the outcome is unknown and the change may have applied, with a readback attached (`studio.read` of the written properties, or `sync.check` of the script file; decision 0010 rule 19)."]*"
  - **Rule 13's table, a new row after `script_change`**: "| `test_run` | `studio.run_tests` | `readOnlyHint: false`, `destructiveHint: false` (it changes nothing in the place), `idempotentHint: false` | *[Added <date> by decision 0013 rule 6, accepted by <name>. This row is new; there was no original text.]*"
  - **Rule 13, the input**: "Each family tool's input is `{ "operation", "input", "expected_revision"?, "dry_run"?, "idempotency_key"? }` (`test_run`'s has neither `expected_revision` nor `idempotency_key`, decision 0013 rule 5), with `operation` an enum of the family's operations; *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "Each family tool's input is `{ "operation", "input", "expected_revision"?, "dry_run"?, "idempotency_key"? }`, with `operation` an enum of the family's operations;"]*"
  - **Rule 13, how families are built**: "and a new `studio.*` operation joins `scene_read` or `scene_change` by its side effects, without code changes, except `studio.run_tests`, which has a tool of its own (decision 0013 rule 6). *[Updated <date> by decision 0013 rule 6, accepted by <name>. The original text was: "and a new `studio.*` operation joins `scene_read` or `scene_change` by its side effects, without code changes."]*"
  - **Rule 14, the fields that may differ**: "`uptime_seconds`, `sessions` and `clients` (which only a control connection gets, decision 0013 rule 8) in `daemon.status` *[Updated <date> by decision 0013 rule 8, accepted by <name>. The original text was: "`uptime_seconds` and `sessions` in `daemon.status`"]*"
  - **Rule 15**: "the `skills`, `knowledge`, `context`, `tool`, `port`, `test` and `directive` commands and their MCP families (phases 2–6; the `test_run` tool, for `studio.run_tests` alone, is decision 0013's) *[Updated <date> by decision 0013 rule 6, accepted by <name>. The original text was: "the `skills`, `knowledge`, `context`, `tool`, `port`, `test` and `directive` commands and their MCP families (phases 2–6)"]*"
- **[0009](0009-script-sync.md).** Header: "- **Amended <date> by [0013](0013-second-agent-client.md) rule 4 (accepted by <name>, <date>):** a script write whose look at Studio never got a turn is refused, instead of going ahead unchecked. The edited sentence in rule 9 is marked."
  - **Rule 9, step 3**: "A Studio that can't be reached doesn't stop the write; the result warns that Studio wasn't checked. A check that never got its turn, because BetterStudio had Studio for something else during all of its 10 seconds (a test run, say), does stop it: `failed`, `capability_unavailable`, reason `studio_busy`, `retriable`, nothing written (decision 0013 rule 4). *[Updated <date> by decision 0013 rule 4, accepted by <name>. The original text was: "A Studio that can't be reached doesn't stop the write; the result warns that Studio wasn't checked."]*"
- **[0010](0010-conflict-and-reconnect.md).** Header: "- **Amended <date> by [0013](0013-second-agent-client.md) rules 4 and 5 (accepted by <name>, <date>):** `studio.run_tests` has a deadline and, after a lost answer, a read that shows whether a playtest is still running; and an instance list asked about one Studio waits for it to attach and to answer. The new row in rule 16, the new sentence in rule 11 and the edited ones in rules 19 and 20 are marked."
  - **Rule 11, a new sentence after "The same applies to the recovery readback (rule 12)."**: "It also applies to the instance list itself when an operation asks it about one Studio (`studio.probe` with a `studio_id`, `studio.run_tests`): a list without that Studio, or that says it doesn't answer, is not trusted until the wait is over (decision 0013 rule 4). *[Added <date> by decision 0013 rule 4, accepted by <name>. This sentence is new; there was no original text.]*"
  - **Rule 16's table, a new row**: "| `studio.run_tests` | **50** | At most 25 s for the tests; the last 12 s are kept for stopping the playtest (decision 0013 rules 2 and 4) | *[Added <date> by decision 0013 rule 2, accepted by <name>. This row is new; there was no original text.]*"
  - **Rule 19, step 1**: "the agent's `idempotency_key` if given, otherwise one it makes (`mcp-` and a v4 UUID's 32 hex digits); for `studio.run_tests`, which takes none from an agent, always one it makes (decision 0013 rule 5). *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "the agent's `idempotency_key` if given, otherwise one it makes (`mcp-` and a v4 UUID's 32 hex digits)."]*"
  - **Rule 19, another `daemon_run`**: "After `studio.run_tests` it says that the playtest may still be running, and the readback is `studio.probe {studio_id}`, whose `mode` answers that (decision 0013 rule 5). Another changing operation (none yet) gets no readback. *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "Another changing operation (none yet) gets no readback."]*"
  - **Rule 20**: "`betterstudio op run sync.check --input '{"paths":[…]}'` for `sync.write_script` (the 1.6 review's ask), `betterstudio op run studio.probe --input '{"studio_id":…}'` for `studio.run_tests`, saying what its `mode` means (decision 0013 rule 5), and "read the resource back" for any other. *[Updated <date> by decision 0013 rule 5, accepted by <name>. The original text was: "`betterstudio op run sync.check --input '{"paths":[…]}'` for `sync.write_script` (the 1.6 review's ask), and "read the resource back" for any other."]*"

No other accepted rule is changed. These were checked and stay true: 0001 rule 2 and 0007 rule 4 (`start_stop_play` was already on the allowlist); 0005 rules 3 and 8 (no new status, code or change state; the envelope is unchanged); 0006 rule 10 (keys work as before; the MCP server's own key for a test run is used once); 0007 rule 1 (still one server and one connection; a test run holds it for longer); 0007 rule 6 (every run names its `studio_id`); 0008 rule 7 (what starts the daemon) and rule 8 (only the person chooses a Studio); 0009 otherwise (what a script write says and does is as before); 0010 rule 15 (a waiting write's polls go on) and rule 22 (a test run is never repeated by itself either; only its stop is sent again).

[claude-env]: https://code.claude.com/docs/en/env-vars
[claude-mcp]: https://code.claude.com/docs/en/mcp#tool-search-for-mcp-server-authors
[codex-mcp]: https://learn.chatgpt.com/docs/extend/mcp.md?surface=cli
[copilot-mcp]: https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers
[`models.rs`]: https://github.com/openai/codex/blob/main/codex-rs/protocol/src/models.rs
[`mcp_tool_call.rs`]: https://github.com/openai/codex/blob/main/codex-rs/core/src/mcp_tool_call.rs
[`rmcp_client.rs`]: https://github.com/openai/codex/blob/main/codex-rs/codex-mcp/src/rmcp_client.rs
[`utils.rs`]: https://github.com/openai/codex/blob/main/codex-rs/rmcp-client/src/utils.rs
[`stdio_server_launcher.rs`]: https://github.com/openai/codex/blob/main/codex-rs/rmcp-client/src/stdio_server_launcher.rs
