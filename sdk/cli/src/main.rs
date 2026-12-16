//! `betterstudio`: BetterStudio's command-line front door to the core daemon (decision 0008).

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

use clap::Parser;

/// BetterStudio's command-line front door to the core daemon.
#[derive(Debug, Parser)]
#[command(name = "betterstudio", version, about)]
struct Cli {}

fn main() {
    Cli::parse();
}
