# Setting up a machine

What a Windows or macOS machine needs to build and test BetterStudio's Rust workspace. The toolchain choices come from [decision 0003](decisions/0003-core-service-stack.md); the commands you then run are in [`AGENTS.md`](../AGENTS.md), "Verify your work".

## Windows

1. **Visual Studio Build Tools** with the MSVC x64/x86 build tools and a Windows 11 SDK. On Tay's machine (Windows 10) the 2026 Build Tools installer from `https://aka.ms/vs/stable/vs_buildtools.exe` ran with
   `--add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.28000`
   and installed MSVC 14.52 and SDK 10.0.28000 in about 23 minutes. rustup's guide says Build Tools requires that you already have a license to the Community, Professional or Enterprise edition of Visual Studio; check that those terms fit you.
2. **rustup** from [rustup.rs](https://rustup.rs), with the default host `x86_64-pc-windows-msvc`. If you installed it with another host, run `rustup set default-host x86_64-pc-windows-msvc`. If `cargo` isn't found afterwards, add `%USERPROFILE%\.cargo\bin` to `PATH`.
3. **Don't use the GNU toolchain** (`x86_64-pc-windows-gnu`). Current Windows crates need a GNU assembler it doesn't ship, and the workaround with LLVM's `dlltool` produced a program that crashed before `main`. The details are in [`spikes/stack-0.4/evidence/toolchain-notes.md`](../spikes/stack-0.4/evidence/toolchain-notes.md). BetterStudio's crates stop a GNU build with an error that points to this page.
4. **Long paths.** Some repo paths get deep. Clone with `git -c core.longpaths=true clone https://github.com/rbrusilovski/BetterStudio.git`, run `git config core.longpaths true` inside the clone, and keep the clone on a short path.

## macOS

1. Apple's command-line developer tools: `xcode-select --install`.
2. **rustup** from [rustup.rs](https://rustup.rs).

CI builds and tests on macOS for every PR; these two steps haven't been written down from a real Mac setup yet.

## Both

From the repo root, install the toolchain that `rust-toolchain.toml` pins (Rust 1.100.1 with `rustfmt` and `clippy`). The command works the same in Windows PowerShell, Command Prompt and macOS shells, with rustup 1.28 or later; rustup.rs installs a current version.

```sh
rustup toolchain install
```

Then `rustup show` should report the active toolchain as `1.100.1-<host>`, overridden by `rust-toolchain.toml`. On Windows the host must be `x86_64-pc-windows-msvc`. Finish with the three commands in "Verify your work" in [`AGENTS.md`](../AGENTS.md).
