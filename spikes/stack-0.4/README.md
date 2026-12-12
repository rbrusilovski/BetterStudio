# Stack spike (roadmap 0.4)

Throwaway evidence for [decision 0003](../../docs/decisions/0003-core-service-stack.md). Not production
code: Phase 1 replaces it.

It answers decision 0001's question for 0.4: can the official Rust MCP SDK (`rmcp`) drive Roblox Studio's
built-in MCP server the way 0.2's `preflight.mjs` did (start it, `initialize`, `tools/list`,
`list_roblox_studios`)? It ran on Windows 10 with Visual Studio 2026 Build Tools and Rust 1.100.1 (MSVC).
Results and the toolchain story: [`evidence/toolchain-notes.md`](evidence/toolchain-notes.md).

## Contents

| Path | What |
| --- | --- |
| `rmcp-preflight/` | The Rust check. Read-only: it never calls `execute_luau` or any tool that changes Studio. |
| `node-spawn-check.js` | How Node starts `.bat` files on Windows. Dummy batch files only, no Studio. |
| `evidence/` | Run output. The place name, Studio id and Windows user name are replaced. |

## Dependencies

| Crate | Version | Purpose | License |
| --- | --- | --- | --- |
| `rmcp` | 3.13.0 (pinned exactly) | Official Rust MCP SDK: stdio client that starts `StudioMCP` | Apache-2.0 |
| `tokio` | 1.54.2 | Async runtime, child processes, timers | MIT |
| `serde_json` | 1.0.157 | Evidence JSON | MIT OR Apache-2.0 |

Transitive dependencies are pinned in `rmcp-preflight/Cargo.lock`, among them `process-wrap` 11.1.0
(Apache-2.0 OR MIT) and `schemars` 1.2.3 (MIT).

## Run

Needs Rust, and on Windows the MSVC toolchain, which needs Visual Studio Build Tools with the MSVC x64/x86
build tools and a Windows 11 SDK. Open Studio and turn on its MCP server (Assistant, then **...**, then
**Manage MCP Servers**).

```sh
cd spikes/stack-0.4/rmcp-preflight && cargo build
cd ../evidence
../rmcp-preflight/target/debug/rmcp-preflight cmd  preflight-rust-cmd.json   # Windows: cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat
../rmcp-preflight/target/debug/rmcp-preflight exe  preflight-rust-exe.json   # Windows: StudioMCP.exe found via the registry
../rmcp-preflight/target/debug/rmcp-preflight bat  preflight-rust-bat.json   # Windows: mcp.bat started directly
../rmcp-preflight/target/debug/rmcp-preflight path preflight-rust-path.json  # any OS: $STUDIO_MCP_PATH, else the macOS path
```

Each run caps every call at 30 s, prints a one-line summary, writes its JSON and exits 0 on success. On
Windows it also checks that no `StudioMCP.exe` it started is still running after shutdown, and kills only
such leftovers. On macOS only `path` applies and that process check is skipped. **Not yet run on macOS.**

Node check (Windows): make a folder whose name contains a space, put `hello.bat` (`@echo off` then
`echo hello-from-bat`) and `longrun.bat` (`@echo off` then `ping -n 20 127.0.0.1 >nul`) in it, then
`node node-spawn-check.js "<folder>\hello.bat" "<folder>\longrun.bat"`.

## Safety

Read-only against Studio: `initialize`, `tools/list` and `list_roblox_studios` only. It never saves,
publishes, uploads or inserts anything, and adds no undo steps, because it never runs `execute_luau`.
