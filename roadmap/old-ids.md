# Old roadmap numbers

Phases 2 to 7 and Track F used numbers like `2.3` until the re-plan. This table says which stage holds each old number now. Phases 0 and 1 keep theirs.

Code, accepted decisions and merged pull requests still use the old numbers. Nothing was dropped.

| Old number | What it was | Stage now |
|---|---|---|
| `2.1` | Skill package format | `2B` Skills you can install, use and roll back |
| `2.2` | Catalog and discovery | `2B` Skills you can install, use and roll back |
| `2.3` | Activation and context budget | `2B` Skills you can install, use and roll back |
| `2.4` | Lockfile, checksums, rollback | `2B` Skills you can install, use and roll back |
| `2.5` | Dependency resolution | `2B` Skills you can install, use and roll back |
| `2.6` | Source licensing check | `2C` Which sources we may use |
| `2.7` | API metadata and exact lookup | `2D` Roblox answers with sources |
| `2.8` | Docs ingestion and full-text search | `2D` Roblox answers with sources |
| `2.9` | Held-out question suite | `2D` Roblox answers with sources |
| `2.10` | Static Luau API checker | `2F` Catch wrong Roblox code |
| `2.11` | Knowledge updates with rollback | `2G` Knowledge updates you can undo |
| `2.12` | Embedding search | `2H` Search by meaning |
| `2.13` | Tool runner | `2A` Tools that run safely |
| `2.14` | First four tools | `2A` Tools that run safely; `2E` A safe way to bring a model into Studio (`asset.import`) |
| `3.1` | Blender exporter manifest | `3B` A Blender prop arrives correctly |
| `3.2` | Transform calibration | `3B` A Blender prop arrives correctly |
| `3.3` | Geometry checks and collision | `3B` A Blender prop arrives correctly |
| `3.4` | Material translation | `3B` A Blender prop arrives correctly |
| `3.5` | Import with readback | `2E` A safe way to bring a model into Studio (the import itself); `3B` A Blender prop arrives correctly |
| `3.6` | Re-import tracking | `3C` Re-import without losing work |
| `3.7` | Forge built as a skill | `3D` Forge, the first real skill |
| `3.8` | MVP vertical slice | `3E` The whole example, working |
| `3.9` | Baseline comparison | `3G` First comparison with plain Studio |
| `3.10` | Rig and animation export | `5B` Rigs and animation from Blender. Was Non-pivotal, now Pivotal |
| `3.11` | Blender add-on panel | `3F` A Blender panel |
| `4.1` | Scenario runner | `4A` Play-test a game automatically |
| `4.2` | Playtest and input automation | `4A` Play-test a game automatically |
| `4.3` | Observation bundles | `4B` Pictures that count as evidence |
| `4.4` | Result states and invalidation | `4A` Play-test a game automatically (result states); `4C` Catch things broken on purpose (invalidation) |
| `4.5` | Seeded-defect suite | `4C` Catch things broken on purpose |
| `4.6` | Multi-client runs | `4D` Tests with several players |
| `4.7` | Performance capture | `4E` Performance you can compare |
| `4.8` | Opt-in dev SDK | `4F` A test helper for inside the game |
| `4.9` | Multimodal visual review | `4G` A second opinion on pictures |
| `4.10` | Video capture | `5C` Motion, the animation skill. Was Optional, now Pivotal |
| `5.1` | Motion and Grade | `5A` Grade, the lighting skill (Grade); `5C` Motion, the animation skill (Motion) |
| `5.2` | Port, Test and Debug | `5D` Port, for Blender (Port); `5M` Test with Debug (Test and Debug) |
| `5.3` | Stable gate for the six | `5E` The six core skills are stable |
| `5.4` | Toolkit expansion | `5F` Asset and environment skills (spatial, terrain, material tools); `5G` Gameplay and simulation skills (physics tools); `5H` Interface and presentation skills (UI tools) |
| `5.5` | Asset and environment pack | `5F` Asset and environment skills |
| `5.6` | Gameplay and simulation pack | `5G` Gameplay and simulation skills |
| `5.7` | Interface and presentation pack | `5H` Interface and presentation skills |
| `5.8` | Systems and production pack | `5I` Systems and production skills (all but Monetization); `5J` The Monetization skill (Monetization) |
| `5.9` | Reliability pack | `5K` Reliability skills |
| `5.10` | Third-party skills | `5L` Skills from other people |
| `6.1` | Directive parser and brief | `6A` Directives that do what they say |
| `6.2` | Directive records and states | `6A` Directives that do what they say |
| `6.3` | BUILD, AUDIT, FINISH, PORT | `6A` Directives that do what they say |
| `6.4` | CONTINUE and handoff | `6B` Pick up where the last agent stopped |
| `6.5` | Remaining seven workflows | `6E` The other seven workflows |
| `6.6` | Three.js source scanner | `6C` Understand a Three.js game |
| `6.7` | Converter registry | `6C` Understand a Three.js game |
| `6.8` | Small game port | `6D` Port a small Three.js game |
| `6.9` | Runtime capture adapter | `6F` Watch a Three.js game while it runs |
| `6.10` | Automated visual diff | `6G` Point out visual differences |
| `7.1` | Installer and onboarding | `7A` Install it on a fresh computer |
| `7.2` | Benchmark harness | `7B` The full comparison with plain Studio |
| `7.3` | Held-out task set | `7B` The full comparison with plain Studio |
| `7.4` | Reliability gates | `7C` It recovers when things go wrong |
| `7.5` | Published limits and provenance | `7G` Published limits and proof |
| `7.6` | Blind visual review | `7D` Blind judging of looks |
| `7.7` | Failure-to-fixture loop | `7E` Turn failures into tests |
| `7.8` | Ablation studies | `7F` Which part earns its keep |
| `F.1` | Authorization and terms review | `FA` What Roblox allows |
| `F.2` | Editor panel as a Studio plugin | `FB` A BetterStudio panel in Studio |
| `F.3` | Themes through supported means | `FC` Themes the supported way |
| `F.4` | Native executable modification | `FD` Changing the Studio program |

New, with no old number: `3A` Build and change a scene safely, `6H` Port a realistic Three.js game. `6B` and `3C` also take on recognizing renamed scripts and reopened objects, which decision 0012 left without a number.
