# BetterStudio live check (roadmap 1.4 / 1.5): macOS run

Run: 2026-12-15, `sdk/cli/LIVE.md`, branch `rik/1.4-1.5-front-doors` from `origin/claude/project-thread-8yobo0`.
Scrubbed by the boss: Studio id → `<studio-id-1>`, project id → `<project-id>`, home path → `~`.

## Environment

- OS: macOS 27.2.1 (BuildVersion 26B131), arm64
- Studio build (from step 3's `build`): `0.750.0.7502041`
- Studio MCP server: `RobloxStudio` `1.0.0`
- `betterstudio --version`: `betterstudio 0.0.0`
- `claude --version`: `2.1.346 (Claude Code)`
- Branch commit (`git rev-parse HEAD`): `035ea794eb75183e0b88f930f8e1201790d20c66`
- Fixture copy: `~/fixture-run-a.rbxlx`, opened via File > Open from File; it was the only place open, and Studio's MCP server was on
- Throwaway folder: `/tmp/bs-live` (resolves to `/private/tmp/bs-live`)

## Step 1: `betterstudio doctor --json`, then `betterstudio daemon status`

```
$ betterstudio doctor --json
{"betterstudio_version":"0.0.0","project":"/private/tmp/bs-live","side_effects":"read_only","checks":[{"name":"cli_version","state":"ok","reason":"betterstudio 0.0.0"},{"name":"daemon","state":"not_ready","reason":"the daemon isn't running: run `betterstudio connect` (or `betterstudio daemon start`)"},{"name":"versions","state":"not_ready","reason":"not checked: the daemon isn't running"},{"name":"project","state":"failed","reason":"the folder isn't a BetterStudio project yet: run `betterstudio connect --init` (it writes only .betterstudio/)"},{"name":"roots_outside_project","state":"not_ready","reason":"not checked: the project file isn't valid"},{"name":"studio_choice","state":"not_ready","reason":"no Studio is chosen for this project: run `betterstudio connect`"},{"name":"studio_server","state":"not_ready","reason":"not checked: the daemon isn't running"},{"name":"studio_contract","state":"not_ready","reason":"not checked: the daemon isn't running"},{"name":"studio_instances","state":"not_ready","reason":"not checked: the daemon isn't running"},{"name":"operations","state":"not_ready","reason":"not checked: the daemon isn't running"}],"operations":[]}
exit: 8

$ betterstudio daemon status
The BetterStudio daemon isn't running.
exit: 3
```

## Step 2: `betterstudio connect --init`

Transcribed from the Terminal window: this step wasn't logged to a file.

```
Initialised BetterStudio here: wrote .betterstudio/ (Git ignores it).
Started the BetterStudio daemon 0.0.0 (stop it with `betterstudio daemon stop`).
Project max access: read_write.
Agents can reach only this folder.
Open Studios:
  1. <studio-id-1>  fixture-run-a.rbxlx
Which Studio should BetterStudio talk to? [1-1] 1
Probing Studio <studio-id-1> (this adds one undo waypoint in that Studio)...
Chose Studio <studio-id-1> (fixture-run-a.rbxlx); remembered in .betterstudio/studio.json.
Operations:
  studio.probe            ready
  studio.read             ready
  studio.set_properties   ready
Run `betterstudio doctor` any time to see what's ready.
exit: 0
```

## Step 3: fixture check (`studio.probe` with `studio_id`)

```
$ betterstudio op run studio.probe --input @probe.json --json
{"envelope_version":1,"operation":{"name":"studio.probe","version":1},"status":"succeeded","dry_run":false,"acknowledgement":"none","changes":[],"output":{"contract":{"value":{"disabled":[],"tools":[{"description_changed":false,"status":"matches","tool":"list_roblox_studios"},{"description_changed":false,"status":"matches","tool":"get_studio_state"},{"description_changed":false,"status":"matches","tool":"search_game_tree"},{"description_changed":false,"status":"matches","tool":"inspect_instance"},{"description_changed":false,"status":"matches","tool":"execute_luau"},{"description_changed":false,"status":"matches","tool":"script_read"},{"description_changed":false,"status":"matches","tool":"start_stop_play"},{"description_changed":false,"status":"matches","tool":"get_console_output"},{"description_changed":false,"status":"matches","tool":"screen_capture"}]}},"instances":{"value":[{"mode":"Edit","name":"fixture-run-a.rbxlx","state":"ready","studio_id":"<studio-id-1>"}]},"operations":[{"operation":"studio.probe","status":"ready"},{"operation":"studio.read","status":"ready"},{"operation":"studio.set_properties","status":"ready"}],"server":{"value":{"name":"RobloxStudio","version":"1.0.0"}},"studio":{"value":{"build":"0.750.0.7502041","fixture_version":"fixture-place/1","is_edit":true,"place_name":"fixture-run-a.rbxlx","studio_id":"<studio-id-1>"}}},"warnings":[],"evidence_ids":[],"errors":[]}
exit: 0
```

## Step 4: `betterstudio doctor --json`

```
$ betterstudio doctor --json
{"betterstudio_version":"0.0.0","project":"/private/tmp/bs-live","side_effects":"read_only","checks":[{"name":"cli_version","state":"ok","reason":"betterstudio 0.0.0"},{"name":"daemon","state":"ok","reason":"the daemon 0.0.0 is running"},{"name":"versions","state":"ok","reason":"protocol and envelope versions match this build","details":{"daemon_version":"0.0.0","envelope_version":1,"protocol_version":1}},{"name":"project","state":"ok","reason":"a BetterStudio project; this session's access is read_only","details":{"access":"read_only","project":"<project-id>"}},{"name":"roots_outside_project","state":"ok","reason":"agents reach only the project folder","details":[]},{"name":"studio_choice","state":"ok","reason":"the remembered Studio <studio-id-1> is open","details":{"format_version":1,"place_name":"fixture-run-a.rbxlx","studio_id":"<studio-id-1>","studio_name":"fixture-run-a.rbxlx"}},{"name":"studio_server","state":"ok","reason":"Studio's MCP server answers","details":{"name":"RobloxStudio","version":"1.0.0"}},{"name":"studio_contract","state":"ok","reason":"Studio's tools match what BetterStudio was built against"},{"name":"studio_instances","state":"ok","reason":"1 Studio(s) open","details":[{"mode":"Edit","name":"fixture-run-a.rbxlx","state":"ready","studio_id":"<studio-id-1>"}]},{"name":"operations","state":"ok","reason":"every operation is ready"},{"name":"operations_outside_mcp","state":"ok","reason":"not offered to MCP clients (CLI only): daemon.shutdown","details":["daemon.shutdown"]}],"operations":[{"operation":"daemon.operations","status":"ready"},{"operation":"daemon.shutdown","status":"ready"},{"operation":"daemon.status","status":"ready"},{"operation":"project.info","status":"ready"},{"operation":"studio.probe","status":"ready"},{"operation":"studio.read","status":"ready"},{"operation":"studio.set_properties","status":"ready"},{"operation":"sync.status","status":"ready"}]}
exit: 0
```

## Step 5a: `studio.read`

```
$ betterstudio op run studio.read --input @read.json --json
{"envelope_version":1,"operation":{"name":"studio.read","version":1},"status":"succeeded","dry_run":false,"acknowledgement":"none","changes":[],"output":{"changed_since_last_read":false,"class_name":"Part","path":"Workspace.FixtureLab.RoundTrip","properties":{"Anchored":true,"Archivable":true,"AssemblyAngularVelocity":"0, 0, 0","AssemblyLinearVelocity":"0, 0, 0","AudioCanCollide":true,"BackSurface":"Enum.SurfaceType.Smooth","BottomSurface":"Enum.SurfaceType.Inlet","BrickColor":"Institutional white","CFrame.Position":"0, 0.5, -20","CFrame.Rotation":"1, 0, 0, 0, 1, 0, 0, 0, 1","CanCollide":true,"CanQuery":true,"CanTouch":true,"Capabilities":"","CastShadow":true,"CollisionGroup":"Default","Color":"1, 1, 1","EnableFluidForces":true,"FrontSurface":"Enum.SurfaceType.Smooth","LeftSurface":"Enum.SurfaceType.Smooth","Locked":false,"Massless":false,"Material":"Enum.Material.Plastic","MaterialVariant":"","PivotOffset.Position":"0, 0, 0","PivotOffset.Rotation":"1, 0, 0, 0, 1, 0, 0, 0, 1","Reflectance":0,"RightSurface":"Enum.SurfaceType.Smooth","RootPriority":0,"Rotation":"0, 0, 0","Sandboxed":false,"Shape":"Enum.PartType.Block","Size":"4, 1, 4","TopSurface":"Enum.SurfaceType.Studs","Transparency":0,"UniqueId":"54312ab6-a00e-6fc0-0b30-90f9000008e3"},"resource":{"id":"<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000008e3","kind":"studio_instance"},"revision":"studio:5cc3b78040b24718880e9899a5b7f40f:1","studio_id":"<studio-id-1>","unique_id":"54312ab6-a00e-6fc0-0b30-90f9000008e3"},"warnings":[],"evidence_ids":[],"errors":[]}
exit: 0
```

## Step 5b: `studio.set_properties --write`

```
$ betterstudio op run studio.set_properties --write --input @set.json --json
{"envelope_version":1,"operation":{"name":"studio.set_properties","version":1},"status":"succeeded","dry_run":false,"revision_before":"studio:5cc3b78040b24718880e9899a5b7f40f:1","revision_after":"studio:5cc3b78040b24718880e9899a5b7f40f:2","acknowledgement":"readback","changes":[{"resource":{"kind":"studio_property","id":"<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000008e3#Transparency"},"kind":"modified","state":"verified"}],"output":{"path":"Workspace.FixtureLab.RoundTrip","properties":[{"property":"Transparency","readback":0.5,"state":"verified","step":"applied"}],"resource":{"id":"<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000008e3","kind":"studio_instance"},"studio_id":"<studio-id-1>","unique_id":"54312ab6-a00e-6fc0-0b30-90f9000008e3"},"warnings":[],"evidence_ids":[],"errors":[]}
exit: 0
```

## Step 5c: `sync status`

```
$ betterstudio sync status --json
{"envelope_version":1,"operation":{"name":"sync.status","version":1},"status":"succeeded","dry_run":false,"acknowledgement":"none","changes":[],"output":{"instances":[{"baseline_properties":["Anchored","Archivable","AssemblyAngularVelocity","AssemblyLinearVelocity","AudioCanCollide","BackSurface","BottomSurface","BrickColor","CFrame.Position","CFrame.Rotation","CanCollide","CanQuery","CanTouch","Capabilities","CastShadow","CollisionGroup","Color","EnableFluidForces","FrontSurface","LeftSurface","Locked","Massless","Material","MaterialVariant","PivotOffset.Position","PivotOffset.Rotation","Reflectance","RightSurface","RootPriority","Rotation","Sandboxed","Shape","Size","TopSurface","Transparency","UniqueId"],"class_name":"Part","path":"Workspace.FixtureLab.RoundTrip","resource":{"id":"<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000008e3","kind":"studio_instance"},"revision":"studio:5cc3b78040b24718880e9899a5b7f40f:2","studio_id":"<studio-id-1>","unique_id":"54312ab6-a00e-6fc0-0b30-90f9000008e3"}],"project":"<project-id>","scripts":{"reason":"script sync arrives in roadmap 1.6","state":"not_available"},"studio_id":"<studio-id-1>"},"warnings":[],"evidence_ids":[],"errors":[]}
exit: 0
```

## Step 6: `studio.set_properties` without `--write`

```
$ betterstudio op run studio.set_properties --input @set.json --json
{"envelope_version":1,"operation":{"name":"studio.set_properties","version":1},"status":"failed","dry_run":false,"acknowledgement":"none","changes":[],"warnings":[],"evidence_ids":[],"errors":[{"code":"permission_denied","message":"operation studio.set_properties changes something, and this session is read-only","retriable":false}]}
exit: 5
```

## Step 7: Claude Code through `betterstudio mcp`

### Registration

```
$ claude mcp add --transport stdio betterstudio -- betterstudio mcp --project /tmp/bs-live
✔ Added stdio MCP server betterstudio with command: betterstudio mcp --project /tmp/bs-live to local config
File modified: ~/.claude.json [project: /private/tmp/bs-live]

$ claude mcp get betterstudio
betterstudio:
  Scope: Local config (private to you in this project)
  Status: ✔ Connected
  Type: stdio
  Command: betterstudio
  Args: mcp --project /tmp/bs-live

To remove this server, run: claude mcp remove betterstudio -s local
```

### `/mcp`

Only the tool-detail view was captured, not the server's tool list or count:

```
BetterStudio project
betterstudio

Tool name:  project
Full name:  mcp__betterstudio__project
Behavior:   read-only

Description
What BetterStudio knows about this project, its daemon and its sync. Changes nothing.
[...]
Operations:
- daemon.status (version 1): Reports the daemon's version, open session count and uptime.
  side effects: read_only; duration: instant; access needed: read_only; needs Roblox Studio open: no
  cost: None: reads in-memory state.
- project.info (version 1): Reports the session's project ID, its roots and the session's access.
  side effects: read_only; duration: instant; access needed: read_only; needs Roblox Studio open: no
  cost: None: reads in-memory state.
- sync.status (version 1): Reports what the daemon knows about this project's sync: every S… [+421 chars]

Parameters
  • dry_run: boolean · Report what the operation would change and apply nothing.
  • expected_revision: string · Stop with stale_revision if the current revision isn't this one.
  • idempotency_key: string · Apply at most once per project; a repeat gets the first result.
  • input: object · The operation's input. describe_operation gives its schema.
  • operation (required): string · The operation to run.
```

### Prompt 1: "List the BetterStudio tools and say which ones change things"

Transcribed from a screenshot:

```
● BetterStudio has four tools. Each one runs named operations, and only one operation changes anything:
  studio.set_properties. This comes from the tool descriptions; I didn't run any of them.

  Read-only tools

  | Tool               | Operation                                   | What it does |
  |--------------------|---------------------------------------------|--------------|
  | project            | daemon.status                               | Shows the daemon's version, how many sessions are open and how long it has been running. |
  |                    | project.info                                | Shows the project ID, its root folders and what access the session has. |
  |                    | sync.status                                 | Lists the Studio instances being tracked for sync, with their revisions and saved baselines. Script sync isn't available yet. |
  | scene_read         | studio.probe                                | Checks Studio's MCP server and lists the open Studios. If you give it a studio_id, it also shows that place's build and place. |
  |                    | studio.read                                 | Reads one instance's properties and returns its revision. A later change can use that revision to check that nothing else changed the instance in between. |
  | describe_operation | daemon.operations (plus any operation by name) | Shows any operation's full details, including its input and output formats. |

  The tool that changes things

  Tool: scene_change
  Operation: studio.set_properties
  What it does: Sets properties on one instance in the open place. You read the instance with studio.read first and
    pass its revision, so the change stops if someone else edited the instance since. It never saves the place and
    won't change a script's Source. Studio's undo can reverse the change, but BetterStudio has no undo of its own.
    dry_run shows what would change without changing anything.

  Two read-only operations still leave small traces:
  - studio.probe starts Studio's MCP server if it isn't running. With a studio_id, it also runs one Luau call, which
    adds an undo step in that Studio. The place itself isn't changed.
  - studio.read records the instance's current properties inside BetterStudio. Nothing in Studio changes.

✻ Sautéed for 9s · done 6:43 PM
```

### Prompt 2: "Probe Studio and read Workspace.FixtureLab.RoundTrip"

Transcribed from the Terminal window. Claude Code had redrawn the screen, so the tool-call lines above the reply weren't captured.

```
● The probe and the read both worked; neither one changed anything.

  Probe: One Studio is open: fixture-run-a.rbxlx, in Edit mode and ready (studio_id
  <studio-id-1>). All nine Studio tools BetterStudio relies on still match what it was built
  against, and all three Studio operations (probe, read, set_properties) are ready. I probed without a studio_id, so no
  undo step was added.

  Workspace.FixtureLab.RoundTrip is a Part:

  | Property                              | Value                                        |
  |---------------------------------------|----------------------------------------------|
  | Position                              | 0, 0.5, -20 (not rotated)                    |
  | Size                                  | 4, 1, 4                                      |
  | Shape / Material                      | Block / Plastic                              |
  | Color                                 | Institutional white (1, 1, 1)                |
  | Transparency                          | 0.5                                          |
  | Reflectance                           | 0                                            |
  | Anchored / CanCollide / CanQuery / CanTouch | all true                               |
  | CastShadow                            | true                                         |
  | Surfaces                              | Top Studs, Bottom Inlet, the four sides Smooth |
  | Locked / Massless                     | false                                        |

  Revision: studio:5cc3b78040b24718880e9899a5b7f40f:2. BetterStudio found no changes since the last time it read this
  part. It now has these values saved to compare against. If you want to change the part, studio.set_properties would
  use this revision as expected_revision, so the change stops if anyone edits the part first.

✻ Crunched for 8s · done 6:44 PM
```

### Prompt 3: "Set RoundTrip's Transparency to 0.25 and read it back"

Transcribed from the Terminal window. Claude Code showed the tool calls collapsed, without tool names.

```
> Set RoundTrip's Transparency to 0.25 and read it back

  Called betterstudio 2 times

● The write included its own readback; I'll also do a separate read as asked.

  Called betterstudio

● RoundTrip's Transparency is now 0.25 (it was 0.5), and reading the part back shows 0.25.

  - The change: It went in against revision …:2, so it would have stopped if anyone had changed the part since my last
    read. The revision moved to …:3.
  - Readback: The tool's own check after the change showed 0.25. My separate read afterward also showed Transparency:
    0.25 at revision …:3, with every other property the same as before.
  - Not saved: The change is only in the open place, fixture-run-a.rbxlx. To undo it, use Edit → Undo in Studio. To
    keep it, save the place.

✻ Brewed for 8s · done 6:44 PM
```

### Cleanup

```
$ claude mcp remove betterstudio
✔ Removed MCP server "betterstudio" from local config
File modified: ~/.claude.json [project: /private/tmp/bs-live]
```

## Step 8: `daemon stop`, then `daemon status`

```
$ betterstudio daemon stop --json
{"command":"stop","side_effects":"changes_daemon","outcome":"stopped","daemon_version":"0.0.0"}
exit: 0

$ betterstudio daemon status --json
{"command":"status","side_effects":"read_only","outcome":"not_running"}
exit: 3
```

## Differences from LIVE.md

1. **Step 3:** `place_name` is `fixture-run-a.rbxlx`, including the file extension. It still starts with `fixture-run-`, so the stop rule passes.
2. **Before step 1:** the pre-run `betterstudio daemon stop` failed with `error: unexpected argument '#' found`. A `#` comment on that line was passed to the command as an argument, because zsh treats `#` as text unless `interactive_comments` is on. It had no effect: step 1 shows no daemon was running.
3. **Step 7, prompt 2:** Claude Code probed without a `studio_id`, so no undo waypoint was added. It still read `0.5`, as expected.
4. **Step 7, prompt 3:** the tool calls were collapsed to "Called betterstudio", so `scene_change` + `studio.set_properties` isn't shown by name. The reply describes that path: an expected revision `…:2` → `…:3`, then a tool readback of 0.25.
5. **Step 7, `/mcp`:** only one tool's detail view was captured, not the "4 tools" count. Prompt 1 names all four tools.
