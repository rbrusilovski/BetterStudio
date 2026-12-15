# macOS live run 3 (2026-12-15): PASS

- **Who / where:** Rik, macOS, Roblox Studio 0.750.0.7502041, fixture copy `fixture-run-d.rbxlx` (`fixture-place/1`, Edit mode). Launch: default `StudioMCP`. Run through a Remote Control session on Rik's Mac.
- **Code under test:** `claude/project-thread-ayja3q` at 32c538f (the deep review's fixes: `live_template_conflict`, `live_typed_values`, stricter `live_atomicity`; Rik's `Source` refusal).
- **Scrubbing:** Studio ids `<studio-id>`, instance UniqueIds `<unique-id>`; no home paths were present.

```text
cargo test -p betterstudio-adapter-studio --locked --test live -- --ignored --test-threads=1 --nocapture --skip live_offline
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 71.68s
```

## Findings

- **Template conflict (review fix 2a):** the template's own in-chunk check found the other writer's change: `stale_revision`, `found_by: "template"`, nothing applied (Transparency stayed at the other writer's 0.9), restore succeeded.
- **Typed values (review fix 2b):** Vector3 `Size`, Color3 `Color`, a CFrame turned 90° about Y, and enum `Material` (`Neon`) all `verified`; a second write with the first write's `revision_after` (CFrame turned about X, new Color, `SmoothPlastic`, new Size) also all `verified`: no false conflict. All originals restored.
- **Undo cost:** probe and read left the last undo step at "Assistant 43"; one Cmd+Z reverted both properties of a write (undone step "Assistant 49").
- **Atomicity: INCONCLUSIVE in this run.** The chunk froze Studio for 3057 ms and its readback equals the written 0.6, but the prompt to type 0.95 wasn't relayed to Rik in time, so no person's edit was made (final Transparency 0.6). The interleaving case is proven by run 2 (`../macos-2026-12-14-run2/`) on the same template; the only change since is the new readback assertion, which passed here.
- Smoke (10 cycles, all `verified`), contract (9 tools `matches`, 47 listed), error texts C/D/E/F, partial and conflict (`found_by: inspect`), twins (`ambiguous_path`), player-input probe: same results as run 2.
- `live_offline` was not run (unchanged since run 2).
- JSON files here: the four tests this run added or changed (re-indented). The other six tests' evidence matched run 2 and is summarised above.
