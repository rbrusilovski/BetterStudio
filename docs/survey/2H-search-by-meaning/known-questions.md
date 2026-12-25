# The known questions: every setting tried, and my rewordings

Beside [the record](README.md). Everything here was done before the first gate, on questions for learning only. "Gained" and "lost" are against the word search of `553152f`: 7 of 60 as typed, 52 of 60 as searched.

## The least likeness

These are the limits tried with the final recipe. 0.50 was in the candidate first, and 0.54 is in it now.

| Limit | As typed: gained, lost of 60 | `nothing_found` of 25 | As searched: gained, lost of 60 | `nothing_found` of 25 |
|---|---|---|---|---|
| 0.40 | 19, 0 | 13 to 1 | 6, 0 | 7 to 2 |
| 0.45 | 15, 0 | 13 to 6 | 6, 0 | 7 to 4 |
| 0.50 | 10, 0 | 13 to 11 | 6, 0 | 7 to 4 |
| 0.52 | 10, 0 | 13 to 11 | 6, 0 | 7 to 5 |
| **0.54** | **9, 0** | **13 to 12** | **6, 0** | **7 to 6** |
| 0.55 | 7, 0 | 13 to 12 | 6, 0 | 7 to 6 |
| 0.56 | 6, 0 | 13 to 12 | 6, 0 | 7 to 6 |
| 0.58 | 4, 0 | 13 to 12 | 6, 0 | 7 to 6 |
| 0.60 | 3, 0 | 13 to 13 | 6, 0 | 7 to 6 |
| 0.62 | 3, 0 | 13 to 13 | 6, 0 | 7 to 7 |
| 0.65 | 2, 0 | 13 to 13 | 2, 0 | 7 to 7 |

A reviewer ran 0.53 as typed: 9 gained, as at 0.54. **The number sits near an edge:** at 0.55 two fewer are gained as typed, and 12 of the 170 known wordings have a nearest passage within 0.01 of 0.54.

## All settings

About 130, in this order:

| Settings | What varied |
|---|---|
| 33 | How the lists are joined: the two word lists alone, and 4 combinations of lists, each with 4 values for how fast a lower rank counts less (5, 10, 30, 60), for MiniLM and for potion |
| 8 | The limit, with an earlier recipe that let two passages of a page in: 0, 0.35, 0.40, 0.45, 0.50, 0.55, 0.60, 0.65 |
| 56 | At limit 0.50: 7 weightings, each keeping 0 to 3 of the word search's first passages, and with 1 or 2 passages of a page |
| A few | The same recipe with bge-small, potion and MiniLM in full precision |
| 20 | The sorting model: 2 sources for its 20 passages, 5 limits, keeping 0 or 2 |
| 11 | The table above |

Only the numbers in the tables here and in the record were kept. The code for the other models and settings wasn't.

## My rewordings

The trial questions as I think an agent would search for them. **I wrote them after seeing which pages were expected**, so they aren't an independent test. A reviewer wrote their own before looking up any page, and got 51 to 57 of 60, 6 gained and 0 lost, and `nothing_found` 9 to 8. `E` has an answer in the sources, `N` has none. The numbers are those of 2D's trial questions, which hold the typed wordings and the page lists. They aren't in the repository.

| | As searched |
|---|---|
| E01 | Why do physics parts stop moving at low speed and hang in the air until touched (assembly sleeping)? |
| E02 | Vehicle steering lags when a passenger sits before the driver: network ownership of the vehicle |
| E03 | How many studs is a meter, converting real-world units to studs |
| E04 | Which constraint works like a universal joint for a drive shaft, transferring rotation at an angle |
| E05 | Collision groups so only some players can pass through a door |
| E06 | Raycast hits the shooter's own character: exclude it with RaycastParams filter |
| E07 | Instance is nil in LocalScript on mobile with StreamingEnabled, wait for a distant model to stream in |
| E08 | Workspace SignalBehavior deferred events run later than immediate |
| E09 | RemoteEvent passing a table with mixed numeric and string keys loses values |
| E10 | Restrict what scripts inside a free model can do with sandboxing and script capabilities |
| E11 | Table shared by reference between players, how to clone a default data table |
| E12 | Native code generation for Luau scripts with --!native |
| E13 | Luau type refinement of optional type after nil check |
| E14 | Luau lint disable unused local variable warning |
| E15 | Why is the Lua io library not available in Luau sandbox |
| E16 | DataStore request queue full, requests dropped, throttling error codes |
| E17 | Restore a previous version of a player's data store key |
| E18 | MessagingService publish a message to all servers |
| E19 | Store API keys securely for HttpService requests with secrets |
| E20 | Webhook to Discord for subscription cancelled event |
| E21 | Open Cloud API key expired after not being used |
| E22 | Publish a place with Open Cloud API from GitHub Actions CI |
| E23 | Image button border corners stretch when resizing, 9-slice scaling |
| E24 | Display a rotating 3D model in a GUI with ViewportFrame |
| E25 | ScreenGui resets when the player respawns, ResetOnSpawn |
| E26 | Filter player-entered text such as pet names with TextService FilterStringAsync |
| E27 | Add a chat tag before a player's name for staff with TextChatService |
| E28 | Hide player name and health bar above the character's head |
| E29 | Pathfinding avoid a lava region with PathfindingModifier costs |
| E30 | Test teleporting between places in Studio before publishing |
| E31 | Update all copies of a model at once with packages |
| E32 | Eligibility requirements for rewarded video ads, minimum visitors |
| E33 | Atmosphere haze and density to make distant terrain look foggy |
| E34 | Highlight instances limit, some highlights don't render |
| E35 | Cut a hole in a part with negate and union, solid modeling |
| E36 | Terrain with two different grass colors, MaterialVariant custom terrain material |
| E37 | Muffle all sound underwater with EqualizerSoundEffect |
| E38 | ProcessReceipt developer product purchase not granted because the server shut down |
| E39 | Developer Exchange minimum earned Robux and exchange rate |
| E40 | Matchmaking by player skill level, put similar players in the same server |
| E41 | Stop automatic translation of NPC names, AutoLocalize |
| E42 | Simulate poor network connection and latency in Studio |
| E43 | Create a dockable plugin widget window with DockWidgetPluginGui |
| E44 | Find which script uses the most CPU time with the Script Profiler |
| E45 | Server crashes from running out of memory, where to see memory usage |
| E46 | Stop rain particles from passing through roofs |
| E47 | Play a footstep sound at an animation event marker |
| E48 | Inverse kinematics to make the character's hand reach a door handle, IKControl |
| E49 | Split group revenue between members by percentage, group payouts |
| E50 | Item duplication when a player switches servers quickly, data store session locking |
| E51 | Studio MCP server not connecting to the AI coding agent, troubleshooting |
| E52 | FBX exported from Blender is rotated 90 degrees, axis settings |
| E53 | Using copyrighted characters in a Roblox game, intellectual property rules |
| E54 | Blender sculpting workflow from blockout to retopology and baking |
| E55 | Ragdoll jitters at the HumanoidRootPart while lying on the ground |
| E56 | Does Roblox support custom shaders |
| E57 | Changing the price of private servers, what happens to existing subscriptions |
| E58 | Lock the screen orientation to portrait on mobile devices |
| E59 | Transfer ownership of a game from a user to a group |
| E60 | Classic shirt template image size and download |
| N01 | Recover a hacked Roblox account after the email was changed |
| N02 | Cost in Robux to change a username |
| N03 | Delete a Roblox group or community you own |
| N04 | HD Admin give a player admin rank |
| N05 | ACS gun kit bullet drop setting |
| N06 | Knit framework call one service from another service |
| N07 | Set up roblox-ts to write Roblox games in TypeScript |
| N08 | Split screen local multiplayer on Xbox |
| N09 | Twitch chat integration to vote on in-game events |
| N10 | Bloxlink give verified role on Discord server join |
| N11 | Typical commission price for a builder to make a map |
| N12 | Elo rating formula points gained for beating a higher ranked player |
| N13 | Generate a sudoku puzzle with a unique solution |
| N14 | Import a Minecraft world into Roblox Studio |
| N15 | Boids flocking algorithm for a school of fish |
| N16 | Chess AI minimax algorithm script |
| N17 | Roblox Studio crashes on startup after a graphics driver update |
| N18 | Use a MIDI keyboard as input for an in-game piano |
| N19 | Display a web page in a SurfaceGui, web browser in game |
| N20 | Generate a QR code from a string on a SurfaceGui |
| N21 | Export a Roblox game as a standalone exe for Steam |
| N22 | Import Marvelous Designer clothing with clean topology |
| N23 | VR hand tracking without controllers |
| N24 | Maze generation algorithm that is always solvable |
| N25 | Import Google Maps or OpenStreetMap streets as a Roblox map |
