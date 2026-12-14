//! Every failure the adapter meets becomes exactly one 0005 error, here and nowhere else
//! (decision 0001 rule 6, 0007 rule 7).
//!
//! Studio's reply texts go in `details.studio_text`, never in `message`: they are written for
//! an agent to act on ("Call `list_roblox_studios` …, then continue …"), and BetterStudio passes
//! them on only as data (R27).

use betterstudio_protocol::{ErrorCode, OperationError};
use serde_json::{Value, json};

use crate::connection::{CallError, Stage};

fn error(
    code: ErrorCode,
    message: impl Into<String>,
    details: Value,
    retriable: bool,
) -> OperationError {
    OperationError {
        code,
        message: message.into(),
        resource: None,
        details: Some(details),
        retriable,
    }
}

fn stage_name(stage: Stage) -> String {
    stage.to_string()
}

/// The error for a request that got no answer (0007 rule 7's launch, transport and timeout rows).
pub fn from_call_error(e: &CallError) -> OperationError {
    match e {
        CallError::Unsupported => error(
            ErrorCode::CapabilityUnavailable,
            "Roblox Studio doesn't run on this operating system, so BetterStudio can't reach it.",
            json!({ "reason": "os" }),
            false,
        ),
        CallError::Misconfigured(why) => error(
            ErrorCode::NotConnected,
            format!("Can't start Studio's MCP server: {why}."),
            json!({ "reason": "launch_misconfigured" }),
            false,
        ),
        CallError::LaunchFailed { program, detail } => error(
            ErrorCode::NotConnected,
            format!(
                "Can't start Studio's MCP server at {program}: {detail}. Is Roblox Studio installed?"
            ),
            json!({ "reason": "launch_failed", "program": program }),
            false,
        ),
        CallError::Timeout { stage, after } => error(
            ErrorCode::Timeout,
            format!(
                "Studio's MCP server didn't answer {} within {} s; BetterStudio stopped it and will start it again on the next request.",
                stage_name(*stage),
                after.as_secs()
            ),
            json!({ "stage": stage_name(*stage), "after_ms": after.as_millis() as u64 }),
            true,
        ),
        CallError::Disconnected { stage, detail } => error(
            ErrorCode::NotConnected,
            format!(
                "Lost the connection to Studio's MCP server during {}; the next request starts it again.",
                stage_name(*stage)
            ),
            json!({ "stage": stage_name(*stage), "transport": detail }),
            true,
        ),
        CallError::Rejected { stage, message } => error(
            ErrorCode::CapabilityUnavailable,
            format!("Studio's MCP server refused {}.", stage_name(*stage)),
            json!({ "stage": stage_name(*stage), "studio_text": message }),
            false,
        ),
    }
}
