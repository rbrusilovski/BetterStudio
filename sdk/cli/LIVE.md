# Live check: the CLI and Claude Code on a real Studio

The by-hand check for roadmap 1.4 and 1.5 (plan stage 6): the `betterstudio` CLI, and Claude Code through `betterstudio mcp`, probe, read and change a **fixture copy** in a real Roblox Studio. Run it once on macOS and once on Windows. Every step gives the exact command, the exit code and the JSON fields to expect, and what to copy back.

**Only ever against a `fixture-run-*` copy of the fixture place, in a new empty folder.** Never the original `fixtures/roblox/fixture-place.rbxlx`, never one of your own places, never a real game's folder. Step 3 checks the place; if it fails, stop there.

> **Needs Studio 0.751.0.7511598 or newer, restarted once after its update.** An older Studio's MCP tools don't match what BetterStudio was built against, so it turns off reading what Studio holds. `betterstudio doctor` shows it: `studio.read` isn't ready.

## Before you start

1. **Install the CLI** from this branch, at the repo root:

   ```sh
   cargo install --path sdk/cli --locked
   ```

   Or build it with `cargo build -p betterstudio-cli --locked` and use `<repo>/target/debug/betterstudio` (`<repo>\target\debug\betterstudio.exe` on Windows) wherever this page says `betterstudio`. Check with `betterstudio --version`.

2. **No daemon running.** If you've run `betterstudio` before, run `betterstudio daemon stop` (exit 0, or 3 if none was running).

3. **Open a fixture copy in Studio, with Studio's MCP server on.** Follow "Open a copy, never the original" in [`fixtures/roblox/README.md`](../../fixtures/roblox/README.md): copy the place outside the repo as `fixture-run-a.rbxlx` and open the **copy** (File > Open from File). Turn Studio's MCP server on as you did for 1.3. Close every other place, so the copy is the only Studio listed.

4. **A throwaway project folder**: a new, empty folder outside the repo and outside any game, for example:

   ```sh
   mkdir -p /tmp/bs-live && cd /tmp/bs-live          # macOS
   ```

   ```powershell
   $live = Join-Path (Get-Item $env:TEMP).FullName "bs-live"; New-Item -ItemType Directory -Force $live | Out-Null; Set-Location $live   # Windows
   ```

   On Windows, `(Get-Item $env:TEMP).FullName` turns an 8.3 short path such as `C:\Users\ABCDEF~1\…` (a user name with a space) into the full one: in Windows PowerShell 5.1, `Set-Location` on the short form fails and the steps would then run in the wrong folder. Check with `Get-Location` that you are in `bs-live`.

   Run every step below **in that folder**.

5. **Input files.** `--input "@<file>"` reads an operation's input from a file, which avoids shell quoting differences. Keep the quotes around `"@<file>"`: PowerShell reads a bare `@` as its own operator. Create these two in the throwaway folder (step 3 makes a third):

   macOS:

   ```sh
   echo '{"path":"Workspace.FixtureLab.RoundTrip"}' > read.json
   echo '{"path":"Workspace.FixtureLab.RoundTrip","properties":{"Transparency":0.5}}' > set.json
   ```

   Windows PowerShell (`-Encoding ascii`, so the file has no byte-order mark):

   ```powershell
   Set-Content -Encoding ascii read.json '{"path":"Workspace.FixtureLab.RoundTrip"}'
   Set-Content -Encoding ascii set.json '{"path":"Workspace.FixtureLab.RoundTrip","properties":{"Transparency":0.5}}'
   ```

   To see each exit code: `echo $?` on macOS, `echo $LASTEXITCODE` in PowerShell, right after the command.

## Steps

| # | Command | Exit | Expect |
|---|---|---|---|
| 1 | `betterstudio doctor --json` | **8** | `checks` has `daemon` `not_ready` ("the daemon isn't running") and `project` `failed` ("isn't a BetterStudio project yet"). Nothing started: `betterstudio daemon status` afterwards still exits 3. |
| 2 | `betterstudio connect --init` | **0** | It initialises the folder (writes only `.betterstudio/`), starts the daemon, lists the open Studios as a numbered list and asks which one: choose the fixture copy (`fixture-run-a`). It prints the chosen Studio's ready / unavailable / needs-approval list, and says the probe added one undo waypoint. `.betterstudio/studio.json` now exists. |
| 3 | **Fixture check**, below | **0** | `output.studio.value.fixture_version` is `"fixture-place/1"` and `output.studio.value.place_name` starts with `fixture-run-`. **If either is anything else, stop here** and send what you have. |
| 4 | `betterstudio doctor --json` | **0** | Every entry in `checks` is `ok`, including `studio_choice` ("the remembered Studio … is open") and `operations` ("every operation is ready"); `operations_outside_mcp` lists `daemon.shutdown`. |
| 5a | `betterstudio op run studio.read --input "@read.json" --json` | **0** | `status` `"succeeded"`, `output.path` `"Workspace.FixtureLab.RoundTrip"`, `output.class_name` `"Part"`, `output.properties.Transparency` `0`, and an `output.revision`. Note the revision. |
| 5b | `betterstudio op run studio.set_properties --write --input "@set.json" --json` | **0** | `status` `"succeeded"`, `acknowledgement` `"readback"`, one change with `state` `"verified"`, `output.properties[0].readback` `0.5`, and `revision_after` differs from 5a's revision. In Studio, RoundTrip is now half see-through. |
| 5c | `betterstudio sync status --json` | **0** | `output.instances` holds `Workspace.FixtureLab.RoundTrip` with `revision` equal to 5b's `revision_after`; `output.scripts.state` `"not_available"`. |
| 6 | `betterstudio op run studio.set_properties --input "@set.json" --json` (no `--write`) | **5** | `status` `"failed"`, `errors[0].code` `"permission_denied"`. Nothing changes in Studio. |
| 7 | Claude Code, below | n/a | Claude Code lists the eleven BetterStudio tools, names `scene_change`, `script_change` and `skills_change` as the ones that change things (`test_run` starts a playtest and changes nothing in the place), calls `scene_read` and `scene_change`, and the change reads back. |
| 8 | Claude Code starts the daemon, below | **0** at 8d | With no daemon running, starting Claude Code makes `betterstudio mcp` start one; after Claude Code exits, `betterstudio daemon status --json` still exits 0 with `outcome` `"running"`: the daemon outlives Claude Code. Record the exit code whatever it is. |
| 9a | `betterstudio daemon stop --json` | **0** | `outcome` `"stopped"`. (If step 8d exited 3, this exits 3 with `outcome` `"not_running"`; note it and go on.) |
| 9b | `betterstudio daemon status --json` | **3** | `outcome` `"not_running"`. |

### Step 3: the fixture check

Write the chosen Studio's id, from `.betterstudio/studio.json`'s `studio_id`, into `probe.json`, then probe that Studio. The probe with a `studio_id` runs one `execute_luau` call in it, which adds one undo waypoint and changes nothing else.

macOS:

```sh
STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
betterstudio op run studio.probe --input "@probe.json" --json
```

Windows PowerShell:

```powershell
$id = (Get-Content .betterstudio\studio.json | ConvertFrom-Json).studio_id
Set-Content -Encoding ascii probe.json ('{"studio_id":"' + $id + '"}')
betterstudio op run studio.probe --input "@probe.json" --json
```

Expect exit 0, `status` `"succeeded"`, and in `output.studio.value`: `fixture_version` `"fixture-place/1"`, `place_name` starting with `fixture-run-`, `is_edit` `true`, and `build` (Studio's build: copy it back). `output.operations` lists `studio.probe`, `studio.read`, `studio.set_properties` and `studio.run_tests` as `ready`.

**Stop rule:** if `fixture_version` isn't `fixture-place/1`, or `place_name` doesn't start with `fixture-run-`, the Studio you chose isn't a fixture copy. Don't run steps 4–8. Run `betterstudio daemon stop` and send what you have.

### Step 7: Claude Code through `betterstudio mcp`

1. Still in the throwaway folder, register the server with the command from [`docs/setup.md`](../../docs/setup.md), "Register the MCP server in Claude Code", with that folder's absolute path:

   ```sh
   claude mcp add --transport stdio betterstudio -- betterstudio mcp --project <absolute path of the throwaway folder>
   ```

   It prints an `Added …` line. `claude mcp get betterstudio` should show it connected.

2. Start a **new** Claude Code session in the throwaway folder (`claude`). In it, `/mcp` should list `betterstudio` as connected, with eleven tools.

3. Give it these three prompts, one at a time, approving its BetterStudio tool calls when Claude Code asks:
   1. "List the BetterStudio tools and say which ones change things"
      Expect: `project`, `evidence`, `scene_read`, `scene_change`, `script_change`, `test_run`, `skills`, `skills_change`, `knowledge`, `tools` and `describe_operation`; it names `scene_change`, `script_change` and `skills_change` as the ones that change things (`test_run` plays the place for a moment and changes nothing in it; the others are read-only). Script sync itself is checked by [`adapters/filesystem/LIVE.md`](../../adapters/filesystem/LIVE.md), and `test_run` by [`LIVE-LOOP.md`](LIVE-LOOP.md).
   2. "Probe Studio and read Workspace.FixtureLab.RoundTrip"
      Expect: calls to `scene_read` with `studio.probe` and `studio.read`; `Transparency` reads `0.5` (from step 5b).
   3. "Set RoundTrip's Transparency to 0.25 and read it back"
      Expect: a call to `scene_change` with `studio.set_properties` (not any other route), a verified change, then a `scene_read` `studio.read` showing `0.25`. In Studio, RoundTrip is a little more opaque.

4. Exit Claude Code. Keep the registration: step 8 uses it.

Undo in Studio (Ctrl+Z / Cmd+Z) puts RoundTrip back if you want to keep using the copy. Never save the copy into the repo.

### Step 8: Claude Code starts the daemon, and the daemon outlives it

A daemon that `betterstudio mcp` started itself must keep running after Claude Code exits. It did on Windows on 2026-12-20 ([`docs/setup.md`](../../docs/setup.md)); this step checks it again, on either system. Nothing in this step changes Studio. Stay in the throwaway folder, with the fixture copy still the only Studio open.

| # | Do | Exit | Expect |
|---|---|---|---|
| 8a | `betterstudio daemon stop --json` | **0** | `outcome` `"stopped"`: the daemon from step 2 is gone (exit 3, `"not_running"`, also means none is running). |
| 8b | `betterstudio daemon status --json` | **3** | `outcome` `"not_running"`. If it exits 0, run 8a again. |
| 8c | Start a **new** Claude Code session in the throwaway folder (`claude`), wait for `/mcp` to list `betterstudio` as connected, then exit Claude Code (`/exit`). Give it no prompts. Wait about 5 seconds. | n/a | `betterstudio mcp` started the daemon when Claude Code started it (it is the only thing that could have: 8b found none). |
| 8d | `betterstudio daemon status --json` | **0** | `outcome` `"running"`: the daemon survived Claude Code exiting. **Record the exit code and stdout whatever they are**: exit 3 (`"not_running"`) means the daemon died with Claude Code, which is the Windows question this step answers. Either way, go on. |
| 8e | `claude mcp remove betterstudio` | 0 | It prints that it removed `betterstudio`. |

## What to send back

- The OS and its version, Studio's build (from step 3's `build`), `betterstudio --version`, `claude --version`, and the branch commit you built (`git rev-parse HEAD`).
- For each step 1–6, 8a, 8b, 8d and 9: the command's stdout (the JSON) and its exit code. For step 2, the text it printed. Say plainly whether step 8d exited 0 or 3: it is the answer to "does a daemon `betterstudio mcp` started survive Claude Code exiting?".
- For step 7: Claude Code's tool calls and replies for each of the three prompts (copied text or screenshots), and what `/mcp` showed.
- Anything that differed from this page, with the step number.

## Scrub before anything is committed

Studio ids, user names and home paths are replaced before the boss commits any of this under the plan's `evidence/` folder: a Studio id becomes `<studio-id-1>`, your user name `<user>`, and a home path `~` (macOS) or `%USERPROFILE%` (Windows). You can send the output as it is; the boss scrubs it, and nothing unscrubbed goes in the repo.
