# 1.6 live diagnostic (Phase 2.2)

About 15–20 minutes on your Mac. It answers questions D1–D7 in [`stages/stage2.md`](../stages/stage2.md) so the Studio side of script sync (stage 4) is built on what Studio really does. Decision 0009 rule 7 lists the defaults these answers confirm or replace.

What the test does in Studio: it lists the open Studios, checks the place is a `fixture-run-*` copy with the fixture marker, and then only reads: `script_read` and `inspect_instance` on the fixture's scripts. It never runs Luau, never writes to the place, never saves. Your own steps below change the copy (a typed line, a Script Sync mapping); close the copy without saving at the end.

## 0. Set up (3 minutes)

1. Pull this branch and build once, from the repo root: `cargo test -p betterstudio-adapter-studio --locked --test live_scripts` (expect `5 passed; 0 failed; 1 ignored`).
2. Make a fixture copy and open it, as [`fixtures/roblox/README.md`](../../../../fixtures/roblox/README.md) says ("Open a copy, never the original"):

   ```sh
   mkdir -p /tmp/bs-fixture
   cp fixtures/roblox/fixture-place.rbxlx /tmp/bs-fixture/fixture-run-a.rbxlx
   ```

   Open `/tmp/bs-fixture/fixture-run-a.rbxlx` with File > Open from File. Keep it the only place open.
3. Turn Studio's MCP server on (Assistant settings), as in [`adapters/studio/tests/LIVE.md`](../../../../adapters/studio/tests/LIVE.md) step 2.
4. In the terminal:

   ```sh
   unset BETTERSTUDIO_STUDIO_MCP BETTERSTUDIO_DIAGNOSTIC_WATCH_SECONDS BETTERSTUDIO_DIAGNOSTIC_WATCH_PATH
   mkdir -p /tmp/bs-diag
   ```

Write your answers into a `NOTES.md` as you go, using the template in section 5.

## 1. The plain run, and D4 (undo) (3 minutes)

D1, D2 and D5 come from this run's files; D4 needs you to look at Studio's Undo entry before and after.

1. Make one change by hand that you'll recognise: in Explorer select `Workspace.FixtureLab.RoundTrip` and set its Transparency to `0.5` in Properties.
2. Look at Studio's Edit menu: note exactly what the Undo item says (for example "Undo Change Property"). **Note it as D4 before.**
3. Run:

   ```sh
   BETTERSTUDIO_DIAGNOSTIC_OUT=/tmp/bs-diag/1-plain cargo test -p betterstudio-adapter-studio --locked --test live_scripts -- --ignored --nocapture live_script_diagnostic
   ```

   Expected: `test result: ok. 1 passed`, and 14 files in `/tmp/bs-diag/1-plain`. If it refuses, its message says why (usually: no `fixture-run-*` place open, or several Studios open: then set `BETTERSTUDIO_LIVE_STUDIO_ID` to the copy's id).
4. Open the Edit menu again. **Note what the Undo item says now (D4 after).** If it changed, press Undo once and note what that undid. Then make sure RoundTrip's Transparency is back to its first value (Undo your own change).

## 2. D3: does `script_read` see unsaved typing? (3 minutes)

1. Double-click `ServerScriptService.FixtureDoorLogic` to open it in Studio's script editor. Click at the very start of line 1.
2. Run the test with a 60-second watch on that script:

   ```sh
   BETTERSTUDIO_DIAGNOSTIC_OUT=/tmp/bs-diag/2-d3 BETTERSTUDIO_DIAGNOSTIC_WATCH_SECONDS=60 cargo test -p betterstudio-adapter-studio --locked --test live_scripts -- --ignored --nocapture live_script_diagnostic
   ```

3. When it prints `[diagnostic] watching … make your change now`, go to the script tab and type `-- typing test` on a new first line. **Don't close the tab and don't press anything else.** Wait about 15 seconds.
4. Then close the script tab, wait about 10 more seconds, and let the test finish. It prints `the reply changed at … ms` whenever `script_read`'s answer changes.
5. **Note for D3:** did it print a change after you typed (before closing the tab)? After you closed it? Neither?
6. Remove the typed line (reopen the script and delete it, or Undo).

## 3. D7 and D6: Script Sync (6 minutes)

1. **D7.** In Explorer, right-click `ServerScriptService`. Is there a Script Sync > Sync with Directory… item? **Note yes or no.**
   - **If yes:** choose it, and in the folder dialog make and pick an empty folder `/tmp/bs-sync/server`. The script to watch is `ServerScriptService.FixtureDoorLogic`, its file `/tmp/bs-sync/server/FixtureDoorLogic.luau`.
   - **If no:** right-click `ReplicatedStorage.FixtureShared` (a folder) instead and sync it with an empty folder `/tmp/bs-sync/shared`. The script to watch is `ReplicatedStorage.FixtureShared.DoorConfig`, its file `/tmp/bs-sync/shared/DoorConfig.luau` (or whatever file name appears).
2. **If a dialog appears** (for example listing scripts to add on each side, with Keep Studio and Keep Disk): **note what it listed and its buttons**, then choose **Keep Studio**, and note what happened.
3. List what Script Sync wrote, and paste the output into your notes (it shows the file names Script Sync chose, including for the disabled `UnitTestRunner` if you synced `ServerScriptService`, and whether the synced folder's own name appears as a subfolder):

   ```sh
   ls -laR /tmp/bs-sync
   ```

4. **D6.** Click into another app so Studio is in the background (it stays in Edit mode). Start a 60-second watch on the synced script (use the path from step 1):

   ```sh
   BETTERSTUDIO_DIAGNOSTIC_OUT=/tmp/bs-diag/3-d6 BETTERSTUDIO_DIAGNOSTIC_WATCH_SECONDS=60 BETTERSTUDIO_DIAGNOSTIC_WATCH_PATH=ServerScriptService.FixtureDoorLogic cargo test -p betterstudio-adapter-studio --locked --test live_scripts -- --ignored --nocapture live_script_diagnostic
   ```

5. When it prints `make your change now`, in a **second** terminal append a comment to the synced file and print the time (use the file from step 1):

   ```sh
   printf '\n-- diagnostic edit\n' >> /tmp/bs-sync/server/FixtureDoorLogic.luau && python3 -c 'import time; print(int(time.time()*1000))'
   ```

   **Note the number it prints (D6 saved at).** The first watch prints `the reply changed at … ms` when Studio has the edit; `13-watch.json` records the exact time (`at_epoch_ms`), so the delay is that minus your number. If nothing changes within 60 seconds, note that.
6. Stop syncing if you like (right-click the folder > Script Sync), then close the copy **without saving**. Delete `/tmp/bs-sync` afterwards.

## 4. Optional, your call: D8 (Rojo)

Only if you choose to install Rojo. In a new empty folder, make a `default.project.json` mapping `src` to `ServerScriptService.RojoTest` with one file `src/Hello.server.luau`, run `rojo serve`, connect the Rojo plugin in a fresh fixture copy, start a watch with `BETTERSTUDIO_DIAGNOSTIC_WATCH_PATH=ServerScriptService.RojoTest.Hello`, edit the file as in step 3.5, and note the delay. Skipping this is fine: Rojo is then proven by CI only, and the PR says so.

## 5. What to send back

1. The three folders in `/tmp/bs-diag/` (`1-plain`, `2-d3`, `3-d6`). They hold Studio's replies, including the fixture's script source (already in the repo); Studio ids are already replaced with `<studio_id>`. Glance through for anything personal before sending.
2. `NOTES.md`:

   ```markdown
   # 1.6 diagnostic, macOS, <date>
   - Studio version (Help > About or the title screen): 
   - macOS version (`sw_vers -productVersion`): 
   - Plain run: passed / failed (paste the last lines if it failed)
   - D3 (typing, tab open): reply changed? yes / no. After closing the tab: yes / no
   - D4 Undo before: "…"   after: "…"   (if it changed, what one Undo undid)
   - D6 synced script path: …   saved at: <number>   reply changed at_epoch_ms: <number or "no change in 60 s">
   - D6 first dialog: what it listed, buttons, what Keep Studio did
   - D7 ServerScriptService offered Sync with Directory: yes / no
   - D7 `ls -laR /tmp/bs-sync` output: (paste)
   - D8 (optional): delay, or "skipped"
   - Anything surprising:
   ```

The boss copies these into `evidence/diagnostic-macos-<date>/`, removes anything with your name or home folder, and answers D1–D7 in Phase 2.3.
