//! The envelope rules the types alone can't enforce (decision 0005 rules 4 and 11).
//!
//! [`Request::validate`] and [`OperationResult::validate`] report every broken rule as a named
//! [`RuleViolation`]. [`Request::from_json`] and [`OperationResult::from_json`] parse and then
//! validate, so code that receives an envelope gets a named reason instead of a silently wrong
//! value.

use std::collections::HashSet;
use std::fmt;

use crate::envelope::{
    Acknowledgement, CANCELLED_ENVELOPE_VERSION, ChangeState, ENVELOPE_VERSION, ErrorCode,
    OperationError, OperationResult, Request, ResourceRef, Status,
};
use crate::ids::EvidenceId;

/// One broken envelope rule. Each variant names the rule in decision 0005 and the spec section it
/// comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleViolation {
    /// Q1 and R10: `envelope_version` must be one this crate supports (0005 rule 8).
    UnsupportedEnvelopeVersion {
        /// The version the envelope carried.
        found: u32,
    },
    /// Q2: `scope` must not list a resource twice (0005 rule 2, spec §23).
    DuplicateScopeEntry {
        /// The resource listed more than once.
        resource: ResourceRef,
    },
    /// R1: a `succeeded` result has no errors (spec §13.3).
    SucceededWithErrors,
    /// R2: a `failed` result has at least one error and no applied change (spec §13.3, §13.6).
    /// A failure after some changes applied is `partially_applied`. An `unknown` change is not
    /// applied, so it can be in a `failed` result.
    InconsistentFailure {
        /// How many errors the result has.
        errors: usize,
        /// How many of its changes are applied (`written`, `synced`, `integrated`, `verified`).
        applied: usize,
    },
    /// R3: a `partially_applied` result has at least one error and at least one applied change
    /// (spec §13.3: "A partially applied operation must say which changes occurred"). An
    /// `unknown` change doesn't count as applied.
    InconsistentPartial {
        /// How many errors the result has.
        errors: usize,
        /// How many of its changes are applied (`written`, `synced`, `integrated`, `verified`).
        applied: usize,
    },
    /// R4: a dry run applies nothing: every change is `planned` (not applied, not `unknown`) and
    /// there is no `revision_after` (spec §13.3 dry-run preference).
    DryRunApplied,
    /// R5: a real run that `succeeded` has no `planned` change; it reports what happened
    /// (spec §13.3).
    SucceededWithPlannedChanges,
    /// R6: `revision_after` is present only with an `acknowledgement` other than `none`
    /// (spec §23: "Record a new revision only when the destination acknowledges the change or
    /// independent inspection confirms it").
    UnacknowledgedRevision,
    /// R7: a `verified` change needs `acknowledgement` `readback` or at least one evidence ID
    /// (spec §23: verified means an independent read or a test confirmed it, not just that it
    /// was written; a test's record is evidence, §24). The evidence that lets a change count as
    /// `verified` must be a test or readback record of that change. This rule can't see records, so
    /// it checks no more than the above; the daemon checks the record itself before it sends the
    /// result (`verified_without_evidence`, decision 0012 rule 6).
    VerifiedWithoutConfirmation,
    /// R13: an evidence ID listed on a change is also listed on the result's `evidence_ids`
    /// (decision 0012 rule 6).
    UnlistedChangeEvidence {
        /// The ID listed on a change but not on the result.
        id: EvidenceId,
    },
    /// R8: `evidence_ids` has no duplicates (spec §24).
    DuplicateEvidenceId {
        /// The ID listed more than once.
        id: EvidenceId,
    },
    /// R9: a `stale_revision` error means the mutation stopped, so the status is not `succeeded`
    /// (spec §13.6: "If the expected revision changed, stop the mutation"). A conflict found
    /// before the first change is `failed`; one found partway is `partially_applied`, with the
    /// changes not made left `planned` (spec §13.3: a partial result "must say which changes
    /// occurred"). Any error already breaks R1 in a `succeeded` result; R9 names the cause.
    StaleRevisionNotStopped,
    /// R11: a `revision_after` or an `acknowledgement` other than `none` needs at least one
    /// applied change, and a dry run has `acknowledgement` `none` (spec §23: "Record a new
    /// revision only when the destination acknowledges the change"; with nothing applied there is
    /// no change to acknowledge). An `unknown` change doesn't count as applied.
    AcknowledgedWithoutAppliedChange,
    /// R12: a change in state `unknown` needs status `failed` or `partially_applied` and at
    /// least one error (spec §13.6: after a `timeout` or `not_connected` partway, the daemon
    /// can't tell whether the change landed, so the result can't be `succeeded`, and the error
    /// says why; R2 and R3 already demand the error for those two statuses).
    UnreportedUnknownChange,
    /// R12: a change in state `unknown` means `revision_after` is absent (spec §13.6: the core
    /// keeps the last revision it is sure of, `revision_before`, then reconnects and reads back
    /// before going on). `acknowledgement` may still be `destination` or `readback`, because
    /// another change in the same result may really have been acknowledged.
    RevisionAfterWithUnknownChange,
    /// R14: a `cancelled` error is only in a result that says `envelope_version` 2, so a reader of
    /// version 1 alone refuses it as unsupported (decision 0017 rule 3).
    CancelledNeedsVersion2,
}

impl RuleViolation {
    /// The rule's stable snake_case name, for logs, tests and error details.
    pub fn name(&self) -> &'static str {
        match self {
            RuleViolation::UnsupportedEnvelopeVersion { .. } => "unsupported_envelope_version",
            RuleViolation::DuplicateScopeEntry { .. } => "duplicate_scope_entry",
            RuleViolation::SucceededWithErrors => "succeeded_with_errors",
            RuleViolation::InconsistentFailure { .. } => "inconsistent_failure",
            RuleViolation::InconsistentPartial { .. } => "inconsistent_partial",
            RuleViolation::DryRunApplied => "dry_run_applied",
            RuleViolation::SucceededWithPlannedChanges => "succeeded_with_planned_changes",
            RuleViolation::UnacknowledgedRevision => "unacknowledged_revision",
            RuleViolation::VerifiedWithoutConfirmation => "verified_without_confirmation",
            RuleViolation::DuplicateEvidenceId { .. } => "duplicate_evidence_id",
            RuleViolation::UnlistedChangeEvidence { .. } => "unlisted_change_evidence",
            RuleViolation::StaleRevisionNotStopped => "stale_revision_not_stopped",
            RuleViolation::AcknowledgedWithoutAppliedChange => {
                "acknowledged_without_applied_change"
            }
            RuleViolation::UnreportedUnknownChange => "unreported_unknown_change",
            RuleViolation::RevisionAfterWithUnknownChange => "revision_after_with_unknown_change",
            RuleViolation::CancelledNeedsVersion2 => "cancelled_needs_version_2",
        }
    }
}

impl fmt::Display for RuleViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.name())?;
        match self {
            RuleViolation::UnsupportedEnvelopeVersion { found } => write!(
                f,
                "envelope_version {found} is not supported; this build supports \
                 {ENVELOPE_VERSION}, and {CANCELLED_ENVELOPE_VERSION} in a result"
            ),
            RuleViolation::DuplicateScopeEntry { resource } => write!(
                f,
                "scope lists {} {} more than once",
                resource.kind, resource.id
            ),
            RuleViolation::SucceededWithErrors => {
                write!(f, "status succeeded must have no errors")
            }
            RuleViolation::InconsistentFailure { errors, applied } => write!(
                f,
                "status failed needs at least one error and no applied change; \
                 got {errors} error(s) and {applied} applied change(s)"
            ),
            RuleViolation::InconsistentPartial { errors, applied } => write!(
                f,
                "status partially_applied needs at least one error and at least one applied \
                 change; got {errors} error(s) and {applied} applied change(s)"
            ),
            RuleViolation::DryRunApplied => write!(
                f,
                "a dry run must have only planned changes and no revision_after"
            ),
            RuleViolation::SucceededWithPlannedChanges => write!(
                f,
                "a real run that succeeded must not report planned changes"
            ),
            RuleViolation::UnacknowledgedRevision => {
                write!(f, "revision_after needs an acknowledgement other than none")
            }
            RuleViolation::VerifiedWithoutConfirmation => write!(
                f,
                "a verified change needs acknowledgement readback or at least one evidence ID"
            ),
            RuleViolation::UnlistedChangeEvidence { id } => write!(
                f,
                "a change lists evidence {id} that the result's evidence_ids doesn't"
            ),
            RuleViolation::DuplicateEvidenceId { id } => {
                write!(f, "evidence_ids lists {id} more than once")
            }
            RuleViolation::StaleRevisionNotStopped => write!(
                f,
                "a stale_revision error means the mutation stopped, so status can't be succeeded"
            ),
            RuleViolation::AcknowledgedWithoutAppliedChange => write!(
                f,
                "revision_after and an acknowledgement other than none need at least one \
                 applied change, and a dry run has acknowledgement none"
            ),
            RuleViolation::UnreportedUnknownChange => write!(
                f,
                "a change in state unknown needs status failed or partially_applied and at \
                 least one error"
            ),
            RuleViolation::RevisionAfterWithUnknownChange => write!(
                f,
                "a change in state unknown means no revision_after: the last revision known for \
                 sure is revision_before until a readback settles the unknown change"
            ),
            RuleViolation::CancelledNeedsVersion2 => write!(
                f,
                "a cancelled error needs envelope_version {CANCELLED_ENVELOPE_VERSION}"
            ),
        }
    }
}

impl std::error::Error for RuleViolation {}

/// Why an envelope was refused: it isn't valid JSON for the type, or it breaks a rule.
#[derive(Debug)]
pub enum EnvelopeError {
    /// Not valid JSON, a missing or unknown field, a wrong type or a malformed ID.
    Json(serde_json::Error),
    /// Parsed, but breaks one or more envelope rules.
    Rules(Vec<RuleViolation>),
}

impl fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EnvelopeError::Json(err) => write!(f, "malformed envelope: {err}"),
            EnvelopeError::Rules(violations) => {
                write!(f, "envelope breaks {} rule(s)", violations.len())?;
                for violation in violations {
                    write!(f, "; {violation}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for EnvelopeError {}

/// Turns a list of violations into `Ok` when it is empty.
fn into_result(violations: Vec<RuleViolation>) -> Result<(), Vec<RuleViolation>> {
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

impl Request {
    /// Checks the request rules (0005 rule 4: Q1, Q2) and returns every one it breaks.
    pub fn validate(&self) -> Result<(), Vec<RuleViolation>> {
        let mut violations = Vec::new();
        if self.envelope_version != ENVELOPE_VERSION {
            violations.push(RuleViolation::UnsupportedEnvelopeVersion {
                found: self.envelope_version,
            });
        }
        let mut seen = HashSet::new();
        for resource in &self.scope {
            if !seen.insert(resource) {
                violations.push(RuleViolation::DuplicateScopeEntry {
                    resource: resource.clone(),
                });
            }
        }
        into_result(violations)
    }

    /// Parses a request from JSON and validates it.
    pub fn from_json(json: &str) -> Result<Self, EnvelopeError> {
        let request: Self = serde_json::from_str(json).map_err(EnvelopeError::Json)?;
        request.validate().map_err(EnvelopeError::Rules)?;
        Ok(request)
    }
}

impl OperationResult {
    /// The lowest version that has everything this result holds, which is the one it must say
    /// (decision 0017 rule 3).
    pub fn version_needed(&self) -> u32 {
        let cancelled = |error: &OperationError| error.code == ErrorCode::Cancelled;
        if self.errors.iter().any(cancelled) {
            CANCELLED_ENVELOPE_VERSION
        } else {
            ENVELOPE_VERSION
        }
    }

    /// Checks the result rules (0005 rule 4: R1–R13, and 0017 rule 3: R14) and returns every one it breaks.
    pub fn validate(&self) -> Result<(), Vec<RuleViolation>> {
        let mut violations = Vec::new();
        let errors = self.errors.len();
        let applied = self
            .changes
            .iter()
            .filter(|change| change.state.is_applied())
            .count();
        let any_in = |state: ChangeState| self.changes.iter().any(|change| change.state == state);

        // `applied` counts only changes known to be applied; `unknown` is not (is_applied).
        // R1–R3: the status agrees with the errors and the applied changes.
        match self.status {
            Status::Succeeded if errors > 0 => {
                violations.push(RuleViolation::SucceededWithErrors);
            }
            Status::Failed if errors == 0 || applied > 0 => {
                violations.push(RuleViolation::InconsistentFailure { errors, applied });
            }
            Status::PartiallyApplied if errors == 0 || applied == 0 => {
                violations.push(RuleViolation::InconsistentPartial { errors, applied });
            }
            _ => {}
        }
        // R4: a dry run applies nothing: every change is planned (so none applied or unknown).
        let all_planned = self
            .changes
            .iter()
            .all(|change| change.state == ChangeState::Planned);
        if self.dry_run && (!all_planned || self.revision_after.is_some()) {
            violations.push(RuleViolation::DryRunApplied);
        }
        // R5: a successful real run reports what happened, not what was planned.
        if !self.dry_run && self.status == Status::Succeeded && any_in(ChangeState::Planned) {
            violations.push(RuleViolation::SucceededWithPlannedChanges);
        }
        // R6: a new revision only with an acknowledgement.
        if self.revision_after.is_some() && self.acknowledgement == Acknowledgement::None {
            violations.push(RuleViolation::UnacknowledgedRevision);
        }
        // R7: verified means read back or tested, with evidence.
        if any_in(ChangeState::Verified)
            && self.acknowledgement != Acknowledgement::Readback
            && self.evidence_ids.is_empty()
        {
            violations.push(RuleViolation::VerifiedWithoutConfirmation);
        }
        // R8: each evidence ID once.
        let mut seen = HashSet::new();
        for id in &self.evidence_ids {
            if !seen.insert(id) {
                violations.push(RuleViolation::DuplicateEvidenceId { id: id.clone() });
            }
        }
        // R9: a stale revision stops the mutation, before or partway through.
        let stale = self
            .errors
            .iter()
            .any(|error| error.code == ErrorCode::StaleRevision);
        if stale && self.status == Status::Succeeded {
            violations.push(RuleViolation::StaleRevisionNotStopped);
        }
        // R10: an envelope version this build understands. R14: one that has all its codes.
        if !(ENVELOPE_VERSION..=CANCELLED_ENVELOPE_VERSION).contains(&self.envelope_version) {
            violations.push(RuleViolation::UnsupportedEnvelopeVersion {
                found: self.envelope_version,
            });
        } else if self.envelope_version < self.version_needed() {
            violations.push(RuleViolation::CancelledNeedsVersion2);
        }
        // R11: a new revision or an acknowledgement needs something applied to acknowledge.
        let acknowledged =
            self.revision_after.is_some() || self.acknowledgement != Acknowledgement::None;
        if acknowledged && (applied == 0 || self.dry_run) {
            violations.push(RuleViolation::AcknowledgedWithoutAppliedChange);
        }
        // R12: an unknown change is reported as a failure, with the error that caused it.
        let reported = matches!(self.status, Status::Failed | Status::PartiallyApplied);
        if any_in(ChangeState::Unknown) && (!reported || errors == 0) {
            violations.push(RuleViolation::UnreportedUnknownChange);
        }
        // R12: and no new revision while a change is unknown; the core keeps revision_before
        // and reads back first. The acknowledgement stays: another change may have been acked.
        if any_in(ChangeState::Unknown) && self.revision_after.is_some() {
            violations.push(RuleViolation::RevisionAfterWithUnknownChange);
        }
        // R13: evidence on a change is listed on the result too.
        for change in &self.changes {
            for id in &change.evidence_ids {
                if !self.evidence_ids.contains(id) {
                    violations.push(RuleViolation::UnlistedChangeEvidence { id: id.clone() });
                }
            }
        }
        into_result(violations)
    }

    /// Parses a result from JSON and validates it.
    pub fn from_json(json: &str) -> Result<Self, EnvelopeError> {
        let result: Self = serde_json::from_str(json).map_err(EnvelopeError::Json)?;
        result.validate().map_err(EnvelopeError::Rules)?;
        Ok(result)
    }
}

/// A valid request to change in each test.
#[cfg(test)]
fn valid_request() -> Request {
    serde_json::from_value(serde_json::json!({
        "envelope_version": 1,
        "project": "fixture-place",
        "session": "agent-a",
        "operation": { "name": "sync.write_script", "version": 1 },
        "scope": [
            { "kind": "file", "id": "src/a.luau" },
            { "kind": "file", "id": "src/b.luau" },
            { "kind": "studio_instance", "id": "src/a.luau" }
        ],
    }))
    .unwrap()
}

#[cfg(test)]
mod request {
    use super::*;

    #[test]
    fn valid_request_passes() {
        assert_eq!(valid_request().validate(), Ok(()));
    }

    #[test]
    fn q1_unsupported_envelope_version() {
        let mut request = valid_request();
        request.envelope_version = 2;
        assert_eq!(
            request.validate(),
            Err(vec![RuleViolation::UnsupportedEnvelopeVersion { found: 2 }])
        );
    }

    #[test]
    fn q2_duplicate_scope_entry() {
        let mut request = valid_request();
        let duplicate = request.scope[0].clone();
        request.scope.push(duplicate.clone());
        assert_eq!(
            request.validate(),
            Err(vec![RuleViolation::DuplicateScopeEntry {
                resource: duplicate
            }])
        );
    }

    #[test]
    fn every_broken_rule_is_reported() {
        let mut request = valid_request();
        request.envelope_version = 0;
        request.scope.push(request.scope[1].clone());
        let names: Vec<&str> = request
            .validate()
            .unwrap_err()
            .iter()
            .map(RuleViolation::name)
            .collect();
        assert_eq!(
            names,
            ["unsupported_envelope_version", "duplicate_scope_entry"]
        );
    }

    #[test]
    fn from_json_parses_then_validates() {
        let json = serde_json::to_string(&valid_request()).unwrap();
        assert_eq!(Request::from_json(&json).unwrap(), valid_request());

        let mut request = valid_request();
        request.envelope_version = 9;
        let json = serde_json::to_string(&request).unwrap();
        let err = Request::from_json(&json).unwrap_err();
        assert!(matches!(err, EnvelopeError::Rules(_)), "{err}");
        assert!(
            err.to_string().contains("unsupported_envelope_version"),
            "{err}"
        );

        let err = Request::from_json("{\"envelope_version\": 1}").unwrap_err();
        assert!(matches!(err, EnvelopeError::Json(_)), "{err}");
    }
}

#[cfg(test)]
mod result {
    use super::*;
    use crate::envelope::{Change, ChangeKind};
    use serde_json::json;

    /// A valid real run that succeeded: one change synced, acknowledged by the destination.
    fn succeeded() -> OperationResult {
        serde_json::from_value(json!({
            "envelope_version": 1,
            "operation": { "name": "sync.write_script", "version": 1 },
            "status": "succeeded",
            "revision_before": "r41",
            "revision_after": "r42",
            "acknowledgement": "destination",
            "changes": [
                { "resource": { "kind": "file", "id": "src/a.luau" }, "kind": "modified", "state": "synced" }
            ],
            "evidence_ids": ["ev-1"],
        }))
        .unwrap()
    }

    fn change(state: ChangeState) -> Change {
        Change {
            resource: serde_json::from_value(json!({ "kind": "file", "id": "src/b.luau" }))
                .unwrap(),
            kind: ChangeKind::Created,
            state,
            evidence_ids: Vec::new(),
        }
    }

    fn error(code: ErrorCode) -> OperationError {
        OperationError {
            code,
            message: "test".to_string(),
            resource: None,
            details: None,
            retriable: false,
        }
    }

    /// Asserts that `result` breaks exactly `expected`.
    fn assert_breaks(result: &OperationResult, expected: RuleViolation) {
        assert_eq!(result.validate(), Err(vec![expected]));
    }

    #[test]
    fn r13_a_changes_evidence_is_listed_on_the_result() {
        let mut result = succeeded();
        result.changes[0].evidence_ids = vec![EvidenceId::parse("ev-2").unwrap()];
        assert_breaks(
            &result,
            RuleViolation::UnlistedChangeEvidence {
                id: EvidenceId::parse("ev-2").unwrap(),
            },
        );
        result.changes[0].evidence_ids = vec![EvidenceId::parse("ev-1").unwrap()];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn a_change_without_evidence_reads_as_before() {
        let json =
            r#"{"resource":{"kind":"file","id":"src/a.luau"},"kind":"modified","state":"synced"}"#;
        let change: Change = serde_json::from_str(json).unwrap();
        assert!(change.evidence_ids.is_empty());
        assert!(
            !serde_json::to_string(&change)
                .unwrap()
                .contains("evidence_ids")
        );
    }

    // Valid results, one per status, plus a dry run.

    #[test]
    fn valid_succeeded() {
        assert_eq!(succeeded().validate(), Ok(()));
    }

    #[test]
    fn valid_dry_run() {
        let mut result = succeeded();
        result.dry_run = true;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Planned)];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn valid_partially_applied() {
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        result.changes.push(change(ChangeState::Planned));
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn valid_failed_stale_revision() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Planned)];
        result.errors = vec![error(ErrorCode::StaleRevision)];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn valid_verified_with_readback() {
        let mut result = succeeded();
        result.acknowledgement = Acknowledgement::Readback;
        result.changes = vec![change(ChangeState::Verified)];
        assert_eq!(result.validate(), Ok(()));
    }

    // One failing case per rule, each breaking only that rule.

    #[test]
    fn r1_succeeded_with_errors() {
        let mut result = succeeded();
        result.errors = vec![error(ErrorCode::Internal)];
        assert_breaks(&result, RuleViolation::SucceededWithErrors);
    }

    #[test]
    fn r2_failed_without_errors() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes.clear();
        assert_breaks(
            &result,
            RuleViolation::InconsistentFailure {
                errors: 0,
                applied: 0,
            },
        );
    }

    #[test]
    fn r2_failed_with_applied_change() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.errors = vec![error(ErrorCode::NotConnected)];
        assert_breaks(
            &result,
            RuleViolation::InconsistentFailure {
                errors: 1,
                applied: 1,
            },
        );
    }

    #[test]
    fn r3_partial_without_errors() {
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        assert_breaks(
            &result,
            RuleViolation::InconsistentPartial {
                errors: 0,
                applied: 1,
            },
        );
    }

    #[test]
    fn r3_partial_without_applied_change() {
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Planned)];
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_breaks(
            &result,
            RuleViolation::InconsistentPartial {
                errors: 1,
                applied: 0,
            },
        );
    }

    #[test]
    fn r4_dry_run_with_applied_change() {
        let mut result = succeeded();
        result.dry_run = true;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        assert_breaks(&result, RuleViolation::DryRunApplied);
    }

    #[test]
    fn r4_dry_run_with_revision_after() {
        let mut result = succeeded();
        result.dry_run = true;
        result.changes = vec![change(ChangeState::Planned)];
        // A dry run's revision_after always breaks R11 too: with acknowledgement `none` it
        // would break R6 instead.
        assert_eq!(
            result.validate(),
            Err(vec![
                RuleViolation::DryRunApplied,
                RuleViolation::AcknowledgedWithoutAppliedChange,
            ])
        );
    }

    #[test]
    fn r5_succeeded_with_planned_change() {
        let mut result = succeeded();
        result.changes.push(change(ChangeState::Planned));
        assert_breaks(&result, RuleViolation::SucceededWithPlannedChanges);
    }

    #[test]
    fn r6_unacknowledged_revision() {
        let mut result = succeeded();
        result.acknowledgement = Acknowledgement::None;
        assert_breaks(&result, RuleViolation::UnacknowledgedRevision);
    }

    #[test]
    fn valid_verified_by_a_test_with_evidence() {
        // Confirmed by a scenario test: a destination acknowledgement and the test's evidence.
        let mut result = succeeded();
        result.changes = vec![change(ChangeState::Verified)];
        assert!(!result.evidence_ids.is_empty());
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn r7_verified_without_confirmation() {
        let mut result = succeeded();
        result.changes = vec![change(ChangeState::Verified)];
        result.evidence_ids.clear();
        assert_breaks(&result, RuleViolation::VerifiedWithoutConfirmation);
    }

    #[test]
    fn r8_duplicate_evidence_id() {
        let mut result = succeeded();
        let id = result.evidence_ids[0].clone();
        result.evidence_ids.push(id.clone());
        assert_breaks(&result, RuleViolation::DuplicateEvidenceId { id });
    }

    #[test]
    fn valid_partially_applied_stale_revision() {
        // The revision moved after the first write: what landed is applied, the rest planned.
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        result.changes.push(change(ChangeState::Planned));
        result.errors = vec![error(ErrorCode::StaleRevision)];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn r9_stale_revision_not_stopped() {
        let mut result = succeeded();
        result.errors = vec![error(ErrorCode::StaleRevision)];
        // A succeeded result with any error breaks R1 as well.
        assert_eq!(
            result.validate(),
            Err(vec![
                RuleViolation::SucceededWithErrors,
                RuleViolation::StaleRevisionNotStopped,
            ])
        );
    }

    #[test]
    fn r10_unsupported_envelope_version() {
        let mut result = succeeded();
        result.envelope_version = 3;
        assert_breaks(
            &result,
            RuleViolation::UnsupportedEnvelopeVersion { found: 3 },
        );
    }

    #[test]
    fn r11_failed_with_revision_after() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.changes = vec![change(ChangeState::Planned)];
        result.errors = vec![error(ErrorCode::NotConnected)];
        assert_breaks(&result, RuleViolation::AcknowledgedWithoutAppliedChange);
    }

    #[test]
    fn r11_succeeded_without_changes_but_revision_after() {
        let mut result = succeeded();
        result.changes.clear();
        assert_breaks(&result, RuleViolation::AcknowledgedWithoutAppliedChange);
    }

    #[test]
    fn r11_acknowledgement_without_applied_change() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.changes.clear();
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_breaks(&result, RuleViolation::AcknowledgedWithoutAppliedChange);
    }

    #[test]
    fn r11_dry_run_with_acknowledgement() {
        let mut result = succeeded();
        result.dry_run = true;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::Readback;
        result.changes = vec![change(ChangeState::Planned)];
        assert_breaks(&result, RuleViolation::AcknowledgedWithoutAppliedChange);
    }

    #[test]
    fn valid_read_only_without_acknowledgement() {
        let mut result = succeeded();
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes.clear();
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn unknown_is_never_applied() {
        assert!(!ChangeState::Unknown.is_applied());
        assert!(!ChangeState::Planned.is_applied());
        for state in [
            ChangeState::Written,
            ChangeState::Synced,
            ChangeState::Integrated,
            ChangeState::Verified,
        ] {
            assert!(state.is_applied(), "{state:?}");
        }
    }

    #[test]
    fn valid_failed_timeout_with_unknown_change() {
        // Timed out after sending the write: the daemon can't tell whether it landed.
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Unknown)];
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn valid_partially_applied_with_written_unknown_and_planned() {
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![
            change(ChangeState::Written),
            change(ChangeState::Unknown),
            change(ChangeState::Planned),
        ];
        result.errors = vec![error(ErrorCode::NotConnected)];
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn r2_failed_with_unknown_change_but_no_errors() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Unknown)];
        assert_eq!(
            result.validate(),
            Err(vec![
                RuleViolation::InconsistentFailure {
                    errors: 0,
                    applied: 0,
                },
                RuleViolation::UnreportedUnknownChange,
            ])
        );
    }

    #[test]
    fn r3_partial_with_only_unknown_and_planned() {
        // Nothing is known to be applied, so this is `failed`, not `partially_applied`.
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Unknown), change(ChangeState::Planned)];
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_breaks(
            &result,
            RuleViolation::InconsistentPartial {
                errors: 1,
                applied: 0,
            },
        );
    }

    #[test]
    fn r4_dry_run_with_unknown_change() {
        let mut result = succeeded();
        result.dry_run = true;
        result.status = Status::Failed;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes = vec![change(ChangeState::Unknown)];
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_breaks(&result, RuleViolation::DryRunApplied);
    }

    #[test]
    fn r11_unknown_change_does_not_count_as_applied() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.changes = vec![change(ChangeState::Unknown)];
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_breaks(&result, RuleViolation::AcknowledgedWithoutAppliedChange);
    }

    #[test]
    fn r12_succeeded_with_unknown_change() {
        let mut result = succeeded();
        result.revision_after = None;
        result.changes.push(change(ChangeState::Unknown));
        assert_breaks(&result, RuleViolation::UnreportedUnknownChange);
    }

    #[test]
    fn r12_unknown_change_with_revision_after() {
        // Timed out on the second change: the first was acknowledged, the second may have
        // landed. The core can't name a new revision until it reads back.
        let mut result = succeeded();
        result.status = Status::PartiallyApplied;
        result.changes.push(change(ChangeState::Unknown));
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_eq!(result.acknowledgement, Acknowledgement::Destination);
        assert_eq!(result.revision_after.as_ref().unwrap().as_str(), "r42");
        assert_breaks(&result, RuleViolation::RevisionAfterWithUnknownChange);

        // The same result without revision_after passes, acknowledgement and all.
        result.revision_after = None;
        assert_eq!(result.validate(), Ok(()));
    }

    #[test]
    fn r14_only_version_2_has_cancelled() {
        let mut result = succeeded();
        result.status = Status::Failed;
        result.revision_after = None;
        result.acknowledgement = Acknowledgement::None;
        result.changes.clear();
        result.errors = vec![error(ErrorCode::Timeout)];
        assert_eq!((result.version_needed(), result.validate()), (1, Ok(())));
        result.errors.push(error(ErrorCode::Cancelled));
        assert_eq!(result.version_needed(), 2);
        assert_breaks(&result, RuleViolation::CancelledNeedsVersion2);
        result.envelope_version = 2;
        assert_eq!(result.validate(), Ok(()));
        result.envelope_version = 3;
        assert_breaks(
            &result,
            RuleViolation::UnsupportedEnvelopeVersion { found: 3 },
        );
    }

    #[test]
    fn from_json_refuses_an_inconsistent_result() {
        let mut result = succeeded();
        result.errors = vec![error(ErrorCode::Internal)];
        let json = serde_json::to_string(&result).unwrap();
        let err = OperationResult::from_json(&json).unwrap_err();
        assert!(err.to_string().contains("succeeded_with_errors"), "{err}");
    }
}
