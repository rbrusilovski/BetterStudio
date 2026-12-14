//! The envelope rules the types alone can't enforce (decision 0005 rules 4 and 11).
//!
//! [`Request::validate`] and [`OperationResult::validate`] report every broken rule as a named
//! [`RuleViolation`]. [`Request::from_json`] and [`OperationResult::from_json`] parse and then
//! validate, so code that receives an envelope gets a named reason instead of a silently wrong
//! value.

use std::collections::HashSet;
use std::fmt;

use crate::envelope::{ENVELOPE_VERSION, OperationResult, Request, ResourceRef};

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
}

impl RuleViolation {
    /// The rule's stable snake_case name, for logs, tests and error details.
    pub fn name(&self) -> &'static str {
        match self {
            RuleViolation::UnsupportedEnvelopeVersion { .. } => "unsupported_envelope_version",
            RuleViolation::DuplicateScopeEntry { .. } => "duplicate_scope_entry",
        }
    }
}

impl fmt::Display for RuleViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.name())?;
        match self {
            RuleViolation::UnsupportedEnvelopeVersion { found } => write!(
                f,
                "envelope_version {found} is not supported; this build supports {ENVELOPE_VERSION}"
            ),
            RuleViolation::DuplicateScopeEntry { resource } => write!(
                f,
                "scope lists {} {} more than once",
                resource.kind, resource.id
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
    /// Checks the result rules (0005 rule 4: R1–R10) and returns every one it breaks.
    pub fn validate(&self) -> Result<(), Vec<RuleViolation>> {
        let mut violations = Vec::new();
        if self.envelope_version != ENVELOPE_VERSION {
            violations.push(RuleViolation::UnsupportedEnvelopeVersion {
                found: self.envelope_version,
            });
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
