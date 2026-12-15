//! Hooks for the adapter's own tests only. Compiled only with the `test-support` feature, which
//! nothing but this crate's dev-dependency on itself turns on (see `Cargo.toml`), so the daemon
//! and every other build never contain them.

use serde_json::{Map, Value};

use crate::StudioAdapter;
use crate::connection::{CallError, Connection, ToolReply};
use crate::tools::StudioTool;

/// Makes `adapter`'s writes skip the value comparison they run before sending (the
/// `inspect_instance` check still confirms the `uniqueId` and class), so the write template's
/// own baseline check (0007 rule 10 step 2) is the one that finds a conflict. A person can't
/// time an edit between the two checks, so `live_template_conflict` uses this to prove the
/// template's check on real Studio.
pub fn skip_value_precheck(adapter: &StudioAdapter, skip: bool) {
    adapter
        .skip_value_precheck
        .store(skip, std::sync::atomic::Ordering::SeqCst);
}

/// [`Connection::call`], which is crate-private, for the connection and contract tests.
pub async fn call(
    connection: &Connection,
    tool: StudioTool,
    arguments: Map<String, Value>,
) -> Result<ToolReply, CallError> {
    connection.call(tool, arguments).await
}
