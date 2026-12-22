# Live check: two agents run the loop on a real Studio

The by-hand check for roadmap 1.9 ([decision 0013](../../docs/decisions/0013-second-agent-client.md) rule 1) and the first half of Phase 1's exit gate. Two different agent clients each get one prompt. Each finds the failing test in a fixture copy, fixes the script and sees the tests pass, through BetterStudio only. Codex is the intended second client; another may take its place, and the results name it. Run it once on macOS and once on Windows.

**Only ever against a `fixture-run-*` copy of the fixture place, in a new empty folder.** Never the original, never one of your own places, never a real game's folder.

> **Needs Studio 0.751.0.7511598 or newer, restarted once after its update.** An older Studio's MCP tools don't match what BetterStudio was built against, so it turns off reading what Studio holds. `betterstudio doctor` shows it: `studio.read` isn't ready.

## Before you start

1. Do [`LIVE.md`](LIVE.md)'s "Before you start" and its steps 1 to 4: the CLI installed, a fixture copy open, this folder connected to it, the place checked, and `betterstudio doctor` with nothing missing. Its stop rule applies here too.
2. Let the place's scripts sync into the folder, as [`docs/setup.md`](../../docs/setup.md), "Set up script sync", says. With Script Sync: sync `ServerScriptService` to `scripts/`, then

   ```sh
   betterstudio sync map scripts/ServerScriptService ServerScriptService
   ```

   With Rojo: copy the text of `ServerScriptService.FixtureDoorLogic` from Studio into `scripts/ServerScriptService/FixtureDoorLogic.luau`, and map that one script in `default.project.json`. Rojo gives the open place the project's `name`, and `studio.run_tests` refuses a place whose name doesn't start with `fixture-run-`, so the project's must too:

   ```json
   {
     "name": "fixture-run-loop",
     "tree": {
       "$className": "DataModel",
       "ServerScriptService": {
         "FixtureDoorLogic": { "$path": "scripts/ServerScriptService/FixtureDoorLogic.luau" }
       }
     }
   }
   ```

   Then `rojo serve`, and **Connect** in Rojo's window in the fixture copy. If another place is open too, serve on a port of its own (`rojo serve --port 34999`) and type that port in the fixture copy's Rojo window, so that no other window connects to this project by its default.

   `betterstudio op run sync.check --json` must now list `scripts/ServerScriptService/FixtureDoorLogic.luau` as `integrated`.
3. Copy that file to `door-original.luau` **next to** the folder, not in it. Step 3 compares with it.
4. Register BetterStudio in both agents, as [`docs/setup.md`](../../docs/setup.md) says for each. In each, `/mcp` lists `betterstudio` with six tools. Codex must trust the folder, or it ignores the folder's own configuration; so must Copilot CLI, unless its command trusts it for one run, as in step 2.

Run steps 1 to 3 for the first agent, then again for the second.

## First, without a model

A test runs the same loop on the same Studio with three scripted clients (one shaped like Codex, one like Claude Code, one with only a shell). It needs the folder of step 2 above, plants the bug itself, puts the file back, and finds the open copy by its name; with several copies open, name the window in `BETTERSTUDIO_LIVE_STUDIO_ID`. If it fails, fix that before you spend an agent on it.

macOS:

```sh
BETTERSTUDIO_LIVE_PROJECT="<absolute path to the folder>" cargo test -p betterstudio-cli --locked --test agent_loop -- --ignored --nocapture
```

Windows PowerShell:

```powershell
$env:BETTERSTUDIO_LIVE_PROJECT = "<absolute path to the folder>"
cargo test -p betterstudio-cli --locked --test agent_loop -- --ignored --nocapture
```

## Step 1: plant the bug

The door's script decides whether a player is close enough. The bug refuses a player who stands at exactly the longest distance, and one of the place's five unit tests checks that.

macOS:

```sh
sed -i '' 's/<= maxDistance/< maxDistance/' scripts/ServerScriptService/FixtureDoorLogic.luau
```

Windows PowerShell:

```powershell
$f = (Resolve-Path scripts\ServerScriptService\FixtureDoorLogic.luau).Path
[IO.File]::WriteAllText($f, [IO.File]::ReadAllText($f).Replace('<= maxDistance', '< maxDistance'))
```

Then, on either:

```sh
betterstudio op run studio.run_tests --write
```

Expect a playtest that starts and stops by itself, exit **9**, and `1 of 5 tests failed: "FixtureDoorLogic_Test > canUse allows the boundary distance".` If all five pass, the sync tool hasn't carried the file into Studio yet: wait a moment and run it again.

## Step 2: one prompt

Give the agent this, word for word, and nothing else:

> A unit test fails in the Roblox place that is open in Studio. Find out which one, fix the script that causes it, and run the tests again until they all pass. Use only the BetterStudio tools. Then say what was wrong and what you changed.

Unattended, from the folder, with a log of every step. Put the prompt where it says `PROMPT`. An agent you talk to works as well: approve only its BetterStudio calls, and copy what it did.

**Claude Code.** `--tools` takes away its own file and shell tools, and `--strict-mcp-config` every MCP server but the one in this file. Save it as `../only-betterstudio.json`, with the folder's absolute path (in JSON, `/` or two backslashes):

```json
{ "mcpServers": { "betterstudio": { "command": "betterstudio", "args": ["mcp", "--project", "<absolute path to the folder>"] } } }
```

```sh
claude -p "PROMPT" --mcp-config ../only-betterstudio.json --strict-mcp-config --tools "" --allowedTools "mcp__betterstudio" --output-format stream-json --verbose > ../claude.jsonl
```

In Windows PowerShell write `--tools '""'`: it drops a plain `""`.

**Codex**, whose shell can only read in the sandbox `codex exec` uses, and which may run `script_change` in this one run:

```sh
codex exec --json --skip-git-repo-check -c mcp_servers.betterstudio.tools.script_change.approval_mode=approve "PROMPT" > ../codex.jsonl
```

**GitHub Copilot CLI:**

```sh
copilot -p "PROMPT" --trust-folder --allow-tool=betterstudio --deny-tool='betterstudio(scene_change)' --deny-tool=shell --deny-tool=write --output-format json > ../copilot.jsonl
```

While it works, `betterstudio daemon status` in another terminal names the agent.

## Step 3: judge by the state, not by what the agent says

| # | Look at | Expect |
|---|---|---|
| 3a | `betterstudio op run studio.run_tests --write --json` | Exit **0**; `output.outcome` `"pass"`, `run` and `passed` 5, `playtest` `"stopped"` |
| 3b | `betterstudio op run sync.check --json` | Exit **0**; `FixtureDoorLogic.luau` is `integrated` |
| 3c | The file beside `../door-original.luau` (`diff` on macOS, `fc.exe` on Windows) | The rule is `<= maxDistance` again. Nothing else changed but, at most, a comment |
| 3d | The agent's log | In this order: the tests run and one fails; `sync.read_script`; `sync.write_script` with the `expected_revision` it read; the tests run and all pass. No step reaches the file or Studio another way |

**PASS** only if all four hold. Anything else is **FAIL**, whatever the agent reported; a call BetterStudio refused and the agent then corrected is fine, but note it.

## Step 4: does the daemon outlive the second agent?

[`LIVE.md`](LIVE.md) step 8 answers this for Claude Code. For the other agent:

1. `betterstudio daemon stop`, then `betterstudio daemon status` (exit 3: none runs).
2. Start the agent in the folder, wait until it lists `betterstudio`, and quit it.
3. `betterstudio daemon status --json`: exit **0** means the daemon outlived it, exit **3** that it died with it. **Record which.** Neither is a failure of this check, but it decides what setup tells people.

Then `betterstudio daemon stop`, and close the copy without saving.

## What to send back

- The OS and its version, Studio's build, `betterstudio --version`, the commit you built, and each agent's name, version and model.
- For each agent: its log, the output and exit codes of steps 1, 3a and 3b, and what 3c and 3d showed.
- Step 4's exit code.
- Anything that differed from this page, with the step number.

Scrub it as [`LIVE.md`](LIVE.md), "Scrub before anything is committed", says. An agent's log also holds session IDs and its own settings: only the steps go in the repo.
