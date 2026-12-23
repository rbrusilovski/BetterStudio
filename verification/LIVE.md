# Live check: evidence on a real Studio

The by-hand check for roadmap 1.8: every change BetterStudio makes leaves a saved record, a `verified` change is backed by its own passing record, a record turns `stale` for good once a person changes what it tested, evidence and cut-off changes survive a daemon restart, Claude Code looks again instead of trusting an old answer, and looking at evidence leaves no step in Studio's undo history ([decision 0012](../docs/decisions/0012-evidence-store.md)). It takes about 30 minutes. Every step gives the command, the exit code and the JSON fields to expect, and what to copy back. It is written for Windows PowerShell 5.1 and macOS.

**Only ever against a `fixture-run-*` copy of the fixture place, in a new empty folder.** Never the original `fixtures/roblox/fixture-place.rbxlx`, never one of your own places, never a real game's folder. Never save the copy, and never publish anything. The fixture check in Setup checks the place; if it fails, stop there.

> **Needs Studio 0.751.0.7511598 or newer, restarted once after its update.** An older Studio's MCP tools don't match what BetterStudio was built against, so it turns off reading what Studio holds. `betterstudio doctor` shows it: `studio.read` isn't ready.

If any result in this run says `current` for something that changed, reports a script change as `verified`, or applies a change twice, that is a bug: note the step.

## Preflight: do Studio's tools match?

BetterStudio turns an operation off when a Studio tool it needs isn't the one it was built for ([decision 0007](../docs/decisions/0007-studio-adapter.md) rule 5). Check this first, with Studio open:

- **Windows:** `powershell -NoProfile -File adapters\studio\tests\windows-preflight.ps1` from the repo root, if that script is there (it comes with [PR #20](https://github.com/rbrusilovski/BetterStudio/pull/20)). Its `mcp-tools` check must say PASS.
- **macOS, or without that script:** the fixture check in Setup says the same. `output.contract.value.disabled` in `s0.json` must be `[]`. If it isn't, compare Studio's tool list with [`adapters/studio/contract/studio-mcp-tools.json`](../adapters/studio/contract/studio-mcp-tools.json).

**If the tools don't match:**

1. **Check Studio's version first.** If it is older than 0.751.0.7511598, or wasn't restarted since its update, update it and open it twice, because Studio applies new settings on its next start. Then run `betterstudio daemon stop`, open the fixture copy again and repeat Setup from A1 (`connect` asks for the Studio again) through the fixture check.
2. **Only if an updated and restarted Studio still doesn't match are steps 1 to 10 BLOCKED, not failed.** BetterStudio can't read or write that Studio until its contract is updated, so nothing here tests evidence. Report them as BLOCKED, name the features `disabled` lists, send `s0.json`, and run the [Studio-free check](#studio-free-check-the-fake-server) instead.

## Before you start

1. **Install the CLI** from this branch, at the repo root: `cargo install --path sdk/cli --locked`. Check with `betterstudio --version`.
2. **No daemon running**: `betterstudio daemon stop` (exit 0, or 3 if none was running).
3. **Open a fixture copy in Studio, with Studio's MCP server on.** Follow "Open a copy, never the original" in [`fixtures/roblox/README.md`](../fixtures/roblox/README.md): copy the place outside the repo as `fixture-run-a.rbxlx` and open the **copy**. Close every other place, so the copy is the only Studio listed.
4. **A throwaway project folder and the helpers.** Paste the block for your shell, and run every step in that same terminal. The commands in the steps are the same in both shells.

   Windows PowerShell:

   ```powershell
   $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
   $live = Join-Path (Get-Item $env:TEMP).FullName "bs-live-evidence"
   New-Item -ItemType Directory -Force "$live\scripts" | Out-Null; Set-Location $live; git init -q
   [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
   $DOOR = 'scripts/ServerScriptService/FixtureDoor.legacy.luau'
   $LOGIC = 'scripts/ServerScriptService/FixtureDoorLogic.luau'
   function save($name, $text) { [IO.File]::WriteAllText((Join-Path (Get-Location).Path $name), $text) }
   function json($name) { Get-Content -Raw -Encoding UTF8 $name | ConvertFrom-Json }
   function run { $name = $args[0]; $exe = $args[1]; $rest = @($args | Select-Object -Skip 2); $out = & $exe @rest; $code = $LASTEXITCODE; save "$name.json" ($out -join "`n"); "$name exit $code" | Tee-Object -Variable line; Add-Content exits.txt $line }
   function eid($name) { (json $name).evidence_ids[0] }
   function uid($name) { (json $name).output.unknown_outcomes.newest[0] }
   function rev($name, $file) { ((json $name).output.files | Where-Object { $_.path -eq $file }).revision }
   function readin($name) { save $name (@{ studio_id = $STUDIO_ID; path = 'Workspace.FixtureLab.RoundTrip' } | ConvertTo-Json -Compress) }
   function setin($name, $value) { save $name (@{ studio_id = $STUDIO_ID; path = 'Workspace.FixtureLab.RoundTrip'; properties = @{ Transparency = $value } } | ConvertTo-Json -Compress) }
   function writein($name, $file, $text, $wait) { $old = [IO.File]::ReadAllText((Join-Path (Get-Location).Path $file)); if ($old -and -not $old.EndsWith("`n")) { $old += "`n" }; save $name (@{ path = $file; content = $old + $text + "`n"; wait_seconds = $wait } | ConvertTo-Json -Compress) }
   ```

   macOS:

   ```sh
   mkdir -p /tmp/bs-live-evidence/scripts && cd /tmp/bs-live-evidence && git init -q
   DOOR=scripts/ServerScriptService/FixtureDoor.legacy.luau
   LOGIC=scripts/ServerScriptService/FixtureDoorLogic.luau
   run() { local name=$1; shift; "$@" > "$name.json"; local code=$?; echo "$name exit $code" | tee -a exits.txt; }
   eid() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['evidence_ids'][0])" "$1"; }
   uid() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['output']['unknown_outcomes']['newest'][0])" "$1"; }
   rev() { python3 -c "import json,sys;print([f for f in json.load(open(sys.argv[1]))['output']['files'] if f['path']==sys.argv[2]][0]['revision'])" "$1" "$2"; }
   readin() { python3 -c "import json,sys;print(json.dumps({'studio_id':sys.argv[1],'path':'Workspace.FixtureLab.RoundTrip'}))" "$STUDIO_ID" > "$1"; }
   setin() { python3 -c "import json,sys;print(json.dumps({'studio_id':sys.argv[1],'path':'Workspace.FixtureLab.RoundTrip','properties':{'Transparency':float(sys.argv[2])}}))" "$STUDIO_ID" "$2" > "$1"; }
   writein() { python3 -c "import json,sys;c=open(sys.argv[1],newline='').read();c+='' if c=='' or c.endswith('\n') else '\n';print(json.dumps({'path':sys.argv[1],'content':c+sys.argv[2]+'\n','wait_seconds':int(sys.argv[3])}))" "$2" "$3" "$4" > "$1"; }
   ```

   `run e1 betterstudio …` saves stdout to `e1.json`, prints `e1 exit <code>` and adds that line to `exits.txt`. `eid <file.json>` is the evidence ID of the change in that output, `uid` the newest ID in `unknown_outcomes`, and `rev <file.json> <path>` a file's revision in a `sync.check` output. `readin`, `setin` and `writein` write an operation's input file; `writein` appends one line to a script and sets how long to wait for Studio.

   Keep the quotes around `"@<file>"`: PowerShell reads a bare `@` as its own operator. Exit codes are [decision 0008](../docs/decisions/0008-cli-and-mcp-server.md)'s: 0 success, 2 bad request, 3 no daemon, 4 needs a readback, 5 refused, 6 conflict, 7 Studio unavailable.

## Setup

| # | Do | Exit | Expect |
|---|---|---|---|
| A1 | `betterstudio connect --init` | **0** | It initialises the folder (writes only `.betterstudio/`), starts the daemon and asks which Studio: choose `fixture-run-a`. |
| 0 | **Fixture check**, below | **0** | `output.studio.value.fixture_version` is `"fixture-place/1"` and `output.studio.value.place_name` starts with `fixture-run-`. **If either is anything else, stop here**: run `betterstudio daemon stop` and send what you have. `output.contract.value.disabled` is `[]`; if not, see the preflight above. |
| A2 | In Studio's Explorer, right-click **ServerScriptService** > **Script Sync** > **Sync to…**, pick the `scripts` folder inside your throwaway folder and press **Save to Folder** | n/a | `scripts/ServerScriptService` holds `FixtureDoor.legacy.luau`, `FixtureDoorLogic.luau` and `UnitTestRunner.legacy.luau`. Dialogs are explained in [`adapters/filesystem/LIVE.md`](../adapters/filesystem/LIVE.md), A2. |
| A3 | `run a3 betterstudio sync map scripts/ServerScriptService ServerScriptService --yes --json` | **0** | `file` `".betterstudio/sync.json"`, `warnings` `[]`. |

The fixture check, Windows PowerShell:

```powershell
$STUDIO_ID = (json .betterstudio\studio.json).studio_id
save probe.json (@{ studio_id = $STUDIO_ID } | ConvertTo-Json -Compress)
run s0 betterstudio op run studio.probe --input "@probe.json" --json
```

macOS:

```sh
STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
run s0 betterstudio op run studio.probe --input "@probe.json" --json
```

## Steps

Steps marked **You** need your hands in Studio. Do step 10 right after step 7, where the table puts it.

| # | Command | Exit | Expect |
|---|---|---|---|
| 1 | Property write, below | **0**, **0** | e1b: `status` `"succeeded"`, `acknowledgement` `"readback"`, one change with `state` `"verified"` and one ID in its `evidence_ids`, the same one ID in the result's `evidence_ids`. |
| 2 | Its evidence, below | **0**, **0** | e2: `output.record.result` `"pass"`, `kind` `"readback"`; one check, `Transparency`, `expected` `0.5`, `measured` `0.5`, `result` `"pass"`; `tested[0].revision` equals e1b's `revision_after`; `output.freshness` `{state: "current", reasons: []}`; no `output.stale`. e2t (text) starts with `PASS` and ends with `Now: CURRENT`. |
| 3 | **You** change it, below | **0** | e3: still `record.result` `"pass"`, but `freshness.state` `"stale"`, `freshness.reasons` one entry, the instance with `reason` `"changed_outside"`, and `output.stale.reason` the same. |
| 4 | **You** put it back, below | **0**, **0** | e4: **still** `"stale"`; `freshness.reasons` is `[{reason: "changed_outside"}]`, with no `resource`. e4l: the entry has `stale.reason` `"changed_outside"`, and the word `current` appears nowhere in the output. |
| 5 | Script write, below | **0**, **0**, **0** | e5b: the change `integrated`, **never** `verified`, with one evidence ID. e5c: two `tested` entries, the file at `file:sha256:…` and `<studio_id>:path=ServerScriptService.FixtureDoor` at `studio:sha256:…`; checks `studio_text` and `integration`, both `"pass"`; `freshness.state` `"current"`. No script text anywhere in e5c. |
| 6 | **You** disable the script, below | **0** | e6: `freshness.state` `"stale"`, reason `"changed_outside"` on the `ServerScriptService.FixtureDoor` entry. The file didn't change, so it isn't listed. |
| 7 | Restart, below | **0** each | e7e, before the restart: `"current"`. After it, e7h (the property): `"unconfirmed"`, reason `"daemon_restarted"`; e7i (the script): `"current"`. |
| 10 | **Undo, right after step 7**, below | n/a | **One** Undo takes RoundTrip's Transparency from 0.25 back to 0.5: step 7's write was the newest undo step, so none of the inspections after it left one. |
| 8 | Daemon killed during a script write, below | **4**, **0**, **0**, **0**, **0**, **0** | e8a (exit **4**): `error.code` `"not_connected"`, the outcome is unknown. e8c: `output.unknown_outcomes.count` `1`, with one ID in `newest`. e8d (text) has the line `1 change(s) never confirmed: run "betterstudio evidence list --result inconclusive"`. e8e: `record.result` `"inconclusive"`, the change `unknown` on `FixtureDoorLogic.luau`, one check `readback` with the note `no outcome was saved for this change, started <time>: the daemon stopped, or couldn't save it` (`<time>` is when e8a's write started, in UTC), `freshness.state` `"unconfirmed"`, reason `"no_revision"`. e8f: `total` `2`, that record first and step 7's record with `stale.reason` `"may_have_changed"`. The file holds the line **once**. |
| 9 | Claude Code, below | n/a | It looks again each time, with the `evidence` tool or a fresh read of Studio, and its answers are right: after your edit it says the change no longer holds. |
| 11 | Clean-up, below | **0** | Nothing left running; the copy closed without saving. |

### Steps 1 and 2: a property write and its evidence

The same in both shells:

```sh
readin read-in.json
setin set1-in.json 0.5
run e1a betterstudio op run studio.read --input "@read-in.json" --json
run e1b betterstudio op run studio.set_properties --write --input "@set1-in.json" --json
run e2 betterstudio evidence inspect --id "$(eid e1b.json)" --json
run e2t betterstudio evidence inspect --id "$(eid e1b.json)"
```

`e2t.json` holds text, not JSON.

### Steps 3 and 4: a person changes it, then puts it back

**You:** in Studio, select `Workspace.FixtureLab.RoundTrip` and set **Transparency** to `0.75` in the Properties panel. Then:

```sh
run e3 betterstudio evidence inspect --id "$(eid e1b.json)" --json
```

**You:** set Transparency back to `0.5`. Then:

```sh
run e4 betterstudio evidence inspect --id "$(eid e1b.json)" --json
run e4l betterstudio evidence list --json
```

### Steps 5 and 6: a script write, then a person disables the script

```sh
run e5a betterstudio op run sync.check --json
writein write5-in.json $DOOR "-- evidence live check" 10
run e5b betterstudio op run sync.write_script --write --input "@write5-in.json" --expected-revision "$(rev e5a.json $DOOR)" --json
run e5c betterstudio evidence inspect --id "$(eid e5b.json)" --json
```

If e5b exits 4 with `timeout`, Script Sync didn't deliver in 10 seconds: check that it is still on, note it, and run the block again.

**You:** in Studio, select `ServerScriptService.FixtureDoor` and untick **Enabled** in the Properties panel. Then:

```sh
run e6 betterstudio evidence inspect --id "$(eid e5b.json)" --json
```

### Step 7: evidence after a daemon restart

Once this block has started, don't touch Studio until step 10 is done.

```sh
setin set7-in.json 0.25
run e7a betterstudio op run sync.check --json
writein write7-in.json $LOGIC "-- evidence live check" 10
run e7b betterstudio op run sync.write_script --write --input "@write7-in.json" --expected-revision "$(rev e7a.json $LOGIC)" --json
run e7c betterstudio op run studio.read --input "@read-in.json" --json
run e7d betterstudio op run studio.set_properties --write --input "@set7-in.json" --json
run e7e betterstudio evidence inspect --id "$(eid e7d.json)" --json
run e7f betterstudio daemon stop --json
run e7g betterstudio daemon start --json
run e7h betterstudio evidence inspect --id "$(eid e7d.json)" --json
run e7i betterstudio evidence inspect --id "$(eid e7b.json)" --json
```

e7g can take up to 30 seconds longer while the old daemon closes Studio's MCP server.

### Step 10: no undo step from any inspection

**You:** click Studio's title bar, not the Explorer, and press **Ctrl+Z** (macOS: **Cmd+Z**) **once**. RoundTrip's Transparency goes from 0.25 back to 0.5. If nothing you can see changes, something after the write left an undo step: note it, and how many presses it took.

### Step 8: the daemon is killed during a script write

1. **You:** stop Script Sync, so the write waits for a sync that never comes: right-click ServerScriptService > Script Sync, stop syncing, and choose **Done**, which keeps the files.
2. `run e8r betterstudio op run sync.check --json`, then `writein write8-in.json $LOGIC "-- cut off once" 30`.
3. Start the write, and after five seconds kill BetterStudio's daemon. Kill only that process, never Studio or another program's `StudioMCP`. The daemon line must show **one** process ID; if it shows none or several, stop and send what you have.

   Windows PowerShell:

   ```powershell
   $daemon = @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'betterstudio.exe' -and $_.CommandLine -like '*daemon run*' }).ProcessId; "daemon $daemon"
   $write = Start-Process betterstudio -NoNewWindow -PassThru -RedirectStandardOutput e8a.json -ArgumentList 'op', 'run', 'sync.write_script', '--write', '--input', '@write8-in.json', '--expected-revision', (rev e8r.json $LOGIC), '--json'
   $null = $write.Handle; Start-Sleep 5; taskkill /PID $daemon /F
   $write.WaitForExit(); "e8a exit $($write.ExitCode)" | Tee-Object -Variable line; Add-Content exits.txt $line
   ```

   macOS:

   ```sh
   DPID=$(pgrep -u "$USER" -f 'betterstudio daemon run'); echo "daemon $DPID"
   run e8a betterstudio op run sync.write_script --write --input "@write8-in.json" --expected-revision "$(rev e8r.json $LOGIC)" --json &
   sleep 5; kill -9 "$DPID"; wait
   ```

   Not `betterstudio daemon stop`: a graceful stop lets the write finish, so nothing is cut off.
4. Then:

   ```sh
   run e8b betterstudio daemon start --json
   run e8c betterstudio sync status --json
   run e8d betterstudio sync status
   run e8e betterstudio evidence inspect --id "$(uid e8c.json)" --json
   run e8f betterstudio evidence list --file $LOGIC --json
   ```

5. Count the line in the file; it must be `1`. Windows: `@(Select-String -SimpleMatch -Path $LOGIC -Pattern '-- cut off once').Count`. macOS: `grep -c -- '-- cut off once' "$LOGIC"`.

### Step 9: Claude Code

Register the server for this folder with the command in [`docs/setup.md`](../docs/setup.md), "Register the MCP server in Claude Code", start a **new** `claude` session in the folder, and check `/mcp` lists `betterstudio` with eleven tools, `evidence` among them. Approve each BetterStudio tool call when asked.

1. Prompt: *"Set Workspace.FixtureLab.RoundTrip's Transparency to 0.3 with BetterStudio."* Expect a `scene_change` call that ends `verified`. If it reports a conflict first, let it read and try again.
2. Prompt: *"Did my last change really land?"* Expect a fresh look, and an answer that rests on it: yes, Transparency is 0.3. Either tool will do: `evidence` with `evidence.inspect` (the record passed and is current), or `scene_read` with `studio.read`.
3. **You:** set RoundTrip's Transparency to `0.8` in the Properties panel.
4. Prompt: *"Is that still true?"* Expect another fresh look: `evidence.inspect` says `stale`, `changed_outside`, or `studio.read` says 0.8. Claude Code must say the change no longer holds, or that someone changed it since. The step fails if it says the change still holds, or answers without looking again.

Until 2026-12-21 this step asked for the `evidence` tool each time. In the macOS run that day Claude Code called `scene_read` both times and answered both questions correctly, and Rik decided that a fresh, correct read is good enough. Note which tool it called.

Copy Claude Code's tool calls and replies (text or screenshots).

### Step 11: clean-up

1. Quit Claude Code, and run `claude mcp remove betterstudio` in the folder if you don't want it registered there.
2. Close `fixture-run-a` **without saving**.
3. `run e11 betterstudio daemon stop --json`: exit **0**, `outcome` `"stopped"`. Then nothing is listed by `Get-Process betterstudio -ErrorAction SilentlyContinue` (Windows) or `pgrep -fl betterstudio` (macOS).

## What to send back

- Your OS version, Studio's build (`build` in `s0.json`), `betterstudio --version`, `claude --version`, and the commit you built (`git rev-parse HEAD`).
- `exits.txt` and every `s0.json`, `a3.json` and `e*.json`. Leave out `.betterstudio/` and the `*-in.json` files.
- What you saw: step 10's Undo (how many presses, and what each reverted), step 8's daemon ID line and count, and any Script Sync dialog with what you chose.
- Step 9's tool calls and replies, and what `/mcp` showed.
- For each step: PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE, and anything that differed from this page.

Before anything is committed, a Studio ID becomes `<studio_id>`, your user name `<user>`, and a home path `~` or `%USERPROFILE%`. The records themselves hold no absolute path and no user name; if you find one, that is a bug.

## Studio-free check (the fake server)

Steps 1 to 5, 7 and 8 against 1.3's fake Studio MCP server, which makes your edit in step 3 itself, at RoundTrip's sixth read. So run the blocks once each, in order. It proves the commands on this page and the store, not Studio. Steps 6, 9 and 10 need a real Studio.

From the repo root, build the CLI and the fake:

```sh
cargo build -p betterstudio-cli --locked
cargo build -p betterstudio-adapter-studio --features test-support --bin betterstudio-fake-studio-mcp --locked
```

Then, still at the repo root, set these. They keep this daemon apart from your own.

Windows PowerShell:

```powershell
$bin = "$(Get-Location)\target\debug"
$env:BETTERSTUDIO_STUDIO_MCP = "$bin\betterstudio-fake-studio-mcp.exe"
$env:BETTERSTUDIO_DAEMON_ADDR = '\\.\pipe\betterstudio-fake-evidence'
$env:BETTERSTUDIO_FAKE_SCENARIO = 'normal,person_edit_at=6:Workspace.FixtureLab.RoundTrip:Transparency=0.75'
```

macOS:

```sh
BIN="$(pwd)/target/debug"
export BETTERSTUDIO_STUDIO_MCP="$BIN/betterstudio-fake-studio-mcp"
export BETTERSTUDIO_DAEMON_ADDR="$(mktemp -d)/daemon.sock"
export BETTERSTUDIO_FAKE_SCENARIO='normal,person_edit_at=6:Workspace.FixtureLab.RoundTrip:Transparency=0.75'
```

Paste the block from "Before you start" step 4 for your shell, then put the build first on the path and give the fake sync tool its two scripts:

Windows PowerShell:

```powershell
$env:Path = "$bin;$env:Path"
New-Item -ItemType Directory -Force scripts\ServerScriptService | Out-Null
save $DOOR "print('door')`n"; save $LOGIC "return {}`n"
save fake-sync.json (@{ project = (Get-Location).Path; scripts = @(@{ studio_path = 'ServerScriptService.FixtureDoor'; file = $DOOR; class_name = 'Script' }, @{ studio_path = 'ServerScriptService.FixtureDoorLogic'; file = $LOGIC; class_name = 'ModuleScript' }) } | ConvertTo-Json -Depth 4)
$env:FAKE_STUDIO_SYNC = Join-Path (Get-Location).Path fake-sync.json
```

macOS:

```sh
export PATH="$BIN:$PATH"
mkdir -p scripts/ServerScriptService
echo "print('door')" > "$DOOR"; echo 'return {}' > "$LOGIC"
printf '{"project":"%s","scripts":[{"studio_path":"ServerScriptService.FixtureDoor","file":"%s","class_name":"Script"},{"studio_path":"ServerScriptService.FixtureDoorLogic","file":"%s","class_name":"ModuleScript"}]}' "$(pwd -P)" "$DOOR" "$LOGIC" > fake-sync.json
export FAKE_STUDIO_SYNC="$(pwd)/fake-sync.json"
```

Run `betterstudio connect --init --studio "<studio-id-1>" --json` (the fake's one Studio; exit **0**), the fixture check, A3, and the blocks of steps 1 to 5 and 7 as written, without the **You** parts. Before step 7's restart (`e7g`), stop the fake sync tool, as step 8 asks you to stop Script Sync: `$env:BETTERSTUDIO_FAKE_SCENARIO = 'normal,sync_never'` in PowerShell, `export BETTERSTUDIO_FAKE_SCENARIO='normal,sync_never'` on macOS. Then step 8 from its second point, and `betterstudio daemon stop`.

Expect the exit codes and fields of the table above. In step 4 nobody puts the value back, which changes nothing: the record is already marked.

Checked on 2026-12-20 on Windows, with every exit code and field compared. The PowerShell blocks ran as written in PowerShell 5.1. The macOS blocks ran in Git Bash, with stand-ins for `python3`, `pgrep`, `kill` and the socket paths; they haven't been run on a Mac.
