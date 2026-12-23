# Phase 4 · Verification

- **Directives:** Directive 010 (basic checks already ship with earlier phases)
- **Unlocks when:** every pivotal item in Phase 3 is Complete. If stage 3G shows BetterStudio losing to plain Studio, it also waits for Rik's decision
- **Spec sections:** §24, §24.1 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Stages:** 7 (3 pivotal)

## Goal

Turn “it looks done” into evidence. Every phase before it relies on it.

## Move on when

Deliberately broken fixtures are caught at the stated coverage, failed or missing evidence is never certified, and new changes invalidate old evidence.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| 4A | Play-test a game automatically | Pivotal | Studio side | Phase 3 |
| 4B | Pictures that count as evidence | Pivotal | Studio side | 2A, and 4A to finish |
| 4C | Catch things broken on purpose | Pivotal | Shared | 4A, 4B |
| 4D | Tests with several players | Non-pivotal | Studio side | 4A |
| 4E | Performance you can compare | Non-pivotal | Studio side | 4A |
| 4F | A test helper for inside the game | Non-pivotal | Studio side | 4A |
| 4G | A second opinion on pictures | Optional | Shared | 4B |

### 4A Play-test a game automatically

**Pivotal** · Studio side · probably several pull requests

**Result:** A test an agent wrote plays a game on its own and gives a result you can trust.

**Done when:**

- It waits until the game is ready and plays as a person would.
- A working game passes and a broken one fails. If the answer wavers, the test is reported as unreliable.
- A test that was blocked or never ran can never show as a pass.
- Whatever happens, the playtest is stopped, or the next run refuses to start until it is.
- Results are saved with what they covered, and survive a restart.

**Limits:** Test places only, unless Rik or Tay decide otherwise. It never touches live player data, purchases or publishing.

**Needs:** Phase 3. **Risky:** Yes. A wrong pass misleads everything after it. **Only Rik or Tay:** Decide what may ever run in a real game.

### 4B Pictures that count as evidence

**Pivotal** · Studio side · probably several pull requests

**Result:** Every picture carries a true record of what it shows and when it was taken.

**Done when:**

- The record says which version of the project, camera, time and mode the picture shows.
- The record matches what was really in Studio, and the same camera gives the same view again.
- Objects in view are given as likely, never as certain.
- A blank or failed picture can't support a pass.
- When something in the picture changes, the picture counts as out of date.

**Needs:** 2A, and 4A to finish. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 4C Catch things broken on purpose

**Pivotal** · Shared · probably several pull requests

**Result:** BetterStudio never certifies a project that has a covered fault or is missing current proof.

**Done when:**

- It says up front which kinds of fault it can and can't catch.
- It catches at least 90% of planted faults of those kinds (spec §28).
- Sound projects pass, and false alarms are counted.
- A change to something a test covered makes its result out of date. A change to something else doesn't.
- A failed, missing or unchecked result never counts as proof.

**Needs:** 4A, 4B. **Risky:** Yes. A false pass undermines every later claim. **Only Rik or Tay:** Nothing extra.

### 4D Tests with several players

**Non-pivotal** · Studio side · probably several pull requests

**Result:** A test can run two or more players at once and check that they agree.

**Done when:**

- A supported way to run several players is proven first.
- It confirms when players agree on what happened, and catches it when they don't.
- Repeated or bad requests, and a player leaving partway, are handled.
- The report says what network conditions were used.

**Needs:** 4A. **Risky:** Yes. No supported way is known yet. **Only Rik or Tay:** Decide what to do if it needs a BetterStudio plugin, or can't be done.

### 4E Performance you can compare

**Non-pivotal** · Studio side · probably several pull requests

**Result:** Measuring the same scene twice on the same machine gives numbers you can compare.

**Done when:**

- The report names the machine and settings, and says it measured Studio, not a published game.
- It shows how much repeated measurements vary.
- A slowdown added on purpose shows up clearly above that variation.
- No number is guessed.

**Needs:** 4A. **Risky:** Yes. No way of measuring has been tried yet. **Only Rik or Tay:** Decide what to do if it needs a BetterStudio plugin.

### 4F A test helper for inside the game

**Non-pivotal** · Studio side

**Result:** A game can report its own state during tests, with no trace of that in the released game.

**Done when:**

- A test can read what the game chooses to report, and it matches what is really happening.
- Nothing of it is left in the released game.
- Games that don't use it are tested as before.

**Needs:** 4A. **Risky:** No. **Only Rik or Tay:** Nothing extra.

### 4G A second opinion on pictures

**Optional** · Shared

**Result:** An AI's opinion on whether two pictures match helps a person judge, and never decides alone.

**Done when:**

- The opinion is always labelled as an opinion.
- It can't turn a failed check into a pass.
- We know how often it agrees with Rik.

**Needs:** 4B. **Risky:** No. **Only Rik or Tay:** Rik judges the same pictures, and decides whether the opinions are useful.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
