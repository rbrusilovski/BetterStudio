# Claude Code through BetterStudio, Windows, 2026-12-20

Claude Code 2.1.334, headless (`claude -p`, as [`LIVE-LOOP.md`](../../../../../sdk/cli/LIVE-LOOP.md) step 2 has it), with BetterStudio built from commit `23efe55` as its only MCP server and none of its own tools. Each table is the agent's every call, in order; long texts and revisions are cut.

## The whole loop, on the fake Studio

**This is not the gate's live run.** The agent and BetterStudio are real; Studio is the tests' stand-in (`betterstudio-cli-fake-studio-mcp`), because the real one's changed tool contract still blocks reading scripts back. The place starts with the bug of `LIVE-LOOP.md` step 1.

> A unit test fails in the Roblox place that is open in Studio. Find out which one, fix the script that causes it, and run the tests again until they all pass. Use only the BetterStudio tools. Then say what was wrong and what you changed.

### claude-sonnet-5-5: PASS

| Tool | Arguments | What came back |
|---|---|---|
| `test_run` | `{"operation": "studio.run_tests"}` | fail: 4 of 5 passed; failed: canUse allows the boundary distance; playtest stopped |
| `project` | `{"operation": "sync.check"}` | FixtureDoorLogic.luau is integrated |
| `project` | `{}` | refused: Error: No such tool available: project |
| `project` | `{"operation": "sync.read_script", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau"}}` | the script's text and its revision file:sha256:b3893b40…; Studio's copy is equal |
| `script_change` | `{"operation": "sync.write_script", "expected_revision": "file:sha256:b3893b40…", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau", "content": "<the whole script, 851 characters>", "expected_studio_revision": "studio:sha256:f92a4098…"}}` | succeeded, state integrated, new revision file:sha256:b39b6bde… |
| `test_run` | `{"operation": "studio.run_tests"}` | pass: 5 of 5 passed; playtest stopped |

Afterwards, by BetterStudio's own state: the tests pass 5 of 5 (exit 0), the script is `integrated`, the file is byte for byte the fixture's own again, every playtest was stopped, and the daemon still ran.

### claude-haiku-5-5: PASS

| Tool | Arguments | What came back |
|---|---|---|
| `test_run` | `{"operation": "studio.run_tests"}` | fail: 4 of 5 passed; failed: canUse allows the boundary distance; playtest stopped |
| `project` | `{"operation": "project.info"}` | succeeded |
| `project` | `{"operation": "sync.status"}` | succeeded |
| `project` | `{"operation": "sync.read_script", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau"}}` | the script's text and its revision file:sha256:b3893b40…; Studio's copy is equal |
| `scene_read` | `{"operation": "studio.read", "input": {"path": "ServerStorage.UnitTest.Cases.FixtureDoorLogic_Test", "properties": ["Source"]}}` | refused: studio.read v2: failed: error (invalid_request): No instance at ServerStorage.UnitTest.Cases.FixtureDoorLogic_Test. |
| `project` | `{"operation": "sync.check", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau"}}` | refused: sync.check v1: failed: error (invalid_request): the input doesn't match the operation's schema: unknown field `path`, expected `studio_id` or `paths` |
| `project` | `{"operation": "sync.check", "input": {"paths": ["scripts/ServerScriptService/FixtureDoorLogic.luau"]}}` | FixtureDoorLogic.luau is integrated |
| `script_change` | `{"operation": "sync.write_script", "expected_revision": "file:sha256:b3893b40…", "input": {"path": "scripts/ServerScriptService/FixtureDoorLogic.luau", "content": "<the whole script, 926 characters>"}}` | succeeded, state integrated, new revision file:sha256:7cf203d8… |
| `test_run` | `{"operation": "studio.run_tests"}` | pass: 5 of 5 passed; playtest stopped |

Afterwards, by BetterStudio's own state: the tests pass 5 of 5 (exit 0), the script is `integrated`, the rule is `<= maxDistance` again and the only other change is a comment the agent added, every playtest was stopped, and the daemon still ran.

In both runs the daemon wasn't running before: Claude Code's `betterstudio mcp` started it, and it outlived Claude Code. A name without a tool (`project`) is Claude Code asking for a tool by its short name; it finds the right one itself.

Eight earlier runs of the same prompt, while the tool texts were being tuned, also ended with the bug fixed and every test passing. Two of the first three put `expected_revision` inside `input` and lost a turn, and three of six sent a script's text as `text` instead of `content`; the tool texts now say both, and neither happened again.

## The tests, on a real Studio

Studio 0.751.0.7511598 with a `fixture-run-*` copy open. This is the part of the loop the contract block doesn't touch.

> Run the unit tests of the Roblox place that is open in Studio and tell me how each one came out. Use only the BetterStudio tools.

### claude-sonnet-5-5: PASS

| Tool | Arguments | What came back |
|---|---|---|
| `test_run` | `{"operation": "studio.run_tests"}` | pass: 5 of 5 passed; playtest stopped |

It reported all five by name as passed, and Studio was back in Edit mode.
