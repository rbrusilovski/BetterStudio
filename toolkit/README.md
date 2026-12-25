# toolkit

What BetterStudio's production tools share (spec §13.3, §19, §20; roadmap 2A). Shared logic goes here; never copy code between skills.

So far it holds:

- `process::run`, in this folder's own crate: runs another program with a limit on its time and memory, and stops everything that program started.
- `blend`, in the same crate: reads `.blend` files itself, and makes the clean copies that Blender is given.
- `blender`, in the same crate: finds Blender and runs BetterStudio's own scripts in it, in a sandbox where the system has one.
- `picture`, in the same crate: opens a PNG or JPEG all the way, refuses a damaged one, and tells a picture that shows something from one flat colour, or one that is mostly exactly one colour.
- `rig`, in the same crate: says what a rig's joints connect and which faults it has, from a plain list of its parts.
- [`model-file/`](model-file/README.md): reads a `.glb` model file into plain data, and lists what Studio can't take (roadmap 2E).
- [`skill-package/`](skill-package/README.md): reads and checks skill packages and a project's lock file (roadmap 2B).
- [`skill-store/`](skill-store/README.md): installs, updates, rolls back and removes a project's skills, and hands out only the exact bytes the lock file names (roadmap 2B).
- [`text-meaning/`](text-meaning/README.md): turns a text into numbers that are alike for texts that mean the same, with one small model (roadmap 2H).

Layout and conventions: [decision 0004](../docs/decisions/0004-repo-layout-and-conventions.md).

A **tool** is an operation of the daemon, so `core/src/tools/` holds what makes one a tool. The rest of this page covers running programs and tools.

**`knowledge.check` is a tool so that it can be cancelled, and differs from the others.** Its `output` is the answer itself, without `answer` or `saved`: a long one comes in parts (`more`). It is never given again. It does count as one of the eight that run at once. [`knowledge/README.md`](../knowledge/README.md) describes it, with its own reasons for a failure.

## Using a tool

```sh
betterstudio tool list
betterstudio tool describe <name>
betterstudio tool run <name> --input '{...}' --json
```

Over MCP, the same tools are in `tools`, and `describe_operation` gives one's full description. The text of `tools` has a few words for each tool and what it needs, and says once for all of them how long they may take, that they change nothing and that none costs money. **Add a new tool's few words to `WORDS` in `sdk/cli/src/mcp/tools.rs`.** Without them it gets the first sentence of its `description`, so make that say what the tool is for. A tool that costs money needs a person's approval, and is in no family until there is a way to ask for it. The text also says that the tools that need Studio empty its Redo: a test fails when that stops being true. Both ways ask the same daemon and get the same answer. A tool that changes something needs `--write`, and over MCP it is in the family for what it changes, such as `scene_change`, so that `tools` stays read-only. `knowledge.check` is in `knowledge`, with everything else about Roblox's API.

## The tools

### `mesh.inspect`

Says what is in a `.blend` file: its objects and how they are nested, and each mesh's bounds, face count, materials and UV maps, with the units and axes the numbers are in. It names the object for each fault it finds: faces with no area, edges shared by more than two faces, missing UVs, a missing picture and a negative scale. It needs Blender 5.2 or later, reads files up to 200 MB and may work for 120 s. At its limit it has 5 s to stop its programs and say so.

```sh
betterstudio tool run mesh.inspect --input '{"file":"assets/crate.blend"}' --json
```

What it doesn't do:

- **Rigs, animation and what modifiers make.** Meshes are described as they are before modifiers. Copies made by collection instances aren't looked into. An object's `not_inspected` says what is left out of it.
- **Say for certain where everything is.** An object is where Blender shows it on the frame the file was saved at, hidden or not. If its place depends on something the clean copy below doesn't have, `not_inspected` says so, also for whatever follows that object and when that something is in a linked file. These are: a physics simulation, a script, a driver's formula (such as `var * 2` or `frame / 4`), unless it only names the driver's one variable, NLA tracks, a path, a bone that bends, a group of points, a final shape that isn't the mesh's own, a custom property, some constraints, and an animation with a change that isn't read, or of a setting instead of a number. It is said with some to spare: such an object can also be where the answer has it.
- **Open pictures.** It checks only that a picture's file is there, and only for the pictures in the image and environment nodes of the materials on the inspected objects, in node groups too. Pictures anywhere else, such as in a Displace modifier's texture, a brush or the world, aren't checked. A picture whose path leads out of the project is reported as `outside_project`, whether it exists or not, and never opened, although finding out where the path leads can ask the system about it. One exception: if a link inside the project leads out of it, the status is `outside_project` when there is something at its end and `missing` when there is nothing, so the answer does tell which. Of a row of pictures only the one its path names is looked for, and if that isn't there the status is `not_checked`.
- **Follow links out of the project.** A file that links to another `.blend` outside the project folder, or on a network share, is refused (`path_outside_project`), and that file is never opened. The message names the file that has the link, and says to move the linked file into the project or to pack all links into `file`. What is packed in `file` is used wherever it is linked, also by a linked file, as in Blender; what a linked file has packed itself isn't looked at, as in Blender. If all that is used from it is packed in this file, as Blender 5.2 does for Shade Auto Smooth and can do with assets, there is nothing to follow and it isn't refused. A linked file that isn't there gives a warning that names it. One that can't be read is refused by name.
- **Describe any number of things.** A file with too much in it is refused, and what was asked for can be made smaller: an answer over 64 MB is `bad_value`, and `details.names` leads to a file with the names of all objects, to choose from. More than about 8 MB of paths to pictures (some 60,000 pictures) is `too_many_pictures`.
- **Read every old file.** One saved by a Blender from before 2.80, on a big-endian computer or by a 32-bit Blender is refused with what to do.

**Blender never opens the file, only a clean copy.** Just opening a `.blend` can make Blender write and delete whole folders that a simulation in it names, and read files anywhere, with scripts turned off too. So BetterStudio reads the file itself (`blend`, in Rust) and writes a copy into the run's private folder. It holds only the fields on a list (`KEPT` in `src/blend/clean.rs`), and zeros for the rest: the points, edges, faces and UV maps of meshes, and what places an object, such as its parent, bones, constraints and animation curves. There is no path in it except to the other clean copies, and no script, simulation, cache, modifier, picture, font or sound.

**No Python from the file runs.** Turning scripts off isn't enough for that: Blender still gives a driver's formula to a restricted Python when its own small calculator can't work it out. So the copy never holds a formula, not even a simple one. Where a formula only names the driver's one variable, the copy has the average of all variables instead, which is the same. Any other is left out, and what it moves is marked in `not_inspected`. Whatever else is wrong with a file, there is no text in the copy that Blender could take for Python.

A `.blend` also describes its own fields, and Blender reads that its own way: a field with another type, length or number of stars than its own is converted, cut off or taken for one that isn't there. BetterStudio doesn't try to know how. Each field it reads or keeps has to be written exactly as some Blender from 2.80 to 5.3 writes it, and a file in which one isn't is refused (`unsupported_file`). `src/blend/shapes.rs` has the list, made from what the last release of each of those 25 Blenders says of itself. The description in the copy is put together from what was read, so Blender can't read another one.

Every link between the parts that are kept has to lead to a part of the right kind that is in the copy, and every stored number that chooses between things has to be one that Blender knows. A file in which one doesn't fit is refused. An animation or a driver could still set such a number to anything, so those that don't set one of the plain numbers on another list (`src/blend/paths.rs`) are switched off in the copy. Materials, pictures and modifiers are read by `blend` as well.

What a later Blender adds isn't on the lists, so it isn't in the copy either. A file saved by one newer than the lists were checked against (`NEWEST_KNOWN`, now 5.3) gives a warning, and is refused if that Blender changed a field that is read here. Then the new way has to be added to `shapes.rs`.

Blender also starts with its factory settings and with scripts turned off. The one script it runs is BetterStudio's own. The file itself is never changed. Names and other text in it are data.

**What a file can use is limited from outside.** A small file can be made to need all the memory or time there is, also in BetterStudio's own reading. So the daemon never reads a `.blend` itself. It checks the paths, copies the files into a private folder and starts its own program a second time, only to read them (`core/src/tools/reader.rs`). That reader and Blender are both programs that the daemon can kill at any moment, so nothing in a file can outlast the time limit or a cancel, and if one breaks down only its own run fails:

| | Most memory | When it uses more |
|---|---|---|
| The reader | 2 GB | `invalid_request`, `too_much_memory` |
| Blender | 8 GB | `invalid_request`, `too_much_memory` |
| All that tools run at once, together | half of the computer's memory | the one that uses the most is stopped: `internal`, `tools_use_too_much_memory`, `retriable`. If that one is over it by itself, `too_much_memory` as above |

`details.limit_bytes` of `too_much_memory` says which limit it was, and the message what to leave out. Memory is looked at every 10 ms, so a program can go over its limit for a moment. On Windows the system also refuses it any more at a quarter above the limit, and the program can then break down instead.

A reader that breaks down gives `reader_failed`, and one that can't be started `reader_not_started`. A program that ended by a signal to stop, such as Linux sends when memory runs out, gives `program_killed`, `retriable`, also if it was only asked its version. Nothing shows who sent it: a file that broke Blender can do that too. On Windows a signal can't be told from a failure, so there it counts as the program's own failure.

A file is also refused (`too_large`) if it holds over 2 GB unpacked, over 4,000,000 parts, or a part over 256 MB that has to be looked through. Blender's result may take 128 MB, twice the largest answer.

**Disk space has no guard, only a sum.** The copies for one run may take 4 GB together, counting the file and all it links to, but what is being written when that is reached comes on top. Allow about 8 GB of free space in the temporary folder for a run at its worst; an ordinary one needs a few times the size of its files. If the disk is full, the run fails (`no_private_copy`, or `program_failed` if it was Blender that couldn't write). Where the temporary folder is kept in memory, as on some Linuxes, the copies use memory that the limits above don't count.

**What this can't stop:** a mistake in Blender's own code. A file made for it could still try to break Blender with nothing but meshes, objects and animation curves whose parts all fit together. Blender would then run whatever the file wants. In the sandbox (below) that reaches little, but its answer can be false. Without one it has the rights of the person whose computer it is: treat a `.blend` from a stranger with the care you would take before opening it yourself.

**On macOS and Windows, Blender opens a file only inside a sandbox** ([decision 0020](../docs/decisions/0020-blender-sandbox.md)). Linux has none. Every answer says whether there was one, and so does every error of a run that started Blender on a file. Asking Blender only its version opens no file, so that runs without a sandbox and doesn't count.

| `sandbox`, in the answer or in an error's `details` | Means |
|---|---|
| `{ "on": true }` | Blender was in a sandbox, and a check from inside showed that it holds |
| `{ "on": false, "reason": "not_on_this_system" }` | There was none. A warning says what that means |
| `{ "on": false, "reason": "not_confirmed" }` | It was started in one, but something got through it, or nothing shows that it held. Only ever in an error |

An answer made without the sandbox is never given again for a run with it. On both systems:

- **It can't be turned off.** Which sandbox a system has is decided in `src/blender/sandbox/`, with a file for each system. No input, project file, setting or environment variable has a say.
- **It is checked in every run.** Before Blender opens the file, a script inside it tries to read a file, write one and connect to this computer, all planted for that (`src/blender/sandbox/check.py`). On macOS it also asks for BetterStudio's own arguments, as a stand-in for any other program's. If any of it works, the run ends there (`sandbox_open`). The script prints what it found, because Blender can't take that back once it has opened the file. If its word doesn't come through, that is `sandbox_not_confirmed`, or the error of how the run ended: its time limit, a cancel, `program_killed`, `result_lost` or `tools_use_too_much_memory`. None of them clears the file: it may have broken Blender. There is one exception. If Blender ended by itself and all it printed came through, without the script's word, it never opened the file. The message then says so, and that the sandbox may keep something from Blender that it needs. If something was written outside though the script had found nothing, that is `sandbox_open` too, and the message says that the file may have done it.
- **If it can't start, Blender doesn't run** (`capability_unavailable`, `sandbox_not_started`). The message says why and what to do.

**On macOS** the sandbox is `sandbox-exec`, which is part of macOS, with a profile of our own (rule 3). [`macos.sb`](src/blender/sandbox/macos.sb) is the whole list of what Blender may do, with a reason for each line.

- *Closed to Blender:* everything but its own app, macOS's libraries and its run's folder: no other file, no network, no second program, and no question about other programs.
- *Still open to a broken Blender:* the graphics driver, macOS's own libraries, the names in `/`, the account's name and where its home folder is, the computer's name and model, and what macOS says of the Mac's parts. That tells this Mac from others, for example by its network card's address, but not by its serial number or hardware ID. It can't send any of it anywhere, but it could put it in the answer.
- *Blender has to be an app* (`….app/Contents/MacOS/Blender`), in any folder. Another one is refused.
- *BetterStudio's daemon can't be in a sandbox itself*, such as an agent's, because macOS starts none inside another. Then Blender is refused.
- *If the sandbox starts but keeps something from Blender that it needs*, as could happen on an untried graphics processor or after an update, Blender breaks down in it. That is `sandbox_not_confirmed`.

**On Windows** the sandbox is a less privileged AppContainer, which is part of Windows: no install, no administrator and no question to the person ([decision 0020](../docs/decisions/0020-blender-sandbox.md), rule 4; `src/blender/sandbox/windows.rs`).

- *Closed to Blender:* files outside its run's folder, also on drives whose files carry no permissions, such as most USB sticks; the network, this computer's own ports included; BetterStudio's daemon; other programs, their windows, the screen, the clipboard and saved passwords. It can start no program. Two runs didn't reach each other: with eight at once, none found another's file, process, window or clipboard.
- *Still open to a broken Blender:* reading most of `C:\Windows` and Program Files, so it can see which programs are installed and what they keep beside themselves; most of the computer's part of the registry and a few keys of the person's; and asking Windows' own services. Those we tried refused (the management service, the task scheduler and the download service), but there are many more.
- *Before Blender runs*, BetterStudio asks Windows whether it really holds it this way, besides the check from inside. If not, that is `sandbox_not_started`.
- *Blender has to be in Program Files.* Windows lets a program in the sandbox read little elsewhere, so another one is refused, with what to do. BetterStudio changes no permission on Blender's folder.
- *Another program can be in the way.* All runs share one hidden place for windows (a window station), named after the sign-in. Browsers use it too. Whoever makes it first sets the rights. If that was another program and it keeps the place closed, Blender is refused until that program ends. If it left it more open, as browsers do, a broken Blender may use what is shared there, such as that place's clipboard, and BetterStudio doesn't check for that. It isn't the clipboard of the person's own desktop. The other way round, Chrome, Edge and Firefox worked as usual when they started during a run.
- *It keeps nothing.* Each run has a profile of its own (a folder `betterstudio.blender.…` in `%LOCALAPPDATA%\Packages` and some registry keys). Blender may only read there, though its temporary folder is in it: what it could write, it could also keep from being deleted. All of it goes when the run ends. If something can't be deleted then, because another program has it open for example, nobody is told, and the next run tries again. That run also clears what a killed daemon left.

**What Blender leaves in its folder is taken for a trap.** BetterStudio itself is in no sandbox, so it follows no link there, neither to read the result nor to delete the folder. It reads only an ordinary file with no second name, up to its limit, and never waits for a pipe. Even so, a broken Blender can give a false answer.

**Which Blender runs** is the choice of the person at the computer, never of the input, a project file or an environment variable:

1. The one chosen with `betterstudio blender use <program>`. That is kept in `.betterstudio/blender.json` in the person's home folder, and applies to every project. The command works only in a terminal and asks first.
2. Otherwise the newest one in the usual place: `C:\Program Files\Blender Foundation\` on Windows, `/Applications` on macOS, and `/opt`, `/usr/bin` and `/usr/local/bin` on Linux.

A Blender, or a saved choice, inside the project folder is refused. `details.reason` says what is wrong: `program_missing`, `not_blender`, `blender_too_old`, `blender_in_project`, `blender_choice_unreadable`, or `blender_too_old_for_file` when the file, or one it links to, was saved by a newer Blender. Each message says how to fix it. The other tools don't need Blender.

A Blender that breaks down gives `blender_crashed`. Running the same file again won't help then.

The copies are in private folders, `betterstudio-…` in the system's temporary folder, which only the person's own account can open. On Windows that is because the temporary folder is theirs. They go when the run ends. A Blender that a file has broken can't keep them there by closing its folders to their owner: BetterStudio opens those again. On Windows it still can, and nobody is told. They also stay if the daemon itself is killed or breaks down during a run, or if it is told to stop and a run doesn't end within the time it waits. Nothing removes those later: delete `betterstudio-…` folders there when no daemon runs.

### `asset.import` and `asset.check`

`asset.import` builds a `.glb` file from the project as a new model in the open test place, in Studio only, and reads it back ([decision 0018](../docs/decisions/0018-local-model-build.md)). It uploads nothing. Studio keeps the names, places and sizes when the place is saved, but not the meshes and pictures. It needs `--write`.

`asset.check` reads that model again and compares it with the file. It changes nothing.

### `asset.import_by_hand`

For a prop to keep. Studio's own importer uploads the meshes and pictures, so a person does it, and BetterStudio never does. It works in the open test place, and only for props: a file with a mesh on bones is refused. So is one with a link to anything outside it, or with a picture that can't be read.

1. Without the person's yes for this version of this file, it is refused with `approval_required`. The error says what to show them. They give the yes with `betterstudio asset approve-upload <file>`, which asks in a terminal. Never answer it for them. BetterStudio can't stop an agent that does.
2. With the yes, it notes which meshes are anywhere in the place, gives every step and setting, and answers `waiting_for_person`. Pass them on and end your turn.
3. Run it again with the same input when the person is done, also from another session or after the daemon was restarted.

| `result` | Means |
|---|---|
| `waiting_for_person`, `nothing_arrived` | It is the person's turn |
| `arrived` | All of the file is there. Only this has `done: true` |
| `partly_arrived` | Parts or pictures are missing |
| `not_this_file` | A model with this import's name is there, but doesn't match the file: other settings, somebody changed it, or it is another model |
| `cant_tell` | Something fits, but doesn't have this import's name, so it may be another file. Or it has the name, but no new mesh, or is inside another model, or too little else could be compared. The answer says which, and what to ask the person. Never rename or move the model yourself |
| `gone` | This import, or another model with its name, was there, and isn't any more. The answer says which |

The copy to import has a name of its own (`model_name`), and the person gives the model that name in Studio's import window, where Studio fills in that of the scene in the file, often `Scene`. Only a model whose name ends in the same tag, which is in no other model, and whose meshes have Roblox asset IDs that weren't in the place before, counts as arrived. Another prop that comes in the meantime is listed in `also_there` and ends nothing. Once the import was seen whole, it is known by its own meshes, so the person can rename or move it. A model with another import's tag is never taken for it, not even one with the same asset IDs. Parts that aren't anchored give a warning, and the import still counts as arrived.

What else is new is told from what was there when the steps were given. So the place has to stay open from the steps to the check: after that nobody can tell what is new (`place_closed`, `another_studio`). It never moves, changes or deletes a model. What Studio arranged differently from the file, such as names, is listed and is no fault.

How the yes could be faked, and what the check can't see: [`docs/upload-by-hand.md`](../docs/upload-by-hand.md).

### `studio.capture`

Takes a picture of the 3D view of the place open in Studio, in Edit mode or in a playtest, and saves it in `.betterstudio/answers/`. It needs Studio, with its 3D view showing, and takes at most 60 s; usually a second or two. Put its input in a file, such as `capture.json`:

```json
{ "studio_id": "<from studio.probe>", "camera": { "position": [60, 45, 60], "look_at": [0, 5, 0] } }
```

```sh
betterstudio tool run studio.capture --input "@capture.json" --json
```

Leave out `camera` to take the picture from where the person's camera is. Otherwise it moves for a second or two and is put back. A `camera` only works in Edit mode: during a playtest Studio takes the camera back, so it is refused before anything moves, and the picture is the player's view or none. Positions are in studs, y is up.

The answer names the Studio, the place, `edit` or `play`, the camera's position and direction, the picture's size and file, and the time. BetterStudio reads what the picture is of before and after it is taken, and only says what was the same both times.

**You see a brief flash.** Studio also gives a picture while its 3D view is hidden, of the empty view with whatever is drawn on it. To tell the two apart, BetterStudio draws two small marks of eight coloured squares, at the bottom left and the top left of the view, just before each picture, and takes them away just after. On a Mac they showed for 0.7 to 0.9 s; in a playtest it can be up to half a second more. Studio leaves them out of a picture of a shown view and draws them on a hidden one:

| The mark | The picture |
|---|---|
| Is in it | Refused as `view_hidden`, whatever else it shows, such as a full-screen menu |
| Was on the view, was still there afterwards, and isn't in it | Given, also a black night, which gets a warning. But a picture that is plain in any other colour is refused as `blank_picture`, because a hidden view is plain grey or white, and nobody can see whether Studio really drew the mark |
| In a playtest: the same, but Studio's own count of the triangles it draws didn't rise and fall by exactly the mark | Nothing shows that Studio really drew it. Refused as `menu_covers_view` if the game's own interface may cover 40% of the view or more, or if that can't be read. Otherwise judged by the picture alone, as below |
| Couldn't be drawn, was gone afterwards, or is too small to read in a view under 200 wide or high, or in a picture much smaller than the view | Judged by the picture alone, and a warning says so: refused as `blank_picture` if it shows nothing |

That Studio does so was seen on a Mac in 32 of 32 tries (Studio 0.751, 2026-12-23), with one such mark drawn by hand at the bottom left: in Edit mode and in a playtest, with a script tab in front, minimised, at night, and with a menu over the whole view. BetterStudio's own two marks were right on the same Mac on 2026-12-24 in every case but one: in a playtest, Cmd+Shift+G switches off everything in `CoreGui`, and a hidden view under a full-screen menu then passed as a shown one. That is what the count is for. With it, the same case was refused in 5 of 5 tries there later that day, as were all 39 pictures of a hidden view, and the count rose by exactly the mark's triangles, and not at all with the interface switched off. The count says nothing while the game's own interface keeps changing. Then a menu or a dark scene is refused in a playtest, also with the view shown, and every other picture gets the warning that it was judged by the picture alone. **Nobody has tried any of it on Windows.** Until somebody has, a picture there is refused if the mark is in it, and otherwise judged by the picture alone. If Studio on Windows draws the marks on a shown view too, every picture there is refused as `view_hidden`: safe, but no use.

| `details.reason` | Because |
|---|---|
| `view_hidden` | BetterStudio's mark is in the picture, so the 3D view was hidden: a script or another tab is in front of it, or Studio is minimised. Click the 3D view's tab, also if it already seems to be in front, and try again |
| `view_too_small` | The 3D view is at most 360 by 360. Make it bigger. `details.viewport` has its size |
| `not_drawing`, `drawing_unknown` | Studio wasn't seen drawing the view, so a picture could be an old one |
| `camera_in_playtest` | A `camera` was asked for during a playtest. Nothing moved, and trying again doesn't help: leave out `camera`, or stop the playtest |
| `no_camera`, `other_view` | The place has no camera now, or a playtest shows the server's side |
| `camera_not_kept`, `earlier_camera_not_back` | The camera wasn't moved, because Studio can't keep where it was, or because an earlier capture's camera can't be put back |
| `menu_covers_view` | In a playtest, nothing shows that Studio drew the mark, and the game's own interface may cover 40% of the view or more, or that can't be read. So a hidden view couldn't be told from a shown one. If a menu is open, close it and try again. That may not help if the interface can't be read, for example because of a name tag (a `BillboardGui`) in the player's interface. Next, look whether Roblox's own buttons are at the top left of the 3D view. If they are gone, Roblox's interface is switched off: click the 3D view, press Cmd+Shift+G (Ctrl+Shift+G on Windows) to bring it back, and try again. If they are there, don't press it, because that would switch it off. The game's interface may be changing all the time: then it can help to try again when it stands still. In a view under 200 wide or high the mark can't be used: make it bigger. If nothing of this helps, look in Studio itself. On Windows the mark isn't proven yet, so a large menu, or an interface that can't be read, is always refused there in a playtest. `details.playtest` says whether the mark was counted, and how much the interface may cover |
| `blank_picture`, `unreadable_picture`, `no_picture`, `several_pictures` | Studio's answer is no whole picture that shows something. Blank means that more than half of the picture is exactly one colour, or that it is one flat colour, leaving out the top right corner, where Studio may draw its view cube. A black one is given all the same if the mark says that the view was shown. Behind a script tab Studio gives a white or dark grey one, with whatever plugins draw on the view. It can also be a true picture, such as of a loading screen (see below). In a small view a good picture can be refused too: make the view bigger. `details.viewport` has its size |
| `camera_not_taken`, `camera_moved` | The picture isn't, or may not be, from the camera asked for |
| `view_changed` | A playtest began or ended, or another place opened, meanwhile |
| `camera_lost` | Where the camera was after the picture couldn't be read |
| `camera_not_back`, or `details.camera` `maybe_moved` beside any reason | BetterStudio couldn't confirm that it put the person's camera back. Tell them |

A failure is a refusal (`capability_unavailable`) only if nothing had been moved and no picture asked for. After that it is `internal`, `not_connected`, `timeout` or `cancelled`.

What it can't tell:

- **What the picture shows.** Look at it. It can be of something BetterStudio doesn't expect, and a true picture of a dark place looks like one that Studio failed to draw. A view of one plain colour, such as a wall close by, counts as blank, also if something shows in its top right corner only. The corner is a quarter of the picture, and more in a small view: 360 of the view's own units each way. That is three times what the view cube took on a Mac. It is about as big there in a small view; on Windows nobody has looked. All of this goes by the view's size as Studio reports it. If Studio reports a much bigger view than is on screen, a hidden view could pass.
- **A hidden view whose marks nobody sees.** If a plugin draws over both marks, or changes the view's colours a lot, a hidden view with a lot drawn on it can pass as a shown one, without a warning. In a playtest with Roblox's own interface switched off Studio draws no mark; the count above is there to notice that. It could be fooled if the interface is switched off and on again in the second around the picture, by a game whose own interface happens to grow and shrink by exactly as many triangles as the mark has, which is a different number each time, or by one that sets Studio's count on purpose. How much the game's interface covers is measured rather too large than too small, with outlines, shadows and text that reach out of their objects. A drawn path, a `BillboardGui` or `SurfaceGui` in the player's interface, or an effect that BetterStudio doesn't know counts as "can't be read". Those that a place keeps in its 3D world instead aren't looked at. On a Mac none of those that were tried was in the picture of a hidden view: a `BillboardGui` with and without `AlwaysOnTop`, and a `SurfaceGui` without it. In Edit mode nothing is counted: on a Mac the keys changed nothing there, and an interface switched off in a playtest was back after Stop. By Roblox's docs a place's own scripts can't change anything in `CoreGui`, and on a Mac a menu of the place over the whole view didn't cover the mark. What a place draws beside a mark doesn't hide it. A place that shows the marks' colours in the same order gets its own pictures refused.
- **A board, name tag or sign that is always on top.** It is missing from the picture. On a Mac (Studio 0.751, 2026-12-24, in a playtest) a `BillboardGui`, large or as small as a name tag, and a `SurfaceGui`, each with `AlwaysOnTop`, were on screen and not in Studio's own picture. A large `BillboardGui` and a `SurfaceGui` without `AlwaysOnTop` were in it. BetterStudio takes its pictures with Studio's own tool, so it can't add what is missing, and it doesn't warn about it: none of Studio's counts that were tried shows such a board. The rest of the picture is right. So a board that is missing from a picture may still work: look in Studio itself. Nobody has tried it on Windows or in Edit mode.
- **A hidden view, where the mark can't settle it.** One notice from a plugin isn't taken for the view. But if what is drawn covers half of it or more, such as a detailed full-screen menu, the picture can pass, with the warning that it was judged by the picture alone.
- **A true picture that is mostly one colour.** It is refused as `blank_picture` if more than half of it is exactly one colour, unless that is black and the mark says that the view was shown. That can happen with a loading screen, a plain menu, a 2D game on a plain background, thick fog or an empty sky, and where the mark can't settle it also with a dark room or a night. Take it when more is in view or there is more light, or look in Studio itself.

  Where the limit of a half comes from: for each picture, the share of its pixels that have its most common exact colour. In 168 pictures that Studio on a Mac gave of a shown view, many of them alike and nearly all of one fixture place in daylight, the highest was 11.7%. In those of a hidden view with a notice it was 91 to 93%, and 72% in a small view of 363 by 448. Nine of the 168 are in `docs/survey/2E-local-build/results-macos`; the others are private. In real Studio, pictures of a night sky with a moon and stars and of unlit ground had 96 to 100%. No real menu or fog is among them.
- **Whether the picture is new,** other than by counting the frames Studio draws just before it. It counts them while the view is hidden too. On macOS a Studio in Stage Manager's side strip went on drawing, and its pictures were right; one minimised to the Dock gave a picture of a hidden view, which is refused.
- **What a playtest's own scripts do** to the view between two looks at the camera.
- **Some damage.** A JPEG with a part missing is refused, but not one whose colours are wrong. A progressive JPEG is always refused, since a missing part can't be seen in one; Studio's are of the ordinary kind.

**The person's camera.** Studio itself keeps where it was until it is back. If BetterStudio is killed while it is moved, Studio puts it back by the end of the 60 s, or the next capture does. If the camera was moved again meanwhile, it is left where it is. A warning says which. Should a playtest's own scripts be able to reach what Studio keeps, which isn't known, they could make the answer about their own camera wrong, but not run code in BetterStudio's step.

**What it leaves.** Nothing of the marks: they are taken away also when a capture fails or is cancelled. If BetterStudio is killed at that moment, a timer in Studio takes them away after 10 s, or the next capture does. That was tested against a stand-in for Studio only. They are marked as not to be saved, and `CoreGui` isn't part of a saved place. Each capture empties that Studio's Redo. The undo history may get an "Assistant" step that changes nothing: on a Mac there was none, or one for a whole series of calls. On Windows nobody has counted. Nothing removes old pictures, and they show whatever the 3D view did, so look before you share one.

Whether real Studio does all of this is checked by hand: [`LIVE_CAPTURE.md`](../adapters/studio/tests/LIVE_CAPTURE.md).

### `rig.inspect`

Lists every joint of a rig in the place open in Studio, and names what is wrong with it. It needs Studio, reads in one go, and takes at most 60 s; usually well under a second.

```sh
betterstudio tool run rig.inspect --input '{"studio_id":"<from studio.probe>","path":"Workspace.Dragon"}' --json
```

`path` names the model that holds the whole rig. The answer names the Studio and the place, and gives each joint's type (`Motor6D`, `Bone` or `AnimationConstraint`), what it moves (`child`) and against what (`parent`). `is_rig: false` with `not_a_rig` says plainly that something isn't one: `no_joints`, or `holds_rigs` for a folder or a model with several, whose rigs it names.

| Fault | What is wrong |
|---|---|
| `missing_part`, `joined_to_itself`, `part_outside` | The joint names no part on a side, the same part twice, or a part outside the inspected model |
| `disabled`, `both_anchored`, `welded_together` | The joint can't move anything: it is off, both its parts are anchored, or a weld holds them |
| `duplicate_joint`, `two_parents`, `loop` | Joints compete for the same parts, or go round in a circle |
| `not_connected` | Parts that nothing joins to the rest, or a machine that nothing joins to its anchored base, and that aren't anchored. They may have come off, or only stand there by themselves |
| `same_name` | An animation finds what to move by name, and these share one. What Studio really does with two of one name isn't proven yet |
| `wrong_parts`, `root_has_parent` | An R6 or R15 character whose joints connect the wrong body parts, or move its `HumanoidRootPart` |
| `missing_joint` | An R6 or R15 character has two body parts that belong together and no joint between them, whatever else holds them. A joint on the way through an extra part, such as a neck piece, counts |
| `wrong_rig_type` | A `Humanoid` says R6 and its body is R15, or the other way round |
| `bone_misplaced` | A bone in neither a part nor another bone. Studio refused when a script put one in a folder, so this was never seen in real Studio, only in a list made for a test |

It always reads the place as it is edited, also during a playtest (with a warning), so a character that is only there while playing isn't found. It doesn't judge where joints sit, how a mesh is skinned, or animations. It can't see a joint that is kept outside the inspected model, so parts held only by one are called `not_connected`, and a body's `missing_joint`. A body is held to R6 or R15 when it has at least half of its parts, by name, also without a `Humanoid`, in a model around it, or as a rider. A folder, or a model with several characters, names what each holds parts joined together (`rigs_inside`), so each car in a map and not its wheels: a model, `Actor` or `Tool`, or where there is none a folder or part. Joints in none of these are in `other_joints`. One with joints of its own, no model inside, and at most one such folder or part, is taken for one rig itself. So is one with several, if a joint connects any of them to what is around it, or if welds or hinges hold at least half of them to it. What is around one includes the folder next to it. A joint that is off counts, and a weld or hinge that is off doesn't. Ropes, springs and every other constraint count like welds, so lamps strung together by cables, beside a loose joint, are taken for one rig. Models that share a path are listed, but can't be inspected until each has a name of its own. A script or an empty folder of the same name makes a path ambiguous too; the list doesn't warn of that, the refusal says it. [`cases.md`](src/rig/cases.md) says what comes of each kind of place, and its test reads it. Two limits come from a place not saying what is one machine: a model that only groups machines, inspected itself, is taken for one rig unless it holds several characters, and so are machines welded or jointed to something they share in one model, such as cars to their map's floor. Such an answer can hold faults that aren't real (`same_name`, `not_connected`), so it has `may_be_several` when there is a sign of it: joints that start at several places, or one of those faults between two models or folders. No mark proves nothing. An unanchored machine beside an anchored part that nothing joins it to is called `not_connected`, with the mark, because it may have come off its base or only stand there, so don't weld or anchor it on that alone. A character with a `HumanoidRootPart` or a standard body isn't, nor is a creature that only bones move; any other creature is. A machine that has come apart, or one with a turning piece welded on, can get it too. Then inspect each machine's own model or folder. It reads at most 20,000 instances, and refuses one whose list or answer would be too long (`too_long`, about 8 and 16 MB): name the rig, not the whole map. Each run empties Studio's Redo. It may add an empty undo step, as a capture does. Whether real Studio does all of this is checked by hand: [`LIVE_RIG.md`](../adapters/studio/tests/LIVE_RIG.md).

## What a tool says about itself

It is in the operation's descriptor (`sdk/schemas/operation-descriptor.schema.json`). The part only tools have is `tool`.

| Field | What it says |
|---|---|
| `name`, `version` | The version goes up whenever the same input could give another answer: a changed input or output, but also a changed measurement or a fixed mistake. Skills name the version they were made for |
| `input_schema`, `output_schema` | What it takes and returns |
| `side_effects`, `required_access` | `read_only` and `read_only` access, or `changes_project` and `read_write` for one that changes something (`asset.import`) |
| `tool.needs` | What has to be there, such as `studio`: a name and what it is for |
| `tool.changes` | What a run can leave behind: a name and what it means. Every tool has `saved_answers`, but for `knowledge.check`, which keeps nothing |
| `tool.limits` | `time_seconds`, `file_bytes` (the largest file it reads, if it reads any), `answer_bytes` |
| `deadline_seconds` | The time limit plus 5 s, in which its programs are stopped |

New names can be added to `needs` and `changes`. A reader accepts a description that has a name it doesn't know, but not the thing itself: an unknown need counts as not available, and an unknown change as not allowed. It never counts as "needs nothing" or "changes nothing".

## How a run ends

A program can tell without reading a message. The answer has one of two shapes, the same with `--json` and in MCP's `structuredContent`:

- **With a `status`:** the daemon's result. The code is `errors[0].code`.
- **Without one:** `{"error": {"code", "message", "details"?}}`, when the command or the MCP server had no result to pass on. The code is `error.code`.

| Ending | `status` | Code | `op run`/`tool run` exit |
|---|---|---|---|
| Finished | `succeeded` | none | 0 |
| Timed out: it wasn't finished at its limit | `failed` | `timeout` | 1 |
| Cancelled: it was stopped before it finished, or before it started | `failed`, or none if the MCP server hadn't sent it yet | `cancelled` (`cancel_requested`, or `daemon_stopping` with `retriable: true`) | 1 |
| The tool broke | `failed` | `internal` (`program_failed`, `program_killed`, `too_much_output`, `too_much_memory`, `result_lost`, `program_not_started`, `not_saved`, …) | 1 |
| Refused: it can't be done as asked, or not here or now | `failed` or none | `invalid_request`, `path_outside_project`, `permission_denied`, `approval_required`, `capability_unavailable`, `unknown_operation`, `unsupported_version`, or `not_connected` with `details.reason` `studio_not_listed`, or with `launch_failed` if the answer has no `changes` and no `details.camera` | 2, 5 or 7 |
| Not known: the answer never came, for example because the daemon died | `failed` or none | anything else, such as any other `not_connected`, or `internal` without a status | 3, 7 or another |

Exit 7 can be either of the last two, so go by the code and `details.reason`. `studio_not_listed` means that the Studio wasn't open, or that its MCP server is off. `launch_failed` means that Studio's MCP server couldn't be started, for example on macOS because Studio isn't installed. It can also come in the middle of a run, if that server stopped and couldn't be started again. By then a model may have been added, which `changes` says, or the camera moved, which `details.camera` says: then it wasn't a refusal, so read what is really there.

A run whose ending isn't known was **not** refused: it may have been under way. A read-only tool can simply be run again. After one that changes something, such as `asset.import`, first read what is really there, with `asset.check`. A code this table doesn't name belongs in that last row, never with the refusals. A refusal, in either shape, comes back the same until something is corrected or changes. MCP itself answers a call that names no such tool or leaves out `operation` with a protocol error, which is a refusal too.

A refusal of one input field names it in the message and in `details.field`. Other refusals have no `details.field`: a program that isn't installed (`program_missing`), eight tools already running (`too_many_runs`, with `retriable: true`), or four earlier runs in this project that never ended (`runs_never_ended`, the same). A tool that waits for its turn in a Studio counts as one of the eight, so eight waiting imports hold up every other tool until one ends or is cancelled.

A result with `cancelled` says `envelope_version` 2, and every other one 1 ([decision 0017](../docs/decisions/0017-cancelling-a-tool.md)).

## Cancelling a run, and seeing that it still runs

| | Cancel | Progress |
|---|---|---|
| Command line | Ctrl-C. A second one leaves without waiting for the result | A line on stderr every 5 s |
| MCP | The client's own cancel (`notifications/cancelled`). As MCP has it, that request then gets no answer | A `notifications/progress` every 5 s, if the client sent a progress token, also while the call waits for that client's earlier ones |
| Daemon channel | `{"type": "cancel"}` (`sdk/schemas/channel-cancel.schema.json`) on the request's connection | None: the caller knows how long it has waited |

A client that goes away cancels its run too, and `daemon stop` cancels every run. One agent's cancel never touches another's run. A cancel that comes when the tool has just finished changes nothing: the result says `succeeded`.

`asset.import` can be cancelled until it starts to send the call that adds its model, and `cancelled` means that nothing was added. After that it goes on to its end, at most 125 s after it started, and the result says what is in the place, or that nobody can tell (`unknown`). `daemon stop` then gives it 10 s; after that its client gets no result ([decision 0017](../docs/decisions/0017-cancelling-a-tool.md) rules 4, 6 and 7; the amendment that says so was accepted by Rik on 2026-12-24). An MCP client that cancelled hears nothing, so run `asset.check` before importing again.

Only tools can be cancelled. Any other operation runs to its end, because it may be changing something. One that waits behind a cancelled tool still runs if its client can be answered. If the client's whole connection has closed, it is dropped without running, so a change that waited is not made. When an MCP client closes stdin, the server still does the calls that get their turn within about 5 s. While a tool runs, at most 1,000 more requests or 16 MiB may wait on its connection. A client that sends more has its tools cancelled and its connection closed. Progress says how long the run has taken and how long it may, not how much is done.

## Its answer

`output` holds one of two things:

- `answer`: the answer itself.
- `saved`: the `path` (from the project folder), `bytes` and `sha256` of a JSON file with the whole answer, when the result would be over 32 KB (32,768 bytes). It is in `.betterstudio/answers/`. The same answer always gives the same file. One over 64 MB isn't saved, and the run fails (`not_saved`). Nothing removes old ones yet, and an agent that asks for many different big answers can fill the disk with them.

`reused: true` beside it means that nothing ran: this is the first answer to the same question. It is left out otherwise.

The limit is on the result, as `--json` prints it. An MCP result carries it twice, as `structuredContent` and as text, each within the limit.

## When an answer is given again

`core/src/tools/reuse.rs` keeps a tool's answers. One is given again only if all of this is the same: the input and the file it leads to, the tool's version, the project, the program and its version, and the content (SHA-256) of every file the answer came from. That includes files the `.blend` links to, and whether each picture is there. All of it is read again each time, so a changed date alone doesn't matter, and a changed file is never missed.

- A file that changes while it is read gives no answer (`file_changed`, `retriable`), and nothing is kept.
- An answer that depends on a file that couldn't be read whole isn't kept. `mesh.inspect` gives Blender no path to any other file, so its answer can't depend on one it doesn't know of, such as a simulation's cache.
- Answers are kept in the daemon's memory, at most 64 of them and 64 MB. They go when it stops. They aren't read from the project folder, because files there can come from anyone.
- An answer read from Studio must never be kept: a place can change without any file changing.

## Adding a tool

1. In `core/src/tools/`, write a type that implements `Tool`: `info` (the table above), `run`, and `files` and `check` if it needs them. `test_tool.rs` there is a small example.
2. Add it with `registry.add_tool(...)` in `registry()` in `core/src/daemon.rs`. Both front doors list it by themselves.
3. A need no tool had before also goes in `needs()` in `core/src/ops/skills.rs`, with how to see that it is there. A test there fails until it is.

**When a tool's version goes up,** every skill made for the old one stops until it is tested again, which is safe. If the same input still works, every field of the answer keeps its meaning and unit, and it needs and changes nothing new, say so with `Tool::fits_since`: such skills then run it, and are told they weren't tested with it (decision 0019 rule 3). A wrong yes lets a skill misread an answer.

**A skill runs a tool** that it declared, through `skills.run`, or `skills.run_change` if the tool changes something. Neither runs one that is `External`, `Irreversible` or `ChangesDaemon`. A read-only tool that leads a person to an upload must be added to `LEADS_TO_AN_UPLOAD` in `toolkit/skill-package/src/check.rs`, so that no skill runs it. Those two commands have the facts of a tool, but aren't one: ask `OperationDescriptor::is_a_tool`. A test asks you to decide for each new tool whether a skill may run it (`core/src/ops/skill_uses.rs`). One that changes something other than the open place needs another MCP family than `skills.run_change` is in, so settle that first.

That is for a tool that only reads. One that changes something is a `Handler` whose descriptor carries `ToolInfo::facts()`, so that it settles its own lost answers and decides until when it can be cancelled. It takes one of the eight runs itself (`Registry::runs`), and calls `ctx.sends_change()` right before it sends its change. Until then a run that is late after a cancel or its time limit is answered for, and `sends_change` then fails, so that the change is never sent. From then on its own answer is waited for. See `core/src/ops/asset.rs`.

The rest is done for it: the input is checked against the schema the tool publishes, at every depth; the files `files` names are checked (inside the project after links are followed, in scope, not too big); its time is limited; at most eight tools run at once; and a big answer is saved. A tool that describes itself wrongly (a name that isn't snake_case or is given twice, an input type that would let an unknown field pass or that contains itself) stops the daemon from starting, so any test finds it.

What the tool must do itself:

- **Choose the program.** Which program runs comes from the person's own setup or the code, never from the input or a project file. Pass the input as arguments or a file, never through a shell. An argument that starts with `-` can be read as an option.
- **Run it with `ToolRun::program`**, not `Command::spawn`: only then is it stopped, at the time limit, on a cancel, or at 8 GB of memory.
- **Never read a complicated file in the daemon.** A file that was made for it can take all the memory or never end, and the daemon with it. Read it in the reader (`core/src/tools/reader.rs`), which can be killed.
- **Give it what it needs.** Of the daemon's environment a program gets only the variables in `process::PASSED_ON`, such as `PATH`, `HOME` and `TEMP`, because the rest can hold tokens. Add others with `Command::env`. It runs in the system's folder unless the tool sets another, so pass whole paths.
- **Watch the clock in its own work.** Rust code in the daemon can't be stopped from outside, so call `ToolRun::check_time` in long loops. It also fails once the run is cancelled, so pass its error on. A run that finishes late is a timeout either way, and 5 s after the limit or a cancel the agent gets its `timeout` or `cancelled` without waiting. But work that never looks at the clock goes on, for example while a network drive doesn't answer. Until 5 s after its limit or a cancel it keeps one of the eight places. Then it only counts against its own project, where four such runs stop new ones.
- **Name the ending truthfully.** Something lost halfway, such as Studio closing, isn't a refusal: give `internal` or `not_connected`.
- **Read at most `file_bytes`** of a file: it can grow after the check.
- **Treat text in files as data.** It can go in an answer, not in an instruction.
- **Run Blender on a file only with `ToolRun::blender`.** It uses the system's sandbox, labels errors and warns when there is no sandbox. Put the label it gives in the answer as `sandbox`, and `Found::depends_on` in the key of an answer that is kept. For an answer given again, call `ToolRun::is_from_blender`. Read what Blender left with `blender::result`, never by path.
- **Never give Blender a `.blend` as it is.** Use `blend::Blend::write_clean`, as `core/src/tools/blend_files.rs` does, which also checks the files it links to. A tool that needs a part that isn't on the list adds that part to it, and says why it is harmless. Try it in a real Blender with wild numbers and wrong links: it crashes on some without a word.

## What stopping a program promises

At the limit on its time or memory, or when the run is cancelled, the program is killed at once, with everything it started; it isn't asked first. What it left running when it exits by itself is killed too. If the daemon itself is killed, so are the programs. On macOS and Linux a program gets none of the files and connections that BetterStudio has open, or was started with.

- **macOS and Linux:** they share a process group with a small guard, `/bin/sh`, which kills the group when the daemon is gone. The program itself is also killed by its own number, so it ends even if it has left the group (`setsid`). A second program that *it* started and that leaves the group isn't found, so never choose one that does that. If such a one still holds the output open, the run fails (`result_lost`). In the macOS sandbox Blender can start none. On macOS a kill can miss a program that is just being started, so the daemon kills until nothing answers, and a second guard outside the group does the same if the daemon is gone.
- **Windows:** they are in a job object that Windows closes with the daemon. A daemon killed in the instant between starting a program and adding it to the job leaves that program behind, suspended, so it never does anything.

If the computer doesn't confirm within 4 s that all of it is gone, the result says so: the first warning of any run, and a failed run's `details.all_gone` (`false`) too. That counts every program the run started, not only the last.

## Tests

`cargo test -p betterstudio-toolkit --locked` stops a program that ignores a polite stop and has started a second one (`tests/support/stubborn.rs`). `core/src/tools/tests.rs` covers the checks and saved answers, and `sdk/cli/tests/tools.rs` a tool from both front doors on a real daemon. `studio.capture` is tested against a stand-in for Studio, in `core/tests/studio_capture.rs` and `adapters/studio/tests/adapter/capture.rs`, and its Luau in the real Luau, in `adapters/studio/src/capture/template_tests.rs`. The tests of that Luau build it, so on Linux `cargo test --workspace` needs a C++ compiler (`g++` or `clang++`); on Windows and macOS the tools in [`docs/setup.md`](../docs/setup.md) include one. Building and installing BetterStudio doesn't need it. `rig.inspect` is tested on the [test rigs](../fixtures/rigs/README.md) in `src/rig/tests.rs`, and against the same stand-in in `core/tests/rig_inspect.rs` and `adapters/studio/tests/adapter/rig.rs`.

`src/blend/tests.rs` tests the clean copies with files that are cut short, broken or made to do harm. No Blender opens those. `blend::made` puts such files together, so none has to be in the repo.

`core/tests/mesh_inspect.rs` tests `mesh.inspect`. The normal run uses a stand-in for Blender. The tests that need the real one are marked `needs a real Blender`; run them after a change to anything here that touches Blender:

```sh
BETTERSTUDIO_TEST_BLENDER=/path/to/blender cargo test -p betterstudio-core --test mesh_inspect --locked -- --ignored
```

In PowerShell, set `$env:BETTERSTUDIO_TEST_BLENDER` first. Only the tests read that variable.

`core/tests/blender_sandbox.rs` has a script in a real Blender misbehave on purpose, and looks at what it could reach. These tests show that without a sandbox everything can be reached, that nothing it tries can in BetterStudio's own, and that files give the same answers in it and take at most a second longer (the middle of five times). They also try limits, eight runs at once, a killed daemon and what a broken Blender could leave. Run them the same way, with `--test blender_sandbox` and `--test-threads 1` at the end.

- On Windows they replace what is on the clipboard, and show a small colored window in the corner of the screen.
- `BETTERSTUDIO_TEST_OTHER_DRIVE=<folder>` also tries a folder on another drive, such as a USB stick. `BETTERSTUDIO_TEST_OUTSIDE=1` also asks github.com for a page. On Windows `BETTERSTUDIO_TEST_BLENDER_ELSEWHERE=<blender.exe>` names one outside Program Files, which has to be refused. GitHub's run sets all of them.
- Everything they plant goes when they end. Stopped halfway, they can leave folders named `betterstudio tést …` in the home and temporary folders and a small program that waits up to 10 minutes. On macOS that can also be a job named `betterstudio.test.…`, two keychains in the run's folder and a settings file, and on Windows a scheduled job, a registry key, a saved password and an AppContainer profile, all with `betterstudio` in the name.

GitHub's computers have no Blender. `.github/workflows/blender.yml` downloads 5.2.5 and 5.3.0, checks them, and runs both files on macOS and Windows, only when code that starts Blender or its sandbox changes.
