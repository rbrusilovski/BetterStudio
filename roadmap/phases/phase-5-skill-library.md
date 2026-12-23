# Phase 5 · Skill library

- **Directives:** Directives 004 (finish), 008 and 007
- **Unlocks when:** every pivotal item in Phase 4 is Complete
- **Spec sections:** §14 (all skill specs), §15 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Stages:** 13 (6 pivotal)

## Goal

Grow from one proven skill to a library, one validated batch at a time.

## Move on when

The six-skill core bundle is stable. Every later skill ships as a preview until its own gates pass.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| 5A | Grade, the lighting skill | Pivotal | Asset side | Phase 4 |
| 5B | Rigs and animation from Blender | Pivotal | Asset side | Phase 4 |
| 5C | Motion, the animation skill | Pivotal | Asset side | 5B |
| 5D | Port, for Blender | Pivotal | Asset side | Phase 4 |
| 5M | Test with Debug | Pivotal | Shared | Phase 4 |
| 5E | The six core skills are stable | Pivotal | Shared | 5A, 5C, 5D, 5M |
| 5F | Asset and environment skills | Non-pivotal | Asset side | 5E |
| 5G | Gameplay and simulation skills | Non-pivotal | Studio side | 5E. Interaction and Vehicles also need 4D, and NPCs needs 4E |
| 5H | Interface and presentation skills | Non-pivotal | Studio side | 5E |
| 5I | Systems and production skills | Non-pivotal | Studio side | 5E. Networking and Inventory also need 4D, and Streaming needs 4E |
| 5J | The Monetization skill | Non-pivotal | Studio side | 5E |
| 5K | Reliability skills | Non-pivotal | Shared | 5E. Optimization also needs 4E |
| 5L | Skills from other people | Optional | Shared | 5E |

### 5A Grade, the lighting skill

**Pivotal** · Asset side · probably several pull requests

**Result:** An agent can match a scene's lighting to a reference, and undo it.

**Done when:**

- Day and night looks each match their reference, and interiors stay readable.
- Undoing it restores the earlier lighting exactly, and nothing but lighting changes.
- It catches areas that are too bright, too dark or uneven.
- It says what Roblox can't reproduce.

**Needs:** Phase 4. **Risky:** No. **Only Rik or Tay:** Rik judges the look.

### 5B Rigs and animation from Blender

**Pivotal** · Asset side · probably several pull requests

**Result:** A rig and its animation arrive in Roblox with the right bones, poses and timing.

**Done when:**

- Bones, poses and timing match the source, closely enough by a limit set beforehand.
- It works for a character and for a machine.
- Motion that had to be simplified is reported.
- A rig we don't support is refused, never forced to fit.

**Needs:** Phase 4. **Risky:** No. **Only Rik or Tay:** Rik judges how the skin bends, and approves each upload.

### 5C Motion, the animation skill

**Pivotal** · Asset side · probably several pull requests

**Result:** An agent can make or adapt a character animation that plays without faults such as sliding feet.

**Done when:**

- Walking, sprinting and the changes between them play correctly on more than one kind of rig.
- It catches sliding feet, jumps in a loop and bad joints.
- A person can watch the result at game speed.
- Moving animation between rigs stays a preview until it is proven.

**Needs:** 5B. **Risky:** Yes. Two of its tools have no ready starting point (survey 0.1). **Only Rik or Tay:** Rik judges the motion, and approves each upload.

### 5D Port, for Blender

**Pivotal** · Asset side · probably several pull requests

**Result:** An agent using Port moves a Blender kit into Roblox with every source item accounted for.

**Done when:**

- The report says what happened to every source item.
- What arrived matches the source, apart from the differences listed.
- A port with differences is never called exact.
- It uses Forge and the existing import, not its own copies.
- It passes the Blender part of spec §14.26.

**Limits:** Its Three.js half stays a preview until 6H.

**Needs:** Phase 4. **Risky:** No. **Only Rik or Tay:** Do the import step. Rik judges how close it looks, and approves each upload.

### 5M Test with Debug

**Pivotal** · Shared · probably several pull requests

**Result:** An agent can prove a bug is there, find its real cause, and prove it is gone.

**Done when:**

- It tells passing, failing, stuck and out-of-date results apart.
- It can make a reported bug happen again, even one that comes and goes.
- The cause it names is the real one, even when the log misleads.
- After the fix the bug is gone and nothing else broke. Hiding the error doesn't count.

**Needs:** Phase 4. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 5E The six core skills are stable

**Pivotal** · Shared · probably several pull requests

**Result:** All six core skills have earned the word "stable".

**Done when:**

- Each passes its spec checks from a clean install, alone and with the others.
- Each beats the same agent without it on work its builder never saw.
- Each has done a real job on a copy of a real project.
- Each says which Studio and Blender versions it was tested on.
- Every skill that hasn't passed is shown as a preview.

**Limits:** If one of the six misses, the stage stays open. Every later skill must pass the same checks before it stops being a preview.

**Needs:** 5A, 5C, 5D, 5M. **Risky:** Yes. Users will rely on the word. **Only Rik or Tay:** Pick the real project and approve the budget. Rik judges looks and feel.

### 5F Asset and environment skills

**Non-pivotal** · Asset side

**Result:** Avatar, Terrain, Architecture, Foliage and Materials each ship as a preview.

**Done when:**

- Each skill passes its checks in spec §14.04 to §14.08.
- Together they can make a small landscape with a building, plants and a dressed character.
- Tools they share exist once.

**Limits:** Each skill gets its own stage prompt and pull request, and ships without waiting for the others. It stays a preview until it passes what 5E asks.

**Needs:** 5E. **Risky:** No. **Only Rik or Tay:** Rik judges the looks, and approves each upload.

### 5G Gameplay and simulation skills

**Non-pivotal** · Studio side

**Result:** Locomotion, Physics, Vehicles, Interaction, NPCs and Camera each ship as a preview.

**Done when:**

- Each skill passes its checks in spec §14.12 to §14.17.
- Together they can make a small playable course.
- Tools they share exist once.

**Limits:** Each skill gets its own stage prompt and pull request, and ships without waiting for the others. It stays a preview until it passes what 5E asks.

**Needs:** 5E. Interaction and Vehicles also need 4D, and NPCs needs 4E. **Risky:** No. **Only Rik or Tay:** Rik judges how each one feels to play.

### 5H Interface and presentation skills

**Non-pivotal** · Studio side

**Result:** Interface, Effects, Audio, Input and Polish each ship as a preview.

**Done when:**

- Each skill passes its checks in spec §14.09 to §14.11, §14.25 and §14.29.
- Together they can make menus and a HUD that work on a computer and a phone.
- Tools they share exist once.

**Limits:** Each skill gets its own stage prompt and pull request, and ships without waiting for the others. It stays a preview until it passes what 5E asks.

**Needs:** 5E. **Risky:** No. **Only Rik or Tay:** Rik judges the look and sound, and approves each upload. Try it on a real phone and controller.

### 5I Systems and production skills

**Non-pivotal** · Studio side

**Result:** Networking, Streaming, Persistence, Inventory and Economy each ship as a preview.

**Done when:**

- Each skill passes its checks in spec §14.18, §14.19 and §14.21 to §14.23.
- What a player saves is what they get back.
- Nobody gains or loses items through lag, repeated requests or leaving partway.
- The server refuses every bad request.
- Tools they share exist once.

**Limits:** Each skill gets its own stage prompt and pull request, and ships without waiting for the others. It stays a preview until it passes what 5E asks. No test touches live player data.

**Needs:** 5E. Networking and Inventory also need 4D, and Streaming needs 4E. **Risky:** Yes. Mistakes lose player data. **Only Rik or Tay:** Nothing extra.

### 5J The Monetization skill

**Non-pivotal** · Studio side

**Result:** An agent can add a Roblox purchase that charges and delivers correctly.

**Done when:**

- It passes its checks in spec §14.24.
- A purchase is delivered once, even when Roblox repeats the receipt.
- Cancelled and missing purchases are handled.
- What the player is told matches what they get.

**Limits:** No test makes a real purchase. It stays a preview until it passes what 5E asks.

**Needs:** 5E. **Risky:** Yes. It handles real money. **Only Rik or Tay:** Approve the plan before it starts, after reading Roblox's purchase rules.

### 5K Reliability skills

**Non-pivotal** · Shared

**Result:** Optimization and Finish each ship as a preview.

**Done when:**

- Each skill passes its checks in spec §14.20 or §14.30.
- Optimization finds the real cause of a slowdown, makes it measurably faster, and never trades away looks without saying so.
- Finish separates missing from untested, and fills the gaps instead of only reporting them.

**Limits:** Each skill gets its own stage prompt and pull request, and ships without waiting for the others. It stays a preview until it passes what 5E asks.

**Needs:** 5E. Optimization also needs 4E. **Risky:** No. **Only Rik or Tay:** Rik judges whether anything looks worse.

### 5L Skills from other people

**Optional** · Shared · probably several pull requests

**Result:** Someone can use a skill BetterStudio didn't make after seeing and approving what it can do.

**Done when:**

- Before installing, a person sees who made it, what it can touch and what code it runs.
- It can't do more than it declared, or override the project's rules.
- Once approved, it works as its maker says.
- It can be removed completely.

**Limits:** Nothing installs without a person's yes.

**Needs:** 5E. **Risky:** Yes. It runs strangers' code. **Only Rik or Tay:** Approve the trust rules.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
