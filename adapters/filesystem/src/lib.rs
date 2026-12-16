//! BetterStudio filesystem adapter: which Studio script each script file becomes, file
//! revisions, safe writes inside the project's roots, and read-only Git status (spec §26,
//! decision 0009).

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");
