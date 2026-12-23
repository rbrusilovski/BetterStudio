# Phase 6 · Directives and Three.js porting

- **Directives:** Directives 009 and 006
- **Unlocks when:** every pivotal item in Phase 5 is Complete
- **Spec sections:** §18, §21, §22 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Stages:** 8 (4 pivotal)

## Goal

Tie everything together with directive workflows, and add the hardest port.

## Move on when

BUILD, AUDIT, FINISH and PORT visibly differ, AUDIT cannot change the project, CONTINUE keeps real state, and a small Three.js game ports with a fidelity ledger.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| 6A | Directives that do what they say | Pivotal | Shared | Phase 5 |
| 6B | Pick up where the last agent stopped | Pivotal | Shared | 6A |
| 6C | Understand a Three.js game | Pivotal | Asset side | Phase 5 |
| 6D | Port a small Three.js game | Pivotal | Shared | 6A, 6C |
| 6E | The other seven workflows | Non-pivotal | Shared | 6A. OPTIMIZE also needs 4E |
| 6F | Watch a Three.js game while it runs | Non-pivotal | Asset side | 6C, and 6D's isolated run |
| 6H | Port a realistic Three.js game | Non-pivotal | Shared | 4E, 6D, 6F |
| 6G | Point out visual differences | Optional | Shared | 6D |

### 6A Directives that do what they say

**Pivotal** · Shared · probably several pull requests

**Result:** The same project gets four clearly different ways of working from a BUILD, an AUDIT, a FINISH and a PORT directive.

**Done when:**

- Each does what spec §21 asks. The four differ in how they plan, when they stop and what they count as proof.
- An audit can't change the project through BetterStudio, and any other change is noticed.
- The developer's limits stay word for word, and guesses are listed as guesses.
- Nothing counts as completed while a check has failed or is missing.
- FINISH does the work instead of stopping at a report.

**Limits:** A step that destroys something or reaches outside the project waits for a person. After repeated failures it stops and says so.

**Needs:** Phase 5. **Risky:** Yes. It decides what agents may do. **Only Rik or Tay:** Rik tries it with real directives.

### 6B Pick up where the last agent stopped

**Pivotal** · Shared · probably several pull requests

**Result:** A new agent can continue someone else's directive from what is really in the project, not from what a summary claims.

**Done when:**

- Edits made since the last agent are found, or listed as unknown, before anything changes.
- A false claim in the handoff is caught.
- Finished work isn't repeated, and the end result is what the directive asked for.
- A renamed or moved script is recognized, or reported as unsure. A lookalike is never taken for it.

**Needs:** 6A. **Risky:** Yes. Trusting a wrong summary loses work. **Only Rik or Tay:** Nothing extra.

### 6C Understand a Three.js game

**Pivotal** · Asset side · probably several pull requests

**Result:** BetterStudio lists everything in a Three.js project and says how each part can move to Roblox.

**Done when:**

- Nothing that is really in the project is missed. What can't be known without running it is marked uncertain.
- It never runs or changes the project.
- Every part gets an honest label, from direct to unsupported (spec §17).
- The parts 6D needs convert correctly, and what each conversion loses is stated.

**Needs:** Phase 5. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 6D Port a small Three.js game

**Pivotal** · Shared · probably several pull requests

**Result:** A small Three.js game is playable in Roblox, with every difference from the source listed.

**Done when:**

- The core loop plays the same in both, tested the same way, within limits agreed beforehand.
- A ledger covers every part of the game: how it moved, the proof, and what differs.
- The server decides anything that matters to play.
- It runs smoothly enough, by a target set beforehand.
- It is compared with the same port done without BetterStudio.

**Limits:** The source game runs isolated from the rest of the computer. The port is never called an exact copy.

**Needs:** 6A, 6C. **Risky:** Yes. It is the hardest port so far. **Only Rik or Tay:** Rik approves the budget, running the source game, and each upload. Rik plays it, and accepts or rejects each difference.

### 6E The other seven workflows

**Non-pivotal** · Shared

**Result:** POLISH, OPTIMIZE, REPAIR, EXPAND, REPLICATE, VERIFY and INTEGRATE each work the way the spec describes.

**Done when:**

- Each does what spec §21 asks, and stops where it says.
- VERIFY never quietly fixes what it finds.
- REPAIR and EXPAND leave everything else working.
- INTEGRATE stops at a conflict instead of choosing a side.

**Limits:** Each workflow gets its own stage prompt and pull request, and ships without waiting for the others.

**Needs:** 6A. OPTIMIZE also needs 4E. **Risky:** No. **Only Rik or Tay:** Rik judges POLISH and REPLICATE.

### 6F Watch a Three.js game while it runs

**Non-pivotal** · Asset side · probably several pull requests

**Result:** BetterStudio can run a Three.js project you trust, in isolation, and record the objects its code creates.

**Done when:**

- It finds objects the 6C scan could only mark as uncertain.
- The project can't reach the rest of the computer, or the network beyond what was allowed.
- What it records matches what is really in the running game, and anything it couldn't look inside is listed.

**Limits:** It never runs a project nobody has approved.

**Needs:** 6C, and 6D's isolated run. **Risky:** Yes. It runs someone else's code. **Only Rik or Tay:** Approve each project it runs.

### 6H Port a realistic Three.js game

**Non-pivotal** · Shared · probably several pull requests

**Result:** An existing Three.js game of realistic size is playable in Roblox, with every difference from the source listed.

**Done when:**

- The core loop plays the same in both.
- A ledger shows every part in scope as ported and tested, or as an accepted difference.
- It runs smoothly enough, by a target set beforehand.
- It is compared with the same port done without BetterStudio.
- Port's Three.js half becomes stable if it also passes what 5E asks. If not, it stays a preview.

**Limits:** The game's license must allow it, and it runs isolated from the rest of the computer.

**Needs:** 4E, 6D, 6F. **Risky:** Yes. It is large, and runs someone else's code. **Only Rik or Tay:** Rik picks the game, agrees the scope, approves the budget, running it, and each upload, and accepts or rejects each difference.

### 6G Point out visual differences

**Optional** · Shared

**Result:** Places where the source and the port look different are marked for a person to look at.

**Done when:**

- Real differences are marked, and matching pictures aren't.
- The marks never decide whether a port passes.
- Rik finds them useful.

**Needs:** 6D. **Risky:** No. **Only Rik or Tay:** Rik judges the marks.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
