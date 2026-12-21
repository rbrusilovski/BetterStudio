//! `sync.check` (decision 0009 rule 11): for each script file, how far it has got: `written`,
//! `synced`, `integrated`, or where it stopped. Read-only: it changes nothing, in the project or
//! in Studio, and calls no `execute_luau`, so it adds no undo waypoint.

use std::collections::BTreeSet;
use std::time::SystemTime;

use betterstudio_adapter_filesystem::{
    FileEntry, FileMapping, RootCheck, file_revision, studio_text_revision,
};
use betterstudio_protocol::{DurationClass, OperationError, Revision, SideEffects, Warning};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::memory::Seen;
use super::scripts::{
    Assessed, FileState, GitAnswer, GitStateName, Loaded, MAX_FILES, MappingNote, Readback,
    ToolName, assess, code_name, read_file, studio_wide,
};
use crate::registry::{Context, Handler, OperationInfo, Outcome};

/// What `sync.check` takes.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncCheckInput {
    /// The Studio to read back from, from `studio.probe`. The front doors fill it from
    /// `.betterstudio/studio.json` when it is left out. Without one, Studio isn't read and every
    /// mapped file is `not_checked` (reason `no_studio_chosen`).
    #[serde(default)]
    pub studio_id: Option<String>,
    /// The script files to check, relative to the project folder. Default: every Luau file in
    /// the mapped folders, sorted. At most 500 are checked.
    #[serde(default)]
    pub paths: Option<Vec<String>>,
}

/// What `sync.check` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SyncCheckOutput {
    /// The project's sync tool: `rojo`, `script_sync`, or `none`.
    pub tool: ToolName,
    /// The file the mapping came from, relative to the project folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapping_source: Option<String>,
    /// The Studio read back from, if one was given or remembered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_id: Option<String>,
    /// What the mapping couldn't use; the rest still works.
    pub warnings: Vec<MappingNote>,
    /// The repository's `HEAD` commit, when Git answered and has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_head: Option<String>,
    /// One entry per file, sorted by path.
    pub files: Vec<FileCheck>,
}

/// One script file's state.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FileCheck {
    /// Relative to the project folder, with `/`.
    pub path: String,
    /// The Studio script it maps to, as a dot path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_path: Option<String>,
    /// The class its name implies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    /// The `RunContext` its name implies, where the tool's naming gives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_context: Option<String>,
    /// The file's revision, `file:sha256:<hex>`; absent when the file doesn't exist. Pass it
    /// as `expected_revision` to `sync.write_script`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// Studio's text revision of the script, `studio:sha256:<hex>` of its normalised source,
    /// when Studio was read and holds it (decision 0010 rules 6 and 8). Pass it as
    /// `expected_studio_revision` to `sync.write_script` only after reading Studio's text with
    /// `sync.read_script`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_revision: Option<Revision>,
    /// What Git says about the file.
    pub git_state: GitStateName,
    /// How far the file has got.
    pub state: FileState,
    /// Why, for every state but `integrated`: `disabled`, `wrong_class`, `wrong_run_context`
    /// (synced, not integrated); `not_synced_yet` (written); `content_differs`, `not_utf8`,
    /// `file_missing` (studio_differs); `instance_not_found`, `not_a_script` (missing in
    /// Studio); a naming reason such as `no_sync_tool` or `duplicate_name` (unmapped);
    /// `no_studio_chosen`, `ambiguous_path` or an error code such as `not_connected`
    /// (not checked).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `sync.check`.
#[derive(Debug, Clone, Copy)]
pub struct SyncCheck;

impl Handler for SyncCheck {
    type Input = SyncCheckInput;
    type Output = SyncCheckOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "sync.check",
            version: 1,
            description: "Reports, for each script file the project's sync tool (Rojo or Script \
                          Sync) maps, how far it has got: written (on disk, not yet in Studio), \
                          synced (Studio's source matches the file), integrated (synced, and the \
                          script is in place with the right class, run context and enabled), \
                          studio_differs, missing_in_studio, unmapped or not_checked, with each \
                          file's revision and Git state. Changes nothing; never reports a change \
                          as verified.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Seconds,
            cost: "Per mapped script: one script_read, one inspect_instance and one \
                   search_game_tree call to Studio's MCP server, no execute_luau, so no undo \
                   waypoint; one git status. Starts Studio's MCP server if it isn't running.",
            needs_editor: true,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SyncCheckInput,
    ) -> Result<Outcome<SyncCheckOutput>, OperationError> {
        let session = ctx.project_session()?;
        let project = session.project();
        let roots = project.roots();
        let loaded = Loaded::load(roots);
        let mut warnings: Vec<Warning> = loaded.warning().into_iter().collect();

        // The files: those asked for, each checked against the roots and the session's scope,
        // or every file the mapping lists, leaving out any outside the scope.
        let mut entries: Vec<FileEntry> = Vec::new();
        match &input.paths {
            Some(paths) => {
                let mut seen = BTreeSet::new();
                for input_path in paths {
                    ctx.resolve_path(input_path)?;
                    let resolved = RootCheck::resolve(roots, input_path)
                        .map_err(|refusal| refusal.to_operation_error(input_path))?;
                    let entry = match &loaded.mapping {
                        Some(mapping) => mapping.lookup_resolved(&resolved),
                        None => FileEntry {
                            path: resolved.relative.clone(),
                            mapping: FileMapping::Unmapped(
                                betterstudio_adapter_filesystem::UnmappedReason::NoSyncTool,
                            ),
                        },
                    };
                    if seen.insert(entry.path.clone()) {
                        entries.push(entry);
                    }
                }
                entries.sort_by(|a, b| a.path.cmp(&b.path));
            }
            None => {
                let mut outside = 0usize;
                for entry in loaded.mapping.iter().flat_map(|m| m.files()) {
                    if ctx.resolve_path(&entry.path).is_ok() {
                        entries.push(entry.clone());
                    } else {
                        outside += 1;
                    }
                }
                if outside > 0 {
                    warnings.push(Warning {
                        message: format!(
                            "{outside} script files outside this session's scope were left out"
                        ),
                        resource: None,
                    });
                }
            }
        }
        if entries.len() > MAX_FILES {
            warnings.push(Warning {
                message: format!(
                    "{} script files; only the first {MAX_FILES} by path were checked (pass \
                     `paths` to check others)",
                    entries.len()
                ),
                resource: None,
            });
            entries.truncate(MAX_FILES);
        }

        let host = ctx.daemon().studio();
        let memory = ctx.daemon().scripts();
        let project_id = session.project_id();
        let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        let git = GitAnswer::ask(host, project.folder(), &paths);
        warnings.extend(git.warning());

        let mut stopped: Option<OperationError> = None;
        if input.studio_id.is_none() && entries.iter().any(|e| e.mapping.script().is_some()) {
            warnings.push(Warning {
                message: "no Studio was given or remembered, so Studio wasn't read: every mapped \
                          file is not_checked (run `betterstudio connect`, or pass studio_id)"
                    .to_string(),
                resource: None,
            });
        }

        let mut files = Vec::with_capacity(entries.len());
        for entry in entries {
            let read = match RootCheck::resolve(roots, &entry.path) {
                Ok(resolved) if resolved.in_project_folder() => read_file(&resolved.path),
                Ok(_) => Ok(None),
                Err(refusal) => Err(std::io::Error::other(refusal.message)),
            };
            let (bytes, unreadable) = match read {
                Ok(bytes) => (bytes, false),
                Err(_) => (None, true),
            };
            let revision = bytes.as_deref().map(file_revision);
            let git_state = if bytes.is_some() {
                git.state(&entry.path)
            } else {
                GitStateName::NotAvailable
            };
            let script = entry.mapping.script().cloned();
            let mut studio_revision = None;
            let assessed = match (&entry.mapping, &script) {
                (FileMapping::Unmapped(reason), _) => Assessed {
                    state: FileState::Unmapped,
                    reason: Some(reason.as_str().to_string()),
                    matches: false,
                },
                (_, Some(_)) if unreadable => Assessed {
                    state: FileState::NotChecked,
                    reason: Some("file_unreadable".to_string()),
                    matches: false,
                },
                (_, Some(script)) => match (&input.studio_id, &stopped) {
                    (None, _) => Assessed {
                        state: FileState::NotChecked,
                        reason: Some("no_studio_chosen".to_string()),
                        matches: false,
                    },
                    (Some(_), Some(err)) => Assessed {
                        state: FileState::NotChecked,
                        reason: Some(code_name(err.code)),
                        matches: false,
                    },
                    (Some(studio_id), None) => {
                        let readback = Readback::read_through(host, studio_id, &script.studio_path);
                        if let Readback::Failed(err) = &readback
                            && studio_wide(err)
                        {
                            warnings.push(Warning {
                                message: format!(
                                    "Studio couldn't be read ({}: {}), so it wasn't asked about \
                                     this or later files: they are not_checked; revisions and \
                                     Git are still reported",
                                    code_name(err.code),
                                    err.message
                                ),
                                resource: None,
                            });
                            stopped = Some(err.clone());
                        }
                        if let Readback::Script(source) = &readback {
                            studio_revision = Some(studio_text_revision(&source.source));
                        }
                        let pending = memory.pending_write(project_id, &entry.path);
                        let assessed = assess(
                            script,
                            bytes.as_deref(),
                            revision.as_ref(),
                            &readback,
                            pending.as_ref(),
                        );
                        // Clear only a write whose bytes this check compared with Studio: one that
                        // landed since the file was read, or was recorded since, is kept.
                        if assessed.matches
                            && let Some(pending) = &pending
                            && revision.as_ref() == Some(&pending.revision)
                        {
                            memory.clear_write(project_id, &entry.path, &pending.revision);
                        }
                        assessed
                    }
                },
                (FileMapping::Mapped(_), None) => unreachable!("a mapped file has a script"),
            };
            memory.observe(
                project_id,
                &entry.path,
                Seen {
                    state: assessed.state.as_str().to_string(),
                    reason: assessed.reason.clone(),
                    revision: revision.clone(),
                    at: SystemTime::now(),
                },
            );
            files.push(FileCheck {
                path: entry.path,
                studio_path: script.as_ref().map(|s| s.studio_path.clone()),
                class_name: script.as_ref().map(|s| s.class.as_str().to_string()),
                run_context: script
                    .as_ref()
                    .and_then(|s| s.run_context)
                    .map(|rc| rc.as_str().to_string()),
                revision,
                studio_revision,
                git_state,
                state: assessed.state,
                reason: assessed.reason,
            });
        }

        let mut outcome = Outcome::output(SyncCheckOutput {
            tool: loaded.tool(),
            mapping_source: loaded.source(),
            studio_id: input.studio_id,
            warnings: loaded.notes(),
            git_head: git.head.clone(),
            files,
        });
        outcome.warnings = warnings;
        Ok(outcome)
    }
}
