# Windows live run (2026-12-14 and 2026-12-15): PASS

- **Who / where:** Tay, Windows 10 Home (19045), Roblox Studio 0.750.0.7502041, fixture copy `fixture-run-a.rbxlx` (`fixture-place/1` checked), closed without saving. Run by Tay's agent with Tay at the keyboard for the hands-on steps.
- **Code under test:** ea215ba, the same code as PR 14's merge (0172108).
- **Launch:** `BETTERSTUDIO_STUDIO_MCP` unset; every evidence file's `launch` reads `default: cmd.exe /c <LOCALAPPDATA>\Roblox\mcp.bat`.
- **Source:** Tay's report on [PR 14](https://github.com/rbrusilovski/BetterStudio/pull/14#issuecomment-7756963613). The JSON files and terminal log go in this folder when Tay sends them; until then this README is the record.

```text
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --skip live_offline
first full run: 8 passed; 2 failed (the two hands-on tests, re-run below)
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --nocapture --exact live_atomicity    # PASS on the 4th try, BETTERSTUDIO_LIVE_WAIT_SECONDS=60
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --nocapture --exact live_undo_cost    # PASS on a re-run, BETTERSTUDIO_LIVE_WAIT_SECONDS=60
cargo test -p betterstudio-adapter-studio --locked --offline --test live -- --ignored --nocapture --exact live_offline    # PASS
```

| Test | Result |
|---|---|
| live_contract, live_error_texts, live_partial_and_conflict, live_player_input_probe, live_smoke, live_template_conflict, live_twins, live_typed_values | PASS, first full run |
| live_atomicity | PASS on the 4th try. Chunk 3018 ms, chunk readback 0.2 (the written value), the person's 0.95 landed after the freeze. Tries 1–3 INCONCLUSIVE: no edit arrived in the window |
| live_undo_cost | PASS on a re-run. One Ctrl+Z reverted Transparency and Anchored together; redo name `Assistant 10`. The first run failed only because Undo wasn't pressed (`can_redo: false`) |
| live_offline | PASS with Wi-Fi off and Ethernet unplugged: probe, read, write (`verified`) and readback took 24–45 ms each |

## Findings and what changed

- **Same behaviour as macOS:** one Undo reverts a whole write, a person's edit can't land inside the write chunk, the `cmd.exe /c mcp.bat` launch works, and no `StudioMCP.exe` was left running (the two running before and after were the agent session's own).
- **Hands-on timing was too tight.** The 20 s default wait was too short, and an edit typed before or during the freeze didn't stick (the write refreshes the Properties field). Changed after this run: the default wait is now 60 s, `live_atomicity` says "NOW" only after the freeze, and LIVE.md says so.
- **RoundTrip's starting Transparency drifted between runs** (0, 0.6, 0.95). Each test compares with what it read first, so the results stand. The likely cause, not confirmed: a late edit or Undo landing after a test's restore (0.6 is `live_atomicity`'s written value and 0.95 the person's). The hands-on tests now say when RoundTrip is restored and not to touch Studio until the next prompt.
- **Not recorded:** whether Studio showed a sign-in or connection message while offline. Try 3's `live_atomicity` evidence was overwritten by try 4. Studio reconnected twice between runs (new `studio_id`).
