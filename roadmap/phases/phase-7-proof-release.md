# Phase 7 · Proof and release

- **Directives:** Directive 011
- **Unlocks when:** every pivotal item in Phase 6 is Complete
- **Spec sections to read first:** §13.2, §28, §29 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 8 (5 pivotal)

## Goal

Show it installs on someone else’s machine and actually beats plain Studio.

## Move on when

Fresh-machine install works, comparative runs are repeatable, and limitations, benchmark evidence and rollback are published.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 7.1 | Installer and onboarding | Pivotal | Shared |
| 7.2 | Benchmark harness | Pivotal | Shared |
| 7.3 | Held-out task set | Pivotal | Shared |
| 7.4 | Reliability gates | Pivotal | Shared |
| 7.5 | Published limits and provenance | Pivotal | Shared |
| 7.6 | Blind visual review | Non-pivotal | Shared |
| 7.7 | Failure-to-fixture loop | Non-pivotal | Shared |
| 7.8 | Ablation studies | Optional | Shared |

### 7.1 Installer and onboarding

**Pivotal** · Shared

Windows-first, works offline for shipped parts, asks before writing config, and leaves an uninstall manifest.

### 7.2 Benchmark harness

**Pivotal** · Shared

Baseline A (plain Studio), B (written skills only) and C (full stack), with the same model, budgets and starting revision.

### 7.3 Held-out task set

**Pivotal** · Shared

Asset import and re-import, a Three.js port, animation, UI, a physical interaction, a performance repair and a FINISH run.

### 7.4 Reliability gates

**Pivotal** · Shared

Disconnect recovery, interrupted operations, skill rollback and pinned reproducibility.

### 7.5 Published limits and provenance

**Pivotal** · Shared

An honest list of what doesn’t work, and where every shipped file came from.

### 7.6 Blind visual review

**Non-pivotal** · Shared

Reviewers judge results without knowing which condition made them.

### 7.7 Failure-to-fixture loop

**Non-pivotal** · Shared

Opt-in local logs turn recurring failures into regression tests (§29).

### 7.8 Ablation studies

**Optional** · Shared

Knowledge-only and tools-only runs to see which layer earns its keep.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
