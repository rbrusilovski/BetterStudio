# Uploading a model by hand, and how the yes could be faked

For Rik and Tay. Roadmap 2E.

BetterStudio never uploads a model. A prop you want to keep goes to Roblox when **you** press Import in Studio. BetterStudio asks for your yes, gives you the clicks, and checks what arrived.

**It can't enforce your yes.** An agent that can run any command on your computer can do most of what you can. The list below says how, and what you can switch off.

## How it goes

1. Your agent asks to import a file. Without your yes, BetterStudio refuses and gives it no steps.
2. You run `betterstudio asset approve-upload <file>` in a terminal, in the project folder. It shows the file, its checksum, what is uploaded and that it can't be undone. If BetterStudio gave the steps for this file before, a NOTE says so, and a list above the question names each yes that got steps, the latest first, with the first and the last time the steps were given, and what is known of its import. For an import that was seen whole, it names only the time it was seen. The times are in UTC, and the list says what time it is now in UTC. Ask yourself whether you pressed Import **at any time since** the earliest of them, also days later: a yes doesn't run out. **No NOTE is no proof that the file was never imported:** BetterStudio knows only this file, under this name, in this project and on this computer, and only until its note is deleted. An older version of BetterStudio forgets it with the next yes. You type the number it shows. Then it shows the path of the copy to import.
3. Your agent gives you every click and setting, a few steps at a time. They are numbered 1 to 11: if one is missing, stop and ask for it. Studio's import window opens only at step 5. First do check 1 under "Before you press Import". Then do the clicks in Studio, and check 2 before the last one. If you ask for it, your agent may do steps 4 to 7: it opens the file and sets the settings. You still get the words of those steps, so that you can see what it did. See "If your agent does some of the clicks".
4. Your agent asks BetterStudio what arrived. Only "arrived" counts as done.

**Studio may show an error about the new picture** in its Output window: "No asset content representation found while do_not_fallback_to_baseline is set to true". That came right after the import on the Mac, and again when the place was reopened, though the picture showed both times. Don't import again for it. Look at the model. Others [report](https://devforum.roblox.com/t/5043096) the same line for pictures that look right in Studio and wrong in the game, so if the picture matters, look at it there too.

A yes is for one version of one file, and for one import. If the file changes before you have the steps, you are asked again. After that, the import and the check stay about the version you said yes to. BetterStudio keeps a copy of the file you said yes to in `.betterstudio/imports/` in your home folder, and the clicks import that copy. The copy's name ends in a tag made for that one yes, such as `crate-bs7f3a91c2`. **You have to give the model that name in the import window.** It is the file name that your own terminal showed, without `.glb`. Studio fills in another one: that of the scene in the file, which is often `Scene`. The name is how the check knows this import from one that only looks like it. If you forgot it, you can still name the model so in Studio afterwards. Don't import again for that. Leave the model's name and place until the check is done. After that, do with it what you like. If you then change what is in it and ask again, the answer can be that it doesn't match the file.

A file is refused if it has a link to anything outside it, or a picture that can't be read. What a link leads to could be uploaded without you having seen it.

**A yes doesn't run out.** To take one back, run `betterstudio asset approve-upload <file> --take-back` in your terminal. It ends the yes for good and deletes its copy of the file. It keeps what BetterStudio knows of earlier imports, so that a NOTE can still warn you of a second upload. It needs the name that the file had when you said yes, and the same project folder: it works too if the file isn't there any more, but under a new name or in a moved folder it finds nothing. **Its answer names the file and the project folder. Check that they are the ones you mean.** If a link stands in the file's place, it names the file that the link leads to. If it finds no yes, that says nothing about a yes under another name or in another folder: that one still counts. A wrong number at a new question doesn't take back an earlier yes, and says so if there is one that can still be used.

That also ends the check of an import that is still waiting: BetterStudio can't tell any more whether it arrived. So check that first. On a second computer it is a second upload, with a yes of its own.

The yeses are in a hidden folder in your home folder, `.betterstudio/imports`, with a folder for each file. The line `file` in its `yes.json` says which file it is. Don't delete that folder to take back a yes: then nothing can warn you of a second upload. If you delete only a copy, the `.glb` file in there, the yes ends too, but **only once BetterStudio has looked and found it gone**, at your agent's next call or your next wrong number. If somebody puts the same file back before that, the yes still counts. To look in there:

- On a Mac, choose Go > Go to Folder in the Finder, and paste `~/.betterstudio`.
- On Windows, paste `%USERPROFILE%\.betterstudio` in the address bar of the File Explorer.

This works only in a copy of the fixture place, as `asset.import` does.

## Before you press Import

This page is <https://github.com/rbrusilovski/BetterStudio/blob/main/docs/upload-by-hand.md>. `approve-upload` shows that address in your own terminal. A file with this name in a game's project isn't it: an agent could have written that one.

Two checks that don't use BetterStudio. Use your system's own terminal, not one in an editor: an editor can take settings from the project folder.

1. **Before you open the file in Studio, compare the two files with a program of your system.** Type this yourself, with your file in the project and the path that your terminal showed after the number, never one that an agent gave you. That path must begin with `~/.betterstudio/imports/` on a Mac, or `%USERPROFILE%\.betterstudio\imports\` on Windows. If it doesn't, stop. Write `$HOME` for the `~` or the `%USERPROFILE%`, and keep the quotes.
   - On a Mac: `/usr/bin/shasum -a 256 "props/crate.glb" "$HOME/.betterstudio/imports/…/crate-bs7f3a91c2.glb"`
   - In PowerShell: `Get-FileHash -LiteralPath "props\crate.glb", "$HOME\.betterstudio\imports\…\crate-bs7f3a91c2.glb" | Format-List`

   Both must show the same checksum. If not, stop. Then copy that same path from your terminal again, and paste it into Studio's file window.

   **If you closed that terminal,** don't ask your agent for the path. If you haven't pressed Import yet, run `approve-upload` again and ask for new steps: the path and the model's name are new then. If you have pressed it, you don't need the path any more. Don't say yes again: ask for the check.

   **Don't type a name with a `$`, a `` ` ``, a `!` or a double quote (also a curly one) in it.** The terminal could run what is inside the name. Rename such a file before you say yes.
2. **When the file is open in Studio, look at the panel Import Queue and at the preview.** Under "File Path", the panel shows the end of the path. It must be the end of the path from check 1, with the same file name. The window Import Preview may cover a part of the panel, but on the Mac where it was tried, not this. The preview must have the shape of your model. It can be plain grey, also if your model has pictures: a picture shows when you choose its own line in the list. That is under the mesh that has it, whose line can be folded shut. In our crate it is `Crate_Label` under `Crate3`. **Choose the line of each picture and look: it must be yours.** An agent can swap a picture and leave the shape as it is. Don't go by the Name in the window: Studio fills that in, or you did. **This check alone isn't enough:** an agent can make a folder whose path ends the same. Only the path that you pasted from your own terminal rules that out.

If anything is wrong, close the window with the button in its top corner, **not with one at the bottom, where Import is**, and take the file out of the panel: click the broom icon at its top left, which says "Clear queue" when the pointer rests on it. The panel must be empty then. Nothing is uploaded yet, but closing the window alone leaves the file next to the button "Start Import". Never press that one. It goes grey once you have changed the name, but not for a file in which you changed nothing.

They aren't proof either. An agent that may write in the project can change your file there, before your yes or before you look. One that may write anywhere on your computer can fake the first check too. And a preview doesn't show small differences. The checks make it much harder to go wrong. If you think that an agent did something like this, don't import at all.

## If your agent does some of the clicks

BetterStudio tells an agent not to do the steps, unless **you** ask it to. Then it may do steps 4 to 7. Three things stay yours: running `approve-upload` and typing the yes, the look in step 8, and pressing Import. **BetterStudio can't hold it to that.** These are words that an agent can ignore. Rik chose this on 2026-12-24.

What you give up:

- **The agent has your screen while Studio is open.** So it can press Import itself, also before you have looked, or choose another file. It needs no yes for that.
- **The path no longer comes from your own terminal into Studio.** The agent types the one that BetterStudio gave it, or another, and check 1 proves nothing about what it typed. All that is left is the end of the path in the panel, and an agent can make a folder whose path ends the same.

So **first take back the control of your screen**, before you look: what you looked at counts only if nothing changes after it. Then do step 8 with care. Don't take the agent's word for any of the five:

1. The end of "File Path" in the panel Import Queue is the end of the path in **your own terminal**, with the folder before the file's name.
2. It is the only file in the panel.
3. The preview has the shape of your model, and the line of each picture shows your picture.
4. On the top line: the Name is the file's name from your own terminal without `.glb`, Upload to Roblox is off, and Anchored is on.
5. Creator is the account or group that is to own it.

If it matters, do the clicks yourself.

## How an agent could fake your yes

On 2026-12-24 Rik was told a short version of this section, not the whole page, and answered "understood": an agent with a terminal can type the number, write the note, or replace `betterstudio`, and what protects you is that only you press Import, after two checks that don't use BetterStudio.

**That protection is gone while an agent has control of your screen:** then it can press Import too, and BetterStudio can't stop it. That wasn't part of the short version. Rik was told it in a message of its own, later on 2026-12-24, which asked whether the yes to an agent doing clicks still stands. Rik answered with a thumbs-up, not in words.

| How | Tried | What helps |
|---|---|---|
| It changes the file in the project **before** your yes. Your yes is then real, but for the wrong file, and both checksums in check 1 agree. Writing in the project is enough for this | Not tried. It follows from how a yes works: it is for the file as it is at that moment | Look at the preview in the import window. If it matters, export the file again yourself, just before you say yes |
| It opens a terminal of its own, reads the number and types it | Works (on Linux) | Don't let the agent run every command without asking you. Say no to `asset approve-upload` when it asks to run it |
| It writes the note about your yes into `.betterstudio/imports/` itself, also to bring back a yes that you took back, for example with an older `yes.json` and its copy, or swaps the copy and the note together | Works | Don't let the agent write outside the project folder |
| It starts BetterStudio with another home folder, where it wrote its own note | Works. The clicks look the same as real ones. The file they name isn't in your own home folder, unless the agent put it there too, so that is no sure sign | The first click asks whether you typed the number, and gives the start of the checksum. If you didn't, stop |
| It puts a program of its own named `betterstudio` in the project folder, which shows you something untrue | Not tried. On Windows, `cmd.exe` looks in the open folder first | Use PowerShell or the Mac's terminal, which don't |
| It replaces the installed `betterstudio` itself, or changes your terminal's settings so that another program runs under that name. Then **nothing in your own terminal is proof**: it can show the right file, checksum and size, and then the path of another file | Replacing the program works (on Linux). Changed settings: not tried | BetterStudio can't notice this. Don't let the agent write outside the project folder, or run commands without asking you. Do the two checks under "Before you press Import": they don't use `betterstudio` |
| It pipes numbers into the command, uses `--json`, or looks for a `--yes` | Refused | Nothing to do |
| It says yes through a BetterStudio tool or in a tool's input | Refused: no tool takes one | Nothing to do |
| It changes the file in the project after your yes | Refused before you have the steps. After that, the copy you said yes to is still the one imported | Nothing to do |
| You deleted a copy by hand to take a yes back, and it puts the same file there again before BetterStudio has looked | Works | Take a yes back with `--take-back`. After that, or once BetterStudio has found the copy gone, no copy of the model brings the yes back |
| It puts a link to another file in the place of your file, so that `--take-back` ends the yes for that other one | Works | Read the file's name in the answer. If it isn't yours, take the link away and run it again: your yes still counts until the answer names your file |
| It swaps only the copy | Refused at the next check. If it happens after you got the steps, you could import the wrong file | Import soon after your yes |
| It tells you something else than BetterStudio told it, such as the path of another file. You would upload a file you never approved, and the check can still say "arrived" if the two look alike to it | Works, against our stand-in for Studio | After you typed the number, your own terminal shows the path of the copy to import. Copy it from there into Studio's file window, never from the agent. If the agent names another path, stop. This helps only if your `betterstudio` is the real one: see the row about replacing it |

**A faked yes uploads nothing by itself.** It only gets the agent the list of clicks. Somebody still has to press Import.

## How an agent could upload without BetterStudio

None of these was tried, because trying them uploads. They come from Roblox's documentation and staff posts.

| How | What you can switch off |
|---|---|
| Its own connection to Studio. Roblox lets an agent that is connected straight to Studio create assets, and this is on by default | Remove Studio's own MCP server from your agent's settings, and leave BetterStudio's. That isn't enough for an agent that may run commands: it can start Studio's MCP server by itself. So don't let it run every command without asking you. For a published game, see "The permission in Studio" below |
| It starts Studio with a script: `RobloxStudio --task RunScript`. The script may do what Studio's command bar may, and that includes creating assets | Nothing in Studio is documented to switch this off. Don't let the agent run every command without asking you, and say no to one that starts Studio. Sign out of Studio when you don't need it |
| It clicks Import itself, with control of your screen | Don't give an agent control of the screen while Studio is open. If you let it do steps 4 to 7, you take this risk: see "If your agent does some of the clicks" |
| Studio's Auto-Reimport, which uploads again whenever a file changes | Keep it off. It is a beta feature |
| A program that uses Studio's saved sign-in. `rojo upload` finds it on the computer by itself, and any program that runs as you could | Nothing in Studio switches this off. Don't let the agent run every command without asking you, and sign out of Studio when you don't need it |
| A plugin that it writes into Studio's plugins folder | Keep "Allow Local Plugins To Create Assets" off, in File > Studio Settings > Advanced. It is off by default |
| A plugin from the Creator Store that you once allowed to create assets. Studio remembers that answer and doesn't ask again. The plugin can then upload by itself, or because an agent makes it | In Studio, open Manage Plugins and take the permission back, or remove the plugin |
| Roblox's web service, with an API key it can read | Don't keep a Roblox API key on this computer. Delete old ones in the Creator Dashboard |
| Roblox's add-on for Blender, if it is signed in | Don't install it, or sign it out |
| Your signed-in browser | Don't let an agent use a browser that is signed in to Roblox |

### The permission in Studio

Studio's Assistant settings have a tab "MCP Permissions" with "Publish & manage assets" (`asset:write`). Turned off, it stops an agent that is connected straight to Studio from creating assets. But:

- Roblox saves it **for each published game**. For every published game you open with an agent around, turn it off there. If Studio asks to turn it back on, say no.
- **It can't be used in a local test place**, such as our copies of the fixture place. Roblox writes so, and Studio on Rik's Mac showed the same (2026-12-23). Whether an agent can create assets there all the same isn't known. So in a test place, count only on what the table says.
- Nobody knows whether it covers `upload_image`, a tool of Studio's MCP server that uploads pictures from web addresses. Roblox doesn't say.
- It is only for agents from outside. It doesn't change what Studio's own Assistant can do.

The surest way is a Roblox account of its own for test places, with nothing in it that matters.

## What the check can't see

- **Whether an agent made it look right.** The check knows the import by its name and by its new meshes. An agent that gives another new model that exact name gets "arrived", if the two look alike to the check. It can do that when it is connected straight to Studio, and also with BetterStudio's own `studio.set_properties`, if you let it change things. BetterStudio tells it not to, and can't stop it. The new name uploads nothing, but the answer is then about the wrong model. A wrong "arrived" can also follow the upload of a file you never approved, if the agent named you another file to import: see the table above. If it matters, look at the model yourself.
- **Whether it is this import, if you left Studio's own name in the import window, or somebody put it in another model before the check.** Then it says "can't tell", or that nothing arrived, and lists what else is new. It never says that it is done.
- **Parts that somebody moved between models.** If a part of this import is gone, and a new part from another one that looks the same is dragged into its place, that counts as arrived.
- **Another import with the same asset IDs.** Roblox writes that Studio can reuse the asset ID of a mesh that was imported before in the same session. Two color versions of one prop could be such a case. **Then "arrived" can be about the wrong one.** It happens if this import was seen whole, and then no model with its name has its meshes any more: it was deleted, emptied, or renamed and changed. Another model with the same asset IDs is then taken for it, or a loose part, unless its name ends in another import's tag, in small letters as BetterStudio made it. The answer names the model that it is about. So give every import its name, and leave it. Rik accepted this limit on 2026-12-24. The other way was to say "can't tell" there, also for a good import that somebody renamed.
- **Whether you gave the model the right name.** If you give this import the name of another one, the other one counts as arrived. If two models that look alike kept Studio's own name, only you can say which is which.
- **Which account it went to.** Look at the top right of Studio, and at Creator in the import window.
- **An upload that left nothing in the place.** "Nothing arrived" doesn't mean that nothing was uploaded.
- **Whether a mesh is right in every point.** It compares the size of each part, how many triangles it has, and whether it has the pictures it should. If Studio doesn't let the triangles be counted, it goes by name and size, and says so. It doesn't compare positions, directions, colors or what the pictures show. In the one real import so far, the plain colors of the file didn't arrive: all parts were the same grey. It looks for color, normal, roughness and metalness pictures, and says how many others the file has, such as a glow, or a color picture that uses a second set of UVs. If parts aren't anchored, it says so, and the import still counts as arrived: the file did arrive whole, and you can anchor them in Studio without another import. Studio's import window starts with Anchored off. Look at the model.
- **"Upload to Roblox" in the import window doesn't stop the upload.** Roblox staff wrote that the meshes and pictures are uploaded either way.

## Not tried yet

Import was pressed for this once in real Studio, by Rik on a Mac on 2026-12-24, for the crate `multi_material_prop.glb` ([what the window showed and what arrived](survey/2E-local-build/import-window.md)). BetterStudio said "arrived", with all three meshes and the picture, and the model was still whole after the place was saved and opened again. What that doesn't show:

- **Whether a person can follow the clicks alone.** Rik asked an agent to do those before Import, so it opened the file, typed the path and changed the settings. Rik did check 2 and pressed Import. The steps came all at once then, and it wasn't clear which window was meant. Now they say when it opens, and the agent is told to give a few at a time. That wasn't tried.
- **Anything on Windows.** The command in check 1 for PowerShell was tried on Linux only, in PowerShell 7. The one for a Mac was tried there, with a plain file name.
- **The picture in a playtest or in a published game.** It was seen only in Studio's edit view.

[`LIVE.md`](../adapters/studio/tests/LIVE.md) step 7 is the check. Its part B uploads, and needs a yes for the one file it names, on each computer.
