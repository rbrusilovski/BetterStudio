# Live check: script sync on a real Studio, with Script Sync and Rojo

The by-hand check for roadmap 1.6 (plan stage 6): BetterStudio writes a script file, a sync tool **you** run carries it into a **fixture copy** in a real Roblox Studio, and BetterStudio reports how far the change got ([decision 0009](../../docs/decisions/0009-script-sync.md)). Part A uses Roblox Studio's Script Sync; part B uses Rojo. Every step gives the exact command, the exit code and the JSON fields to expect, and what to copy back. It is written for macOS (plan Phase 6.2).

**Only ever against a `fixture-run-*` copy of the fixture place, in a new empty folder.** Never the original `fixtures/roblox/fixture-place.rbxlx`, never one of your own places, never a real game's folder. Never save the copy, and never publish anything. Step 0 checks the place; if it fails, stop there.

BetterStudio never installs, starts or stops Script Sync or Rojo, never writes a script's text into Studio itself (no `execute_luau` for scripts), and never reports a script change as `verified`: the furthest it goes is `integrated`. If any result in this run says `verified` for a script, that is a bug: note the step.

> **Needs Studio 0.751.0.7511598 or newer, restarted once after its update.** An older Studio's MCP tools don't match what BetterStudio was built against, so it turns off reading what Studio holds. `betterstudio doctor` shows it: `studio.read` isn't ready.

## Before you start

1. **Install the CLI** from this branch, at the repo root: `cargo install --path sdk/cli --locked` (or build with `cargo build -p betterstudio-cli --locked` and use `<repo>/target/debug/betterstudio` wherever this page says `betterstudio`). Check with `betterstudio --version`.
2. **No daemon running**: `betterstudio daemon stop` (exit 0, or 3 if none was running).
3. **Open a fixture copy in Studio, with Studio's MCP server on.** Follow "Open a copy, never the original" in [`fixtures/roblox/README.md`](../../fixtures/roblox/README.md): copy the place outside the repo as `fixture-run-a.rbxlx` and open the **copy**. Close every other place, so the copy is the only Studio listed.
4. **A throwaway project folder** outside the repo and any game, with an empty `scripts/` folder in it, and a Git repository so Git states show (it stays empty; nothing is committed):

   ```sh
   mkdir -p /tmp/bs-live-sync/scripts && cd /tmp/bs-live-sync && git init -q
   ```

   Run every step of part A **in that folder**.
5. **A helper that keeps each step's output and exit code.** Paste this into the same terminal:

   ```sh
   run() { local name=$1; shift; "$@" > "$name.json"; local code=$?; echo "$name exit $code" | tee -a exits.txt; }
   F=scripts/ServerScriptService/FixtureDoorLogic.luau
   rev() { python3 -c "import json,sys;print([f for f in json.load(open(sys.argv[1]))['output']['files'] if f['path']==sys.argv[2]][0]['revision'])" "$1" "$2"; }
   edit() { python3 -c "import json,sys;p=sys.argv[1];c=open(p,newline='').read();c+='' if c=='' or c.endswith('\n') else '\n';print(json.dumps({'path':p,'content':c+sys.argv[2]+'\n'}))" "$1" "$2"; }
   ```

   `run s1 betterstudio …` saves stdout to `s1.json` and prints `s1 exit <code>`. `rev <file.json> <path>` prints a file's revision from a `sync.check` output; `edit <path> <line>` prints a `sync.write_script` input that appends `<line>` to the file on a line of its own, adding the missing newline first when the file doesn't end with one (Script Sync saves a script edited in Studio without a trailing newline).

   Two rules for every block on this page, because `run` writes `<name>.json`: an input file never has the same name as a `run` output (inputs are named `*-in.json`, `write*.json` or `probe.json`), or the shell empties the input before BetterStudio reads it. And the blocks carry no `# comments`, so they paste into zsh, macOS's default shell, as they are. Exit codes are [decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md)'s: 0 success, 2 bad request, 3 no daemon, 4 needs a readback (such as `partially_applied`), 5 refused, 6 conflict (`stale_revision`), 7 Studio unavailable.

## Re-running one step

Each step needs the setup before it, not the whole run. Rebuild and install the CLI first if the step is being re-run after a fix, and run `betterstudio daemon stop`, so the new daemon starts. For example, to re-run only **Q2** (the empty script):

1. Copy the fixture place again as `fixture-run-a.rbxlx` (the earlier copy was closed without saving, so it is safe to replace) and open it, the only place open.
2. In `/tmp/bs-live-sync`, paste the helpers from "Before you start" step 5.
3. `betterstudio connect` (the folder is already initialised, so no `--init`), choose `fixture-run-a`, then the fixture check of step 0. Stop if it fails.
4. `rm -f scripts/ServerScriptService/LiveEmpty.luau`: Q2 creates a new file, and a write without `--expected-revision` onto a file that exists is refused as `stale_revision`.
5. Turn Script Sync on as in A2. The folder isn't empty, so a "choose a version to keep" dialog appears: choose **Disk version** and note it.
6. Run Q2's block, then step 7's clean-up.

`run` overwrites the step's `.json` files and appends to `exits.txt`, so the re-run's lines come last there.

## Part A: Script Sync

### Setup

| # | Do | Exit | Expect |
|---|---|---|---|
| A1 | `betterstudio connect --init` | **0** | It initialises the folder (writes only `.betterstudio/`), starts the daemon and asks which Studio: choose the fixture copy (`fixture-run-a`). |
| 0 | **Fixture check**: the three commands below | **0** | `output.studio.value.fixture_version` is `"fixture-place/1"` and `output.studio.value.place_name` starts with `fixture-run-`. **If either is anything else, stop here**: run `betterstudio daemon stop` and send what you have. |
| A2 | In Studio's Explorer, right-click **ServerScriptService** > **Script Sync** > **Sync to…**, pick `/tmp/bs-live-sync/scripts` and press **Save to Folder** | n/a | With the folder empty, no Keep Studio / Keep Disk dialog (1.6 diagnostic, D6). If one appears anyway, choose **Keep Studio**, so the fixture's scripts come to disk, and note it. `ls scripts/ServerScriptService` lists `FixtureDoor.legacy.luau`, `FixtureDoorLogic.luau` and `UnitTestRunner.legacy.luau`: Script Sync makes a folder named after the synced instance inside the one you picked (D7). |
| A3 | `run a3 betterstudio sync map scripts/ServerScriptService ServerScriptService --yes --json` | **0** | `file` `".betterstudio/sync.json"`, `replaced` `false`, `warnings` `[]`, and `mapping` `{"tool":"script_sync","format_version":1,"folders":[{"dir":"scripts/ServerScriptService","studio_path":"ServerScriptService"}]}`. It starts nothing and writes only that file. |

The fixture check probes the chosen Studio; the probe runs one `execute_luau` call in it, which adds one undo waypoint and changes nothing else:

```sh
STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
run s0 betterstudio op run studio.probe --input "@probe.json" --json
```

`sync.check` and `sync.write_script` fill `studio_id` from `.betterstudio/studio.json` themselves, so the steps below pass none.

### Steps

| # | Command | Exit | Expect |
|---|---|---|---|
| 1 | `run s1 betterstudio sync status --json` | **0** | `output.scripts.state` `"available"`, `tool` `"script_sync"`, `mapping_source` `".betterstudio/sync.json"`, and `files` lists the three fixture scripts, each with `studio_path` (`ServerScriptService.FixtureDoorLogic` and so on), `class_name` (`ModuleScript`, `Script`, `Script`), `revision` (`file:sha256:…`) and `git_state` `"untracked"`, and **no** `last_state`: nothing was checked yet. No call reaches Studio. |
| 2 | `run s2 betterstudio op run sync.check --json` | **0** | `status` `"succeeded"`, `changes` `[]`. In `output.files`: `FixtureDoorLogic.luau` and `FixtureDoor.legacy.luau` `state` `"integrated"` (no `reason`); `UnitTestRunner.legacy.luau` `state` `"synced"` with `reason` `"disabled"` (it holds the text, but it is disabled, so it won't run). Each has the same `revision` as step 1. |
| 3 | The write, below | **0** | `status` `"succeeded"`, `acknowledgement` `"readback"`, one change `{kind: "modified", state: "integrated"}` on resource `{"kind":"file","id":"scripts/ServerScriptService/FixtureDoorLogic.luau"}`, `output.state` `"integrated"`, `output.studio_checked` `true`, and `revision_after` equal to `output.revision`. **In Studio**, open FixtureDoorLogic: its last line is `-- BetterStudio live check`. |
| 4 | The conflict, below | **6** | `status` `"failed"`, `errors[0].code` `"stale_revision"`, `details.current_revision` differs from `details.expected_revision`, and the change is `planned`. The file is unchanged by BetterStudio: the two `shasum` lines are equal and the file still ends with your Studio line. |
| 5 | Sync stopped, below | **4** at 5b | 5b: `status` `"partially_applied"`, `errors[0].code` `"timeout"` with `retriable` `true`, change `state` `"written"`, `output.state` `"written"` with `reason` `"not_synced_yet"`, `acknowledgement` `"destination"`. It takes about 10 seconds (the default `wait_seconds`). 5c (exit 0): `FixtureDoorLogic.luau` is `"written"` with `reason` `"not_synced_yet"`. 5e (exit 0): `"integrated"` again. |
| 6 | Claude Code, below | n/a | Claude Code lists the BetterStudio tools, checks sync with `project`, changes the script with `script_change`, and reports the states BetterStudio returned. |
| Q | The three `script_read` questions, below | **0** expected | Record what each shows, whatever the exit code: these answer open questions rather than check a known result. |
| 7 | Clean-up, below | **0** at 7c | Nothing left running; the copy closed without saving. |

#### Step 3: a write that reaches Studio

```sh
REV=$(rev s2.json "$F")
edit "$F" "-- BetterStudio live check" > write3.json
run s3 betterstudio op run sync.write_script --version 2 --write --input "@write3.json" --expected-revision "$REV" --json
```

Script Sync took about 0.7 seconds to deliver a saved file in the diagnostic (D6), so this returns within a second or two. Studio's macOS Edit menu doesn't name undo steps (D4), so there's nothing to record about Script Sync's own undo waypoint here; step 7a looks at it.

#### Step 4: a person edits in Studio, then a stale write

1. Keep `REV` and `write3.json` from step 3 as they are: they stand for an agent that hasn't re-read the file.
2. In Studio's script editor, add a line at the end of FixtureDoorLogic, such as `-- edited in Studio`. Wait a few seconds, then check Script Sync saved it to disk: `tail -n 2 "$F"` shows your line.
3. Run:

   ```sh
   shasum -a 256 "$F"
   run s4 betterstudio op run sync.write_script --version 2 --write --input "@write3.json" --expected-revision "$REV" --json
   shasum -a 256 "$F"
   tail -n 2 "$F"
   ```

#### Step 5: the sync tool stops

1. **5a.** Stop Script Sync: right-click ServerScriptService > Script Sync and stop syncing. The "Script Sync Disabled" dialog offers **Done** / **Delete Folder(s)**: choose **Done**, which keeps the files (D6).
2. **5b.** Check, then write with the current revision:

   ```sh
   run s5a betterstudio op run sync.check --json
   edit "$F" "-- written while sync was off" > write5.json
   run s5b betterstudio op run sync.write_script --version 2 --write --input "@write5.json" --expected-revision "$(rev s5a.json "$F")" --json
   ```

3. **5c.** `run s5c betterstudio op run sync.check --json`. BetterStudio remembers the text its own write replaced, so while Studio still holds that text the file is `written` / `not_synced_yet`, not a conflict (decision 0009 rule 8). (Restarting the daemon forgets it: the same file would then be `studio_differs`.)
4. **5d.** Turn Script Sync back on as in A2 (Sync to… > the same `scripts` folder > Save to Folder). The folder isn't empty now and differs from Studio, so expect the Keep Studio / Keep Disk dialog: choose **Keep Disk**, so the write reaches Studio. **Write down exactly which dialog appeared and what you chose**; if there was none, say so.
5. **5e.** `run s5e betterstudio op run sync.check --json`: `FixtureDoorLogic.luau` `"integrated"`, and in Studio the script ends with `-- written while sync was off`. If you had to choose Keep Studio, the file went back to Studio's text instead and is also `integrated`: note it.

#### Step 6: Claude Code through `betterstudio mcp`

1. Register the server for this folder with the command in [`docs/setup.md`](../../docs/setup.md), "Register the MCP server in Claude Code":

   ```sh
   claude mcp add --transport stdio betterstudio -- betterstudio mcp --project /tmp/bs-live-sync
   ```

2. Start a **new** Claude Code session in `/tmp/bs-live-sync` (`claude`). `/mcp` lists `betterstudio` as connected, with these tools among others: `project`, `evidence`, `scene_read`, `scene_change`, `script_change`, `test_run` and `describe_operation`.
3. Give it these three prompts, one at a time, approving its BetterStudio tool calls when asked:
   1. "Check BetterStudio's script sync for this project."
      Expect: a `project` call with `sync.check` (perhaps `sync.status` first); it reports FixtureDoorLogic and FixtureDoor `integrated` and UnitTestRunner `synced` because it is disabled.
   2. "Through BetterStudio, change the error message in FixtureDoorLogic.openCFrame to say 'liftStuds must be greater than 0', and confirm the change reached Studio."
      Expect: a `sync.check` for the revision, then a `script_change` call with `sync.write_script` and that `expected_revision`; the result `integrated` with a readback, and Claude reports `integrated`, not "verified". It must not edit the file with its own file tools or use `scene_change`. In Studio, the message changed.
   3. "Why isn't UnitTestRunner integrated?"
      Expect: it says Studio holds the file's text but the script is disabled (`synced`, reason `disabled`), from BetterStudio's result.
4. Exit Claude Code and remove the server: `claude mcp remove betterstudio`.

#### The three `script_read` questions

These settle how Studio's `script_read` behaves where the 1.6 diagnostic didn't look. Script Sync stays on. Each creates or changes something only in the fixture copy and the throwaway folder.

- **Q1, CRLF line endings.** Write a new script whose lines end in CRLF, then look at the file and the check:

  ```sh
  python3 -c "import json;print(json.dumps({'path':'scripts/ServerScriptService/LiveCrlf.luau','content':'return \"crlf\"\r\n-- second line\r\n'}))" > q1-in.json
  run q1 betterstudio op run sync.write_script --version 2 --write --input "@q1-in.json" --json
  sleep 3; python3 -c "print(open('scripts/ServerScriptService/LiveCrlf.luau','rb').read())"
  run q1c betterstudio op run sync.check --input '{"paths":["scripts/ServerScriptService/LiveCrlf.luau"]}' --json
  ```

  Expect `q1` exit 0 with `integrated` (BetterStudio compares with CRLF turned into LF). Record: `q1`'s state and reason, whether Studio made a `LiveCrlf` ModuleScript, whether the bytes printed still hold `\r\n` (Script Sync may rewrite the file), and `q1c`'s state. A `studio_differs` or a timeout here is the answer, not a failure of the run: send it.
- **Q2, an empty script.**

  ```sh
  echo '{"path":"scripts/ServerScriptService/LiveEmpty.luau","content":""}' > q2-in.json
  run q2 betterstudio op run sync.write_script --version 2 --write --input "@q2-in.json" --json
  run q2c betterstudio op run sync.check --input '{"paths":["scripts/ServerScriptService/LiveEmpty.luau"]}' --json
  ```

  Expect `q2` exit 0 and `q2c` exit 0, `integrated` both times. Studio's `script_read` answers an empty script with no output at all; Rik's macOS run (2026-12-16) found that, and before the fix BetterStudio read it as `partially_applied` / `capability_unavailable`. Record the states and reasons whatever they are, and whether Studio made a `LiveEmpty` ModuleScript.
- **Q3, does Studio match paths case-insensitively?** Map the folder to a lower-case service name for one check, then put it back:

  ```sh
  run q3a betterstudio sync map scripts/ServerScriptService serverscriptservice --yes --json
  run q3 betterstudio op run sync.check --json
  run q3b betterstudio sync map scripts/ServerScriptService ServerScriptService --yes --json
  ```

  `q3a` replaces the entry (`replaced` `true`) and warns that the folder's last part isn't the instance's name: that's expected. In `q3`, `integrated` for the fixture scripts means Studio found `serverscriptservice.FixtureDoorLogic` (case-insensitive); `missing_in_studio` with `instance_not_found` means it didn't (case-sensitive). Record which. `q3b` puts the mapping back (`replaced` `true`, no warning).

#### Step 7: clean-up

1. **7a (optional).** In Studio, press Undo (Cmd+Z) once and record what disappeared, in Studio and on disk (`ls scripts/ServerScriptService`): that tells whether the sync tool's own edit added an undo waypoint. On Rik's macOS run it did: Script Sync's creation of a script adds an undo waypoint, so one Undo removed `LiveEmpty` from the Explorer, and because Script Sync was still on, it deleted `LiveEmpty.luau` from disk too. **So 7a may delete `LiveEmpty.luau` or `LiveCrlf.luau` from the folder; that's expected**, not a BetterStudio write.
2. **7b.** Stop Script Sync as in 5a and choose **Done**. Close the copy **without saving**.
3. **7c.** `run s7 betterstudio daemon stop --json`: exit 0, `outcome` `"stopped"`.

## Part B: Rojo

You install Rojo and its Studio plugin; BetterStudio never installs, starts or stops either. Part B uses a **second** copy of the fixture place and a second throwaway folder, so Script Sync and Rojo never touch the same place.

### Setup

1. Copy the fixture place again as `fixture-run-b.rbxlx` (same README section) and open the copy; close every other place.
2. Make the folder and its Rojo project. The project maps only a new `LiveRojo` folder inside ServerScriptService; Rojo leaves the fixture's own scripts alone, because ServerScriptService has no `$path`:

   ```sh
   mkdir -p /tmp/bs-live-rojo/src/server && cd /tmp/bs-live-rojo && git init -q
   cat > default.project.json <<'EOF'
   {
     "name": "bs-live-rojo",
     "tree": {
       "$className": "DataModel",
       "ServerScriptService": {
         "LiveRojo": { "$path": "src/server" }
       }
     }
   }
   EOF
   printf 'return { value = 1 }\n' > src/server/RojoModule.luau
   printf 'print("BetterStudio Rojo probe")\n' > src/server/RojoProbe.server.luau
   ```

   Paste the `run`, `rev` and `edit` helpers from "Before you start" again if this is a new terminal, and set `F=src/server/RojoModule.luau`.
3. **Before connecting Rojo**, `betterstudio connect --init`, choosing `fixture-run-b`, then the fixture check, saved as `r0` (exit **0**, `fixture_version` `"fixture-place/1"`, `place_name` starting with `fixture-run-`). **Stop if it fails.** It must come first because Rojo's first sync renames the place to the project's `"name"` (`bs-live-rojo`), after which `place_name` no longer starts with `fixture-run-`. No `sync map`: BetterStudio reads `default.project.json` as it is.

   ```sh
   STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
   printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
   run r0 betterstudio op run studio.probe --input "@probe.json" --json
   ```

4. Then, in a **second** terminal in `/tmp/bs-live-rojo`, run `rojo serve` and leave it running (if Rokit says it can't find `rojo`, `rokit add --global rojo-rbx/rojo` first). In Studio, open the Rojo plugin and **Connect** (the plugin may offer to connect on its own); accept the changes it shows (it adds `ServerScriptService.LiveRojo` with `RojoModule` and `RojoProbe`). Note Rojo's version (`rojo --version`) and anything the plugin asked. From here on Studio names the place `bs-live-rojo`: that's Rojo, and expected.

### Steps

| # | Command | Exit | Expect |
|---|---|---|---|
| R1 | `run r1 betterstudio sync status --json` | **0** | `output.scripts.tool` `"rojo"`, `mapping_source` `"default.project.json"`, and `files` lists `src/server/RojoModule.luau` (`ServerScriptService.LiveRojo.RojoModule`, `ModuleScript`) and `src/server/RojoProbe.server.luau` (`ServerScriptService.LiveRojo.RojoProbe`, `Script`), with revisions, `git_state` `"untracked"` and no `last_state`. |
| R2 | `run r2 betterstudio op run sync.check --json` | **0** | Both files `"integrated"`. |
| R3 | The write, below | **0** | `status` `"succeeded"`, `acknowledgement` `"readback"`, change and `output.state` `"integrated"`. In Studio, `LiveRojo.RojoModule` ends with the comment. Note the `took … s` line it prints. |
| R4 | Rojo stopped, below | **4** at r4 | `status` `"partially_applied"`, `errors[0].code` `"timeout"`, change `"written"`, after about 10 seconds. r4c (exit 0) shows the file `"written"` with `reason` `"not_synced_yet"`. |
| R5 | Clean-up: disconnect the Rojo plugin, close `fixture-run-b` **without saving**, then `run r5 betterstudio daemon stop --json` | **0** | `outcome` `"stopped"`. |

R3, a write that reaches Studio through Rojo. The `took` line is there because zsh's `time` prints nothing for a shell function such as `run`:

```sh
edit "$F" "-- BetterStudio Rojo check" > r3-in.json
T0=$SECONDS
run r3 betterstudio op run sync.write_script --version 2 --write --input "@r3-in.json" --expected-revision "$(rev r2.json "$F")" --json
echo "took $((SECONDS - T0)) s"
```

R4: stop `rojo serve` (Ctrl+C in its terminal), then:

```sh
run r4a betterstudio op run sync.check --json
edit "$F" "-- written while Rojo was off" > r4-in.json
run r4 betterstudio op run sync.write_script --version 2 --write --input "@r4-in.json" --expected-revision "$(rev r4a.json "$F")" --json
run r4c betterstudio op run sync.check --json
```

## Studio-free check (no Studio needed)

These exit codes don't need Studio, and were checked on Linux when this page was written; run them anywhere to see the CLI's side alone. In a new empty folder, with no daemon running:

| Command | Exit | Expect |
|---|---|---|
| `betterstudio sync status --json` | **3** | `error.code` `"not_connected"`: the daemon isn't running, and `sync status` never starts it |
| `betterstudio op run sync.check --json` | **3** | the same |
| `betterstudio sync map scripts/ServerScriptService ServerScriptService --yes --json` | **2** | not a BetterStudio project yet; nothing written |
| after `betterstudio connect --init` (exit 7 without Studio, but the folder is initialised and the daemon started): `betterstudio sync map scripts/ServerScriptService ServerScriptService --json` | **2** | `--json` without `--yes` can't ask; nothing written |
| the same with `--yes` | **0** | `.betterstudio/sync.json` written |
| `betterstudio op run sync.check --json` | **0** | every file `not_checked`, `reason` `no_studio_chosen`, with revisions |
| `betterstudio op run sync.write_script --version 2 --input …` (no `--write`) | **5** | `permission_denied` |
| the same with `--write` and a wrong `--expected-revision` | **6** | `stale_revision`; file unchanged |
| the same with `--write` and the right revision | **4** | `partially_applied`: `written`, `not_connected` with `reason` `no_studio_chosen` |

Then `betterstudio daemon stop`.

## What to send back

- macOS's version, Studio's build (from `s0.json`'s `build`), `betterstudio --version`, `claude --version`, `rojo --version`, and the commit you built (`git rev-parse HEAD`).
- `exits.txt` and every `*.json` file from both folders (`/tmp/bs-live-sync`, `/tmp/bs-live-rojo`), with each Studio id replaced by `<studio_id>`, for example `sed -i '' "s/$STUDIO_ID/<studio_id>/g" *.json` in each folder (run it once per Studio id: part B's copy has its own; it's in that folder's `.betterstudio/studio.json`).
- What you saw where a step says to look: the comments in Studio's editor (steps 3, 5e, R3), A2's and 5d's dialogs and what you chose, the Rojo plugin's prompts, Q1's printed bytes, and 7a's answer.
- For step 6: Claude Code's tool calls and replies for each prompt (copied text or screenshots), and what `/mcp` showed.
- Anything that differed from this page, with the step number.

Studio ids, user names and home paths are scrubbed before anything is committed under the plan's `evidence/` folder: a Studio id becomes `<studio_id>`, your user name `<user>`, and a home path `~`. You can send the output as it is; the boss scrubs it, and nothing unscrubbed goes in the repo.
