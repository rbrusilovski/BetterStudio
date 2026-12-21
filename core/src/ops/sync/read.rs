//! `sync.read_script` (decision 0010 rule 7): both sides of one mapped script, so an agent stuck
//! behind a script conflict can see what the person changed in Studio and decide: the file's text
//! and revision, Studio's text and its text revision (decision 0010 rule 6), and how they compare.
//!
//! Read-only: it changes nothing, in the project or in Studio, and calls no `execute_luau`, so it
//! adds no undo waypoint. It is the only operation whose output carries script text from both
//! sides; the conflict report never does, and nothing here logs it.

use betterstudio_adapter_filesystem::{
    Comparison, FileMapping, Mapping, RootCheck, WriteError, compare, file_revision,
    studio_text_revision,
};
use betterstudio_protocol::{DurationClass, OperationError, Revision, SideEffects, Warning};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::scripts::{Readback, behind, code_name, details_str, read_file};
use crate::registry::{Context, Handler, OperationInfo, Outcome};

/// The most bytes of text either side returns (decision 0010 rule 7): a longer one has no `text`
/// and the reason `too_large`, never a cut one.
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

/// What `sync.read_script` takes.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadScriptInput {
    /// The Studio to read from, from `studio.probe`. The front doors fill it from
    /// `.betterstudio/studio.json` when it is left out. Without one, Studio isn't read
    /// (`not_checked`, reason `no_studio_chosen`).
    #[serde(default)]
    pub studio_id: Option<String>,
    /// The script file, relative to the project folder. It must be a file the project's sync
    /// tool maps to a Studio script.
    pub path: String,
}

/// What `sync.read_script` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ReadScriptOutput {
    /// The file, relative to the project folder, with `/`.
    pub path: String,
    /// The Studio script it maps to, as a dot path.
    pub studio_path: String,
    /// The class its name implies.
    pub class_name: String,
    /// The Studio read from, if one was given or remembered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_id: Option<String>,
    /// The file's side.
    pub file: FileSide,
    /// Studio's side.
    pub studio: StudioSide,
    /// How they compare: `equal` (the same under 0009 rule 6's comparison), `behind` (Studio
    /// still holds what a write of this daemon replaced; the sync tool hasn't delivered yet),
    /// `differs`, `file_missing`, `studio_missing` or `not_checked`.
    pub comparison: ReadComparison,
}

/// The file's side of a script.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FileSide {
    /// Whether the file exists.
    pub exists: bool,
    /// Its revision, `file:sha256:<hex>`: pass it as `expected_revision` to `sync.write_script`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// Its text as it is on disk, when it is UTF-8 and at most 4 MiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Why there is no text: `not_utf8`, `too_large` or `unreadable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Studio's side of a script.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StudioSide {
    /// `read`, `missing` (no script at the mapped path) or `not_checked`.
    pub state: StudioState,
    /// Studio's text revision, `studio:sha256:<hex>` of the normalised source: pass it as
    /// `expected_studio_revision` to `sync.write_script` to write past a conflict on purpose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// The source `script_read` returned, line numbers stripped, not normalised; at most 4 MiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Why: `no_studio_chosen`, `ambiguous_path` or an error code such as `not_connected`
    /// (not checked); `instance_not_found` or `not_a_script` (missing); `too_large` (read, no
    /// text).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Whether Studio was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StudioState {
    /// `read`: Studio holds a script at the mapped path, and it was read.
    Read,
    /// `missing`: no script at the mapped path.
    Missing,
    /// `not_checked`: Studio wasn't read.
    NotChecked,
}

/// How the two sides compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadComparison {
    /// `equal`: the same text under decision 0009 rule 6.
    Equal,
    /// `behind`: Studio still holds what a write of this daemon replaced (0009 rule 8).
    Behind,
    /// `differs`: Studio holds other text.
    Differs,
    /// `file_missing`: the file doesn't exist.
    FileMissing,
    /// `studio_missing`: Studio has no script at the mapped path.
    StudioMissing,
    /// `not_checked`: Studio wasn't read.
    NotChecked,
}

/// `sync.read_script`.
#[derive(Debug, Clone, Copy)]
pub struct SyncReadScript;

impl Handler for SyncReadScript {
    type Input = ReadScriptInput;
    type Output = ReadScriptOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "sync.read_script",
            version: 1,
            description: "Reads both sides of one script file the project's sync tool maps: the \
                          file's text and revision, and Studio's text and its text revision \
                          (studio:sha256:<hex>), and says whether they are equal, behind (the \
                          sync tool hasn't delivered a write yet), differ, or one is missing. \
                          Run it when sync.write_script stops with stale_revision \
                          (studio_differs, studio_has_script or file_changed): to keep the \
                          person's Studio edit, write Studio's text; to keep yours or a merge, \
                          write that; either way pass the file's revision as expected_revision \
                          and Studio's as expected_studio_revision. Changes nothing.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Seconds,
            cost: "One script read from the project folder; one script_read, one \
                   inspect_instance and one search_game_tree call to Studio's MCP server, no \
                   execute_luau, so no undo waypoint. Starts Studio's MCP server if it isn't \
                   running.",
            needs_editor: true,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: ReadScriptInput,
    ) -> Result<Outcome<ReadScriptOutput>, OperationError> {
        let session = ctx.project_session()?;
        let roots = session.project().roots();
        // The same path checks and mapping rules as sync.check and sync.write_script.
        ctx.resolve_path(&input.path)?;
        let resolved = RootCheck::resolve(roots, &input.path)
            .map_err(|refusal| refusal.to_operation_error(&input.path))?;
        let mapping = Mapping::load(roots).map_err(|err| err.to_operation_error())?;
        let entry = mapping.lookup_resolved(&resolved);
        let script = match entry.mapping {
            FileMapping::Mapped(script) => script,
            FileMapping::Unmapped(reason) => {
                return Err(WriteError::NotMapped {
                    path: entry.path,
                    reason,
                }
                .to_operation_error());
            }
        };
        let path = entry.path;
        let mut warnings = Vec::new();

        // The file's side.
        let (bytes, file) = match read_file(&resolved.path) {
            Ok(None) => (
                None,
                FileSide {
                    exists: false,
                    revision: None,
                    text: None,
                    reason: None,
                },
            ),
            Ok(Some(bytes)) => {
                let revision = Some(file_revision(&bytes));
                let (text, reason) = match std::str::from_utf8(&bytes) {
                    Err(_) => (None, Some("not_utf8")),
                    Ok(_) if bytes.len() > MAX_TEXT_BYTES => (None, Some("too_large")),
                    Ok(text) => (Some(text.to_string()), None),
                };
                let side = FileSide {
                    exists: true,
                    revision,
                    text,
                    reason: reason.map(str::to_string),
                };
                (Some(bytes), side)
            }
            Err(err) => {
                warnings.push(Warning {
                    message: format!("the file couldn't be read ({})", err.kind()),
                    resource: None,
                });
                (
                    None,
                    FileSide {
                        exists: true,
                        revision: None,
                        text: None,
                        reason: Some("unreadable".to_string()),
                    },
                )
            }
        };

        // Studio's side.
        let not_checked = |reason: String| StudioSide {
            state: StudioState::NotChecked,
            revision: None,
            text: None,
            reason: Some(reason),
        };
        let (source, studio) = match &input.studio_id {
            None => {
                warnings.push(Warning {
                    message: "no Studio was given or remembered, so Studio wasn't read (run \
                              `betterstudio connect`, or pass studio_id)"
                        .to_string(),
                    resource: None,
                });
                (None, not_checked("no_studio_chosen".to_string()))
            }
            Some(studio_id) => {
                let host = ctx.daemon().studio();
                match Readback::read_through(host, studio_id, &script.studio_path) {
                    Readback::Script(source) => {
                        let too_large = source.source.len() > MAX_TEXT_BYTES;
                        let side = StudioSide {
                            state: StudioState::Read,
                            revision: Some(studio_text_revision(&source.source)),
                            text: (!too_large).then(|| source.source.clone()),
                            reason: too_large.then(|| "too_large".to_string()),
                        };
                        (Some(source.source), side)
                    }
                    Readback::Missing => (
                        None,
                        StudioSide {
                            state: StudioState::Missing,
                            revision: None,
                            text: None,
                            reason: Some("instance_not_found".to_string()),
                        },
                    ),
                    Readback::Failed(err) => {
                        match details_str(&err, "reply").or(details_str(&err, "reason")) {
                            Some("not_a_script") => (
                                None,
                                StudioSide {
                                    state: StudioState::Missing,
                                    revision: None,
                                    text: None,
                                    reason: Some("not_a_script".to_string()),
                                },
                            ),
                            other => {
                                warnings.push(Warning {
                                    message: format!(
                                        "Studio couldn't be read ({}: {}); the file's side is \
                                         still reported",
                                        code_name(err.code),
                                        err.message
                                    ),
                                    resource: None,
                                });
                                let reason = match other {
                                    Some("ambiguous_path") => "ambiguous_path".to_string(),
                                    _ => code_name(err.code),
                                };
                                (None, not_checked(reason))
                            }
                        }
                    }
                }
            }
        };

        // How they compare (0009 rules 6 and 8).
        let memory = ctx.daemon().scripts();
        let pending = memory.pending_write(session.project_id(), &path);
        let comparison = match (studio.state, &bytes, &source) {
            (StudioState::NotChecked, _, _) => ReadComparison::NotChecked,
            (_, None, _) if !file.exists => ReadComparison::FileMissing,
            (_, None, _) => ReadComparison::NotChecked,
            (StudioState::Missing, Some(_), _) => {
                if behind(pending.as_ref(), file.revision.as_ref(), None) {
                    ReadComparison::Behind
                } else {
                    ReadComparison::StudioMissing
                }
            }
            (StudioState::Read, Some(bytes), Some(source)) => match compare(bytes, source) {
                Comparison::Matches => ReadComparison::Equal,
                _ if behind(pending.as_ref(), file.revision.as_ref(), Some(source)) => {
                    ReadComparison::Behind
                }
                _ => ReadComparison::Differs,
            },
            (StudioState::Read, Some(_), None) => unreachable!("a read script has its source"),
        };

        let mut outcome = Outcome::output(ReadScriptOutput {
            path,
            studio_path: script.studio_path.clone(),
            class_name: script.class.as_str().to_string(),
            studio_id: input.studio_id,
            file,
            studio,
            comparison,
        });
        outcome.warnings = warnings;
        Ok(outcome)
    }
}
