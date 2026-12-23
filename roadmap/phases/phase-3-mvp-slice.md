# Phase 3 · MVP slice: Forge and the Blender bridge

- **Directives:** Directives 004 and 005 · the MVP slice
- **Unlocks when:** every pivotal item in Phase 2 is Complete
- **Spec sections:** §14.03, §17, §17.1, §27.1 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Stages:** 7 (6 pivotal)

## Goal

Prove the whole product idea end to end on one real asset before building anything wider.

## Move on when

Blender prop → Roblox → one interaction → a real test → matched captures. Changing the source and re-importing keeps placement and behaviour, and Forge beats plain Studio on the same task.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| 3A | Build and change a scene safely | Pivotal | Studio side | Phase 2 |
| 3B | A Blender prop arrives correctly | Pivotal | Asset side | 2A, 2E |
| 3C | Re-import without losing work | Pivotal | Shared | 3A, 3B |
| 3D | Forge, the first real skill | Pivotal | Asset side | 2B, 2D, 3B |
| 3E | The whole example, working | Pivotal | Shared | 2D, 3C, 3D |
| 3G | First comparison with plain Studio | Pivotal | Shared | 3E |
| 3F | A Blender panel | Optional | Asset side | 3B |

### 3A Build and change a scene safely

**Pivotal** · Studio side · probably several pull requests

**Result:** An agent can create, move, copy and delete objects in an open Studio place with the same protections property changes already have.

**Done when:**

- What is in Studio afterwards is what was asked for, read back from there.
- If someone else changed the object first, nothing is overwritten and the conflict is shown.
- A person can undo a change in Studio in one step.
- A change that fails partway says what landed, and trying again never makes a second copy.

**Needs:** Phase 2. **Risky:** Yes. It can delete someone's work. **Only Rik or Tay:** Nothing extra.

### 3B A Blender prop arrives correctly

**Pivotal** · Asset side · probably several pull requests

**Result:** A prop made in Blender arrives in Roblox with the right size, direction, pivot, collision and materials, and anything lost is listed.

**Done when:**

- Size, direction and pivot match the source, closely enough by a limit set beforehand.
- Collision and materials end up on the right parts.
- Problems in the source model are named, not hidden or quietly simplified.
- Everything that couldn't be carried over is listed.
- The Blender file is never changed.

**Needs:** 2A, 2E. **Risky:** Yes. Everything after this trusts it. **Only Rik or Tay:** Do the import step. Rik judges how the materials look, and approves each upload.

### 3C Re-import without losing work

**Pivotal** · Shared · probably several pull requests

**Result:** Re-importing a changed Blender file updates only what changed and keeps everything done in Studio since.

**Done when:**

- Placement, hand edits and scripts on an imported object survive a re-import.
- Objects changed in Blender match the new version, and no others are touched.
- It still knows which object is which after the place is closed and reopened.
- When it isn't sure of a match, it changes nothing and asks.
- Stopping halfway and running again leaves no duplicates.

**Needs:** 3A, 3B. **Risky:** Yes. A mistake overwrites someone's work. **Only Rik or Tay:** Do the import steps. Rik approves each upload.

### 3D Forge, the first real skill

**Pivotal** · Asset side · probably several pull requests

**Result:** An agent using Forge turns a set of props into a Roblox kit that passes its checks.

**Done when:**

- An agent starts it from a plain request.
- The kit in Roblox has the right size, pivots and materials.
- It catches the common faults in a model, such as missing textures and a wrong pivot.
- It never simplifies a model without someone approving how it looks.
- Every borrowed source is credited and allowed.

**Limits:** Nothing copyleft or proprietary ships (decision 0002).

**Needs:** 2B, 2D, 3B. **Risky:** No. **Only Rik or Tay:** Rik judges the kit, and approves each upload.

### 3E The whole example, working

**Pivotal** · Shared · probably several pull requests

**Result:** From one plain request, an agent turns a Blender prop kit into a working, tested interaction in Roblox.

**Done when:**

- The interaction does what the request asked. The server decides it, and refuses a bad request from a player.
- A real test in Studio proves it, and that test fails when the interaction is broken.
- Changing the Blender source and importing again keeps the placement, and the test still passes.
- Matching pictures from Blender and Roblox show the same thing.
- It works without anything from Phase 4.

**Needs:** 2D, 3C, 3D. **Risky:** Yes. It is the first time every part works together. **Only Rik or Tay:** Do the import steps and try the interaction. Rik judges the pictures, and approves each upload.

### 3G First comparison with plain Studio

**Pivotal** · Shared · probably several pull requests

**Result:** A fair, finished comparison shows whether BetterStudio beats plain Studio on the same task.

**Done when:**

- Both sides get the same model, task, starting point, permissions and budget.
- The task includes making props, so it tests Forge too.
- What counts as better is fixed before the first scored run.
- Every run is reported, including the failed ones.
- Someone else can work out the same result from the saved runs.

**Limits:** It is done when the comparison is fair and finished, whoever wins. If BetterStudio loses, Rik decides what happens before Phase 4 starts.

**Needs:** 3E. **Risky:** Yes. It costs money and tests the whole product idea. **Only Rik or Tay:** Do the import steps. Rik approves the budget, the measure and each upload.

### 3F A Blender panel

**Optional** · Asset side

**Result:** Someone in Blender can export by clicking a button and get the same files as the command.

**Done when:**

- The button and the command give the same result.
- It adds no export rules of its own.
- A failed export says why, inside Blender.

**Needs:** 3B. **Risky:** No. **Only Rik or Tay:** Try it in Blender.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
