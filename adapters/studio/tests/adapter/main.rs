//! Integration tests of the Studio adapter against the fake Studio MCP server
//! (`tests/support/fake_studio_mcp.rs`). Nothing here starts the real `StudioMCP`.
//!
//! Each module's tests run with `cargo test -p betterstudio-adapter-studio --locked <module>::`.

mod agents;
mod arrived;
mod attach;
#[path = "../support/by_hand.rs"]
mod by_hand;
mod capture;
mod connection;
mod contract;
mod fake;
mod fake_restart;
mod fake_sync;
#[path = "../support/glb.rs"]
mod glb;
mod import;
mod in_doubt;
#[path = "../support/mock_studio.rs"]
mod mock_studio;
mod no_upload;
mod playtest;
mod probe;
mod read;
mod recovery;
mod revisions;
mod rig;
mod scripts;
mod side_by_side;
mod support;
mod write;
