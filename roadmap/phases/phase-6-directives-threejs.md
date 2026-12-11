# Phase 6 · Directives and Three.js porting

- **Directives:** Directives 009 and 006
- **Unlocks when:** every pivotal item in Phase 5 is Complete
- **Spec sections to read first:** §18, §21, §22 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 10 (7 pivotal)

## Goal

Tie everything together with directive workflows, and add the hardest port.

## Move on when

BUILD, AUDIT, FINISH and PORT visibly differ, AUDIT cannot change the project, CONTINUE keeps real state, and a small Three.js game ports with a fidelity ledger.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 6.1 | Directive parser and brief | Pivotal | Shared |
| 6.2 | Directive records and states | Pivotal | Shared |
| 6.3 | BUILD, AUDIT, FINISH, PORT | Pivotal | Shared |
| 6.4 | CONTINUE and handoff | Pivotal | Shared |
| 6.5 | Remaining seven workflows | Non-pivotal | Shared |
| 6.6 | Three.js source scanner | Pivotal | Asset side |
| 6.7 | Converter registry | Pivotal | Asset side |
| 6.8 | Small game port | Pivotal | Shared |
| 6.9 | Runtime capture adapter | Non-pivotal | Asset side |
| 6.10 | Automated visual diff | Optional | Shared |

### 6.1 Directive parser and brief

**Pivotal** · Shared

Read existing Markdown directives, keep user constraints intact, and propose a capability and skills.

### 6.2 Directive records and states

**Pivotal** · Shared

Proposed, active, blocked, awaiting approval, verification failed, verified, completed.

### 6.3 BUILD, AUDIT, FINISH, PORT

**Pivotal** · Shared

The four workflows the exit gate checks. AUDIT is read-only.

### 6.4 CONTINUE and handoff

**Pivotal** · Shared

Resume from evidence and the real revision, never from a summary alone.

### 6.5 Remaining seven workflows

**Non-pivotal** · Shared

POLISH, OPTIMIZE, REPAIR, EXPAND, REPLICATE, VERIFY, INTEGRATE.

### 6.6 Three.js source scanner

**Pivotal** · Asset side

Parse imports, scene setup, loaders, input, physics, UI and audio into a feature map.

### 6.7 Converter registry

**Pivotal** · Asset side

Converters keyed by source type and target capability, each declaring how it loses fidelity.

### 6.8 Small game port

**Pivotal** · Shared

Port a small game with dynamic objects, a controller, UI, audio and one unsupported effect, keeping the core loop.

### 6.9 Runtime capture adapter

**Non-pivotal** · Asset side

Instrument a trusted project in isolation to catch objects created in code.

### 6.10 Automated visual diff

**Optional** · Shared

Metrics that flag source/target differences for a human to review.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
