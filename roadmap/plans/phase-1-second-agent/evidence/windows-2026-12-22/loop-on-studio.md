# The whole loop on a real Studio, 2026-12-22

Windows 10, Roblox Studio 0.751.0.7511598, Rojo 7.7.1, Claude Code 2.1.334, a `fixture-run-*` copy of `fixture-place/1`. BetterStudio built from commit 3468235, talking to Studio as it ships. Rojo carried the door script from a throwaway project into the place. Each run starts with the bug of [`LIVE-LOOP.md`](../../../../../sdk/cli/LIVE-LOOP.md) step 1 (`<` for `<=`) and that page's prompt, word for word.

The loop also passed as `main` shipped it (478e9ed), before this pull request's fixes: three scripted clients, Claude Code with Sonnet and with Haiku, and an agent with only a terminal.

## Three scripted clients (`live_three_clients_each_fix_the_door`): PASS

```text
running 1 test
test live_three_clients_each_fix_the_door ... the client shaped like Codex fixed the door: the file is the fixture's own again, and so is Studio's
the client shaped like Claude Code fixed the door: the file is the fixture's own again, and so is Studio's
the shell fixed the door: the file is the fixture's own again, and so is Studio's
ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 28.05s
```

## Claude Code, with BetterStudio's MCP server as its only tools: PASS

Afterwards, by BetterStudio's own state, not the agent's word: the tests pass 5 of 5 (exit 0), the script is `integrated`, the playtest was stopped, and the daemon still ran. In all three the file is the fixture's own again, byte for byte.

### claude-sonnet-5-5 (6 turns, 20 s)

| Tool | Arguments | What came back |
|---|---|---|
| `test_run` | `{"operation": "studio.run_tests"}` | fail: 4 of 5 passed; playtest stopped |
| `project` | `{"operation": "sync.check"}` | succeeded |
| `project` | `{"operation": "sync.read_script", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau"}}` | the script's text and its revision; Studio's copy is equal |
| `script_change` | `{"operation": "sync.write_script", "expected_revision": "file:sha256:b3893b40…", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau", "expected_studio_revision": "studio:sha256:f92a4098…", "content": "<851 characters>"}}` | succeeded, state integrated |
| `test_run` | `{"operation": "studio.run_tests"}` | pass: 5 of 5 passed; playtest stopped |

### claude-haiku-5-5 (7 turns, 19 s)

| Tool | Arguments | What came back |
|---|---|---|
| `test_run` | `{"operation": "studio.run_tests"}` | fail: 4 of 5 passed; playtest stopped |
| `project` | `{"operation": "project.info"}` | succeeded |
| `project` | `{"operation": "sync.status"}` | succeeded |
| `project` | `{"operation": "sync.read_script", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau"}}` | the script's text and its revision; Studio's copy is equal |
| `script_change` | `{"operation": "sync.write_script", "expected_revision": "file:sha256:b3893b40…", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau", "content": "<851 characters>"}}` | succeeded, state integrated |
| `test_run` | `{"operation": "studio.run_tests"}` | pass: 5 of 5 passed; playtest stopped |

### claude-opus-5-6 (6 turns, 26 s)

| Tool | Arguments | What came back |
|---|---|---|
| `test_run` | `{"operation": "studio.run_tests"}` | fail: 4 of 5 passed; playtest stopped |
| `project` | `{"operation": "sync.check"}` | succeeded |
| `project` | `{"operation": "sync.read_script", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau"}}` | the script's text and its revision; Studio's copy is equal |
| `script_change` | `{"operation": "sync.write_script", "expected_revision": "file:sha256:b3893b40…", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau", "content": "<851 characters>"}}` | succeeded, state integrated |
| `test_run` | `{"operation": "studio.run_tests"}` | pass: 5 of 5 passed; playtest stopped |

## An agent with only a terminal: PASS

Claude Code (claude-sonnet-5-5) with no MCP server, the setup page's text in the project's `AGENTS.md`, and a terminal that ran only `betterstudio`. **It is the same agent program, so it doesn't count as the second one the gate asks for.** Afterwards, by BetterStudio's own state, not the agent's word: the tests pass 5 of 5 (exit 0), the script is `integrated`, the playtest was stopped, and the daemon still ran.

| Command | Exit code |
|---|---|
| `betterstudio op run studio.run_tests --write --json` | 9 |
| `betterstudio op run sync.read_script --json --input @in.json` | 0 |
| `betterstudio op run sync.write_script --write --json --expected-revision file:sha256:b3893b40… --input @w.json` | 0 |
| `betterstudio op run studio.run_tests --write --json` | 0 |

On `main` this agent first sent Studio's path (`ServerScriptService.FixtureDoorLogic`) as `path` and got exit 2: the setup page never said which path. It does now.

## A Rojo project with an ordinary name

Rojo gives the open place its project's name, and `studio.run_tests` runs only in a place named `fixture-run-*`. The refusal used to say that the open file has to be named so, which it was. Now:

```text
its own name | game.Name: fixture-run-live.rbxlx | exit 0 succeeded pass
an ordinary name | game.Name: my-loop | exit 5 failed None
   permission_denied {"place_name": "my-loop", "reason": "not_a_fixture"}
   This is a copy of the fixture place, but the open place's own name no longer starts with fixture-run-, so BetterStudio doesn't run its tests. Rojo renames the open place to its project's name: make "name" in default.project.json start with fixture-run-, let Rojo sync it, and run the tests again.
its own name again | game.Name: fixture-run-live.rbxlx | exit 0 succeeded pass
```

## A run that is cut off

- **The client is killed** in the playtest: the daemon stops the playtest, and the next run passes.
- **Studio's MCP server is killed** in the playtest: the run answers `not_connected` (exit 7), the playtest is stopped, and the next run passes.
- **The daemon is killed** (on `main`, 478e9ed): the client gets exit 4 and hears that the playtest may still be running. The next daemon refuses to run tests with `playtest_running`, and after Stop in Studio they pass. That is [decision 0013](../../../../../docs/decisions/0013-second-agent-client.md) rule 4.
- **A person's playtest** is running: `studio.run_tests` is refused with `playtest_running` (exit 7) and the playtest goes on. Reads, an edit and `sync.check` work on the place itself meanwhile.
