# Phase 3 · MVP slice: Forge and the Blender bridge

- **Directives:** Directives 004 and 005 · the MVP slice
- **Unlocks when:** every pivotal item in Phase 2 is Complete
- **Spec sections to read first:** §14.03, §17, §17.1, §27.1 in [the spec](../../BetterStudio_AI_Capability_Platform.md)
- **Subphases:** 11 (9 pivotal)

## Goal

Prove the whole product idea end to end on one real asset before building anything wider.

## Move on when

Blender prop → Roblox → one interaction → a real test → matched captures. Changing the source and re-importing keeps placement and behaviour, and Forge beats plain Studio on the same task.

## Subphases

| ID | Subphase | Priority | Track |
|---|---|---|---|
| 3.1 | Blender exporter manifest | Pivotal | Asset side |
| 3.2 | Transform calibration | Pivotal | Asset side |
| 3.3 | Geometry checks and collision | Pivotal | Asset side |
| 3.4 | Material translation | Pivotal | Asset side |
| 3.5 | Import with readback | Pivotal | Studio side |
| 3.6 | Re-import tracking | Pivotal | Shared |
| 3.7 | Forge built as a skill | Pivotal | Asset side |
| 3.8 | MVP vertical slice | Pivotal | Shared |
| 3.9 | Baseline comparison | Pivotal | Shared |
| 3.10 | Rig and animation export | Non-pivotal | Asset side |
| 3.11 | Blender add-on panel | Optional | Asset side |

### 3.1 Blender exporter manifest

**Pivotal** · Asset side

Objects, meshes, evaluated transforms, materials, textures and hashes from a selected collection.

### 3.2 Transform calibration

**Pivotal** · Asset side

Derive Z-up meters to Y-up studs from fixtures; test negative scale and nested parents so nothing gets converted twice.

### 3.3 Geometry checks and collision

**Pivotal** · Asset side

Degenerate faces, UVs, normals and budgets; render and collision geometry kept separate.

### 3.4 Material translation

**Pivotal** · Asset side

Map channels to SurfaceAppearance, bake procedural nodes, and record what was lost.

### 3.5 Import with readback

**Pivotal** · Studio side

Use the supported importer, then confirm real bounds, hierarchy and asset IDs before placing anything.

### 3.6 Re-import tracking

**Pivotal** · Shared

Update only the changed asset, matched by source identity and hash, keeping placement and manual overrides.

### 3.7 Forge built as a skill

**Pivotal** · Asset side

Build Forge in the package format from the 0.1 starting points, with fixtures and negative cases. Upload-based import stays off unless Rik approves it.

### 3.8 MVP vertical slice

**Pivotal** · Shared

Give a normal PORT directive on a prop kit, implement one interaction, run a real test and capture both sides (§27.1).

### 3.9 Baseline comparison

**Pivotal** · Shared

Run the same task on plain Studio. If the tools don’t cut failures or effort, simplify before expanding.

### 3.10 Rig and animation export

**Non-pivotal** · Asset side

Bone mapping, rest poses and baked constraints; unsupported rigs are blocked instead of forced into a humanoid.

### 3.11 Blender add-on panel

**Optional** · Asset side

A UI for manual export alongside the command-line path.

---

Pivotal: part of the exit gate. Non-pivotal: can be done later. Optional: stretch goal.
Status for every ID lives in the progress sheet, not in this file. Subphase-level specs will be added here when they're needed.
