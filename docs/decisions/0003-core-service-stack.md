# 0003. Core service stack: Rust

- **Status:** accepted
- **Date:** 2026-12-12
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 0.4 (shapes 0.5 and 1.1–1.5)
- **Supersedes:** none
- **Amended 2026-12-21 by [0012](0012-evidence-store.md) rules 1 and 13 (accepted by Rik, 2026-12-21):** the SQLite binding is `rusqlite`, project data lives in `.betterstudio/`, and a changed object's latest revision survives only as data in its evidence record. The edited sentences in rule 8 are marked.
- **Amended 2026-12-22 (approved by Rik):** `spikes/stack-0.4/` is deleted, so consequence 7 is done and links to its evidence point at commit `be98cdc`. The edited sentence under "Applied" is marked.

## Context

Roadmap 0.4 asks: "The spec suggests Rust for the core service. Decide whether a TypeScript or Python first version is faster for two people, keeping the interfaces the same." Agreeing on the stack, with 0.5's repo layout, is half of the Phase 0 exit gate.

Inputs:

- **Spec §10** recommends Rust for the core development service, Python for Blender integration, TypeScript/JavaScript for Three.js analysis, MCP and a CLI for the agent interface, and SQLite FTS for knowledge retrieval. **§20** says to use Rust for service infrastructure, typed requests, manifests, local indexes and orchestration; Blender Python for geometry and rig operations; TypeScript for Three.js analysis; Luau for Studio integration; and not to port a mature algorithm into Rust just for consistency.
- **Decision 0001** (accepted) puts all Studio access through Studio's built-in MCP server behind a BetterStudio adapter, and lists seven things the stack must support ("Consequences for 0.4"). For a Rust core it asked 0.4 to check that the official Rust SDK's client can reproduce 0.2's `preflight.mjs`.
- **0.4 evidence**, gathered on Tay's Windows 10 machine on 2026-12-12, in [`spikes/stack-0.4/`](https://github.com/rbrusilovski/BetterStudio/tree/be98cdc7934928944e38b6ffa27d3aec5aaea158/spikes/stack-0.4).

Evidence keys: **[0.4] `file`** = `spikes/stack-0.4/evidence/<file>` [at commit `be98cdc`](https://github.com/rbrusilovski/BetterStudio/tree/be98cdc7934928944e38b6ffa27d3aec5aaea158/spikes/stack-0.4/evidence); **[0.2] `file`** = `spikes/studio-bridge/evidence/<file>`; **[rustup]** = rustup's guide to Windows MSVC prerequisites (`doc/user-guide/src/installation/windows-msvc.md` in `rust-lang/rustup`), read 2026-12-12.

### What decision 0001 requires of the stack, and the Rust answer

| # | Requirement (0001) | Rust answer | Evidence |
|---|---|---|---|
| 1 | A maintained MCP client library with stdio transport: spawn a child process, run `initialize`, `tools/list` and `tools/call`, handle text and image content | `rmcp` 3.13.0, the official Rust MCP SDK (Apache-2.0), features `client` and `transport-child-process` | **PASS on Windows.** Connect 19–47 ms; `tools/list` returned the same 47 tools 0.2 recorded on macOS ([0.2] `failures/AB-recovery-preflight.json`); `list_roblox_studios` returned the open Studio. [0.4] `preflight-rust-{cmd,exe,bat,path}.json`. Image content: not tested |
| 2 | Child-process supervision on Windows and macOS: start `StudioMCP`, restart it if it exits, cap each call with a timeout, keep one long-lived connection | tokio and rmcp's child-process transport; `tokio::time::timeout` on every call | **PASS on Windows for starting and stopping.** Roblox's documented `cmd.exe /c mcp.bat`, `mcp.bat` started directly and `StudioMCP.exe` started directly all worked; after every shutdown (0.2–1.0 s) no `StudioMCP.exe` the run started was still running. Every call was capped at 30 s; none came close. Restart after exit, a long-lived connection and macOS: not tested |
| 3 | An MCP server library too, ideally the same SDK | `rmcp` feature `server`, over stdio or streamable HTTP (rule 7 decides which); tool input and output schemas come from Rust types through `schemars` | rmcp's documentation; not tested |
| 4 | Embedded Luau templates as data | Versioned `.luau` files compiled into the binary (`include_str!`); parameters reach Luau only as encoded JSON; results parsed with `serde_json` | Design |
| 5 | A contract-test harness against a live Studio, runnable on demand, not only in CI | Integration tests that need Studio are kept out of the default `cargo test` and run explicitly (for example `#[ignore]` tests run with `cargo test -- --ignored`) | Design; the 0.4 check is a first, read-only instance |
| 6 | JSON Schema tooling from one source of truth (§26) | Rust types are the source; `schemars` generates the JSON Schema files, which are checked in for other languages and the docs | Design |
| 7 | No dependency on a plugin toolchain yet | None added | — |

## Decision

**Write the core service, its CLI and its MCP server in Rust, as spec §10 and §20 recommend.** Other languages stay where §20 puts them: Python for Blender tools, TypeScript for Three.js analysis, Luau for Studio-side templates. Those tools reach the core through the tool runner (roadmap 2.13); they are not part of it.

For Phase 1, an agent follows these rules:

1. **Toolchain:** stable Rust, pinned to one exact version in `rust-toolchain.toml` (1.100.1 when this was written; 0.5 adds the file). On Windows, use the MSVC toolchain (`x86_64-pc-windows-msvc`) with Visual Studio Build Tools. Don't use `x86_64-pc-windows-gnu`: it can't link current Windows crates without extra MinGW tools (see Consequences).
2. **One async runtime:** tokio.
3. **One MCP SDK for both directions:** `rmcp`, pinned to an exact version (`=3.13.0` today). The Studio adapter uses its `client` and `transport-child-process` features. BetterStudio's own MCP server uses `server`, with whichever transport the process-model record (rule 7) picks: rmcp offers stdio (`transport-io`) and streamable HTTP (`transport-streamable-http-server`). An rmcp upgrade is its own PR and re-runs the live contract tests.
4. **Launching Studio's server:** exactly as decision 0001 rule 1 says, with a timeout on every call, and confirm on shutdown that the server process exited. (For 1.3: starting `mcp.bat` directly, and starting `StudioMCP.exe` found through the registry the way `mcp.bat`'s own fallback does, also worked in [0.4]. Using either instead of 0001's launch command needs a record that supersedes that rule.)
5. **Schemas:** Rust types with `serde` and `schemars` derives are the single source of truth for the request and result envelope (§13.3) and for every operation's input and output. The same types produce the MCP tool schemas (rmcp builds them with `schemars`) and the JSON Schema files under `sdk/schemas/` (0.5 confirms the folder), which TypeScript and Python tools and the generated docs read. Those files are generated, never edited by hand, and a check fails when they are out of date.
6. **Live-Studio tests are opt-in:** anything that needs Studio stays out of the default test run and documents its exact command. CI runs everything else.
7. **Process model:** the core is one long-running local daemon (roadmap 1.2; spec §27, directive 001). It owns the single long-lived connection to Studio's server (0001 rule 1), the agent sessions, the baselines and revision counters, and the queue that serialises writes from several agents (§23). The CLI and BetterStudio's MCP server are clients of that daemon; they don't each run their own core. How clients reach the daemon is an interface between parts, so it gets its own record, written at the start of 1.2 and accepted before 1.4 and 1.5 are built. That record decides the channel (a named pipe or Unix socket, localhost HTTP, or MCP itself over streamable HTTP), who may connect, whether there is one daemon per user or per project, and the lifecycle: who starts and stops it, and what `doctor` reports when it isn't running. Two constraints from this record: messages are defined by schemas generated from the Rust types (rule 5), so a client in another language stays possible; and the choice must not rule out adding a localhost HTTP endpoint later for a Studio plugin panel (F.2), since a plugin reaches local software through `HttpService` on localhost.
8. **Persistence:** everything the core must keep goes through one SQLite binding, `rusqlite` with SQLite compiled in (decision 0012 rule 1), reused for 2.8's full-text search. *[Updated 2026-12-21 by decision 0012 rule 1, accepted by Rik. The original text was: "everything the core must keep goes through one SQLite binding, chosen when the first persistent store is built (1.8 at the latest) and reused for 2.8's full-text search."]* Cargo allows only one package per native library in a build (the `links` rule), so a second SQLite binding would clash. Large artifacts such as captures and logs stay as files referenced by ID (§13.5, §20). What survives a daemon restart: evidence records (§24 makes them immutable), which include every change partly applied or never confirmed (§13.6) and, as data only, the latest revision of each object BetterStudio changed; nothing loads that revision back. The adapter's revisions, baselines and revision histories, agent sessions and idempotency keys stay in memory (decision 0012 rule 13). *[Updated 2026-12-21 by decision 0012 rule 13, accepted by Rik. The original text was: "What must survive a daemon restart: evidence records (1.8; §24 makes them immutable), the latest known revision for each tracked object, and records of partly applied changes (§13.6). Agent sessions don't."]* Revision identifiers must stay unambiguous across restarts, so evidence can cite them. Project data lives in the project folder, in `.betterstudio/`, which Git ignores (0006 rule 6; decision 0012 rule 1). *[Updated 2026-12-21 by decision 0012 rule 1, accepted by Rik. The original text was: "Where project data lives, inside the project folder or in a per-user folder, decides which source owns which data, so the 1.8 record settles it; it also affects Git and script sync (1.6)."]*

## Options considered

- **A. Rust core. Chosen.** Matches §10 and §20, so there is no spec conflict to carry. The official SDK covers both MCP directions and passed 0001's check on Windows, the platform §13.2 puts first. It builds one native executable per platform, which keeps the §13.2 installer simple and ships no runtime. Process handling was clean: no server was left running after any run.
- **B. TypeScript first version** (Node LTS and the official TypeScript MCP SDK v2), moving to Rust later if needed. Faster to iterate and JSON-native; TypeScript is needed for Three.js analysis anyway, so it adds no language; and 0.2's spike used the TypeScript SDK, the only one tested end to end so far (on macOS). Not chosen: it conflicts with §10 and §20, so Rik and Tay would have to accept a deviation on purpose; the current SDK v2 (`@modelcontextprotocol/client` and `@modelcontextprotocol/server` 2.5.0) and its Windows route were never tested (0.2 used v1, `@modelcontextprotocol/sdk` 1.32.2, on macOS); Node won't start `mcp.bat` except through `cmd.exe` ([0.4] `node-spawn-check.txt`); the installer would have to ship a Node runtime; and moving to Rust later would redo work.
- **C. Python first version** (official `mcp` SDK, 2.3.0). Not chosen: not tested against Studio; Blender runs its own bundled Python, so sharing the language helps little; packaging a Python service for Windows is more work than one Rust binary; and it has B's spec conflict.

## Consequences

- **Easier:** no spec conflict; one executable to install, sign and update; one SDK for both MCP directions; a type-checked request envelope; the Windows route to Studio is already proven in Rust.
- **Harder:**
  - **Four languages** (Rust, TypeScript, Python, Luau), and both reviewers review Rust.
  - **Slower iteration** than TypeScript: compile times, stricter types, async Rust.
  - **Windows setup needs Visual Studio Build Tools** with the MSVC x64/x86 build tools and a Windows 11 SDK. On Tay's machine: Build Tools 2026, MSVC 14.52, SDK 10.0.28000, a 23-minute install. rustup's guide says Build Tools "requires you already have a license to the Community, Professional or Enterprise edition" [rustup]; each developer checks that those terms fit them. The GNU toolchain is not a way around this: `windows-sys` 0.61 and `windows` 0.101 (pulled in by tokio and rmcp) need `dlltool` plus a GNU assembler that toolchain doesn't ship, and swapping in LLVM's `dlltool` produced a program that crashed before `main` ([0.4] `toolchain-notes.md`).
- **Not yet proven; test first in 1.3 and 1.5:** rmcp as a server; rmcp on macOS; restart after `StudioMCP` exits, and a long-lived connection; `execute_luau` writes and image content through rmcp (0.2 proved both with the TypeScript SDK); offline behaviour (R22 in 0001).
- **Roadmap effects:** 1.1 defines the envelope as Rust types plus generated JSON Schema; 1.2 starts with the process-model record (rule 7), then builds the tokio daemon; 1.3 builds the adapter on rmcp's client under 0001's rules; 1.4 is a Rust CLI with JSON output and stable exit codes, as a client of the daemon; 1.5 uses rmcp's server; 1.8 picks the SQLite binding and settles where project data lives (rule 8), and 2.8 reuses that binding; 2.13 sets the tool-runner details within this stack. Blender work (3.x) stays Python, and Three.js analysis (6.6) stays TypeScript.

## Consequences for 0.5 (repo layout)

What the layout Tay sets in 0.5 needs because of this decision:

1. A Cargo workspace at the repo root, with Rust crates in the §26 folders that hold service code (`core/`, `sdk/`, `adapters/studio/`, later `toolkit/`), and `Cargo.lock` committed.
2. `rust-toolchain.toml` pinning the exact Rust version, with the `rustfmt` and `clippy` components.
3. CI on Windows (MSVC) and macOS running `cargo fmt --check`, `cargo clippy` with warnings as errors, and `cargo test`, without the live-Studio tests.
4. AGENTS.md's "Verify your work" section listing those exact commands, plus the opt-in live-Studio command.
5. A folder for the generated JSON Schema files (proposed: `sdk/schemas/`) and the CI check that they match the Rust types.
6. Setup notes for both kinds of machine: Windows (Build Tools components, MSVC toolchain) and macOS (rustup and Apple's command-line developer tools).
7. `spikes/stack-0.4/` and `spikes/studio-bridge/` stay as evidence until Phase 1 replaces them.

**Applied:** items 1–6 were made in 0.5 ([PR #5](https://github.com/rbrusilovski/BetterStudio/pull/5), commit `c54d59e`), as [decision 0004](0004-repo-layout-and-conventions.md) records. Item 7 is done: roadmap 1.3 deleted `spikes/studio-bridge/`, and the Phase 1 cleanup deleted `spikes/stack-0.4/`. *[Updated 2026-12-22, approved by Rik. The original text was: "Item 7 still applies."]*

## What would make us revisit

Write a superseding record if any of these happen:

- **rmcp can't do something 1.3 or 1.5 needs** (server features, cancellation, image content, Windows process handling) and there is no reasonable workaround.
- **rmcp stops being maintained** or stops working with Studio's server.
- **Reviewing Rust becomes the bottleneck:** if Phase 1's pivotal items are held up mainly by Rust review, consider TypeScript for parts that don't need to be in the core.
- **The Build Tools license terms don't fit a developer or CI**, and no other supported way to build Windows binaries works.
- **Spec §10 or §20 changes.**
