# 1.7 live diagnostic (Phase 2.2)

About 15 minutes on your Mac. It answers questions D1–D6 in [`stages/stage2.md`](../stages/stage2.md): what real Studio does when the connection to it goes away, so the reconnect work in stage 4 is built on facts. Decision 0010 rules 9–15 hold the defaults these answers confirm or change (the ones marked *(diagnostic)*).

**What the test does in Studio.** It only reads and writes `Workspace.FixtureLab.RoundTrip`'s `Transparency` in a `fixture-run-*` copy of the fixture place, and never saves. Before anything else, and again after you turn the MCP server back on and after you reopen the place, it checks that the place is named `fixture-run-*` and holds the fixture marker, and refuses otherwise. It reads with `inspect_instance` and `search_game_tree`, and writes only through BetterStudio's own write template (one `execute_luau` call per write, which adds one "Assistant" undo step, as every BetterStudio write does). The check itself runs one read-only `execute_luau` (`return version()`), which adds an "Assistant" undo step that changes nothing. It kills only the `StudioMCP` process it started itself, never Studio. At the end it puts `Transparency` back to the value it found. You never save, publish or open a real game: you close the copy without saving.

## 0. Set up (3 minutes)

1. Pull this branch and build once, from the repo root:

   ```sh
   cargo test -p betterstudio-adapter-studio --locked --test live_reconnect
   ```

   Expect `test result: ok. 8 passed; 0 failed; 1 ignored`.
2. Make a fixture copy and open it, as [`fixtures/roblox/README.md`](../../../../fixtures/roblox/README.md) says ("Open a copy, never the original"):

   ```sh
   mkdir -p /tmp/bs-fixture
   cp fixtures/roblox/fixture-place.rbxlx /tmp/bs-fixture/fixture-run-a.rbxlx
   ```

   Open `/tmp/bs-fixture/fixture-run-a.rbxlx` with File > Open from File. Keep it the only place open.
3. Turn Studio's MCP server on (Assistant settings), as in [`adapters/studio/tests/LIVE.md`](../../../../adapters/studio/tests/LIVE.md) step 2.
4. In the terminal you'll run the test from:

   ```sh
   unset BETTERSTUDIO_STUDIO_MCP BETTERSTUDIO_DIAG_STEPS BETTERSTUDIO_LIVE_STUDIO_ID
   mkdir -p /tmp/bs-diag-1.7
   ```

Have Studio and the terminal side by side: the test stops and waits for you four times.

## 1. Run it (10 minutes)

```sh
BETTERSTUDIO_DIAG_OUT=/tmp/bs-diag-1.7/run1 cargo test -p betterstudio-adapter-studio --locked --test live_reconnect -- --ignored --nocapture live_reconnect_diagnostic
```

Each step prints `[live] D<n>: starting`. Where it waits, it prints what to do; do it, then press Enter in the terminal.

- **D1, `StudioMCP` killed:** nothing to do. The test kills the MCP server process it started and reads again (a few seconds).
- **D2, MCP server off and on:** at `turn the MCP server OFF`, turn Studio's MCP server off in the Assistant settings and press Enter. The test lists Studios and reads once; a read may take up to 30 seconds while the server is off. At `turn the MCP server ON again`, turn it on and press Enter. The test reads until Studio answers (up to 60 seconds). **Note** anything Studio showed while it was off.
- **D3, place closed and reopened:** at `close the fixture-run copy WITHOUT saving`, close the place (File > Close Place, or close its window) and choose **Don't Save**; open `/tmp/bs-fixture/fixture-run-a.rbxlx` again (File > Open from File, or Recent Places); turn the MCP server on again if Studio turned it off; wait until the place has loaded; press Enter. The test waits up to 2 minutes for it to answer. **Note** whether Studio asked anything.
- **D4, a write cut off right after sending:** nothing to do for the three writes (a few seconds each). Then it asks about Undo, up to ten times: click in Studio's 3D view, press **Undo (Cmd+Z) once**, and press Enter in the terminal; the test reads `Transparency` after each press. Before your first press, **note what Studio's Edit menu's Undo item says**. When `Transparency` is back to the value the prompt names, or an Undo changes nothing you can see (it may be one of the check's do-nothing steps), type `done` and press Enter.
- **D5, a write cut off 2 seconds after sending:** nothing to do (about 10 seconds).
- **D6, timings:** nothing to do.

Expected at the end: `[live] done: send back the BETTERSTUDIO_DIAG_OUT folder` and `test result: ok. 1 passed`, with seven files in `/tmp/bs-diag-1.7/run1`: `D1-studiomcp-killed.json`, `D2-mcp-server-toggled.json`, `D3-place-reopened.json`, `D4-write-cut-at-send.json`, `D5-write-cut-after-2s.json`, `D6-timings.json` and `summary.json`.

**If it refuses or stops partway:** its message says why (usually no `fixture-run-*` place open, several Studios open, or Studio not answering after D2 or D3). A step that was running when it stopped still leaves its file, marked `"completed": false`. Fix what it says (for several Studios, set `BETTERSTUDIO_LIVE_STUDIO_ID` to the copy's id) and run only the steps left, into a new folder, for example:

```sh
BETTERSTUDIO_DIAG_STEPS=D4,D5,D6 BETTERSTUDIO_DIAG_OUT=/tmp/bs-diag-1.7/run2 cargo test -p betterstudio-adapter-studio --locked --test live_reconnect -- --ignored --nocapture live_reconnect_diagnostic
```

When it has finished, close the copy **without saving**, and delete `/tmp/bs-fixture` if you like.

## 2. What to send back

1. The folder(s) under `/tmp/bs-diag-1.7/`. Studio ids are already replaced with `<studio-id>` (or `<studio-id-1>`, `<studio-id-2>` when there were several), and your home folder and user name with `~` and `<user>`. Glance through for anything personal before sending.
2. A `NOTES.md`:

   ```markdown
   # 1.7 diagnostic, macOS, <date>
   - Studio version (Help > About or the title screen):
   - macOS version (`sw_vers -productVersion`):
   - Run: passed / failed (paste the last lines if it failed); steps re-run, if any:
   - D2: what Studio showed while the MCP server was off:
   - D3: did Studio ask anything when closing or opening? Did the MCP server stay on?
   - D4: the Undo item before your first press: "…"; what each press undid, in your words:
   - Anything surprising:
   ```

The boss copies these into `evidence/diagnostic-macos-<date>/`, scrubs anything left, and answers D1–D6 in Phase 2.3.
