# Stages: the boss's board

**Settings:** auto merge off (each merge into `main` needs Rik's or Tay's yes). Hands-off mode off.
**Boss prompt:** [`boss-prompt.md`](boss-prompt.md). Each stage's prompt goes in `docs/build/stages/<id>-<slug>/prompt.md` with its first pull request. The repo is public, so nothing private goes in them.
**Spec:** [`spec/build-spec.md`](spec/build-spec.md)
**Plan:** [`roadmap/ROADMAP.md`](../../roadmap/ROADMAP.md) and [`roadmap/phases/`](../../roadmap/phases/). Rik has approved it. Every stage's result, "Done when", limits and needs are there and aren't repeated here.
**Status:** the [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit) says what is done. If this board and the sheet differ, the sheet is right.

This is a plan, not a contract. The roadmap's first paragraph says what the boss may change alone and what needs Rik first.

**How this board stays true:** nobody pushes to `main`, so the boss's changes to it go in with a stage's first or last pull request. In between, the boss's running notes are in the project's files.

**Finished means:** every pivotal stage of Phases 3 to 7 has passed, and each phase's "Move on when" line works from start to finish on `main`.

## Where we are

Phases 0, 1 and 2 are built. 2H (search by meaning) was tried and not shipped. Before Phase 3 starts, Tay runs Phase 2's Windows live checks in one sitting, and what they find gets fixed. Until then those checks are NOT RUN.

## Order

Phases run in order. [How a phase unlocks](../../roadmap/ROADMAP.md#how-a-phase-unlocks) has the rule.

**[Phase 3](../../roadmap/phases/phase-3-mvp-slice.md), next.** 3A and 3B side by side, then 3C and 3D side by side, then 3E, then 3G. 3F is optional and fits anywhere after 3B.

| Stage | Result | Needs | Risky |
| --- | --- | --- | --- |
| 3A | An agent can create, move, copy and delete objects in an open place, safely | Phase 2 | Yes |
| 3B | A Blender prop arrives with the right size, direction, pivot, collision and materials | 2A, 2E | Yes |
| 3C | Re-importing updates only what changed and keeps work done in Studio | 3A, 3B | Yes |
| 3D | An agent using Forge turns props into a kit that passes its checks | 2B, 2D, 3B | No |
| 3E | One plain request becomes a working, tested interaction | 2D, 3C, 3D | Yes |
| 3G | A fair, finished comparison with plain Studio | 3E | Yes |
| 3F | A Blender panel gives the same files as the command (optional) | 3B | No |

**Later phases**, each unlocked by the one before:

| Phase | Pivotal stages, in order | Waits for Rik |
| --- | --- | --- |
| [Phase 4](../../roadmap/phases/phase-4-verification.md) | 4A and 4B side by side (4B can't finish before 4A), then 4C | To start, if 3G shows BetterStudio losing |
| [Phase 5](../../roadmap/phases/phase-5-skill-library.md) | 5A, 5B, 5D and 5M side by side, 5C after 5B, then 5E | The real project and the budget for 5E |
| [Phase 6](../../roadmap/phases/phase-6-directives-threejs.md) | 6A and 6C side by side, 6B after 6A, 6D after both 6A and 6C | The budget, and running someone else's game |
| [Phase 7](../../roadmap/phases/phase-7-proof-release.md) | 7A and 7B side by side, 7C after 7A, then 7G | Clean computers and a newcomer for 7A, paying for a signing certificate, the budget, and publishing anything |
| [Track F](../../roadmap/phases/track-f-native-app.md) | FA at any time. Nothing else in the track starts before FA is accepted | The phase file says |

What only Rik or Tay can do is on each stage's own entry. Every upload to Roblox needs Rik's yes, each time, for a named file.

## Notes for the stage prompts

Ideas and traps, not requirements.

**3A and 3B, if side by side**

- Both add to the tool list that an agent loads when it connects, which has a target of 5,000 tokens and is close to it ([decision 0019](../decisions/0019-skill-package-and-lock.md)). Settle first how much each may add.

**3A**

- A `StringValue` takes fewer than 200,000 characters (seen on Rik's Mac, 2026-12-24; no decision records it yet).

**3B**

- In the one real import so far, the file's plain colors didn't arrive: white and light grey both came in as the same darker grey. A local build ([decision 0018](../decisions/0018-local-model-build.md)) does show them, so the two routes can look different.
- Not tried yet: an imported picture in a playtest, whether a second import of the same file gets the same asset IDs, and pictures kept outside the `.glb`.
- A Blender tool that needs a temporary folder has to use the run's own folder. On Windows, Blender can read the temporary folder that Windows gives it, but can't write there ([`toolkit/README.md`](../../toolkit/README.md)).

**3C**

- A locally built mesh loses its shape and textures when the place is saved and reopened ([decision 0018](../decisions/0018-local-model-build.md)), so 3C has to refill them.

**3E**

- It can't use anything from Phase 4. `studio.run_tests` runs the fixture place's own server tests in a playtest, and only in a `fixture-run-*` copy ([decision 0013](../decisions/0013-second-agent-client.md)). What's missing is a request sent from the player's side.

**3G and 7B**

- Plain Claude Code passed all 15 checks of the 0.7 task, with one fault beside them ([baseline](../../benchmarks/baseline/README.md)), so these need harder tasks. Keep those tasks out of this repo until they have been run.

## Open questions

None changes which stages exist. Still open:

- [Decision 0015](../decisions/0015-stages-and-lighter-rules.md) is still marked proposed, though we work by it.
- [Decision 0020](../decisions/0020-blender-sandbox.md), rule 6: a third value for the sandbox label waits for Rik.

## Effort and model log

One line for each builder or reviewer whose model or effort taught us something.

## Progress

One or two lines for each closed stage from Phase 3 on: what was built, what was decided, what is still open, and the pull requests.
