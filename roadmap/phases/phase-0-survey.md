# Phase 0 · Survey and setup

- **Directives:** Prep work, no directive
- **Unlocks when:** Always available
- **Spec sections to read first:** §15, §26, §27.1 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 7 (6 pivotal)

## Goal

Find out what’s risky before building on it. The biggest unknown is whether anything outside Studio can reliably drive it.

## Move on when

An outside script can read a test place, change one property and read the change back, and the two of you have agreed on stack and repo layout.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 0.1 | Inventory starting points for Motion, Grade and Forge | Pivotal | Asset side |
| 0.2 | Studio bridge spike | Pivotal | Studio side |
| 0.3 | Build vs. reuse Roblox’s Studio MCP | Pivotal | Studio side |
| 0.4 | Stack decision | Pivotal | Shared |
| 0.5 | Repo layout and conventions | Pivotal | Shared |
| 0.6 | Fixture place and test assets | Pivotal | Shared |
| 0.7 | Baseline capture | Non-pivotal | Shared |

### 0.1 Inventory starting points for Motion, Grade and Forge

**Pivotal** · Asset side

Confirm whether any implementation exists, list the licensed tools and knowledge each skill can be built on, and estimate the effort for each capability in §14.01–14.03 (§15).

### 0.2 Studio bridge spike

**Pivotal** · Studio side

Prove an external process can read the instance tree, edit a property and read it back through a supported route.

### 0.3 Build vs. reuse Roblox’s Studio MCP

**Pivotal** · Studio side

Compare Roblox’s official Studio MCP server with a custom plugin bridge and record the decision.

### 0.4 Stack decision

**Pivotal** · Shared

The spec suggests Rust for the core service. Decide whether a TypeScript or Python first version is faster for two people, keeping the interfaces the same.

### 0.5 Repo layout and conventions

**Pivotal** · Shared

Create the §26 folder skeleton, branch rules, review between the two of you, and a basic CI check.

### 0.6 Fixture place and test assets

**Pivotal** · Shared

A small Roblox test place plus Blender fixtures: a lopsided object with labelled axes, nested parents and a multi-material prop.

### 0.7 Baseline capture

**Non-pivotal** · Shared

Run one real task with plain Studio and Claude Code now, recording time, tokens and defects, as the “before” for benchmarks.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
