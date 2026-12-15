# macOS live run 2 (2026-12-14): PASS

- **Who / where:** Rik, macOS, Roblox Studio 0.750.0.7502041, server RobloxStudio 1.0.0, fixture copy `fixture-run-c.rbxlx` (`fixture-place/1`, Edit mode). Launch: default `StudioMCP` (`BETTERSTUDIO_STUDIO_MCP` unset).
- **Code under test:** `claude/project-thread-ayja3q` at 2c009e7 (the fixes after run 1: template `set_properties/2` uses Studio's per-call recording).
- **Scrubbing:** home path `<home>`, Studio ids `<studio-id>`, fixture instance UniqueIds `<unique-id>`. Short JSON objects are joined onto one line; values unchanged. The JSON files here are the scrubbed evidence files the tests wrote.

## Results

```text
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --skip live_offline
test live_atomicity ... ok
test live_contract ... ok
test live_error_texts ... ok
test live_partial_and_conflict ... ok
test live_player_input_probe ... ok
test live_smoke ... ok
test live_twins ... ok
test live_undo_cost ... ok
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 151.10s

BETTERSTUDIO_LIVE_OFFLINE=1 cargo test -p betterstudio-adapter-studio --locked --offline --test live -- --ignored --nocapture live_offline   (Wi-Fi off)
test live_offline ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 10 filtered out; finished in 1.10s
```

## Findings

- **Smoke:** 10 read/write/restore cycles, every write `verified` with acknowledgement `readback`; read about 100 ms, write about 183 ms.
- **Contract:** all 9 allowlisted tools `matches`; Studio lists 47 tools. No snapshot change.
- **Undo cost (0001 rule 8):** a probe with a build read and a read left the last undo step at "Assistant 34" (no step added). One Cmd+Z after a two-property write reverted **both** properties; the undone step was "Assistant 41" (`GetCanRedo`). One write = one undo step, as 0007 rule 10 (amended) says.
- **Atomicity:** the chunk froze Studio for 3048 ms; the template answered `recording: "studio"` with Transparency applied (readback 0.6); Rik's edit (0.95) landed after the chunk. No interleaving.
- **Error texts:** C `not_connected`; D and E `invalid_request`; F `partially_applied` + `invalid_request` (`step_failed`, "not a valid member"), the applied step `verified`, the rest `planned`.
- **Partial and conflict:** partial as F (Anchored verified, BogusProperty failed, Transparency `not_reached`/`planned`); a conflict from another writer is `stale_revision` (`found_by: inspect`) and applies nothing.
- **Twins:** `invalid_request`, reason `ambiguous_path`, both matches with class and `uniqueId`.
- **Offline (network off):** probe 167 ms, read 100 ms, write 183 ms (`verified`), read back 99 ms. Studio's MCP server is local, so nothing BetterStudio uses needs the network.
- **Player-input probe (0001 rule 8):** playtest start, `character_navigation` to the door, `user_keyboard_input` E, server `OpenCount` 1, stop: all succeeded.
- No Studio permission-refusal text was seen.
The other evidence files (live_smoke, live_contract, live_error_texts, live_partial_and_conflict) are summarised above; their scrubbed text was relayed to the boss and matches the findings.
