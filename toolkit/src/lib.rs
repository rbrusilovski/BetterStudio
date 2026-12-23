//! What BetterStudio's tools share (spec §19 and §20). [`process`] runs a program under a time
//! limit and leaves nothing it started running. [`blender`] finds Blender and starts it safely, and
//! [`blend`] reads `.blend` files and makes the clean copies that Blender is given. [`picture`] opens
//! a picture and says whether it shows anything. [`rig`] says what a rig's joints connect and what is
//! wrong with them. How a tool describes itself, and the checks around
//! each run, are in `betterstudio_core::tools`, because they need the project and its session.

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod blend;
pub mod blender;
pub mod picture;
pub mod process;
pub mod rig;
