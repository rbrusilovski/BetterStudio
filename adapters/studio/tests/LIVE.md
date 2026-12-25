# Live Studio tests (roadmap 1.3, stage 6)

`tests/live.rs` runs the Studio adapter against a real Roblox Studio. Every live test is marked
`#[ignore = "needs live Studio"]`, so `cargo test` and CI skip them. Run them only as this page says:
on a **copy** of the fixture place, never the original file and never a real project (decision 0001,
R28). The tests refuse any other place.

What the tests do in Studio: they read and write properties of `Workspace.FixtureLab.RoundTrip`
(Transparency, Anchored, and in `live_typed_values` its Size, Color, CFrame and Material) and put
them back, read `Workspace.FixtureLab.Twins.Twin` and, in `live_reads_side_by_side`, three more
parts of `FixtureLab`, and start and stop three short playtests. They never
save, open or close a place, insert or upload anything, or publish. Step 6 also builds models, and
deletes all but one of them again. In step 7 **you** upload one file yourself, if Rik says yes to it. Each write and each probe adds an
"Assistant" step to Studio's undo history: close the copy without saving when you're done (only step 6 has you save it).

You need: this branch checked out, Rust installed ([`docs/setup.md`](../../../docs/setup.md)), and
Roblox Studio signed in. **Studio must be 0.751.0.7511598 or newer, restarted once after its
update.** Two steps need you at the keyboard: an edit during `live_atomicity`, and
pressing Undo during `live_undo_cost`. `live_offline` runs on its own afterwards, with the network
off.

## 1. Open a fixture copy

Copy the fixture place outside the repo, as `fixtures/roblox/README.md` says, and name the copy
`fixture-run-<something>.rbxlx`.

macOS, from the repo root:

```sh
mkdir -p /tmp/bs-fixture
cp fixtures/roblox/fixture-place.rbxlx /tmp/bs-fixture/fixture-run-a.rbxlx
```

Windows PowerShell, from the repo root:

```powershell
New-Item -ItemType Directory -Force "$env:TEMP\bs-fixture" | Out-Null
Copy-Item fixtures\roblox\fixture-place.rbxlx "$env:TEMP\bs-fixture\fixture-run-a.rbxlx"
```

Open the copy in Studio with File > Open from File. Keep only this one place open if you can; with
several Studio windows, set `BETTERSTUDIO_LIVE_STUDIO_ID` (step 3).

## 2. Turn on Studio's MCP server

In Studio, turn the MCP server on in the Assistant's settings. Leave any other MCP client (Claude
Desktop, Cursor and so on) alone: the tests start their own connection to the server.

## 3. Set the environment

The tests write one JSON file per test into `BETTERSTUDIO_EVIDENCE_DIR`. Pick a folder outside the
repo, named for the OS and date.

| Variable | Needed | What it does |
|---|---|---|
| `BETTERSTUDIO_EVIDENCE_DIR` | yes | Where each test writes `<test>.json`. The tests fail without it. |
| `BETTERSTUDIO_LIVE_STUDIO_ID` | only with several Studio windows | The `studio_id` of the window holding the copy. Without it the tests pick the only window whose place is named `fixture-run-*`. How to get it is below. |
| `BETTERSTUDIO_LIVE_WAIT_SECONDS` | no | How long a hands-on step waits for you (default 60; `live_atomicity` waits up to twice this for your edit). |
| `BETTERSTUDIO_LIVE_OFFLINE` | only for `live_offline` | Set to `1` once the network is off (step 5). |
| `BETTERSTUDIO_STUDIO_MCP` | **no: leave it unset** | Replaces the launch command. The Windows run must use the default `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat` (stage 6.3), and the macOS run the default `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP`. |

macOS:

```sh
export BETTERSTUDIO_EVIDENCE_DIR=/tmp/bs-evidence/macos-$(date +%F)
unset BETTERSTUDIO_STUDIO_MCP
```

Windows PowerShell:

```powershell
$env:BETTERSTUDIO_EVIDENCE_DIR = "$env:TEMP\bs-evidence\windows-$(Get-Date -Format yyyy-MM-dd)"
Remove-Item Env:BETTERSTUDIO_STUDIO_MCP -ErrorAction SilentlyContinue
```

Only with several Studio windows, to get the `studio_id`, on both systems: install the program from
the repo root with `cargo install --path sdk/cli --locked`. Then run this in an empty folder outside
the repo:

```sh
betterstudio connect --init
betterstudio op run studio.probe --json
betterstudio daemon stop
```

`op run` needs a running daemon and a folder set up for BetterStudio. `connect --init` sees to both.

## 4. Run the live tests

From the repo root, the same command on both OSes. `--test-threads=1` runs one test at a time, and
`--nocapture` shows the prompts as they come:

```sh
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --skip live_offline --skip import::
```

The tests take a few minutes. Watch the terminal for lines starting `[live]`:

- **`live_atomicity`**: a banner of `#` lines says "live_atomicity NEEDS YOU", 10 seconds before
  the write, and repeats at 5 seconds. Select `Workspace.FixtureLab.RoundTrip` in the Explorer and
  click into Transparency in the Properties window. Then Studio is unresponsive for about 3 seconds
  while the test's write runs. **Don't type yet:** an edit typed before or during the freeze doesn't
  stick, because the write refreshes the field (seen on the Windows run). When the second banner
  says "NOW", after the freeze, type `0.95` into Transparency and press Enter. The test then reads
  Transparency back once a second, reminding you every 10 seconds, until your `0.95` shows up or
  twice `BETTERSTUDIO_LIVE_WAIT_SECONDS` has passed (120 seconds by default). It passes only if its
  own write applied and your `0.95` landed after it. If it fails with "conflict", your edit landed
  before the chunk started: run it again and edit only after "NOW". If it fails with
  "inconclusive: no edit from the person landed", your edit never went in: run it again and type
  `0.95` when asked.
- **`live_undo_cost`**: when it says "press Undo once in Studio now", click in Studio and press
  Cmd+Z on a Mac or Ctrl+Z on Windows **once**. That's all: the test checks that both properties it
  wrote went back and asks Studio itself for the name of the undone step.
- After each hands-on test, a line says RoundTrip is restored. **Don't edit or press Undo after
  that** until the next prompt: a late edit or Undo lands on top of the restore and changes the next
  test's starting Transparency (each test still compares with what it read first, so results
  stand, but the evidence gets harder to read).
- **`live_player_input_probe`**: starts a playtest, walks the character to the door, presses E and
  stops the playtest. Don't touch Studio while it runs. If it fails and the playtest is still
  running, stop it with Studio's Stop button.

- **`live_run_tests`** (roadmap 1.9): runs the fixture's five unit tests in a playtest and stops it,
  then starts a second playtest itself, checks BetterStudio refuses to test during it, and stops it.
  It needs nothing from you. It reads and writes no instance, so it also passes on a Studio whose
  other tools changed: run it alone with
  `cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --nocapture live_run_tests`.

Expected: `test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out`: every
`live_*` test but `live_offline`, which step 5 runs, and the two of step 6. The 3 tests that run
without Studio are filtered out too.

Three tests need nothing from you but are new since the macOS runs of 2026-12-14:

- **`live_template_conflict`**: changes RoundTrip's Transparency through a second connection after
  the adapter's read, then writes with the adapter's own check before sending switched off (a
  test-only switch), so the write template's check inside Studio is what must find the change.
  Passes when the write fails as a conflict found by the template and Transparency is still the
  other writer's value.
- **`live_typed_values`**: writes RoundTrip's Size, Color, CFrame (turned 90 degrees) and Material,
  checks each reads back as written, writes them again using the revision the first write returned
  (which must not be reported as a conflict), and puts the originals back. You'll see the part move
  and change colour.
- **`live_reads_side_by_side`** (roadmap 1.10): reads four parts of `FixtureLab` twice each, one
  after another and then all at once on the one connection, five rounds of both. Passes when every
  answer is the right part's and at once is faster. It writes nothing; the evidence file has the
  times.

The evidence folder then holds one JSON file per test.

To run one test again, name it, for example
`cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --nocapture live_twins`.

## 5. Run the offline case

1. Leave Studio open on the copy, with the MCP server on.
2. Turn the network off: Wi-Fi off (and unplug Ethernet).
3. Run, from the repo root:

   macOS:

   ```sh
   BETTERSTUDIO_LIVE_OFFLINE=1 cargo test -p betterstudio-adapter-studio --locked --offline --test live -- --ignored --nocapture live_offline
   ```

   Windows PowerShell:

   ```powershell
   $env:BETTERSTUDIO_LIVE_OFFLINE = "1"
   cargo test -p betterstudio-adapter-studio --locked --offline --test live -- --ignored --nocapture live_offline
   Remove-Item Env:BETTERSTUDIO_LIVE_OFFLINE
   ```

   (`--offline` stops Cargo itself from trying the network; the build from step 4 is reused.)
4. Turn the network back on.

A failed call while offline is a finding, not a test failure: the test fails only if the adapter
hangs or reports a call as `internal`. Note whether Studio showed any sign-in or connection message.

## 6. Build model files (roadmap 2E)

These check `asset.import` and `asset.check` in one sitting. They build local models from
`fixtures/glb/` and from meshes made in the test, and upload nothing. If you only want this step, do
steps 1 to 3 first. Use a new `fixture-run-2e.rbxlx` copy, and keep only that one Studio window open:
a second run of `live_import` on the same copy fails, because the first left a model there.

1. Run, from the repo root, and don't touch Studio until it says it is done (some minutes):

   ```sh
   cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --exact --nocapture import::live_import
   ```

   It builds every fixture file, a mesh of 20,000 triangles and a model of 300 parts, and compares what
   Studio has with the files and with the numbers from Blender. It kills Studio's MCP server at
   different points of an import, cancels others halfway, checks that one undo takes a whole build away, and that an import
   during a playtest is refused. It leaves one model in Workspace, `BS import left`.
   If it says that Studio couldn't make a part "at its size", keep the two sizes it gives. Nobody knows
   yet whether Studio's size of a mesh counts a corner that only a triangle with no area uses.
2. Look at `BS import left`, a crate with a label. Does it look right? Every import is built at
   0, 0, 0, which is inside the fixture's spawn pad, so you can't see it there. Move it aside with
   the Move tool to look, then press Undo until it is back.
3. Build one with the real program, which the script doesn't do: it calls the inside of BetterStudio
   directly, without the command line, the daemon and the edit turn. If `daemon stop` says that no
   daemon runs, go on. macOS, from the repo root:

   ```sh
   cargo install --path sdk/cli --locked && betterstudio daemon stop
   mkdir -p /tmp/bs-2e && cp fixtures/glb/*.glb /tmp/bs-2e/ && cd /tmp/bs-2e
   echo '{"file":"multi_material_prop.glb","name":"Sitting color"}' > color.json
   echo '{"file":"multi_material_prop.glb","name":"Sitting maps","show":"all_maps"}' > maps.json
   betterstudio connect --init
   betterstudio tool run asset.import --write --json --input "@color.json"
   ```

   Windows PowerShell, from the repo root:

   ```powershell
   cargo install --path sdk/cli --locked; betterstudio daemon stop
   New-Item -ItemType Directory -Force "$env:TEMP\bs-2e" | Out-Null
   Copy-Item fixtures\glb\*.glb "$env:TEMP\bs-2e"; Set-Location "$env:TEMP\bs-2e"
   '{"file":"multi_material_prop.glb","name":"Sitting color"}' | Set-Content -Encoding ascii color.json
   '{"file":"multi_material_prop.glb","name":"Sitting maps","show":"all_maps"}' | Set-Content -Encoding ascii maps.json
   betterstudio connect --init
   betterstudio tool run asset.import --write --json --input "@color.json"
   ```

   The answer must say `verified`.
4. Move `Sitting color` out of the spawn pad, onto the ground beside it. Press Play and wait 10
   seconds. Is it there, with its colors? Walk into it: does it stop you? Press Stop, then press Undo
   until it is back.
5. Run the last command of step 3 again with `"@maps.json"`. Move `Sitting maps` aside to look at it in
   Edit, and press Undo until it is back at 0, 0, 0. Then press Undo once more (Cmd+Z or Ctrl+Z). All
   of it must go, and `Sitting color` must stay.
6. Save the copy (File > Save to File, **not "Save to Roblox"** beside it), close it and open it again.
   This is the one time you save it, and it is your own copy. If you set `BETTERSTUDIO_LIVE_STUDIO_ID`,
   clear it: the ID is probably new. Then run, from the repo root:

   ```sh
   cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --exact --nocapture import::live_import_reopened
   ```

   It passes when the model is reported as empty, and isn't filled or built twice.

Send back yes or no for the looks in 2, 4 and 5, with what the terminal showed.

The files are `live_import.json` (its `wrong` lists every problem) and `live_import_reopened.json`.
`Crate_Label` of `multi_material_prop` is exactly flat, and Studio 0.751 on macOS gave it no hull. So
for `BS import multi_material_prop Hull` the script expects one difference, `solid` on that part, and
lists anything else in `wrong`, also a label that is solid after all. That was seen once; nobody has
tried it on Windows yet.

## 7. Import a prop by hand (roadmap 2E)

This checks `asset.import_by_hand`. **Part B uploads to Roblox and can't be undone. It needs Rik's yes for
that one file, on each computer where it is done.** Part A uploads nothing. Read
[`docs/upload-by-hand.md`](../../../docs/upload-by-hand.md) first.

Use a new `fixture-run-hand.rbxlx` copy, with only that Studio window open. Keep Auto-Reimport off, and
have no agent connected to Studio. In the Assistant's settings, look at the tab "MCP Permissions". On
macOS it couldn't be used in a local place like this one (2026-12-23). Write down if you see something else.

Install this version first, from the repo root, or an older one answers:
`cargo install --path sdk/cli --locked`, then `betterstudio daemon stop`.

### Part A: without uploading

1. In the folder from step 6.3 (`/tmp/bs-2e`, or `$env:TEMP\bs-2e` on Windows), choose this Studio with
   `betterstudio connect`. Then make the input. On macOS:

   ```sh
   echo '{"file":"multi_material_prop.glb"}' > hand.json
   ```

   On Windows:

   ```powershell
   '{"file":"multi_material_prop.glb"}' | Set-Content -Encoding ascii hand.json
   ```
2. Run `betterstudio tool run asset.import_by_hand --json --input "@hand.json"`. It must say
   `approval_required`, with the file's name and checksum, and give no steps.
3. Run `betterstudio asset approve-upload multi_material_prop.glb` and type a wrong number. It must say
   that there is no yes. Run it again with the right number. This uploads nothing.
4. Run the command of 2 again, but without `--json`: then each step has a line of its own. It must say
   `waiting_for_person` and give steps and settings. **Don't do them yet.** Run it once more:
   `nothing_arrived`. The steps and settings are the same.
5. In Studio, open the Avatar tab and add a block R15 character with the button "Character". Its meshes
   are Roblox's own, so this uploads nothing. Run the command again: it must still say `nothing_arrived`,
   with the character in `also_there`. On macOS its meshes had addresses that start with
   `https://assetdelivery.roblox.com/v1/asset/`, and an older version of BetterStudio missed those.
   Studio's Properties window calls the address `MeshContent`, not `MeshId`.
6. Give the character the name that is in `model_name`, such as `multi_material_prop-bs7f3a91c2`. Run
   it again: `not_this_file`, with no steps. Keep the answer.
7. Delete the character and run it again: `gone`. It must say that it may have been this import or
   another model, and not that this import was there.
8. Look at the import window without importing. Run `approve-upload` again. Its NOTE must say that the file
   **may** have been imported, and the list above the question must name the steps of A4 first, with a model
   that had the name (A6) and wasn't recognized as the whole file. It must not say that it was imported.
   Type the number, and run the tool for the steps. A person does them, alone, with the path from their
   own terminal. Write down each place where they stop or ask. Do them up to the one before "press
   Import", and **don't press Import**, nor "Start Import" in the panel "Import Queue". Compare each step and
   setting with what Studio shows. Write down every name that is different, and every setting that isn't in the list.
   [`import-window.md`](../../../docs/survey/2E-local-build/import-window.md) says what a Mac showed on
   2026-12-23. Write down too whether the name can be replaced by hand: on the Mac, a program sent the keys.
   On Windows, also write down whether "File Path" in the panel can be read while the window is open.
9. With this file's window still open, run the tool again. It must say `nothing_arrived`: a preview is no
   import. Keep the answer. Then close the import window, **not with "Import"**: that uploads, and it is
   right beside the button "Close". On the Mac, the red button at the window's top left worked. Clear the
   panel as the steps say: closing the window leaves the file there. Nothing was uploaded. If the file
   stays in the panel, don't press "Start Import": close Studio without saving, and look at the panel again
   before part B. It must be empty.

10. Take the yes of A8 back: `betterstudio asset approve-upload multi_material_prop.glb --take-back`. Run the
    tool again. It must say `approval_required` and that the yes has ended, and give no steps. Then run
    `approve-upload` without `--take-back`, and type a wrong number: the list must still name the steps of
    A4 and A8.

### Part B: the real import

**Done on Rik's Mac on 2026-12-24. Don't do it there again:** it would be a second upload.

Only with Rik's yes for `multi_material_prop.glb`, from `fixtures/glb/`. It is a small crate of
4,128 bytes that shows nothing of a game: 3 meshes and 1 picture.

1. Run `approve-upload` again and type the number. This is the yes. If you did part A here, its NOTE says
   that the file may have been imported already, and the list above the question names each yes that got
   steps, with times in UTC: first that of A8, for which no import was recognized, then that of A4, then
   those of any earlier run in this folder. That is expected only if nobody pressed Import at any time
   since. BetterStudio can't know that, so ask yourself. If somebody did, or the list names a time that you
   can't explain, or it says that the file **was** imported already, stop: this would be a second upload. Do
   check 1 under "Before you press Import" in `docs/upload-by-hand.md`. Then run the tool for the steps,
   without `--json`.
2. Do the steps up to the one before "press Import". For the file, use the path that your own terminal
   showed after the number, and check that the steps name the same one. Then do check 2 of that document.
   If something looks wrong, close the import window and clear the panel: nothing is uploaded yet.
3. Press Import once, wait until it is done, and run the tool again. It must say `arrived` and
   `done: true`, without a warning about Anchored. If it doesn't, don't import again: keep the answer, and
   write down the model's name. Write down the address in `MeshContent` of one of its parts too,
   and whether the file is still in the panel "Import Queue". Don't press "Start Import" there.
   Studio's log is no proof of how often something was uploaded: on the Mac it had no line about it.
   An error about the picture in Studio's Output is no reason to import again: see
   [`import-window.md`](../../../docs/survey/2E-local-build/import-window.md).
4. Look at the model. Is it right, and does it have its picture? Save the place (File > Save to File, **not
   "Save to Roblox"**), close it and open it again: is it still whole?

Send back the answers of A6, A9, A10 and B3, what A8 and the look at "MCP Permissions" found, and yes or no for
B4.

## 8. Clean up and send back

1. Stop any playtest, then close the copy **without saving** (File > Close, then "Don't Save").
2. Look through the evidence folder: every file should be there (`live_smoke.json`,
   `live_contract.json`, `live_error_texts.json`, `live_twins.json`, `live_partial_and_conflict.json`,
   `live_template_conflict.json`, `live_typed_values.json`, `live_reads_side_by_side.json`, `live_atomicity.json`, `live_undo_cost.json`, `live_offline.json`, `live_player_input_probe.json`,
   `live_run_tests.json`, `live_import.json`, `live_import_reopened.json`,
   and `live_contract-snapshot.json` only if the contract changed). Studio ids are already replaced
   with `<studio-id>`; check that no file holds your user name or a home folder path.
3. Send back to whoever is running the boss loop:
   - the evidence folder;
   - the terminal output of steps 4 to 6 (copy it, or `2>&1 | tee` it into a file outside the repo);
   - Studio's build (Help > About, or `probe.studio.value.build` in `live_smoke.json`);
   - your note on `live_atomicity`: confirm your Transparency edit went in after "NOW";
   - for Windows: that `BETTERSTUDIO_STUDIO_MCP` was unset (`live_smoke.json`'s `launch` reads
     `default: cmd.exe /c <LOCALAPPDATA>\Roblox\mcp.bat`), and whether any `StudioMCP.exe` was still
     running in Task Manager after the tests ended.

Don't commit the evidence yourself: the boss commits it under
`roadmap/plans/phase-1-studio-adapter/evidence/<os>-<date>/`.

## If something goes wrong

- **"live test guard: …"**: the tests refused to run. The message says why: Studio not reachable,
  no `fixture-run-*` place, several of them (set `BETTERSTUDIO_LIVE_STUDIO_ID`), or a place that
  isn't a fixture copy. Fix that and run again; nothing was changed in Studio.
- **`live_contract` failed**: Studio's tool list no longer matches the snapshot BetterStudio was
  built against. First check that Studio is 0.751.0.7511598 or newer and was restarted once after
  its update; if not, do that and run the test again. If it still fails, send back the differences
  and the regenerated snapshot (`live_contract-snapshot.json`) that the test wrote to the evidence
  folder; don't copy the snapshot into `adapters/studio/contract/` yourself (a person approves that
  change in its own commit).
- **Any other failure**: send the output and the evidence folder as they are. A test that failed
  still writes its file, with `"completed": false`.
