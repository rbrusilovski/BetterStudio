//! The exit codes every `betterstudio` command but `daemon run` ends with (decision 0008 rule 6).
//! A code never changes meaning once 0008 is accepted; new ones are added after the last:
//! [`TESTS_NOT_PASSED`] (decision 0013 rule 7) came after [`NOT_READY`].
//!
//! Each map is one `match` with no wildcard arm, so a status or error code added to decision
//! 0005 doesn't compile until it is mapped here.

use betterstudio_protocol::{ChangeState, ErrorCode, OperationResult, Status};

use super::readback::is_test_run;
use crate::client::ClientError;

/// `0`: success: `succeeded`, unless it is a test run that didn't pass ([`TESTS_NOT_PASSED`]), or
/// `doctor` with nothing not ready.
pub const SUCCESS: u8 = 0;
/// `1`: failed for another reason: `timeout` with no change `unknown`, `cancelled` (decision 0017
/// rule 8), `internal`, or a local failure such as a file the CLI couldn't write.
pub const FAILED: u8 = 1;
/// `2`: the request is wrong: bad arguments, malformed `--input`, a folder with no project file,
/// or the daemon's `invalid_request`, `unknown_operation`, `unsupported_version` or
/// `path_outside_project`.
pub const INVALID: u8 = 2;
/// `3`: the daemon isn't running or can't be reached, or a read-only request's connection broke.
pub const DAEMON_UNREACHABLE: u8 = 3;
/// `4`: the outcome needs a readback: `partially_applied`, any change `unknown`, or a changing
/// request whose connection broke or timed out after it was sent.
pub const NEEDS_READBACK: u8 = 4;
/// `5`: refused: `permission_denied` or `approval_required`.
pub const REFUSED: u8 = 5;
/// `6`: conflict: `stale_revision`.
pub const CONFLICT: u8 = 6;
/// `7`: Studio isn't available: `not_connected` or `capability_unavailable`, no Studio to
/// choose, or a remembered Studio that Studio no longer knows.
pub const STUDIO_UNAVAILABLE: u8 = 7;
/// `8`: `doctor` found something not ready.
pub const NOT_READY: u8 = 8;
/// `9`: `studio.run_tests` did its job and at least one test failed, or none ran (decision 0013
/// rule 7), so a script that only looks at the exit code never takes a failed test for a pass.
pub const TESTS_NOT_PASSED: u8 = 9;

/// The exit code for a result (decision 0008 rule 6), in this order: any `unknown` change or
/// `partially_applied` gives 4; otherwise `succeeded` gives 0, or 9 for tests that didn't pass;
/// otherwise the first error's code decides.
pub fn exit_code(result: &OperationResult) -> u8 {
    let unknown = result
        .changes
        .iter()
        .any(|change| change.state == ChangeState::Unknown);
    match result.status {
        Status::PartiallyApplied => NEEDS_READBACK,
        // 0005 R4 forbids an unknown change in a succeeded result; map it safely anyway.
        Status::Succeeded if unknown => NEEDS_READBACK,
        Status::Succeeded if tests_not_passed(result) => TESTS_NOT_PASSED,
        Status::Succeeded => SUCCESS,
        Status::Failed if unknown => NEEDS_READBACK,
        // 0005 R2 forbids a failure without errors; it is a failure for another reason.
        Status::Failed => result
            .errors
            .first()
            .map_or(FAILED, |error| exit_code_for_error(error.code)),
    }
}

/// Whether `result` is a `studio.run_tests` that ran, not a dry run, whose `outcome` isn't `pass`:
/// anything else, an outcome this build doesn't know included, counts as not passed.
fn tests_not_passed(result: &OperationResult) -> bool {
    let outcome = || result.output.as_ref()?.get("outcome")?.as_str();
    is_test_run(result.operation.name.as_str()) && !result.dry_run && outcome() != Some("pass")
}

/// The exit code a failed result's first error gives.
pub fn exit_code_for_error(code: ErrorCode) -> u8 {
    match code {
        ErrorCode::Timeout | ErrorCode::Cancelled | ErrorCode::Internal => FAILED,
        ErrorCode::InvalidRequest
        | ErrorCode::UnknownOperation
        | ErrorCode::UnsupportedVersion
        | ErrorCode::PathOutsideProject => INVALID,
        ErrorCode::PermissionDenied | ErrorCode::ApprovalRequired => REFUSED,
        ErrorCode::StaleRevision => CONFLICT,
        ErrorCode::NotConnected | ErrorCode::CapabilityUnavailable => STUDIO_UNAVAILABLE,
    }
}

/// The exit code for a client failure: anything that means the daemon isn't there or the
/// connection broke gives 3, as does a handshake refused with `not_connected` (the daemon is
/// stopping); another refusal is mapped like a result's error; a daemon that sent something this
/// client can't read gives 1.
pub fn exit_code_for(err: &ClientError) -> u8 {
    match err {
        ClientError::Address(_)
        | ClientError::Io(_)
        | ClientError::Timeout
        | ClientError::Closed
        | ClientError::Untrusted(_) => DAEMON_UNREACHABLE,
        ClientError::Refused(error) => match error.code {
            ErrorCode::NotConnected => DAEMON_UNREACHABLE,
            code => exit_code_for_error(code),
        },
        ClientError::FrameTooLong | ClientError::Malformed(_) | ClientError::WrongResult { .. } => {
            FAILED
        }
    }
}

/// Whether a client failure while waiting on a request leaves its outcome unknown: the
/// connection broke or timed out, so the daemon may have run the request without this client
/// hearing the result.
pub fn outcome_unknown(err: &ClientError) -> bool {
    matches!(
        err,
        ClientError::Io(_) | ClientError::Timeout | ClientError::Closed
    )
}

/// The exit code for a client failure after a request was sent (Rik's call, 2026-12-16): a
/// changing request (`changing`: its operation's side effects aren't `read_only` and the session
/// may change things) whose connection broke or timed out may have applied, so it needs a
/// readback (4). Anything else, and every read-only request, maps as [`exit_code_for`] does:
/// 3 for a broken connection, since sending a read again is safe.
pub fn exit_code_after_sending(err: &ClientError, changing: bool) -> u8 {
    if changing && outcome_unknown(err) {
        NEEDS_READBACK
    } else {
        exit_code_for(err)
    }
}

/// The 0005 error code a client failure is reported with in a front door's JSON error (decision
/// 0008 rule 5): `not_connected` when the daemon can't be reached, the refusal's own code, or
/// `internal` for a frame this client can't read.
pub fn error_code_for(err: &ClientError) -> ErrorCode {
    match err {
        ClientError::Address(_)
        | ClientError::Io(_)
        | ClientError::Timeout
        | ClientError::Closed
        | ClientError::Untrusted(_) => ErrorCode::NotConnected,
        ClientError::Refused(error) => error.code,
        ClientError::FrameTooLong | ClientError::Malformed(_) | ClientError::WrongResult { .. } => {
            ErrorCode::Internal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_protocol::{
        Acknowledgement, Change, ChangeKind, ENVELOPE_VERSION, Operation, OperationError,
        OperationName, OperationVersion, ResourceId, ResourceKind, ResourceRef,
    };

    /// Every error code, checked complete by [`all_codes_listed`].
    const CODES: [ErrorCode; 12] = [
        ErrorCode::CapabilityUnavailable,
        ErrorCode::PermissionDenied,
        ErrorCode::NotConnected,
        ErrorCode::StaleRevision,
        ErrorCode::InvalidRequest,
        ErrorCode::UnknownOperation,
        ErrorCode::UnsupportedVersion,
        ErrorCode::PathOutsideProject,
        ErrorCode::ApprovalRequired,
        ErrorCode::Timeout,
        ErrorCode::Internal,
        ErrorCode::Cancelled,
    ];

    /// Fails to compile when 0005 gains a code, so [`CODES`] and the table below get it too.
    #[allow(dead_code)]
    fn all_codes_listed(code: ErrorCode) {
        match code {
            ErrorCode::CapabilityUnavailable
            | ErrorCode::PermissionDenied
            | ErrorCode::NotConnected
            | ErrorCode::StaleRevision
            | ErrorCode::InvalidRequest
            | ErrorCode::UnknownOperation
            | ErrorCode::UnsupportedVersion
            | ErrorCode::PathOutsideProject
            | ErrorCode::ApprovalRequired
            | ErrorCode::Timeout
            | ErrorCode::Internal
            | ErrorCode::Cancelled => {}
        }
    }

    /// 0008 rule 6's table (and 0017 rule 8), written out by code number so it reads like the record.
    fn table(code: ErrorCode) -> u8 {
        let name = serde_json::to_value(code).unwrap();
        match name.as_str().unwrap() {
            "timeout" | "internal" | "cancelled" => 1,
            "invalid_request"
            | "unknown_operation"
            | "unsupported_version"
            | "path_outside_project" => 2,
            "permission_denied" | "approval_required" => 5,
            "stale_revision" => 6,
            "not_connected" | "capability_unavailable" => 7,
            other => panic!("{other} isn't in 0008's table"),
        }
    }

    fn result(
        status: Status,
        code: Option<ErrorCode>,
        change: Option<ChangeState>,
    ) -> OperationResult {
        OperationResult {
            envelope_version: ENVELOPE_VERSION,
            operation: Operation {
                name: OperationName::parse("studio.set_properties").unwrap(),
                version: OperationVersion::new(1).unwrap(),
            },
            status,
            dry_run: false,
            revision_before: None,
            revision_after: None,
            acknowledgement: Acknowledgement::None,
            changes: change
                .into_iter()
                .map(|state| Change {
                    resource: ResourceRef {
                        kind: ResourceKind::parse("studio_instance").unwrap(),
                        id: ResourceId::parse("x").unwrap(),
                    },
                    kind: ChangeKind::Modified,
                    state,
                    evidence_ids: Vec::new(),
                })
                .collect(),
            output: None,
            warnings: Vec::new(),
            evidence_ids: Vec::new(),
            errors: code
                .into_iter()
                .map(|code| OperationError {
                    code,
                    message: "m".into(),
                    resource: None,
                    details: None,
                    retriable: false,
                })
                .collect(),
        }
    }

    #[test]
    fn every_status_and_error_code_maps_to_the_table() {
        for code in CODES {
            assert_eq!(exit_code_for_error(code), table(code), "{code:?}");
            assert_eq!(
                exit_code(&result(Status::Failed, Some(code), None)),
                table(code),
                "failed with {code:?}"
            );
            assert_eq!(
                exit_code(&result(
                    Status::Failed,
                    Some(code),
                    Some(ChangeState::Planned)
                )),
                table(code),
                "failed with {code:?} and a planned change"
            );
            // Any unknown change needs a readback, whatever the error.
            assert_eq!(
                exit_code(&result(
                    Status::Failed,
                    Some(code),
                    Some(ChangeState::Unknown)
                )),
                4,
                "failed with {code:?} and an unknown change"
            );
            assert_eq!(
                exit_code(&result(
                    Status::PartiallyApplied,
                    Some(code),
                    Some(ChangeState::Verified)
                )),
                4,
                "partially applied with {code:?}"
            );
        }
        assert_eq!(exit_code(&result(Status::Succeeded, None, None)), 0);
        assert_eq!(
            exit_code(&result(
                Status::Succeeded,
                None,
                Some(ChangeState::Verified)
            )),
            0
        );
        assert_eq!(
            exit_code(&result(Status::Succeeded, None, Some(ChangeState::Unknown))),
            4
        );
        assert_eq!(exit_code(&result(Status::Failed, None, None)), 1);
    }

    /// Decision 0013 rule 7.
    #[test]
    fn tests_that_failed_or_never_ran_exit_9() {
        let run = |outcome: Option<&str>, dry_run: bool| {
            let mut r = result(Status::Succeeded, None, None);
            r.operation.name = OperationName::parse("studio.run_tests").unwrap();
            r.output = outcome.map(|o| serde_json::json!({ "outcome": o }));
            r.dry_run = dry_run;
            exit_code(&r)
        };
        assert_eq!(run(Some("pass"), false), 0);
        assert_eq!(run(Some("fail"), false), 9);
        assert_eq!(run(Some("not_run"), false), 9);
        assert_eq!(run(None, false), 9, "no outcome is no pass");
        assert_eq!(run(Some("not_run"), true), 0, "a dry run ran as asked");
        // Another operation's `outcome` means nothing here, and an error keeps its own code.
        let mut other = result(Status::Succeeded, None, None);
        other.output = Some(serde_json::json!({ "outcome": "fail" }));
        assert_eq!(exit_code(&other), 0);
        let mut busy = result(Status::Failed, Some(ErrorCode::CapabilityUnavailable), None);
        busy.operation.name = OperationName::parse("studio.run_tests").unwrap();
        assert_eq!(exit_code(&busy), 7);
    }

    #[test]
    fn the_first_error_decides() {
        let mut both = result(Status::Failed, Some(ErrorCode::StaleRevision), None);
        both.errors.push(OperationError {
            code: ErrorCode::Internal,
            message: "second".into(),
            resource: None,
            details: None,
            retriable: false,
        });
        assert_eq!(exit_code(&both), 6);
    }

    #[test]
    fn client_failures_map_to_3_or_by_their_refusal() {
        let refused = |code| {
            ClientError::Refused(OperationError {
                code,
                message: "m".into(),
                resource: None,
                details: None,
                retriable: false,
            })
        };
        let gone = std::io::Error::new(std::io::ErrorKind::NotFound, "no socket");
        assert_eq!(exit_code_for(&ClientError::Io(gone)), 3);
        assert_eq!(exit_code_for(&ClientError::Timeout), 3);
        assert_eq!(exit_code_for(&ClientError::Closed), 3);
        assert_eq!(exit_code_for(&ClientError::Untrusted("x".into())), 3);
        assert_eq!(exit_code_for(&refused(ErrorCode::NotConnected)), 3);
        for code in CODES {
            if code != ErrorCode::NotConnected {
                assert_eq!(exit_code_for(&refused(code)), table(code), "{code:?}");
                assert_eq!(error_code_for(&refused(code)), code);
            }
        }
        assert_eq!(exit_code_for(&ClientError::Malformed("x".into())), 1);
        assert_eq!(exit_code_for(&ClientError::FrameTooLong), 1);
        assert_eq!(
            error_code_for(&ClientError::Closed),
            ErrorCode::NotConnected
        );
        assert_eq!(
            error_code_for(&ClientError::FrameTooLong),
            ErrorCode::Internal
        );
    }

    #[test]
    fn a_change_whose_connection_broke_after_sending_needs_a_readback() {
        let broke = || std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset");
        for err in [
            ClientError::Io(broke()),
            ClientError::Timeout,
            ClientError::Closed,
        ] {
            assert!(outcome_unknown(&err), "{err}");
            assert_eq!(exit_code_after_sending(&err, true), 4, "changing, {err}");
            assert_eq!(exit_code_after_sending(&err, false), 3, "read-only, {err}");
            assert_eq!(error_code_for(&err), ErrorCode::NotConnected);
        }
        // A reply that arrived but can't be read, or a refusal, keeps its own code either way.
        for err in [
            ClientError::Malformed("x".into()),
            ClientError::FrameTooLong,
            ClientError::Untrusted("x".into()),
        ] {
            assert!(!outcome_unknown(&err), "{err}");
            assert_eq!(
                exit_code_after_sending(&err, true),
                exit_code_for(&err),
                "{err}"
            );
        }
        let refused = ClientError::Refused(OperationError {
            code: ErrorCode::NotConnected,
            message: "m".into(),
            resource: None,
            details: None,
            retriable: false,
        });
        assert_eq!(exit_code_after_sending(&refused, true), 3);
    }
}
