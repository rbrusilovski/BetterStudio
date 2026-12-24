//! What `sync.check`, `sync.write_script` and `sync.status` share (decision 0009 rules 6–11): the
//! project's mapping, file revisions, Git, one script's readback from Studio, and the rule that
//! turns a file and Studio's text into a state.
//!
//! The filesystem adapter gives the mapping, revisions and Git; the Studio adapter gives the
//! source and the integration check. Neither knows the other (0009 rule 2): they meet here.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use betterstudio_adapter_filesystem::git::{Git, GitReport, GitState};
use betterstudio_adapter_filesystem::revision::normalised_digest;
use betterstudio_adapter_filesystem::{
    Comparison, MappedScript, Mapping, MappingWarning, RootCheck, SyncTool, compare,
};
use betterstudio_adapter_studio::scripts::Integration;
use betterstudio_adapter_studio::{ScriptSource, errors};
use betterstudio_protocol::{ErrorCode, OperationError, Revision, Warning};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use super::memory::{Prior, Written};
use crate::ops::studio::StudioHost;
use crate::paths::ProjectRoots;

/// At most this many files are checked or listed; more are left out with a warning (0009 rule
/// 11).
pub const MAX_FILES: usize = 500;

/// The sync tool a project uses, as results name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolName {
    /// Rojo, from its project file.
    Rojo,
    /// Roblox Studio's Script Sync, declared in `.betterstudio/sync.json`.
    ScriptSync,
    /// No sync tool: every script file is `unmapped` (reason `no_sync_tool`).
    None,
}

impl ToolName {
    /// The name for a mapping's tool.
    pub fn of(tool: Option<SyncTool>) -> Self {
        match tool {
            Some(SyncTool::Rojo) => ToolName::Rojo,
            Some(SyncTool::ScriptSync) => ToolName::ScriptSync,
            None => ToolName::None,
        }
    }
}

/// Something the mapping couldn't use (0009 rules 4 and 5); the rest still works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MappingNote {
    /// What kind of problem, such as `path_outside_project`, `unsupported` or `ignored`.
    pub reason: String,
    /// The path or mapping entry it is about, relative to the project folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// What went wrong, for people.
    pub message: String,
}

impl MappingNote {
    fn from_warning(warning: &MappingWarning) -> Self {
        Self {
            reason: warning.reason.as_str().to_string(),
            path: warning.path.clone(),
            message: warning.message.clone(),
        }
    }
}

/// A file's Git state (0009 rule 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitStateName {
    /// In the repository with no change.
    Tracked,
    /// Any staged or unstaged change, a new file added to the index included.
    Modified,
    /// Not in the repository and not ignored.
    Untracked,
    /// Ignored by a `.gitignore` or exclude rule.
    Ignored,
    /// Git didn't answer (see the result's warnings), or the file doesn't exist.
    NotAvailable,
}

/// The project's mapping, or no tool with the reason it couldn't be loaded.
pub struct Loaded {
    /// The mapping; one with no tool when it couldn't be loaded.
    pub mapping: Option<Mapping>,
    /// The mapping file's problem, when it couldn't be loaded at all (0009 rule 5).
    pub error: Option<OperationError>,
}

impl Loaded {
    /// Loads the project's mapping through core's path check.
    pub fn load(roots: &ProjectRoots) -> Self {
        match Mapping::load(roots) {
            Ok(mapping) => Self {
                mapping: Some(mapping),
                error: None,
            },
            Err(err) => Self {
                mapping: None,
                error: Some(err.to_operation_error()),
            },
        }
    }

    /// The tool, or `none`.
    pub fn tool(&self) -> ToolName {
        ToolName::of(self.mapping.as_ref().and_then(Mapping::tool))
    }

    /// The file the mapping came from.
    pub fn source(&self) -> Option<String> {
        self.mapping
            .as_ref()
            .and_then(|m| m.source_file())
            .map(str::to_string)
    }

    /// The mapping's own warnings, then the load failure, if any.
    pub fn notes(&self) -> Vec<MappingNote> {
        let mut notes: Vec<MappingNote> = self
            .mapping
            .iter()
            .flat_map(|m| m.warnings())
            .map(MappingNote::from_warning)
            .collect();
        if let Some(err) = &self.error {
            notes.push(MappingNote {
                reason: details_str(err, "reason")
                    .unwrap_or("unreadable")
                    .to_string(),
                path: details_str(err, "file").map(str::to_string),
                message: format!(
                    "the mapping couldn't be read, so no file is mapped: {}",
                    err.message
                ),
            });
        }
        notes
    }

    /// One envelope warning when there is no sync tool or the mapping couldn't be read.
    pub fn warning(&self) -> Option<Warning> {
        if let Some(err) = &self.error {
            return Some(Warning {
                message: format!(
                    "the project's sync mapping couldn't be read ({}), so every script file is \
                     unmapped; fix it, or run `betterstudio sync map` again",
                    err.message
                ),
                resource: None,
            });
        }
        (self.tool() == ToolName::None).then(|| Warning {
            message: "no sync tool is set up for this project (no .betterstudio/sync.json and no \
                      default.project.json), so every script file is unmapped; see `betterstudio \
                      sync map` or add a Rojo project file"
                .to_string(),
            resource: None,
        })
    }
}

/// A string in an error's `details`.
pub fn details_str<'a>(err: &'a OperationError, key: &str) -> Option<&'a str> {
    err.details.as_ref()?.get(key)?.as_str()
}

/// An error code's `snake_case` name.
pub fn code_name(code: ErrorCode) -> String {
    match serde_json::to_value(code) {
        Ok(Value::String(name)) => name,
        _ => "internal".into(),
    }
}

/// A file's bytes now: `Ok(None)` when it doesn't exist.
pub fn read_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// A file's bytes, by its path relative to the project folder, checked through the roots again.
pub fn read_relative(roots: &ProjectRoots, relative: &str) -> io::Result<Option<Vec<u8>>> {
    match RootCheck::resolve(roots, relative) {
        Ok(resolved) => read_file(&resolved.path),
        Err(refusal) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            refusal.message,
        )),
    }
}

/// Git's answer for `paths`, through the daemon's runtime. Anything that goes wrong is
/// `not_available`, never an error (0009 rule 10).
pub struct GitAnswer {
    /// `HEAD`, when Git answered and the repository has a commit.
    pub head: Option<String>,
    files: Option<BTreeMap<String, GitState>>,
    /// Why Git's answer isn't available.
    pub unavailable: Option<String>,
}

impl GitAnswer {
    /// Asks Git about `paths` (relative to `folder`). With no paths, asks only for `HEAD`.
    pub fn ask(host: &StudioHost, folder: &Path, paths: &[String]) -> Self {
        let report =
            host.run(Git::new().report(folder, paths))
                .unwrap_or(GitReport::NotAvailable {
                    reason: betterstudio_adapter_filesystem::GitUnavailable::Failed,
                });
        match report {
            GitReport::Available { head, files } => Self {
                head,
                files: Some(files),
                unavailable: None,
            },
            GitReport::NotAvailable { reason } => Self {
                head: None,
                files: None,
                unavailable: Some(reason.as_str().to_string()),
            },
        }
    }

    /// One file's state.
    pub fn state(&self, path: &str) -> GitStateName {
        let Some(files) = &self.files else {
            return GitStateName::NotAvailable;
        };
        let state = files.get(path).or_else(|| {
            let want = path.to_lowercase();
            files
                .iter()
                .find(|(p, _)| cfg!(any(windows, target_os = "macos")) && p.to_lowercase() == want)
                .map(|(_, s)| s)
        });
        match state {
            Some(GitState::Tracked) => GitStateName::Tracked,
            Some(GitState::Modified) => GitStateName::Modified,
            Some(GitState::Untracked) => GitStateName::Untracked,
            Some(GitState::Ignored) => GitStateName::Ignored,
            None => GitStateName::NotAvailable,
        }
    }

    /// The warning when Git didn't answer.
    pub fn warning(&self) -> Option<Warning> {
        self.unavailable.as_ref().map(|reason| Warning {
            message: format!(
                "Git's state isn't available ({reason}); every git_state is not_available, and \
                 everything else is reported"
            ),
            resource: None,
        })
    }
}

/// What reading one script back from Studio found.
pub enum Readback {
    /// The script, with its source.
    Script(Box<ScriptSource>),
    /// Nothing at the path (`instance_not_found`).
    Missing,
    /// Something stopped the read.
    Failed(OperationError),
}

impl Readback {
    /// [`Self::read`], and once more, on a new server, if the server went away under it. Calls
    /// share it (decision 0014 rule 1), so another agent's call may have taken it down, which says
    /// nothing about this script.
    pub fn read_through(host: &StudioHost, studio_id: &str, studio_path: &str) -> Self {
        match Self::read(host, studio_id, studio_path) {
            Self::Failed(err)
                if err.code == ErrorCode::NotConnected && errors::connection_broke(&err) =>
            {
                Self::read(host, studio_id, studio_path)
            }
            read => read,
        }
    }

    /// Reads the script at `studio_path` in `studio_id`: one `inspect_instance`, one
    /// `search_game_tree` and one `script_read`, no Luau (0009 rules 7 and 11). A daemon that is
    /// stopping ends it in time for the caller to be answered.
    pub fn read(host: &StudioHost, studio_id: &str, studio_path: &str) -> Self {
        let adapter = host.adapter();
        let read = adapter.read_script_source(studio_id, studio_path);
        let read = match host.run(adapter.read_before_the_daemon_stops(Some(studio_id), read)) {
            Ok(read) => read,
            Err(err) => return Readback::Failed(err),
        };
        match read {
            Ok(source) => Readback::Script(Box::new(source)),
            Err(err)
                if err.code == ErrorCode::InvalidRequest
                    && details_str(&err, "reply") == Some("instance_not_found") =>
            {
                Readback::Missing
            }
            Err(err) => Readback::Failed(err),
        }
    }
}

/// Whether an error means Studio as a whole can't be read now (as opposed to one script), so a
/// check stops asking it.
pub fn studio_wide(err: &OperationError) -> bool {
    matches!(
        err.code,
        ErrorCode::NotConnected
            | ErrorCode::CapabilityUnavailable
            | ErrorCode::Timeout
            | ErrorCode::Internal
            | ErrorCode::PermissionDenied
    )
}

/// A script file's state, as `sync.check` reports it (0009 rule 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// The file holds bytes this daemon wrote, and Studio still holds the text they replaced:
    /// the sync tool hasn't delivered yet (0009 rule 8, "behind").
    Written,
    /// Studio's source matches the file, but the script isn't integrated (`reason` says why).
    Synced,
    /// Studio's source matches the file, and the script is where the mapping says, with the
    /// expected class and run context, and enabled.
    Integrated,
    /// Studio's source differs from the file and BetterStudio can't tell which side changed.
    StudioDiffers,
    /// Studio has no script at the mapped path.
    MissingInStudio,
    /// The file maps to no Studio script (`reason` says why).
    Unmapped,
    /// Studio wasn't read for this file (`reason` says why).
    NotChecked,
}

impl FileState {
    /// The `snake_case` name.
    pub fn as_str(self) -> &'static str {
        match self {
            FileState::Written => "written",
            FileState::Synced => "synced",
            FileState::Integrated => "integrated",
            FileState::StudioDiffers => "studio_differs",
            FileState::MissingInStudio => "missing_in_studio",
            FileState::Unmapped => "unmapped",
            FileState::NotChecked => "not_checked",
        }
    }
}

/// A state and its reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessed {
    /// The state.
    pub state: FileState,
    /// Why, for every state but `integrated`.
    pub reason: Option<String>,
    /// Whether Studio has the file's text, so a pending write can be forgotten.
    pub matches: bool,
}

impl Assessed {
    fn new(state: FileState, reason: &str) -> Self {
        Self {
            state,
            reason: Some(reason.to_string()),
            matches: false,
        }
    }
}

/// Whether Studio's text is a text a pending write of this daemon replaced (the write's own, or
/// one an earlier write that Studio was still behind replaced), while the file is still at the
/// revision that write left (0009 rule 8, "behind").
pub fn behind(pending: Option<&Written>, current: Option<&Revision>, studio: Option<&str>) -> bool {
    let Some(pending) = pending else {
        return false;
    };
    if current != Some(&pending.revision) {
        return false;
    }
    let digest = studio.map(normalised_digest);
    pending.priors.iter().any(|prior| match (prior, &digest) {
        (Prior::Created, None) => true,
        (Prior::Text(replaced), Some(digest)) => replaced == digest,
        _ => false,
    })
}

/// The state of a mapped file from its bytes now and what Studio returned (0009 rules 6–8).
pub fn assess(
    script: &MappedScript,
    file: Option<&[u8]>,
    current: Option<&Revision>,
    readback: &Readback,
    pending: Option<&Written>,
) -> Assessed {
    match readback {
        Readback::Script(source) => {
            let Some(bytes) = file else {
                return Assessed::new(FileState::StudioDiffers, "file_missing");
            };
            match compare(bytes, &source.source) {
                Comparison::Matches => {
                    let integration = source.integration(
                        script.class.as_str(),
                        script.run_context.map(|rc| rc.as_str()),
                    );
                    let mut assessed = match integration {
                        Ok(Integration::Integrated) => Assessed {
                            state: FileState::Integrated,
                            reason: None,
                            matches: true,
                        },
                        Ok(Integration::NotIntegrated { reason }) => {
                            Assessed::new(FileState::Synced, reason.code())
                        }
                        Err(err) => Assessed::new(FileState::Synced, &code_name(err.code)),
                    };
                    assessed.matches = true;
                    assessed
                }
                comparison => {
                    if behind(pending, current, Some(&source.source)) {
                        Assessed::new(FileState::Written, "not_synced_yet")
                    } else if comparison == Comparison::NotUtf8 {
                        Assessed::new(FileState::StudioDiffers, "not_utf8")
                    } else {
                        Assessed::new(FileState::StudioDiffers, "content_differs")
                    }
                }
            }
        }
        Readback::Missing => {
            if behind(pending, current, None) {
                Assessed::new(FileState::Written, "not_synced_yet")
            } else if file.is_none() {
                Assessed::new(FileState::MissingInStudio, "file_missing")
            } else {
                Assessed::new(FileState::MissingInStudio, "instance_not_found")
            }
        }
        Readback::Failed(err) => match details_str(err, "reply").or(details_str(err, "reason")) {
            Some("not_a_script") => Assessed::new(FileState::MissingInStudio, "not_a_script"),
            Some("ambiguous_path") => Assessed::new(FileState::NotChecked, "ambiguous_path"),
            _ => Assessed::new(FileState::NotChecked, &code_name(err.code)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_adapter_filesystem::file_revision;

    #[test]
    fn sync_behind_only_while_the_file_is_at_the_written_revision() {
        let written = Written::new(
            file_revision(b"new\n"),
            Vec::new(),
            Prior::Text(normalised_digest("old\n")),
        );
        let at = Some(&written.revision);
        // Studio still has the replaced text, CRLF or not: behind.
        assert!(behind(Some(&written), at, Some("old")));
        assert!(behind(Some(&written), at, Some("old\r\n")));
        // Anything else is a difference, not lag.
        assert!(!behind(Some(&written), at, Some("someone typed\nold\n")));
        assert!(!behind(Some(&written), at, None));
        // The file moved on since the write: no longer this daemon's write.
        let other = file_revision(b"edited by hand\n");
        assert!(!behind(Some(&written), Some(&other), Some("old\n")));
        assert!(!behind(None, at, Some("old\n")));
        // A created file is behind while Studio has no script.
        let created = Written::new(file_revision(b"new\n"), Vec::new(), Prior::Created);
        assert!(behind(Some(&created), Some(&created.revision), None));
        assert!(!behind(Some(&created), Some(&created.revision), Some("x")));
        let binary = Written::new(file_revision(b"new\n"), Vec::new(), Prior::NotUtf8);
        assert!(!behind(Some(&binary), Some(&binary.revision), Some("x")));
        // A second write while Studio was still behind the first: Studio holding either
        // replaced text is lag; any other text is still a difference.
        let second = Written::new(
            file_revision(b"v2\n"),
            written.priors.clone(),
            Prior::Text(normalised_digest("new\n")),
        );
        let at = Some(&second.revision);
        assert!(behind(Some(&second), at, Some("old\n")));
        assert!(behind(Some(&second), at, Some("new\n")));
        assert!(!behind(Some(&second), at, Some("someone typed\nold\n")));
        assert!(!behind(Some(&second), at, None));
        let after_create = Written::new(
            file_revision(b"v2\n"),
            created.priors.clone(),
            Prior::Text(normalised_digest("new\n")),
        );
        assert!(behind(
            Some(&after_create),
            Some(&after_create.revision),
            None
        ));
    }
}
