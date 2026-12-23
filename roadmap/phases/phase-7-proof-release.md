# Phase 7 · Proof and release

- **Directives:** Directive 011
- **Unlocks when:** every pivotal item in Phase 6 is Complete
- **Spec sections:** §13.2, §28, §29 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Stages:** 7 (4 pivotal)

## Goal

Show it installs on someone else’s machine and actually beats plain Studio.

## Move on when

Fresh-machine install works, comparative runs are repeatable, and limitations, benchmark evidence and rollback are published.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| 7A | Install it on a fresh computer | Pivotal | Shared | Phase 6 |
| 7B | The full comparison with plain Studio | Pivotal | Shared | Phase 6 |
| 7C | It recovers when things go wrong | Pivotal | Shared | 7A |
| 7G | Published limits and proof | Pivotal | Shared | 7B, 7C |
| 7D | Blind judging of looks | Non-pivotal | Shared | 7B |
| 7E | Turn failures into tests | Non-pivotal | Shared | 7A |
| 7F | Which part earns its keep | Optional | Shared | 7B |

### 7A Install it on a fresh computer

**Pivotal** · Shared · probably several pull requests

**Result:** Someone new to BetterStudio can get it working on a clean computer from the written steps alone.

**Done when:**

- On Windows and macOS, a newcomer gets to an agent reading a test place. Everything it ships works offline.
- It asks before changing any settings, and removing it puts them back.
- An install or update that stops halfway leaves nothing broken, and an update can be undone.
- A person can tell the installer really came from us.
- The same project behaves the same on both computers.

**Limits:** It never stores a password or key in its files.

**Needs:** Phase 6. **Risky:** Yes. It changes other people's computers. **Only Rik or Tay:** Provide the clean computers and a newcomer. Decide whether to pay for a signing certificate.

### 7B The full comparison with plain Studio

**Pivotal** · Shared · probably several pull requests

**Result:** Anyone can rerun the comparison of plain Studio, written skills only and all of BetterStudio, and get the same picture.

**Done when:**

- All three get the same model, permissions, starting point and budget.
- The tasks cover the kinds in spec §28, and nobody who built the skills has seen them.
- Someone else reruns part of it and gets close enough, by a limit set beforehand.
- Every result is reported, including failures and missed targets.
- Opinions about looks are kept apart from measured results.

**Needs:** Phase 6. **Risky:** Yes. It is the most expensive stage. **Only Rik or Tay:** Do the import steps. Rik approves the budget, once timing is shown to repeat, and each upload, and judges the looks without knowing which is which.

### 7C It recovers when things go wrong

**Pivotal** · Shared · probably several pull requests

**Result:** The installed product gets through failures without losing work or claiming something false.

**Done when:**

- Losing Studio, or being stopped partway, never loses or repeats work.
- After a failure it says what is really in Studio.
- Undoing a skill update leaves the project working.
- On a Studio version it doesn't know, it says so and turns off what it can't trust.

**Needs:** 7A. **Risky:** Yes. A failure here loses someone's work. **Only Rik or Tay:** Nothing extra.

### 7G Published limits and proof

**Pivotal** · Shared · probably several pull requests

**Result:** Everything BetterStudio claims in public is backed by something anyone can open.

**Done when:**

- Every shipped file has a known origin and license.
- The limits, the 7B results with any missed targets, and every preview skill are listed.
- Every claim links to its proof.
- A newcomer can follow the steps to go back to an earlier version.
- Someone outside the project can open all of it.

**Limits:** Nothing is published until Rik approves it.

**Needs:** 7B, 7C. **Risky:** Yes. Publishing can't be fully undone. **Only Rik or Tay:** Rik approves publishing it and the release.

### 7D Blind judging of looks

**Non-pivotal** · Shared

**Result:** People who don't know which side made what say which result looks better.

**Done when:**

- Each result shown is a real one from 7B, and the judges can't tell which side made what.
- The question and the scoring are fixed beforehand.
- All votes are reported.

**Needs:** 7B. **Risky:** No. **Only Rik or Tay:** Find judges who didn't build it.

### 7E Turn failures into tests

**Non-pivotal** · Shared

**Result:** A repeated failure on someone's computer becomes a test that stops it from coming back.

**Done when:**

- Nothing is logged unless the person opts in, and it stays on their computer unless they export it.
- An exported log holds no secrets or personal data.
- A real failure has become a test that fails without the fix and passes with it.

**Needs:** 7A. **Risky:** No. **Only Rik or Tay:** Read an exported log before it is shared.

### 7F Which part earns its keep

**Optional** · Shared

**Result:** Runs with one part switched off show which part of BetterStudio helps most.

**Done when:**

- It follows the same rules as 7B.
- Only one part differs between runs.
- The result is reported even if a part turns out not to help.

**Needs:** 7B. **Risky:** No. **Only Rik or Tay:** Approve the budget.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
