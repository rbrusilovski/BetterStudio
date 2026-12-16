# BetterStudio live check (roadmap 1.4 / 1.5): Windows run

Run by Tay with Tay's agent, `sdk/cli/LIVE.md`, at 1b3caf2. This is Tay's summary as sent to Rik on 2026-12-16; the per-step files (JSON per step, stream-json transcripts, NOTES.md) were not attached and are not committed. Scrubbed by the boss: the user name in the short TEMP path is `<user>`; Studio ids were already `<studio-id-1>`.

the 1.4 + 1.5 Windows live run is done. Every step passed, including the daemon still running after Claude Code closed. The full output of each step (JSON and exit code) is in the attached folder, one file per step, plus NOTES.md. Those files aren't scrubbed yet: Studio ids, my user name and paths are still in them.

**Versions**
- Windows 10 Home 10.0.19045, Windows PowerShell 5.1
- Studio build 0.750.0.7502041
- `betterstudio 0.0.0`, from `cargo install --path sdk/cli --locked`
- Claude Code 2.1.334 (model claude-opus-5-5)
- `git rev-parse HEAD`: 1b3caf2c1980966278d0e7c41cfdb53311994847

**CLI steps (LIVE.md numbering)**

| Step | Exit (expected) | Result |
|---|---|---|
| `daemon stop` before starting | 3 (0 or 3) | PASS, none was running |
| 1 `doctor --json` | 8 (8) | PASS: `daemon` not_ready, `project` failed; `daemon status` afterwards 3 |
| 2 `connect --init` | 0 (0) | PASS: text below |
| 3 fixture check | 0 (0) | PASS: `fixture-place/1`, `fixture-run-a.rbxlx`, `is_edit` true, 3 operations ready |
| 4 `doctor --json` | 0 (0) | PASS: every check `ok`; `operations_outside_mcp` = `daemon.shutdown` |
| 5a `studio.read` | 0 (0) | PASS: Part, Transparency 0, revision `…:1` |
| 5b `set_properties --write` | 0 (0) | PASS: `readback`, 1 change `verified`, readback 0.5, revision `…:1` → `…:2` |
| 5c `sync status --json` | 0 (0) | PASS: RoundTrip at `…:2`; scripts `not_available` |
| 6 `set_properties` without `--write` | 5 (5) | PASS: `permission_denied`; a read afterwards still shows 0.5 at `…:2` |
| 8a `daemon stop --json` | 0 (0) | PASS: `stopped` |
| 8b `daemon status --json` | 3 (3) | PASS: `not_running`, no betterstudio process left |

What `connect --init` printed:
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
  studio.probe             ready
  studio.read              ready
  studio.set_properties    ready
Run `betterstudio doctor` any time to see what's ready.
```

**Claude Code (step 7): PASS**
- `claude mcp add` printed "Added stdio MCP server betterstudio …"; `claude mcp get betterstudio` showed `√ Connected`. Each session listed `betterstudio` as connected with 4 tools: `project`, `scene_read`, `scene_change`, `describe_operation`.
- The three prompts ran headless rather than in an interactive session: one session, `claude -p` with `--resume` and `--allowedTools mcp__betterstudio`. So there was no `/mcp` screen and no approval prompts; the stream-json transcripts in the folder show every tool call.
  1. "List the BetterStudio tools…": listed all four and named `scene_change` as the only one that changes things.
  2. "Probe Studio and read…": `scene_read` with `studio.probe`, then `describe_operation`, then `scene_read` with `studio.read`. Transparency 0.5, revision `…:2`.
  3. "Set RoundTrip's Transparency to 0.25…": `scene_change` with `studio.set_properties` and `expected_revision` `…:2`, which came back `verified` with readback 0.25. A separate `studio.read` showed 0.25 at `…:3`. It used no other route and nothing was denied.
- After Claude Code exited, `betterstudio daemon status` gave **0**: the same daemon process, 0 sessions, and no `betterstudio mcp` process left. Then `claude mcp remove betterstudio`.

**Console window: none from the daemon.** While `connect` waited for my pick, the daemon process (`daemon run`) had no window and no `conhost.exe`. I did see a blank terminal window during the run, but it had closed by the time we checked. A re-check with `betterstudio daemon start` while I watched opened no window, and the daemon again had no console.

**Things to fix in the steps**
1. On my PC `$env:TEMP` is an 8.3 short path (`C:\Users\<user>~1\…`, because my user name has a space). In PowerShell 5.1, `Set-Location "$env:TEMP\bs-live"` fails with "An object at the specified path … does not exist", so the commands after it run in whatever folder you're in. `New-Item` and `Copy-Item` with the same path work. `(Get-Item $env:TEMP).FullName` fixes it, so the Windows lines in LIVE.md and the steps note could use that.
2. `.cargo\bin` isn't on my PATH, so I registered the MCP server with the full path to `betterstudio.exe`. That may be worth a line in `docs/setup.md`.

## What changed because of this run

Both step notes are fixed in `sdk/cli/LIVE.md` (full TEMP path through `(Get-Item $env:TEMP).FullName`) and `docs/setup.md` (register the full path when `.cargo\bin` isn't on PATH).
