//! BetterStudio operation envelope: the request and result types every part shares (spec §13.3,
//! decision 0005).

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");
