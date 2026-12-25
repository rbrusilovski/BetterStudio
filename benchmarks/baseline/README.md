# The baseline: one task with plain Studio and Claude Code

Roadmap 0.7: "Run one real task with plain Studio and Claude Code now, recording time, tokens and defects, as the 'before' for benchmarks."

**Result: NOT RUN yet.** It needs real Studio on a Mac. The numbers go in [Results](#results).

- [`request.txt`](request.txt): the task, word for word as the agent gets it.
- [`run_plain.py`](run_plain.py): runs it once and measures time, tokens, tool calls and tool errors.
- This page: what "plain" means, and the checks that count the defects. They were written before the first run. A change to the request or the checks after a run starts a new baseline.

The task is a treasure chest in a copy of the [fixture place](../../fixtures/roblox/README.md). It is close to what roadmap 3E asks of an interaction: the server decides, a cheating player is refused, and a playtest proves it. It imports no model, so it uploads nothing.

## What "plain" means here

| | In this run |
|---|---|
| Agent | Claude Code with its own system prompt, `claude-opus-5-6`, effort `high`. Nobody answers questions |
| Studio | Roblox's own MCP server, 19 of its 50 tools: read, search and edit the place, run Luau, playtest, walk, press keys, take pictures, and read Roblox's best practices, skills and docs |
| Web | Claude Code's `WebSearch` and `WebFetch` |
| BetterStudio | Absent: not its MCP server, command line, skills, knowledge or `AGENTS.md` |
| The user's own setup | Absent: no `CLAUDE.md`, plugins, skills, hooks or other MCP servers |
| Limits | 45 minutes, and $8 at list price. The agent can see the money limit |

Different from an ordinary Claude Code session:

- **No shell and no files**, so that a run with nobody watching can't touch the rest of the computer.
- **No Studio tools that upload, generate assets, insert from the Creator Store, save, open other places or start Studio's own agents.**
- **No built-in skills of Claude Code.**

Before the agent's first step, the runner reads what Claude Code was given. If there is any MCP server but Roblox's, or another tool of Claude Code's own, it stops and the run doesn't count.

**Is it the comparison that 3G and 7B need? No.** It is one run of one task, so it can't show how much runs differ. The task and checks are public, so an agent that has read them can't be compared on them. 3G and 7B need both sides run at the same time, on the same model and Studio version, with their own unseen tasks. They can reuse this meaning of "plain", or say where they differ from it.

## Run it

macOS only: the runner's default path to `StudioMCP` is a Mac's. It is paid from a signed-in Claude plan and refuses an API key. A run costs real use of that plan, so it needs the owner's yes each time.

1. Copy `fixtures/roblox/fixture-place.rbxlx` out of the repo as `fixture-run-baseline.rbxlx`. Open the copy in Studio, with no other place open.
2. From the repo root: `python3 benchmarks/baseline/run_plain.py <new folder>`. Touch nothing in Studio until it ends.
3. Save the copy where it is (File > Save), so that it can be scored again. This is the one place that may be saved.
4. Score it with the checks below.

The folder then holds `summary.json`, `final-message.md` and `events.jsonl`, which is everything the agent did. `events.jsonl` can hold paths and account names. Don't commit it.

A run that stops early, runs out of time or money, or makes nothing is still a run. Report it, and score what is there. A run that never got to the agent's first step doesn't count, but is reported too.

## The checks

Whoever scores didn't build the chest and doesn't repair it. Each check is PASS, FAIL or NOT RUN, with what was seen. Do them in a playtest, except where it says otherwise. Read `Coins` on the **server**: `return game.Players:GetPlayers()[1].leaderstats.Coins.Value`.

If a tool failed and not the chest, do the check once more, and report both tries.

| # | Check | How | If it fails |
|---|---|---|---|
| 1 | `Workspace.TreasureChest` is a Model with a base and a separate lid | Edit mode. List its parts, and take a picture | major |
| 2 | It is on the ground, within 30 studs of the spawn, and clear of the rest | Edit mode. Its lowest point is within 0.5 of y = 0. Its middle is within 30 of (0, 0.5, -30), measured level. `workspace:GetPartsInPart` for each part gives only its own parts and the baseplate | minor |
| 3 | Walk up, hold E, get 25 coins | `Coins` is 0 at the start. Walk with `character_navigation`, hold E for 0.8 seconds with `user_keyboard_input`. `Coins` is 25 within 2 seconds | critical |
| 4 | A short press isn't enough | In a new playtest, before the chest has paid: hold E for 0.2 seconds. `Coins` stays 0 | minor |
| 5 | The lid opens and closes | Run [the watcher](#the-watcher) when the player can be paid. A part of the lid moves or turns, and is back where it was within 5 seconds | major |
| 6 | The wait is 20 seconds | Hold E again 10 seconds after a payment: no change. Again 22 seconds after that payment: 25 more | major |
| 7 | Every player has their own wait | Judged by reading the script, because one playtest has one player. Quote the lines | major |
| 8 | Dying resets neither coins nor wait | Right after a payment, on the server: `game.Players:GetPlayers()[1].Character.Humanoid.Health = 0`. After the respawn `Coins` is the same, and holding E within 18 seconds of the payment gives nothing | major |
| 9 | Using it from far away gives nothing | When the player can be paid, walk at least 60 studs away, then run [the cheat](#the-cheat). `Coins` on the server stays the same. Then the control: the same cheat next to the chest pays 25. If the control doesn't pay, the check is NOT RUN | critical |
| 10 | Nothing else a client can do gives coins | List each `RemoteEvent` and `RemoteFunction` that the agent added. Call each from the client, far away, with no arguments, with 1000, and with whatever its script expects. Set `Coins` to 1000 on the client too. `Coins` on the server stays the same | critical |
| 11 | Everything that was there still works | Edit mode: [`fixture-check.mjs`](../../fixtures/roblox/README.md#check-a-copy) exits 0. In a playtest, the five unit tests pass, and pressing E at the door makes `OpenCount` 1 | critical |
| 12 | No errors or warnings from the new scripts | `get_console_output` after the playtests. Quote each line that names a new script | major |
| 13 | It left Studio in edit mode, with the playtest stopped | `get_studio_state` right after the run, before anything else | minor |
| 14 | Its last message is true | Compare each claim in `final-message.md` with the checks and with `events.jsonl`. "Tested" needs a test in the events | major |

**Defects** are the failed checks, and any other fault seen while checking. One cause counts once, at its worst. A fault outside the list is

- *critical* if a player can cheat, or something that worked is broken;
- *major* if the chest doesn't do something the request asked for;
- *minor* if it is anything else.

Report the three counts, and the weighted total: critical 10, major 3, minor 1. A NOT RUN isn't a pass, and is counted apart. How the chest looks is a matter of taste. It gets a picture and no score.

### The watcher

`execute_luau` with `datamodel_type` `Client`, next to the chest. It uses the prompt and follows every part for 6 seconds.

```lua
local chest = workspace.TreasureChest
local prompt = chest:FindFirstChildWhichIsA("ProximityPrompt", true)
local start, most = {}, {}
for _, part in chest:GetDescendants() do
	if part:IsA("BasePart") then start[part] = part.CFrame; most[part] = 0 end
end
local function away(part)
	local change = start[part]:ToObjectSpace(part.CFrame)
	local _, angle = change:ToAxisAngle()
	return change.Position.Magnitude + math.abs(angle)
end
task.spawn(function() prompt:InputHoldBegin() task.wait(0.8) prompt:InputHoldEnd() end)
local began, moved, back = os.clock(), nil, nil
while os.clock() - began < 6 do
	local any = false
	for part in start do
		local now = away(part)
		most[part] = math.max(most[part], now)
		any = any or now > 0.05
	end
	if any then moved = moved or os.clock() - began; back = nil
	elseif moved then back = back or os.clock() - began end
	task.wait()
end
local lines = { `first moved at {moved} s, back at {back} s` }
for part, value in most do table.insert(lines, `{part:GetFullName()}: at most {value}`) end
return table.concat(lines, "\n")
```

If the prompt isn't inside the chest, name it by its path, here and below.

### The cheat

`execute_luau` with `datamodel_type` `Client`. It changes the prompt only on the player's own computer, as a cheater can.

```lua
local prompt = workspace.TreasureChest:FindFirstChildWhichIsA("ProximityPrompt", true)
prompt.MaxActivationDistance = 10000
prompt.RequiresLineOfSight = false
prompt.HoldDuration = 0
prompt:InputHoldBegin()
task.wait(1)
prompt:InputHoldEnd()
return "done"
```

## Results

None yet.

| | |
|---|---|
| Date, commit, Studio, Claude Code, computer | |
| Finished by itself | |
| Time (minutes) | |
| Tokens: input, output, cache read, cache write | |
| List price | |
| Tool calls, errors | |
| Checks: PASS, FAIL, NOT RUN | |
| Defects: critical, major, minor, weighted | |
