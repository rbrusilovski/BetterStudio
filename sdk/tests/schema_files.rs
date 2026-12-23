//! The checked-in schema files themselves accept and reject the golden examples in
//! `sdk/protocol/examples/`, using a general JSON Schema validator that knows nothing about the
//! Rust types (decision 0005, "What the schema files don't check").
//!
//! The files are read from disk, not from the registry, so this tests what a TypeScript or
//! Python tool would read.

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::channel::{Cancel, ControlHello, Hello, HelloReply};
use betterstudio_protocol::{
    EvidenceId, EvidenceRecord, IdempotencyKey, OperationName, OperationResult, ProjectId, Request,
    ResourceId, ResourceKind, Revision, SessionId,
};
use jsonschema::Validator;
use serde_json::{Value, json};

/// Who catches an invalid example.
#[derive(Debug, PartialEq)]
enum Caught {
    /// The schema file rejects it, and every error is at this instance path (a JSON Pointer,
    /// `""` for the root) and comes from this keyword, so an example that fails for some other
    /// reason is caught.
    Schema(&'static str, &'static str),
    /// The schema can't express the rule: the file passes the schema, and only the Rust
    /// `validate` rejects it.
    RustOnly,
}

use Caught::{RustOnly, Schema};

/// Every invalid example and who catches it. Keep the `RustOnly` rows in step with 0005's
/// "What the schema files don't check".
const INVALID: &[(&str, Caught)] = &[
    (
        "request-unknown-field.invalid.json",
        Schema("", "additionalProperties"),
    ),
    (
        "request-bad-operation-name.invalid.json",
        Schema("/operation/name", "pattern"),
    ),
    (
        "request-zero-operation-version.invalid.json",
        Schema("/operation/version", "minimum"),
    ),
    (
        "request-bad-project-id.invalid.json",
        Schema("/project", "pattern"),
    ),
    (
        "request-missing-session.invalid.json",
        Schema("", "required"),
    ),
    (
        "request-duplicate-scope.invalid.json",
        Schema("/scope", "uniqueItems"),
    ),
    (
        "request-unsupported-envelope-version.invalid.json",
        RustOnly,
    ),
    ("result-succeeded-with-errors.invalid.json", RustOnly),
    ("result-failed-without-errors.invalid.json", RustOnly),
    ("result-failed-with-applied-change.invalid.json", RustOnly),
    ("result-partial-without-errors.invalid.json", RustOnly),
    (
        "result-partial-without-applied-change.invalid.json",
        RustOnly,
    ),
    ("result-dry-run-applied.invalid.json", RustOnly),
    ("result-dry-run-with-revision-after.invalid.json", RustOnly),
    (
        "result-succeeded-with-planned-change.invalid.json",
        RustOnly,
    ),
    ("result-unacknowledged-revision.invalid.json", RustOnly),
    (
        "result-verified-without-confirmation.invalid.json",
        RustOnly,
    ),
    (
        "result-duplicate-evidence-id.invalid.json",
        Schema("/evidence_ids", "uniqueItems"),
    ),
    ("result-stale-revision-not-stopped.invalid.json", RustOnly),
    ("result-unsupported-envelope-version.invalid.json", RustOnly),
    ("result-failed-with-revision-after.invalid.json", RustOnly),
    ("result-dry-run-acknowledged.invalid.json", RustOnly),
    (
        "result-succeeded-with-unknown-change.invalid.json",
        RustOnly,
    ),
    ("result-unknown-with-revision-after.invalid.json", RustOnly),
    (
        "result-unknown-status.invalid.json",
        Schema("/status", "oneOf"),
    ),
    ("result-change-evidence-not-listed.invalid.json", RustOnly),
    ("result-cancelled-in-version-1.invalid.json", RustOnly),
    (
        "channel-cancel-unknown-field.invalid.json",
        Schema("", "additionalProperties"),
    ),
    (
        "evidence-record-pass-with-failed-check.invalid.json",
        RustOnly,
    ),
    (
        "channel-hello-unknown-field.invalid.json",
        Schema("", "additionalProperties"),
    ),
    (
        "channel-hello-missing-project-root.invalid.json",
        Schema("", "required"),
    ),
    (
        "channel-hello-not-hello.invalid.json",
        Schema("/type", "oneOf"),
    ),
    (
        "channel-hello-bad-access.invalid.json",
        Schema("/access", "oneOf"),
    ),
    (
        "channel-hello-duplicate-scope.invalid.json",
        Schema("/scope", "uniqueItems"),
    ),
    ("channel-hello-unsupported-version.invalid.json", RustOnly),
    (
        "channel-control-hello-with-project-root.invalid.json",
        Schema("", "additionalProperties"),
    ),
    (
        "channel-welcome-control-welcome-missing-connection.invalid.json",
        Schema("", "oneOf"),
    ),
    (
        "channel-welcome-missing-session.invalid.json",
        Schema("", "oneOf"),
    ),
    (
        "channel-welcome-unknown-type.invalid.json",
        Schema("", "oneOf"),
    ),
];

fn sdk_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_json(path: &Path) -> Value {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// The schema file `sdk/schemas/<name>.schema.json`, as JSON.
fn schema_file(name: &str) -> Value {
    read_json(
        &sdk_dir()
            .join("schemas")
            .join(format!("{name}.schema.json")),
    )
}

fn validator(schema: &Value) -> Validator {
    jsonschema::validator_for(schema).unwrap_or_else(|err| panic!("schema doesn't compile: {err}"))
}

/// The examples, sorted by file name.
fn examples() -> Vec<(String, Value)> {
    let dir = sdk_dir().join("protocol").join("examples");
    let mut files: Vec<(String, Value)> = fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()))
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            (name, read_json(&path))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// Whether the Rust types and rules accept `example`.
fn rust_accepts(name: &str, example: &Value) -> bool {
    let json = example.to_string();
    if name.starts_with("request-") {
        Request::from_json(&json).is_ok()
    } else if name.starts_with("evidence-record-") {
        serde_json::from_str::<EvidenceRecord>(&json).is_ok_and(|record| record.validate().is_ok())
    } else if name.starts_with("channel-hello-") {
        Hello::from_json(&json).is_ok()
    } else if name.starts_with("channel-control-hello-") {
        ControlHello::from_json(&json).is_ok()
    } else if name.starts_with("channel-cancel") {
        Cancel::is(json.as_bytes())
    } else if name.starts_with("channel-welcome-") {
        HelloReply::from_json(&json).is_ok()
    } else {
        OperationResult::from_json(&json).is_ok()
    }
}

#[test]
fn schema_files_accept_and_reject_the_examples() {
    let request = validator(&schema_file("request-envelope"));
    let result = validator(&schema_file("result-envelope"));
    let evidence = validator(&schema_file("evidence-record"));
    let hello = validator(&schema_file("channel-hello"));
    let control_hello = validator(&schema_file("channel-control-hello"));
    let cancel = validator(&schema_file("channel-cancel"));
    let welcome = validator(&schema_file("channel-welcome"));
    let (mut valid, mut by_schema, mut rust_only) = (0, 0, 0);

    for (name, example) in examples() {
        let schema = if name.starts_with("request-") {
            &request
        } else if name.starts_with("result-") {
            &result
        } else if name.starts_with("evidence-record-") {
            &evidence
        } else if name.starts_with("channel-hello-") {
            &hello
        } else if name.starts_with("channel-control-hello-") {
            &control_hello
        } else if name.starts_with("channel-cancel") {
            &cancel
        } else if name.starts_with("channel-welcome-") {
            &welcome
        } else {
            panic!(
                "{name}: example names start with request-, result-, evidence-record-, \
                 channel-hello-, channel-control-hello-, channel-cancel or channel-welcome-"
            );
        };
        let schema_errors: Vec<(String, String, String)> = schema
            .iter_errors(&example)
            .map(|err| {
                (
                    err.instance_path().as_str().to_string(),
                    err.schema_path().as_str().to_string(),
                    err.to_string(),
                )
            })
            .collect();

        if name.ends_with(".valid.json") {
            assert!(
                schema_errors.is_empty(),
                "{name} must pass its schema: {schema_errors:#?}"
            );
            valid += 1;
            continue;
        }
        let (_, caught) = INVALID
            .iter()
            .find(|(listed, _)| *listed == name)
            .unwrap_or_else(|| panic!("{name} is not listed in INVALID"));
        match caught {
            Schema(at, keyword) => {
                assert!(!schema_errors.is_empty(), "{name} must fail its schema");
                for (instance_path, schema_path, message) in &schema_errors {
                    assert!(
                        instance_path == at && schema_path.ends_with(&format!("/{keyword}")),
                        "{name} must fail only at {at:?} by {keyword:?}, but also fails at \
                         {instance_path:?} by {schema_path:?}: {message}"
                    );
                }
                by_schema += 1;
            }
            RustOnly => {
                assert!(
                    schema_errors.is_empty(),
                    "{name} is marked RustOnly but fails its schema, so mark it Schema: \
                     {schema_errors:#?}"
                );
                assert!(
                    !rust_accepts(&name, &example),
                    "{name} must fail the Rust validate"
                );
                rust_only += 1;
            }
        }
    }

    println!("{valid} valid, {by_schema} rejected by schema, {rust_only} rust-only");
    assert!(valid >= 6, "only {valid} valid examples");
    assert!(
        by_schema >= 3,
        "only {by_schema} examples rejected by a schema"
    );
    assert_eq!(
        by_schema + rust_only,
        INVALID.len(),
        "INVALID lists a file that doesn't exist"
    );
}

/// Asserts that the schema file's definition of `def` and the Rust type agree on every sample.
fn assert_def_agrees(schema: &Value, def: &str, rust: fn(&str) -> bool, samples: &[&str]) {
    let mut sub = schema["$defs"][def].clone();
    assert!(sub.is_object(), "no $defs/{def}");
    sub["$schema"] = schema["$schema"].clone();
    let validator = validator(&sub);
    for sample in samples {
        let by_schema = validator.is_valid(&json!(sample));
        assert_eq!(
            by_schema,
            rust(sample),
            "{def} {sample:?}: schema says {by_schema}, Rust disagrees"
        );
    }
}

#[test]
fn id_patterns_in_the_files_agree_with_the_rust_types() {
    let request = schema_file("request-envelope");
    let result = schema_file("result-envelope");
    let long_64 = "a".repeat(64);
    let long_65 = "a".repeat(65);
    let long_128 = "a".repeat(128);
    let long_129 = "a".repeat(129);
    let long_256 = "x".repeat(256);
    let long_257 = "x".repeat(257);
    let long_1024 = "x".repeat(1024);
    let long_1025 = "x".repeat(1025);
    // Multi-byte at the limits: JSON Schema counts characters, not bytes or UTF-16 units.
    let accented_256 = "é".repeat(256);
    let emoji_256 = "😀".repeat(256);
    let emoji_257 = "😀".repeat(257);
    let emoji_1024 = "😀".repeat(1024);
    let emoji_1025 = "😀".repeat(1025);
    let names_128 = format!("a.{}", "b".repeat(126));
    let simple_ids = [
        "proj-1",
        "0f8e1c2a-9b7d-4e3f-8a1b-2c3d4e5f6a7b",
        "a_b",
        &long_128,
        "",
        // Python's `$` would accept these before the trailing newline.
        "proj\n",
        "proj\r\n",
        "😀",
        "a😀",
        "-lead",
        "_lead",
        "dot.ted",
        "has space",
        "é",
        &long_129,
    ];
    let names = [
        "sync.status",
        "animation.contact_analysis",
        "a.b.c",
        &names_128,
        "",
        "sync",
        "Sync.Status",
        "sync..status",
        ".sync",
        "sync.",
        "sync.2fast",
        "sync.status\n",
        "sync.státus",
        &long_129,
    ];
    let kinds = [
        "file",
        "studio_instance",
        &long_64,
        "",
        "File",
        "2d",
        "a-b",
        "a.b",
        "file\n",
        "fïle",
        &long_65,
    ];
    let opaque = [
        "r1",
        "git:3f2a9c",
        "studio 42 / place 7",
        "é∑",
        "",
        "line\nbreak",
        "nul\0",
        "del\u{7f}",
        "c1\u{85}",
        "\u{a0}nbsp is fine",
        // Invisible formatting characters (decision 0005 rule 6).
        "r\u{202E}1",
        "r\u{200B}1",
        "r\u{2028}1",
        "r\u{2029}1",
        "\u{FEFF}r1",
        "r1\u{E0001}",
        "r1😀",
        "r1\n",
        "r1\r\n",
        &long_256,
        &long_257,
        &long_1024,
        &long_1025,
        &accented_256,
        &emoji_256,
        &emoji_257,
        &emoji_1024,
        &emoji_1025,
    ];

    assert_def_agrees(
        &request,
        "ProjectId",
        |v| ProjectId::parse(v).is_ok(),
        &simple_ids,
    );
    assert_def_agrees(
        &request,
        "SessionId",
        |v| SessionId::parse(v).is_ok(),
        &simple_ids,
    );
    assert_def_agrees(
        &request,
        "IdempotencyKey",
        |v| IdempotencyKey::parse(v).is_ok(),
        &simple_ids,
    );
    assert_def_agrees(
        &result,
        "EvidenceId",
        |v| EvidenceId::parse(v).is_ok(),
        &simple_ids,
    );
    assert_def_agrees(
        &request,
        "OperationName",
        |v| OperationName::parse(v).is_ok(),
        &names,
    );
    assert_def_agrees(
        &request,
        "ResourceKind",
        |v| ResourceKind::parse(v).is_ok(),
        &kinds,
    );
    assert_def_agrees(
        &request,
        "Revision",
        |v| Revision::parse(v).is_ok(),
        &opaque,
    );
    assert_def_agrees(
        &request,
        "ResourceId",
        |v| ResourceId::parse(v).is_ok(),
        &opaque,
    );

    // The edges of every range an opaque ID excludes, and the allowed neighbour on each side.
    // Written out here, not taken from the Rust table, so the test also checks the table.
    let edges = opaque_edge_samples();
    let edges: Vec<&str> = edges.iter().map(|(sample, _)| sample.as_str()).collect();
    for (sample, allowed) in opaque_edge_samples() {
        assert_eq!(
            Revision::parse(sample.as_str()).is_ok(),
            allowed,
            "Revision {sample:?}"
        );
    }
    assert_def_agrees(&request, "Revision", |v| Revision::parse(v).is_ok(), &edges);
    assert_def_agrees(
        &request,
        "ResourceId",
        |v| ResourceId::parse(v).is_ok(),
        &edges,
    );
}

/// The ranges an opaque ID must not contain (decision 0005 rule 6): control characters, every
/// Unicode 15.1 category Cf character (from Python 3.13's `unicodedata`), U+2028 and U+2029.
const OPAQUE_EXCLUDED_RANGES: &[(u32, u32)] = &[
    (0x0000, 0x001F),
    (0x007F, 0x009F),
    (0x00AD, 0x00AD),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x2028, 0x2029),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
];

/// For each excluded range: its first and last code point, and the code point just before and
/// just after it, each inside `"r…1"`, with whether an opaque ID allows it.
fn opaque_edge_samples() -> Vec<(String, bool)> {
    let excluded = |cp: u32| {
        OPAQUE_EXCLUDED_RANGES
            .iter()
            .any(|&(first, last)| (first..=last).contains(&cp))
    };
    let mut samples = Vec::new();
    for &(first, last) in OPAQUE_EXCLUDED_RANGES {
        let neighbours = [first.checked_sub(1), Some(last + 1)];
        for cp in [Some(first), Some(last)].into_iter().chain(neighbours) {
            if let Some(c) = cp.and_then(char::from_u32) {
                samples.push((format!("r{c}1"), !excluded(u32::from(c))));
            }
        }
    }
    samples
}
