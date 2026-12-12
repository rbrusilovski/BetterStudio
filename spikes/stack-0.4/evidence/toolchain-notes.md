# Rust on Windows without Visual Studio: what happened (2026-12-12)

Evidence for decision 0003 (roadmap 0.4). Machine: Windows 10 19045. Correction: Visual Studio Build
Tools 2019 (MSVC 14.29, installed 2025-04-25) was already present, but `vswhere` (query API 3.7) listed no
instances at all, so it looked absent. After the Build Tools 2026 install updated the installer (query API
4.13), both instances are listed.

## Install

- `rustup-init.exe` 1.29.3 for `x86_64-pc-windows-gnu` from static.rust-lang.org. SHA-256
  `f6289656ce42e1099f3cbc6f10ef6321dfde54773faf599dd36fd3b1f07d9103` matched the published
  `.sha256`. Not Authenticode-signed.
- `rustup-init -y --default-host x86_64-pc-windows-gnu --default-toolchain stable --profile minimal --no-modify-path`
  installed rustc/cargo 1.100.1 (2026-11-25). 860 MB. PATH not modified.
- Hello world: builds and runs (self-contained MinGW linker).

## GNU toolchain (no Visual Studio): BLOCKED

`rmcp =3.13.0` (features `client`, `transport-child-process`) + tokio 1.54 pull in `windows-sys 0.61.2`
(tokio/mio) and `windows 0.101.0` (process-wrap 11.1.0). Both link through `windows-link`, which uses
`#[link(kind = "raw-dylib")]`. On `-gnu`, rustc builds those import libraries by running `dlltool`.

1. `error calling dlltool 'dlltool.exe': program not found`. rustc only searches PATH. The toolchain does
   ship `lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\dlltool.exe`.
2. With `-C dlltool=<that path>`: `dlltool ... CreateProcess`. Verbose run shows it executes
   `self-contained\as --64 -o k32_lib_h.o k32_lib_h.s`: GNU dlltool needs the GNU assembler, which the
   toolchain doesn't ship (`GCC-WARNING.txt`: the bundled gcc is linker-only).
3. With LLVM's dlltool (`llvm-ar.exe` from the `llvm-tools` component, copied as `llvm-dlltool.exe`):
   build succeeds, but the program crashes **before `main`** with `0xC0000005`, faulting module
   "unknown", address `0xc38c1c`. That address is inside the executable's `.idata` (RVA 0xc37000 to
   0xc3926c): an import-address-table entry the loader never filled in. The import table is split:
   two `ntdll.dll` descriptors (the second holds `NtResumeProcess`, hint 0, from an LLVM short import
   library), plus `KERNEL32.dll` (MinGW) and `kernel32.dll` (LLVM). A small probe using only
   `windows-sys` + tokio links the same way and runs (exit 0); it has one `ntdll.dll` descriptor.
   Conclusion: GNU ld builds a broken import table when LLVM short import libraries are mixed with
   MinGW import libraries for the same DLLs. Not a usable fix; reverted.

## MSVC route: PASS (2026-12-12)

- Visual Studio 2026 Build Tools from `https://aka.ms/vs/stable/vs_buildtools.exe` (Authenticode valid,
  Microsoft Corporation), installed interactively by the user with
  `--add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.28000 --addProductLang En-us --wait`.
  Exit code 0 after 23 minutes. Result: MSVC 14.52.37025, Windows SDK 10.0.28000.
- `rustup toolchain install stable-x86_64-pc-windows-msvc --profile minimal`, then made default. rustc
  1.100.1 links with `...\18\BuildTools\VC\Tools\MSVC\14.52.37025\bin\HostX64\x64\link.exe`.
- The unchanged check builds; import table is normal (one `ntdll.dll` descriptor).
- Runs (read-only: initialize, tools/list, list_roblox_studios), evidence `preflight-rust-{cmd,exe,bat,path}.json`.
  These are the rerun with the final code (which adds `path`); a first run earlier the same day gave the
  same results (connect 20.2 to 45.0 ms, shutdown 190 to 245 ms, no leftovers).

| Launch | Command | Connect | tools/list | list studios | Shutdown | Leftover server |
|---|---|---|---|---|---|---|
| cmd | `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat` | 46.9 ms | 4.6 ms | 20.6 ms | 204.5 ms | none |
| exe | `StudioMCP.exe` via registry `ContentFolder\..` | 19.4 ms | 4.1 ms | 21.3 ms | 1011.4 ms | none |
| bat | `mcp.bat` spawned directly (Rust std) | 37.8 ms | 4.3 ms | 18.8 ms | 201.6 ms | none |
| path | `StudioMCP.exe` from `STUDIO_MCP_PATH` | 19.5 ms | 4.1 ms | 22.0 ms | 223.2 ms | none |

- Server info `{"name":"RobloxStudio","version":"1.0.0"}`. 47 tools, identical across the three runs and
  identical to the 47 that 0.2 recorded on macOS after its restart
  (`spikes/studio-bridge/evidence/failures/AB-recovery-preflight.json`). One Studio listed (the user's open
  place, Edit mode). StudioMCP wrote nothing to stderr.
- Shutdown took 0.2 to 1.0 s; every `StudioMCP.exe` started by a run was gone 2 s later.
- The committed JSON replaces the open place's name, the Studio id and the Windows user name.

## What it means for the stack decision

- The rmcp client code compiles cleanly against rmcp 3.13.0; running it on Windows needs a toolchain
  that can link current Windows crates: the MSVC Build Tools (standard), or MinGW binutils (GNU `as`).
- Setup cost on the Windows-first platform: Node 22 and Python 3.13 were already usable here; Rust needs
  an extra multi-GB (MSVC) or third-party (MinGW) install before the first real build.
