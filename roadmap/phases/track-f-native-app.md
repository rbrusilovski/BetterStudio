# Track F · Native app track

- **Directives:** Separate track · directive 000 · companion design bible
- **Unlocks when:** Always available (separate track; nothing in phases 0–7 depends on it)
- **Spec sections:** §25 in [the spec](../../BetterStudio_AI_Capability_Platform.md). The companion design bible the spec names (`BetterStudio_Project_Design_Bible.md`) hasn't been written yet.
- **Stages:** 4 (1 pivotal)

## Goal

The modified Studio app and theming, kept off the critical path so nothing else waits on it.

## How this track runs

Nothing in phases 0–7 depends on this track. Work here starts only after the authorization review.

## Stages

| ID | Stage | Priority | Track | Needs |
|---|---|---|---|---|
| FA | What Roblox allows | Pivotal | Shared | Nothing |
| FB | A BetterStudio panel in Studio | Non-pivotal | Studio side | FA and Phase 5 |
| FC | Themes the supported way | Non-pivotal | Studio side | FA |
| FD | Changing the Studio program | Optional | Studio side | FA, and the companion design bible, which isn't written yet |

### FA What Roblox allows

**Pivotal** · Shared

**Result:** There is a written answer, accepted by Rik and Tay, to what Roblox lets us change.

**Done when:**

- Plugins, themes and changing the program each have a yes, a no or an unclear.
- Each answer quotes the exact terms, with a link and a date, so anyone can check it.
- Unclear counts as no.

**Limits:** Getting around sign-in, integrity checks or other protections is ruled out, whatever the terms say. Nothing else in this track starts before both accept it.

**Needs:** Nothing. **Risky:** No, but a wrong reading could cost someone their Roblox account. **Only Rik or Tay:** Rik and Tay decide, and ask Roblox or a lawyer if it is unclear.

### FB A BetterStudio panel in Studio

**Non-pivotal** · Studio side

**Result:** A small panel inside Studio shows what BetterStudio is doing, truthfully.

**Done when:**

- What it shows is always true, also when BetterStudio stops.
- A person can see why a test failed and where an imported object came from.
- Studio works normally without it.

**Limits:** Supported plugin features only.

**Needs:** FA and Phase 5. **Risky:** No. **Only Rik or Tay:** Approve installing the plugin.

### FC Themes the supported way

**Non-pivotal** · Studio side

**Result:** Studio can be restyled without touching its program files.

**Done when:**

- The theme shows as designed, and Studio's program files are unchanged.
- One step puts the normal look back.
- Studio stays easy to read.

**Limits:** Only what FA allows.

**Needs:** FA. **Risky:** No. **Only Rik or Tay:** Rik judges the look.

### FD Changing the Studio program

**Optional** · Studio side · probably several pull requests

**Result:** A modified Studio follows the companion design bible, within what FA allows.

**Done when:**

- Studio still does everything it did before.
- Studio's sign-in, integrity checks and other protections are untouched.
- The original Studio can always be put back.
- It follows the design bible.

**Limits:** It starts only if FA clearly says yes.

**Needs:** FA, and the companion design bible, which isn't written yet. **Risky:** Yes. It is the riskiest work in the project. **Only Rik or Tay:** Approve starting at all.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status lives in the progress sheet, not in this file. Each stage's prompt is written just before it starts, and that is where its exact checks and pull requests are decided. Rules for every stage are in [`AGENTS.md`](../../AGENTS.md). Old subphase numbers are matched in [`old-ids.md`](../old-ids.md).
