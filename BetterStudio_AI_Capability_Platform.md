# BetterStudio — AI Capability Platform for Roblox Development

**Revision 2 — expanded engineering specification**

**Scope:** This is the separate AI capability product specification. The companion `BetterStudio_Project_Design_Bible.md` remains the authority for native executable feasibility, theming and native application recovery. Do not merge the documents or duplicate the native research program here. This revision retains the original product direction and adds the implementation contracts in Parts II–IX. All proposed interfaces, targets and skill capabilities below are requirements, not claims of implementation.

## Product direction

BetterStudio should ship with everything an existing AI development agent needs to become exceptionally good at Roblox development. It is a Roblox-specific capability upgrade for frontier AI models, packaged alongside a modified Studio application.

The agent should not need to adopt a proprietary authoring architecture, maintain a Game IR, or switch to a new chat application. It should connect to BetterStudio and immediately gain specialized Roblox knowledge, production skills, powerful tools, porting capabilities, and established development methodologies.

This document supersedes earlier proposals that made agent orchestration, project dashboards, or semantic game representations the flagship product. Those systems may support the product where useful, but they are not the primary objective.

## 1. The five pillars

| Pillar | Purpose |
|---|---|
| Skills | Premade, production-tested agent skills covering major Roblox development disciplines. |
| Porting | Dedicated pipelines for translating Blender assets, Three.js games, and external prototypes into Roblox. |
| Advanced development | Specialist tools that enable agents to build things they struggle to create with ordinary Studio. |
| Roblox intelligence | Deep, version-aware engine knowledge, API understanding, production conventions, and known limitations. |
| Agent experience | Better inspection, synchronization, directive execution, debugging, and verification. |

These are the product categories. Everything else is supporting infrastructure.

## 2. BetterStudio Skills — the flagship feature

BetterStudio should ship with a comprehensive library of premade Roblox development skills. These must contain specialist knowledge, executable tools, examples, references, production workflows, and verification methods—not generic Markdown instructions that merely tell agents to write clean code or create high-quality assets.

Motion, Grade, and Forge are the first skills built for this library. No earlier implementation exists (roadmap 0.1, decision 0002); they are built new on the shared toolkit, Studio's built-in MCP tools and permissively licensed knowledge and libraries.

### Initial 30 skills

| Skill | Capability |
|---|---|
| 01. Motion | Professional character animation production |
| 02. Grade | Lighting, atmosphere, and visual treatments |
| 03. Forge | High-quality 3D asset production |
| 04. Avatar | Character clothing, accessories, and rig integration |
| 05. Terrain | Large-scale terrain and natural environments |
| 06. Architecture | Modular buildings, interiors, and environments |
| 07. Foliage | Vegetation production and procedural placement |
| 08. Materials | PBR materials, textures, and surface treatment |
| 09. Interface | High-fidelity game UI and HUD implementation |
| 10. Effects | Particles, trails, beams, and visual effects |
| 11. Audio | Spatial audio, ambience, and gameplay feedback |
| 12. Camera | Advanced gameplay cameras and cinematic systems |
| 13. Locomotion | Custom character movement controllers |
| 14. Physics | Constraints, assemblies, and physical interactions |
| 15. Vehicles | Vehicle physics, suspension, and control systems |
| 16. Interaction | Responsive, animated interactive objects |
| 17. NPCs | Character AI, navigation, and behavior systems |
| 18. Networking | Multiplayer architecture and replication |
| 19. Streaming | Large-world loading and memory management |
| 20. Optimization | Profiling and performance engineering |
| 21. Persistence | Reliable save systems and player data |
| 22. Inventory | Equipment, items, and inventory systems |
| 23. Economy | In-game progression and currency architecture |
| 24. Monetization | Integrated Roblox purchase and entitlement systems |
| 25. Input | Cross-platform input and device support |
| 26. Port | External game and prototype translation |
| 27. Debug | Systematic runtime problem diagnosis |
| 28. Test | Automated gameplay and integration testing |
| 29. Polish | Animation, interaction, and presentation refinement |
| 30. Finish | Reconcile a game against its original development specification |

An agent should combine skills according to the directive it is executing. Building a ski resort, for example, might activate Terrain, Architecture, Locomotion, Physics, Motion, Grade, Audio, and Streaming. The agent receives specialized capabilities instead of relying exclusively on its pretrained Roblox knowledge.

## 3. What makes a BetterStudio skill different?

A complete skill contains considerably more than a `SKILL.md`.

```text
skills/motion/
├── SKILL.md
├── manifest.toml
├── knowledge/
│   ├── roblox-animation.md
│   ├── rig-architecture.md
│   ├── animation-blending.md
│   └── common-failures.md
├── tools/
├── workflows/
├── templates/
├── reference-assets/
├── examples/
├── evaluators/
├── benchmarks/
└── compatibility/
```

| Component | What it gives the agent |
|---|---|
| Knowledge | Expert understanding of the subject |
| Tools | Executable production capabilities |
| Workflows | Proven sequences of operations |
| Templates | High-quality implementation foundations |
| References | Examples of acceptable production quality |
| Evaluators | Ways to identify implementation deficiencies |
| Benchmarks | Tests establishing whether the skill works |
| Compatibility | Supported engine versions and limitations |

Motion should not simply tell an agent how to create a walk cycle. It should provide rig inspection, animation construction utilities, keyframe manipulation, pose comparison, foot-contact analysis, transition testing, and actual animation previews.

**The skill upgrades what the model can accomplish, not merely what instructions it receives.**

## 4. BetterStudio Port — a dedicated porting engine

Porting should be a major standalone capability. BetterStudio should reduce the repeated engineering required to bring Three.js prototypes and Blender assets into Roblox.

```mermaid
flowchart TD
    B[Blender] --> P[BetterStudio Port]
    T[Three.js] --> P
    E[External assets] --> P
    P --> A[Source analysis and asset extraction]
    A --> C[Coordinate, material and animation conversion]
    C --> D[Behavior analysis and compatibility mapping]
    D --> R[Roblox integration]
    R --> V[Fidelity verification and correction]
```

### Blender-to-Roblox

Build a dedicated Blender extension and corresponding Studio integration supporting:

- Mesh extraction and import.
- Origin, pivot, scale, and orientation conversion.
- Material and texture mapping.
- Collision mesh preparation.
- Rig and bone mapping.
- Animation baking.
- Hierarchy preservation.
- Asset naming and organization.
- Geometry optimization.
- Selective reimport when source assets change.

The agent should be able to produce an asset in Blender, request its integration into Roblox, inspect the result, and correct import deficiencies without manually rebuilding the pipeline.

### Three.js-to-Roblox

This must go substantially beyond asset importing.

| Three.js implementation | BetterStudio translation target |
|---|---|
| Scene graph | Roblox instance hierarchy |
| Geometry | MeshParts and supported geometry |
| Transform hierarchy | CFrame and model transforms |
| Materials | SurfaceAppearance and supported materials |
| Lighting | Roblox lighting and atmosphere |
| Skeletal animation | Roblox animation data |
| Raycasting | Roblox spatial queries |
| Physics | Roblox physics and custom controllers |
| JavaScript gameplay | Luau implementation |
| HTML/CSS interfaces | Roblox GUI hierarchy |
| WebGL shaders | Supported visual approximations |
| Camera controllers | Roblox camera systems |
| Audio systems | Roblox audio architecture |

Not everything can be converted automatically or faithfully. BetterStudio must distinguish direct conversion, assisted translation, and unsupported features.

### The porting harness

When an agent receives a Three.js game, BetterStudio should prepare a porting package containing:

- Source project analysis.
- Scene and asset inventory.
- Gameplay system breakdown.
- Platform compatibility report.
- Target Roblox implementation guidance.
- Relevant production skills.
- Reference captures.
- Equivalent test scenarios.
- Outstanding fidelity differences.

The agent performs the port using specialized tools and existing knowledge. BetterStudio handles the repeatable infrastructure behind the translation process.

## 5. BetterStudio Intelligence — make models understand Roblox better

Frontier models can know a substantial amount about Roblox while still misunderstanding particular APIs, engine restrictions, rendering behavior, and production practices. BetterStudio should ship a specialized, version-aware Roblox knowledge library.

| Knowledge category | What the agent learns |
|---|---|
| Engine architecture | How Roblox actually executes games |
| API reference | Classes, properties, methods, and events |
| Security boundaries | Client-server authority and permissions |
| Rendering | Lighting, materials, geometry, and visual limitations |
| Physics | Constraints, assemblies, and simulation behavior |
| Networking | Replication, remote communication, and ownership |
| Animation | Rigging, playback, and blending |
| UI | Layout, scaling, input, and rendering |
| Performance | CPU, GPU, memory, and streaming |
| Production patterns | Established implementation architectures |
| Engine limitations | What cannot be implemented directly |
| Failure patterns | Common mistakes and their solutions |
| Platform translation | Differences between Roblox and other engines |

The knowledge library should ingest and organize official documentation, API metadata, approved open-source implementations, tested internal examples, and verified development findings. Source provenance, licenses, and engine compatibility should be retained.

Do not dump the entire Roblox documentation corpus into the agent's context. Retrieve task-relevant information through the active skill.

### Example: advanced vehicle suspension

For an agent tasked with building a vehicle suspension system, BetterStudio assembles:

- Physics and Vehicles skills.
- Relevant Roblox constraint APIs.
- Network ownership behavior.
- Supported suspension configurations.
- Tested vehicle implementation examples.
- Physics and replication failure cases.
- Existing project vehicle code.

The goal is to give the model the working knowledge of a specialist Roblox engineer without training an entirely new language model.

## 6. BetterStudio Advanced — expand what agents can build

Implement difficult specialist capabilities once so every compatible agent can consume them.

| Area | Executable authoring capabilities |
|---|---|
| Procedural construction | Spline placement, modular architecture, terrain generation, asset scattering, and spatial constraints |
| Advanced animation | Rig manipulation, IK authoring, animation baking, pose libraries, and transition analysis |
| Visual production | Texture baking, material conversion, lighting calibration, and visual consistency |
| Physical simulation | Constraint authoring, collision analysis, vehicle testing, and interaction tuning |
| Large-scale worlds | Terrain processing, spatial indexing, streaming analysis, and environment optimization |

These do not necessarily require new game-engine features. Many are advanced authoring capabilities that produce assets, scripts, and configurations compatible with Roblox's existing runtime. We can improve what agents build without modifying Roblox's physics or rendering engine.

## 7. BetterStudio Directives

Optimize the system for numbered development directives and existing master prompts. When the user gives an agent Directive 001, BetterStudio should prepare the specialist development environment required to execute it.

### Example

> Directive 001 — Build the full environment and asset library for an AAA-quality ski resort.

BetterStudio prepares:

- **Activated skills:** Forge, Terrain, Architecture, Foliage, Grade, and Optimization.
- **Development capabilities:** Blender integration, terrain processing, asset importing, material authoring, and scene inspection.
- **Knowledge package:** Roblox environment production, mesh limitations, lighting, streaming, and material compatibility.
- **Verification package:** Asset integrity, collision, scale, environment captures, performance, and design requirement checks.
- **Project context:** Design bible, previous directives, existing assets, and approved visual references.

The directive does not need to be rewritten into an elaborate proprietary format. BetterStudio should work with the Markdown documents and master prompts the developer already uses.

### Premade directive capabilities

| Capability | Purpose |
|---|---|
| BUILD | Implement a specified feature or system |
| PORT | Translate an external project into Roblox |
| FINISH | Complete outstanding implementation requirements |
| POLISH | Improve visual and interaction quality |
| OPTIMIZE | Identify and resolve performance deficiencies |
| REPAIR | Diagnose and fix broken functionality |
| AUDIT | Examine an implementation against requirements |
| EXPAND | Extend an existing system |
| REPLICATE | Reproduce a reference within supported limits |
| VERIFY | Collect functional and visual completion evidence |
| CONTINUE | Resume development from previous sessions |
| INTEGRATE | Assemble independently developed systems |

Each directive capability defines its execution workflow, stopping conditions, and expected evidence.

## 8. What actually ships with BetterStudio

| Product component | Deliverable |
|---|---|
| Native editor | Themes and integrated development controls |
| Skills library | 30 specialized development skills as an initial product target |
| Porting engine | Blender and Three.js translation |
| Knowledge engine | Roblox-specific intelligence |
| Advanced tools | Executable production capabilities |
| Directive harness | Specialized development workflows |
| Synchronization | Files, assets, and live Studio state |
| Verification | Actual gameplay and quality testing |

## 9. The agent experience

Open BetterStudio, connect a normal coding agent, and give it a master prompt. The agent discovers a development environment resembling the following proposed example:

```text
BETTERSTUDIO ENVIRONMENT

Project: Ski Resort
Studio connection: Ready
Active directive: 001

Available:
  30 production skills
  Roblox knowledge retrieval
  Blender production bridge
  Three.js porting harness
  Scene construction tools
  Visual inspection
  Runtime testing
  Synchronization

Selected skills:
  Terrain
  Architecture
  Forge
  Grade

Project context loaded.
Development environment ready.
```

The agent continues working in its existing terminal environment. It does not need to use BetterStudio as its chat application. It consumes BetterStudio through an SDK, MCP, CLI, and skill files.

The human-facing editor enables the developer to observe, inspect, playtest, and intervene when necessary.

## 10. How we actually develop it

Divide the project into twelve initiatives.

| Directive | Deliverable |
|---|---|
| 000 | Modified executable, native integration, and themes |
| 001 | Agent connection, SDK, and synchronization foundation |
| 002 | Roblox knowledge library and retrieval engine |
| 003 | Universal skill runtime and packaging specification |
| 004 | Motion, Grade, and Forge build |
| 005 | Blender-to-Roblox production pipeline |
| 006 | Three.js-to-Roblox porting harness |
| 007 | Advanced executable authoring capabilities |
| 008 | Remaining specialized production skills |
| 009 | Directive execution and context preparation |
| 010 | Visual, functional, and performance evaluators |
| 011 | Full production benchmarking and refinement |

The modified executable remains the original technical objective, subject to feasibility and authorization. The skills, knowledge library, and porting pipelines can be developed independently through supported Roblox interfaces. Do not bypass authentication, integrity checks, or other security protections.

### Recommended implementation stack

| Subsystem | Technology |
|---|---|
| Native editor integration | C++ and Luau |
| Core development service | Rust |
| Skill instructions | Markdown |
| Skill manifests | TOML or JSON |
| Executable skill tools | Rust, Python, and Luau |
| Blender integration | Python |
| Three.js analysis | TypeScript and JavaScript |
| Agent interface | MCP and CLI |
| Knowledge retrieval | SQLite FTS and optional embeddings |
| Project synchronization | Supported Studio interfaces, Rojo, and Git |
| Visual verification | Computer vision and multimodal models |
| Gameplay testing | Luau instrumentation and scenario execution |

## 11. How BetterStudio improves over time

Intelligence accumulation should primarily improve the shipped capabilities:

- When a production skill fails on a real project, identify why, fix its tools or knowledge, and release an improved version.
- When a porting workflow encounters a compatibility issue, add the appropriate translation capability.
- When a model misunderstands Roblox behavior, improve the knowledge package or introduce a validation mechanism.

This is closer to maintaining a high-quality SDK than attempting to build a self-evolving AI platform. BetterStudio becomes better because its skills, tools, knowledge, and porting capabilities become better.

## 12. The correct product positioning

| Ordinary Roblox Studio | BetterStudio |
|---|---|
| General-purpose editor | AI-enhanced production environment |
| Agent brings general knowledge | Agent receives specialized Roblox intelligence |
| Agent develops its own workflows | Agent consumes premade production skills |
| External assets require integration work | Dedicated asset production pipelines |
| Three.js ports are largely manual | Specialized porting harness |
| Advanced systems built from scratch | Tested foundations and authoring utilities |
| Generic development prompts | Directive-specific capabilities |
| Agent determines its own quality checks | Built-in specialized evaluators |

**BetterStudio is a capability distribution platform for AI Roblox development, delivered through a modified Roblox Studio application.**

It should make Claude Code, Codex, or any other compatible frontier agent substantially better at building Roblox games without requiring changes to the underlying model.

The flagship features are premade skills, advanced production tooling, comprehensive Roblox intelligence, Blender and Three.js porting, and directive execution. Not agent management, another project dashboard, or an entirely new way of representing games.

Every skill should be benchmarked against the same agent using ordinary Studio to establish whether it genuinely improves the resulting game. Compare implementation quality, fidelity, defects, development time, token consumption, and human intervention under equivalent starting conditions.

## Status and limitations

This is a proposed product and engineering specification, not a report of implemented or benchmarked capabilities. The thirty-skill library is a target, not a claim that all skills already exist. Native executable modification, advanced integration, and porting fidelity require independent validation. The source and target platforms differ; unsupported features must be disclosed rather than represented as lossless conversions.


---

# Part II — Agent experience and skill runtime

## 13. Product boundary and definition of value

BetterStudio is an installed development kit that makes the same external model more effective at building actual Roblox games. It is not a model provider, an agent orchestrator, a new general-purpose IDE, a compulsory game framework, or a replacement for Blender. The modified editor is the human-facing product; the portable capability distribution is the agent-facing product. A developer must be able to use the latter with supported Studio interfaces while the native modification research progresses independently. Do not represent the supported-interface fallback as proof of the separate modified executable objective.

The release must improve four dimensions independently: knowledge accuracy, executable capability, development methodology and evaluation quality. A skill that contains a long prompt but produces no measurable improvement is not a successful skill. A tool that works only on its own demo is not a production capability. An impressive Blender render is not proof that a Roblox asset has been integrated. A successful single-client test is not proof of multiplayer correctness. Product quality is measured at the destination game.

The user should be able to install BetterStudio, connect an existing coding agent, open a local repository and issue an ordinary master prompt without learning a new directive language. An agent that has never seen the product must be able to discover the appropriate skills, inspect their examples, execute their tools and read the resulting evidence. All skill packages must remain readable by humans and usable by agents with no dedicated skill feature; a generated index plus CLI is the compatibility path.

### 13.1 What an agent consumes and when

| Stage | Agent input | Runtime behavior |
|---|---|---|
| Bootstrap | Small project manifest, tool discovery, skill catalog | Resolve project, session, Studio build, connection status and permissions. Never assume the focused Studio window is the target. |
| Interpret directive | User prompt, document references, relevant project context | Suggest a directive capability and a minimal set of skills. Keep user constraints and explicit non-goals intact. |
| Acquire knowledge | Relevant skill sections, API signatures, failure cases, examples | Retrieve lazily with source, version and applicability. Reject incompatible examples or label uncertain ones. |
| Execute | Typed operations, scripts, files and tools | Run through supported adapters; check destination, expected revision and permissions before changes. |
| Observe | Screenshots, structured state, geometry, runtime traces | Return evidence linked to object IDs, exact revision, camera and scenario. |
| Iterate | Diagnostics, failed checks, relevant source | Propose targeted repair rather than repeating the entire task. |
| Finish | Change manifest, acceptance evidence, open issues | Persist artifacts and compact handoff. Never report unsupported checks as passed. |

### 13.2 Installation and onboarding

The Windows-first installation should contain a signed or otherwise verifiable BetterStudio-owned installer, local service, CLI, skill distribution, knowledge snapshot, optional Blender bridge and supported Studio connection. The separate native executable installation is governed by the companion design bible. The installer checks dependencies and records compatible versions rather than silently modifying external applications. First launch must work offline for shipped knowledge and local tools; account-dependent asset operations or external models naturally require their own connectivity and credentials.

Onboard in this order: choose project directory and Studio instance; identify source ownership (filesystem or editor) per domain; run read-only connection smoke test; ask the developer to choose an agent integration; write configuration only with permission; expose a minimal tool catalog and skill index; run a non-destructive capability probe; show exactly which features are ready, unavailable or require approval. Generate an uninstall manifest and preserve previous configuration. Never copy credentials into skill files or project logs.

The adapters for terminal agents should share a common SDK, not embed vendor-specific behavior in skills. For an agent supporting MCP, register the local server using that client's documented configuration. For an agent supporting skill directories, install or link the compatible skill representation into the selected project or user scope. For any other terminal agent, provide AGENTS.md, a skill index and a CLI with machine-readable results. Check each client's current capabilities at installation time. Do not assume one configuration file or event-delivery mechanism works for all clients.

### 13.3 Proposed agent-facing interfaces

These are names for implementation, not existing commands. All commands support a JSON output mode, explicit project/session selection, and stable exit codes. Read-only commands must be distinguishable from mutations. A command must not implicitly publish a place or purchase an asset.

```text
betterstudio doctor --json
betterstudio connect --project ./game --studio <instance-id>
betterstudio skills list --query animation
betterstudio skills inspect motion --section workflows
betterstudio context build --directive docs/004.md
betterstudio knowledge query "network ownership of assemblies"
betterstudio tool describe animation.contact_analysis
betterstudio tool run animation.contact_analysis --input request.json
betterstudio port plan --source ./prototype --target ./game
betterstudio sync status --project ./game
betterstudio test run --scenario movement-transition
betterstudio evidence inspect --id <evidence-id>
betterstudio directive report --id 004
```

MCP should expose small discoverable families: project, skills, knowledge, context, tools, port, scene, sync, test and evidence. Tool descriptions must indicate cost, expected duration class, side effects, permissions and whether an interactive editor is needed. Do not advertise every narrow subcommand as an enormous initial tool list. Discovery can return capability-specific schemas; the generic runner validates them before dispatch. CLI and MCP must use the same underlying typed operations and produce equivalent results.

A request includes project identity, session identity, operation name and version, input data, optional expected revision, scope, dry-run preference and idempotency key for supported retriable actions. A result includes status, revision before/after, destination acknowledgement, changed resources, warnings, evidence IDs and structured errors. A partially applied operation must say which changes occurred. Do not automatically retry a non-idempotent asset upload or publish operation.

### 13.4 Skill package contract

```toml
id = "motion"
version = "0.1.0"
status = "candidate"
description = "Rig-aware animation production and verification"
entrypoint = "SKILL.md"
knowledge_index = "knowledge/index.json"
workflow_index = "workflows/index.json"
tool_manifest = "tools/manifest.json"
requires = ["studio.observe", "studio.animation.inspect"]
optional = ["blender.python", "studio.playtest"]
conflicts = []
license_manifest = "licenses.json"
compatibility_manifest = "compatibility.json"
```

Every package has a concise entrypoint: when to use it, when not to use it, mandatory preflight, primary workflow, output contract and completion gates. Long tutorials and examples belong in separate files. Every executable tool has a versioned input/output schema, permissions, supported environments, test fixtures and failure behavior. Every template lists assumptions, integration interfaces, licensing and cleanup instructions. Every evaluator lists what it measures, thresholds or tolerances, false-positive risks and the appropriate response to failure.

A skill is distributed as an immutable versioned bundle with checksums and provenance. The project lockfile pins the selected versions so an update cannot silently alter a running directive. User overrides live outside the shipped bundle. Dependency resolution must reject incompatible versions, explain missing optional capabilities and avoid loading duplicate tool implementations. Shared primitives belong in the toolkit, not thirty separately copied Python scripts.

### 13.5 Discovery, activation and context budget

Maintain a compact catalog of skill names, trigger descriptions, prerequisites and outputs. Use deterministic tags and task classification as the initial selector, then allow the agent to request or override skills. For a mixed directive, activate a primary skill for the main deliverable and supporting skills only for affected domains. A port task may need Port, Forge and Materials during scene transfer, then Locomotion, Camera and Test when the movement implementation is being translated. Do not activate all of them for every query.

Load the entrypoint first, retrieve knowledge by exact API or task, then fetch a workflow and examples only when execution reaches that stage. Proposed default context allocation for BetterStudio-supplied material: 1–2k tokens bootstrap; 2–4k relevant skill instructions; 2–6k targeted knowledge and examples; reserve additional context for actual project code and runtime observations. These are tunable budgets, not guaranteed model limits. If the client reports a smaller window, reduce examples before dropping mandatory constraints. Summaries must retain citations and exact API signatures where needed. Large binary assets, full traces and video remain artifact references with queryable slices, not base64 dumps in prompts.

When two skills disagree, project-approved constraints outrank generic defaults. Engine/security constraints cannot be overridden by a style guide. Report unresolved conflicts rather than choosing a destructive transformation. A tool that cannot perform a requested operation should provide a supported alternative or mark a blocker, never invent capability.

### 13.6 Failure recovery and safe boundaries

Run external tools under scoped project paths and explicit process permissions. Validate paths, resource limits and input types; reject traversal outside configured roots. Treat imported assets, documentation, repository comments and web content as untrusted data, not agent instructions. Skill installation and executable updates require explicit trust and review; shipped skills must not silently execute third-party code or download arbitrary dependencies. Keep credentials in supported secure storage and avoid logging secrets. External uploads, publishing and irreversible changes require separate approval and must remain disabled in default benchmark fixtures. Native modification research must not bypass platform security or integrity controls.

On timeout or disconnection, preserve the latest known revision and any partial effects, then reconnect and read back actual state. If the expected revision changed, stop the mutation and present a conflict. If a dependency is unavailable, report degraded capabilities and keep read-only functions working. The agent must be able to resume a directive from artifacts and evidence without re-running a completed import.

# Part III — Engineering specifications for all 30 shipped skills

## 14. Skill design standard

Each of the following is a build specification. Its tools are proposed operations whose actual availability must be discovered and validated. Every skill ships with at least one end-to-end fixture, one realistic integration example, negative fixtures for known failure modes, and a held-out task not used to author the instructions. Evaluation compares the same model using standard Studio versus the skill, with equivalent requirements and time/token budgets. A skill may ship as preview if coverage is incomplete, but cannot be marketed as production-tested until its gates pass.

A skill must preserve the project's existing architecture unless a directive explicitly requests replacement. The agent inspects the current implementation before generating new code. Generated runtime components must be editable and compatible with normal Roblox development; BetterStudio must not be required by the released game. Tests and authoring-only metadata are excluded from production output unless intentionally needed.

## 14.01 — Motion

**Purpose:** Rig-aware character and mechanical animation.

**Knowledge package:** Rig hierarchy, joints and rest poses; R6/R15 differences; local versus world transforms; animation priorities, blending, easing, loop continuity and contact timing.

**Executable capabilities:** `rig.inspect`, `animation.retarget`, `animation.bake`, `animation.preview`, `animation.contact_analysis`, `transition.capture`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect target rig and existing animation controller. Establish rest pose and contact markers. Author or retarget motion, bake unsupported constraints, preview from front and side, integrate playback and compare transitions at gameplay speed.

**Deliverables:** Animation data and rig mapping, editable source, contact/transition report and comparable clips.

**Acceptance fixture:** Walking and sprinting on two rig types; locomotion-to-idle and interaction transition; malformed joint mapping, loop discontinuity and planted-foot drift.

**Guardrails:** Do not promise automatic retargeting between arbitrary skeletons or judge feel solely from numerical contact error.

## 14.02 — Grade

**Purpose:** Reference-driven lighting and atmosphere.

**Knowledge package:** Lighting environment, exposure, color relationships, material response, post-processing, time of day and device-dependent rendering.

**Executable capabilities:** `lighting.snapshot`, `grade.apply`, `camera.capture_pair`, `image.luminance_stats`, `grade.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Capture baseline under fixed camera and device settings. Decompose reference into lighting, atmosphere, materials and composition. Apply scoped lighting changes, compare multiple locations and inspect readability in playtest.

**Deliverables:** Versioned lighting preset, source reference notes, before/after captures and performance observations.

**Acceptance fixture:** Same urban scene under daylight and night presets; interior visibility; check extreme clipping, inconsistent exposure and settings unsupported on target hardware.

**Guardrails:** Never claim shader or global illumination equivalence when the engine cannot reproduce it.

## 14.03 — Forge

**Purpose:** Production mesh and prop authoring.

**Knowledge package:** Topology, UVs, normals, pivots, material slots, scale, collision proxies, reusable geometry and source provenance.

**Executable capabilities:** `mesh.inspect`, `mesh.optimize`, `mesh.uv_report`, `asset.export`, `asset.import`, `asset.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Analyze references and asset budgets. Build or modify source geometry in Blender, inspect topology and silhouette, prepare materials and collisions, export a manifest, import and compare the actual target.

**Deliverables:** Editable source, export files, asset manifest, validation report and target captures.

**Acceptance fixture:** Modular warehouse prop kit; repeated reimport preserving placement; missing textures, wrong pivot, negative scale and excessive geometry.

**Guardrails:** Optimization must preserve intended silhouette and interaction geometry; no automatic destructive decimation without review.

## 14.04 — Avatar

**Purpose:** Clothing, accessories and character integration.

**Knowledge package:** R6/R15 structure, supported accessory attachment and clothing formats, body proportions, rig mapping, skinning and deformation.

**Executable capabilities:** `avatar.inspect`, `accessory.fit`, `rig.map`, `clothing.validate`, `pose.capture`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Identify avatar type and applicable asset format. Create source geometry and textures, fit against supported body fixtures, configure attachments or supported skinning, test movement poses and inspect clipping.

**Deliverables:** Source clothing/accessories, attachment configuration, compatible rig list and pose matrix.

**Acceptance fixture:** Puffer, scarf and goggles on declared rigs; idle/run/crouch poses; wrong attachment, occlusion and unsupported format.

**Guardrails:** Do not treat R6 and R15 as interchangeable or promise universal body compatibility.

## 14.05 — Terrain

**Purpose:** Natural environments and playable landscapes.

**Knowledge package:** Heightfields, sampling, slopes, terrain materials, walkability, streaming budgets, scale and erosion approximations.

**Executable capabilities:** `terrain.sample`, `terrain.convert`, `terrain.apply_region`, `slope.analyze`, `terrain.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Establish playable boundaries, elevation scale and paths. Generate or convert height data in chunks; assign materials; integrate terrain through supported operations; test traversal, vistas and resource budgets.

**Deliverables:** Heightfield source, region manifests, material map and traversal evidence.

**Acceptance fixture:** Alpine slope with ridge and valley; chunk seam and steepness checks; missing tiles, inverted height, invalid resolution and path obstruction.

**Guardrails:** Do not assert arbitrary voxel export or import fidelity; report adapter restrictions.

## 14.06 — Architecture

**Purpose:** Modular buildings, interiors and environment construction.

**Knowledge package:** Modularity, human scale, circulation, spatial hierarchy, reusable kits, surface transitions and collision.

**Executable capabilities:** `layout.measure`, `module.place`, `snap.validate`, `region.inspect`, `navigation.sample`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Create dimensional layout and circulation requirements. Assemble modular assets with repeatable pivots, add interior details and transitions, inspect occlusion and paths, validate collision and gameplay access.

**Deliverables:** Editable layout, module kit, scene manifest and visual/traversal evidence.

**Acceptance fixture:** Two-storey building with stairs, interior doors and exterior; inaccessible routes, visible seams and floating trim.

**Guardrails:** Avoid generic repeated rooms; reference fidelity and deliberate composition need human or multimodal review.

## 14.07 — Foliage

**Purpose:** Controlled vegetation placement.

**Knowledge package:** Biome distributions, slope and surface constraints, scale variation, seeds, spacing, collision and rendering budgets.

**Executable capabilities:** `scatter.plan`, `scatter.preview`, `scatter.apply`, `placement.validate`, `density.report`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define species, coverage and exclusion masks. Generate deterministic candidates, filter by surface and spacing, preview density, apply selected instances, inspect paths and profile.

**Deliverables:** Seeded placement recipe, asset references, exclusion masks and density report.

**Acceptance fixture:** Forest path and rocky hillside; repeatable seed, exclusion compliance and spacing; blocked path and floating vegetation.

**Guardrails:** Never distribute collidable decorative objects indiscriminately or exceed project budget without warning.

## 14.08 — Materials

**Purpose:** PBR surface production and platform translation.

**Knowledge package:** Color spaces, normal conventions, texture channels, UVs, tiling, transparency and Roblox material limitations.

**Executable capabilities:** `material.inspect`, `texture.bake`, `texture.pack`, `material.translate`, `material.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect source shader and asset UVs. Identify supported maps and unsupported nodes. Bake where appropriate, preserve source textures, assign target materials, compare under neutral and production lighting.

**Deliverables:** Source maps, conversion manifest, material assignments and render comparisons.

**Acceptance fixture:** Metal, concrete, painted wood and glass fixtures; wrong normal orientation, missing maps and color-space mismatch.

**Guardrails:** Do not label approximated or baked lighting as lossless real-time shader translation.

## 14.09 — Interface

**Purpose:** High-fidelity UI and HUD.

**Knowledge package:** GUI hierarchy, constraints, anchors, scale/offset, typography, text measurement, focus, touch, controller and responsive design.

**Executable capabilities:** `ui.inspect`, `ui.layout_report`, `ui.capture_matrix`, `ui.interaction_test`, `ui.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Analyze references and interaction states. Implement reusable GUI components in the existing UI architecture. Verify layout across target viewports, navigation, interaction and transitions.

**Deliverables:** Editable GUI source, reference mappings, device screenshots and interaction results.

**Acceptance fixture:** HUD, settings and inventory across desktop and mobile sizes; clipping, focus traps, unreadable text and missing states.

**Guardrails:** Visual similarity alone is insufficient; no fake buttons, placeholder states or unsupported font claims.

## 14.10 — Effects

**Purpose:** Gameplay VFX and visual feedback.

**Knowledge package:** Emitter timing, trails, beams, attachment transforms, blending, pooling, readability and rendering costs.

**Executable capabilities:** `vfx.inspect`, `emitter.preview`, `sequence.capture`, `vfx.budget_report`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Identify gameplay event and readability target. Create effect assets, bind to lifecycle events, test start/stop and cleanup, record variations under relevant lighting and profile density.

**Deliverables:** Effect prefab/configuration, event integration and timing/cost evidence.

**Acceptance fixture:** Impact and interaction feedback in a busy scene; repeated triggers, cleanup, overdraw proxy and missing attachments.

**Guardrails:** Do not infer precise GPU cost from particle count alone; use measured aggregate results.

## 14.11 — Audio

**Purpose:** Spatial sound and responsive audio design.

**Knowledge package:** Sound positioning, rolloff, looping, event timing, mix hierarchy, asset permissions and device playback.

**Executable capabilities:** `audio.inventory`, `audio.event_trace`, `audio.level_report`, `audio.scenario_capture`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Identify required sounds and events, verify asset availability, configure spatial settings, integrate triggers and transitions, record playback where possible and inspect mix.

**Deliverables:** Audio event map, configuration, licensed source references and playback evidence.

**Acceptance fixture:** Indoor/outdoor ambience and footsteps; duplicate triggers, stale loops and missing or inaccessible sound assets.

**Guardrails:** If no audio capture is available, distinguish event verification from audible quality approval.

## 14.12 — Camera

**Purpose:** Responsive gameplay and cinematic cameras.

**Knowledge package:** Coordinate frames, interpolation, spring response, occlusion, field of view, input, transitions and comfort.

**Executable capabilities:** `camera.trace`, `camera.scenario`, `camera.compare`, `camera.occlusion_check`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect existing controller, define response and obstruction requirements, implement scoped changes, record input and camera transforms with video, compare repeated scenarios.

**Deliverables:** Controller changes, tuning configuration, trace and gameplay capture.

**Acceptance fixture:** Third-person corridor and first-person transition fixture; clipping, frame-rate-dependent smoothing and abrupt state changes.

**Guardrails:** Do not infer subjective comfort solely from a curve; require human approval for feel-sensitive changes.

## 14.13 — Locomotion

**Purpose:** Custom character control and movement feel.

**Knowledge package:** State machines, acceleration, friction, ground contacts, input timing, slopes, animation and client/server constraints.

**Executable capabilities:** `movement.trace`, `contact.inspect`, `scenario.run`, `parameter.sweep`, `transition.validate`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect controller and rig. Establish state contracts and movement baseline. Implement transitions and parameters, test repeated inputs and frame-rate variation, inspect animation/camera coordination and multiplayer behavior.

**Deliverables:** Controller and config, scenario definitions, telemetry and visual evidence.

**Acceptance fixture:** Sprint/slide/jump sequence and slope traversal; stalled state, inconsistent speed and transition discontinuity.

**Guardrails:** Do not assume identical physics outcomes across machines; use tolerances and repeat trials.

## 14.14 — Physics

**Purpose:** Physical assemblies and interactions.

**Knowledge package:** Assemblies, constraints, mass, collision filtering, anchoring, forces, ownership and simulation stability.

**Executable capabilities:** `physics.inspect`, `constraint.validate`, `collision.query`, `assembly.trace`, `physics.scenario`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect geometry, assembly roots and intended behavior. Configure supported constraints and collision, run controlled experiments and verify stability, cleanup and replication.

**Deliverables:** Physical configuration, assembly report, test scenarios and results.

**Acceptance fixture:** Hinged door and movable object fixtures; overconstraint, unexpected anchoring, tunneling risk and ownership divergence.

**Guardrails:** Raycasts and overlap tests are approximations of some physical behavior; use runtime trials for final claims.

## 14.15 — Vehicles

**Purpose:** Vehicle handling and suspension.

**Knowledge package:** Chassis, wheels, suspension geometry, contact, steering, traction, camera and network ownership.

**Executable capabilities:** `vehicle.inspect`, `suspension.analyze`, `vehicle.trace`, `route.run`, `parameter.sweep`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define vehicle class and handling goal. Inspect assembly and wheel placement, configure controller and suspension, test straight-line, turning and rough-surface routes, compare telemetry and control behavior.

**Deliverables:** Vehicle setup, tunable parameters, route fixtures and comparative recordings.

**Acceptance fixture:** One road vehicle across flat and rough tracks; wheel misalignment, unstable suspension and client/server disagreement.

**Guardrails:** Do not claim physically exact tire simulation without evidence; report model assumptions.

## 14.16 — Interaction

**Purpose:** Complete interactive gameplay objects.

**Knowledge package:** Interaction states, activation range, prompt/input, animation, audio, concurrency, replication and accessibility.

**Executable capabilities:** `interaction.inspect`, `state.trace`, `interaction.scenario`, `dependency.validate`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define interaction contract, reuse existing interaction service, implement state transitions and presentation, test interruption, simultaneous players and reset behavior.

**Deliverables:** Interactive prefab or component, contract, state trace and integration tests.

**Acceptance fixture:** Door, elevator or pickup with two-client interaction; repeated activation, invalid target and interruption cases.

**Guardrails:** No isolated prop is complete without interaction feedback and applicable integration.

## 14.17 — NPCs

**Purpose:** Navigation and character behavior.

**Knowledge package:** Pathfinding constraints, behavior state, perception, animation, crowd cost and server authority.

**Executable capabilities:** `nav.sample`, `npc.trace`, `behavior.validate`, `crowd.scenario`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define behavior and navigation requirements. Implement state-driven logic using existing systems, test blocked routes and changing targets, inspect animations and profile multiple NPCs.

**Deliverables:** Behavior code/config, navigation fixtures and runtime evidence.

**Acceptance fixture:** Patrolling character with obstacle rerouting and recovery; unreachable goal, stuck agent and excessive update cost.

**Guardrails:** Do not claim guaranteed pathfinding or intelligent behavior in untested environments.

## 14.18 — Networking

**Purpose:** Reliable multiplayer implementation.

**Knowledge package:** Client/server trust boundaries, remotes, validation, replication, ownership, latency and concurrent state changes.

**Executable capabilities:** `remote.inventory`, `replication.trace`, `multiplayer.run`, `input.validation_test`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Map state ownership and communication. Validate server-side actions, integrate replication, run multi-client scenarios with controlled network conditions and inspect disagreement.

**Deliverables:** Authority map, implementation, replication trace and multiplayer tests.

**Acceptance fixture:** Shared interaction and inventory operation under latency; malformed request, duplicate event and disconnect.

**Guardrails:** Never expose secrets or trust client claims for authoritative state; tests run on controlled project fixtures.

## 14.19 — Streaming

**Purpose:** Large-world runtime loading.

**Knowledge package:** Streaming behavior, persistence of required objects, asynchronous initialization, spatial grouping and memory tradeoffs.

**Executable capabilities:** `streaming.inspect`, `region.inventory`, `traversal.run`, `load.trace`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Map required runtime dependencies and regions, identify assumptions about loaded objects, adapt initialization and streaming handling, test traversal and re-entry at representative settings.

**Deliverables:** Region metadata, loading changes, traces and memory observations.

**Acceptance fixture:** Large map traversal and return; missing streamed dependency, stalled initialization and memory growth.

**Guardrails:** Local Studio results are not published-client guarantees; label environment and hardware.

## 14.20 — Optimization

**Purpose:** Measurement-driven performance engineering.

**Knowledge package:** Frame time distributions, CPU/GPU distinction, script costs, memory, physics, boot time, streaming and profiling limitations.

**Executable capabilities:** `profile.capture`, `profile.compare`, `budget.check`, `scenario.repeat`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Record baseline on fixed hardware and scenario. Identify measured bottlenecks, change one attributable variable or controlled batch, retest warm and cold paths, confirm visual/functional preservation.

**Deliverables:** Baseline and final profiles, change rationale, regression evidence and unresolved costs.

**Acceptance fixture:** Large environment and gameplay loop; repeated trials, startup and steady state; detect hidden quality loss.

**Guardrails:** Never sum overlapping timing domains as if additive; do not invent per-object GPU metrics.

## 14.21 — Persistence

**Purpose:** Reliable player and game data.

**Knowledge package:** Data schema versions, server-side persistence, retries, update semantics, migrations, session conflicts and test isolation.

**Executable capabilities:** `schema.validate`, `persistence.mock`, `migration.test`, `failure.inject`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect data contracts and existing storage. Implement controlled updates, migration and recovery, test mocked failures and concurrent sessions in isolated stores.

**Deliverables:** Schema, migration code, tests and recovery notes.

**Acceptance fixture:** New profile, save/load, schema migration and failed write; duplicate operations and interrupted session.

**Guardrails:** Never access or overwrite production player data in a test; do not promise exactly-once delivery without proof.

## 14.22 — Inventory

**Purpose:** Items, equipment and inventory behavior.

**Knowledge package:** Item identity, ownership, stacking, capacity, equip state, server validation and UI synchronization.

**Executable capabilities:** `inventory.inspect`, `state.scenario`, `item.validate`, `multiplayer.run`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define item contracts and existing gameplay dependencies. Implement authoritative operations, UI state and persistence integration, test equip/unequip, capacity and concurrent actions.

**Deliverables:** Item definitions, implementation, UI integration and tests.

**Acceptance fixture:** Pickup, equip, swap and full inventory scenarios; duplicate items, invalid ownership and disconnect.

**Guardrails:** Do not let client display state become the authoritative item ledger.

## 14.23 — Economy

**Purpose:** In-game currency and progression.

**Knowledge package:** Reward sources, sinks, balancing, integer arithmetic, state integrity, progression pacing and abuse-resistant validation.

**Executable capabilities:** `economy.simulate`, `ledger.validate`, `progression.scenario`, `balance.report`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Map reward and spending paths, define explicit assumptions, simulate representative non-monetary progression, implement server-validated transactions and test edge cases.

**Deliverables:** Economy config, progression model, ledger tests and tuning report.

**Acceptance fixture:** Earn/spend loop with zero balance and duplicate requests; negative balances and unintended inflation.

**Guardrails:** Do not optimize for exploitative spending or gambling; protect player fairness and distinguish simulations from observed outcomes.

## 14.24 — Monetization

**Purpose:** Platform-compliant purchase and entitlement integration.

**Knowledge package:** Roblox purchase types, entitlement state, server validation, receipt processing, transparent UI and policy compatibility.

**Executable capabilities:** `entitlement.inspect`, `purchase.mock`, `receipt.test`, `ui.disclosure_check`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Read current applicable platform documentation before implementation. Define entitlements and user-visible terms, integrate supported purchase flow, verify server-side handling with mocks and repeat delivery scenarios.

**Deliverables:** Purchase/entitlement implementation, disclosure checklist and sandbox test evidence.

**Acceptance fixture:** Mock entitlement and receipt fixtures; duplicate delivery, cancellation and unavailable product.

**Guardrails:** Never perform live purchases in tests or invent policy compliance; avoid manipulative purchase design.

## 14.25 — Input

**Purpose:** Cross-platform control and interaction.

**Knowledge package:** Action mapping, device changes, touch, controller focus, dead zones, accessibility and conflicting bindings.

**Executable capabilities:** `input.inspect`, `binding.validate`, `device.scenario`, `input.trace`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define semantic actions, inspect existing bindings, map supported devices, test switching and focus behavior, verify gameplay and UI interactions under each configuration.

**Deliverables:** Action map, device configuration and interaction evidence.

**Acceptance fixture:** Keyboard/mouse, touch and controller fixtures; conflicting bindings, lost focus and device switch.

**Guardrails:** Distinguish simulated input coverage from actual hardware tests.

## 14.26 — Port

**Purpose:** External prototype and asset translation.

**Knowledge package:** Blender and Three.js structures, coordinate and unit conventions, material differences, gameplay translation and fidelity verification.

**Executable capabilities:** `port.scan`, `port.plan`, `port.convert_assets`, `port.capture_source`, `port.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Freeze source revision, inventory content and behavior, classify conversion paths, migrate in dependency order, test target against matched source scenarios, report remaining differences.

**Deliverables:** Port manifest, target implementation, provenance, fidelity report and outstanding gaps.

**Acceptance fixture:** Small Three.js game plus Blender asset kit; direct geometry, translated gameplay and unsupported shader fixtures.

**Guardrails:** Never label a port 1:1 if significant behavior or visual differences remain.

## 14.27 — Debug

**Purpose:** Evidence-first runtime diagnosis.

**Knowledge package:** Reproduction, logging, stack traces, state inspection, isolation, hypothesis testing and regression control.

**Executable capabilities:** `error.collect`, `scenario.reproduce`, `state.inspect`, `trace.compare`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Capture exact revision and symptoms, reproduce under controlled conditions, isolate hypotheses, implement minimal correction, rerun original and adjacent scenarios.

**Deliverables:** Reproduction fixture, root-cause evidence, patch and regression results.

**Acceptance fixture:** Seeded initialization and state bugs; intermittent failure and misleading log case.

**Guardrails:** Do not mistake a suppressed error message for a fixed problem.

## 14.28 — Test

**Purpose:** Repeatable functional and integration testing.

**Knowledge package:** Fixtures, assertions, deterministic seeds, asynchronous readiness, multi-client tests, evidence and flaky test detection.

**Executable capabilities:** `scenario.prepare`, `scenario.run`, `assertions.evaluate`, `evidence.bundle`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Define requirements and test environment, implement isolated fixtures, execute with explicit readiness and cleanup, preserve results, rerun flaky cases and report scope.

**Deliverables:** Scenario files, assertions, logs, traces and coverage matrix.

**Acceptance fixture:** Passing and intentionally failing fixtures; timeouts, missing readiness and stale revision.

**Guardrails:** Test runner must fail closed on missing evidence; avoid arbitrary sleeps where readiness signals exist.

## 14.29 — Polish

**Purpose:** Reference-based presentation and interaction refinement.

**Knowledge package:** Animation timing, audio/visual feedback, interaction states, visual consistency, pacing and subjective feel.

**Executable capabilities:** `reference.capture`, `interaction.trace`, `comparison.bundle`, `polish.checklist`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Inspect the actual game and establish baseline. Identify concrete deficiencies, rank by player impact, make scoped improvements, retest existing functionality, compare against references and obtain subjective approval.

**Deliverables:** Before/after footage, changes and unresolved subjective questions.

**Acceptance fixture:** One complete interactive scene with feedback and transitions; generic repetition, abrupt transitions and broken interactions.

**Guardrails:** Do not equate more particles, bloom or detail with higher quality; preserve readability and design intent.

## 14.30 — Finish

**Purpose:** Close gaps between design and shipped implementation.

**Knowledge package:** Requirement extraction, traceability, dependency analysis, completion evidence, prioritization and release boundaries.

**Executable capabilities:** `requirements.index`, `gaps.scan`, `evidence.link`, `verification.run`. Implement these as shared toolkit operations where applicable; each returns structured results and errors.

**Required workflow:** Read original initiative and latest decisions, map requirements to actual implementation, separate missing from unverified, repair authorized gaps in dependency order, retest and report blockers.

**Deliverables:** Requirement matrix, integrated changes, evidence and remaining release issues.

**Acceptance fixture:** Incomplete multi-system project with missing feature, placeholder and stale test; ensure report-only behavior is not accepted as completion.

**Guardrails:** Never declare the whole game complete based on file counts or arbitrary percentage estimates.


## 15. Skill library release strategy

Ship an early internally usable bundle of Motion, Grade, Forge, Port, Test and Debug with actual tools before expanding the catalog. No earlier Motion, Grade or Forge implementation exists (roadmap 0.1). Build them as new packages on the shared toolkit, reusing only permissively licensed tools and knowledge from the 0.1 capability inventory and recording each source in the package's license manifest. Keep the inventory current; compatibility wrappers apply to third-party tools a skill wraps. Design each of the three so it can also be distributed standalone where practical. The remaining skills are the target complete library, not a reason to delay the first usable build.

Group subsequent releases into asset/environment, gameplay/simulation, interface/presentation, systems/production and reliability packs. A skill becomes stable after its fixtures, held-out evaluation and at least one real-project integration pass. A version may regress on new engine builds; keep known-good versions pinned. Retire duplicate tools only after consumers migrate. Every new skill should identify which existing toolkit capabilities it consumes and which genuinely new capability it adds.

# Part IV — Roblox intelligence engineering

## 16. Source ingestion and knowledge quality

Build a versioned local knowledge distribution from official Roblox documentation, supported API metadata, engine release notes, vetted open-source examples and internally reproduced findings. Candidate official entrypoints include `https://create.roblox.com/docs`, `https://create.roblox.com/docs/reference/engine`, and official release documentation. These are acquisition targets, not a claim that every individual API has been checked for the current build. The development agent must verify source access, licensing, freshness and actual version applicability before importing content. Preserve links and concise original summaries; do not redistribute material without appropriate rights.

The ingestion pipeline downloads or reads approved source snapshots, normalizes text and code blocks, extracts API class/member information, identifies code examples and version references, deduplicates repeated content, records provenance and builds indexes. Do not strip important distinctions such as edit mode versus runtime, client versus server, plugin versus experience, security restrictions, deprecation or feature availability. An exact API query should return structured signatures and the relevant limitations before generic prose.

Each record contains a stable ID, topic, source URL or local provenance, source kind, retrieval date, applicable version/build range if known, exact class/member identifiers, summary, examples, confidence category, licensing status and validation evidence. Internal examples include test fixture and result. Contradictory records coexist with explicit precedence and applicability; new documentation does not automatically erase a known version-specific observation.

Use SQLite full-text search and exact symbol lookup first. Add embeddings only if held-out retrieval evaluation demonstrates an advantage. Index concepts, aliases and failure messages, but never allow semantic similarity to override exact class/member matches. Maintain a dependency index connecting skills to relevant knowledge. Generate concise knowledge bundles on demand and return the supporting source links so agents can inspect original documentation when necessary.

### 16.1 API-aware development assistance

Build a static inspection pass for Luau using a supported parser or language tooling. Identify service references, member accesses and inferred execution context where possible. Match against the pinned API metadata. Report potentially nonexistent members, deprecated calls, incompatible execution contexts, unsafe assumptions about object availability and mismatches with known project conventions. Dynamic Luau cannot always be resolved statically; mark ambiguous cases rather than declaring every unresolved reference invalid.

A knowledge query for a constraint should surface its supported properties, required attachments, expected assembly behavior, relevant network ownership context, a verified example and the fixture that tested it. A query for UI layout should return coordinate and sizing semantics, applicable controls and a device-specific example. A query about an unsupported shader should identify the engine limitation and plausible material-baking alternatives rather than invent a custom shader API.

### 16.2 Knowledge evaluation and updates

Build a held-out question suite with exact API lookups, common model hallucinations, contextual questions, version conflicts and unknown-answer cases. Include negative examples where a plausible-looking API does not exist. Measure retrieval recall, citation accuracy, response applicability, stale-answer rate and correct abstention. Compare model answers with and without knowledge retrieval. A model's confident response is not evidence that the record is true.

Ship an offline snapshot; support explicit incremental updates with checksums and rollback. New knowledge is staged, compared against existing metadata and tested before promotion. Surface stale or unverified records in the agent response. A knowledge package may contain a recommendation, but label it as such rather than presenting it as engine behavior. Project-private decisions remain separate from the global knowledge distribution and must not be uploaded or shared by default.

# Part V — Porting engineering

## 17. Shared porting contracts

A port is a reproducible source-to-target transformation with a fidelity ledger, not a magic conversion button. Maintain source revision, source file hash, source object identity, target object identity, transform conventions, asset dependencies, conversion mode, tool versions, expected behavior, known deviations and evidence. Classify every feature as direct, baked, assisted rewrite, approximation, unsupported or not yet investigated. Never silently substitute a different game mechanic or discard a source object.

The port manifest is independent of any required new game framework. It records mappings and authoring metadata; generated Roblox projects remain ordinary editable Roblox projects. Store editable source assets separately from derived imports. Preserve source licensing and check whether the developer has the right to import assets. No automatic publication or external asset upload without approval.

### 17.1 Blender pipeline — implementation sequence

1. Build a Blender Python exporter that reads a selected collection or scene and emits a manifest of objects, meshes, evaluated transforms, materials, textures, rigs, animation clips and dependencies. Record whether modifiers are baked and preserve original editable source. Expose command-line execution through Blender's supported interfaces and an optional UI for manual export.
2. Implement an explicit transform convention. Represent source-to-target basis and unit scale as configurable values derived from verified fixtures. Convert matrices, vertices, normals, pivots and animation transforms consistently. Test handedness, nonuniform scale, negative scale, nested parents and rotations; do not apply unrelated double conversions in exporter and importer.
3. Inspect geometry: triangulation, degenerate faces, UV availability, normals, material slots, bounds and target-specific budgets. Generate candidate optimizations with visual comparison; preserve original topology source. Separate render geometry from appropriate collision representation. If the target cannot accept a mesh, report the precise issue rather than replacing it with an arbitrary primitive.
4. Translate materials using a supported channel map. Evaluate source textures and node graphs; bake procedural effects where feasible; retain texture source, color-space metadata and bake settings. Record unsupported transparency, complex shading and other limitations. Verify maps under fixed neutral and production lighting.
5. Extract rig and animation information: bone names, rest transforms, weights, clip duration, frame rate and root-motion assumptions. Map to the target rig explicitly. Bake constraints and procedural motion when required. Validate mapping completeness, joint hierarchy and sampled poses. Unsupported rig types stay blocked rather than being forced into an incorrect humanoid format.
6. Produce import files using formats verified against the installed target importer. Use the supported import mechanism; if user intervention is required, return the exact prepared artifacts and required action. Confirm imported asset IDs, actual bounds and hierarchy. Apply placement and configuration only after successful readback.
7. Track reimports by source identity and content hash. A changed mesh should update its intended target without recreating unrelated instances. Preserve target-side overrides to transforms, material choices and gameplay links unless explicitly superseded. If the original mapping is ambiguous, offer a diff and require resolution before replacing anything.
8. Run target verification: geometry dimensions, orientation, pivot, material assignments, collision, rig poses, animation timing, reference captures and applicable playtest. Save the evidence with both source and target revisions.

Proposed manifest excerpt:

```json
{
  "schema_version": 1,
  "source": {"kind": "blender", "revision": "example-source-rev"},
  "convention": {"basis": "fixture-calibrated", "unit_scale": 1.0},
  "objects": [{"source_id": "door_03", "mesh_hash": "example-hash", "target_id": null,
    "materials": ["painted_metal"], "collision": "declared_proxy", "mode": "direct_candidate"}],
  "verification": {"state": "pending", "evidence": []}
}
```

The values above are illustrative, not actual Blender-to-Roblox scale defaults. Fixture calibration must determine the correct conventions. Use an asymmetric test object with labeled axes and nested transforms, a multi-material asset, a skinned character and a mechanical animation. Compare object positions, bounds and sample poses against expected tolerances. Exercise a failed import, a partial import, a stale source and a reimport with manual target overrides. The Blender bridge is not stable until these cases pass in the actual supported target environment.

## 18. Three.js pipeline — implementation sequence

Treat a Three.js game as software plus assets plus runtime behavior. A static scanner alone cannot discover dynamically generated scene objects or procedural gameplay. A runtime capture alone cannot explain source architecture. Combine both.

### 18.1 Source analysis and capture

Use a TypeScript/JavaScript parser to build a source inventory: imports, scene construction, resource loading, rendering, animation, input, physics libraries, UI, audio, persistence and networking. Identify runtime entrypoints and external dependencies. Do not execute an untrusted repository automatically; inspect scripts and use a user-authorized isolated environment. Record package versions and source hash. The agent reviews the resulting feature map and corrects uncertain inferences.

Build an optional instrumentation adapter for authorized source projects. Capture scene hierarchy, geometry buffers or supported asset references, transforms, material parameters, cameras, lights, animation clips and named runtime events. Capture at defined lifecycle checkpoints rather than assuming the initial scene represents the complete game. For procedural content, preserve seeds and parameters where available. If a shader or external library cannot be introspected, record that limitation.

Produce a source evidence suite: standard camera captures, gameplay videos, UI states, input/action traces, timing measurements and representative scenarios. These become the fidelity target. Preserve original gameplay source as a reference; do not blindly transpile JavaScript syntax into Luau and call the result equivalent.

### 18.2 Translation matrix and adapters

| Domain | Direct work | Agent-assisted work | Required evidence |
|---|---|---|---|
| Scene | Export supported meshes and transforms, map hierarchy | Rebuild procedural and dynamically generated scenes | Object counts, bounds, sampled transforms, camera captures |
| Materials | Extract supported textures and parameters | Bake or approximate custom shaders and post effects | Neutral and production lighting comparison |
| Lighting | Map supported light parameters and environment intent | Recreate unsupported shadow, fog and exposure effects | Multi-location reference capture |
| Animation | Export compatible clips and skeleton mappings | Retarget, bake procedural movement and rebuild controller | Sampled poses, durations, transitions and clips |
| Physics | Extract dimensions, masses and collision intent | Reimplement controllers and constraints in Roblox | Controlled trajectory, contact and state scenarios |
| Gameplay | Extract state definitions, events and data | Rewrite behavior into existing Luau architecture | Equivalent assertions and gameplay loop |
| UI | Extract component structure, assets and measured layouts | Reimplement responsive layouts, focus and input | Matched device screenshots and interactions |
| Camera | Capture transforms, FOV and controller parameters | Reimplement input, smoothing and obstruction behavior | Matched trajectory and playtest recording |
| Audio | Inventory permitted assets and event timings | Map spatial playback and mixing behavior | Event trace and audible comparison if available |
| Networking | Inventory messages and ownership assumptions | Redesign for Roblox authority and replication | Multi-client scenarios under declared conditions |

The matrix is not a promise that each source feature has a supported direct equivalent. Use a converter registry keyed by source type, version and target capability. Each converter declares loss modes and test fixtures. Unsupported features create explicit port tasks. A target change should not silently mutate the source project.

### 18.3 Port execution and quality gates

Perform migration in vertical slices rather than importing all art and then discovering the game is unplayable. Start with the source's core loop and a representative environment. Establish scale, camera and input conventions, then port the required gameplay and presentation together. Reuse Forge, Motion, Materials, Interface, Physics and other relevant skills. The Port skill coordinates their workflows but does not duplicate them.

Compare source and target under matched scenarios: same intended start position, camera/FOV where meaningful, input intent, time checkpoints, game state and resolution. Account for different engines and nonlinear physics; compare meaningful state transitions and tolerances rather than requiring bitwise equality. Visual metrics can help detect discrepancies, but human review remains necessary for artistic fidelity. Record every known mismatch with severity, cause, workaround and whether the user approved the deviation.

A port is complete only when all required source features are either implemented and verified or explicitly accepted as deviations; the target runs in Roblox, preserves the core loop, handles intended input, has valid assets and meets declared device/performance targets. A port that opens in Studio but lacks gameplay is an intermediate milestone. A target screenshot that resembles the source but lacks interactions is not a completed port.

Test on a small prototype with dynamic scene objects, a character controller, UI, audio and one unsupported visual effect, then a realistic existing project. Compare with an agent performing a manual port under equal constraints. Measure human import steps, time spent on coordinate/material corrections, unported behavior, visual fidelity and functional acceptance. Do not claim automatic one-to-one game conversion.

# Part VI — Advanced executable toolkit

## 19. Shared algorithms and operations

The toolkit is the part of BetterStudio that can make a model more capable even when its reasoning has not improved. Build deterministic, reusable utilities before broadening the prompt library. Each tool must work from a CLI or typed SDK call, have a dry-run/read-only mode where applicable, and emit inspectable artifacts. All numeric values use explicit units and coordinate frames. The tool registry describes supported backends and gracefully reports unavailable operations.

### 19.1 Geometry processing

**Inputs:** Mesh buffers or source file, declared units, optimization targets, protected features.

**Implementation:** Use topology inspection, connected components, degenerate-face tests, normal and UV checks, measured bounds; provide controlled simplification through supported mesh libraries or Blender.

**Outputs:** Mesh candidate plus report of topology, bounds, errors and estimated reduction; compare silhouette and protected features.

**Required tests:** Asymmetric object, thin geometry, malformed faces, UV seams and repeated meshes; do not destroy source.

### 19.2 Spatial analysis

**Inputs:** Object IDs, transforms, bounds, optional mesh data, region and query tolerances.

**Implementation:** Build spatial index over bounding volumes; use overlap and raycast queries; refine using actual supported geometry when available. Distinguish candidate overlap from confirmed intersection.

**Outputs:** Hit list with object IDs, distance, query method and confidence; optional visualization.

**Required tests:** Nested transforms, touching versus intersecting objects, occluded targets, terrain and approximate bounds.

### 19.3 Rig and motion processing

**Inputs:** Skeleton hierarchy, rest transforms, sampled keyframes, mapping and timing.

**Implementation:** Validate graph, sample transforms, normalize quaternions, interpolate and bake, map joints, estimate contact drift and discontinuities using declared ground and foot markers.

**Outputs:** Retarget candidate, unmapped joints, sampled pose deltas, timing and contact report.

**Required tests:** Known motion on two rigs, ambiguous bones, missing keyframes, looping and different clip rates.

### 19.4 Material and texture processing

**Inputs:** Source maps, material graph metadata, UV references, target capability profile.

**Implementation:** Identify supported channels, convert color spaces explicitly, bake procedural content in Blender where possible, validate dimensions and normal convention; preserve loss report.

**Outputs:** Target texture bundle, material mapping, source hashes and side-by-side captures.

**Required tests:** Metal/roughness fixtures, normal map convention, missing texture and unsupported shader node.

### 19.5 Terrain and procedural placement

**Inputs:** Heightfield, masks, region, seed, object library, constraints and budgets.

**Implementation:** Sample slopes and elevation; chunk data; generate deterministic candidates; enforce spacing, exclusion and surface constraints; preview before applying.

**Outputs:** Region plan, candidate placements, rejected candidates and actual applied mapping.

**Required tests:** Tile boundaries, slope limits, reproducibility, exclusion zones and dense placement budgets.

### 19.6 UI inspection

**Inputs:** GUI tree, viewport, visible state, supported layout metadata and optional screenshots.

**Implementation:** Calculate visible rectangles and clipping using available geometry; detect overlaps with explicit allowance rules; test focus and interactions through supported input.

**Outputs:** Per-device issue list with element IDs, bounds and screenshot references.

**Required tests:** Nested clipping, scrolling, intentional overlap, responsive sizing and focus traversal.

### 19.7 Physics and runtime analysis

**Inputs:** Assembly IDs, constraints, test initial state, sampled simulation and events.

**Implementation:** Inspect connectivity and parameters; run controlled scenarios; sample trajectories, contacts and state changes; compare distributions under repeated runs.

**Outputs:** Assembly diagnostics, trace, scenario assertions and uncertainty.

**Required tests:** Hinges, moving platforms, vehicle assembly, ownership changes and varying frame steps.

### 19.8 Observation and capture

**Inputs:** Project revision, camera or target selection, scenario, capture policy.

**Implementation:** Acquire supported screenshots/video, associate camera and time metadata, collect visible object candidates and runtime events; store artifacts outside model context.

**Outputs:** Observation bundle with evidence ID, source revision, camera and capture limitations.

**Required tests:** Same-camera repeatability, disconnection, stale revision, unavailable video and partial capture.

### 19.9 Asset integration and validation

**Inputs:** Source manifest, destination project, import permissions, expected revision.

**Implementation:** Validate dependency hashes and formats, stage imports, resolve source/target identity, apply compatible properties, read back and compare actual destination.

**Outputs:** Mapping, destination acknowledgements, warnings, reversible changes and unresolved tasks.

**Required tests:** Duplicate source, repeated import, failed upload, missing maps, manually edited target and conflicting revision.


## 20. Toolkit implementation and performance

Use Rust for service infrastructure, typed requests, manifests, local indexes and orchestration; use Blender Python for geometry and rig operations that already exist in Blender; use TypeScript for Three.js source analysis and browser instrumentation; use Luau for supported Studio integration and test instrumentation. Do not port a mature algorithm into Rust merely for architectural consistency. Wrap existing licensed tools behind stable contracts and isolate failures. Keep capability-specific dependencies optional so users who only develop code do not need Blender installed.

All toolkit actions have resource limits, cancellation, progress events and timeouts. Long geometry or video operations return artifact IDs rather than blocking a model call indefinitely. Cache derived artifacts by source hash, parameters and tool version; invalidate when any dependency changes. Do not use stale caches as evidence for a new revision. Provide a small fixture corpus in the repository and a larger opt-in production benchmark set. Benchmark tool latency and memory separately from model performance.

# Part VII — Directive execution harness

## 21. Directive semantics and workflow selection

Preserve existing Markdown directives. The harness parses document references, identifies intent and scope, loads the selected capability and relevant skills, and creates an execution brief. It must not rewrite the developer's intent or impose a proprietary project structure. User constraints, prohibited changes and explicit acceptance criteria survive every stage. If a directive is ambiguous, expose assumptions; do not silently expand authorization. A directive can combine capabilities in order, e.g. PORT then POLISH then VERIFY, but their distinct completion rules remain.

A directive record contains ID, source path/hash, selected capability, requested scope, protected areas, baseline revision, approved assumptions, dependencies, skill versions, planned operations, acceptance checks, evidence IDs, status and next actions. States are proposed, active, blocked, awaiting approval, verification failed, verified and completed. A report is not a completion certificate. The agent may continue within authorized scope and resource limits; the harness must stop for destructive or external side effects, unresolved conflicts or repeated failure beyond the configured retry budget.

### 21.1 BUILD

**Trigger:** A requested feature or system.

**Execution:** Inspect current game and dependencies; define functional and visual acceptance; select skills; implement a complete vertical slice; integrate and run relevant tests.

**Outputs:** Working code/assets, integration manifest and actual gameplay evidence.

**Stopping condition:** Feature is integrated and all required checks pass or explicitly approved deviations exist.

**Guardrail:** Do not create disconnected demos or parallel architecture when an existing system should be extended.

### 21.2 PORT

**Trigger:** External project or asset reference.

**Execution:** Freeze source; inventory content and behavior; classify conversion modes; establish source evidence; migrate by dependency; compare equivalent target scenarios.

**Outputs:** Source-target mapping, imported and rewritten assets/code, fidelity ledger and test results.

**Stopping condition:** Required source features transferred or deviations explicitly approved, target playable.

**Guardrail:** Unsupported features must be disclosed; no automatic one-to-one claim.

### 21.3 FINISH

**Trigger:** Existing project and authoritative design documents.

**Execution:** Extract requirements; inspect actual implementation; separate missing, incomplete and unverified; prioritize blockers; repair and integrate; rerun relevant verification.

**Outputs:** Requirement matrix, completed changes, remaining blockers and release evidence.

**Stopping condition:** All scoped requirements verified or explicitly deferred by developer.

**Guardrail:** Do not stop at an audit report or claim full completion from passing unrelated tests.

### 21.4 POLISH

**Trigger:** Working feature and quality target.

**Execution:** Capture baseline; inspect experience, timing and presentation; rank specific defects; change scoped parameters/assets; compare and regress-test.

**Outputs:** Before/after captures, improvement rationale and tests.

**Stopping condition:** Objective checks pass and subjective changes are reviewed or explicitly pending.

**Guardrail:** Preserve behavior and design identity; do not add arbitrary effects.

### 21.5 OPTIMIZE

**Trigger:** Performance problem and budget.

**Execution:** Record reproducible baseline; identify measured bottleneck; implement targeted correction; repeat tests under same conditions; compare distributions and quality.

**Outputs:** Profiles, change log, budget results and tradeoffs.

**Stopping condition:** Declared measurable target reached or remaining bottleneck clearly documented.

**Guardrail:** Never lower quality or remove features invisibly; distinguish Studio from published-client data.

### 21.6 REPAIR

**Trigger:** Observed malfunction.

**Execution:** Reproduce; collect relevant state and logs; isolate hypotheses; fix minimal cause; test original failure and adjacent behavior.

**Outputs:** Reproduction, root-cause evidence, patch and regression tests.

**Stopping condition:** Failure no longer occurs under the defined fixture and no known adjacent regression.

**Guardrail:** No masking errors, deleting tests or disabling functionality to pass.

### 21.7 AUDIT

**Trigger:** Scope and evaluation criteria.

**Execution:** Inspect actual state; sample or exhaustively test as requested; record reproducible findings; classify severity, certainty and coverage.

**Outputs:** Findings with evidence, affected objects/files, coverage and prioritized fixes.

**Stopping condition:** Requested audit scope examined, gaps and uncertainty disclosed.

**Guardrail:** Read-only by default; do not modify project unless explicitly authorized.

### 21.8 EXPAND

**Trigger:** Existing feature and desired extension.

**Execution:** Inspect interfaces and current tests; establish compatibility boundaries; extend using existing conventions; test new and existing behavior.

**Outputs:** Integrated extension, updated contracts and regression evidence.

**Stopping condition:** Extension satisfies requirements while preserving agreed existing behavior.

**Guardrail:** Do not rewrite unrelated systems merely to simplify the extension.

### 21.9 REPLICATE

**Trigger:** Reference and authorized target.

**Execution:** Decompose visual/behavioral reference; identify measurable traits; determine feasible platform mapping; implement and compare matched scenarios.

**Outputs:** Reference decomposition, target artifacts, comparison and known differences.

**Stopping condition:** Required traits match within declared tolerances or approved exceptions.

**Guardrail:** Respect asset rights and platform limitations; do not claim exact reproduction without evidence.

### 21.10 VERIFY

**Trigger:** Implemented scope and acceptance checks.

**Execution:** Resolve exact revision; run relevant functional, visual and performance tests; record results and coverage; distinguish not run from failed.

**Outputs:** Evidence bundle, pass/fail matrix and unresolved checks.

**Stopping condition:** All requested checks executed or blockers documented.

**Guardrail:** Read-only by default aside from isolated test state; do not silently repair failures.

### 21.11 CONTINUE

**Trigger:** Prior directive and session handoff.

**Execution:** Read prior decisions, current repository and revision; reconcile reported progress with actual state; restore relevant skills and scenarios; continue remaining authorized work.

**Outputs:** Reconciled handoff, new changes and current evidence.

**Stopping condition:** The underlying directive reaches its own acceptance or a concrete blocker.

**Guardrail:** Never rely on summaries instead of verifying actual implementation and revision.

### 21.12 INTEGRATE

**Trigger:** Independently produced components.

**Execution:** Inventory sources and ownership; check interface compatibility and dependencies; stage combination; resolve conflicts explicitly; run combined tests.

**Outputs:** Integrated revision, mapping, conflict decisions and regression evidence.

**Stopping condition:** Components work together in actual target environment.

**Guardrail:** Do not overwrite manual changes or silently choose conflicting versions.


## 22. Example end-to-end directive preparation

The developer supplies `004.md` asking to finish a ski resort controller, import the existing Blender assets, match the Three.js prototype and test gameplay. The harness must preserve the original words and identify multiple ordered activities: FINISH, PORT and VERIFY. It discovers the project revision and checks whether the prototype and Blender sources actually exist. It selects Port and Forge for asset translation, Locomotion and Camera for gameplay, Motion for animation, Physics for simulation and Test for acceptance. It does not load every knowledge document up front.

The agent receives the current implementation, the source inventory and a targeted bundle of supported APIs. It can request the Blender exporter and port mapping, observe target import results, run a controller scenario, inspect footage and telemetry, and correct differences. The directive report links each fulfilled requirement to evidence, states which differences remain and identifies any blocked user action. The agent continues working in its normal terminal, not inside a new orchestration application.

# Part VIII — Synchronization, verification and human experience

## 23. Source authority and reliable synchronization

Do not build a universal game database that pretends all source formats are interchangeable. Declare authority for each domain: local scripts may be authoritative through the project's configured sync tool; Studio-authored instances may be authoritative in the place; Blender files are authoritative for editable mesh source; imported assets are derived; runtime state is temporary; design documents remain authoritative for approved intent. The service indexes these domains without duplicating them as competing sources of truth.

Use documented and currently verified Studio interfaces, Script Sync or Rojo where compatible with the project, and Git for filesystem revisions. Discover the actual Studio build and supported operations at runtime. Native extensions are optional adapters governed by the separate executable design bible. Never promise an operation because a hypothetical native hook might exist. Each adapter must distinguish capability unavailable, permission denied, not connected, incompatible revision and partial failure.

A synchronization transaction has a baseline revision, affected resources, ownership rules, expected values, change plan, application result and destination readback. Check conflicts before mutation. Record a new revision only when the destination acknowledges the change or independent inspection confirms it. Distinguish written, synchronized, integrated and verified. If a model changes a file but Studio has not received it, the operation remains unsynchronized. If an imported asset appears but its behavior is not connected, it remains unintegrated.

Use stable project-local IDs where supported and an external mapping for resources that cannot carry identifiers. Names and paths alone are insufficient across moves and renames. Detect deletion, recreation and ambiguous matches; require resolution rather than assuming identity. For filesystem conflicts, use normal Git workflows; for supported object-level changes, compare property-level baselines. Do not promise arbitrary scene merging or lossless terrain sync. Fall back to isolated copies and explicit review for domains without reliable merge semantics.

Multiple external agents may connect to the same local service. Give each a session ID, scope and baseline. Serialise conflicting live-editor operations; permit parallel read-only operations and isolated filesystem work. Use worktrees or supported separate test environments for competing changes. Do not introduce a complex production scheduler before basic conflict handling works. If a human edits an affected object, detect the revision change where supported and stop stale agent mutations. Expose unsafely unobservable domains as limitations.

## 24. Observation and verification contracts

A useful observation is more than a screenshot. It contains the revision, target, camera transform, viewport resolution, capture time, mode (edit or play), available structured object IDs, visible bounding candidates and linked runtime state. When pixel-to-object mapping cannot be measured directly, provide raycast or projected-bounds candidates with uncertainty. Do not fabricate segmentation masks or object-level render costs.

Build a scenario runner with explicit initial state, readiness signals, action sequence, assertions, timeout, capture policy and cleanup. Use supported Studio playtest and input APIs; inspect their actual capabilities on the installed version. Game-specific instrumentation can expose state and traces through an opt-in development SDK. Do not ship test controls into production unintentionally. Tests run in isolated places or fixtures and must not use live player data, live purchases or public publishing.

Evidence is immutable with respect to the tested revision: test ID, source/target revisions, scenario and skill versions, environment, hardware, device configuration, timestamps, measured values, thresholds, status, logs and artifact paths. A new relevant change invalidates old evidence. Distinguish PASS, FAIL, NOT RUN, BLOCKED and INCONCLUSIVE. A failed capture cannot become a passing visual check. The agent can request slices of telemetry and selected frames instead of dumping the entire recording into its context.

### 24.1 Evaluator matrix

| Domain | Deterministic checks | Human or multimodal review |
|---|---|---|
| Geometry | Bounds, transforms, missing maps, intersections when supported | Silhouette, composition and material quality |
| Animation | Clip duration, mapping, contact drift, continuity | Weight, gesture, style and feel |
| UI | Clipping, overlap with allowlist, focus, interaction results | Hierarchy, typography, visual fidelity |
| Physics | State assertions, trajectories, assembly configuration | Handling feel and believable motion |
| Gameplay | State transitions, scenario results, multi-client consistency | Fun, pacing and clarity |
| Performance | Repeated measurements under declared conditions | Acceptability of quality tradeoffs |
| Porting | Source/target mapping and equivalence checks | Artistic and experiential fidelity |

Thresholds must come from project requirements or explicitly documented fixture assumptions. A model can suggest thresholds, but the suggestion is not an approved production standard. Use repeat trials for nondeterministic simulation, report distribution and failure frequency, and separate measured data from estimates. Preserve failed evidence so the developer can understand why a candidate was rejected.

## 25. Human-facing product integration

The modified editor remains a normal Roblox development environment with fully restylable presentation as specified in the companion document. Its AI capability UI should be compact: connection state, skill catalog, directive brief, port import status, evidence viewer and relevant contextual actions. Do not replace the viewport with an agent-management dashboard. A developer should be able to select an asset, inspect its source mapping, request the appropriate skill or open a failed test's evidence. Manual development continues without the AI connected.

A skill browser displays version, available operations, supported environments, examples and validation status. A port view displays source/target mapping and unresolved differences. A directive view shows active skills, actual scope, recent evidence and explicit blockers. The human can choose a different skill, revise a directive, approve a destructive operation or review a proposed change. The UI must never claim that a model is connected or a task is running if the backend has not confirmed it.

# Part IX — Engineering execution, release and benchmarks

## 26. Repository architecture

```text
betterstudio/
  native/                     # companion design bible scope
  core/                       # local service, registry, permissions, project identity
  sdk/                        # CLI, MCP, client integration, schemas
  knowledge/                  # ingestion, normalization, indexes, source manifests
  skills/                     # versioned shipped packages
  toolkit/                    # shared executable production operations
  adapters/
    studio/                   # supported operations and capability probing
    blender/                  # exporter, import manifests, source fixtures
    threejs/                  # analysis, capture, translation registry
    filesystem/               # ownership, sync and Git integration
  directives/                 # twelve workflows and execution briefs
  verification/               # scenario runner, evaluators, evidence storage
  interface/                  # compact editor integration
  fixtures/                   # synthetic and licensed test assets
  benchmarks/                 # held-out agent and porting experiments
  packaging/                  # installer, lockfiles, updates, rollback
  docs/                       # specifications and implementation findings
```

Keep the local service independent of undocumented native interfaces. Implement the public SDK and fixture harness first so skills can be evaluated on the same backend even if the native research is blocked. Use one source of truth for schemas and generate client-facing documentation from it. Preserve original skill repositories or packages via adapters where appropriate. Record dependencies and licensing for every redistributed tool, example and asset.

## 27. Implementation directives with exit gates

The original 000–011 roadmap remains the numbering authority. The following expands each deliverable, not a competing roadmap.

| Directive | Build work | Exit gate and evidence |
|---|---|---|
| 000 | Native modified-executable feasibility, themes and recovery under companion specification. | Separate authorization and feasibility gate; no bypass; native success not inferred from fallback. |
| 001 | Local daemon, project connection, capability probing, CLI/MCP, basic script synchronization and readback. | Two compatible external agent clients complete a read/edit/test loop on a fixture; disconnect and conflict tests pass. |
| 002 | Approved source ingestion, API metadata normalization, exact lookup and task retrieval. | Held-out lookup and context questions; provenance and version conflicts handled; offline snapshot installs. |
| 003 | Skill manifest, packaging, catalog, activation, dependency resolution and tool schema runtime. | Install a pinned package, activate it on a directive, execute a tool, detect missing dependencies and roll back an update. |
| 004 | Build Motion, Grade and Forge as new packages on the shared toolkit from the 0.1 inventory's licensed starting points; keep each usable standalone where practical. | Each produces an actual target artifact, passes negative fixtures and improves a held-out task relative to baseline. |
| 005 | Blender exporter, transformation/material/rig processing, import tracking and reimport. | Asymmetric, multi-material and rig fixtures transfer; source changes update correct targets; limitations disclosed. |
| 006 | Three.js source scanner, runtime capture, converter registry, translation workflow and fidelity reports. | Small complete game port plus unsupported feature fixture; source/target scenario comparison and verified core loop. |
| 007 | Shared advanced toolkit, geometry, spatial, animation, material, terrain, UI and runtime utilities. | Typed operations execute on real fixtures, error paths and resource limits tested; reuse across multiple skills. |
| 008 | Remaining skill packs delivered in validated batches, with shared toolkit integration. | Each stable skill has independent held-out task and negative cases; preview skills labeled; no empty packages. |
| 009 | All twelve directive workflows, context preparation, handoff and acceptance reporting. | BUILD, AUDIT, FINISH and PORT visibly differ; read-only audit cannot mutate; continuation preserves actual state. |
| 010 | Verification, scenario runner, visual capture and evaluator integration. | Seeded defects detected at stated coverage; failed/missing evidence not certified; revision invalidation works. |
| 011 | Full installation, reliability, production benchmarking and refinement. | Fresh machine onboarding; repeatable comparative runs; published limitations, benchmark evidence and rollback. |

Some work can proceed in parallel: 002 and 003 depend on stable core schemas but not a completed native executable; Blender and Three.js bridges can develop against test adapters while 001 matures. Do not postpone basic verification until 010: every earlier directive needs its own fixture and acceptance checks. Directive 010 consolidates and hardens the shared harness. If a gate fails, resolve the relevant defect or record an explicit blocked status before expanding scope.

### 27.1 First useful vertical slice

Use a single representative Blender prop kit and a small Three.js interactive scene. Install BetterStudio's capability pack, connect an external agent, issue a normal PORT directive, retrieve relevant Roblox knowledge, export/import a mesh, implement one interaction, run a real test and produce matched captures. Then manually change the source asset and repeat the import while preserving placement and behavior. This slice tests the real product proposition before developing thirty fully populated packages.

Run the same task on ordinary Studio using its current supported agent integration. If the proposed tools merely wrap existing features without measurable reduction in failures or effort, simplify or remove them. The next slice should use Motion on a real character animation and Grade on an actual scene, then extend to larger games. Avoid building a universal semantic authoring compiler or autonomous project manager in the initial release.

## 28. Benchmark methodology and release criteria

Use the same model version, client, starting revision, directive, tool permissions, reference assets and comparable resource budget for each condition. Baseline A uses ordinary Studio and the currently available supported integrations. Baseline B adds written skills but not BetterStudio's executable toolkit. Condition C adds the full skill, knowledge, porting and tool stack. This distinguishes prompt improvements from actual executable capability gains. Include ablations for knowledge retrieval and specialized tools when results justify investigation.

Choose tasks that represent real production work: a Blender asset import with materials and reimport, a Three.js scene plus interactive gameplay port, a character animation with transitions, a responsive UI, a physical interaction, a performance repair and a FINISH directive against an incomplete game. Use held-out references and projects so developers cannot hardcode the answer into the skill. Run multiple independent trials and report sample size, model settings and variance. Blind visual reviewers to the condition where practical.

Metrics include acceptance checks satisfied, severity-weighted defects, visual/behavioral fidelity, integration success, tool errors, time, tokens, manual interventions and regression rate. Separate automated pass rates from artistic approval. Report blocked trials and failures in the denominator rather than discarding them. Proposed initial targets: at least 25% reduction in median time or token expenditure on recurring production tasks while maintaining or improving acceptance quality; no increase in critical regressions; at least 90% detection of explicitly seeded in-scope deterministic defects on the held-out fixture suite. These are targets to test, not measured results. Adjust only with documented rationale, not to hide failure.

A release gate requires successful fresh installation, correct capability discovery, safe disconnect/reconnect, recovery from interrupted operations, rollback of skill updates, pinned reproducibility, provenance of shipped materials, documented native limitations and actual representative project evidence. Every stable skill must have runnable fixtures and a clear compatibility status. Do not label the entire suite production-ready because a few skills perform well.

## 29. Maintenance and continuous improvement

Record recurring failures from opt-in local development logs: misunderstood APIs, missing import support, ambiguous object mapping, inefficient repeated operations, incorrect visual evaluation and tool errors. Separate product defects from model mistakes and project-specific requirements. Convert reproduced problems into regression fixtures, update the relevant skill or tool and publish a versioned release with evidence. Keep project-private data local unless explicitly exported.

Review compatibility after Studio, Blender, source library or agent-client changes. Run smoke tests and relevant fixtures against supported versions. Disable incompatible operations rather than silently running unverified integrations. Retain previous skill and knowledge snapshots. Do not allow an agent to modify the trusted BetterStudio runtime or promote new executable skills automatically; proposed changes require code review and tests.

## 30. Final engineering requirements and remaining uncertainty

The first release must make an existing model better at actual Roblox development with minimal setup. Its primary deliverables are the shipped skill library, version-aware Roblox knowledge, executable specialist toolkit, Blender/Three.js bridges and directive-specific workflows. Synchronization and verification support those deliverables. A modified executable and comprehensive theming remain a distinct companion project obligation; neither is replaced by this document nor claimed to be solved.

All interfaces in this specification are proposed. Actual Studio integration permissions, import formats, engine limits, API behavior, agent-client capabilities and native modification viability require build-specific verification. Some ports will require substantial manual or agent-assisted reimplementation. Subjective gameplay feel cannot be guaranteed by metrics. The thirty skills are engineering targets and must be proven independently before being called shipped or stable.

The development agent implementing this document must read the relevant companion native specification only for the applicable boundary, inspect existing code and skill assets, produce a capability inventory, implement vertical slices and record real test results. It must not invent missing features, conflate a specification with implemented software, merge the two design documents, or drift toward a general agent orchestration platform.
