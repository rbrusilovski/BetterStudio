# Phase 2 · Skill runtime, knowledge and toolkit

- **Directives:** Directives 002, 003 and the start of 007
- **Unlocks when:** every pivotal item in Phase 1 is Complete
- **Spec sections to read first:** §13.4–13.5, §16, §19, §20 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 14 (11 pivotal)

## Goal

The structure skills hang from: how skills are packaged and loaded, the Roblox reference the agent checks, and the runner every tool goes through.

## Move on when

Install a pinned skill, activate it, run one tool, catch a missing dependency and roll back an update; held-out API questions come back correct and cited.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 2.1 | Skill package format | Pivotal | Shared |
| 2.2 | Catalog and discovery | Pivotal | Shared |
| 2.3 | Activation and context budget | Pivotal | Shared |
| 2.4 | Lockfile, checksums, rollback | Pivotal | Shared |
| 2.5 | Dependency resolution | Pivotal | Shared |
| 2.6 | Source licensing check | Pivotal | Asset side |
| 2.7 | API metadata and exact lookup | Pivotal | Asset side |
| 2.8 | Docs ingestion and full-text search | Pivotal | Asset side |
| 2.9 | Held-out question suite | Pivotal | Asset side |
| 2.10 | Static Luau API checker | Non-pivotal | Asset side |
| 2.11 | Knowledge updates with rollback | Non-pivotal | Asset side |
| 2.12 | Embedding search | Optional | Asset side |
| 2.13 | Tool runner | Pivotal | Shared |
| 2.14 | First four tools | Pivotal | Shared |

### 2.1 Skill package format

**Pivotal** · Shared

`manifest.toml`, tool manifest, compatibility and license files, and the rules for a short `SKILL.md` entrypoint (§13.4).

### 2.2 Catalog and discovery

**Pivotal** · Shared

`skills list` and `skills inspect`, a generated index, and an AGENTS.md fallback for agents without skill support.

### 2.3 Activation and context budget

**Pivotal** · Shared

Load the entrypoint first and fetch knowledge and examples only when needed, within the §13.5 budgets.

### 2.4 Lockfile, checksums, rollback

**Pivotal** · Shared

Pin skill versions per project so an update can’t change a directive mid-run.

### 2.5 Dependency resolution

**Pivotal** · Shared

Handle required, optional and conflicting capabilities, and explain what’s missing.

### 2.6 Source licensing check

**Pivotal** · Asset side

Confirm the terms for Roblox docs and API metadata before importing; store short original summaries plus links.

### 2.7 API metadata and exact lookup

**Pivotal** · Asset side

Every class and member with signature, security level and deprecation. Exact symbol matches outrank everything else.

### 2.8 Docs ingestion and full-text search

**Pivotal** · Asset side

Provenance-tagged records in SQLite FTS that keep client vs. server, edit vs. runtime and plugin vs. game distinctions.

### 2.9 Held-out question suite

**Pivotal** · Asset side

Exact lookups, known hallucinations, fake but plausible APIs, and questions where “don’t know” is right.

### 2.10 Static Luau API checker

**Non-pivotal** · Asset side

Flag members that don’t exist, deprecated calls and wrong execution context; mark dynamic cases as unsure.

### 2.11 Knowledge updates with rollback

**Non-pivotal** · Asset side

Staged, checksummed snapshot updates tested before they’re promoted.

### 2.12 Embedding search

**Optional** · Asset side

Add only if held-out tests show it beats full-text search.

### 2.13 Tool runner

**Pivotal** · Shared

Schema validation, timeouts, cancellation, progress, artifact IDs and caching keyed by input hash (§20).

### 2.14 First four tools

**Pivotal** · Shared

`mesh.inspect`, `rig.inspect`, `asset.import` with readback, and one capture tool.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
