# macOS live run 4 (2026-12-21): PASS

- **Who / where:** Rik, macOS 27.2.1, Roblox Studio 0.751.0.7511598, fixture copy `fixture-run-d.rbxlx` (`fixture-place/1`, Edit mode). Launch: default `StudioMCP`. Run by Claude Code on Rik's Mac.
- **Code under test:** `claude/project-thread-0aca39` at 2c9e916 (PR 24: every read names the `Edit` data model, and the tool contract follows that Studio).
- **Scrubbing:** Studio ids `<studio-id>`, instance and project ids `<unique-id>`; the JSON is re-indented. In `tools-list.json` each tool's description is replaced by its hash (R27).

```text
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --skip live_offline --skip live_atomicity --skip live_undo_cost --skip live_player_input_probe
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 27.54s
```

## Findings

- **Contract:** all 9 tools BetterStudio uses match (`live_contract.json`). At that commit the contract came from a list derived from PR 20's description. `tools-list.json` is the recording that replaces it; the schemas of those 9 tools are the same.
- **Reads and edits:** ten cycles of read, write, read back and restore; typed values, conflicts, error texts and an ambiguous path all behave as in runs 2 and 3.
- **Reads at once (1.10):** eight reads took about 0.3 s at once and 0.8 s in turn.
- **`studio.run_tests` (1.9):** PASS, including the refusal while another playtest runs.
- **Through the CLI:** `doctor` is ready (`doctor.json`). `sync.read_script` read FixtureDoorLogic from Studio (`read-1.json`); that text saved to the mapped file compares `equal` (`read-2.json`), and `sync.check` says `integrated` (`check.json`). Script Sync itself wasn't running, so no write went through it.

**Not run:** `live_offline`, `live_atomicity`, `live_undo_cost`, `live_player_input_probe`, and anything on Windows.
