# Live check of `studio.capture` (roadmap 2A)

What only a real Roblox Studio can show, in one sitting of about 20 minutes. Do it once on macOS and once on Windows. Nothing here has been run on a real Studio until a person sends the results back.

**Only a copy of the fixture place, and nothing private on screen.** A picture shows whatever Studio's 3D view does. Keep the pictures and the evidence folder outside the repo, which is public.

## Prepare

1. Do steps 1 to 3 of [`LIVE.md`](LIVE.md): open one `fixture-run-*` copy, turn on Studio's MCP server and set `BETTERSTUDIO_EVIDENCE_DIR`. Leave the 3D view in front.
2. Note how many steps Studio's undo history has (the arrow beside Undo).

## Part 1: the tests

From the repo root, on both systems:

```sh
cargo test -p betterstudio-adapter-studio --locked --test live_capture -- --ignored --test-threads=1 --nocapture
```

| Test | You do | It passes when |
|---|---|---|
| `live_capture_abandoned` | Nothing, for about 80 s | BetterStudio disappears while the camera is moved, and Studio puts it back by itself |
| `live_capture_by_hand` | What each line with `NEEDS YOU` says, within 90 s | A playtest gives the player's view; a minimised window and a script tab in front are refused (`not_drawing`); a camera that moves gets a warning |
| `live_capture_in_edit` | Nothing, for about a minute. Don't touch the camera | Pictures from your camera and from two others, and five cancels; your camera is back each time |

Expected: `3 passed; 0 failed`. Then look yourself:

3. Open the pictures in the evidence folder. `edit-here` shows what your 3D view showed. `edit-aside` looks down at the middle of the place from a corner, and `edit-above` straight down. `play` and `play-aside` show the playtest. Say whether any picture shows something else, such as Studio's own panels, or an older view.
4. Is the 3D view where you left it?
5. The undo history grew only by "Assistant" steps. In the evidence, a capture with no camera should have added two and one with a camera three.

## Part 2: from the command line

In an empty folder outside the repo, run `betterstudio connect --init`, and use the `studio_id` that `betterstudio op run studio.probe --json` gives.

```sh
betterstudio tool run studio.capture --input '{"studio_id":"<id>"}' --json
```

| # | Do this | Expect |
|---|---|---|
| 6 | Run it | `succeeded`; the file in `output.answer.picture.file.path` opens and shows the 3D view |
| 7 | Add `"camera":{"position":[60,45,60],"look_at":[0,5,0]}` and press Ctrl-C at once | `cancelled`; your camera is where it was |
| 8 | Open a second fixture copy in a second Studio window. Run it once with each `studio_id` | Each answer names its own place, and its picture shows that place |
| 9 | Run it, and press Play in Studio at the same moment. Try a few times | A picture whose `mode` is right, or a failure (`view_changed` or another). Never an `edit` answer with a playtest in the picture |
| 10 | Run it, and close the place **without saving** at the same moment | A failure, never a picture described as that place |
| 11 | Close Studio and run it | `not_connected`, exit 7 |

## Send back

The table rows and points 3 to 5 as PASS or FAIL with what you saw, the tests' output, the `.json` files and Studio's build. Look through the pictures before you send any. Close the copies without saving.

If `live_capture_by_hand` stops at `minimised` or `script-tab`, Studio goes on drawing its view there. Then say whether the picture it saved is right: if so, that isn't a fault.
