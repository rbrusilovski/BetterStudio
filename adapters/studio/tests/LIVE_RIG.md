# Live check of `rig.inspect` (roadmap 2A)

What only a real Roblox Studio can show, in one sitting of about 20 minutes. Do it once on macOS and once on Windows. Nothing here has been run on a real Studio until a person sends the results back.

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
| `live_rig_during_a_playtest` | Press Play when `NEEDS YOU` says so, and Stop when it says you can | All 19 are read as they are in the edited place |
| `live_rig_matches_the_expected_files` | Nothing | All 19 match their files in `fixtures/rigs/` |

Expected: `2 passed; 0 failed`.

## Part 2: Roblox's own characters

The test rigs are ours, so they can't show a mistake in how we think Roblox builds a character.

1. From the repo root, stop any older daemon and install this branch's `betterstudio`, or the check runs old code. On Windows, first close every AI client that uses BetterStudio, such as Claude Code or Codex: an open one probably keeps the program running (not tried). Then in this order, because Windows can't replace a program that is running:

   ```sh
   betterstudio daemon stop
   cargo install --path sdk/cli --locked
   ```

   If no daemon is running, `daemon stop` says so and exits with 3. If `betterstudio` was never installed, the command isn't found. Both are fine: go on.

2. In an empty folder outside the repo, run `betterstudio connect --init`, and take the `studio_id` that `betterstudio op run studio.probe --json` gives.
3. In that folder, make a file `rig.json` with this in it, with your `studio_id`. For each row below, change `path` to the one the row names and save the file as UTF-8. A file is used because Windows PowerShell 5.1 drops the quotes from JSON typed after `--input`.

   ```json
   {"studio_id": "<id>", "path": "Workspace.TestR15"}
   ```

4. Run this for each row, on both systems:

   ```sh
   betterstudio tool run rig.inspect --input "@rig.json" --json
   ```

To insert a rig, click `Character` in Studio's Avatar tab. It can give every rig the same name, so rename each one in the Explorer as the row says, or two have the same path and the tool refuses it (`ambiguous_path`).

| # | Do this | `path` | Expect in `output.answer` |
|---|---|---|---|
| 3 | Insert an R15 rig and rename it `TestR15` | `Workspace.TestR15` | `is_rig` is true, 15 `Motor6D` or `AnimationConstraint` joints, `roots` is only `HumanoidRootPart`, `faults` is empty |
| 4 | Insert an R6 rig and rename it `TestR6` | `Workspace.TestR6` | 6 joints, `faults` is empty |
| 5 | In `TestR15`, delete the `Motor6D` or `AnimationConstraint` named `LeftElbow` (search the Explorer for it), and nothing else | `Workspace.TestR15` | 14 joints, and `missing_joint` naming `LeftUpperArm` and `LeftLowerArm`. If nothing else held the arm, also `not_connected` naming `LeftLowerArm` |
| 6 | Only if you have a skinned model with bones: insert it and rename it `TestBones` | `Workspace.TestBones` | PASS when `counts.bone` is the number of `Bone`s the Explorer finds in it, and every fault named is true. A big answer is in the file that `output.saved` names instead. Without such a model, write NOT RUN |
| 7 | Only if you have an animation that moves an R6 character's head: in a new R6 rig named `TestTwins`, duplicate `Head` with its joint, so that `Torso` has two `Neck` joints to two parts named `Head`. If Studio numbered the copies' names (it has a setting for that), rename them to `Head` and `Neck`. Set the copied `Neck`'s `Part1` to the copied head. Otherwise the answer is rightly `duplicate_joint` and `not_connected`. Play the animation in the Animation Editor | `Workspace.TestTwins` | `same_name` naming both heads. Write down what moves: both heads, one, or none. There is no PASS or FAIL for that: nobody has checked what Studio does with two parts of one name. Without an animation, write NOT RUN |
| 8 | Look at the undo history | | Note how many steps are new, and their names: at most one "Assistant" step on macOS. The rigs are as you left them |
| 9 | Open a second fixture copy in a second Studio window, and put that window's `studio_id` in `rig.json` | `Workspace.TestR15` | A refusal: `errors[0].details.reason` is `not_found`, since that place has no such rig |
| 10 | Close both Studios without saving, and run it once more | `Workspace.TestR15` | `errors[0].code` is `not_connected`, and the exit code is 7 (`echo $?`, or `$LASTEXITCODE` in PowerShell) |

## Send back

The table rows as PASS, FAIL or NOT RUN with what you saw, the tests' output, the `.json` files and Studio's build. **A fault named on one of Roblox's own characters is the most useful thing to send:** include the whole answer, and say whether its joints are `Motor6D`s or `AnimationConstraint`s.
