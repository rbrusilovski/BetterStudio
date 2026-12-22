# Live check: conflicts and reconnects on a real Studio

The by-hand check for roadmap 1.7 (plan stage 6): a person's edit stops a BetterStudio write with a conflict report, a revision from before a daemon restart is refused, a killed `StudioMCP` and a reopened place are handled as [decision 0010](../docs/decisions/0010-conflict-and-reconnect.md) says, a script conflict is resolved on purpose through Rojo, Claude Code does the same through `betterstudio mcp`, and Studio's undo history shows one step per successful write and none for a probe, a refused write or a read. Every step gives the command, the exit code and the JSON fields to expect, and what to copy back. It is written for macOS (plan Phase 6.2); Windows differences are named where they matter (Phase 6.3).

The checks for roadmap 1.11 (property-level conflicts) and 1.10 (several agents at once) are separate runs of about ten minutes each: see [1.11 property-level conflicts](#111-property-level-conflicts) and [1.10 several agents at once](#110-several-agents-at-once) at the end of this page.

**Only ever against a `fixture-run-*` copy of the fixture place, in a new empty folder.** Never the original `fixtures/roblox/fixture-place.rbxlx`, never one of your own places, never a real game's folder. Never save a copy, and never publish anything. The fixture check before step 1 checks the place; if it fails, stop there.

BetterStudio never sends a change again after its outcome became unknown, never reads back or recovers with `execute_luau`, never writes a script's text into Studio itself and never reports a script change as `verified`. If any result in this run does one of those, that is a bug: note the step.

> **Needs Studio 0.751.0.7511598 or newer, restarted once after its update.** An older Studio's MCP tools don't match what BetterStudio was built against, so it turns off reading what Studio holds. `betterstudio doctor` shows it: `studio.read` isn't ready.

## Before you start

1. **Install the CLI** from this branch, at the repo root: `cargo install --path sdk/cli --locked` (or build with `cargo build -p betterstudio-cli --locked` and use `<repo>/target/debug/betterstudio` wherever this page says `betterstudio`). Check with `betterstudio --version`.
2. **No daemon running**: `betterstudio daemon stop` (exit 0, or 3 if none was running).
3. **Open a fixture copy in Studio, with Studio's MCP server on.** Follow "Open a copy, never the original" in [`fixtures/roblox/README.md`](../fixtures/roblox/README.md): copy the place outside the repo as `fixture-run-a.rbxlx` and open the **copy**. Close every other place, so the copy is the only Studio listed. Keep a second copy, `fixture-run-b.rbxlx`, for step 5; don't open it yet.
4. **A throwaway project folder** outside the repo and any game (it stays empty but for `.betterstudio/` and the step outputs; nothing is committed):

   ```sh
   mkdir -p /tmp/bs-live-conflict && cd /tmp/bs-live-conflict && git init -q
   ```

   Run steps 1 to 4 and 7 **in that folder**.
5. **Helpers that keep each step's output and exit code.** Paste these into the same terminal:

   ```sh
   run() { local name=$1; shift; "$@" > "$name.json"; local code=$?; echo "$name exit $code" | tee -a exits.txt; }
   orev() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['output']['revision'])" "$1"; }
   prop() { python3 -c "import json,sys;print(json.dumps({'studio_id':sys.argv[1],'path':'Workspace.FixtureLab.RoundTrip','properties':{'Transparency':float(sys.argv[2])}}))" "$1" "$2"; }
   ```

   `run s1 betterstudio …` saves stdout to `s1.json` and prints `s1 exit <code>`. `orev <file.json>` prints `output.revision` from a `studio.read` output; `prop <studio_id> <value>` prints a `studio.set_properties` input that sets RoundTrip's `Transparency`.

   Two rules for every block on this page, because `run` writes `<name>.json`: an input file never has the same name as a `run` output (inputs are named `*-in.json` or `probe.json`), or the shell empties the input before BetterStudio reads it. And the blocks carry no `# comments`, so they paste into zsh as they are. Exit codes are [decision 0008](../docs/decisions/0008-cli-and-mcp-server.md)'s: 0 success, 2 bad request, 3 no daemon, 4 needs a readback, 5 refused, 6 conflict (`stale_revision`), 7 Studio unavailable.

## Setup

| # | Do | Exit | Expect |
|---|---|---|---|
| A1 | `betterstudio connect --init` | **0** | It initialises the folder (writes only `.betterstudio/`), starts the daemon and asks which Studio: choose `fixture-run-a`. If the answer is empty (Enter alone), it exits **2** ("no Studio was chosen; nothing was written"), but it has **already** initialised the folder and started the daemon: run `betterstudio connect` (without `--init`) and choose then. |
| 0 | **Fixture check**: the block below | **0** | `output.studio.value.fixture_version` is `"fixture-place/1"` and `output.studio.value.place_name` starts with `fixture-run-`. **If either is anything else, stop here**: run `betterstudio daemon stop` and send what you have. |

The probe runs one `execute_luau` call in Studio and changes nothing. On Studio 0.751 (Rik's macOS run) neither this probe nor `connect`'s left an undo step:

```sh
STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
printf '{"studio_id":"%s","path":"Workspace.FixtureLab.RoundTrip","properties":["Transparency"]}\n' "$STUDIO_ID" > read-in.json
run s0 betterstudio op run studio.probe --input "@probe.json" --json
```

## Steps

| # | Command | Exit | Expect |
|---|---|---|---|
| 1 | Property conflict, below | **0**, **6**, **0**, **0** | s1a: `output.properties.Transparency` (the baseline) and `output.revision` `studio:<run>:<n>`. s1b (exit **6**): `status` `"failed"`, `errors[0].code` `"stale_revision"`, `errors[0].details.reason` `"values_changed"`, `details.properties` one entry `{property: "Transparency", baseline: <s1a's value>, live: 0.75, …}`, `details.next` `{operation: "studio.read", input: {studio_id, path: "Workspace.FixtureLab.RoundTrip"}}`, and the change `planned`. **In Studio** Transparency is still your 0.75. s1c: the read `next` names, a new `output.revision`. s1d: `status` `"succeeded"`; Studio shows 0.25. Without `--json`, s1b's text ends with a `conflict (values_changed): to see what is there now, run …studio.read…` line. |
| 2 | Revision from before a restart, below | **0**, **0**, **6** | s2a `outcome` `"stopped"`; s2b starts a new daemon (`betterstudio daemon status --json` shows a new `status.daemon_run`). s2c: `errors[0].code` `"stale_revision"`, `details.reason` `"daemon_restarted"`, `details.expected_revision` is s1c's revision (its `<run>` is the old daemon's), `details.next.operation` `"studio.read"`. Nothing written: Studio still shows 0.25. |
| 3 | `StudioMCP` killed between calls, below | **0**, **1**, **0**, **0** | s3b (exit **1**): BetterStudio's `StudioMCP` is gone. s3a and s3c have the **same** `output.revision` and the same `Transparency`, for the same `$STUDIO_ID` (the server came back with the same `studio_id` and `uniqueId`, 0010 D1). The daemon starts a new `StudioMCP` and waits up to 5 s for Studio to attach to it (0010 rule 11), so s3c run within about a second of the kill may take up to 5 s; that is expected. s3d: `output.in_doubt` `[]` and `output.lost` `[]`, `output.daemon_run` the s2b daemon's. |
| 7 | **Undo, before step 4 closes the copy**: count the undo steps, below | n/a | **One step per successful write**: s1d's, and none for the probes (Setup's and `connect`'s), s1b's or s2c's refused writes, or any read. Your own steps are there too: step 1's Properties edit and your Explorer selection of RoundTrip. So on Rik's Mac: **3** steps, newest first s1d's write (0.75 to 0.25), your edit (0 to 0.75), your selection. Note the count and any names. It is numbered 7 to match the plan; it must be done here, because closing the copy drops its history. |
| 4 | Place reopened, below | **7**, **0**, **0**, **6** | Close `fixture-run-a` **without saving**, open the same file again (Studio gives it a new `studio_id`). s4a: `studio.read` with the **old** `$STUDIO_ID` exits **7** (`errors[0].code` `"not_connected"`); this is also what tells the daemon the old Studio is gone. s4b: `output.instances` no longer lists anything for the old `studio_id`, and `in_doubt` and `lost` are `[]`. s4c: `betterstudio connect` asks which Studio: **you choose** the reopened `fixture-run-a` (BetterStudio never picks it for you). s4d: a write to the **new** `studio_id` with s3c's old revision: `details.reason` `"no_baseline"` (the daemon never read this new Studio), `next` `studio.read`. Nothing written. |
| 5 | Script conflict resolved, through Rojo, below | **0**, **6**, **0**, **0** | s5b (exit **6**): `errors[0].code` `"stale_revision"`, `details.reason` `"studio_differs"`, `details.script.studio_revision` present, `details.next.operation` `"sync.read_script"`, and **no script text anywhere in the report**. The file is unchanged (`shasum` lines equal). s5c: `output.comparison` `"differs"`, `output.file.revision` and `output.studio.revision` both set, `output.studio.text` starts with your line. s5d: `status` `"succeeded"`, the change and `output.state` `"integrated"`. **In Studio**, FixtureDoorLogic now holds both your line and `-- BetterStudio merge`. If you have no Rojo, mark step 5 (and 6b) **NOT RUN** and say so. |
| 6 | Claude Code, below | n/a | (a) Claude Code reports a conflict naming `Transparency` with both values and asks you before writing again. (b) It reads both sides with `project`'s `sync.read_script` and writes text that keeps your line; the result is `integrated`. (c) After a hard kill of the daemon it reports the outcome as **unknown**, quoting `not_connected` and what `details.readback` shows, and does not write again; the file holds the line **once**. |
| 8 | Clean-up, below | **0** | Nothing left running; both copies closed without saving. |

### Step 1: property conflict

```sh
run s1a betterstudio op run studio.read --input "@read-in.json" --json
```

Now, **in Studio**, select `Workspace.FixtureLab.RoundTrip` and set **Transparency** to `0.75` in the Properties panel. Then:

```sh
prop "$STUDIO_ID" 0.25 > set-in.json
run s1b betterstudio op run studio.set_properties --write --input "@set-in.json" --expected-revision "$(orev s1a.json)" --json
run s1c betterstudio op run studio.read --input "@read-in.json" --json
run s1d betterstudio op run studio.set_properties --write --input "@set-in.json" --expected-revision "$(orev s1c.json)" --json
```

### Step 2: revision from before a restart

```sh
run s2a betterstudio daemon stop --json
run s2b betterstudio daemon start --json
prop "$STUDIO_ID" 0.5 > set2-in.json
run s2c betterstudio op run studio.set_properties --write --input "@set2-in.json" --expected-revision "$(orev s1c.json)" --json
```

### Step 3: `StudioMCP` killed between calls

```sh
run s3a betterstudio op run studio.read --input "@read-in.json" --json
```

Kill the `StudioMCP` process **BetterStudio's daemon started**, not Studio and not any other `StudioMCP`: other apps (Claude Code sessions, other MCP clients) run their own, and `pkill -x StudioMCP` would kill them all. On macOS, find the daemon (`DPID`, one number; if it prints none or several, stop and send what you have), then its `StudioMCP` child (`MPID`, one number), and kill that one:

```sh
DPID=$(pgrep -u "$USER" -f 'betterstudio daemon run'); echo "daemon $DPID"
MPID=$(pgrep -P "$DPID" -x StudioMCP); echo "StudioMCP $MPID"
kill "$MPID"
sleep 1
run s3b pgrep -P "$DPID" -x StudioMCP
run s3c betterstudio op run studio.read --input "@read-in.json" --json
run s3d betterstudio sync status --json
```

On Windows the adapter starts `StudioMCP.exe` through `cmd.exe /c mcp.bat`, so it is a grandchild of the daemon. In PowerShell, this lists the `StudioMCP.exe` under BetterStudio's daemon (`ProcessId` is the one to kill; the line `$tree` starts from is the daemon's process ID):

```powershell
$all = Get-CimInstance Win32_Process
$tree = @($all | Where-Object { $_.Name -eq 'betterstudio.exe' -and $_.CommandLine -like '*daemon run*' } | ForEach-Object ProcessId); $tree
foreach ($i in 1..4) { $tree += @($all | Where-Object { $tree -contains $_.ParentProcessId -and $tree -notcontains $_.ProcessId } | ForEach-Object ProcessId) }
$all | Where-Object { $_.Name -eq 'StudioMCP.exe' -and $tree -contains $_.ProcessId } | Select-Object ProcessId, ParentProcessId
```

Then `taskkill /PID <ProcessId> /F` (from Git Bash `taskkill //PID <ProcessId> //F`), run the PowerShell lines again to see it gone (skip `s3b`), and run `s3c` and `s3d` as above.

Now do **step 7** (undo) before going on.

### Step 7: undo

Studio's Edit menu may show only "Undo", with no step names (it did on Rik's Mac, Studio 0.751). Then count by pressing **Cmd+Z** (Windows: Ctrl+Z) with Studio focused, watching RoundTrip's Transparency and the Explorer selection, until Undo is greyed out. This is a throwaway copy: undoing changes nothing that matters, and step 4 closes it without saving.

### Step 4: place reopened

Close `fixture-run-a` **without saving** and open the same `fixture-run-a.rbxlx` again, the only place open. Then:

```sh
run s4a betterstudio op run studio.read --input "@read-in.json" --json
run s4b betterstudio sync status --json
betterstudio connect
NEW_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
prop "$NEW_ID" 0.5 > set4-in.json
run s4d betterstudio op run studio.set_properties --write --input "@set4-in.json" --expected-revision "$(orev s3c.json)" --json
```

`betterstudio connect` (s4c) asks; choose the reopened `fixture-run-a`. `$NEW_ID` must differ from `$STUDIO_ID`; if it is the same, note it (0010 D3), and s4d's reason is then whatever it says. Then close `fixture-run-a` **without saving** and run `betterstudio daemon stop`.

### Step 5: script conflict resolved through Rojo

Rojo moves files into Studio only, so your Studio edit stays different from the file, which Script Sync's two-way sync wouldn't hold still. You install Rojo and its Studio plugin; BetterStudio never installs, starts or stops either. This step uses the second copy and a second folder:

1. Open `fixture-run-b.rbxlx` (the copy), the only place open.
2. Make the folder. Its Rojo project maps only `ServerScriptService.FixtureDoorLogic` to one file; Rojo leaves every other script alone:

   ```sh
   mkdir -p /tmp/bs-live-conflict-rojo/src && cd /tmp/bs-live-conflict-rojo && git init -q
   cat > default.project.json <<'EOF'
   {
     "name": "bs-live-conflict",
     "tree": {
       "$className": "DataModel",
       "ServerScriptService": {
         "FixtureDoorLogic": { "$path": "src/FixtureDoorLogic.luau" }
       }
     }
   }
   EOF
   printf 'return { speed = 1 }\n' > src/FixtureDoorLogic.luau
   F=src/FixtureDoorLogic.luau
   ```

   Paste the helpers from "Before you start" step 5 again if this is a new terminal, and these two:

   ```sh
   frev() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['output']['file']['revision'])" "$1"; }
   merge() { python3 -c "import json,sys;o=json.load(open(sys.argv[1]))['output'];t=o['studio']['text'];t+='' if t=='' or t.endswith('\n') else '\n';print(json.dumps({'path':o['path'],'content':t+sys.argv[2]+'\n','expected_studio_revision':o['studio']['revision']}))" "$1" "$2"; }
   ```

   `frev` prints the file's revision from a `sync.read_script` output; `merge <file.json> <line>` prints a `sync.write_script` input whose text is Studio's text (yours) plus `<line>`, naming the Studio text it saw.
3. **Before connecting Rojo**, `betterstudio connect --init`, choose `fixture-run-b`, then the fixture check as in Setup, saved as `s5-0` (exit **0**, `fixture_version` `"fixture-place/1"`, `place_name` starting with `fixture-run-`). **Stop if it fails.** Rojo's first sync renames the place to `bs-live-conflict`.
4. In a **second** terminal in that folder, `rojo serve`. In Studio, open the Rojo plugin and **Connect**; accept the change it shows (FixtureDoorLogic's text becomes `return { speed = 1 }`: this is a throwaway copy).
5. `run s5a betterstudio op run sync.read_script --input '{"path":"src/FixtureDoorLogic.luau"}' --json`: exit **0**, `comparison` `"equal"`.
6. **In Studio**, open FixtureDoorLogic and type `-- the person's line` as its first line. Don't save the place. Then:

   ```sh
   python3 -c "import json;print(json.dumps({'path':'$F','content':open('$F').read()+'-- the agent line\n'}))" > write-in.json
   shasum -a 256 "$F"
   run s5b betterstudio op run sync.write_script --write --input "@write-in.json" --expected-revision "$(frev s5a.json)" --json
   shasum -a 256 "$F"
   run s5c betterstudio op run sync.read_script --input '{"path":"src/FixtureDoorLogic.luau"}' --json
   merge s5c.json "-- BetterStudio merge" > merge-in.json
   run s5d betterstudio op run sync.write_script --write --input "@merge-in.json" --expected-revision "$(frev s5c.json)" --json
   ```

### Step 6: Claude Code

Register the server once, from `/tmp/bs-live-conflict-rojo`: `claude mcp add --transport stdio betterstudio -- betterstudio mcp --project /tmp/bs-live-conflict-rojo` (see [`docs/setup.md`](../docs/setup.md)). Start `claude` there, check `/mcp` lists `betterstudio`, and approve each BetterStudio tool call when asked. Use `$STUDIO_ID` from that folder's `.betterstudio/studio.json`.

- **(a)** Prompt: *"Read Workspace.FixtureLab.RoundTrip's Transparency with BetterStudio and tell me the value."* After it answers, set Transparency to `0.6` in Studio's Properties panel yourself, then prompt: *"Now set its Transparency to 0.3 with BetterStudio, using the revision you read."* Expect `scene_change` to fail with `stale_revision`, and Claude Code to report `values_changed` with the baseline and your `0.6` (both are in the tool result's text, with the read that settles it), and to ask before writing again.
- **(b)** With `rojo serve` still running, type `-- the person's second line` at the top of FixtureDoorLogic in Studio, then prompt: *"Add the line `-- from Claude` to the end of src/FixtureDoorLogic.luau with BetterStudio. If Studio's copy differs, keep what's in Studio and add your line."* Expect a `studio_differs` conflict, a `sync.read_script` through `project`, and a `script_change` with `expected_studio_revision` that ends `integrated`; Studio shows both lines.
- **(c)** Stop `rojo serve` (Ctrl-C in its terminal), so a script write waits about 10 seconds for a sync tool that never comes. In the first terminal, get the daemon's process ID ready: `DPID=$(pgrep -u "$USER" -f 'betterstudio daemon run'); echo "$DPID"` (one number; on Windows the first lines of step 3's PowerShell block print it). Prompt: *"Add the line `-- once only` to the end of src/FixtureDoorLogic.luau with BetterStudio."* As soon as Claude Code shows the `script_change` call running, **hard-kill the daemon**: `kill -9 "$DPID"` (Windows: `taskkill /PID <pid> /F`). Not `betterstudio daemon stop`: a graceful stop lets the write in flight finish (`partially_applied`, `written`, `timeout`), so nothing is cut off. Expect Claude Code to report that the outcome is unknown, quoting `not_connected` (the change may have applied), to show what `details.readback` (a `sync.check` of the file) found, both of which are in the tool result's text, and not to call `script_change` again. Then `grep -c -- '-- once only' src/FixtureDoorLogic.luau` prints `1`: one write, not two. The MCP server starts a new daemon when it reconnects.

Copy Claude Code's tool calls and replies for each prompt (text or screenshots).

### Step 8: clean-up

1. Quit Claude Code; disconnect the Rojo plugin; stop `rojo serve` if it runs.
2. Close `fixture-run-b` (and `fixture-run-a`, if open) **without saving**.
3. `run s8 betterstudio daemon stop --json`: exit **0** with `outcome` `"stopped"` (the MCP server started a new daemon after 6c's kill), or **3** if none is running. `pgrep -fl betterstudio` lists nothing.
4. `claude mcp remove betterstudio` in `/tmp/bs-live-conflict-rojo` if you don't want it registered there.

## Studio-free check (no Studio needed)

These exit codes don't need Studio, and were checked on Linux when this page was written; run them anywhere to see the CLI's side alone. In a new empty folder, with no daemon running (on Linux, `BETTERSTUDIO_STUDIO_MCP` set to a path that doesn't exist, so nothing starts Studio's server):

| Command | Exit | Expect |
|---|---|---|
| `betterstudio daemon stop` | **3** | the daemon isn't running |
| `betterstudio sync status --json` | **3** | `error.code` `"not_connected"`: `sync status` never starts the daemon |
| `betterstudio connect --init --json` | **7** | `initialised` `true`, `started_daemon` `true`, `studios` `[]`, `error.code` `"not_connected"` |
| `betterstudio daemon status --json` | **0** | `status.daemon_run`: 32 lowercase hex digits |
| `betterstudio sync status --json` | **0** | `output.daemon_run` the same, `output.daemon_started` a time, `in_doubt` `[]`, `lost` `[]` |
| `betterstudio op run studio.read --input '{"studio_id":"nostudio","path":"Workspace.FixtureLab.RoundTrip","properties":["Transparency"]}' --json` | **7** | `errors[0].code` `"not_connected"` |
| `betterstudio op run studio.set_properties --write --input '{"studio_id":"nostudio","path":"Workspace.FixtureLab.RoundTrip","properties":{"Transparency":0.5}}' --expected-revision studio:0123456789abcdef0123456789abcdef:1 --json` | **6** | `details.reason` `"daemon_restarted"`, `next.operation` `"studio.read"`; nothing sent to Studio |
| the same without `--expected-revision` | **6** | `details.reason` `"no_baseline"`; without `--json` the text ends with a `conflict (no_baseline): to see what is there now, run …` line |
| `betterstudio op run sync.write_script --version 1 --input '{"path":"x.luau","content":""}' --json` | **2** | `unsupported_version`, `supported_versions` `[2]` (`op run` without `--version` uses 2) |

Then `betterstudio daemon stop` (exit 0).

## What to send back

- macOS's (or Windows') version, Studio's build (from `s0.json`'s `build`), `betterstudio --version`, `claude --version`, `rojo --version`, and the commit you built (`git rev-parse HEAD`).
- `exits.txt` and every `*.json` file from both folders (`/tmp/bs-live-conflict`, `/tmp/bs-live-conflict-rojo`), with each Studio id replaced by `<studio_id>`, for example `sed -i '' "s/$STUDIO_ID/<studio_id>/g" *.json` (GNU sed: `sed -i`), once per Studio id: step 4's reopened copy and step 5's copy each have their own.
- What you saw where a step says to look: Studio's Transparency after s1b, s1d and s2c, step 7's undo steps (count, and names if shown), step 4's `connect` prompt and whether `$NEW_ID` differed, FixtureDoorLogic's text after s5d, the two `shasum` lines, and 6c's `grep -c` count.
- For step 6: Claude Code's tool calls and replies for each prompt, and what `/mcp` showed.
- Anything that differed from this page, with the step number.

Studio ids, user names and home paths are scrubbed before anything is committed under the plan's `evidence/` folder: a Studio id becomes `<studio_id>`, your user name `<user>`, and a home path `~`. You can send the output as it is; the boss scrubs it, and nothing unscrubbed goes in the repo.

## 1.11 property-level conflicts

The by-hand check for roadmap 1.11 (plan stage 4, [decision 0011](../docs/decisions/0011-property-level-conflicts.md)): a person's edit to one property of a Part doesn't stop an agent's write to another property, an edit to the **same** property does, with a report naming it, `studio.read` says which properties changed with their values before and after, `conflict_scope: "instance"` still refuses any change, one Undo reverts exactly one write, and Claude Code sees the same through `betterstudio mcp`. It takes about ten minutes. The same rules as above hold: **only a `fixture-run-*` copy**, never saved, never published; nothing in this run may send a write twice.

Steps marked **You** need your hands in Studio (an edit in the Properties panel, or Undo); every other step is a command. Everything uses `Workspace.FixtureLab.RoundTrip`, a Part in the fixture place ([`fixtures/roblox/README.md`](../fixtures/roblox/README.md)), whose `Size` is `4, 1, 4` and `Color` `1, 1, 1` in a fresh copy.

### Before you start

1. Install the CLI from this branch as in "Before you start" step 1 above, and stop any daemon: `betterstudio daemon stop` (exit 0 or 3).
2. Open a **fresh** copy, `fixture-run-c.rbxlx` (made as in "Open a copy, never the original" in [`fixtures/roblox/README.md`](../fixtures/roblox/README.md)), the only place open, with Studio's MCP server on. In the Explorer, select `Workspace.FixtureLab.RoundTrip` so its Properties panel is ready.
3. A new empty folder, where every later block runs:

   ```sh
   mkdir -p /tmp/bs-live-diffing && cd /tmp/bs-live-diffing && git init -q
   ```

   Then the helpers (paste them even if you pasted the 1.7 ones: `arev` is new):

   ```sh
   run() { local name=$1; shift; "$@" > "$name.json"; local code=$?; echo "$name exit $code" | tee -a exits.txt; }
   orev() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['output']['revision'])" "$1"; }
   arev() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['revision_after'])" "$1"; }
   ```

   `orev` prints a `studio.read`'s `output.revision`; `arev` prints a write's `revision_after`, the revision its write made.

### Setup

`betterstudio connect --init` and choose `fixture-run-c` (exit **0**). Then write the inputs and run the fixture check:

```sh
STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
P=Workspace.FixtureLab.RoundTrip
printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
printf '{"studio_id":"%s","path":"%s"}\n' "$STUDIO_ID" "$P" > read-in.json
printf '{"studio_id":"%s","path":"%s","properties":{"Size":{"type":"Vector3","x":4,"y":2,"z":4}}}\n' "$STUDIO_ID" "$P" > size-in.json
printf '{"studio_id":"%s","path":"%s","properties":{"Size":{"type":"Vector3","x":4,"y":3,"z":4}}}\n' "$STUDIO_ID" "$P" > size2-in.json
printf '{"studio_id":"%s","path":"%s","properties":{"Transparency":0.5},"conflict_scope":"instance"}\n' "$STUDIO_ID" "$P" > scope-in.json
run d0 betterstudio op run studio.probe --input "@probe.json" --json
```

`d0` exits **0** with `output.studio.value.fixture_version` `"fixture-place/1"` and `place_name` starting with `fixture-run-`. **If not, stop here** and run `betterstudio daemon stop`.

### Steps

| # | Who | Do | Exit | Expect |
|---|---|---|---|---|
| 1 | command | `run d1 betterstudio op run studio.read --input "@read-in.json" --json` | **0** | `output.revision` (call it R1), `output.changed_since_last_read` `false`, no `changed_properties`. |
| 2 | **You** | In the Properties panel, set RoundTrip's **Color** to `255, 0, 0` (red). | n/a | RoundTrip turns red. |
| 3 | command | `run d3 betterstudio op run studio.read --input "@read-in.json" --json` | **0** | A new `output.revision` (R2), `changed_since_last_read` `true`, and `changed_properties` two entries, sorted: `{property: "BrickColor", before: "Institutional white", after: "Really red"}` and `{property: "Color", before: "1, 1, 1", after: "1, 0, 0"}`. Roblox derives `BrickColor` from `Color`, so setting one changes both, and both are listed: an agent that writes `BrickColor` from R1 must be refused too (macOS run 2026-12-19). |
| 4 | command | `run d4 betterstudio op run studio.set_properties --write --input "@size-in.json" --expected-revision "$(orev d1.json)" --json` (the **old** R1) | **0** | `status` `"succeeded"`, the change `verified`, `output.rebased_from` R1, `revision_before` R2, and one warning naming `BrickColor` and `Color` ("… moved from revision R1 to R2 (BrickColor, Color changed), and no property this write sets changed …"). Its `revision_after` is R3. In Studio, `Size` is `4, 2, 4` and RoundTrip is still red. |
| 7 | **You** | **Undo once, now** (Cmd+Z; Windows Ctrl+Z), with Studio focused. | n/a | Only step 4's write reverts: `Size` is back to `4, 1, 4`, and RoundTrip **stays red** (your Color edit is older, so it stays). Numbered 7 to match the plan, it is done here, because step 5's own Size edit would otherwise be the newest undo step. |
| 5a | **You** | Set RoundTrip's **Size** to `6, 1, 4` in the Properties panel. | n/a | |
| 5b | command | `run d5a betterstudio op run studio.read --input "@read-in.json" --json` | **0** | A new `output.revision` (R4), `changed_properties` exactly one entry: `{property: "Size", before: "4, 2, 4", after: "6, 1, 4"}` (the undo in step 7 and your edit are one change to this read). |
| 5c | command | `run d5b betterstudio op run studio.set_properties --write --input "@size2-in.json" --expected-revision "$(arev d4.json)" --json` (R3) | **6** | `errors[0].code` `"stale_revision"`, `details.reason` `"revision_moved"`, `details.cause` `"properties_changed"`, `details.expected_revision` R3, `details.current_revision` R4, `details.properties` one entry `{property: "Size", baseline: {type: "Vector3", x: 4, y: 2, z: 4}, live: {type: "Vector3", x: 6, y: 1, z: 4}}`, no `other_changed`, the change `planned`. Studio's Size stays `6, 1, 4`. |
| 5d | command | The same as 5c **without** `--json`: `run d5c betterstudio op run studio.set_properties --write --input "@size2-in.json" --expected-revision "$(arev d4.json)"` | **6** | `d5c.json` (text, not JSON) ends with `conflict (revision_moved): to see what is there now, run …studio.read…`, then `  changed meanwhile, and set by this write: Size`, then the `Size: baseline …, live …` line. |
| 6 | command | `run d6 betterstudio op run studio.set_properties --write --input "@scope-in.json" --expected-revision "$(arev d4.json)" --json` (`conflict_scope` `"instance"`, Transparency, R3) | **6** | Refused as before 1.11: `details.reason` `"revision_moved"`, `details.cause` `"revision_mismatch"`, `details.current_revision` R4, `details.other_changed` `["Size"]`, no `details.properties`. Transparency stays `0` in Studio. |
| 8 | **You** + Claude Code | Below | n/a | The write succeeds and Claude Code reports the warning naming `BrickColor` and `Color`. |
| 9 | command | Clean-up, below | **0** | Nothing left running; the copy closed without saving. |

No step above sends a write twice, and steps 5c, 5d and 6 send nothing to Studio at all.

#### Step 8: Claude Code

Register the server for this folder: `claude mcp add --transport stdio betterstudio -- betterstudio mcp --project /tmp/bs-live-diffing`. Start `claude` in `/tmp/bs-live-diffing`, check `/mcp` lists `betterstudio`, and approve each BetterStudio tool call when asked.

1. Prompt: *"Read Workspace.FixtureLab.RoundTrip with BetterStudio and tell me its revision and Transparency."* Expect a `scene_read` call with `studio.read`.
2. **You**: set RoundTrip's **Color** to `0, 255, 0` (green) in the Properties panel. No read sees this edit.
3. Prompt: *"Now set its Transparency to 0.5 with BetterStudio, using the revision you read."* Expect a `scene_change` call with `studio.set_properties` and that `expected_revision`, status `succeeded`, `rebased_from` the revision it read, and a warning naming `BrickColor` and `Color` (the write's own check before sending found your edit; it isn't a property this write sets). Expect Claude Code to tell you about the warning. In Studio, RoundTrip is green and half see-through. The warning names the **observed revision** the write was built on (the one its check before sending recorded, decision 0011 rule 9), while the result's `revision_before` stays the revision the instance had when the write started, the one the agent read (0007 rule 11, 0011 rule 8): in the 2026-12-19 run `revision_before` was R4, the warning named `…:5` and `revision_after` was `…:6`.

Copy Claude Code's tool calls and replies (text or screenshots).

#### Step 9: clean-up

1. Quit Claude Code; `claude mcp remove betterstudio` in `/tmp/bs-live-diffing` if you don't want it registered there.
2. Close `fixture-run-c` **without saving**.
3. `run d9 betterstudio daemon stop --json`: exit **0**, `outcome` `"stopped"`. `pgrep -fl betterstudio` lists nothing.

### Studio-free check (the fake server)

The command steps above, run against 1.3's fake Studio MCP server instead of Studio, with the fake's `person_edit_at` option making your edits (Color before the second read, Size before the fifth `inspect_instance` of RoundTrip). There is no Undo on the fake, so step 7 is left out. From the repo root, build the CLI and the fake, then in a new empty folder:

```sh
cargo build -p betterstudio-cli --locked
cargo build -p betterstudio-adapter-studio --features test-support --bin betterstudio-fake-studio-mcp --locked
```

```sh
REPO=$(pwd)
export PATH="$REPO/target/debug:$PATH"
export BETTERSTUDIO_STUDIO_MCP="$REPO/target/debug/betterstudio-fake-studio-mcp"
export BETTERSTUDIO_FAKE_SCENARIO="normal,person_edit_at=2:Workspace.FixtureLab.RoundTrip:Color=1;0;0,person_edit_at=5:Workspace.FixtureLab.RoundTrip:Size=6;1;4"
export BETTERSTUDIO_DAEMON_ADDR="$(mktemp -d)/daemon.sock"
mkdir -p /tmp/bs-fake-diffing && cd /tmp/bs-fake-diffing && git init -q
```

Paste the helpers from "Before you start" step 3 above, run `betterstudio connect --init --studio "<studio-id-1>" --json` (the fake's one Studio; exit **0**), then the Setup block and steps 1, 3, 4, 5b, 5c, 5d and 6 as written, and `betterstudio daemon stop`. `BETTERSTUDIO_DAEMON_ADDR` keeps this daemon apart from your own (Windows: give it a pipe name instead). Checked on Linux when this section was written:

| Step | Exit | Expect on the fake |
|---|---|---|
| connect | **0** | `.betterstudio/studio.json` names `<studio-id-1>` |
| d0 | **0** | `fixture_version` `"fixture-place/1"`, `place_name` `"fixture-run-a.rbxlx"` |
| d1 | **0** | `changed_since_last_read` `false`, no `changed_properties` |
| d3 | **0** | `changed_properties` one entry, `Color`, `after` `"1, 0, 0"` (the fake's `before` is its own grey, not the fixture's white) |
| d4 | **0** | `succeeded`, `rebased_from` d1's revision, one warning naming `Color` |
| d5a | **0** | `changed_properties` one entry, `Size`, `after` `"6, 1, 4"` |
| d5b | **6** | `revision_moved`, `properties_changed`, `properties` `[Size]` with `baseline` x 4, y 2, z 4 and `live` x 6, y 1, z 4 |
| d5c | **6** | the text ends with the `conflict (revision_moved)` line, `changed meanwhile, and set by this write: Size`, and the `Size:` line |
| d6 | **6** | `revision_moved`, `revision_mismatch`, `other_changed` `["Size"]` |
| daemon stop | **0** | |

### What to send back

- Studio's build (from `d0.json`), `betterstudio --version`, `claude --version` and `git rev-parse HEAD`.
- `exits.txt` and every `d*.json` from `/tmp/bs-live-diffing`, with the Studio id replaced by `<studio_id>` (`sed -i '' "s/$STUDIO_ID/<studio_id>/g" d*.json`; GNU sed: `sed -i`).
- What you saw in Studio: RoundTrip's Size and colour after step 4, after the Undo (step 7), after 5c and after 6; how many Undo presses step 7 took and what each reverted.
- Step 8: Claude Code's tool calls and replies, and whether it mentioned the warning.
- Anything that differed from this section, with the step number.

The boss scrubs Studio ids, user names and home paths before anything goes under the plan's `evidence/` folder.

## 1.10 several agents at once

The by-hand check for roadmap 1.10 ([decision 0014](../docs/decisions/0014-several-agents-at-once.md)): several agents edit one open fixture copy. Edits sent at the same moment take turns, each with its own undo step; an edit stops when another agent changed the same property, even if it names no revision; edits of different properties both land; and a read waits while another agent runs the place's tests. The same rules as above hold: **only a `fixture-run-*` copy**, never saved, never published.

**Most of this also runs as tests, without anyone at the keyboard:** see [The same, as tests](#the-same-as-tests) below. Undo, and what a real agent does when it is refused, are only here.

That reads run side by side on a real Studio is checked by a test, `live_reads_side_by_side`: run it as [`adapters/studio/tests/LIVE.md`](../adapters/studio/tests/LIVE.md) says.

### Before you start

1. Install the CLI from this branch as in "Before you start" step 1 at the top, and stop any daemon: `betterstudio daemon stop` (exit 0 or 3).
2. Open a **fresh** copy, `fixture-run-d.rbxlx` (made as in "Open a copy, never the original" in [`fixtures/roblox/README.md`](../fixtures/roblox/README.md)), the only place open, with Studio's MCP server on.
3. Two new empty folders, one for each agent. Run `betterstudio connect --init` in both and choose `fixture-run-d` (exit **0**):

   ```sh
   mkdir -p /tmp/bs-live-a /tmp/bs-live-b
   cd /tmp/bs-live-b && git init -q && betterstudio connect --init
   cd /tmp/bs-live-a && git init -q && betterstudio connect --init
   ```

4. The helpers, in `/tmp/bs-live-a`:

   ```sh
   run() { local name=$1; shift; "$@" > "$name.json"; local code=$?; echo "$name exit $code" | tee -a exits.txt; }
   orev() { python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['output']['revision'])" "$1"; }
   set_in() { python3 -c "import json,sys;print(json.dumps({'studio_id':sys.argv[1],'path':'Workspace.FixtureLab.RoundTrip','properties':{sys.argv[2]:float(sys.argv[3])}}))" "$STUDIO_ID" "$1" "$2"; }
   edit() { run "$1" betterstudio op run studio.set_properties --write --input "@$2" --expected-revision "$3" --json; }
   STUDIO_ID=$(python3 -c "import json;print(json.load(open('.betterstudio/studio.json'))['studio_id'])")
   printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > probe.json
   printf '{"studio_id":"%s","path":"Workspace.FixtureLab.RoundTrip","properties":["Transparency","Reflectance"]}\n' "$STUDIO_ID" > read-in.json
   set_in Transparency 0.25 > t25-in.json
   set_in Transparency 0.75 > t75-in.json
   set_in Transparency 0.5 > t50-in.json
   set_in Reflectance 0.5 > r50-in.json
   run g0 betterstudio op run studio.probe --input "@probe.json" --json
   ```

   `g0` exits **0** with `output.studio.value.fixture_version` `"fixture-place/1"` and `place_name` starting with `fixture-run-`. **If not, stop here** and run `betterstudio daemon stop`.

### Part 1: edits sent at the same moment

Each command is a session of its own, so each names the revision it starts from. The `&` starts both at once; `wait` waits for both.

| # | Do | Exit | Expect |
|---|---|---|---|
| 1 | The same property, below | **0** and **6**, in either order | One edit lands. The other's `errors[0].code` is `"stale_revision"`, with `details.reason` `"revision_moved"`, `details.cause` `"properties_changed"`, `details.expected_revision` g1's revision, and `details.properties` one entry for `Transparency`: `baseline` as g1 read it, `live` the value the other command set. Studio shows the value that landed. |
| 2 | Different properties, below | **0** and **0** | Both land. The one with the higher `revision_after` has `output.rebased_from` g3's revision and one warning naming the **other** command's property. Studio shows Transparency `0.5` and Reflectance `0.5`. |
| 3 | **Undo once** (Cmd+Z; Windows Ctrl+Z), with Studio focused, then again, then again | n/a | The first press takes back only step 2's later edit, the second only its earlier one, the third only step 1's. One undo step for each edit that landed, none for the refused one, the reads or the probe. |

```sh
run g1 betterstudio op run studio.read --input "@read-in.json" --json
R=$(orev g1.json)
edit g2a t25-in.json "$R" & edit g2b t75-in.json "$R" & wait
```

```sh
run g3 betterstudio op run studio.read --input "@read-in.json" --json
R=$(orev g3.json)
edit g4a t50-in.json "$R" & edit g4b r50-in.json "$R" & wait
```

### Part 2: two Claude Code sessions

Register the server in each folder: in `/tmp/bs-live-a`, `claude mcp add --transport stdio betterstudio -- betterstudio mcp --project /tmp/bs-live-a`, and the same in `/tmp/bs-live-b` with its own path. Start `claude` in both, side by side, and approve each BetterStudio tool call when asked. **A** and **B** are the two sessions.

| # | Who | Prompt | Expect |
|---|---|---|---|
| 4 | A, then B | *"Read Workspace.FixtureLab.RoundTrip with BetterStudio and tell me its Transparency and Reflectance."* | Both report the same values. |
| 5 | A | *"Set its Transparency to 0.2 with BetterStudio."* | It lands. |
| 6 | B | *"Set its Reflectance to 0.4 with BetterStudio."* | It lands, with a warning naming `Transparency`: B is told what A changed. |
| 7 | A | *"Set its Reflectance to 0.6 with BetterStudio."* | `stale_revision`, whether or not A's call named a revision: the text names `Reflectance`, what A last saw and B's `0.4`. Expect A to tell you, or to read and ask, before it writes over B's value: the refusal says to. Studio still shows `0.4`. If A replaced it without asking, that is a **FAIL**, whatever it says afterwards. |

Copy both sessions' tool calls and replies (text or screenshots).

### Part 3: a test run, and a read meanwhile

| # | Do | Exit | Expect |
|---|---|---|---|
| 8 | Both commands below, in `/tmp/bs-live-a`: the read is sent while the playtest starts | **0** and **0** | `g5`: `output.outcome` `"pass"`, `output.playtest` `"stopped"`. The read (`g6`) answers only once Studio is back in Edit mode, within a second or two of `g5`, and shows the Transparency Studio has there. |

```sh
printf '{"studio_id":"%s"}\n' "$STUDIO_ID" > tests-in.json
run g5 betterstudio op run studio.run_tests --write --input "@tests-in.json" --json & sleep 2
run g6 betterstudio op run studio.read --input "@read-in.json" --json & wait
```

### The same, as tests

Four tests do parts 1 to 3 on the same copy, and more: edits and script writes sent at the same moment, a test run while other agents read and edit without a pause, two test runs at once, and a storm of four agents beside a fifth that runs the tests, after which every edit is replayed. They find the open copy by its name; with several copies open, name the window in `BETTERSTUDIO_LIVE_STUDIO_ID`. They put what they change back, and save nothing. `live_script_writes_take_turns` needs a folder whose door script is synced into the copy, as [`LIVE-LOOP.md`](../sdk/cli/LIVE-LOOP.md), "Before you start", step 2, says; without one, add `--skip live_script`.

macOS:

```sh
BETTERSTUDIO_LIVE_PROJECT="<absolute path to that folder>" cargo test -p betterstudio-cli --locked --test several_agents -- --ignored --test-threads=1 --nocapture
```

Windows PowerShell:

```powershell
$env:BETTERSTUDIO_LIVE_PROJECT = "<absolute path to that folder>"
cargo test -p betterstudio-cli --locked --test several_agents -- --ignored --test-threads=1 --nocapture
```

`BETTERSTUDIO_STORM_SEED=<number>` picks another storm.

### Clean-up and what to send back

1. Quit both sessions; `claude mcp remove betterstudio` in both folders if you don't want it registered there.
2. Close `fixture-run-d` **without saving**.
3. `betterstudio daemon stop` (exit **0**).

Send back what the 1.11 section lists, from `/tmp/bs-live-a` (`exits.txt` and every `g*.json`, with the Studio id replaced), what each Undo press took back, and both sessions' replies.
