# Phase 1 · Core service, agent connection and sync

- **Directives:** Directive 001
- **Unlocks when:** every pivotal item in Phase 0 is Complete
- **Spec sections to read first:** §13.1–13.3, §13.6, §23, §24 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 11 (9 pivotal)

## Goal

The local service every other part plugs into: project identity, the agent connection, and reliable sync with Studio.

## Move on when

Two agent clients each complete a read → edit → test loop on the fixture place, and disconnect and conflict tests pass.

## The Phase 0 spikes

Both are gone (decision 0004 rule 2). Roadmap 1.3 retired the 0.2 spike, `spikes/studio-bridge/`: its fixture checker moved to [`fixtures/roblox/checker/`](../../fixtures/roblox/checker/), CI's `fixtures` job runs the fixture tests, and links to its evidence point at commit `f0281a1`. The Phase 1 cleanup deleted the 0.4 spike, `spikes/stack-0.4/`, and links to its evidence point at commit `be98cdc`.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 1.1 | Request and result schemas | Pivotal | Shared |
| 1.2 | Core service | Pivotal | Studio side |
| 1.3 | Studio adapter and capability probe | Pivotal | Studio side |
| 1.4 | CLI | Pivotal | Shared |
| 1.5 | MCP server | Pivotal | Shared |
| 1.6 | Script sync with readback | Pivotal | Studio side |
| 1.7 | Conflict and reconnect handling | Pivotal | Studio side |
| 1.8 | Evidence store, minimal | Pivotal | Shared |
| 1.9 | Second agent client | Pivotal | Shared |
| 1.10 | Several agents at once | Non-pivotal | Studio side |
| 1.11 | Property-level diffing | Optional | Studio side |

### 1.1 Request and result schemas

**Pivotal** · Shared

One source of truth for the operation envelope: project, session, operation version, expected revision, dry run, idempotency key; results with status, revisions, changes, warnings, evidence IDs and errors (§13.3).

### 1.2 Core service

**Pivotal** · Studio side

Local daemon with project identity, sessions, permissions and paths scoped to the project roots.

### 1.3 Studio adapter and capability probe

**Pivotal** · Studio side

Detect the Studio build and supported operations at runtime. Report unavailable, denied, not connected, stale revision and partial failure separately.

### 1.4 CLI

**Pivotal** · Shared

`doctor`, `connect` and `sync status` with JSON output and stable exit codes. Read-only and changing commands are clearly separate.

### 1.5 MCP server

**Pivotal** · Shared

A few small tool families on the same operations as the CLI, each describing cost, side effects and permissions.

### 1.6 Script sync with readback

**Pivotal** · Studio side

Rojo or Script Sync plus Git, tracking written, synced, integrated and verified as different states (§23).

### 1.7 Conflict and reconnect handling

**Pivotal** · Studio side

Stop a change if the expected revision moved; after a disconnect, read back the real state before continuing.

### 1.8 Evidence store, minimal

**Pivotal** · Shared

Immutable records tied to a revision. Any new change marks older evidence stale.

A `verified` change needs a saved, passing record of that same change, and each change lists its own evidence IDs ([decision 0012](../../docs/decisions/0012-evidence-store.md) rule 6, which amended 0005's R7).

### 1.9 Second agent client

**Pivotal** · Shared

The spec’s exit gate uses two clients: confirm Codex or another agent runs the same loop through the CLI or MCP.

### 1.10 Several agents at once

**Non-pivotal** · Studio side

Serialize conflicting live edits from multiple connected agents while letting reads run in parallel.

### 1.11 Property-level diffing

**Optional** · Studio side

Compare instance properties against a baseline for finer conflict detection than whole-object checks.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
