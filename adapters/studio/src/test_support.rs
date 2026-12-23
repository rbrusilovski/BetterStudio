//! Hooks for the adapter's own tests only. Compiled only with the `test-support` feature, which
//! nothing but this crate's dev-dependency on itself turns on (see `Cargo.toml`), so the daemon
//! and every other build never contain them.

#![cfg(feature = "test-support")]

use std::time::Duration;

use serde_json::{Map, Value};

use crate::StudioAdapter;
use crate::connection::{CallError, Connection, ToolReply};
use crate::tools::StudioTool;

pub use crate::connection::test_hooks::CutReport;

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
    let answer = connection.call(tool, arguments).await?;
    Ok(answer.reply)
}

/// Kills `adapter`'s running Studio MCP server by its process handle and waits for it to exit,
/// as if it had crashed: the next call finds it gone and starts a new one (0007 rule 1). Returns
/// the killed process's ID, or `None` when none was running. For the 1.7 live diagnostic (D1).
pub async fn kill_server(adapter: &StudioAdapter) -> Option<u32> {
    adapter.connection().kill_server().await
}

/// Cuts off `adapter`'s next call to `tool`: once its request is written to the server's stdin,
/// waits `after`, then kills the server and fails the call as a broken connection, even if the
/// server answered meanwhile (the answer is kept in [`last_cut`]'s report, never returned). With
/// `after` zero it is a write cut off right after sending (the 1.7 live diagnostic's D4); with
/// two seconds, "Studio answered but BetterStudio never received it" (D5). One call only.
pub fn cut_next_call(adapter: &StudioAdapter, tool: StudioTool, after: Duration) {
    adapter.connection().arm_cut(tool, after);
}

/// What the last cut call did, if one was cut since [`cut_next_call`] was last armed.
pub fn last_cut(adapter: &StudioAdapter) -> Option<CutReport> {
    adapter.connection().last_cut()
}

/// `adapter`'s connection.
pub fn connection(adapter: &StudioAdapter) -> &Connection {
    adapter.connection()
}

/// Has every server that `connection` stops from now on run for `time` more, as one that is slow to
/// exit does: the process really runs until then. Not one that is stopped by a shutdown while in
/// use.
pub fn linger(connection: &Connection, time: Duration) {
    connection.linger(time);
}

/// Has the servers that [`linger`] keeps running go now.
pub fn linger_no_more(connection: &Connection) {
    connection.linger_no_more();
}

/// Counts `pid` as a server of `adapter`'s that is slow to exit, though it never ran.
pub fn note_slow_to_exit(adapter: &StudioAdapter, pid: u32) {
    adapter.connection().note_slow_to_exit(pid);
}
