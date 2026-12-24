# 2E: what Studio's import window shows

Seen on 2026-12-23 in Studio 0.751.0.7511598, macOS 27.2.1, with `multi_material_prop.glb` in a local copy of the fixture place. **Import was never pressed, so nothing was uploaded.** Windows: NOT RUN. This is our own finding, and a new Studio version can change it.

**Short answer: Studio named the import `Scene`, not after the file, and starts with Anchored off.** A person has to change both. Where `Scene` comes from isn't known: only one file was tried, and the scene inside it has that name too.

- **Three settings start with another value than a prop needs:** Name (`Scene`), Upload to Roblox (on) and Anchored (off). Scale Factor was 1, and Creator said "Me".
- **The name.** Studio took `multi_material_prop-bs7664a86a` without a warning. Command+A and a triple click didn't select the old name, and Tab typed a tab into it. Clearing it with the delete key worked. The keys were sent by a program.
- **The names of the settings** are those in [`steps.rs`](../../../core/src/ops/by_hand/steps.rs). Roblox's documentation wrote some of them a little differently on 2026-12-18.
- **Import as Package** goes away once Upload to Roblox is off, and everything below it moves up. So the next click can hit the wrong setting.
- **Each object has a Name and an Anchored of its own.** Turning Anchored on for the file turned it on for the one mesh that was looked at. Studio shows the three meshes, all named `Crate` in the file, as `Crate`, `Crate2` and `Crate3`.
- **Folded shut at first:** Rig General, File Transform, File Geometry, and the list of meshes.
- **The file's name isn't in the parts of the window that were kept as pictures.** It is in the panel "Import Queue", which opens too: its column "File Path" shows the end of the path. The picture of it was taken after the window was closed.
- **Closing the window doesn't empty the Import Queue.** The file stays there, beside a button "Start Import". "Clear queue" took it out. The panel shows no button with those words, only a folder icon, a broom icon, a search box and "Start Import". It is probably the broom; which one was pressed wasn't written down. What "Start Import" does wasn't tried.
- **The file window** takes a path that starts with `~`.
- **"MCP Permissions"**, a tab in the Assistant's settings, can't be used in a local place.

**Mesh addresses.** The meshes of a character from Rig Builder have addresses like `https://assetdelivery.roblox.com/v1/asset/?id=7430070991`, not `rbxassetid://…`. Which kind an import gets isn't known.
