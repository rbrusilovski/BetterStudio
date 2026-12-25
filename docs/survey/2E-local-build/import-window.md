# 2E: what Studio's import window shows

Seen in two runs on 2026-12-23 and one on 2026-12-24 in Studio 0.751.0.7511598, macOS 27.2.1, with `multi_material_prop.glb` in a local copy of the fixture place. Import wasn't pressed in those. Later on 2026-12-24 Rik pressed it once, for that same file: see "What an import leaves". Windows: NOT RUN. This is our own finding, and a new Studio version can change it.

**Short answer: Studio names an import after the scene in the file, not after the file, and starts with Anchored off.** A person has to change both.

## The window "Import Preview"

- **The name** was `Scene` for our file and `BlueBarn` for a file whose scene has that name. Studio took the model name from the steps without a warning. Clearing the old name with the delete key worked. Command+A and a triple click didn't select it, and Tab typed a tab into it. The keys were sent by a program. While the name is empty, Import is grey.
- **Three settings start with another value than a prop needs:** Name, Upload to Roblox (on) and Anchored (off). The other 19 were right from the start, and Creator said "Me".
- **The names of the settings** are those in [`steps.rs`](../../../core/src/ops/by_hand/steps.rs). Roblox's documentation wrote some of them a little differently on 2026-12-18.
- **The buttons** at the bottom are "Close" and "Import", side by side, and Import uploads. So the window was closed with the red button at its top left. Whether "Close" does the same wasn't tried.
- **"Studio Default"** at the top becomes "Studio Default*" once a setting is changed.
- **Import as Package** goes away once Upload to Roblox is off, and everything below it moves up. So the next click can hit the wrong setting.
- **Folded shut at first:** Rig General, File Transform, File Geometry, Object Geometry, and lines in the list of meshes.
- **Each object has a Name and an Anchored of its own.** Turning Anchored on for the file turned it on for all of them. Studio shows the three meshes, all named `Crate` in the file, as `Crate`, `Crate2` and `Crate3`.
- **Fields that can only be read:** File Dimensions, Polygon Count and Object Dimensions. The line `Crate_Label` also has Color File Path, which said "Embedded File".
- **The preview was a plain grey cube.** Our crate's picture showed when the line `Crate_Label` was chosen. It is under the mesh `Crate3`, which was folded shut at first.
- **The file window** takes a path that starts with `~`.

## The panel "Import Queue"

- It opens with the window. Its column **"File Path"** shows the end of the path, with the whole file name. It could be read while the window was open, although the window covered the panel's left part.
- **Closing the window doesn't empty it.** The file stays there, beside a button "Start Import".
- **The broom icon** at the top left says "Clear queue" when the pointer rests on it. The panel was empty after a click on it.
- **"Start Import"** could be pressed for a file in which nothing was changed, also after the window was closed. Once the name was changed, the file's line lost its tick and the button went grey. What it does wasn't tried.
- **After the import** the file was still there, with a green check mark under Status, and "Start Import" was grey.

## What an import leaves

One import of `multi_material_prop.glb` with the settings of the steps. It took less than a second.

- **The model:** a Model with the name from the import window, in it a Model `Crate_Node`, and in that the MeshParts `Crate`, `Crate2` and `Crate3`, with 6, 4 and 2 triangles as in the file. All were anchored.
- **The plain colors of the file didn't arrive.** Its materials are white (`Crate`), light grey (`Crate2`) and the picture. In Studio, all three parts were Plastic with the same darker grey, (0.639, 0.635, 0.647). A local build with `asset.import` does show the file's colors.
- **The addresses** are `rbxassetid://` and a number, the same in `MeshId` and `MeshContent`. The three meshes and the picture had four different numbers. The triangles could be counted.
- **The picture** is in `TextureID` of `Crate3`. There was no SurfaceAppearance.
- **Saved, closed and opened again,** every ID, size and count of triangles was the same. Studio had updated itself in between, to 0.751.0.7511605.
- **An error in the Output:** "ContentId: rbxassetid://… failed due to: No asset content representation found while do_not_fallback_to_baseline is set to true", at the import and again after reopening. The picture showed both times. The log says that Studio asked for a version of the picture in the format KTX2 only. That it then took the original is our guess. Roblox's forum has [reports](https://devforum.roblox.com/t/5043096) of the same line where the picture was wrong in the game itself. Ours was seen only in Studio's edit view.
- **No line in Studio's log says that something was uploaded.** So a log without one is no proof that nothing was.

Not known: whether a second import of the same file gets the same numbers, and whether Studio follows a link in a `.glb` to a picture outside it. Each would take another upload.

## Elsewhere

- **"MCP Permissions"**, a tab in the Assistant's settings, can't be used in a local place.
- **Mesh addresses.** The meshes of a character added with the button "Character" on the Avatar tab have addresses like `https://assetdelivery.roblox.com/v1/asset/?id=7430070991`, not `rbxassetid://…`. An import gets `rbxassetid://…`: see "What an import leaves". Studio's Properties window calls the address `MeshContent`. A search for `MeshId` there finds nothing.
- With that character in the place, Studio writes that an asset "is not allowed to be forked", after each check by BetterStudio and not when the character is added. The likely cause is that the check counts triangles, but that wasn't tried alone. It is the mesh of the head, Roblox's own, and no upload.
