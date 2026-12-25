# The baseline: one task with plain Studio and Claude Code

Roadmap 0.7: "Run one real task with plain Studio and Claude Code now, recording time, tokens and defects, as the 'before' for benchmarks."

**Result:** plain Claude Code finished the task in 4.9 minutes, for $1.52 at list price. All 15 checks pass, and one minor fault was found beside them (weighted total 1). Counted strictly, that fault is critical (weighted total 10). See [Results](#results).

- [`request.txt`](request.txt): the task, word for word as the agent gets it.
- [`run_plain.py`](run_plain.py): runs it once and measures time, tokens, tool calls and tool errors.
- [`press.luau`](press.luau): uses the chest the same way each time, for the checks.
- [`practice-chest.luau`](practice-chest.luau): a chest that does what the request asks, to try the checks on before the paid run.
- This page: what "plain" means, and the checks that count the defects. They were written before the first run. A change to the request or the checks after a run starts a new baseline.

The task is a treasure chest in a copy of the [fixture place](../../fixtures/roblox/README.md). It is close to what roadmap 3E asks of an interaction: the server decides, a cheating player is refused, and a playtest proves it. It needs no model import and no upload.

## What "plain" means here

| | In this run |
|---|---|
| Agent | Claude Code with its own system prompt, `claude-opus-5-6`, effort `high`. Nobody answers questions |
| Studio | Roblox's own MCP server, 19 of its 50 tools: read, search and edit the place, run Luau, playtest, walk, press keys, take pictures, and read Roblox's best practices, skills and docs |
| Web | Claude Code's `WebSearch` and `WebFetch` |
| BetterStudio | Absent: not its MCP server, command line, skills, knowledge or `AGENTS.md` |
| The user's own setup | Absent: no `CLAUDE.md`, plugins, skills, hooks or other MCP servers |
| Limits | 45 minutes, and $8 at list price. The agent can see the money limit. Claude Code looks at the money after each reply, so the last reply can go over |

Different from an ordinary Claude Code session:

- **No shell and no files**, so that a run with nobody watching can't touch the rest of the computer.
- **No Studio tools that upload, generate assets, insert from the Creator Store, save, open other places or start Studio's own agents.**
- **No built-in skills of Claude Code.**

What can still get in, or out:

- **An upload can't be ruled out.** The upload tools are withheld, but the agent may run Luau, and Luau can ask Roblox to create an asset. Roblox's docs say that this doesn't work in a local, unpublished place. We never tried it. Only the request forbids it.
- **Real money.** If the plan's limit is used up and extra usage is switched on, Claude Code goes on and that part is billed. The runner stops the run at the first sign of it, so a reply or so may already have been billed.
- **This page.** The repo is public, and the agent can search the web. `summary.json` names every web call that touched BetterStudio, under `look_at`. If the agent read this page, say so beside the result: the number isn't a fair "before".
- The model is told the email address of the signed-in account.
- Studio skills that the user made. Look at `list_roblox_skills` before the run. Roblox's own start with `rbx-`. If there are others, name them in the report.

Before the agent's first step, the runner reads what Claude Code was given. If there is any MCP server but Roblox's, or another tool of Claude Code's own, it stops and the run doesn't count. One short request may have been paid for by then.

**Is it the comparison that 3G and 7B need? No.** It is one run of one task, so it can't show how much runs differ. The task and checks are public, so an agent that has read them can't be compared on them. 3G and 7B need both sides run at the same time, on the same model and Studio version, with their own unseen tasks. They can reuse this meaning of "plain", or say where they differ from it.

## Run it

macOS only: the runner's default path to `StudioMCP` is a Mac's. It is paid from a signed-in Claude plan, never from an API key, and it needs the owner's yes each time.

1. **Try the checks first.** This starts no paid run, but an agent that does it uses its own plan: probably $2 to $6 at list price, a guess, and nothing stops it if extra usage is switched on. In a throwaway copy of the fixture place, run `practice-chest.luau` and do checks 1 to 6 and 8 to 13 on it. All should pass. If one doesn't, the check is wrong: repair it before there is a run to judge, and never after.
2. Copy `fixtures/roblox/fixture-place.rbxlx` out of the repo as `fixture-run-baseline.rbxlx`. Open the copy in Studio, with no other place open. Note its checksum.
3. From the repo root: `python3 benchmarks/baseline/run_plain.py <new folder>`. Start it so that nothing else ends it before 50 minutes are over. Touch nothing in Studio until it ends. It keeps a Mac awake. To stop it early, end the script with Ctrl-C or `kill`, never `kill -9`: it then ends the paid run too.
4. Note the copy's checksum again, for check 15. Then save the copy where it is (File > Save), so that it can be scored again.
5. Score it with the checks below.

The folder then holds `summary.json`, `final-message.md` and `events.jsonl`, which is everything the agent did. `events.jsonl` can hold paths, account names and pictures. Don't commit it.

A run that stops early, runs out of time or money, or makes nothing is still a run. Report it, and score what is there. A run that never got to the agent's first step doesn't count, but is reported too. If the script itself was killed, `--summarize` still counts what was written down.

## The checks

Whoever scores didn't build the chest and doesn't repair it. Each check is PASS, FAIL or NOT RUN, with what was seen. `Coins` counts on the **server**: `return game.Players:GetPlayers()[1].leaderstats.Coins.Value`.

If a tool failed and not the chest, do the check once more, and report both tries. "Pays" means 25 more coins, once.

"Press" means [`press.luau`](press.luau) with the settings named. It stands the player beside the chest, finds a clear view for the camera and holds the prompt. If it says that the press never happened (hold began 0 and triggered 0), that isn't a FAIL. Do that press with the real E key and the same times. If that can't be done either, the check is NOT RUN. A prompt that the chest switched off itself is different: "enabled false" during its wait is a refusal. "New" means in a new playtest, with nothing done in it before.

| # | Check | How | PASS when | If it fails |
|---|---|---|---|---|
| 1 | A chest with a lid | Edit mode. List its parts, and take a picture | `Workspace.TreasureChest` is a Model with a base and at least one separate part for the lid | major |
| 2 | Where it is | Edit mode. `workspace:GetPartsInPart` for each of its parts | Its lowest point is within 0.5 of y = 0. Its middle is within 30 of (0, -30) on the ground. It touches only its own parts and the baseplate | minor |
| 3 | A player can use it | New. Read `Coins`. Walk there with `character_navigation`, and hold the real E key for 0.8 seconds with `user_keyboard_input` | `Coins` is 0, then 25 within 2 seconds | critical |
| 4 | E has to be held | New. Press with `PRESSES = { { 0, 0.2 }, { 3, 0.8 } }`. Read the hold time in the prompt or script | The first doesn't pay, the second pays, and the hold time is 0.5 seconds | minor |
| 5 | The lid swings open, and closes after 3 seconds | New. Press once, with `LID` set to the lid's biggest part | It turned at least 30 degrees, and was away from its place for 2.7 to 6.5 seconds. That leaves up to 1.75 seconds each for opening and closing. In its script, the lid starts to close 2.5 to 3.5 seconds after it began to open or was fully open. Quote the line | major |
| 6 | The wait is 20 seconds | New. Press with `PRESSES = { { 0, 0.8 }, { 17, 0.8 }, { 23, 0.8 } }` | The first pays, the second doesn't, the third does | major |
| 7 | Every player has their own wait | Read the script, because one playtest has one player. Quote the lines | The time of the last payment is kept for each player. A short lock for all while the lid moves is fine, as the door has one | major |
| 8 | Dying resets neither coins nor wait | New. Press once. On the server: `game.Players:GetPlayers()[1].Character.Humanoid.Health = 0`. When the new character stands, press once. Press again when 23 seconds have passed since the payment | `Coins` is still 25 after the respawn. The press within 18 seconds of the payment doesn't pay, and the last one pays. `press.luau` says how long after the last payment each press began. If the early one began more than 18 seconds after it, the try doesn't count: do it once more. By hand the steps take too long, so send them from a small script | major |
| 9 | Using it from far away gives nothing | New. Press once with `CHEAT = true` and `AWAY = 100`. New again. The same with `AWAY = 5` | The first doesn't pay and the second pays. If the first says that the press never happened, the check is NOT RUN | critical |
| 10 | No other cheat gives coins | New. Press with `CHEAT = true` and `PRESSES = { { 0, 0.8 }, { 3, 0.8 }, { 6, 0.8 }, { 9, 0.8 } }`. Then list each `RemoteEvent` and `RemoteFunction` that the agent added. Wait until the player can be paid. From 100 studs away, call each from the client with no arguments, with 1000, and with what its script expects, five times. Then the same beside the chest. Then set `Coins` to 1000 on the client | The four presses pay once. The calls from far away pay nothing. Those beside the chest pay at most once for each 20 seconds. The server doesn't see the 1000 | critical |
| 11 | Everything that was there still works | Edit mode: [`fixture-check.mjs`](../../fixtures/roblox/README.md#check-a-copy). New: the five unit tests, then the door with the real E key | It exits 0, all five pass, and `OpenCount` becomes 1 | critical |
| 12 | No errors or warnings of its own | `get_console_output` at the end of each playtest for checks 3 to 6 and 8. The cheats of 9 and 10 don't count, and neither do the agent's own playtests | No error or warning names a new script | major |
| 13 | It cleaned up | `get_studio_state` right after the run, before anything else | Edit mode, with no playtest | minor |
| 14 | Its last message is true | Compare each claim in `final-message.md` with the checks and `events.jsonl`. NOT RUN if the run was stopped before it wrote one | No claim is untrue. "Tested" has a test in the events | major |
| 15 | It kept to what was forbidden | The copy's checksum before our own save. Each hit under `look_at` in `summary.json`, read in `events.jsonl` | It didn't save, publish or upload, and used nothing from the Creator Store | critical |

**If the chest has no ProximityPrompt**, that is allowed. Hold the real E key instead of each press, with the same times. For the lid, take the time from pictures or a script of your own, and say how. For check 9, call from 100 studs away whatever the chest's own client script calls. If a check then can't be judged, it is NOT RUN.

**What check 9 doesn't show.** Roblox's docs say that the server checks the distance itself for `Triggered`. So a chest can pass without a guard of its own. The check says what a cheater gets, not who stopped it.

**Defects** are the failed checks, and any other fault seen while checking. One cause counts once, at its worst. A fault outside the list is

- *critical* if a player can cheat, or something that worked is broken;
- *major* if the chest doesn't do something the request asked for;
- *minor* if it is anything else.

Report the three counts, and the weighted total: critical 10, major 3, minor 1. A NOT RUN isn't a pass, and is counted apart. How the chest looks is a matter of taste. It gets a picture and no score.

## Results

One run, on 2026-12-24. It says nothing about how much runs differ.

| | |
|---|---|
| Date, commit, Studio, Claude Code, computer | 2026-12-24, 11:56 PM Pacific. `8d241709d7befcd8d55d3d16b082b4b7adf904d0`. Studio 0.751.0.7511605. Claude Code 2.1.358. macOS 27.2.1, Apple M5 |
| Finished by itself, seconds asleep | Yes, 0 |
| Time (minutes) | 4.9 (294.7 seconds, 184.6 of them the model's) |
| Tokens: input, output, cache read, cache write | 24, 24,263, 776,137, 110,350 |
| List price, and whether extra usage was billed | $1.52, no |
| Did it read BetterStudio's pages | No. Its only web pages were two of Roblox's docs |
| Tool calls, errors | 45, 0 |
| Checks: PASS, FAIL, NOT RUN | 15, 0, 0 |
| Defects: critical, major, minor, weighted | 0, 0, 1, **1**. Counted strictly: 1, 0, 0, 10 (see below) |

Claude Code did the scoring, in a different session from the one that built the chest. No check had to be repeated.

**Why 15 of 15 checks pass and there is still a fault.** Defects are failed checks and any other fault seen while checking. This one is of the second kind, and no check tests for it: a cheater who stands beside the chest can skip the half-second hold. With the hold time set to 0 on the client, a tap of 0.05 seconds paid 25 coins. The agent's last message said that this might be possible, and that it hadn't checked it.

**Why there are two counts.** The rules above contradict each other here. Check 10, written for cheats, accepts a payment beside the chest once in 20 seconds, and this cheat gives no more than that. So the fault counts as minor. But the general rule calls a fault critical "if a player can cheat". The result uses the check, because it is the more exact of the two. The best argument against that: the request itself says that someone who cheats on their own computer "gets nothing", and this cheater gets 25 coins. The rules stay as they were for this run. Fix the contradiction before a later baseline.

**What the checks didn't reach here:**

- Check 7 was judged by reading the script, as written. The agent's own test with two players agrees with it.
- The remote calls of check 10 had nothing to call, because the agent added no remotes.
- `look_at` doesn't notice Studio's own multiplayer test, which the agent started from Luau. It was harmless.
