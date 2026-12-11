# Phase 4 · Verification

- **Directives:** Directive 010 (basic checks already ship with earlier phases)
- **Unlocks when:** every pivotal item in Phase 3 is Complete
- **Spec sections to read first:** §24, §24.1 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 10 (5 pivotal)

## Goal

Turn “it looks done” into evidence. Every phase before it relies on it.

## Move on when

Deliberately broken fixtures are caught at the stated coverage, failed or missing evidence is never certified, and new changes invalidate old evidence.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 4.1 | Scenario runner | Pivotal | Studio side |
| 4.2 | Playtest and input automation | Pivotal | Studio side |
| 4.3 | Observation bundles | Pivotal | Studio side |
| 4.4 | Result states and invalidation | Pivotal | Shared |
| 4.5 | Seeded-defect suite | Pivotal | Shared |
| 4.6 | Multi-client runs | Non-pivotal | Studio side |
| 4.7 | Performance capture | Non-pivotal | Studio side |
| 4.8 | Opt-in dev SDK | Non-pivotal | Studio side |
| 4.9 | Multimodal visual review | Optional | Shared |
| 4.10 | Video capture | Optional | Studio side |

### 4.1 Scenario runner

**Pivotal** · Studio side

Initial state, readiness signals, actions, assertions, timeout, capture policy and cleanup.

### 4.2 Playtest and input automation

**Pivotal** · Studio side

Drive supported Studio playtest and input APIs. The riskiest piece, so probe it in phase 0 too.

### 4.3 Observation bundles

**Pivotal** · Studio side

Screenshots tagged with revision, camera, resolution, mode and visible object candidates.

### 4.4 Result states and invalidation

**Pivotal** · Shared

PASS, FAIL, NOT RUN, BLOCKED and INCONCLUSIVE. A failed capture can never count as a pass.

### 4.5 Seeded-defect suite

**Pivotal** · Shared

Broken fixtures such as a wrong pivot, a missing texture or a stale revision that the checks must catch.

### 4.6 Multi-client runs

**Non-pivotal** · Studio side

Two or more clients for networking, inventory and interaction tests.

### 4.7 Performance capture

**Non-pivotal** · Studio side

Repeatable profiling under declared hardware and scenario.

### 4.8 Opt-in dev SDK

**Non-pivotal** · Studio side

In-game instrumentation for state traces, kept out of production builds.

### 4.9 Multimodal visual review

**Optional** · Shared

Model-assisted image comparison as a second opinion, never the only judge.

### 4.10 Video capture

**Optional** · Studio side

Recorded clips for reviewing motion and feel.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
