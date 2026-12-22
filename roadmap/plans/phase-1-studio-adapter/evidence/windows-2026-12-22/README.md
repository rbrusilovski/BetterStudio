# Windows live run (2026-12-22): PASS

- **Who / where:** Tay's agent, Windows 10, Roblox Studio 0.751.0.7511598, Rojo 7.7.1, Claude Code 2.1.334, a `fixture-run-*` copy of `fixture-place/1`, Edit mode. The first run of these tests on Windows since Studio changed its tools and PR 24 followed.
- **Code under test:** `tay/1.9-1.10-live` at 3468235. The adapter's only changes since PR 24 are what two refusals say. The same nine passed on `main` at 478e9ed too.
- **Another place was open** in a second Studio window. A small program stood between BetterStudio and Studio's MCP server, let calls through to the fixture's window alone, and logged each one: none went to the other window.
- **Scrubbing:** Studio ids `<studio-id-N>`, instance ids `<unique-id>`, the other window's place `<another-place>`; the JSON is re-indented.

```text
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --exact live_contract live_smoke live_error_texts live_twins live_partial_and_conflict live_template_conflict live_typed_values live_reads_side_by_side live_run_tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 16.75s
```

**Not run:** `live_offline` (it takes the PC off the network, and other work was going on), `live_atomicity`, `live_undo_cost` and `live_player_input_probe` (all three measured on Windows in [run 1](../windows-2026-12-14/)), and the two diagnostics.
