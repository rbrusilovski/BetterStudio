# Track F · Native app track

- **Directives:** Separate track · directive 000 · companion design bible
- **Unlocks when:** Always available (separate track; nothing in phases 0–7 depends on it)
- **Spec sections to read first:** §25 in [the spec](../../BetterStudio_AI_Capability_Platform.md). The companion design bible (`BetterStudio_Project_Design_Bible.md`) isn't in this repo; ask Rik or Tay for it.
- **Subphases:** 4 (1 pivotal)

## Goal

The modified Studio app and theming, kept off the critical path so nothing else waits on it.

## How this track runs

Nothing in phases 0–7 depends on this track. Work here starts only after the authorization review.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| F.1 | Authorization and terms review | Pivotal | Shared |
| F.2 | Editor panel as a Studio plugin | Non-pivotal | Studio side |
| F.3 | Themes through supported means | Non-pivotal | Studio side |
| F.4 | Native executable modification | Optional | Studio side |

### F.1 Authorization and terms review

**Pivotal** · Shared

Confirm what modification Roblox permits before any work. No bypassing authentication or integrity checks.

### F.2 Editor panel as a Studio plugin

**Non-pivotal** · Studio side

Connection state, skill browser, port status and evidence viewer built with supported plugin APIs (§25).

### F.3 Themes through supported means

**Non-pivotal** · Studio side

Restyling that works without touching the executable.

### F.4 Native executable modification

**Optional** · Studio side

Only if F.1 allows it, governed by the companion design bible.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
