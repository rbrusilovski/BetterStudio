//! Project identity: the `.betterstudio/project.json` file in the project folder, which holds the
//! project's stable ID, its extra roots and the highest access agents may get (decision 0006
//! rule 6).
//!
//! Reading and writing that file, and writing `.betterstudio/.gitignore` so Git ignores the
//! folder, are the only file system calls here; every other project path goes through [`ProjectRoots::resolve`](crate::paths::ProjectRoots::resolve).

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use betterstudio_protocol::{
    AccessLevel, ErrorCode, IdError, OperationError, PROJECT_FILE_FORMAT_VERSION, ProjectFile,
    ProjectId,
};
use serde_json::Value;

#[cfg(test)]
use crate::paths::RootRefusal;
use crate::paths::{ProjectRoots, RootError};

/// The folder inside the project folder that holds BetterStudio's files.
pub const CONFIG_DIR: &str = ".betterstudio";
/// The project identity file's name inside [`CONFIG_DIR`].
pub const PROJECT_FILE: &str = "project.json";
/// The file inside [`CONFIG_DIR`] that makes Git ignore the whole folder (decision 0006 rule 6).
pub const GITIGNORE_FILE: &str = ".gitignore";
/// What [`Project::init`] writes to [`GITIGNORE_FILE`]: ignore everything in the folder, this
/// file included.
pub const GITIGNORE_CONTENTS: &str = "*\n";

/// An opened project: its identity file and its roots.
#[derive(Debug, Clone)]
pub struct Project {
    file: ProjectFile,
    roots: ProjectRoots,
}

/// What [`Project::init`] writes.
#[derive(Debug, Clone)]
pub struct InitOptions {
    /// Extra roots, relative to the project folder or absolute. Each must exist and be a folder.
    pub roots: Vec<String>,
    /// The highest access level agents may get.
    pub max_access: AccessLevel,
}

impl Default for InitOptions {
    /// No extra roots, `read_write`.
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            max_access: AccessLevel::ReadWrite,
        }
    }
}

/// Why a project couldn't be opened or initialised. Messages name files relative to the project
/// folder, so they don't put a full path from the user's machine in a log.
#[derive(Debug)]
pub enum ProjectError {
    /// The project folder doesn't exist or isn't a folder.
    NotAFolder,
    /// The folder has no `.betterstudio/project.json`: it isn't initialised.
    NotInitialised,
    /// `init` found a project file already there; it was left untouched.
    AlreadyInitialised,
    /// `.betterstudio` exists but isn't a real folder (for example a link), so `init` won't
    /// write through it.
    UnsafeConfigFolder,
    /// The file isn't valid JSON for a project file: a syntax error, a missing, unknown or
    /// mistyped field.
    Malformed(String),
    /// `format_version` is one this build doesn't read.
    UnsupportedFormatVersion(Value),
    /// `id` isn't a valid project ID.
    InvalidId(IdError),
    /// An extra root (or the project folder) can't be used.
    Root(RootError),
    /// Reading or writing failed.
    Io {
        /// What was being done.
        action: &'static str,
        /// What the OS said.
        source: io::Error,
    },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::NotAFolder => write!(f, "the project folder doesn't exist"),
            ProjectError::NotInitialised => write!(
                f,
                "the folder isn't a BetterStudio project: {CONFIG_DIR}/{PROJECT_FILE} is missing"
            ),
            ProjectError::AlreadyInitialised => write!(
                f,
                "the folder is already a BetterStudio project: {CONFIG_DIR}/{PROJECT_FILE} exists"
            ),
            ProjectError::UnsafeConfigFolder => {
                write!(f, "{CONFIG_DIR} exists but isn't a folder")
            }
            ProjectError::Malformed(reason) => {
                write!(f, "{CONFIG_DIR}/{PROJECT_FILE} is malformed: {reason}")
            }
            ProjectError::UnsupportedFormatVersion(found) => write!(
                f,
                "{CONFIG_DIR}/{PROJECT_FILE} has format_version {found}; this build reads {PROJECT_FILE_FORMAT_VERSION}"
            ),
            ProjectError::InvalidId(err) => write!(f, "{CONFIG_DIR}/{PROJECT_FILE}: {err}"),
            ProjectError::Root(err) => write!(f, "{CONFIG_DIR}/{PROJECT_FILE}: {err}"),
            ProjectError::Io { action, source } => write!(f, "couldn't {action}: {source}"),
        }
    }
}

impl std::error::Error for ProjectError {}

impl ProjectError {
    /// The 0005 error a client gets for this, for example in a refused handshake (0006 rule 4):
    /// `internal` for an I/O failure, `invalid_request` for everything else.
    pub fn to_operation_error(&self) -> OperationError {
        let code = match self {
            ProjectError::Io { .. } => ErrorCode::Internal,
            _ => ErrorCode::InvalidRequest,
        };
        OperationError {
            code,
            message: self.to_string(),
            resource: None,
            details: None,
            retriable: false,
        }
    }
}

impl Project {
    /// Opens the project in `folder`: reads and checks its project file and its roots.
    pub fn open(folder: &Path) -> Result<Self, ProjectError> {
        let folder = project_folder(folder)?;
        let text = match fs::read_to_string(file_path(&folder)) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(ProjectError::NotInitialised);
            }
            Err(source) => {
                return Err(ProjectError::Io {
                    action: "read the project file",
                    source,
                });
            }
        };
        let file = parse(&text)?;
        let roots = ProjectRoots::new(&folder, &file.roots).map_err(ProjectError::Root)?;
        Ok(Self { file, roots })
    }

    /// Makes `folder` a project: writes `.betterstudio/project.json` with a new ID, and
    /// `.betterstudio/.gitignore` containing `*` so Git ignores the whole folder (decision 0006
    /// rule 6: each clone or worktree runs `init` and gets its own ID). Refuses if the project
    /// file exists. Each file is written to a temporary file next to it and renamed, so a crash
    /// never leaves half a file. An existing `.betterstudio/.gitignore` is left as it is: the
    /// person may have changed it on purpose. The `.gitignore` is written before the project
    /// file, so the ID is never on disk without it. Writes nothing outside `.betterstudio/`
    /// (the project's own `.gitignore` is never touched). Only call this when a person has
    /// agreed to it (spec §13.2).
    pub fn init(folder: &Path, options: InitOptions) -> Result<Self, ProjectError> {
        let folder = project_folder(folder)?;
        let file = ProjectFile {
            format_version: PROJECT_FILE_FORMAT_VERSION,
            id: new_project_id(),
            roots: options.roots,
            max_access: options.max_access,
        };
        // Check the roots before writing anything.
        let roots = ProjectRoots::new(&folder, &file.roots).map_err(ProjectError::Root)?;

        let config = folder.join(CONFIG_DIR);
        match fs::symlink_metadata(&config) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(ProjectError::UnsafeConfigFolder),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&config).map_err(|source| ProjectError::Io {
                    action: "create the .betterstudio folder",
                    source,
                })?;
            }
            Err(source) => {
                return Err(ProjectError::Io {
                    action: "check the .betterstudio folder",
                    source,
                });
            }
        }
        let target = file_path(&folder);
        // A small race remains between this check and the rename, which would replace a file
        // another process created in between; nothing else writes this file.
        if fs::symlink_metadata(&target).is_ok() {
            return Err(ProjectError::AlreadyInitialised);
        }
        // Anything at that name, even a link or a folder, is left alone: init never writes
        // through it or replaces it.
        if fs::symlink_metadata(config.join(GITIGNORE_FILE)).is_err() {
            write_via_temp(&config, GITIGNORE_FILE, GITIGNORE_CONTENTS.as_bytes()).map_err(
                |source| ProjectError::Io {
                    action: "write .betterstudio/.gitignore",
                    source,
                },
            )?;
        }
        let json = serde_json::to_string_pretty(&file).expect("a project file always serializes");
        write_via_temp(&config, PROJECT_FILE, json.as_bytes()).map_err(|source| {
            ProjectError::Io {
                action: "write the project file",
                source,
            }
        })?;
        Ok(Self { file, roots })
    }

    /// The project's stable ID.
    pub fn id(&self) -> &ProjectId {
        &self.file.id
    }

    /// The highest access level agents may get.
    pub fn max_access(&self) -> AccessLevel {
        self.file.max_access
    }

    /// The project file as read.
    pub fn file(&self) -> &ProjectFile {
        &self.file
    }

    /// The project's roots, project folder first.
    pub fn roots(&self) -> &ProjectRoots {
        &self.roots
    }

    /// The project folder, with links resolved.
    pub fn folder(&self) -> &Path {
        self.roots.project_folder()
    }

    /// The extra roots outside the project folder, for people to read (`C:\x`, not
    /// `\\?\C:\x`), in the project file's order. A client reports these when it connects, so
    /// the person can see where a project file lets agents reach (decision 0006 rule 6).
    pub fn roots_outside_folder(&self) -> Vec<String> {
        self.roots
            .outside_project_folder()
            .into_iter()
            .map(crate::paths::display_path)
            .collect()
    }
}

/// A new project ID: a v4 UUID (decision 0006 rule 6).
fn new_project_id() -> ProjectId {
    ProjectId::parse(uuid::Uuid::new_v4().to_string()).expect("a UUID is a valid project ID")
}

fn project_folder(folder: &Path) -> Result<PathBuf, ProjectError> {
    crate::paths::check_project_folder_spelling(folder).map_err(ProjectError::Root)?;
    match fs::metadata(folder) {
        Ok(meta) if meta.is_dir() => Ok(folder.to_path_buf()),
        Ok(_) => Err(ProjectError::NotAFolder),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(ProjectError::NotAFolder),
        Err(source) => Err(ProjectError::Io {
            action: "read the project folder",
            source,
        }),
    }
}

fn file_path(folder: &Path) -> PathBuf {
    folder.join(CONFIG_DIR).join(PROJECT_FILE)
}

/// Writes `bytes` to `config/name` through a temporary file in `config` and a rename, so a crash
/// never leaves half a file; the temporary file is removed if anything fails.
pub(crate) fn write_via_temp(config: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    write_all_via_temp(config, name, |file| file.write_all(bytes))
}

/// The same for all that `write` writes, so that it needn't be in memory.
pub(crate) fn write_all_via_temp(
    config: &Path,
    name: &str,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let temp = config.join(format!("{name}.{}.tmp", uuid::Uuid::new_v4()));
    let written = write_new(&temp, write).and_then(|()| fs::rename(&temp, config.join(name)));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Writes a file that must not exist yet, and flushes it to disk.
fn write_new(path: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    write(&mut file)?;
    file.sync_all()
}

/// Parses a project file, checking `format_version` and `id` first so each gets its own error.
fn parse(text: &str) -> Result<ProjectFile, ProjectError> {
    let value: Value =
        serde_json::from_str(text).map_err(|err| ProjectError::Malformed(err.to_string()))?;
    let Value::Object(fields) = &value else {
        return Err(ProjectError::Malformed("not a JSON object".to_string()));
    };
    match fields.get("format_version") {
        None => {
            return Err(ProjectError::Malformed(
                "missing field `format_version`".into(),
            ));
        }
        Some(found) if found.as_u64() != Some(u64::from(PROJECT_FILE_FORMAT_VERSION)) => {
            return Err(ProjectError::UnsupportedFormatVersion(found.clone()));
        }
        Some(_) => {}
    }
    if let Some(Value::String(id)) = fields.get("id") {
        ProjectId::parse(id.as_str()).map_err(ProjectError::InvalidId)?;
    }
    serde_json::from_value(value).map_err(|err| ProjectError::Malformed(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn write_file(folder: &Path, json: &str) {
        fs::create_dir_all(folder.join(CONFIG_DIR)).unwrap();
        fs::write(file_path(folder), json).unwrap();
    }

    /// Every file and folder under `folder`, relative to it, with `/` separators.
    fn tree(folder: &Path) -> BTreeSet<String> {
        fn walk(base: &Path, dir: &Path, out: &mut BTreeSet<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let rel = path.strip_prefix(base).unwrap();
                out.insert(rel.to_string_lossy().replace('\\', "/"));
                if path.is_dir() {
                    walk(base, &path, out);
                }
            }
        }
        let mut out = BTreeSet::new();
        walk(folder, folder, &mut out);
        out
    }

    const VALID_ID: &str = "0b7f4e8e-2f0e-4c1a-9d6b-3a1f2e4d5c6b";

    #[test]
    fn init_then_open_gives_the_same_id_twice() {
        let dir = tempfile::tempdir().unwrap();
        let created = Project::init(dir.path(), InitOptions::default()).unwrap();
        let first = Project::open(dir.path()).unwrap();
        let second = Project::open(dir.path()).unwrap();
        assert_eq!(first.id(), created.id());
        assert_eq!(second.id(), created.id());
        assert_eq!(first.max_access(), AccessLevel::ReadWrite);
        assert!(
            uuid::Uuid::parse_str(created.id().as_str()).is_ok(),
            "a new project ID is a UUID"
        );
    }

    #[test]
    fn init_writes_only_inside_the_config_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("place.rbxl"), "x").unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        let before = tree(dir.path());

        Project::init(dir.path(), InitOptions::default()).unwrap();

        let after = tree(dir.path());
        let added: Vec<&String> = after.difference(&before).collect();
        assert_eq!(
            added,
            [
                ".betterstudio",
                ".betterstudio/.gitignore",
                ".betterstudio/project.json"
            ]
        );
        assert!(before.is_subset(&after), "init removed something");
    }

    #[test]
    fn init_makes_the_config_folder_ignore_itself() {
        let dir = tempfile::tempdir().unwrap();
        Project::init(dir.path(), InitOptions::default()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join(CONFIG_DIR).join(GITIGNORE_FILE)).unwrap(),
            "*\n"
        );
    }

    #[test]
    fn init_leaves_the_projects_own_gitignore_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let own = "target/\n# keep this\n";
        fs::write(dir.path().join(".gitignore"), own).unwrap();

        Project::init(dir.path(), InitOptions::default()).unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
            own
        );
    }

    #[test]
    fn init_keeps_an_existing_config_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(CONFIG_DIR)).unwrap();
        let gitignore = dir.path().join(CONFIG_DIR).join(GITIGNORE_FILE);
        fs::write(&gitignore, "cache/\n").unwrap();

        Project::init(dir.path(), InitOptions::default()).unwrap();

        assert_eq!(fs::read_to_string(&gitignore).unwrap(), "cache/\n");
        assert_eq!(
            tree(dir.path()),
            BTreeSet::from([
                ".betterstudio".to_string(),
                ".betterstudio/.gitignore".to_string(),
                ".betterstudio/project.json".to_string()
            ])
        );
    }

    #[test]
    fn init_on_an_initialised_folder_is_refused_and_leaves_the_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        Project::init(dir.path(), InitOptions::default()).unwrap();
        let before = fs::read(file_path(dir.path())).unwrap();

        let err = Project::init(dir.path(), InitOptions::default()).unwrap_err();

        assert!(matches!(err, ProjectError::AlreadyInitialised), "{err}");
        assert_eq!(fs::read(file_path(dir.path())).unwrap(), before);
        assert_eq!(
            tree(dir.path()),
            BTreeSet::from([
                ".betterstudio".to_string(),
                ".betterstudio/.gitignore".to_string(),
                ".betterstudio/project.json".to_string()
            ]),
            "a refused init left a temporary file"
        );
    }

    #[test]
    fn init_checks_roots_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let options = InitOptions {
            roots: vec!["missing".to_string()],
            max_access: AccessLevel::ReadOnly,
        };
        let err = Project::init(dir.path(), options).unwrap_err();
        assert!(
            matches!(err, ProjectError::Root(RootError::Missing { .. })),
            "{err}"
        );
        assert!(
            tree(dir.path()).is_empty(),
            "a refused init wrote something"
        );
    }

    #[test]
    fn open_on_a_folder_without_the_file_says_it_isnt_initialised() {
        let dir = tempfile::tempdir().unwrap();
        let err = Project::open(dir.path()).unwrap_err();
        assert!(matches!(err, ProjectError::NotInitialised), "{err}");
        assert!(err.to_string().contains("isn't a BetterStudio project"));
        assert_eq!(err.to_operation_error().code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn open_on_a_missing_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let err = Project::open(&dir.path().join("nope")).unwrap_err();
        assert!(matches!(err, ProjectError::NotAFolder), "{err}");
    }

    #[test]
    fn open_refuses_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        write_file(
            dir.path(),
            &format!(
                r#"{{"format_version":1,"id":"{VALID_ID}","roots":[],"max_access":"read_write","extra":true}}"#
            ),
        );
        let err = Project::open(dir.path()).unwrap_err();
        assert!(
            matches!(&err, ProjectError::Malformed(reason) if reason.contains("unknown field")),
            "{err}"
        );
    }

    #[test]
    fn open_refuses_format_versions_0_and_2() {
        for version in [0, 2] {
            let dir = tempfile::tempdir().unwrap();
            write_file(
                dir.path(),
                &format!(
                    r#"{{"format_version":{version},"id":"{VALID_ID}","roots":[],"max_access":"read_write"}}"#
                ),
            );
            let err = Project::open(dir.path()).unwrap_err();
            assert!(
                matches!(&err, ProjectError::UnsupportedFormatVersion(found) if *found == version),
                "version {version}: {err}"
            );
        }
    }

    #[test]
    fn open_refuses_an_invalid_id() {
        let dir = tempfile::tempdir().unwrap();
        write_file(
            dir.path(),
            r#"{"format_version":1,"id":"../escape","roots":[],"max_access":"read_write"}"#,
        );
        let err = Project::open(dir.path()).unwrap_err();
        assert!(matches!(err, ProjectError::InvalidId(_)), "{err}");
    }

    #[test]
    fn open_refuses_malformed_json() {
        let dir = tempfile::tempdir().unwrap();
        write_file(dir.path(), "{ not json");
        let err = Project::open(dir.path()).unwrap_err();
        assert!(matches!(err, ProjectError::Malformed(_)), "{err}");
    }

    #[test]
    fn open_refuses_a_missing_extra_root() {
        let dir = tempfile::tempdir().unwrap();
        write_file(
            dir.path(),
            &format!(
                r#"{{"format_version":1,"id":"{VALID_ID}","roots":["assets"],"max_access":"read_write"}}"#
            ),
        );
        let err = Project::open(dir.path()).unwrap_err();
        assert!(
            matches!(&err, ProjectError::Root(RootError::Missing { root }) if root == "assets"),
            "{err}"
        );
    }

    #[test]
    fn open_refuses_an_extra_root_that_is_a_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("assets"), "not a folder").unwrap();
        write_file(
            dir.path(),
            &format!(
                r#"{{"format_version":1,"id":"{VALID_ID}","roots":["assets"],"max_access":"read_write"}}"#
            ),
        );
        let err = Project::open(dir.path()).unwrap_err();
        assert!(
            matches!(&err, ProjectError::Root(RootError::NotAFolder { root }) if root == "assets"),
            "{err}"
        );
    }

    fn write_roots(folder: &Path, roots: &[String]) {
        let file = serde_json::json!({
            "format_version": 1,
            "id": VALID_ID,
            "roots": roots,
            "max_access": "read_write",
        });
        write_file(folder, &file.to_string());
    }

    #[test]
    fn open_refuses_a_filesystem_root_as_an_extra_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir
            .path()
            .ancestors()
            .last()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        write_roots(dir.path(), std::slice::from_ref(&root));
        let err = Project::open(dir.path()).unwrap_err();
        assert!(
            matches!(
                &err,
                ProjectError::Root(RootError::Refused { reason: RootRefusal::FilesystemRoot, root: r })
                    if *r == root
            ),
            "{err}"
        );
        let error = err.to_operation_error();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(
            error
                .message
                .contains("a whole drive or file system can't be a root"),
            "{}",
            error.message
        );
    }

    #[test]
    fn open_refuses_the_home_folder_as_an_extra_root() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::env::home_dir().expect("the test machine has a home folder");
        write_roots(dir.path(), &[home.to_string_lossy().into_owned()]);
        let err = Project::open(dir.path()).unwrap_err();
        assert!(
            matches!(
                err,
                ProjectError::Root(RootError::Refused {
                    reason: RootRefusal::ContainsHomeFolder,
                    ..
                })
            ),
            "{err}"
        );
    }

    #[test]
    fn init_refuses_a_filesystem_root_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir
            .path()
            .ancestors()
            .last()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let options = InitOptions {
            roots: vec![root],
            max_access: AccessLevel::ReadWrite,
        };
        let err = Project::init(dir.path(), options).unwrap_err();
        assert!(
            matches!(err, ProjectError::Root(RootError::Refused { .. })),
            "{err}"
        );
        assert!(
            tree(dir.path()).is_empty(),
            "a refused init wrote something"
        );
    }

    #[test]
    fn init_refuses_the_folder_above_home_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::env::home_dir().expect("the test machine has a home folder");
        // Not canonicalised: on Windows that gives a verbatim `\\?\` spelling, refused first.
        let parent = home
            .parent()
            .expect("the home folder isn't a filesystem root");
        // On a machine whose home is `/root`, the folder above it is a whole file system.
        let expected = if parent.parent().is_none() {
            RootRefusal::FilesystemRoot
        } else {
            RootRefusal::ContainsHomeFolder
        };
        let options = InitOptions {
            roots: vec![parent.to_string_lossy().into_owned()],
            max_access: AccessLevel::ReadWrite,
        };
        let err = Project::init(dir.path(), options).unwrap_err();
        assert!(
            matches!(err, ProjectError::Root(RootError::Refused { reason, .. }) if reason == expected),
            "{err}"
        );
        assert!(
            tree(dir.path()).is_empty(),
            "a refused init wrote something"
        );
    }

    #[test]
    fn roots_outside_the_folder_are_reported_for_people() {
        let outer = tempfile::tempdir().unwrap();
        let project = outer.path().join("game");
        fs::create_dir_all(project.join("art")).unwrap();
        fs::create_dir(outer.path().join("shared")).unwrap();
        let options = InitOptions {
            roots: vec!["art".to_string(), "../shared".to_string()],
            max_access: AccessLevel::ReadWrite,
        };
        Project::init(&project, options).unwrap();
        let opened = Project::open(&project).unwrap();
        let shared = fs::canonicalize(outer.path().join("shared")).unwrap();
        assert_eq!(
            opened.roots_outside_folder(),
            [crate::paths::display_path(&shared)]
        );
    }

    #[cfg(windows)]
    #[test]
    fn open_refuses_a_unc_project_folder_before_reading_it() {
        let err = Project::open(Path::new(r"\\betterstudio-no-such-host\share\game")).unwrap_err();
        assert!(
            matches!(
                err,
                ProjectError::Root(RootError::Refused {
                    reason: RootRefusal::NotLocal,
                    ..
                })
            ),
            "{err}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn open_refuses_a_unc_extra_root() {
        let dir = tempfile::tempdir().unwrap();
        write_roots(
            dir.path(),
            &[r"\\betterstudio-no-such-host\share".to_string()],
        );
        let err = Project::open(dir.path()).unwrap_err();
        assert!(
            matches!(
                err,
                ProjectError::Root(RootError::Refused {
                    reason: RootRefusal::Spelling(crate::paths::PathErrorKind::UncPath),
                    ..
                })
            ),
            "{err}"
        );
    }

    #[test]
    fn the_project_folder_is_the_first_root_and_relative_roots_resolve_against_it() {
        let outer = tempfile::tempdir().unwrap();
        let project = outer.path().join("game");
        let shared = outer.path().join("shared");
        let absolute = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.join("art")).unwrap();
        fs::create_dir(&shared).unwrap();
        let options = InitOptions {
            roots: vec![
                "art".to_string(),
                "../shared".to_string(),
                absolute.path().to_string_lossy().into_owned(),
            ],
            max_access: AccessLevel::ReadOnly,
        };
        Project::init(&project, options).unwrap();

        let opened = Project::open(&project).unwrap();

        let folders: Vec<PathBuf> = opened.roots().folders().map(Path::to_path_buf).collect();
        let expected: Vec<PathBuf> = [
            project.clone(),
            project.join("art"),
            shared,
            absolute.path().to_path_buf(),
        ]
        .iter()
        .map(|path| fs::canonicalize(path).unwrap())
        .collect();
        assert_eq!(folders, expected);
        assert_eq!(opened.folder(), expected[0]);
        assert_eq!(opened.max_access(), AccessLevel::ReadOnly);
    }

    #[cfg(unix)]
    #[test]
    fn init_refuses_a_linked_config_folder() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join(CONFIG_DIR)).unwrap();
        let err = Project::init(dir.path(), InitOptions::default()).unwrap_err();
        assert!(matches!(err, ProjectError::UnsafeConfigFolder), "{err}");
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }
}
