//! The errors this crate gives. Each has a code, a `details.reason` for programs, and a message that
//! says what to do.

use std::io;

use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_skill_package::Refused;
use serde_json::{Value, json};

pub(crate) fn problem(code: ErrorCode, reason: &str, message: impl Into<String>) -> OperationError {
    OperationError {
        code,
        message: message.into(),
        resource: None,
        details: Some(json!({ "reason": reason })),
        retriable: false,
    }
}

/// The request can't be done as things are.
pub(crate) fn refused(reason: &str, message: impl Into<String>) -> OperationError {
    problem(ErrorCode::InvalidRequest, reason, message)
}

/// Something isn't on this computer or in this BetterStudio.
pub(crate) fn missing(reason: &str, message: impl Into<String>) -> OperationError {
    problem(ErrorCode::CapabilityUnavailable, reason, message)
}

/// The computer couldn't do it. `what` starts the sentence, such as "the lock file couldn't be
/// written".
pub(crate) fn failed(what: &str, err: &io::Error) -> OperationError {
    let hint = match err.kind() {
        io::ErrorKind::StorageFull => ". Free some disk space, then try again",
        _ if crate::files::is_in_use(err) => {
            ". Another program may have it open: close that, then try again"
        }
        io::ErrorKind::PermissionDenied => {
            ". Another program may have it open, or it is write-protected"
        }
        _ => "",
    };
    problem(ErrorCode::Internal, "io", format!("{what}: {err}{hint}"))
}

/// A package's or lock file's refusal, with `what` in front.
pub(crate) fn of(what: &str, err: &Refused) -> OperationError {
    let error = err.to_operation_error();
    OperationError {
        message: format!("{what}: {}", error.message),
        ..error
    }
}

/// Adds fields to the error's details.
pub(crate) fn with(mut error: OperationError, more: Value) -> OperationError {
    if let (Some(Value::Object(details)), Value::Object(more)) = (&mut error.details, more) {
        details.extend(more);
    }
    error
}
