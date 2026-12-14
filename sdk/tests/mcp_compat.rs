//! The envelope schema files use the settings rmcp 3.13.0 uses for MCP tool schemas
//! (decision 0005 rule 9 and its MCP compatibility section), so 1.5's MCP tools and
//! `sdk/schemas/` can't drift apart.
//!
//! rmcp builds a tool's input schema with `SchemaSettings::draft2020_12()` and its output schema
//! with `SchemaSettings::draft2020_12().for_serialize()`, and requires an input schema's root to
//! be `"type": "object"`. These tests read the checked-in files, not the registry.

use std::fs;
use std::path::Path;

use serde_json::Value;

fn schema_file(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("schemas")
        .join(format!("{name}.schema.json"));
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn required(schema: &Value) -> Vec<&str> {
    schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect()
}

#[test]
fn mcp_compat_both_files_are_draft_2020_12_objects() {
    for name in ["request-envelope", "result-envelope"] {
        let schema = schema_file(name);
        assert_eq!(
            schema["$schema"], "https://json-schema.org/draft/2020-12/schema",
            "{name}"
        );
        // MCP requires a tool's input schema to have an object root; rmcp refuses any other.
        assert_eq!(schema["type"], "object", "{name}");
    }
}

#[test]
fn mcp_compat_request_schema_is_the_deserialize_shape() {
    // Without `for_serialize`, a field with `#[serde(default)]` may be left out, so it is not
    // required: `dry_run`, `input` and `scope` all have defaults.
    let schema = schema_file("request-envelope");
    assert_eq!(
        required(&schema),
        ["envelope_version", "project", "session", "operation"]
    );
    assert_eq!(schema["properties"]["dry_run"]["default"], false);
}

#[test]
fn mcp_compat_result_schema_is_the_serialize_shape() {
    // With `for_serialize`, a field with `#[serde(default)]` but no `skip_serializing_if` is
    // always written, so it is required; an `Option` field skipped when empty is not.
    let schema = schema_file("result-envelope");
    let required = required(&schema);
    for always_written in [
        "dry_run",
        "acknowledgement",
        "changes",
        "warnings",
        "evidence_ids",
        "errors",
    ] {
        assert!(
            required.contains(&always_written),
            "{always_written} must be required in the serialize shape: {required:?}"
        );
    }
    for skipped_when_empty in ["revision_before", "revision_after", "output"] {
        assert!(
            !required.contains(&skipped_when_empty),
            "{skipped_when_empty} must not be required: {required:?}"
        );
    }
}
