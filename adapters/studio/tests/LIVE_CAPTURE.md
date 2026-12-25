# Live check of `studio.capture` (roadmap 2A)

What only a real Roblox Studio can show, in one sitting of about 30 minutes. Do it once on macOS and once on Windows. All of it was run on macOS on 2026-12-23 with Studio 0.751.0.7511598, most of it at `b8c5a0e`, and the hidden, small and dark views and the notice again at `8a7bbfb`. A trial mark, drawn by hand and not by BetterStudio, told a hidden view from a shown one there in 32 of 32 tries. BetterStudio's own mark was right there on 2026-12-24 at `445bf3b`, but for step 7.8: with Roblox's own interface switched off, a hidden view under a menu passed. What was built against that passed step 7.8 there later that day, at `96535f4`. Nothing here has been run on Windows.

**The mark.** Just before each picture, eight small coloured squares show at the bottom left and at the top left of the 3D view, for about a second. On macOS a hidden view is refused as `view_hidden`. On Windows it is too if Studio draws there as on macOS; if not, as `blank_picture`. Each accepted picture on Windows has the warning that it was judged by the picture alone. **A shown view that is refused as `view_hidden`, on either system, is a FAIL.**

**Only a copy of the fixture place, and nothing private on screen.** A picture shows whatever Studio's 3D view does. Keep the pictures and the evidence folder outside the repo, which is public.

## Prepare

1. Do steps 1 to 3 of [`LIVE.md`](LIVE.md): open one `fixture-run-*` copy, turn on Studio's MCP server and set `BETTERSTUDIO_EVIDENCE_DIR`. Put the terminal beside Studio, not over it, and leave the 3D view in front.
2. Quit Claude Code and anything else that uses BetterStudio. On Windows a running program can't be replaced, so the order matters: first stop, then install.
3. From the repo root, stop an older daemon and install this branch's program. If `betterstudio` isn't found, nothing is installed yet: go on.

   ```sh
   betterstudio daemon stop
   cargo install --path sdk/cli --locked
   ```

## Part 1: the tests

From the repo root, on both systems. Leave Studio alone, except where a line says `NEEDS YOU`.

```sh
cargo test -p betterstudio-adapter-studio --locked --test live_capture -- --ignored --test-threads=1 --nocapture
cargo test -p betterstudio-core --locked --test live_capture -- --ignored --nocapture
```

| Test | You do | It passes when |
|---|---|---|
| `live_capture_by_hand` | What each `NEEDS YOU` line says, within 90 s (20 s to minimise). `shown: seen` can come while Studio is still minimised, because it may go on drawing: bring it back all the same | A playtest gives the player's view, and another camera is refused there (`camera_in_playtest`) and moves nothing; a minimised window is refused or gives a live picture; a script tab in front is refused (`view_hidden`; `blank_picture` or `not_drawing` on Windows); a camera that moves gets a warning |
| `live_capture_in_edit` | Nothing, for about a minute | Pictures from your camera and from two others, and five cancels; your camera is back each time |
| `live_capture_after_a_kill` | Nothing, for about two minutes | The daemon is really killed while the camera is moved. The next daemon's capture puts your camera back; and after a second kill, Studio does it by itself within the time limit |

Expected: `2 passed`, then `1 passed`. `inconclusive` means that no kill came at the right moment: run that test again. A step you miss is listed at the end, and the others still run.

One test alone, for example the first:

```sh
cargo test -p betterstudio-adapter-studio --locked --test live_capture live_capture_by_hand -- --ignored --nocapture
```

Then look yourself:

- **1a.** Open the pictures in the evidence folder. `edit-here` shows what your 3D view showed. `edit-aside` looks down at the middle of the place from a corner, and `edit-above` straight down. `play`, `play-here` and `play-back` show the playtest. `minimised`, if there is one, looks straight down. `script-tab` may be white: it was refused, and is only saved to look at. `view-again` shows the 3D view. Does any picture show something else, such as Studio's own panels, or an older view?
- **1b.** Is the 3D view where you left it, with no coloured squares on it? Is any square in a picture that was given? Neither may be.
- **1c.** Note `frames` in the `.json` file for `edit-here` and `minimised`.
- **1d.** Was Studio really minimised when `minimised` was taken? The test can't tell. If not, nothing was tested: run it again.

In Part 2, after 2b, run `aside.json` twice more. With a script tab in front it must be refused (`view_hidden`; `blank_picture` or `not_drawing` on Windows). With Studio minimised (macOS: with Stage Manager off too, so that it goes to the Dock) it must be refused, or its picture must be the view from that camera, as in 2b. Any other picture is a FAIL.

Then a small view. The view's size is in `output.answer.viewport`, or in `details.viewport` of a refusal. **A hidden view that ends as `succeeded` is a FAIL that must be fixed before anything else: keep its picture.** Only the menu of step 8 is different, and only on Windows.

1. Dock panels beside and below the 3D view until it is as narrow and as short as they allow. Run `here.json`. `view_too_small` or `blank_picture` is no FAIL here: a good picture can be refused in a small view, and the message must say to make it bigger. Do so a little at a time until it is `succeeded`. Note each `viewport`, and the picture's `width` and `height` at the end. It is a FAIL if that takes a view of more than about 600 by 600.
2. Without changing the panels, put a script tab in front and run `aside.json`. It must be refused (`view_hidden`, `blank_picture`, `not_drawing` or `view_too_small`). Then, with the tab still in front, make the room for the 3D view smaller still and run it again: refused too.
3. Look at Studio's 3D view with its view cube showing, if it does, once small and once big: does the cube stay the same size? Note it.
4. Studio may report a bigger view than is on screen. Make the 3D view's room small, and simulate a phone with Studio's device simulator, then a device with a 1920 by 1080 screen. For each, run `here.json`, put a script tab in front, and run `aside.json`: the second must be refused. Note `viewport`, how big the view looks on screen, the picture's size and any warning. Then turn the simulator off.
5. Windows only: note the screen's scale (Settings > System > Display). Set it as high as it goes, 300% or more if it can, and restart Studio. Make the 3D view about 480 by 480 by its `viewport`, put a script tab in front and run `aside.json`: it must be refused. Then set the scale back.
6. A notice on the view, on macOS and Windows.
   1. Give the 3D view its usual size again and leave it in front. Open the Command Bar (Window > Script menu, or Ctrl+9 on Windows and Cmd+9 on macOS), paste all of the lines below into it at once and run them with its Run button, or Ctrl+Enter (Cmd+Enter on macOS). Several lines need File > Beta Features > Multi-line Command Bar. Without that, put them behind each other on one line, with a space between, and press Enter. A dark box like a plugin's notice appears at the bottom right of the view. If it says that it may not write to `CoreGui`, change the last line to `gui.Parent = game:GetService("StarterGui")` and note that. If no box appears at all, this step is NOT RUN: say what you saw.
   2. Run `here.json`: `succeeded`, and the picture shows the view. Only the view decides. Note whether the box is in the picture too: on macOS a box in `CoreGui` wasn't, one in `StarterGui` would be, and on Windows nobody has looked.
   3. Put a script tab in front and run `here.json` and `aside.json`: both must be refused, on macOS with `view_hidden`.
   4. Go back to the 3D view and make it small **while it is in front**, because a hidden view keeps reporting its old size. Aim for about 400 by 450. If `here.json` gives `view_too_small`, that is no FAIL: make the view a little bigger. Then put the script tab in front and run both files again: refused.
   5. If a real plugin's notice is there, such as Rojo's, do 2 and 3 with that too.
   6. Take the box away with the 3D view in front: `game:GetService("CoreGui").CaptureTestNotice:Destroy()`, or with `StarterGui` in it if you used that.

```lua
local gui = Instance.new("ScreenGui")
gui.Name = "CaptureTestNotice"
local box = Instance.new("TextLabel")
box.Size = UDim2.fromOffset(340, 107)
box.AnchorPoint = Vector2.new(1, 1)
box.Position = UDim2.new(1, -5, 1, -5)
box.BackgroundColor3 = Color3.fromRGB(40, 40, 48)
box.TextColor3 = Color3.new(1, 1, 1)
box.TextSize = 18
box.TextWrapped = true
box.Text = "A test notice, as a plugin would draw it on the view."
box.Parent = gui
gui.Parent = game:GetService("CoreGui")
```

7. The mark itself, on macOS and Windows. Run every case with `here.json` and look at the 3D view while you do.
   1. The view shown, five times: `succeeded` each time. Note whether you see the squares flash, and about how long. They may not be in any picture, and must be gone afterwards.
   2. A script tab in front, five times: refused each time. **On Windows this is what decides whether the mark can be trusted there: note for each run whether the reason is `view_hidden` or `blank_picture`.**
   3. In a playtest, the same two, once each.
   4. Studio minimised, on macOS to the Dock with Stage Manager off: refused.
   5. Studio's view cube off (View > Show View Selector) and a script tab in front: refused. Switch it on again.
   6. A true night. In the Command Bar run `print(game:GetService("Lighting").ClockTime)` and note the number, then `game:GetService("Lighting").ClockTime = 0`, and turn the camera to the empty sky. The view shown: on macOS `succeeded`, with a warning that more than half of it is black. On Windows it may be `blank_picture`: known. With a script tab in front: refused. Then set the noted number again.
   7. Killed in between. Run `aside.json`, and stop the daemon by force as soon as the squares show (macOS: `pkill -9 -f 'betterstudio daemon run'`; PowerShell: `Get-Process betterstudio | Stop-Process -Force`). Wait 10 seconds without capturing. The squares must be gone, and this line in the Command Bar must print `nil`: `print(game:GetService("CoreGui"):FindFirstChild("BetterStudioCaptureMark"))`. It is hard to hit: try up to five times, and before each new try run `betterstudio connect` to start the daemon again. If the squares never showed when it was killed, this case is NOT RUN.
   8. In a playtest with Roblox's own interface switched off. To switch it off or on, click the 3D view and press Ctrl+Shift+G (Cmd+Shift+G on macOS): Roblox's own buttons at the top left go or come back. **First the bare count, which decides whether BetterStudio can notice this at all.** Press Play, and in the client's Command Bar print `game:GetService("Stats").UI2DTriangleCount`, add a `ScreenGui` with 50 `Frame`s to `CoreGui`, and print it again after half a second: it should be 100 higher, and go back when they are taken away. Then with the interface switched off, and again with a script tab in front too: it must not rise. **If it rises there, stop: what follows can't be trusted.** With the interface off Studio draws no mark. Do what follows without a menu, and with step 8's menu (its lines are below; make it before you press Play).
      - A script tab in front: refused, without the menu as `blank_picture` and with it as `menu_covers_view`. **`succeeded` with the menu is a FAIL that must be fixed first.**
      - The view shown, with the menu: refused as `menu_covers_view`. That is meant. Without the menu: `succeeded`, with the warning that it was judged by the picture alone.
      - Press the keys again, and see the buttons come back. The view shown, with and without the menu: on macOS `succeeded`, without the warning that it was judged by the picture alone. With that warning, or refused, Studio's count of what it draws is no use there: note it. On Windows note what you get. A refusal has `details.playtest`: whether the mark was counted, and how much the interface may cover.
      - Whether it carries over into Edit: with the menu, press Play, switch the interface off, and press Stop. A script tab in front: on macOS only `view_hidden` is a PASS. Then press the keys in Edit, and again. On macOS the interface was back after Stop, and the keys did nothing in Edit.
      - Boards. Take the menu out, press Play again, switch the interface off, and add a large, colourful `BillboardGui` with `AlwaysOnTop` to `PlayerGui`. A script tab in front: note whether its colours are in Studio's own picture. Then switch the interface on and do the same with the view shown. Then both once more without `AlwaysOnTop`. Afterwards press Stop, and put the menu back. On macOS a board with `AlwaysOnTop` was in neither picture. Without it, a board in `Workspace` was in the picture of the shown view and not in that of the hidden one.
      - Then with a `LocalScript` in `StarterPlayer > StarterPlayerScripts` that says `game:GetService("StarterGui"):SetCoreGuiEnabled(Enum.CoreGuiType.All, false)` instead of the keys. A script tab in front: refused, on macOS with `view_hidden`. Afterwards press Stop, and take the script and the menu out.
   9. With a script tab in front, make the room for the 3D view much smaller, both ways, and run `here.json`: refused, on macOS with `view_hidden`. With step 8's menu showing, again.
   10. Show the 3D view and make it its usual size again. Compare the undo history before and after five runs of `here.json`: note how many steps are new, and their names. None may be about the squares.

8. Whether Studio draws a place's own menu on a hidden view. With the 3D view in front, run the lines below in the Command Bar: a menu of coloured tiles covers the view. Run `here.json`: the picture shows the tiles. Put a script tab in front and run `here.json` again. On macOS it must be refused with `view_hidden`. On Windows note the reason: `succeeded` with the tiles on it, and with the warning that it was judged by the picture alone, is a known limit there. Close the place without saving afterwards.

   ```lua
   local gui = Instance.new("ScreenGui")
   gui.Name = "CaptureTestMenu"
   gui.IgnoreGuiInset = true
   for x = 0, 9 do
   	for y = 0, 9 do
   		local tile = Instance.new("Frame")
   		tile.Size = UDim2.fromScale(0.1, 0.1)
   		tile.Position = UDim2.fromScale(x / 10, y / 10)
   		tile.BorderSizePixel = 0
   		tile.BackgroundColor3 = Color3.fromHSV(x / 10, 0.7, 0.4 + y / 20)
   		tile.Parent = gui
   	end
   end
   gui.Parent = game:GetService("StarterGui")
   ```

## Part 2: from the command line and from Claude Code

In an empty folder outside the repo, run `betterstudio connect --init`. `betterstudio op run studio.probe --json` gives the `studio_id`. Then make two files there. Put your own ID in the first line.

macOS:

```sh
id='<studio_id>'
echo "{\"studio_id\":\"$id\"}" > here.json
echo "{\"studio_id\":\"$id\",\"camera\":{\"position\":[60,45,60],\"look_at\":[0,5,0]}}" > aside.json
```

Windows PowerShell (`-Encoding ascii` matters: `>` writes a kind of file that BetterStudio refuses):

```powershell
$id = '<studio_id>'
Set-Content -Encoding ascii here.json ('{"studio_id":"' + $id + '"}')
Set-Content -Encoding ascii aside.json ('{"studio_id":"' + $id + '","camera":{"position":[60,45,60],"look_at":[0,5,0]}}')
```

The command, with one of the two files:

```sh
betterstudio tool run studio.capture --input "@here.json" --json
```

To see its exit code, run `echo $?` on macOS or `echo $LASTEXITCODE` in PowerShell right after it.

Before 2a, note the newest few steps in Studio's undo history (the arrow beside Undo).

| # | Do this | Expect |
|---|---|---|
| 2a | Run it with `here.json` | `succeeded`; the file in `output.answer.picture.file.path` opens and shows the 3D view. Note how many undo steps are new, and their names: none or one "Assistant" step on macOS |
| 2b | Run it with `aside.json` | `succeeded`, from that camera; yours is back. Undo steps as in 2a |
| 2c | Run it with `aside.json` and press Ctrl-C as soon as the view jumps. If it ends first, try again | `cancelled`; your camera is back, or the message says it may not be |
| 2d | Press Play, then run it with `here.json`, then with `aside.json`. Look at the undo history after you press Stop | First: `mode` is `play`. Say whether undo steps were added. Second: exit 7, `camera_in_playtest`, not retriable, it says to leave out `camera`, and the view doesn't move |
| 2e | Open a second fixture copy, with another name, in a second Studio window. Turn its camera until its view is clearly different, with part of the place still in it (a view of one flat colour counts as blank). `betterstudio op run studio.probe --json` lists both; make `here.json` with each `studio_id` in turn and run it. Then close the second copy, and make both files again with the first copy's ID | Each answer names its own place, and its picture shows that window's view |
| 2f | Run it with `aside.json`, and press Play in Studio at the same moment. Try a few times | A picture whose `mode` is right, or a failure. Never an `edit` answer with a playtest in the picture. The first picture after Stop has darker ground than the next: known, not a FAIL |
| 2g | Run it with `aside.json`, and close the place **without saving** at the same moment | A failure, or a right picture if it was taken before the place closed. Never a picture of something else |
| 2h | Open the copy again. A reopened place has a new ID: run `betterstudio op run studio.probe --json`, make `here.json` and `aside.json` again with it, and run `betterstudio connect`. Then register the MCP server as step 7 of [`sdk/cli/LIVE.md`](../../../sdk/cli/LIVE.md) says, and ask Claude Code: "Take a picture of the place open in Studio and tell me what it shows". Then quit it and run `claude mcp remove betterstudio` | It runs `studio.capture` through `tools`, opens the file and describes the fixture place |
| 2i | In the copy, add a `LocalScript` to `StarterPlayer > StarterPlayerScripts` with the lines below the table. Press Play, run it with `here.json`, and look at the Output window before you press Stop | The run says `succeeded` and `mode` is `play`; otherwise nothing was tested: fix that and run it again. Then only `false false`. A `true` means that a game's scripts can reach what BetterStudio keeps: report it as a FAIL |
| 2j | Close Studio and run it with `here.json` | `not_connected` with `details.reason` `studio_not_listed`, exit 7 |

For 2i:

```lua
while true do
	print(rawget(_G, "BetterStudioCapture1") ~= nil, rawget(shared, "BetterStudioCapture1") ~= nil)
	task.wait(0.2)
end
```

## Send back

Each test, 1a to 1d, the script tab, minimised and small view steps, and 2a to 2j as PASS or FAIL with what you saw, the tests' output, the `.json` files, every `viewport` you noted, the screen's scale on Windows, and Studio's build. Look through the pictures before you send any. Close the copies without saving.
