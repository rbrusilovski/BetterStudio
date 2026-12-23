# Uploading a model by hand, and how the yes could be faked

For Rik and Tay. Roadmap 2E.

BetterStudio never uploads a model. A prop you want to keep goes to Roblox when **you** press Import in Studio. BetterStudio asks for your yes, gives you the clicks, and checks what arrived.

**It can't enforce your yes.** An agent that can run any command on your computer can do most of what you can. The list below says how, and what you can switch off.

## How it goes

1. Your agent asks to import a file. Without your yes, BetterStudio refuses and gives it no steps.
2. You run `betterstudio asset approve-upload <file>` in a terminal, in the project folder. It shows the file, its checksum, what is uploaded and that it can't be undone. You type the number it shows.
3. Your agent gives you every click and setting. You do them in Studio.
4. Your agent asks BetterStudio what arrived. Only "arrived" counts as done.

A yes is for one version of one file, and for one import. If the file changes, you are asked again. BetterStudio keeps a copy of the file you said yes to in `.betterstudio/imports/` in your home folder, and the clicks import that copy. On a second computer it is a second upload, with a yes of its own.

This works only in a copy of the fixture place, as `asset.import` does.

## How an agent could fake your yes

| How | Tried | What helps |
|---|---|---|
| It opens a terminal of its own, reads the number and types it | Works (on Linux) | Don't let the agent run every command without asking you. Say no to `asset approve-upload` when it asks to run it |
| It writes the note about your yes into `.betterstudio/imports/` itself, or swaps the copy and the note together | Works | Don't let the agent write outside the project folder |
| It starts BetterStudio with another home folder, where it wrote its own note | Not tried. Expect it to work | The same. The path in the clicks then isn't in your own home folder |
| It pipes numbers into the command, uses `--json`, or looks for a `--yes` | Refused | Nothing to do |
| It says yes through a BetterStudio tool or in a tool's input | Refused: no tool takes one | Nothing to do |
| It changes the file in the project after your yes | Refused before you have the steps. After that, the copy you said yes to is still the one imported | Nothing to do |
| It swaps only the copy | Refused at the next check. If it happens after you got the steps, you could import the wrong file | Import soon after your yes |
| It tells you something else than BetterStudio told it | Not tried | Compare the file name and checksum with the ones you saw in your own terminal |

**A faked yes uploads nothing by itself.** It only gets the agent the list of clicks. Somebody still has to press Import.

## How an agent could upload without BetterStudio

None of these was tried, because trying them uploads. They come from Roblox's documentation and staff posts.

| How | What you can switch off |
|---|---|
| Its own connection to Studio. Roblox lets an agent that is connected straight to Studio create assets, and this is on by default | In Studio, open the Assistant's permissions for each test place and turn off "Publish & manage assets" (`asset:write`). Remove Studio's own MCP server from your agent's settings, and leave BetterStudio's. If Studio asks to turn the permission back on, say no |
| It clicks Import itself, with control of your screen | Don't give an agent control of the screen while Studio is open |
| Studio's Auto-Reimport, which uploads again whenever a file changes | Keep it off. It is a beta feature |
| Roblox's web service, with an API key it can read | Don't keep a Roblox API key on this computer. Delete old ones in the Creator Dashboard |
| Roblox's add-on for Blender, if it is signed in | Don't install it, or sign it out |
| Your signed-in browser | Don't let an agent use a browser that is signed in to Roblox |

The surest way is a Roblox account of its own for test places, with nothing in it that matters.

## What the check can't see

- **Which account it went to.** Look at the top right of Studio, and at Creator in the import window.
- **An upload that left nothing in the place.** "Nothing arrived" doesn't mean that nothing was uploaded.
- **Whether a mesh is right in every point.** It compares the size of each part, how many triangles it has, and whether it has the pictures it should. If Studio doesn't let the triangles be counted, it goes by name and size, and says so. It doesn't compare positions, directions, colors or what the pictures show. Look at the model.
- **"Upload to Roblox" in the import window doesn't stop the upload.** Roblox staff wrote that the meshes and pictures are uploaded either way.

## Not tried yet

Nobody has imported a file this way in real Studio. The names of the settings come from Roblox's documentation, not from the screen. [`LIVE.md`](../adapters/studio/tests/LIVE.md) step 7 is that check. It needs Rik's yes for the one file it names.
