//! JSON Schema files generated from Rust types (decision 0003 rule 5, decision 0004 rule 4).
//!
//! The Rust types are the single source of truth. `gen-schemas` writes one
//! `<name>.schema.json` file per registry entry into `sdk/schemas/`, and the
//! `schemas_up_to_date` test fails while those files differ from what the types produce.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use betterstudio_protocol::channel::{Cancel, ControlHello, Hello, HelloReply};
use betterstudio_protocol::{
    ConflictReport, EvidenceRecord, OperationDescriptor, OperationList, OperationResult,
    ProjectFile, Request, StudioChoice, SyncFile,
};

use crate::frontdoor::reports::{
    ConnectReport, DaemonReport, DoctorReport, ErrorReport, KnowledgeLeaksReport, KnowledgeReport,
    SkillCheckReport, SkillsIndexReport, SyncMapReport,
};

/// File name suffix of every generated schema file.
pub const SCHEMA_SUFFIX: &str = ".schema.json";

/// One published schema: its file name stem and the schema itself (decision 0004 rule 4,
/// shape settled by decision 0005).
pub struct SchemaEntry {
    /// Lowercase kebab-case; the file is `<name>.schema.json`.
    pub name: &'static str,
    /// The type's JSON Schema, made with [`input_schema`] for what BetterStudio reads or
    /// [`output_schema`] for what it writes, so the file matches what MCP clients see.
    pub schema: schemars::Schema,
}

/// Every type whose JSON Schema is published in `sdk/schemas/`: the request and result envelope
/// (spec §13.3, decision 0005), the project identity file (decision 0006 rule 6), the operation
/// descriptor (decision 0006 rule 9), the channel's handshake frames (decision 0006 rule 4) and
/// its `cancel` (decision 0017), the
/// remembered Studio and the front doors' `--json` objects (decision 0008 rules 5, 8 and 9), and
/// the declared sync mapping and `sync map`'s report (decision 0009 rules 3 and 13), and the
/// report of `skills check` (decision 0019), and the
/// conflict report in every `stale_revision` error's `details` (decision 0010 rule 1), and the
/// evidence record (decision 0012 rule 2).
pub fn registry() -> Vec<SchemaEntry> {
    vec![
        SchemaEntry {
            name: "request-envelope",
            schema: input_schema::<Request>(),
        },
        SchemaEntry {
            name: "result-envelope",
            schema: output_schema::<OperationResult>(),
        },
        // Read by the daemon, so the schema says what it accepts.
        SchemaEntry {
            name: "project-file",
            schema: input_schema::<ProjectFile>(),
        },
        // Written by the daemon when it lists operations.
        SchemaEntry {
            name: "operation-descriptor",
            schema: output_schema::<OperationDescriptor>(),
        },
        // The first frame a client sends; read by the daemon.
        SchemaEntry {
            name: "channel-hello",
            schema: input_schema::<Hello>(),
        },
        // The first frame of a control connection (no project, only `daemon.*` operations); read
        // by the daemon.
        SchemaEntry {
            name: "channel-control-hello",
            schema: input_schema::<ControlHello>(),
        },
        // What a client sends to cancel a tool's run (decision 0017); read by the daemon.
        SchemaEntry {
            name: "channel-cancel",
            schema: input_schema::<Cancel>(),
        },
        // The daemon's answer: `welcome`, or its other variants `control_welcome` and `refused`.
        SchemaEntry {
            name: "channel-welcome",
            schema: output_schema::<HelloReply>(),
        },
        // `.betterstudio/studio.json`: written by `betterstudio connect`, read by both front
        // doors, so the schema says what they accept.
        SchemaEntry {
            name: "studio-choice",
            schema: input_schema::<StudioChoice>(),
        },
        // `.betterstudio/sync.json`: written by `betterstudio sync map`, read by the daemon's
        // filesystem adapter, so the schema says what it accepts (decision 0009 rule 3).
        SchemaEntry {
            name: "sync-mapping",
            schema: input_schema::<SyncFile>(),
        },
        // `daemon.operations`' output, and what `betterstudio op list --json` prints.
        SchemaEntry {
            name: "operation-list",
            schema: output_schema::<OperationList>(),
        },
        // What `betterstudio doctor --json` prints.
        SchemaEntry {
            name: "doctor-report",
            schema: output_schema::<DoctorReport>(),
        },
        // What `betterstudio connect --json` prints.
        SchemaEntry {
            name: "connect-report",
            schema: output_schema::<ConnectReport>(),
        },
        // What `betterstudio daemon start|stop|status --json` prints.
        SchemaEntry {
            name: "daemon-report",
            schema: output_schema::<DaemonReport>(),
        },
        // What `betterstudio sync map --json` prints.
        SchemaEntry {
            name: "sync-map-report",
            schema: output_schema::<SyncMapReport>(),
        },
        // What `betterstudio knowledge status|fetch|remove-engine-data --json` prints.
        SchemaEntry {
            name: "knowledge-report",
            schema: output_schema::<KnowledgeReport>(),
        },
        // What `betterstudio knowledge leaks --json` prints.
        SchemaEntry {
            name: "knowledge-leaks-report",
            schema: output_schema::<KnowledgeLeaksReport>(),
        },
        // What `betterstudio skills check --json` prints.
        SchemaEntry {
            name: "skill-check-report",
            schema: output_schema::<SkillCheckReport>(),
        },
        // What `betterstudio skills index --json` prints.
        SchemaEntry {
            name: "skills-index-report",
            schema: output_schema::<SkillsIndexReport>(),
        },
        // The `details` of every `stale_revision` error (decision 0010 rules 1–5), written by
        // the daemon.
        SchemaEntry {
            name: "conflict-report",
            schema: output_schema::<ConflictReport>(),
        },
        // One evidence record (decision 0012 rule 2), written by the daemon.
        SchemaEntry {
            name: "evidence-record",
            schema: output_schema::<EvidenceRecord>(),
        },
        // What a `betterstudio` command prints with `--json` when it fails before it has
        // anything else to print.
        SchemaEntry {
            name: "front-door-error",
            schema: output_schema::<ErrorReport>(),
        },
    ]
}

/// The schema settings live beside the types in `betterstudio-protocol`, so the core's operation
/// registry uses the same ones (decision 0006 rule 9).
pub use betterstudio_protocol::schema::{input_schema, output_schema};

/// Renders entries as file name → contents: pretty-printed JSON with LF line endings and
/// exactly one trailing newline, so the files compare equal on every OS. Characters outside the
/// Basic Multilingual Plane are written as JSON `\uXXXX\uXXXX` escapes (see `escape_astral`).
pub fn render(entries: &[SchemaEntry]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|entry| {
            // Sort every object's keys first. Without serde_json's `preserve_order` feature its
            // maps are sorted anyway, but Cargo can switch that feature on for one build (say
            // `cargo test --workspace`) and not another (`cargo run --bin gen-schemas`), and the
            // two would then write different files. Printing through `Schema` keeps schemars'
            // readable order for keywords such as `title` and `type`.
            let mut value = entry.schema.clone().to_value();
            value.sort_all_objects();
            let schema =
                schemars::Schema::try_from(value).expect("sorting keys keeps a valid schema");
            let json = serde_json::to_string_pretty(&schema)
                .expect("a JSON Schema value always serializes");
            (
                format!("{}{SCHEMA_SUFFIX}", entry.name),
                escape_astral(&json) + "\n",
            )
        })
        .collect()
}

/// Rewrites every character above U+FFFF as a JSON UTF-16 escape pair, which reads back as the
/// same character. Opaque ID patterns (decision 0005 rule 6) hold astral characters literally,
/// because no escape for them means the same in Rust, Python and ECMAScript regular expressions;
/// some of those are invisible tag characters, and the escape keeps them visible in the file.
/// Outside strings, JSON is ASCII, so this only touches string contents.
fn escape_astral(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if u32::from(c) <= 0xFFFF {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// Reads every `*.schema.json` file in `dir` byte for byte, so a copy saved with CRLF line
/// endings, a byte-order mark or another encoding reads as stale instead of failing. A folder
/// that doesn't exist reads as empty, so [`diff`] reports every expected file as missing.
pub fn read_dir(dir: &Path) -> io::Result<BTreeMap<String, Vec<u8>>> {
    schema_file_names(dir)?
        .into_iter()
        .map(|name| {
            let contents = fs::read(dir.join(&name))
                .map_err(|err| io::Error::new(err.kind(), format!("{name}: {err}")))?;
            Ok((name, contents))
        })
        .collect()
}

/// Names of the `*.schema.json` files in `dir`, without reading them. None if `dir` doesn't
/// exist.
fn schema_file_names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.ends_with(SCHEMA_SUFFIX) && entry.file_type()?.is_file() {
            names.push(name);
        }
    }
    Ok(names)
}

/// One way a schema folder differs from what the registry produces.
#[derive(Debug, PartialEq, Eq)]
pub enum Drift {
    /// Produced by the registry but not on disk.
    Missing(String),
    /// On disk with different contents.
    Stale(String),
    /// On disk, but no registry entry produces it.
    Extra(String),
}

impl fmt::Display for Drift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Drift::Missing(file) => write!(f, "missing: {file}"),
            Drift::Stale(file) => write!(f, "stale: {file}"),
            Drift::Extra(file) => write!(f, "extra: {file}"),
        }
    }
}

/// Compares the expected files with the actual ones byte for byte, sorted by file name.
pub fn diff<E, A>(expected: &BTreeMap<String, E>, actual: &BTreeMap<String, A>) -> Vec<Drift>
where
    E: AsRef<[u8]>,
    A: AsRef<[u8]>,
{
    let names: BTreeSet<&String> = expected.keys().chain(actual.keys()).collect();
    names
        .into_iter()
        .filter_map(|name| match (expected.get(name), actual.get(name)) {
            (Some(_), None) => Some(Drift::Missing(name.clone())),
            (None, Some(_)) => Some(Drift::Extra(name.clone())),
            (Some(want), Some(have)) if want.as_ref() != have.as_ref() => {
                Some(Drift::Stale(name.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Writes every expected file into `dir` and deletes the `*.schema.json` files it no longer
/// produces. Other files, such as `README.md`, are left alone.
///
/// Every name must be `<lowercase-kebab-case>.schema.json` (decision 0004 rule 4), so none can
/// point outside `dir`. If one isn't, this fails with [`io::ErrorKind::InvalidInput`] before
/// changing anything.
pub fn write(dir: &Path, expected: &BTreeMap<String, String>) -> io::Result<()> {
    for name in expected.keys() {
        if !name.strip_suffix(SCHEMA_SUFFIX).is_some_and(is_kebab_case) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name}: a schema file name must be <lowercase-kebab-case>{SCHEMA_SUFFIX}"),
            ));
        }
    }
    fs::create_dir_all(dir)?;
    // Remove before writing: on Windows and macOS a case-only rename names the same file.
    for name in schema_file_names(dir)? {
        if !expected.contains_key(&name) {
            fs::remove_file(dir.join(&name))?;
        }
    }
    for (name, contents) in expected {
        fs::write(dir.join(name), contents)?;
    }
    Ok(())
}

/// Lowercase kebab-case: ASCII lowercase letters and digits, in parts joined by single hyphens.
fn is_kebab_case(name: &str) -> bool {
    name.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;

    /// Test-only type; only its schema is used.
    #[allow(dead_code)]
    #[derive(schemars::JsonSchema)]
    struct Probe {
        id: u32,
    }

    fn probe_entry() -> SchemaEntry {
        SchemaEntry {
            name: "probe",
            schema: schemars::schema_for!(Probe),
        }
    }

    fn files(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, contents)| (name.to_string(), contents.to_string()))
            .collect()
    }

    #[test]
    fn render_escapes_astral_characters() {
        assert_eq!(
            escape_astral("\"a\u{E0001}😀é\""),
            r#""a\udb40\udc01\ud83d\ude00é""#
        );
        let back: String = serde_json::from_str(&escape_astral("\"\u{E0001}😀\"")).unwrap();
        assert_eq!(back, "\u{E0001}😀");
    }

    #[test]
    fn render_names_files_with_suffix() {
        let rendered = render(&[probe_entry()]);
        let names: Vec<&str> = rendered.keys().map(String::as_str).collect();
        assert_eq!(names, ["probe.schema.json"]);
    }

    #[test]
    fn render_uses_lf_and_one_trailing_newline() {
        let rendered = render(&[probe_entry()]);
        let text = &rendered["probe.schema.json"];
        assert!(
            !text.contains('\r'),
            "rendered schema contains a carriage return"
        );
        assert!(
            text.ends_with("}\n"),
            "rendered schema must end with one newline"
        );
        assert!(
            !text.ends_with("\n\n"),
            "rendered schema ends with several newlines"
        );
    }

    #[test]
    fn render_writes_the_entry_schema_as_pretty_json() {
        let rendered = render(&[probe_entry()]);
        let text = &rendered["probe.schema.json"];
        let value: serde_json::Value =
            serde_json::from_str(text).expect("rendered schema is valid JSON");
        assert_eq!(value["title"], "Probe");
        assert_eq!(value["properties"]["id"]["type"], "integer");
        assert!(
            text.lines().count() > 1,
            "schema files are pretty-printed so diffs stay readable"
        );
    }

    #[test]
    fn render_orders_keys_the_same_with_or_without_preserve_order() {
        // Keys go in out of order. Without serde_json's `preserve_order` feature its maps sort
        // them anyway; with it, the output must still come out in this order.
        let schema = schemars::Schema::try_from(serde_json::json!({
            "type": "object",
            "required": ["zeta"],
            "properties": {
                "zeta": { "type": "integer" },
                "alpha": { "type": "string" }
            },
            "title": "Probe",
            "additionalProperties": false
        }))
        .expect("an object is a valid schema");
        let rendered = render(&[SchemaEntry {
            name: "probe",
            schema,
        }]);
        assert_eq!(
            rendered["probe.schema.json"],
            concat!(
                "{\n",
                "  \"title\": \"Probe\",\n",
                "  \"type\": \"object\",\n",
                "  \"properties\": {\n",
                "    \"alpha\": {\n",
                "      \"type\": \"string\"\n",
                "    },\n",
                "    \"zeta\": {\n",
                "      \"type\": \"integer\"\n",
                "    }\n",
                "  },\n",
                "  \"additionalProperties\": false,\n",
                "  \"required\": [\n",
                "    \"zeta\"\n",
                "  ]\n",
                "}\n"
            )
        );
    }

    #[test]
    fn diff_reports_missing_stale_and_extra() {
        let expected = files(&[("a.schema.json", "1"), ("b.schema.json", "2")]);
        let actual = files(&[("b.schema.json", "x"), ("c.schema.json", "3")]);
        assert_eq!(
            diff(&expected, &actual),
            vec![
                Drift::Missing("a.schema.json".to_string()),
                Drift::Stale("b.schema.json".to_string()),
                Drift::Extra("c.schema.json".to_string()),
            ]
        );
    }

    #[test]
    fn diff_is_empty_when_equal() {
        let expected = files(&[("a.schema.json", "1"), ("b.schema.json", "2")]);
        let actual = files(&[("a.schema.json", "1"), ("b.schema.json", "2")]);
        assert_eq!(diff(&expected, &actual), vec![]);
    }

    /// A fresh, empty folder under the system temp dir, unique to this test and process.
    fn test_dir(test: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("betterstudio-sdk-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `{}` as UTF-16LE with a byte-order mark: what Windows PowerShell 5.1's `>` writes.
    const UTF16_BRACES: [u8; 6] = [0xFF, 0xFE, b'{', 0, b'}', 0];

    #[test]
    fn read_dir_reports_a_non_utf8_file_as_stale() {
        let dir = test_dir("read_dir_reports_a_non_utf8_file_as_stale");
        fs::write(dir.join("probe.schema.json"), UTF16_BRACES).unwrap();

        let actual = read_dir(&dir).unwrap();

        assert_eq!(
            diff(&files(&[("probe.schema.json", "{}\n")]), &actual),
            vec![Drift::Stale("probe.schema.json".to_string())]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_dir_treats_a_missing_folder_as_empty() {
        let parent = test_dir("read_dir_treats_a_missing_folder_as_empty");
        let dir = parent.join("schemas");

        let actual = read_dir(&dir).expect("a missing folder reads as empty");

        assert_eq!(
            diff(&files(&[("probe.schema.json", "{}\n")]), &actual),
            vec![Drift::Missing("probe.schema.json".to_string())]
        );
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn write_refuses_unsafe_names_before_changing_anything() {
        let parent = test_dir("write_refuses_unsafe_names_before_changing_anything");
        let dir = parent.join("schemas");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("old.schema.json"), "{}\n").unwrap();

        for bad in [
            "../escaped.schema.json",
            "..\\escaped.schema.json",
            "sub/x.schema.json",
            "Upper.schema.json",
            "a--b.schema.json",
            ".schema.json",
            "x.json",
        ] {
            let err =
                write(&dir, &files(&[("good.schema.json", "{}\n"), (bad, "{}\n")])).expect_err(bad);
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad}: {err}");
        }

        assert!(
            !parent.join("escaped.schema.json").exists(),
            "a file was written outside the folder"
        );
        assert!(
            dir.join("old.schema.json").exists(),
            "a refused write deleted a file"
        );
        assert!(
            !dir.join("good.schema.json").exists(),
            "a refused write wrote a file"
        );
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn write_replaces_and_removes_non_utf8_schema_files() {
        let dir = test_dir("write_replaces_and_removes_non_utf8_schema_files");
        fs::write(dir.join("kept.schema.json"), UTF16_BRACES).unwrap();
        fs::write(dir.join("gone.schema.json"), UTF16_BRACES).unwrap();

        write(&dir, &files(&[("kept.schema.json", "{}\n")])).unwrap();

        assert_eq!(fs::read(dir.join("kept.schema.json")).unwrap(), b"{}\n");
        assert!(!dir.join("gone.schema.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_removes_only_stale_schema_files() {
        let dir = test_dir("write_removes_only_stale_schema_files");
        fs::write(dir.join("old.schema.json"), "{}\n").unwrap();
        fs::write(dir.join("README.md"), "keep me\n").unwrap();

        write(
            &dir,
            &files(&[("new.schema.json", "{\"title\": \"New\"}\n")]),
        )
        .unwrap();

        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["README.md", "new.schema.json"]);
        assert_eq!(
            fs::read_to_string(dir.join("README.md")).unwrap(),
            "keep me\n"
        );
        assert_eq!(
            fs::read_to_string(dir.join("new.schema.json")).unwrap(),
            "{\"title\": \"New\"}\n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn registry_names_are_unique_kebab_case() {
        // The check itself, on hand-picked names.
        assert!(is_kebab_case("request-envelope"));
        assert!(is_kebab_case("v2"));
        for bad in ["", "Request", "a--b", "-a", "a-", "a_b", "a.b"] {
            assert!(!is_kebab_case(bad), "{bad:?} must not count as kebab-case");
        }
        // The registry passes it, without duplicates.
        let names: Vec<&str> = registry().iter().map(|entry| entry.name).collect();
        for name in &names {
            assert!(
                is_kebab_case(name),
                "schema name {name:?} is not lowercase kebab-case"
            );
        }
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(
            unique.len(),
            names.len(),
            "duplicate schema names: {names:?}"
        );
    }
}
