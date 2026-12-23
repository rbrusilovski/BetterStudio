//! Which Studio script each script file becomes, for a Rojo project or a declared Script Sync
//! mapping, and back (decision 0009 rules 3–5).
//!
//! [`Mapping::load`] reads `.betterstudio/sync.json` if present, else `default.project.json`
//! (Rojo), else reports no sync tool. Every path a mapping names, and every link met while
//! listing a mapped folder, goes through [`RootCheck`] before it is read or listed; an entry that
//! reaches outside is refused for that entry and the rest still loads. Nothing a mapping names is
//! ever run.

pub mod naming;
mod rojo;
pub mod sync_file;
mod walk;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{self, Read};

use betterstudio_protocol::{ErrorCode, OperationError};
use serde_json::{Value, json};

pub use naming::{Naming, RunContext, ScriptClass, ScriptKind};
pub use sync_file::{
    SYNC_FILE, SYNC_FORMAT_VERSION, SyncFile, SyncFolder, SyncMappingProblem, SyncMappingRule,
    is_dot_path, same_sync_dir, validate_sync_file,
};

use crate::roots::{self, PathRefusal, Resolved, RootCheck, path_key};
use naming::FileName;

/// Rojo's default project file, in the project folder.
pub const DEFAULT_PROJECT_FILE: &str = "default.project.json";

/// A mapping file larger than this is refused as a whole (decision 0009 rule 5).
pub const MAX_MAPPING_FILE_BYTES: u64 = 1024 * 1024;

/// A mapping file nested deeper than this is refused as a whole (decision 0009 rule 5).
pub const MAX_MAPPING_DEPTH: usize = 64;

/// A mapped folder deeper than this below its mapping entry isn't listed further.
pub const MAX_FOLDER_DEPTH: usize = 64;

/// Listing stops after this many folder entries, with a warning.
pub const MAX_LISTED_ENTRIES: usize = 100_000;

/// The sync tool a project uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncTool {
    /// Rojo.
    Rojo,
    /// Roblox Studio's built-in Script Sync.
    ScriptSync,
}

impl SyncTool {
    /// `rojo` or `script_sync`.
    pub fn as_str(self) -> &'static str {
        match self {
            SyncTool::Rojo => "rojo",
            SyncTool::ScriptSync => "script_sync",
        }
    }
}

/// Why a file has no Studio script (decision 0009 rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnmappedReason {
    /// The project has no sync tool.
    NoSyncTool,
    /// Another file or folder in the same folder maps to the same name, compared
    /// case-insensitively, or one of its folders does.
    DuplicateName,
    /// More than one `init.*` script in one folder.
    DuplicateInit,
    /// A `.` is left in the name (or a folder's name) after removing the suffix, which a dot
    /// path can't name.
    NameHasDot,
    /// The name (or a folder's name) is empty or holds a character the tool can't sync.
    InvalidName,
    /// The file matches no row of the tool's naming table.
    NotAScript,
    /// The file is under an extra root outside the project folder.
    OutsideProjectFolder,
    /// The path reaches outside the project's roots (through a link).
    PathOutsideProject,
    /// The file is in no folder the mapping covers.
    NotInMapping,
    /// A feature BetterStudio doesn't support (`.plugin.*` scripts, nested Rojo projects).
    Unsupported,
}

impl UnmappedReason {
    /// A short snake_case name.
    pub fn as_str(self) -> &'static str {
        match self {
            UnmappedReason::NoSyncTool => "no_sync_tool",
            UnmappedReason::DuplicateName => "duplicate_name",
            UnmappedReason::DuplicateInit => "duplicate_init",
            UnmappedReason::NameHasDot => "name_has_dot",
            UnmappedReason::InvalidName => "invalid_name",
            UnmappedReason::NotAScript => "not_a_script",
            UnmappedReason::OutsideProjectFolder => "outside_project_folder",
            UnmappedReason::PathOutsideProject => "path_outside_project",
            UnmappedReason::NotInMapping => "not_in_mapping",
            UnmappedReason::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for UnmappedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a warning is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WarningReason {
    /// A path in the mapping, or a link in a mapped folder, reaches outside the roots.
    PathOutsideProject,
    /// A path in the mapping is under an extra root outside the project folder.
    OutsideProjectFolder,
    /// A path in the mapping doesn't exist, or isn't the kind of entry it should be.
    MissingPath,
    /// A feature BetterStudio doesn't support; its files are unmapped.
    Unsupported,
    /// A setting BetterStudio ignores (`$properties`, `$ignoreUnknownInstances`, meta files,
    /// `globIgnorePaths`).
    Ignored,
    /// A name in the mapping holds a `.`.
    NameHasDot,
    /// A name in the mapping is empty or holds a character the tool can't sync, or a file name
    /// isn't valid UTF-8.
    InvalidName,
    /// A Rojo project's root isn't a `DataModel`, so it isn't a place.
    NotAPlace,
    /// A `studio_path` in `sync.json` isn't a dot path of non-empty names.
    InvalidStudioPath,
    /// Two `sync.json` folders overlap.
    OverlappingFolders,
    /// Two `sync.json` folders name the same `studio_path`.
    DuplicateStudioPath,
    /// A mapped folder is nested too deeply, or too many entries were listed.
    TooMany,
    /// A malformed entry in the mapping was skipped.
    Malformed,
}

impl WarningReason {
    /// A short snake_case name.
    pub fn as_str(self) -> &'static str {
        match self {
            WarningReason::PathOutsideProject => "path_outside_project",
            WarningReason::OutsideProjectFolder => "outside_project_folder",
            WarningReason::MissingPath => "missing_path",
            WarningReason::Unsupported => "unsupported",
            WarningReason::Ignored => "ignored",
            WarningReason::NameHasDot => "name_has_dot",
            WarningReason::InvalidName => "invalid_name",
            WarningReason::NotAPlace => "not_a_place",
            WarningReason::InvalidStudioPath => "invalid_studio_path",
            WarningReason::OverlappingFolders => "overlapping_folders",
            WarningReason::DuplicateStudioPath => "duplicate_studio_path",
            WarningReason::TooMany => "too_many",
            WarningReason::Malformed => "malformed",
        }
    }
}

/// Something the mapping couldn't use, kept so the rest still works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingWarning {
    /// What kind of problem.
    pub reason: WarningReason,
    /// The path or mapping entry it is about, as written or relative to the project folder.
    pub path: Option<String>,
    /// What went wrong, for people. Never holds a file's contents or a full path.
    pub message: String,
}

/// A script file's Studio script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedScript {
    /// The script's dot path, as decision 0007 uses, such as `ServerScriptService.Door`.
    pub studio_path: String,
    /// Its class.
    pub class: ScriptClass,
    /// Its `RunContext`, where the tool's table gives one.
    pub run_context: Option<RunContext>,
}

/// What a file maps to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileMapping {
    /// A Studio script.
    Mapped(MappedScript),
    /// No Studio script, and why.
    Unmapped(UnmappedReason),
}

impl FileMapping {
    /// The script, if mapped.
    pub fn script(&self) -> Option<&MappedScript> {
        match self {
            FileMapping::Mapped(script) => Some(script),
            FileMapping::Unmapped(_) => None,
        }
    }
}

/// One script file and what it maps to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Relative to the project folder, with `/` separators.
    pub path: String,
    /// Its Studio script, or why it has none.
    pub mapping: FileMapping,
}

/// A project's mapping from script files to Studio scripts.
#[derive(Debug, Clone)]
pub struct Mapping {
    tool: Option<SyncTool>,
    naming: Option<Naming>,
    source_file: Option<String>,
    project_file: Option<String>,
    warnings: Vec<MappingWarning>,
    files: Vec<FileEntry>,
    rules: Vec<Rule>,
    /// Every Studio path the mapping makes, lowercased, with how many entries make it.
    names: HashMap<String, usize>,
    /// The lowercased Studio paths more than one entry makes.
    duplicates: HashSet<String>,
}

/// A mapping entry: a folder or one file, and the Studio path it maps to.
#[derive(Debug, Clone)]
struct Rule {
    /// The folder or file, relative to the project folder, links resolved.
    relative: String,
    studio_path: String,
    is_file: bool,
    /// A reason every file under this entry is unmapped, if any.
    inherited: Option<UnmappedReason>,
}

/// Why the mapping couldn't be loaded at all (decision 0009 rule 5). Readers report it as a
/// warning and keep working.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingError {
    /// The mapping file, relative to the project folder.
    pub file: String,
    /// What went wrong.
    pub kind: MappingErrorKind,
}

/// What went wrong loading a mapping file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingErrorKind {
    /// The root check refused the file's path.
    Refused(PathRefusal),
    /// The file is under an extra root, not the project folder.
    OutsideProjectFolder,
    /// `sync.json` names a project file that doesn't exist.
    Missing,
    /// The path is a folder, not a file.
    NotAFile,
    /// The file couldn't be read.
    Unreadable(io::ErrorKind),
    /// Larger than [`MAX_MAPPING_FILE_BYTES`].
    TooLarge,
    /// Nested deeper than [`MAX_MAPPING_DEPTH`].
    TooDeep,
    /// Not JSON, at this line and column.
    Malformed {
        /// 1-based line.
        line: usize,
        /// 1-based column.
        column: usize,
    },
    /// Not a JSON object.
    NotAnObject,
    /// `format_version` isn't 1.
    UnsupportedFormatVersion,
    /// JSON, but not the shape the file must have (an unknown field, a missing one, a wrong
    /// type), at this line and column.
    InvalidShape {
        /// 1-based line.
        line: usize,
        /// 1-based column.
        column: usize,
    },
}

impl MappingError {
    fn new(file: &str, kind: MappingErrorKind) -> Self {
        Self {
            file: file.to_string(),
            kind,
        }
    }

    /// The 0005 error code.
    pub fn code(&self) -> ErrorCode {
        match &self.kind {
            MappingErrorKind::Refused(refusal) => refusal.code,
            MappingErrorKind::OutsideProjectFolder => ErrorCode::PathOutsideProject,
            MappingErrorKind::Unreadable(io::ErrorKind::PermissionDenied) => {
                ErrorCode::PermissionDenied
            }
            MappingErrorKind::Unreadable(_) => ErrorCode::Internal,
            _ => ErrorCode::InvalidRequest,
        }
    }

    /// A short snake_case name for `details.reason`.
    pub fn reason(&self) -> &str {
        match &self.kind {
            MappingErrorKind::Refused(refusal) => &refusal.reason,
            MappingErrorKind::OutsideProjectFolder => "outside_project_folder",
            MappingErrorKind::Missing => "missing",
            MappingErrorKind::NotAFile => "not_a_file",
            MappingErrorKind::Unreadable(_) => "unreadable",
            MappingErrorKind::TooLarge => "too_large",
            MappingErrorKind::TooDeep => "too_deep",
            MappingErrorKind::Malformed { .. } => "malformed",
            MappingErrorKind::NotAnObject => "not_an_object",
            MappingErrorKind::UnsupportedFormatVersion => "unsupported_format_version",
            MappingErrorKind::InvalidShape { .. } => "invalid_shape",
        }
    }

    /// The 0005 error, naming the file and the reason in `details`.
    pub fn to_operation_error(&self) -> OperationError {
        OperationError {
            code: self.code(),
            message: self.to_string(),
            resource: None,
            details: Some(json!({ "file": self.file, "reason": self.reason() })),
            retriable: false,
        }
    }
}

impl fmt::Display for MappingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = &self.file;
        match &self.kind {
            MappingErrorKind::Refused(refusal) => {
                write!(f, "`{file}` refused: {}", refusal.message)
            }
            MappingErrorKind::OutsideProjectFolder => {
                write!(f, "`{file}` is outside the project folder")
            }
            MappingErrorKind::Missing => write!(f, "`{file}` doesn't exist"),
            MappingErrorKind::NotAFile => write!(f, "`{file}` is a folder, not a file"),
            MappingErrorKind::Unreadable(kind) => write!(f, "`{file}` can't be read: {kind}"),
            MappingErrorKind::TooLarge => write!(
                f,
                "`{file}` is larger than {MAX_MAPPING_FILE_BYTES} bytes, so it isn't read"
            ),
            MappingErrorKind::TooDeep => write!(
                f,
                "`{file}` is nested more than {MAX_MAPPING_DEPTH} levels deep, so it isn't read"
            ),
            MappingErrorKind::Malformed { line, column } => {
                write!(
                    f,
                    "`{file}` isn't valid JSON (line {line}, column {column})"
                )
            }
            MappingErrorKind::NotAnObject => write!(f, "`{file}` isn't a JSON object"),
            MappingErrorKind::UnsupportedFormatVersion => write!(
                f,
                "`{file}` has a format_version this build doesn't read (it reads {SYNC_FORMAT_VERSION})"
            ),
            MappingErrorKind::InvalidShape { line, column } => write!(
                f,
                "`{file}` doesn't have the expected fields (line {line}, column {column})"
            ),
        }
    }
}

impl std::error::Error for MappingError {}

impl Mapping {
    /// Loads the project's mapping: `.betterstudio/sync.json` if present, else
    /// `default.project.json` (Rojo), else no sync tool (decision 0009 rule 3). The project
    /// folder is the one `roots` resolves relative paths against.
    pub fn load(roots: &dyn RootCheck) -> Result<Mapping, MappingError> {
        if let Some((resolved, text)) = read_mapping_file(roots, SYNC_FILE)? {
            let value = parse_json(SYNC_FILE, &text)?;
            let Value::Object(fields) = &value else {
                return Err(MappingError::new(SYNC_FILE, MappingErrorKind::NotAnObject));
            };
            if !fields
                .get("format_version")
                .and_then(Value::as_u64)
                .is_some_and(sync_file::format_version_supported)
            {
                return Err(MappingError::new(
                    SYNC_FILE,
                    MappingErrorKind::UnsupportedFormatVersion,
                ));
            }
            let file: SyncFile = serde_json::from_str(strip_bom(&text)).map_err(|err| {
                MappingError::new(
                    SYNC_FILE,
                    MappingErrorKind::InvalidShape {
                        line: err.line(),
                        column: err.column(),
                    },
                )
            })?;
            let mut builder = Builder::new(Some(resolved.relative));
            match file {
                SyncFile::ScriptSync {
                    format_version,
                    folders,
                } => {
                    builder.script_sync(roots, format_version, &folders);
                }
                SyncFile::Rojo { project_file, .. } => {
                    let project = project_file.as_deref().unwrap_or(DEFAULT_PROJECT_FILE);
                    let Some((resolved, text)) = read_mapping_file(roots, project)? else {
                        return Err(MappingError::new(project, MappingErrorKind::Missing));
                    };
                    let value = parse_json(project, &text)?;
                    builder.rojo(roots, &resolved, &value);
                }
            }
            return Ok(builder.finish());
        }
        if let Some((resolved, text)) = read_mapping_file(roots, DEFAULT_PROJECT_FILE)? {
            let value = parse_json(DEFAULT_PROJECT_FILE, &text)?;
            let mut builder = Builder::new(Some(resolved.relative.clone()));
            builder.rojo(roots, &resolved, &value);
            return Ok(builder.finish());
        }
        Ok(Builder::new(None).finish())
    }

    /// The sync tool, or `None` when the project has none.
    pub fn tool(&self) -> Option<SyncTool> {
        self.tool
    }

    /// The naming rules in use, or `None` when the project has no sync tool.
    pub fn naming(&self) -> Option<Naming> {
        self.naming
    }

    /// The file the mapping came from (`.betterstudio/sync.json` or the Rojo project file),
    /// relative to the project folder.
    pub fn source_file(&self) -> Option<&str> {
        self.source_file.as_deref()
    }

    /// For Rojo, the project file, relative to the project folder.
    pub fn project_file(&self) -> Option<&str> {
        self.project_file.as_deref()
    }

    /// What the mapping couldn't use.
    pub fn warnings(&self) -> &[MappingWarning] {
        &self.warnings
    }

    /// Every Luau file in the mapped folders and files, mapped or not, sorted by path.
    pub fn files(&self) -> &[FileEntry] {
        &self.files
    }

    /// The files that map to a Studio script, sorted by path.
    pub fn mapped_files(&self) -> impl Iterator<Item = (&str, &MappedScript)> {
        self.files
            .iter()
            .filter_map(|entry| entry.mapping.script().map(|s| (entry.path.as_str(), s)))
    }

    /// What a path an operation received maps to: resolved and checked through `roots` first.
    /// Works for files that don't exist yet, by the tool's naming rules.
    pub fn lookup(&self, roots: &dyn RootCheck, input: &str) -> Result<FileEntry, PathRefusal> {
        let resolved = roots.resolve(input)?;
        Ok(self.lookup_resolved(&resolved))
    }

    /// What an already resolved path maps to.
    pub fn lookup_resolved(&self, resolved: &Resolved) -> FileEntry {
        let mapping = if resolved.in_project_folder() {
            self.lookup_relative(&resolved.relative)
        } else {
            FileMapping::Unmapped(UnmappedReason::OutsideProjectFolder)
        };
        FileEntry {
            path: resolved.relative.clone(),
            mapping,
        }
    }

    /// What a path relative to the project folder (with `/`, links resolved) maps to.
    pub fn lookup_relative(&self, relative: &str) -> FileMapping {
        let key = path_key(relative);
        if let Some(entry) = self.files.iter().find(|e| path_key(&e.path) == key) {
            return entry.mapping.clone();
        }
        self.compute(relative)
    }

    /// The file a Studio dot path comes from, if one maps to it (compared exactly, then
    /// case-insensitively).
    pub fn reverse(&self, studio_path: &str) -> Option<&FileEntry> {
        let mapped = || {
            self.files
                .iter()
                .filter_map(|e| e.mapping.script().map(|s| (e, s)))
        };
        mapped()
            .find(|(_, s)| s.studio_path == studio_path)
            .or_else(|| {
                let want = studio_path.to_lowercase();
                mapped().find(|(_, s)| s.studio_path.to_lowercase() == want)
            })
            .map(|(e, _)| e)
    }

    /// The mapping for a file that wasn't listed (usually one about to be created).
    fn compute(&self, relative: &str) -> FileMapping {
        let Some(naming) = self.naming else {
            return FileMapping::Unmapped(UnmappedReason::NoSyncTool);
        };
        let unmapped = FileMapping::Unmapped;
        let file_name = relative.rsplit('/').next().unwrap_or(relative);
        if !naming::is_luau_file(file_name) {
            return unmapped(UnmappedReason::NotAScript);
        }
        // A single-file entry, else the deepest folder entry holding the path.
        if let Some(rule) = self
            .rules
            .iter()
            .find(|r| r.is_file && path_key(&r.relative) == path_key(relative))
        {
            return match (rule.inherited, naming::classify(file_name, naming)) {
                (Some(reason), _) => unmapped(reason),
                (None, FileName::Script { kind, .. } | FileName::Init(kind)) => {
                    self.checked(rule.studio_path.clone(), kind)
                }
                _ => unmapped(UnmappedReason::Unsupported),
            };
        }
        let Some((rule, rest)) = self
            .rules
            .iter()
            .filter(|r| !r.is_file)
            .filter_map(|r| roots::strip_dir(relative, &r.relative).map(|rest| (r, rest)))
            .filter(|(_, rest)| !rest.is_empty())
            .max_by_key(|(r, _)| r.relative.len())
        else {
            return unmapped(UnmappedReason::NotInMapping);
        };
        if let Some(reason) = rule.inherited {
            return unmapped(reason);
        }
        let parts: Vec<&str> = rest.split('/').collect();
        let (file_name, dirs) = parts.split_last().expect("rest isn't empty");
        let mut studio_path = rule.studio_path.clone();
        for dir in dirs {
            if walk::SKIPPED_FOLDERS.contains(dir) {
                return unmapped(UnmappedReason::NotInMapping);
            }
            if let Some(reason) = naming::name_problem(dir, naming) {
                return unmapped(reason);
            }
            studio_path = dot_join(&studio_path, dir);
        }
        match naming::classify(file_name, naming) {
            FileName::Script { name, kind } => {
                if let Some(reason) = naming::name_problem(&name, naming) {
                    return unmapped(reason);
                }
                let studio_path = dot_join(&studio_path, &name);
                if self.names.contains_key(&studio_path.to_lowercase()) {
                    return unmapped(UnmappedReason::DuplicateName);
                }
                self.checked(studio_path, kind)
            }
            FileName::Init(kind) => {
                let parent = relative.rsplit_once('/').map_or(".", |(p, _)| p);
                let other_init = self.files.iter().any(|e| {
                    let (dir, name) = e.path.rsplit_once('/').unwrap_or((".", &e.path));
                    path_key(dir) == path_key(parent)
                        && matches!(naming::classify(name, naming), FileName::Init(_))
                });
                if other_init {
                    return unmapped(UnmappedReason::DuplicateInit);
                }
                if studio_path.is_empty() {
                    return unmapped(UnmappedReason::Unsupported);
                }
                self.checked(studio_path, kind)
            }
            FileName::UnsupportedScript => unmapped(UnmappedReason::Unsupported),
            FileName::NotAScript { .. } => unmapped(UnmappedReason::NotAScript),
        }
    }

    /// A mapped script, unless one of the folders on its path is a duplicate.
    fn checked(&self, studio_path: String, kind: ScriptKind) -> FileMapping {
        if has_duplicate_ancestor(&self.duplicates, &studio_path) {
            return FileMapping::Unmapped(UnmappedReason::DuplicateName);
        }
        FileMapping::Mapped(MappedScript {
            studio_path,
            class: kind.class,
            run_context: kind.run_context,
        })
    }
}

/// `a.b` from `a` and `b`; `b` when `a` is empty (the place itself).
fn dot_join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}.{name}")
    }
}

/// Whether the path or any of its ancestors is in `duplicates` (lowercased).
fn has_duplicate_ancestor(duplicates: &HashSet<String>, studio_path: &str) -> bool {
    if duplicates.is_empty() {
        return false;
    }
    let lower = studio_path.to_lowercase();
    let mut end = 0;
    for part in lower.split('.') {
        end += part.len();
        if duplicates.contains(&lower[..end]) {
            return true;
        }
        end += 1;
    }
    false
}

/// Collects a mapping while it is read.
struct Builder {
    tool: Option<SyncTool>,
    naming: Option<Naming>,
    source_file: Option<String>,
    project_file: Option<String>,
    warnings: Vec<MappingWarning>,
    files: Vec<FileEntry>,
    rules: Vec<Rule>,
    names: HashMap<String, usize>,
    listed: usize,
}

impl Builder {
    fn new(source_file: Option<String>) -> Self {
        Self {
            tool: None,
            naming: None,
            source_file,
            project_file: None,
            warnings: Vec::new(),
            files: Vec::new(),
            rules: Vec::new(),
            names: HashMap::new(),
            listed: 0,
        }
    }

    fn warn(&mut self, reason: WarningReason, path: Option<&str>, message: impl Into<String>) {
        self.warnings.push(MappingWarning {
            reason,
            path: path.map(str::to_string),
            message: message.into(),
        });
    }

    /// Records that the mapping makes an instance at `studio_path`.
    fn register(&mut self, studio_path: &str) {
        *self.names.entry(studio_path.to_lowercase()).or_default() += 1;
    }

    fn add_file(&mut self, path: String, mapping: FileMapping) {
        self.files.push(FileEntry { path, mapping });
    }

    /// Resolves a path the mapping names, warning and returning `None` when it is refused or
    /// isn't in the project folder.
    fn resolve_entry(
        &mut self,
        roots: &dyn RootCheck,
        input: &str,
        label: &str,
    ) -> Option<Resolved> {
        match roots.resolve(input) {
            Ok(resolved) if resolved.in_project_folder() => Some(resolved),
            Ok(_) => {
                self.warn(
                    WarningReason::OutsideProjectFolder,
                    Some(label),
                    format!(
                        "`{label}` is under an extra root, not the project folder; BetterStudio maps only files in the project folder"
                    ),
                );
                None
            }
            Err(refusal) => {
                let reason = if refusal.code == ErrorCode::PathOutsideProject {
                    WarningReason::PathOutsideProject
                } else {
                    WarningReason::Malformed
                };
                self.warn(
                    reason,
                    Some(label),
                    format!("`{label}` refused: {}", refusal.message),
                );
                None
            }
        }
    }

    /// Script Sync's declared folders (decision 0009 rule 3). [`validate_sync_file`] holds the
    /// one copy of the mapping's rules: it runs first over the folders as written, which drops a
    /// folder with a bad `studio_path` before its `dir` is touched, and again over the folders
    /// that resolve, on their resolved paths, for the rules between folders.
    fn script_sync(&mut self, roots: &dyn RootCheck, format_version: u32, folders: &[SyncFolder]) {
        self.tool = Some(SyncTool::ScriptSync);
        self.naming = Some(Naming::ScriptSync);
        let as_written = SyncFile::ScriptSync {
            format_version,
            folders: folders.to_vec(),
        };
        let bad_studio_path: HashSet<usize> = validate_sync_file(&as_written)
            .into_iter()
            .filter(|problem| problem.rule == SyncMappingRule::InvalidStudioPath)
            .flat_map(|problem| problem.folders)
            .collect();
        let mut accepted: Vec<(Resolved, String, String)> = Vec::new();
        for (index, folder) in folders.iter().enumerate() {
            if bad_studio_path.contains(&index) {
                self.warn(
                    WarningReason::InvalidStudioPath,
                    Some(&folder.dir),
                    "its studio_path isn't a dot path of non-empty names, so the folder isn't mapped",
                );
                continue;
            }
            let Some(resolved) = self.resolve_entry(roots, &folder.dir, &folder.dir) else {
                continue;
            };
            if !fs::metadata(&resolved.path).is_ok_and(|m| m.is_dir()) {
                self.warn(
                    WarningReason::MissingPath,
                    Some(&folder.dir),
                    format!("`{}` isn't a folder", folder.dir),
                );
                continue;
            }
            accepted.push((resolved, folder.dir.clone(), folder.studio_path.clone()));
        }
        let checked = SyncFile::ScriptSync {
            format_version,
            folders: accepted
                .iter()
                .map(|(resolved, _, studio_path)| SyncFolder {
                    dir: resolved.relative.clone(),
                    studio_path: studio_path.clone(),
                })
                .collect(),
        };
        let mut refused = vec![false; accepted.len()];
        for problem in validate_sync_file(&checked) {
            let (reason, message) = match problem.rule {
                // Warned and dropped above; `format_version` was refused by `Mapping::load`.
                SyncMappingRule::InvalidStudioPath | SyncMappingRule::UnsupportedFormatVersion => {
                    continue;
                }
                SyncMappingRule::OverlappingFolders | SyncMappingRule::DuplicateStudioPath => {
                    let (reason, why) = if problem.rule == SyncMappingRule::OverlappingFolders {
                        (WarningReason::OverlappingFolders, "overlap")
                    } else {
                        (
                            WarningReason::DuplicateStudioPath,
                            "name the same studio_path",
                        )
                    };
                    let (a, b) = (problem.folders[0], problem.folders[1]);
                    let message = format!(
                        "`{}` and `{}` {why}, so neither is mapped",
                        accepted[a].1, accepted[b].1
                    );
                    (reason, message)
                }
            };
            for &index in &problem.folders {
                refused[index] = true;
            }
            let label = accepted[problem.folders[0]].1.clone();
            self.warn(reason, Some(&label), message);
        }
        for ((resolved, _, studio_path), refused) in accepted.into_iter().zip(refused) {
            if refused {
                continue;
            }
            self.register(&studio_path);
            self.rules.push(Rule {
                relative: resolved.relative.clone(),
                studio_path: studio_path.clone(),
                is_file: false,
                inherited: None,
            });
            self.walk(roots, &resolved, &studio_path, Naming::ScriptSync, None);
        }
    }

    fn finish(mut self) -> Mapping {
        let duplicates: HashSet<String> = self
            .names
            .iter()
            .filter(|(_, count)| **count > 1)
            .map(|(name, _)| name.clone())
            .collect();
        for entry in &mut self.files {
            if let FileMapping::Mapped(script) = &entry.mapping
                && has_duplicate_ancestor(&duplicates, &script.studio_path)
            {
                entry.mapping = FileMapping::Unmapped(UnmappedReason::DuplicateName);
            }
        }
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.files.dedup_by(|a, b| a.path == b.path);
        Mapping {
            tool: self.tool,
            naming: self.naming,
            source_file: self.source_file,
            project_file: self.project_file,
            warnings: self.warnings,
            files: self.files,
            rules: self.rules,
            names: self.names,
            duplicates,
        }
    }
}

/// Reads a mapping file through the root check, refusing one that is too large. `None` when it
/// doesn't exist.
fn read_mapping_file(
    roots: &dyn RootCheck,
    relative: &str,
) -> Result<Option<(Resolved, String)>, MappingError> {
    let fail = |kind| MappingError::new(relative, kind);
    let resolved = roots
        .resolve(relative)
        .map_err(|refusal| fail(MappingErrorKind::Refused(refusal)))?;
    if !resolved.in_project_folder() {
        return Err(fail(MappingErrorKind::OutsideProjectFolder));
    }
    let metadata = match fs::metadata(&resolved.path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(fail(MappingErrorKind::Unreadable(err.kind()))),
    };
    if metadata.is_dir() {
        return Err(fail(MappingErrorKind::NotAFile));
    }
    if metadata.len() > MAX_MAPPING_FILE_BYTES {
        return Err(fail(MappingErrorKind::TooLarge));
    }
    let file =
        fs::File::open(&resolved.path).map_err(|e| fail(MappingErrorKind::Unreadable(e.kind())))?;
    let mut bytes = Vec::new();
    file.take(MAX_MAPPING_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| fail(MappingErrorKind::Unreadable(e.kind())))?;
    if bytes.len() as u64 > MAX_MAPPING_FILE_BYTES {
        return Err(fail(MappingErrorKind::TooLarge));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| fail(MappingErrorKind::Malformed { line: 1, column: 1 }))?;
    Ok(Some((resolved, text)))
}

/// A UTF-8 byte order mark, which some Windows editors put at the start of a JSON file.
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Parses a mapping file's JSON after checking its nesting depth.
fn parse_json(file: &str, text: &str) -> Result<Value, MappingError> {
    let text = strip_bom(text);
    if json_depth(text) > MAX_MAPPING_DEPTH {
        return Err(MappingError::new(file, MappingErrorKind::TooDeep));
    }
    serde_json::from_str(text).map_err(|err| {
        MappingError::new(
            file,
            MappingErrorKind::Malformed {
                line: err.line(),
                column: err.column(),
            },
        )
    })
}

/// The deepest nesting of `[` and `{` in a JSON text, outside strings.
fn json_depth(text: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let (mut in_string, mut escaped) = (false, false);
    for byte in text.bytes() {
        if in_string {
            match (escaped, byte) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_depth_counts_only_outside_strings() {
        assert_eq!(json_depth("{}"), 1);
        assert_eq!(json_depth(r#"{"a":[{"b":"[[[{{"}]}"#), 3);
        assert_eq!(json_depth(r#"{"a":"\"[["}"#), 1);
        let deep = "[".repeat(65) + &"]".repeat(65);
        assert_eq!(json_depth(&deep), 65);
    }

    #[test]
    fn duplicate_ancestors() {
        let dups: HashSet<String> = ["a.b".to_string()].into();
        assert!(has_duplicate_ancestor(&dups, "A.B"));
        assert!(has_duplicate_ancestor(&dups, "a.b.c"));
        assert!(!has_duplicate_ancestor(&dups, "a.bc"));
        assert!(!has_duplicate_ancestor(&dups, "a"));
    }
}
