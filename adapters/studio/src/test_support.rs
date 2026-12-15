//! Hooks for the adapter's own tests only. Compiled only with the `test-support` feature, which
//! nothing but this crate's dev-dependency on itself turns on (see `Cargo.toml`), so the daemon
//! and every other build never contain them.

use serde_json::{Map, Value};

use crate::connection::{CallError, Connection, ToolReply};
use crate::tools::StudioTool;

/// [`Connection::call`], which is crate-private, for the connection and contract tests.
pub async fn call(
    connection: &Connection,
    tool: StudioTool,
    arguments: Map<String, Value>,
) -> Result<ToolReply, CallError> {
    connection.call(tool, arguments).await
}
