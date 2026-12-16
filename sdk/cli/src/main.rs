//! `betterstudio`: BetterStudio's command-line front door to the core daemon (decision 0008).

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

fn main() -> std::process::ExitCode {
    betterstudio_cli::main()
}
