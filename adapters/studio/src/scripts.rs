//! Script readback and the integration check: a script's source as Studio holds it, and
//! whether the script is in place, of the right class and run context, and enabled (decision
//! 0009 rules 7 and 8).
//!
//! BetterStudio never writes a script's source into Studio; the project's sync tool does
//! (0009 rule 1). This module reads it back so core can say whether a file reached Studio. It
//! returns the raw source text: comparing it with the file (0009 rule 6) is core's job, through
//! the filesystem adapter's `normalise_for_compare`, because the two adapters don't know each
//! other (0009 rule 2).
//!
//! A readback is three read calls, none of them running Luau, so none adds an undo waypoint
//! (D4): `inspect_instance` for the instance, `search_game_tree` under its parent to confirm
//! the path names exactly one instance (as `studio.read` does, 0007 rule 8: `script_read`
//! doesn't detect ambiguity, D2), then `script_read` with the whole-file flag and no line range
//! (D1). Its reply is line-numbered (empty for an empty script); [`parse_script_read`] strips the
//! numbers or refuses the whole reply.
//!
//! The integration check reads `className`, `Enabled`, `Disabled` and `RunContext` from
//! `inspect_instance` (D5). A script that simply isn't integrated is an answer, not an error.
//!
//! Script readback issues no Studio revision or baseline (0007 rule 9): a script is tracked by
//! its file revision.

use betterstudio_protocol::OperationError;
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::contract::Feature;
use crate::errors;
use crate::read::check_text;
use crate::tools::StudioTool;

/// The script classes `script_read` reads.
pub const SCRIPT_CLASSES: [&str; 3] = ["Script", "LocalScript", "ModuleScript"];

/// The arrow `script_read` puts between a line's number and its text (U+2192).
pub const LINE_ARROW: char = '\u{2192}';

/// A script's source as Studio holds it, with what `inspect_instance` said about the script.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptSource {
    /// The Studio read from.
    pub studio_id: String,
    /// The script's dot path, as Studio spelled it.
    pub path: String,
    /// The script's class (`Script`, `LocalScript` or `ModuleScript`).
    pub class_name: String,
    /// The script's `uniqueId`, when Studio gave one.
    pub unique_id: Option<String>,
    /// The source text, exactly as `script_read` showed it once its line numbers are stripped:
    /// Studio's editor text, unsaved typing included (D3). Not normalised.
    pub source: String,
    /// `Enabled`, `Disabled` and `RunContext` as `inspect_instance` gave them, for the
    /// integration check.
    pub(crate) facts: Map<String, Value>,
}

/// The properties of a script the integration check reads (0009 rule 8, D5).
pub(crate) const FACT_PROPERTIES: [&str; 3] = ["Enabled", "Disabled", "RunContext"];

/// What `inspect_instance` writes before a `RunContext`'s name (D5: `Enum.RunContext.Legacy`).
pub const RUN_CONTEXT_PREFIX: &str = "Enum.RunContext.";

/// Whether a script is integrated (0009 rule 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Integration {
    /// At the mapped path, with the expected class (and run context, where one is expected),
    /// and, for a `Script` or `LocalScript`, enabled.
    Integrated,
    /// Not integrated, and why.
    NotIntegrated {
        /// The first check that failed, in the order missing, class, run context, enabled.
        reason: NotIntegrated,
    },
}

/// Why a script isn't integrated (0009 rule 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotIntegrated {
    /// Nothing at the mapped path.
    Missing,
    /// Something of another class is there.
    WrongClass {
        /// The class found.
        found: String,
    },
    /// A `Script` with another `RunContext` (its name, such as `Legacy`).
    WrongRunContext {
        /// The run context found.
        found: String,
    },
    /// A `Script` or `LocalScript` whose `Enabled` is false.
    Disabled,
}

impl NotIntegrated {
    /// The reason's code, as results carry it: `missing`, `wrong_class`, `wrong_run_context`
    /// or `disabled`.
    pub fn code(&self) -> &'static str {
        match self {
            NotIntegrated::Missing => "missing",
            NotIntegrated::WrongClass { .. } => "wrong_class",
            NotIntegrated::WrongRunContext { .. } => "wrong_run_context",
            NotIntegrated::Disabled => "disabled",
        }
    }
}

impl ScriptSource {
    /// Whether this script, as `inspect_instance` described it during the readback, is
    /// integrated as `expected_class` with `expected_run_context` (a `RunContext` name such as
    /// `Server`, or `None` when the naming table gives none). Needs no further call to Studio, so
    /// `sync.check` costs one `inspect_instance` per script (0009 rule 11).
    pub fn integration(
        &self,
        expected_class: &str,
        expected_run_context: Option<&str>,
    ) -> Result<Integration, OperationError> {
        assess(
            &self.path,
            &self.class_name,
            &self.facts,
            expected_class,
            expected_run_context,
        )
    }
}

/// The integration check on one instance's class and properties: class first, then run
/// context (only when one is expected), then `Enabled` (only for a `Script` or `LocalScript`; a
/// `ModuleScript` has none). A value in a form the adapter doesn't read is
/// `capability_unavailable`, reason `unexpected_reply`.
fn assess(
    path: &str,
    class: &str,
    properties: &Map<String, Value>,
    expected_class: &str,
    expected_run_context: Option<&str>,
) -> Result<Integration, OperationError> {
    let not = |reason| Ok(Integration::NotIntegrated { reason });
    if class != expected_class {
        return not(NotIntegrated::WrongClass {
            found: class.to_string(),
        });
    }
    if let Some(expected) = expected_run_context {
        let value = properties.get("RunContext");
        let found = value
            .and_then(Value::as_str)
            .and_then(|v| v.strip_prefix(RUN_CONTEXT_PREFIX))
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                errors::unexpected_value(StudioTool::InspectInstance, path, "RunContext", value)
            })?;
        if found != expected {
            return not(NotIntegrated::WrongRunContext {
                found: found.to_string(),
            });
        }
    }
    if class == "Script" || class == "LocalScript" {
        let enabled = match (properties.get("Enabled"), properties.get("Disabled")) {
            (Some(Value::Bool(enabled)), _) => *enabled,
            (None, Some(Value::Bool(disabled))) => !disabled,
            (value, _) => {
                return Err(errors::unexpected_value(
                    StudioTool::InspectInstance,
                    path,
                    "Enabled",
                    value,
                ));
            }
        };
        if !enabled {
            return not(NotIntegrated::Disabled);
        }
    }
    Ok(Integration::Integrated)
}

/// Strips `script_read`'s line numbers (0009 rule 7, D1). Each line of the reply must be its
/// number (1, 2, 3, … with no gap) right-aligned in six columns, then `→`, then the line's text,
/// and lines are joined with LF. The source is the stripped lines joined with LF, so a source
/// ending in LF ends with an empty numbered line. An empty reply is an empty source: Studio
/// answers `script_read` of a script whose `Source` is `""` with no output at all (Rik's live
/// run, macOS, 2026-12-16, Q2), and the connection reads a reply with no text content item and
/// one with an empty text item alike, as `""`. Any other shape is `None`: the reply is refused
/// as a whole, so a format change can't silently corrupt a comparison.
pub fn parse_script_read(text: &str) -> Option<String> {
    if text.is_empty() {
        return Some(String::new());
    }
    let mut lines = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        let prefix = format!("{:>6}{LINE_ARROW}", i + 1);
        lines.push(line.strip_prefix(prefix.as_str())?);
    }
    Some(lines.join("\n"))
}

/// `script_read`'s reply for `source`: the inverse of [`parse_script_read`], with an empty
/// source as an empty reply, as Studio sends it. For tests and the fake server's self-checks.
pub fn format_script_read(source: &str) -> String {
    if source.is_empty() {
        return String::new();
    }
    source
        .split('\n')
        .enumerate()
        .map(|(i, line)| format!("{:>6}{LINE_ARROW}{line}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

impl StudioAdapter {
    /// Reads a script's source back from Studio (0009 rule 7), or exactly one 0005 error: a
    /// path naming no instance, several instances or a non-script is `invalid_request`; a
    /// Studio that isn't connected is `not_connected`; a contract without `script_read`,
    /// `inspect_instance` or `search_game_tree` as built against is `capability_unavailable`,
    /// reason `contract`; a reply in any other shape is `capability_unavailable`, reason
    /// `unexpected_reply`. Studio's text goes only in `details.studio_text`.
    pub async fn read_script_source(
        &self,
        studio_id: &str,
        path: &str,
    ) -> Result<ScriptSource, OperationError> {
        check_text("studio_id", studio_id, 256)?;
        check_text("path", path, 1024)?;
        self.script_readback_allowed().await?;

        let instance = self.inspect(studio_id, path).await?;
        self.confirm_unique(studio_id, &instance).await?;

        let tool = StudioTool::ScriptRead;
        // Exactly these four arguments (0009 rule 7): a line range is refused while the whole-file flag is
        // true (D1), and the adapter never reads part of a script.
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("target_file".to_string(), json!(instance.path)),
            ("should_read_entire_file".to_string(), json!(true)),
        ]);
        let text = self
            .read_call(tool, studio_id, &instance.path, args)
            .await?;
        let Some(source) = parse_script_read(&text) else {
            return Err(errors::unexpected_reply(
                tool,
                &crate::ToolReply {
                    is_error: false,
                    text,
                },
                "a line-numbered script",
            ));
        };
        let facts = FACT_PROPERTIES
            .iter()
            .filter_map(|p| Some((p.to_string(), instance.properties.get(*p)?.clone())))
            .collect();
        Ok(ScriptSource {
            studio_id: studio_id.to_string(),
            path: instance.path,
            class_name: instance.class,
            unique_id: instance.unique_id,
            source,
            facts,
        })
    }

    /// Checks that the script at `path` is integrated (0009 rule 8): there, of `expected_class`,
    /// with `expected_run_context` when one is given (a `RunContext` name such as `Server`), and,
    /// for a `Script` or `LocalScript`, enabled. Two read calls (`inspect_instance` and the tree
    /// search that confirms the path names one instance), no Luau.
    ///
    /// A script that isn't integrated is `Ok(NotIntegrated { reason })`, never an error; nothing
    /// at the path is `missing`. Errors are only for what stops the check: a path naming several
    /// instances (`invalid_request`, ambiguous), a Studio that isn't connected, the contract
    /// check turning script readback off, or a reply the adapter can't read.
    pub async fn check_integration(
        &self,
        studio_id: &str,
        path: &str,
        expected_class: &str,
        expected_run_context: Option<&str>,
    ) -> Result<Integration, OperationError> {
        check_text("studio_id", studio_id, 256)?;
        check_text("path", path, 1024)?;
        self.script_readback_allowed().await?;
        let Some(instance) = self.inspect_if_present(studio_id, path).await? else {
            return Ok(Integration::NotIntegrated {
                reason: NotIntegrated::Missing,
            });
        };
        self.confirm_unique(studio_id, &instance).await?;
        assess(
            &instance.path,
            &instance.class,
            &instance.properties,
            expected_class,
            expected_run_context,
        )
    }

    /// Fails with `capability_unavailable`, reason `contract`, when the contract check turned
    /// script readback off (0007 rule 5, 0009 rule 7).
    pub(crate) async fn script_readback_allowed(&self) -> Result<(), OperationError> {
        let contract = self
            .connection()
            .contract()
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        if !contract.allows(Feature::ScriptReadback) {
            return Err(errors::feature_off(Feature::ScriptReadback, &contract));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolReply;
    use crate::errors::{ReplyContext, ReplyKind, from_reply, reply_kind};
    use betterstudio_protocol::ErrorCode;

    /// The replies recorded in `tests/fixtures/replies/<file>`, with each one's `field`.
    fn recorded(file: &str) -> Vec<(String, StudioTool, ToolReply)> {
        let path = format!(
            "{}/tests/fixtures/replies/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        v["replies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["field"].as_str().unwrap().to_string(),
                    StudioTool::from_name(r["tool"].as_str().unwrap()).unwrap(),
                    ToolReply {
                        is_error: r["is_error"].as_bool().unwrap(),
                        text: r["text"].as_str().unwrap().to_string(),
                    },
                )
            })
            .collect()
    }

    const CX: ReplyContext<'static> = ReplyContext {
        studio_id: Some("<studio-id-1>"),
        path: Some("ServerScriptService.NoSuchScript"),
    };

    /// The one recorded reply in `file` maps to `code` with reply kind `kind`, keeping Studio's
    /// text out of `message` and in `details.studio_text`.
    fn maps_to(file: &str, code: ErrorCode, kind: ReplyKind) {
        let [(_, tool, reply)] = recorded(file).try_into().unwrap();
        assert_eq!(tool, StudioTool::ScriptRead);
        assert!(reply.is_error, "{file}");
        assert_eq!(reply_kind(&reply), kind, "{file}");
        let e = from_reply(tool, &reply, CX).unwrap_or_else(|| panic!("{file}: no error"));
        assert_eq!(e.code, code, "{file}");
        assert!(!e.retriable, "{file}");
        assert!(!e.message.contains("ReadFileTool"), "{file}: {}", e.message);
        assert!(!e.message.contains(reply.text.trim()), "{file}");
        let d = e.details.unwrap();
        assert_eq!(d["studio_text"], reply.text, "{file}");
        assert_eq!(d["reply"], kind.name(), "{file}");
    }

    /// The source `inspect_instance` recorded for `field` (D5).
    fn inspected_source(field: &str) -> String {
        let (_, _, reply) = recorded("inspect-scripts-macos.json")
            .into_iter()
            .find(|(f, _, _)| f == field)
            .unwrap();
        let v: Value = serde_json::from_str(&reply.text).unwrap();
        v["properties"]["Source"].as_str().unwrap().to_string()
    }

    #[test]
    fn fixture_reply_script_read_entire() {
        // D1: line-numbered, LF-joined; stripped, it is inspect_instance's Source byte for byte.
        let replies = recorded("script-read-entire-macos.json");
        assert_eq!(replies.len(), 4);
        for (field, tool, reply) in &replies {
            assert_eq!(*tool, StudioTool::ScriptRead);
            assert_eq!(from_reply(*tool, reply, CX), None, "{field}");
            let source =
                parse_script_read(&reply.text).unwrap_or_else(|| panic!("{field} doesn't parse"));
            assert_eq!(format_script_read(&source), reply.text, "{field}");
            assert!(
                source.ends_with("\n"),
                "{field}: the last numbered line is empty"
            );
        }
        let door_logic = parse_script_read(&replies[0].2.text).unwrap();
        assert_eq!(door_logic, inspected_source("door_logic"));
        // With no flags (the whole-file flag's default) and read again: the same text.
        assert_eq!(replies[2].2.text, replies[0].2.text);
        assert_eq!(replies[3].2.text, replies[0].2.text);
    }

    #[test]
    fn fixture_reply_script_read_line_range() {
        // D1: never sent by the adapter; unrecognised text is capability_unavailable.
        maps_to(
            "script-read-line-range-macos.json",
            ErrorCode::CapabilityUnavailable,
            ReplyKind::Unrecognised,
        );
    }

    #[test]
    fn fixture_reply_script_read_missing() {
        // D2: the same code as inspect_instance's missing path (0009 rule 7).
        maps_to(
            "script-read-missing-macos.json",
            ErrorCode::InvalidRequest,
            ReplyKind::ScriptNotFound,
        );
    }

    #[test]
    fn fixture_reply_script_read_not_a_script() {
        maps_to(
            "script-read-not-a-script-macos.json",
            ErrorCode::InvalidRequest,
            ReplyKind::NotAScript,
        );
    }

    #[test]
    fn fixture_reply_script_read_ambiguous() {
        // D2: Studio picked one of the two Twins without saying so. The reply alone looks like
        // an ordinary non-script, which is why the adapter checks ambiguity before reading.
        maps_to(
            "script-read-ambiguous-macos.json",
            ErrorCode::InvalidRequest,
            ReplyKind::NotAScript,
        );
    }

    #[test]
    fn fixture_reply_script_read_live_edits() {
        // D3 and D6: every reply caught while a person typed or Script Sync delivered parses,
        // the half-typed line included.
        let replies = recorded("script-read-live-edits-macos.json");
        assert_eq!(replies.len(), 5);
        let sources: Vec<String> = replies
            .iter()
            .map(|(f, _, r)| parse_script_read(&r.text).unwrap_or_else(|| panic!("{f}")))
            .collect();
        assert!(sources[1].starts_with("-- typing te--!strict\n"));
        assert!(sources[2].starts_with("-- typing test\n--!strict\n"));
        assert!(sources[4].ends_with("\n-- diagnostic edit\n"));
        assert_eq!(sources[0], inspected_source("door_logic"));
    }

    #[test]
    fn fixture_reply_script_read_not_connected() {
        // 0.2 C and 0.6 C: "The requested studio_id is not connected", for any tool.
        for file in [
            "C-unknown-studio-id.json",
            "windows-C-unknown-studio-id.json",
        ] {
            for (_, _, reply) in recorded(file) {
                let e = from_reply(StudioTool::ScriptRead, &reply, CX).unwrap();
                assert_eq!(e.code, ErrorCode::NotConnected, "{file}");
                assert!(e.retriable);
            }
        }
    }

    #[test]
    fn fixture_reply_script_read_unnumbered_is_unexpected_reply() {
        let reply = ToolReply {
            is_error: false,
            text: inspected_source("door_logic"),
        };
        assert_eq!(from_reply(StudioTool::ScriptRead, &reply, CX), None);
        assert_eq!(parse_script_read(&reply.text), None);
        let e = errors::unexpected_reply(StudioTool::ScriptRead, &reply, "a line-numbered script");
        assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
        let d = e.details.unwrap();
        assert_eq!(d["reason"], "unexpected_reply");
        assert_eq!(d["studio_text"], reply.text);
        assert!(!e.message.contains("FixtureDoorLogic"));
    }

    /// `inspect_instance`'s recorded answer for `field` (D5): class and properties.
    fn inspected(field: &str) -> (String, String, Map<String, Value>) {
        let (_, _, reply) = recorded("inspect-scripts-macos.json")
            .into_iter()
            .find(|(f, _, _)| f == field)
            .unwrap();
        let v: Value = serde_json::from_str(&reply.text).unwrap();
        (
            v["path"].as_str().unwrap().to_string(),
            v["className"].as_str().unwrap().to_string(),
            v["properties"].as_object().unwrap().clone(),
        )
    }

    fn check(field: &str, class: &str, run_context: Option<&str>) -> Integration {
        let (path, found, props) = inspected(field);
        assess(&path, &found, &props, class, run_context).unwrap()
    }

    fn not(reason: NotIntegrated) -> Integration {
        Integration::NotIntegrated { reason }
    }

    #[test]
    fn fixture_reply_inspect_scripts_integration() {
        // D5, as recorded: the ModuleScript has no Enabled; FixtureDoor is an enabled Legacy
        // Script; UnitTestRunner is a disabled one.
        assert_eq!(
            check("door_logic", "ModuleScript", None),
            Integration::Integrated
        );
        assert_eq!(
            check("door", "Script", Some("Legacy")),
            Integration::Integrated
        );
        assert_eq!(check("door", "Script", None), Integration::Integrated);
        assert_eq!(
            check("door", "Script", Some("Server")),
            not(NotIntegrated::WrongRunContext {
                found: "Legacy".into()
            })
        );
        assert_eq!(
            check("door", "ModuleScript", None),
            not(NotIntegrated::WrongClass {
                found: "Script".into()
            })
        );
        assert_eq!(
            check("unit_test_runner", "Script", Some("Legacy")),
            not(NotIntegrated::Disabled)
        );
        // The class is checked before the run context, the run context before Enabled.
        assert_eq!(
            check("unit_test_runner", "Script", Some("Client")),
            not(NotIntegrated::WrongRunContext {
                found: "Legacy".into()
            })
        );
    }

    #[test]
    fn unreadable_integration_values_are_unexpected_reply() {
        let (path, class, props) = inspected("door");
        for (key, value) in [
            ("RunContext", Some(json!("Legacy"))),
            ("RunContext", Some(json!(0))),
            ("RunContext", Some(json!("Enum.RunContext."))),
            ("RunContext", None),
        ] {
            let mut p = props.clone();
            match value {
                Some(v) => p.insert(key.into(), v),
                None => p.remove(key),
            };
            let e = assess(&path, &class, &p, "Script", Some("Legacy")).unwrap_err();
            assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
            let d = e.details.unwrap();
            assert_eq!(d["reason"], "unexpected_reply");
            assert_eq!(d["property"], "RunContext");
        }
        // Without Enabled, Disabled decides; without either, the reply is unreadable.
        let mut p = props.clone();
        p.remove("Enabled");
        assert_eq!(
            assess(&path, &class, &p, "Script", None).unwrap(),
            Integration::Integrated
        );
        p.remove("Disabled");
        let e = assess(&path, &class, &p, "Script", None).unwrap_err();
        assert_eq!(e.details.unwrap()["reason"], "unexpected_reply");
        let mut p = props;
        p.insert("Enabled".into(), json!("true"));
        assert!(assess(&path, &class, &p, "Script", None).is_err());
    }

    #[test]
    fn reason_codes() {
        assert_eq!(NotIntegrated::Missing.code(), "missing");
        assert_eq!(
            NotIntegrated::WrongClass { found: "X".into() }.code(),
            "wrong_class"
        );
        assert_eq!(
            NotIntegrated::WrongRunContext { found: "X".into() }.code(),
            "wrong_run_context"
        );
        assert_eq!(NotIntegrated::Disabled.code(), "disabled");
    }

    #[test]
    fn line_numbers_round_trip() {
        for source in [
            "",
            "\n",
            "return {}",
            "return {}\n",
            "a\r\nb\r\n",
            "a\n\n\nb",
            "-- 1→ not a prefix\n",
            "\t→\n",
        ] {
            let text = format_script_read(source);
            assert_eq!(
                parse_script_read(&text).as_deref(),
                Some(source),
                "{text:?}"
            );
        }
        assert_eq!(format_script_read("x\n"), "     1\u{2192}x\n     2\u{2192}");
    }

    #[test]
    fn script_read_empty_reply_is_an_empty_source() {
        // Rik's live run, macOS, 2026-12-16, Q2: `script_read` of a ModuleScript whose Source is
        // "" answered with no output at all, not an error.
        let reply = ToolReply {
            is_error: false,
            text: String::new(),
        };
        assert_eq!(from_reply(StudioTool::ScriptRead, &reply, CX), None);
        assert_eq!(parse_script_read(&reply.text).as_deref(), Some(""));
        assert_eq!(format_script_read(""), "");
        // One empty numbered line is the same empty source, should Studio ever send it.
        assert_eq!(parse_script_read("     1\u{2192}").as_deref(), Some(""));
        // An empty reply flagged as an error stays an error, and whitespace isn't empty.
        let failed = ToolReply {
            is_error: true,
            text: String::new(),
        };
        let e = from_reply(StudioTool::ScriptRead, &failed, CX).unwrap();
        assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
        for text in [" ", "\n", "\r\n", "\u{2192}"] {
            assert_eq!(parse_script_read(text), None, "{text:?}");
        }
    }

    #[test]
    fn line_numbers_past_six_digits_keep_counting() {
        let source = "\n".repeat(1_000_000);
        let text = format_script_read(&source);
        assert!(text.ends_with("\n1000001\u{2192}"));
        assert_eq!(parse_script_read(&text), Some(source));
    }

    #[test]
    fn any_other_shape_is_refused() {
        for text in [
            "return {}",
            "     1\u{2192}a\n     3\u{2192}b",
            "     2\u{2192}a",
            "    1\u{2192}a",
            "      1\u{2192}a",
            "     1->a",
            "     1\u{2192}a\n",
            "1\u{2192}a",
        ] {
            assert_eq!(parse_script_read(text), None, "{text:?}");
        }
    }
}
