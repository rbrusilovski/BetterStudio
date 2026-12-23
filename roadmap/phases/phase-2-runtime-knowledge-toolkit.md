# Phase 2 · Skill runtime, knowledge and toolkit

- **Directives:** Directives 002, 003 and the start of 007
- **Unlocks when:** every pivotal item in Phase 1 is Complete
- **Spec sections:** §13.4–13.5, §16, §19, §20 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Stages:** 9 (5 pivotal)

## Goal

The structure skills hang from: how skills are packaged and loaded, the Roblox reference the agent checks, and the runner every tool goes through.

## Move on when

Install a pinned skill, activate it, run one tool, catch a missing dependency and roll back an update; held-out API questions come back correct and cited.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| 2A | Tools that run safely | Pivotal | Shared | Phase 1 |
| 2B | Skills you can install, use and roll back | Pivotal | Shared | Phase 1, and 2A to finish |
| 2C | Which sources we may use | Pivotal | Asset side | Phase 1 |
| 2D | Roblox answers with sources | Pivotal | Asset side | 2C |
| 2E | A safe way to bring a model into Studio | Pivotal | Studio side | Phase 1, and 2A to finish |
| 2F | Catch wrong Roblox code | Non-pivotal | Asset side | 2D |
| 2G | Knowledge updates you can undo | Non-pivotal | Asset side | 2D |
| 2I | A sandbox for Blender | Non-pivotal | Shared | 2A |
| 2H | Search by meaning | Optional | Asset side | 2D |

### 2A Tools that run safely

**Pivotal** · Shared · probably several pull requests

**Result:** An agent can run any of three real tools (inspect a mesh, inspect a rig, capture the scene) and always get a clear result.

**Done when:**

- Every run ends clearly: finished, refused, timed out or cancelled. Nothing is left running.
- What each tool reports matches the real mesh, rig or scene. A blank picture never counts as a capture.
- Bad input and files outside the project are refused, with the reason.
- The command line and MCP give the same answer, never one from before something changed.
- A missing Blender or Studio is reported, never hidden.

**Needs:** Phase 1. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 2B Skills you can install, use and roll back

**Pivotal** · Shared · probably several pull requests

**Result:** A skill works for an agent at exactly the version the project chose, and an update to it can be undone.

**Done when:**

- Any agent finds the right skill from a plain request, and none when none fits.
- It loads no more than spec §13.5 allows.
- A changed, broken or incomplete skill is never used, and the agent is told what's wrong or missing.
- An update or rollback never leaves a mix, or loses the project's own changes.
- An active skill can run a 2A tool, and can't do anything it didn't declare.

**Needs:** Phase 1, and 2A to finish. **Risky:** Yes. Every later skill relies on this format. **Only Rik or Tay:** Accept the package format.

### 2C Which sources we may use

**Pivotal** · Asset side

**Result:** Every outside source BetterStudio wants to learn from has a written yes or no on storing it and shipping it, accepted by Rik or Tay.

**Done when:**

- Each source has its real terms, a link and the date they were read.
- Each yes says what we may store, what we may ship and what credit we owe.
- Anything unclear is a no.

**Limits:** Nothing is taken from a source before its yes.

**Needs:** Phase 1. **Risky:** No. **Only Rik or Tay:** Accept the list, or say no to a source.

### 2D Roblox answers with sources

**Pivotal** · Asset side · probably several pull requests

**Result:** A question about Roblox gets a correct answer with its source, or an honest "don't know".

**Done when:**

- Every answer shows its source and the Roblox version it is for.
- An API that doesn't exist is never presented as real.
- When sources disagree, both are shown.
- It works with no internet.
- It meets the pass mark on questions its builder hasn't seen.

**Limits:** Only sources accepted in 2C.

**Needs:** 2C. **Risky:** No. **Only Rik or Tay:** Set the pass mark and approve the budget before the scored run.

### 2E A safe way to bring a model into Studio

**Pivotal** · Studio side · probably several pull requests

**Result:** A model file gets into a Studio test place by a route Rik has approved, with proof of what really arrived.

**Done when:**

- What arrived is read back from Studio, not assumed from the file.
- A cancelled, wrong or half-finished import is never reported as done.
- Nothing uploads without Rik's yes for that file, each time, and Rik knows of any way an agent could fake it.
- A person who has to step in is told exactly what to do.

**Needs:** Phase 1, and 2A to finish. **Risky:** Yes. Uploads can't be undone. **Only Rik or Tay:** Rik picks the route, early in Phase 2 because Phase 3 depends on it. If every route uploads, Rik decides whether test props may.

### 2F Catch wrong Roblox code

**Non-pivotal** · Asset side

**Result:** BetterStudio points out Roblox API mistakes in a Luau script without running it.

**Done when:**

- Made-up, outdated and misplaced API use is pointed out, with where it is and why.
- Correct scripts aren't flagged.
- Anything that can't be judged without running it is marked unsure, not wrong.

**Needs:** 2D. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 2G Knowledge updates you can undo

**Non-pivotal** · Asset side

**Result:** An update to the Roblox knowledge that makes answers worse never stays in use.

**Done when:**

- A person can see what an update changes before it is used.
- A damaged update, or one that makes answers worse, isn't used.
- Going back restores the earlier answers exactly.
- An answer says when its source is old or unchecked.

**Needs:** 2D. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 2I A sandbox for Blender

**Non-pivotal** · Shared

**Result:** When BetterStudio opens a Blender file, a bad file can't reach anything on the computer beyond what Blender needs to run, or BetterStudio says plainly that this computer isn't protected.

**Done when:**

- In real Blender, code made to misbehave can't use the network, or read, change or delete anything outside its run's own folder. The one exception is reading the program files Blender needs to run.
- The sandbox does this by itself. The code runs with no cleaning in the way and is blocked, and the same harmless attempt succeeds with the sandbox off.
- Ordinary files give the same answers as before.
- Every answer from Blender says whether the sandbox was on. A run without it never passes for one with it.
- Windows or macOS is let off only if a real trial on it shows why this can't work, and Rik or Tay accepts that. BetterStudio then says so plainly on that system.

**Limits:** 2A gives Blender a cleaned copy of the file, and that stays. The sandbox is for what a cleaned copy can't stop, a fault inside Blender itself. It never weakens the computer's own protection.

**Needs:** 2A. **Risky:** Yes. Protection that doesn't hold is worse than none. **Only Rik or Tay:** Run the trials on Rik's Mac and Tay's PC, and accept or refuse letting a system off.

### 2H Search by meaning

**Optional** · Asset side

**Result:** Search by meaning is added only if it clearly beats the plain search on the 2D questions.

**Done when:**

- The two searches are compared fairly, on questions the builder hasn't seen.
- Exact names still come first.
- If it doesn't clearly win, nothing ships and the result is written down.

**Needs:** 2D. **Risky:** No. **Only Rik or Tay:** Nothing extra.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
