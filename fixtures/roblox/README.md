# Roblox fixture place

`fixture-place.rbxlx` is a small Roblox place with known contents, for testing anything that reads or writes a
place through Studio (roadmap 0.6). Its uses so far:

- re-running the 0.2 Studio bridge spike on Windows, and the reload test for `uniqueId` (decision 0001, rule 7);
- the first tests of 1.3 (decision 0001, rule 8): a Windows smoke run, check-then-write atomicity, undo cost,
  offline behaviour, and player-input tools in a playtest;
- the read, edit and test loop, which needs a place with real scripts and unit tests: `studio.run_tests` (1.9, decision
  0013) plays a copy of this place and runs them.

Tests run only in fixture places (decision 0001, R28). `Workspace.BetterStudioFixture` is a `StringValue` that marks
the place and names its version, `fixture-place/1`. Any change to the place's contents gets a new version.

| Path | Class | What it's for |
|---|---|---|
| `Workspace.Baseplate` | Part | The template's own baseplate. 0.2's failure cases are written against it. |
| `Workspace.BetterStudioFixture` | StringValue | The marker: `fixture-place/1`. |
| `Workspace.FixtureLab.RoundTrip` | Part | The part 0.2's round-trip test writes to and restores. |
| `Workspace.FixtureLab.Awkward` | Part | Rotated 30°, see-through, off-grid colour: float32 and rotation-matrix handling. |
| `Workspace.FixtureLab.Twins` | Folder | Two children both named `Twin`. A path read (`inspect_instance`) answers with both matches and their `uniqueId`s, under a note "Multiple instances found". |
| `Workspace.FixtureLab.Nest` | Model | `Base` (its PrimaryPart), then models nested two deep down to `Level1.Level2.Leaf`. |
| `Workspace.FixtureLab.Door` | Part | A door with a ProximityPrompt (`Prompt`, key E) and an `OpenCount` IntValue. |
| `Workspace.FixtureLab.FixtureSpawn` | SpawnLocation | The only enabled spawn, 14 studs from the door. |
| `ReplicatedStorage.FixtureShared.DoorConfig` | ModuleScript | The door's settings, frozen. |
| `ServerScriptService.FixtureDoorLogic` | ModuleScript | The door's rules as pure functions. |
| `ServerScriptService.FixtureDoor` | Script | The door on the server. It checks the player's distance itself. |
| `ServerScriptService.UnitTestRunner` | Script | Disabled: tests run only when asked. |
| `ServerStorage.UnitTest.RunUnitTest` | ModuleScript | The unit-test runner. |
| `ServerStorage.UnitTest.Cases.FixtureDoorLogic_Test` | ModuleScript | Five tests of `FixtureDoorLogic`. |

[`fixture-place.manifest.json`](fixture-place.manifest.json) lists every value a check compares, and
[`build-fixture-place.luau`](build-fixture-place.luau) builds the place, scripts included.

## Open a copy, never the original

Copy the file outside the repo, name the copy `fixture-run-<x>.rbxlx`, and open the copy in Studio
(File > Open from File). Never save into the repo, and never use Studio MCP's `save_place`.

Windows PowerShell, from the repo root:

```powershell
New-Item -ItemType Directory -Force "$env:TEMP\bs-fixture" | Out-Null
Copy-Item fixtures\roblox\fixture-place.rbxlx "$env:TEMP\bs-fixture\fixture-run-a.rbxlx"
```

macOS:

```sh
mkdir -p /tmp/bs-fixture
cp fixtures/roblox/fixture-place.rbxlx /tmp/bs-fixture/fixture-run-a.rbxlx
```

## Check a copy

[`checker/fixture-check.mjs`](checker/) reads the open copy through Studio's MCP server and compares it with the
manifest. It only reads. It refuses any window that isn't a `fixture-run-*` copy, so it can't touch your own places;
a window with no file (a new place) is refused too, unless you pass `--allow-unsaved`, which is only for the Rebuild
steps. It exits 0 when everything matches, 1 on a mismatch, 2 when there's no Studio, no connection, no fixture copy,
or a missing or malformed manifest, and 3 when the original `fixture-place.rbxlx` is open.

The saved file itself is checked without Studio by `python -m unittest discover -s fixtures/roblox -p "test_*.py"`
(`python3` on macOS): it fails if the file holds anything the build script and the Baseplate template didn't make,
lacks a manifest path, or has a script whose source differs from the build script's.

Windows PowerShell, from the repo root:

```powershell
Set-Location fixtures\roblox\checker
npm ci
$env:STUDIO_MCP_PATH = Join-Path (Split-Path (Get-ItemProperty HKCU:\Software\Roblox\RobloxStudio).ContentFolder) 'StudioMCP.exe'
$env:PLACE_NAME = 'fixture-run-a'
node fixture-check.mjs
```

macOS, from the repo root:

```sh
cd fixtures/roblox/checker
npm ci
PLACE_NAME=fixture-run-a node fixture-check.mjs
```

- With several Studio windows open, set `STUDIO_ID` to the copy's window id (from `list_roblox_studios`) instead of
  `PLACE_NAME`.
- The report goes to `fixture-check.json` in `betterstudio-fixture-check/` under the system's temporary folder. Set
  `EVIDENCE_DIR` to send it somewhere else.
- The checker's own tests need no Studio: `npm ci && node --test` in `fixtures/roblox/checker/`. CI runs them and the
  Python tests in its `fixtures` job.

## Run the unit tests

The short way, once a folder is connected to the copy with `betterstudio connect` (roadmap 1.9; see
[`sdk/cli/LIVE-LOOP.md`](../../sdk/cli/LIVE-LOOP.md)): `betterstudio op run studio.run_tests --write`. It starts a
playtest, runs the five tests and stops it. Exit 0 means they all passed, 9 that they didn't.

By hand, on a copy, in a playtest:

1. Start a playtest (Studio MCP `start_stop_play`, or Play).
2. On the server, run the manifest's `unit_tests.run` (Studio MCP `execute_luau` with `datamodel_type: "Server"`):
   `return require(game:GetService("ServerStorage").UnitTest.RunUnitTest)(nil, 5)`
3. Read the output (`get_console_output`). Expected: `[SUMMARY] 5 run, 5 passed, 0 failed`, with no `[FAIL]` or
   `[TIMEOUT]` lines.
4. To check the door, walk the character to it and press E. The door rises 8 studs for 3 seconds, and on the server
   `return workspace.FixtureLab.Door.OpenCount.Value` returns 1. Through Studio MCP: `character_navigation` (Client)
   to (0, 3, -37), then `user_keyboard_input` (Client) with a `keyPress` of `E`.
5. Stop the playtest and close the copy without saving.

Studio plugins can add instances to any place you open, copies included: on Tay's PC the Luau LSP companion plugin
adds `TestService.LuauLSP_Settings`. Tests should ignore what they didn't expect outside the paths they check.

## Rebuild

1. In its own Studio window, create a new Baseplate place (File > New, or Studio MCP `open_place` with the Baseplate
   template's id from `list_place`). Leave your other places alone, and don't connect Rojo in this window.
2. Run `build-fixture-place.luau` there: the whole file through Studio MCP `execute_luau` with
   `datamodel_type: "Edit"`, or pasted into the Command Bar (View > Command Bar). Expected: `built fixture-place/1`.
3. Check it with `node fixture-check.mjs --allow-unsaved` in `fixtures/roblox/checker/`, setting `STUDIO_ID` to the
   new window's id. Expected: exit 0.
4. Remove anything a plugin added. List the place's scripts and the children of `TestService`, for example with
   Studio MCP `search_game_tree`, and delete whatever the build didn't make (on Tay's PC,
   `TestService.LuauLSP_Settings`), or turn such plugins off before step 1.
5. Save with File > Save to File As.... The dialog opens in the folder you used last, and its file type starts as
   binary `.rbxl`: set "Save as type" to "Roblox XML Place Files (*.rbxlx)", and paste the full path of
   `fixtures/roblox/fixture-place.rbxlx` into "File name". The window's title then ends in `fixture-place.rbxlx`.
6. Run the check again on that window. Expected: exit 3, because the original is now open.
7. Check the saved file without Studio:
   - `python -m unittest discover -s fixtures/roblox -p "test_*.py"` passes (`python3` on macOS);
   - a search for your user name finds nothing:
     `Select-String -Path fixtures\roblox\fixture-place.rbxlx -Pattern $env:USERNAME -SimpleMatch` prints nothing
     (PowerShell), or `grep -c "$USER" fixtures/roblox/fixture-place.rbxlx` prints 0 (macOS).
8. Close the window.

## Change the fixture

Change the build script, the manifest and the table above together, and give the place a new version: the build
script's `FIXTURE_VERSION`, and the manifest's `fixture` and `marker.value`. Then rebuild, check, and commit the new
`.rbxlx` in its own commit labelled mechanical.

The unit-test runner is also part of an operation: `studio.run_tests` calls `ServerStorage.UnitTest.RunUnitTest` with a
time limit for each test, takes `run`, `passed` and `failed` from what it returns, and reads its `[PASS]`, `[FAIL]` and
`[TIMEOUT]` lines. If you move it or change any of that, change `adapters/studio/luau/run_tests.luau` with it. Only the
live check notices when the two disagree (`live_run_tests` in `adapters/studio/tests/live.rs`): CI's fake Studio writes
those lines itself.
