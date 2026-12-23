# Live check of `rig.inspect` (roadmap 2A)

What only a real Roblox Studio can show, in one sitting of about 15 minutes. Do it once on macOS and once on Windows. Nothing here has been run on a real Studio until a person sends the results back.

**Only in a copy of the fixture place.** Building the test rigs changes that copy, so close it without saving.

## Prepare

1. Do steps 1 to 3 of [`LIVE.md`](LIVE.md): open one `fixture-run-*` copy, turn on Studio's MCP server and set `BETTERSTUDIO_EVIDENCE_DIR`.
2. Paste the whole of [`build-test-rigs.luau`](../../../fixtures/rigs/build-test-rigs.luau) into the Command Bar (View > Command Bar) and press Enter. `Workspace.BetterStudioTestRigs` appears, with `Läufer One`, `クレーン v1.2`, `Crate` and `Broken` in it. An error in the Output window is a FAIL: send it back.

## Part 1: the tests

From the repo root, on both systems:

```sh
cargo test -p betterstudio-adapter-studio --locked --test live_rig -- --ignored --test-threads=1 --nocapture
```

| Test | You do | It passes when |
|---|---|---|
| `live_rig_during_a_playtest` | Press Play when `NEEDS YOU` says so, and Stop when it says you can | All 18 are read as they are in the edited place |
| `live_rig_matches_the_expected_files` | Nothing | All 18 match their files in `fixtures/rigs/` |

Expected: `2 passed; 0 failed`.

## Part 2: Roblox's own characters

The test rigs are ours, so they can't show a mistake in how we think Roblox builds a character. In an empty folder outside the repo, run `betterstudio connect --init`, and use the `studio_id` that `betterstudio op run studio.probe --json` gives.

```sh
betterstudio tool run rig.inspect --input '{"studio_id":"<id>","path":"Workspace.Rig"}' --json
```

| # | Do this | Expect |
|---|---|---|
| 3 | Insert an R15 rig with Studio's Rig Builder, and run it on that rig | `is_rig` is true, 15 `Motor6D` or `AnimationConstraint` joints, `roots` is only `HumanoidRootPart`, no faults |
| 4 | The same with an R6 rig | 6 joints, no faults |
| 5 | Delete one elbow joint of the R15 rig and run it again | `not_connected`, naming the lower arm |
| 6 | If you have a skinned model with bones, insert it and run it | Its bones are listed. Note any fault that isn't true |
| 7 | Open a second fixture copy in a second Studio window and run it with that `studio_id` | A refusal (`not_found`), since that place has no such rig |
| 8 | Close Studio and run it | `not_connected`, exit 7 |

Then look at the undo history: each run added one "Assistant" step.

## Send back

The table rows as PASS or FAIL with what you saw, the tests' output, the `.json` files and Studio's build. **A fault named on one of Roblox's own characters is the most useful thing to send:** include the whole answer.
