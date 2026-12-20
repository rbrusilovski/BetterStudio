//! Requests and results survive JSON and back, with exactly decision 0005's field names.

use betterstudio_protocol::{
    Acknowledgement, Change, ChangeKind, ChangeState, ENVELOPE_VERSION, ErrorCode, EvidenceId,
    IdempotencyKey, Operation, OperationError, OperationName, OperationResult, OperationVersion,
    ProjectId, Request, ResourceId, ResourceKind, ResourceRef, Revision, SessionId, Status,
    Warning,
};
use serde_json::{Value, json};

fn operation() -> Operation {
    Operation {
        name: OperationName::parse("sync.write_script").unwrap(),
        version: OperationVersion::new(2).unwrap(),
    }
}

fn resource(id: &str) -> ResourceRef {
    ResourceRef {
        kind: ResourceKind::parse("file").unwrap(),
        id: ResourceId::parse(id).unwrap(),
    }
}

/// A request with every optional field set.
fn full_request() -> Request {
    Request {
        envelope_version: ENVELOPE_VERSION,
        project: ProjectId::parse("fixture-place").unwrap(),
        session: SessionId::parse("agent-a").unwrap(),
        operation: operation(),
        input: json!({ "path": "src/Server/Main.server.luau", "source": "print('hi')" }),
        expected_revision: Some(Revision::parse("r41").unwrap()),
        scope: vec![resource("src/Server/Main.server.luau")],
        dry_run: true,
        idempotency_key: Some(IdempotencyKey::parse("retry-7f3a").unwrap()),
    }
}

/// A result with every optional field set.
fn full_result() -> OperationResult {
    OperationResult {
        envelope_version: ENVELOPE_VERSION,
        operation: operation(),
        status: Status::PartiallyApplied,
        dry_run: false,
        revision_before: Some(Revision::parse("r41").unwrap()),
        revision_after: Some(Revision::parse("r42").unwrap()),
        acknowledgement: Acknowledgement::Readback,
        changes: vec![
            Change {
                resource: resource("src/Server/Main.server.luau"),
                kind: ChangeKind::Modified,
                state: ChangeState::Verified,
                evidence_ids: Vec::new(),
            },
            Change {
                resource: resource("src/Client/Ui.client.luau"),
                kind: ChangeKind::Created,
                state: ChangeState::Planned,
                evidence_ids: Vec::new(),
            },
        ],
        output: Some(json!({ "bytes_written": 12 })),
        warnings: vec![Warning {
            message: "Script Sync is slow to pick up new files".to_string(),
            resource: Some(resource("src/Server/Main.server.luau")),
        }],
        evidence_ids: vec![EvidenceId::parse("ev-0001").unwrap()],
        errors: vec![OperationError {
            code: ErrorCode::Timeout,
            message: "Studio did not answer within 30 s".to_string(),
            resource: Some(resource("src/Client/Ui.client.luau")),
            details: Some(json!({ "timeout_ms": 30000 })),
            retriable: true,
        }],
    }
}

fn sorted_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

#[test]
fn full_request_round_trips() {
    let request = full_request();
    let json = serde_json::to_string(&request).unwrap();
    let back: Request = serde_json::from_str(&json).unwrap();
    assert_eq!(back, request);
}

#[test]
fn full_result_round_trips() {
    let result = full_result();
    let json = serde_json::to_string(&result).unwrap();
    let back: OperationResult = serde_json::from_str(&json).unwrap();
    assert_eq!(back, result);
}

#[test]
fn field_names_match_decision_0005() {
    let request = serde_json::to_value(full_request()).unwrap();
    assert_eq!(
        sorted_keys(&request),
        [
            "dry_run",
            "envelope_version",
            "expected_revision",
            "idempotency_key",
            "input",
            "operation",
            "project",
            "scope",
            "session",
        ]
    );
    assert_eq!(sorted_keys(&request["operation"]), ["name", "version"]);
    assert_eq!(sorted_keys(&request["scope"][0]), ["id", "kind"]);

    let result = serde_json::to_value(full_result()).unwrap();
    assert_eq!(
        sorted_keys(&result),
        [
            "acknowledgement",
            "changes",
            "dry_run",
            "envelope_version",
            "errors",
            "evidence_ids",
            "operation",
            "output",
            "revision_after",
            "revision_before",
            "status",
            "warnings",
        ]
    );
    assert_eq!(
        sorted_keys(&result["changes"][0]),
        ["kind", "resource", "state"]
    );
    assert_eq!(sorted_keys(&result["warnings"][0]), ["message", "resource"]);
    assert_eq!(
        sorted_keys(&result["errors"][0]),
        ["code", "details", "message", "resource", "retriable"]
    );
    assert_eq!(result["status"], "partially_applied");
    assert_eq!(result["acknowledgement"], "readback");
    assert_eq!(result["errors"][0]["code"], "timeout");
}

#[test]
fn minimal_request_parses_with_defaults() {
    let request: Request = serde_json::from_value(json!({
        "envelope_version": 1,
        "project": "fixture-place",
        "session": "agent-a",
        "operation": { "name": "sync.status", "version": 1 },
    }))
    .unwrap();
    assert_eq!(request.input, json!({}));
    assert_eq!(request.expected_revision, None);
    assert!(request.scope.is_empty());
    assert!(!request.dry_run);
    assert_eq!(request.idempotency_key, None);
}

#[test]
fn request_with_unknown_field_fails() {
    let err = serde_json::from_value::<Request>(json!({
        "envelope_version": 1,
        "project": "fixture-place",
        "session": "agent-a",
        "operation": { "name": "sync.status", "version": 1 },
        "dryrun": true,
    }))
    .unwrap_err();
    assert!(err.to_string().contains("unknown field `dryrun`"), "{err}");
}

#[test]
fn result_with_unknown_field_parses() {
    let result: OperationResult = serde_json::from_value(json!({
        "envelope_version": 1,
        "operation": { "name": "sync.status", "version": 1 },
        "status": "succeeded",
        "added_in_a_later_version": { "anything": true },
    }))
    .unwrap();
    assert_eq!(result.status, Status::Succeeded);
    assert!(result.changes.is_empty());
    assert_eq!(result.acknowledgement, Acknowledgement::None);
}

#[test]
fn null_optional_fields_read_as_absent() {
    let request: Request = serde_json::from_value(json!({
        "envelope_version": 1,
        "project": "fixture-place",
        "session": "agent-a",
        "operation": { "name": "sync.status", "version": 1 },
        "expected_revision": null,
        "idempotency_key": null,
    }))
    .unwrap();
    assert_eq!(request.expected_revision, None);
    assert_eq!(request.idempotency_key, None);

    let result: OperationResult = serde_json::from_value(json!({
        "envelope_version": 1,
        "operation": { "name": "sync.status", "version": 1 },
        "status": "failed",
        "revision_before": null,
        "revision_after": null,
        "output": null,
        "warnings": [{ "message": "w", "resource": null }],
        "errors": [{
            "code": "not_connected",
            "message": "Studio is not running",
            "resource": null,
            "details": null,
        }],
    }))
    .unwrap();
    assert_eq!(result.revision_before, None);
    assert_eq!(result.revision_after, None);
    assert_eq!(result.output, None);
    assert_eq!(result.warnings[0].resource, None);
    assert_eq!(result.errors[0].resource, None);
    assert_eq!(result.errors[0].details, None);
    assert_eq!(result.validate(), Ok(()));
}

#[test]
fn integers_with_a_fraction_are_refused() {
    // The schema files accept `1.0` as an integer; the Rust types don't (0005, "What the schema
    // files don't check").
    let request = json!({
        "envelope_version": 1,
        "project": "fixture-place",
        "session": "agent-a",
        "operation": { "name": "sync.status", "version": 1 },
    });
    serde_json::from_value::<Request>(request.clone()).unwrap();
    for pointer in ["/envelope_version", "/operation/version"] {
        let mut bad = request.clone();
        *bad.pointer_mut(pointer).unwrap() = json!(1.0);
        assert!(
            Request::from_json(&bad.to_string()).is_err(),
            "{pointer}: 1.0 must be refused"
        );
    }
}

#[test]
fn empty_optional_result_fields_are_left_out() {
    let mut result = full_result();
    result.revision_before = None;
    result.revision_after = None;
    result.output = None;
    let value = serde_json::to_value(&result).unwrap();
    for field in ["revision_before", "revision_after", "output"] {
        assert!(
            value.get(field).is_none(),
            "{field} must be left out, not null"
        );
    }
}
