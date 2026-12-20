# 1.11 property-level conflicts: live run on macOS (2026-12-19)

- Worktree HEAD: `1c647f6d980932d1b1586073f602cfd46b894377` (claude/project-thread-cxdkoe, PR 18)
- `betterstudio --version`: `betterstudio 0.0.0`
- `claude --version`: `2.1.350 (Claude Code)`
- Studio build (d0.json): `0.751.0.7511587`
- Place: `fixture-run-c.rbxlx`, a fresh copy of `fixtures/roblox/fixture-place.rbxlx`. It was closed without saving and is byte-identical to the fixture afterwards.
- Revisions: R1 `studio:<studio_id>:1`, R2 `:2`, R3 `:3`, R4 `:4`.

**Result: 12 of 12 steps PASS.** Three of them (3, 4, 8) pass with one difference: BrickColor is reported next to Color (see D1).

## Steps

| Step | Result | Exit | Checked | Studio after |
|---|---|---|---|---|
| Setup | PASS | connect 0, d0 0 | `fixture_version` `fixture-place/1`, `place_name` `fixture-run-c.rbxlx` | Size 4,1,4, Color 1,1,1, Transparency 0 |
| 1 | PASS | 0 | R1 = `:1`, `changed_since_last_read` false, no `changed_properties` | |
| 2 (edit) | PASS | n/a | Color set to 255,0,0 | Red, Size 4,1,4 |
| 3 | PASS, D1 | 0 | R2 = `:2`, `changed_since_last_read` true. `changed_properties` has **2** entries: `BrickColor` "Institutional white" → "Really red" and `Color` "1, 1, 1" → "1, 0, 0" | |
| 4 | PASS, D1 | 0 | `succeeded`, Size change `verified` (readback 4,2,4), `rebased_from` R1, `revision_before` R2, `revision_after` R3. One warning: "…moved from revision R1 to R2 (BrickColor, Color changed), and no property this write sets changed…" | Size 4,2,4, still red |
| 7 (Undo) | PASS | n/a | **One** Undo. It reverted only step 4's write (redo stack top became that write's undo step; undo stack top became the step 2 Color edit) | Size 4,1,4, **still red** |
| 5a (edit) | PASS | n/a | Size set to 6,1,4 | Size 6,1,4, red |
| 5b | PASS | 0 | R4 = `:4`. `changed_properties` has exactly one entry: `Size` "4, 2, 4" → "6, 1, 4" | |
| 5c | PASS | 6 | `stale_revision`, `reason` `revision_moved`, `cause` `properties_changed`, expected R3, current R4. `properties` is `[Size: baseline {4,2,4}, live {6,1,4}]`, there is no `other_changed`, and the change is `planned` | Size stays 6,1,4 |
| 5d | PASS | 6 | The text ends with `conflict (revision_moved): to see what is there now, run …studio.read…`, then `  changed since your revision, and set by this write: Size`, then the `Size: baseline …, live …` line | |
| 6 | PASS | 6 | `revision_moved`, `cause` `revision_mismatch`, current R4, `other_changed` `["Size"]`, no `properties` | Transparency stays 0 |
| 8 | PASS, D1 | 0 / 0 | `scene_read` → `studio.read` returned R4, Transparency 0. Then the Color edit (0,255,0) with no read in between. `scene_change` → `studio.set_properties` with `expected_revision` R4 came back `succeeded`, Transparency `verified` 0.5, `rebased_from` R4, `revision_after` `:6`. Warning: "Someone else changed BrickColor, Color … since BetterStudio last read it, none of them a property this write sets, so BetterStudio recorded what Studio has now as revision …:5 and wrote on it." Claude Code told the user about the other edit. | Green, Transparency 0.5 |
| 9 | PASS | 0 | `outcome` `stopped`, `pgrep -fl betterstudio` printed nothing | Place closed without saving |

## Differences from core/LIVE.md

- **D1 (steps 3, 4, 8): BrickColor appears next to Color.** Setting `Color` also changes Roblox's derived `BrickColor` property, so `studio.read` lists two `changed_properties` entries, and the rebase warnings say "BrickColor, Color". LIVE.md expects exactly one entry (`Color`). A Properties-panel edit would very likely do the same, because BrickColor always follows Color. Either LIVE.md's Expect column should allow BrickColor, or the diff should leave out derived properties.
- **D2 (steps 2, 5a, 7, 8.2): how the Studio edits were made.** Studio's window was on a different macOS Space from the full-screen app in front, and macOS would not move it, so the Properties panel couldn't be clicked. Every "You" edit was made through Studio's own MCP (`execute_luau`, setting the property directly, the way a plugin or the command bar would). Studio records each such call as its own undo step ("Assistant N"), the same shape as a panel edit. The step 7 Undo was Studio's `ChangeHistoryService:Undo()`, once, not Cmd+Z.
- **D3 (setup): connect run non-interactively.** First `betterstudio connect --init --json`, which initialised the folder, started the daemon, and exited 2 listing one Studio (`fixture-run-c.rbxlx`). Then `betterstudio connect --studio <studio_id> --json`, which exited 0. `connect` reported `access: read_only` (`max_access: read_write`), and writes worked anyway.
- **D4 (step 8): run with `claude -p`,** as the one-shot prompt describes, with `--strict-mcp-config` and only `scene_read` and `scene_change` allowed. Claude Code also tried `describe_operation` twice. Both were denied because that tool wasn't allowed, and it went on without them. In step 8.2 the write's `revision_before` is R4 (the expected revision), while the warning says it wrote on `:5`. In step 4 `revision_before` was the rebased revision R2. This may be worth a look. Tool calls and replies are in `step8-calls.txt`.
- **D5 (step 9): closing the place.** Closed with File > Close Place. The save prompt went away without a Save. The file's mtime and bytes are unchanged from the fresh copy.

Files: `exits.txt`, `d*.json` (`d5c.json` is text), `step8-1.json`, `step8-2.json`, `step8-calls.txt`. The Studio id is replaced by `<studio_id>`, and home paths and the user name are scrubbed.
