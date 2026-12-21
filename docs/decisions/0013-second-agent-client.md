# 0013. A second agent client, and the loop that proves it

- **Status:** proposed
- **Date:** 2026-12-20
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 1.9 (shapes 1.10, 4.1, 4.2, 4.4 and 7.1)
- **Supersedes:** none. Amends [0007](0007-studio-adapter.md) rules 5, 12 and 13, [0008](0008-cli-and-mcp-server.md) rules 6, 12, 13 and 14, and [0010](0010-conflict-and-reconnect.md) rules 16 and 19, once accepted (see "Amendments to apply on acceptance"). The number 0012 is held by roadmap 1.8's evidence store, which is being built at the same time.

## Context

Roadmap 1.9: "The spec's exit gate uses two clients: confirm Codex or another agent runs the same loop through the CLI or MCP." Phase 1 closes when "two agent clients each complete a read → edit → test loop on the fixture place, and disconnect and conflict tests pass".

Two things stood in the way:

- **There was no test step.** BetterStudio could read and change a place, but had no way to run its tests. The only recorded unit-test run (0.6, Windows) called Studio's MCP server directly. 0007 rule 13 left playtests to 3.5 and 4.1 to 4.3, after Phase 1 closes, so no agent could finish the loop its exit gate asks for.
- **Only Claude Code had been tried.** Another client passes on different parts of a result, waits different times and allows different tools (rule 9). BetterStudio's own tests drive the MCP server with `rmcp`'s client, which has none of those habits.

Inputs:

- **Spec §13.1:** never assume the focused Studio window is the target. **§13.2:** register the server through each client's documented configuration; for any other terminal agent, `AGENTS.md` and a CLI with machine-readable results; "check each client's current capabilities"; "do not assume one configuration file or event-delivery mechanism works for all clients". **§13.3:** CLI and MCP give equivalent results; a `test` family. **§23:** each agent has its own session, scope and baseline. **§24:** tests run in fixtures, never against live player data; tell PASS, FAIL, NOT RUN, BLOCKED and INCONCLUSIVE apart. **§27**, row 001: "Two compatible external agent clients complete a read/edit/test loop on a fixture". The paragraph under that table: "Do not postpone basic verification until 010: every earlier directive needs its own fixture and acceptance checks."
- **[0001](0001-studio-bridge-route.md)** rule 2 (the tool allowlist, which already holds `start_stop_play`), R28 (tests run only on fixture places).
- **[0008](0008-cli-and-mcp-server.md)** rule 15 leaves "setting up and proving a second agent client such as Codex" to 1.9. **[0010](0010-conflict-and-reconnect.md)** rule 24: 1.9 follows rule 19's resend rule unchanged.

What a real Studio does in a playtest, checked on Windows with Studio 0.751.0.7511598 on 2026-12-20 on a fixture copy (recorded in `adapters/studio/tests/fixtures/replies/playtest-windows.json`):

- `start_stop_play` with `is_start: true` answers "Game Started" **even when a playtest is already running**, and with `false` answers "Game Stopped" even in Edit mode. Neither answer says who started it.
- `list_roblox_studios` gives each Studio's `mode`: `Edit` or `Play`.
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

2. **`studio.run_tests` v1** runs the open fixture place's own unit tests in a playtest and reports them. In 0007 rule 12's form:

   | Operation | Side effects | Input | Output | Duration | Cost | Editor |
   |---|---|---|---|---|---|---|
   | `studio.run_tests` v1 | `changes_project` (it takes over that Studio for a few seconds and runs the place's code; it changes nothing in the place, and saves nothing) | `studio_id` | `studio_id`, `place_name`, `fixture_version`, `outcome`, `run`, `passed`, `failed`, `cases` (name, outcome, message), `playtest` | `seconds` | one playtest started and stopped, and two `execute_luau` calls, one of which adds one undo waypoint; a dry run calls nothing | yes |

   It needs `list_roblox_studios`, `execute_luau` and `start_stop_play`: a sixth row, feature `studio.run_tests`, in 0007 rule 5's table. Its `deadline_seconds` is **50** (0010 rule 16), so the answer comes inside the 60 seconds Codex waits for a tool by default.

3. **Fixture copies only.** It runs only where the place's name starts `fixture-run-` **and** `Workspace.BetterStudioFixture` starts `fixture-place/`, both read before anything starts, and the marker again inside the playtest. Anything else is `permission_denied`, reason `not_a_fixture`. A playtest runs a game's own code, which can reach live player data; what may run in a real game is 4.1's to decide.

4. **The order of work, and what it never does.**
   1. This daemon isn't already running tests in that Studio, and `list_roblox_studios` says its mode is `Edit`. Otherwise `capability_unavailable`, reason `playtest_running`, `retriable`. **It never stops a playtest it didn't start**, and Studio's answers can't tell whose it is, so this check comes first.
   2. The fixture check (rule 3).
   3. Start the playtest, then run the adapter's own template, `adapters/studio/luau/run_tests.luau`, in the `Server` data model. It calls the place's runner, `ServerStorage.UnitTest.RunUnitTest`, and answers in JSON. Nothing from the request reaches Luau.
   4. **Stop the playtest, always**, once a start was sent, whatever happened after it. Up to 12 of the 50 seconds are kept for this. Then `list_roblox_studios` must say `Edit` again. If it doesn't, the result says `playtest` `left_running` and warns the person to press Stop in Studio.

   A person can still press Play in the instant between the check and the start; the run would then stop their playtest. Studio offers nothing to close that gap.

5. **What it reports.**
   - `outcome` uses the spec's words: **`pass`** when at least one test ran and none failed, **`fail`** when any failed or timed out, **`not_run`** when none ran (and in a dry run). It is **never `pass` when nothing ran**, and a runner that raises an error, or whose counts don't add up, is an error, not an outcome.
   - The envelope's status is `succeeded` for all three: the operation did its job, as 0005 has no word for a failed test. So a failed test also adds a warning naming each failed case, which both front doors print.
   - `cases` come from the runner's own output lines (`[PASS]`, `[FAIL]`, `[TIMEOUT]`), after a mark unique to the run. The counts come from the runner's return value. If the lines don't match the counts, the counts stand and a warning says so.
   - It reports no change and no revision, and says nothing is `verified`. Saving a run as `test` evidence is for 1.8's store, once both are merged.

   | `details.reason` | Code | When |
   |---|---|---|
   | `playtest_running` | `capability_unavailable`, retriable | Rule 4 step 1 |
   | `not_a_fixture` | `permission_denied` | Rule 3 |
   | `no_test_runner` | `invalid_request` | The place has no `ServerStorage.UnitTest.RunUnitTest` |
   | `test_runner_failed` | `capability_unavailable` | The runner raised an error, or its counts don't add up |
   | `playtest_ended` | `capability_unavailable`, retriable | The playtest ended while the tests ran, for example because a person pressed Stop |
   | `tests_timed_out` | `timeout`, retriable | The tests ran past the time left |

6. **The `test_run` tool.** One more MCP tool, holding `studio.run_tests` alone (0008 rule 13, §13.3's `test` family): not read-only, **not destructive**, not idempotent, closed-world. `studio.*` operations otherwise join `scene_read` or `scene_change` by their side effects; this one is named in `mcp_family`, because calling it read-only or destructive would be untrue. Clients act on these hints: Codex asks a person before `scene_change` and `script_change`, and starts `test_run`'s short playtest without asking, in a fixture copy only (rule 3). A person who wants to be asked sets that tool to prompt in the client.

7. **Exit code 9:** the tests ran and at least one failed, or none ran (0008 rule 6 lets new codes follow 8). A dry run exits 0. A command that runs tests and exits 0 when they fail would mislead every script and every agent that reads exit codes.

### Fitting more than one client

8. **The daemon knows which agent is connected.** `betterstudio mcp` puts the MCP client's own `clientInfo` name and version in its `hello` (0006 rule 4's `client`), instead of `betterstudio-cli` for every agent. They come from `initialize`, or from each request for a client on MCP 2026-07-28, which has no `initialize`. The name is what the client says it is, for people to read, and grants nothing: control characters are dropped, it is cut to 64 characters, and an empty one becomes `betterstudio-mcp`. `daemon.status` gains `clients`: the name, version and access of each open session, which `betterstudio daemon status` prints.

9. **Nothing an agent needs may live in only one place.** Clients drop different halves of the same answer. Facts below were read on 2026-12-20: Codex's source on its `main` branch, through Context7; Claude Code's from its documentation ([variables][claude-env], [servers][claude-mcp]):

   | What | Codex | Claude Code | GitHub Copilot CLI 1.0.112 | What BetterStudio does |
   |---|---|---|---|---|
   | A result the model sees | `structuredContent` only, when there is any ([`models.rs`]) | `structuredContent` for a success, the text only for an error (seen with 2.1.334) | not checked | Both halves carry each error's code and message, and a conflict's report (0008 rule 14, unchanged) |
   | The server's instructions | used; "keep the first 512 characters self-contained" ([docs][codex-mcp]) | used | left out unless `--allow-all-mcp-server-instructions` (`copilot --help`) | The rules an agent must follow come first, in 512 characters, and the tool descriptions repeat them |
   | How much of a text | that first part is promised; more isn't said | 4,096 characters of the instructions and of each description (2,048 before 2.1.296), the rest cut without a word ([docs][claude-mcp]) | not checked | Each description opens with what matters most, and a test holds every one, and the instructions, to 4,096 |
   | Changing tools, with no person to ask | refused unless allowed in the config: a tool that is destructive or open-world needs approval, and `codex exec` can't ask ([`mcp_tool_call.rs`]) | refused unless allowed (`--allowedTools`) | refused unless allowed (`copilot --help`) | Honest hints (rule 6); setup says exactly what to allow |
   | Time to start | 10 s for `initialize`, 10 s for the first tool list ([`rmcp_client.rs`]); an optional server not ready in 1 s misses the first turn ([docs][codex-mcp]) | 30 s ([docs][claude-env]) | not checked | Rule 10; setup marks the server required |
   | Time for one call | 60 s by default ([docs][codex-mcp]) | about 28 hours ([docs][claude-env]) | set with `--timeout` | Setup raises it to 150 s, past the longest answer (0010 rules 16 and 19) |
   | Environment passed to the server | a short fixed list ([`utils.rs`]) | everything ([docs][claude-env]) | `PATH` and "a small set of platform-specific" ones ([docs][copilot-mcp]) | Besides the system's own (`PATH`, `SYSTEMROOT`), it needs `LOCALAPPDATA` on Windows and `TMPDIR` on macOS. Codex passes both, and `agent_loop.rs` runs with Codex's list alone |
   | Folder the server starts in | the folder Codex works in ([`stdio_server_launcher.rs`]) | the project folder | not checked | Setup passes `--project` and keeps the entry in the game's own config |

   **A client that doesn't pass `TMPDIR` on macOS gets a daemon of its own.** The daemon's address there is under `TMPDIR` (0006 rule 2), so without it `betterstudio mcp` would start a second daemon in `/tmp`, and `daemon status` in a terminal wouldn't show that agent. Setup passes `TMPDIR` by hand for Copilot CLI and unknown clients. Asking macOS itself for the folder would close this for good; it needs a Mac to prove, so it is left to a change of its own.

   **Only the person picks a Studio** (0008 rule 8). When the remembered Studio is gone, the hint to run `betterstudio connect` was in the text half only, so Codex's model would see just "run studio.probe for the open Studios" and could pick one itself. The rule is now in the instructions' first 512 characters and in `scene_read`'s description.

10. **`initialize` is answered at once.** `betterstudio mcp` used to open its daemon session first, starting the daemon if needed, which can take 10 seconds when the daemon can't start: exactly when Codex gives up and shows its own timeout instead of BetterStudio's reason. Now it answers `initialize`, then opens the session in the background, knowing the client's name (rule 8). The tool list waits for that session for at most **8 seconds**, then fails with the reason; the start itself goes on, so a slow daemon is there for the next call. A client that gives up and closes stdin isn't kept waiting for it. Calls behave as before.

11. **Registration follows each client's own documentation** (§13.2) and is written down in [`docs/setup.md`](../setup.md): Claude Code (1.5), Codex and Copilot CLI. BetterStudio never edits a client's configuration itself (7.1 may, with permission). Codex keeps one configuration for every folder by default, so setup puts BetterStudio's entry in the game's own `.codex/config.toml`: an entry naming one game in the shared file would let an agent working anywhere change that game's Studio.

12. **Any other terminal agent uses the CLI.** `docs/setup.md` has a block to paste into a game's `AGENTS.md`: the commands of the loop, and what each exit code asks the agent to do. The loop runs through the CLI alone in CI (rule 1). An agent that runs its shell commands in a sandbox may not reach the daemon from there; its MCP server isn't sandboxed, so MCP comes first where a client has it.

13. **What 1.9 leaves to others.** Scenarios, readiness signals, player input and captures (4.1 to 4.3); tests in real games, and approval for them (4.1); saving test runs as evidence, and marking them stale (1.8, 4.4); ordering several agents' edits (1.10); setting clients up from an installer (7.1); skills for clients that support them (phase 2). Studio's changed tool contract (0.751.0.7511598 requires `datamodel_type` for `inspect_instance` and `script_read`, PR 20) is 1.3's: until it is re-recorded, `studio.read`, `studio.set_properties` and script readback are off on that Studio, and so is this record's live check.

### Calls for Rik and Tay

- **A playtest operation in Phase 1** (rules 2 to 5), which amends 0007 rule 13. The spec's gate asks for a test, and nothing else in Phase 1 provides one. The alternatives are under Options.
- **Fixture copies only** (rule 3).
- **Exit code 9** (rule 7).
- **The session opens after `initialize`** (rule 10), which amends 0008 rule 12.
- **Which agent counts as the second** (rule 1): Codex, or another in its place.

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| Confirm Codex or another agent runs the same loop through the CLI or MCP | roadmap 1.9 | Rules 1, 11, 12 |
| Two agent clients complete a read, edit, test loop on a fixture | §27 row 001, Phase 1's gate | Rules 1 to 5 |
| Tests run in fixtures, never with live player data | §24, 0001 R28 | Rules 3, 13 |
| PASS, FAIL and NOT RUN kept apart | §24 | Rules 5, 7 |
| A `test` family whose description gives cost, side effects and editor need | §13.3 | Rule 6 |
| Register each client through its documented configuration | §13.2 | Rule 11 |
| `AGENTS.md` and a CLI with machine-readable results for other agents | §13.2 | Rule 12 |
| Don't assume one mechanism works for all clients | §13.2 | Rules 9, 10 |
| Never assume the focused Studio is the target | §13.1 | Rule 9 |
| A session per agent | §23 | Rule 8 |
| The resend rule for a second client | 0010 rule 24 | Unchanged: 0010 rule 19 holds for every client |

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
- **How the daemon learns the agent's name**
  - **A. From MCP itself. Chosen** (rule 8). Every MCP client names itself.
  - **B. A flag on `betterstudio mcp`.** One more thing to set up, and to get wrong.
- **Where Codex's entry goes**
  - **A. The game's own `.codex/config.toml`. Chosen** (rule 11).
  - **B. `codex mcp add`, which writes the shared `~/.codex/config.toml`.** One command, but the entry then applies in every folder. Setup mentions it with that warning.

## Consequences

- **Easier:** an agent can check its own work; Phase 1's gate can be met; a person can see which agents are connected; a client that starts BetterStudio while the daemon is broken gets the reason; adding a third client is a setup section and a row in rule 9.
- **Harder:**
  - A playtest takes over the person's Studio for a few seconds, and a daemon killed in the middle leaves it running.
  - Rule 9's table describes other people's programs and will go out of date. Setup sections carry the date they were read.
  - The fixture's unit-test layout is now part of an operation: moving `ServerStorage.UnitTest.RunUnitTest` needs a new template version.
  - `clients` in `daemon.status` is what each client calls itself. It must never be used to allow anything.

### What would make us revisit

Write a superseding record if any of these happen:

- 4.1 lands: it decides whether `studio.run_tests` becomes a scenario, or goes.
- Tests are wanted outside fixture places.
- A client that matters shows its model neither the structured content nor the text, or stops naming itself.
- Studio's `start_stop_play` starts saying whether it started anything, which would close rule 4's gap.

## Amendments to apply on acceptance

Applied in place by a person, or at their request, with the original text kept, as 0010 and 0011 did:

- **0007 rule 5**, the feature table: a row `studio.run_tests` | `list_roblox_studios`, `execute_luau`, `start_stop_play`.
- **0007 rule 12**, the operations table: rule 2's row.
- **0007 rule 13:** "playtest, console and capture operations (3.5, 4.1–4.3; …)" gains "except `studio.run_tests`, for fixture copies only (0013 rule 2)".
- **0008 rule 6**, the exit-code table: `9` | The tests ran and at least one failed, or none ran | `studio.run_tests` with `outcome` `fail` or `not_run`.
- **0008 rule 12:** the session opens after `initialize` is answered, named for the client; the tool list waits for it at most 8 s.
- **0008 rule 13**, the tool table: `test_run` | `studio.run_tests` | `readOnlyHint: false`, `destructiveHint: false`, `idempotentHint: false`. And "`studio.*` joins `scene_read` or `scene_change` by its side effects" gains "except `studio.run_tests`".
- **0008 rule 14**, the fields that may differ between the CLI and MCP: `clients` in `daemon.status`.
- **0010 rule 16**, the deadlines: `studio.run_tests` | 50 | The last 12 s are kept for stopping the playtest.
- **0010 rule 19**, the read attached after a restarted daemon: `studio.probe` for `studio.run_tests`, since what matters then is whether a playtest is still running.

[claude-env]: https://code.claude.com/docs/en/env-vars
[claude-mcp]: https://code.claude.com/docs/en/mcp#tool-search-for-mcp-server-authors
[codex-mcp]: https://learn.chatgpt.com/docs/extend/mcp.md?surface=cli
[copilot-mcp]: https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers
[`models.rs`]: https://github.com/openai/codex/blob/main/codex-rs/protocol/src/models.rs
[`mcp_tool_call.rs`]: https://github.com/openai/codex/blob/main/codex-rs/core/src/mcp_tool_call.rs
[`rmcp_client.rs`]: https://github.com/openai/codex/blob/main/codex-rs/codex-mcp/src/rmcp_client.rs
[`utils.rs`]: https://github.com/openai/codex/blob/main/codex-rs/rmcp-client/src/utils.rs
[`stdio_server_launcher.rs`]: https://github.com/openai/codex/blob/main/codex-rs/rmcp-client/src/stdio_server_launcher.rs
