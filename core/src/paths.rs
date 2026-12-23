//! A project's roots, and the one function that turns a path an operation receives into a checked
//! path inside them (spec §13.6, decision 0006 rule 7).
//!
//! [`ProjectRoots::resolve`] is the only way to get a [`ScopedPath`], and operations touch project
//! files only through one. Its rules:
//!
//! - A relative path is relative to the project folder.
//! - `..` is resolved by name, before links are followed, and may never leave every root, even if
//!   a later part comes back in.
//! - Links (symlinks, Windows junctions) are followed, and the real target must be inside a root.
//!   A path that doesn't exist yet is checked through its nearest existing ancestor. A link whose
//!   target doesn't exist is refused.
//! - On Windows, verbatim, device, UNC, drive-relative and current-drive-rooted paths, alternate
//!   data streams, reserved device names and names ending in a dot or space are refused before
//!   anything else (see [`windows_rules`]).
//! - Names compare the way the file system does: case-insensitively on Windows; on macOS a root
//!   whose spelling differs only in case is matched by file identity (device and inode).
//!
//! **What this can't promise.** The check runs right before the path is used, but a symlink
//! swapped in between the check and the use (a race) can still send the use outside the project.
//! A hard link inside the project to a file outside it is the same file as far as the file system
//! says, so it can't be told apart and is accepted. Callers keep the checked [`ScopedPath`], never
//! the agent's string, and check again for every use.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use betterstudio_protocol::{ErrorCode, OperationError};
use serde_json::json;

/// The folders a project's operations may touch: the project folder first, then the extra roots
/// its project file lists (decision 0006 rule 6).
#[derive(Debug, Clone)]
pub struct ProjectRoots {
    roots: Vec<Root>,
}

/// One root, in two spellings: as written (made absolute, links not followed), which is how an
/// agent is likely to spell an absolute path inside it, and with every link resolved, which is
/// what the final check compares against.
#[derive(Debug, Clone)]
struct Root {
    given: PathBuf,
    canonical: PathBuf,
}

/// Why a root couldn't be used.
#[derive(Debug)]
pub enum RootError {
    /// The folder doesn't exist.
    Missing {
        /// The root as written.
        root: String,
    },
    /// It exists but isn't a folder.
    NotAFolder {
        /// The root as written.
        root: String,
    },
    /// It couldn't be read, for example for lack of permission.
    Unreadable {
        /// The root as written.
        root: String,
        /// What the OS said.
        source: io::Error,
    },
    /// It names a place BetterStudio never uses as a root (decision 0006 rule 6).
    Refused {
        /// The root as written.
        root: String,
        /// Why.
        reason: RootRefusal,
    },
}

/// Why a root was refused even though it exists. A project file can come from anyone's
/// repository, so these stop it from widening every session's reach to a whole disk, the user's
/// home folder or another machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootRefusal {
    /// Windows: the root as written breaks one of [`windows_rules`] (a UNC, device or verbatim
    /// path, a drive-relative path, and so on). Checked before the file system is touched, so a
    /// UNC root never makes Windows contact the server it names.
    Spelling(PathErrorKind),
    /// Windows: the root is, or leads through a link to, somewhere that isn't a local drive
    /// (a network share or a device).
    NotLocal,
    /// The root is a file system root, such as `/` or `C:\`.
    FilesystemRoot,
    /// The root is the user's home folder or a folder that holds it, such as `/home`, `/Users`
    /// or `C:\Users`.
    ContainsHomeFolder,
}

impl RootRefusal {
    /// A short snake_case name.
    pub fn name(self) -> &'static str {
        match self {
            RootRefusal::Spelling(kind) => kind.name(),
            RootRefusal::NotLocal => "not_local",
            RootRefusal::FilesystemRoot => "filesystem_root",
            RootRefusal::ContainsHomeFolder => "contains_home_folder",
        }
    }
}

impl fmt::Display for RootRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RootRefusal::Spelling(kind) => f.write_str(kind.describe()),
            RootRefusal::NotLocal => f.write_str("only folders on a local drive can be roots"),
            RootRefusal::FilesystemRoot => {
                f.write_str("a whole drive or file system can't be a root")
            }
            RootRefusal::ContainsHomeFolder => {
                f.write_str("the home folder, or a folder that holds it, can't be a root")
            }
        }
    }
}

/// How [`RootError`] names the project folder, so a message never holds a full path.
const PROJECT_FOLDER_NAME: &str = ".";

fn root_label(root: &str) -> String {
    if root == PROJECT_FOLDER_NAME {
        "the project folder".to_string()
    } else {
        format!("root {root:?}")
    }
}

impl fmt::Display for RootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RootError::Missing { root } => write!(f, "{} doesn't exist", root_label(root)),
            RootError::NotAFolder { root } => write!(f, "{} isn't a folder", root_label(root)),
            RootError::Unreadable { root, source } => {
                write!(f, "{} can't be read: {source}", root_label(root))
            }
            RootError::Refused { root, reason } => {
                write!(f, "{} isn't allowed: {reason}", root_label(root))
            }
        }
    }
}

impl std::error::Error for RootError {}

impl ProjectRoots {
    /// The project folder and its extra roots. Relative extra roots are relative to the project
    /// folder. Each must exist and be a folder, and none may be a file system root, the user's
    /// home folder or a folder that holds it. On Windows the project folder may not be spelled as a UNC or device
    /// path, and an extra root must pass [`windows_rules`] as written and lie on a local drive
    /// once its links are resolved. Errors name the project folder as `.` and an extra root as
    /// written, never by its full path.
    pub fn new(project_folder: &Path, extra: &[String]) -> Result<Self, RootError> {
        Self::with_home(project_folder, extra, home_folder().as_deref())
    }

    /// [`ProjectRoots::new`] with `home` (links resolved) standing for the user's home folder, so
    /// tests can use a fake one.
    fn with_home(
        project_folder: &Path,
        extra: &[String],
        home: Option<&Path>,
    ) -> Result<Self, RootError> {
        let refused = |root: &str, reason| RootError::Refused {
            root: root.to_string(),
            reason,
        };
        local_spelling(project_folder).map_err(|reason| refused(PROJECT_FOLDER_NAME, reason))?;
        let folder = Root::open(project_folder, PROJECT_FOLDER_NAME)?;
        folder
            .check_place(home)
            .map_err(|reason| refused(PROJECT_FOLDER_NAME, reason))?;
        let mut roots = vec![folder];
        for root in extra {
            if root.is_empty() {
                return Err(RootError::Missing { root: root.clone() });
            }
            #[cfg(windows)]
            windows_rules::check(root)
                .map_err(|kind| refused(root, RootRefusal::Spelling(kind)))?;
            let path = roots[0].given.join(root);
            local_spelling(&path).map_err(|reason| refused(root, reason))?;
            let opened = Root::open(&path, root)?;
            if !is_local(&opened.canonical) {
                return Err(refused(root, RootRefusal::NotLocal));
            }
            opened
                .check_place(home)
                .map_err(|reason| refused(root, reason))?;
            roots.push(opened);
        }
        Ok(Self { roots })
    }

    /// The extra roots that aren't inside the project folder, with links resolved, in the
    /// project file's order. A project file can come from someone else's repository, so a client
    /// should show these to the person before relying on them (1.4).
    pub fn outside_project_folder(&self) -> Vec<&Path> {
        let folder = &self.roots[0].canonical;
        self.roots[1..]
            .iter()
            .filter(|root| contains(folder, &root.canonical).is_none())
            .map(|root| root.canonical.as_path())
            .collect()
    }

    /// The project folder, with links resolved.
    pub fn project_folder(&self) -> &Path {
        &self.roots[0].canonical
    }

    /// A checked path as [`ProjectRoots::resolve`] takes it. With its links resolved it may not be
    /// one: a mapped drive on Windows becomes the share behind it, which is refused as a spelling.
    pub fn spelled(&self, path: &ScopedPath) -> String {
        let mut spelled = self.roots[path.root].given.clone();
        spelled.extend(&path.relative);
        display_path(&spelled)
    }

    /// Every root, project folder first, with links resolved.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        self.roots.iter().map(|root| root.canonical.as_path())
    }
}

impl Root {
    fn open(path: &Path, name: &str) -> Result<Self, RootError> {
        let unreadable = |source| RootError::Unreadable {
            root: name.to_string(),
            source,
        };
        let given = std::path::absolute(path).map_err(unreadable)?;
        let canonical = match fs::canonicalize(&given) {
            Ok(canonical) => canonical,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(RootError::Missing {
                    root: name.to_string(),
                });
            }
            Err(err) => return Err(unreadable(err)),
        };
        if !fs::metadata(&canonical).map_err(unreadable)?.is_dir() {
            return Err(RootError::NotAFolder {
                root: name.to_string(),
            });
        }
        // A spelling with `..` in it (`std::path::absolute` keeps them on Unix) may not name the
        // folder it seems to once links are followed, so only the resolved spelling is kept.
        let given = if given.components().any(|part| part == Component::ParentDir) {
            canonical.clone()
        } else {
            given
        };
        Ok(Self { given, canonical })
    }

    /// Refuses a root that is a whole file system, or the user's home folder (`home`, with its
    /// links resolved) or a folder that holds it: a root of `../..` from `~/game` would otherwise
    /// reach every user's home folder.
    fn check_place(&self, home: Option<&Path>) -> Result<(), RootRefusal> {
        if self.canonical.parent().is_none() {
            return Err(RootRefusal::FilesystemRoot);
        }
        if home.is_some_and(|home| contains(&self.canonical, home).is_some()) {
            return Err(RootRefusal::ContainsHomeFolder);
        }
        Ok(())
    }
}

/// The user's home folder with its links resolved, if there is one.
fn home_folder() -> Option<PathBuf> {
    std::env::home_dir().and_then(|home| fs::canonicalize(home).ok())
}

/// Refuses, before the file system is touched, a path whose Windows prefix names a network
/// share or a device (`\\server\share`, `\\?\UNC\…`, `\\.\…`, `\\?\Volume…`). A drive
/// (`C:\`, `\\?\C:\`) is fine. Paths on other OSes have no prefix.
fn local_spelling(path: &Path) -> Result<(), RootRefusal> {
    if is_local(path) {
        Ok(())
    } else {
        Err(RootRefusal::NotLocal)
    }
}

/// Refuses a project folder spelled as a UNC or device path, before anything reads it, so opening
/// one never makes Windows contact the server it names. [`ProjectRoots::new`] checks this again.
pub(crate) fn check_project_folder_spelling(folder: &Path) -> Result<(), RootError> {
    local_spelling(folder).map_err(|reason| RootError::Refused {
        root: PROJECT_FOLDER_NAME.to_string(),
        reason,
    })
}

/// Whether `path` has no Windows prefix or a drive-letter one.
fn is_local(path: &Path) -> bool {
    use std::path::Prefix;
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => true,
    }
}

/// A path inside one of a project's roots. Only [`ProjectRoots::resolve`] builds one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedPath {
    root: usize,
    path: PathBuf,
    relative: PathBuf,
}

impl ScopedPath {
    /// The absolute path to use, with the links in its existing part resolved.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Which root it is in: 0 for the project folder, then the extra roots in the project file's
    /// order. When roots nest, the innermost.
    pub fn root_index(&self) -> usize {
        self.root
    }

    /// The path relative to its root; empty for the root itself.
    pub fn relative(&self) -> &Path {
        &self.relative
    }

    /// The path relative to its root with `/` separators, `.` for the root itself: a stable way to
    /// name the file in a result.
    pub fn relative_string(&self) -> String {
        let parts: Vec<String> = self
            .relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.is_empty() {
            ".".to_string()
        } else {
            parts.join("/")
        }
    }

    /// Whether this path is `other` or inside it.
    pub fn is_within(&self, other: &ScopedPath) -> bool {
        contains(&other.path, &self.path).is_some()
    }
}

/// Why a path was refused. The message doesn't repeat the path; [`PathError::input`] and the
/// error's `details` hold the agent's input as it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    kind: PathErrorKind,
    input: String,
}

/// Which rule a refused path broke (decision 0006 rule 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathErrorKind {
    /// The path is empty. Malformed: `invalid_request`.
    Empty,
    /// The path contains a NUL byte. Malformed: `invalid_request`.
    NulByte,
    /// On Windows, a name holds a character Windows doesn't allow (`<>"|?*` or a control
    /// character). Malformed: `invalid_request`.
    InvalidCharacter,
    /// A `..` leaves every root.
    Traversal,
    /// The path, with its links resolved, is outside every root.
    OutsideRoots,
    /// A link whose target doesn't exist, so where it leads can't be checked.
    DanglingLink,
    /// The path couldn't be resolved, so it can't be shown to be inside a root.
    Unresolvable,
    /// Windows: a verbatim (`\\?\`) or device (`\\.\`) path.
    DevicePath,
    /// Windows: a UNC path (`\\server\share`).
    UncPath,
    /// Windows: a drive-relative path such as `C:foo`.
    DriveRelative,
    /// Windows: a path rooted on the current drive, such as `\foo`.
    RootedWithoutDrive,
    /// Windows: an alternate data stream, `name:stream`.
    AlternateDataStream,
    /// Windows: a reserved device name, such as `CON` or `nul.txt`.
    ReservedName,
    /// Windows: a name ending in a dot or a space, which Windows would silently drop.
    TrailingDotOrSpace,
}

impl PathErrorKind {
    /// A short snake_case name, used in the error's `details`.
    pub fn name(self) -> &'static str {
        match self {
            PathErrorKind::Empty => "empty",
            PathErrorKind::NulByte => "nul_byte",
            PathErrorKind::InvalidCharacter => "invalid_character",
            PathErrorKind::Traversal => "traversal",
            PathErrorKind::OutsideRoots => "outside_roots",
            PathErrorKind::DanglingLink => "dangling_link",
            PathErrorKind::Unresolvable => "unresolvable",
            PathErrorKind::DevicePath => "device_path",
            PathErrorKind::UncPath => "unc_path",
            PathErrorKind::DriveRelative => "drive_relative",
            PathErrorKind::RootedWithoutDrive => "rooted_without_drive",
            PathErrorKind::AlternateDataStream => "alternate_data_stream",
            PathErrorKind::ReservedName => "reserved_name",
            PathErrorKind::TrailingDotOrSpace => "trailing_dot_or_space",
        }
    }

    fn describe(self) -> &'static str {
        match self {
            PathErrorKind::Empty => "the path is empty",
            PathErrorKind::NulByte => "the path contains a NUL byte",
            PathErrorKind::InvalidCharacter => "the path holds a character Windows doesn't allow",
            PathErrorKind::Traversal => "`..` leaves the project's roots",
            PathErrorKind::OutsideRoots => "the path is outside the project's roots",
            PathErrorKind::DanglingLink => "the path goes through a link whose target is missing",
            PathErrorKind::Unresolvable => "the path can't be resolved",
            PathErrorKind::DevicePath => "verbatim and device paths aren't allowed",
            PathErrorKind::UncPath => "network (UNC) paths aren't allowed",
            PathErrorKind::DriveRelative => "drive-relative paths such as `C:foo` aren't allowed",
            PathErrorKind::RootedWithoutDrive => "a path rooted without a drive isn't allowed",
            PathErrorKind::AlternateDataStream => "alternate data streams aren't allowed",
            PathErrorKind::ReservedName => "reserved device names aren't allowed",
            PathErrorKind::TrailingDotOrSpace => "names ending in a dot or a space aren't allowed",
        }
    }
}

impl PathError {
    fn new(kind: PathErrorKind, input: &str) -> Self {
        Self {
            kind,
            input: input.to_string(),
        }
    }

    /// Which rule the path broke.
    pub fn kind(&self) -> PathErrorKind {
        self.kind
    }

    /// The path as the agent sent it.
    pub fn input(&self) -> &str {
        &self.input
    }

    /// The 0005 error code: `invalid_request` for a malformed path, otherwise
    /// `path_outside_project`.
    pub fn code(&self) -> ErrorCode {
        match self.kind {
            PathErrorKind::Empty | PathErrorKind::NulByte | PathErrorKind::InvalidCharacter => {
                ErrorCode::InvalidRequest
            }
            _ => ErrorCode::PathOutsideProject,
        }
    }

    /// The structured error an operation returns, with the input and the rule in `details`.
    pub fn to_operation_error(&self) -> OperationError {
        OperationError {
            code: self.code(),
            message: self.to_string(),
            resource: None,
            details: Some(json!({ "input": self.input, "reason": self.kind.name() })),
            retriable: false,
        }
    }
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "path refused: {}", self.kind.describe())
    }
}

impl std::error::Error for PathError {}

impl ProjectRoots {
    /// Turns a path an operation received into a checked path inside one of the roots, or says
    /// which rule it broke (decision 0006 rule 7). Touches the file system only to read metadata
    /// and resolve links.
    pub fn resolve(&self, input: &str) -> Result<ScopedPath, PathError> {
        let fail = |kind| PathError::new(kind, input);
        if input.is_empty() {
            return Err(fail(PathErrorKind::Empty));
        }
        if input.contains('\0') {
            return Err(fail(PathErrorKind::NulByte));
        }
        #[cfg(windows)]
        windows_rules::check(input).map_err(fail)?;

        let candidate = self.lexical(Path::new(input)).map_err(fail)?;
        let full = resolve_links(&candidate).map_err(fail)?;
        let (root, depth) = self
            .roots
            .iter()
            .enumerate()
            .filter_map(|(index, root)| contains(&root.canonical, &full).map(|n| (index, n)))
            .max_by_key(|&(_, depth)| depth)
            .ok_or_else(|| fail(PathErrorKind::OutsideRoots))?;
        let relative = full.components().skip(depth).collect();
        Ok(ScopedPath {
            root,
            path: full,
            relative,
        })
    }

    /// Builds the path to check, resolving `.` and `..` by name. A relative path starts at the
    /// project folder; an absolute one that uses `..` must start inside a root. Every part is
    /// pushed on its own, so `/` never ends up inside a Windows verbatim path.
    fn lexical(&self, input: &Path) -> Result<PathBuf, PathErrorKind> {
        let parts: Vec<Component> = input.components().collect();
        let (mut path, rest) = if !input.is_absolute() {
            (self.roots[0].canonical.clone(), &parts[..])
        } else if !parts.contains(&Component::ParentDir) {
            return Ok(parts.iter().collect());
        } else {
            // Start from the innermost root the path is spelled under, in either spelling.
            let (root, matched) = self
                .roots
                .iter()
                .flat_map(|root| [&root.given, &root.canonical].map(|form| (root, form)))
                .filter_map(|(root, form)| lexical_prefix_len(&parts, form).map(|n| (root, n)))
                .max_by_key(|&(_, n)| n)
                .ok_or(PathErrorKind::Traversal)?;
            (root.canonical.clone(), &parts[matched..])
        };
        let mut depth = 0usize;
        for part in rest {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    if depth == 0 {
                        return Err(PathErrorKind::Traversal);
                    }
                    path.pop();
                    depth -= 1;
                }
                Component::Normal(name) => {
                    path.push(name);
                    depth += 1;
                }
                // A relative path can't hold these; a Windows `\\foo` is refused earlier.
                Component::RootDir | Component::Prefix(_) => {
                    return Err(PathErrorKind::OutsideRoots);
                }
            }
        }
        Ok(path)
    }
}

/// Resolves the links in the existing part of `path`: finds its nearest existing ancestor (a link
/// counts as existing even if its target doesn't), resolves that, and appends the rest. Only a
/// part that isn't there is skipped; any other error reading a part (no permission, a file where
/// a folder should be) means the path can't be shown to be inside a root, so it is refused.
fn resolve_links(path: &Path) -> Result<PathBuf, PathErrorKind> {
    let mut existing = path;
    let mut tail: Vec<&OsStr> = Vec::new();
    loop {
        match fs::symlink_metadata(existing) {
            Ok(_) => break,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                tail.push(existing.file_name().ok_or(PathErrorKind::Unresolvable)?);
                existing = existing.parent().ok_or(PathErrorKind::Unresolvable)?;
            }
            Err(_) => return Err(PathErrorKind::Unresolvable),
        }
    }
    let mut full = match fs::canonicalize(existing) {
        Ok(full) => full,
        // It exists as an entry but can't be followed: a link to nothing.
        Err(_) if fs::metadata(existing).is_err() => return Err(PathErrorKind::DanglingLink),
        Err(_) => return Err(PathErrorKind::Unresolvable),
    };
    for name in tail.iter().rev() {
        full.push(name);
    }
    Ok(full)
}

/// Whether names compare without regard to case on this OS's default file systems.
const CASE_INSENSITIVE: bool = cfg!(any(windows, target_os = "macos"));

fn same_name(a: &OsStr, b: &OsStr) -> bool {
    if a == b {
        return true;
    }
    if !CASE_INSENSITIVE {
        return false;
    }
    match (a.to_str(), b.to_str()) {
        (Some(a), Some(b)) => a.to_lowercase() == b.to_lowercase(),
        _ => false,
    }
}

/// How many of `parts` spell `root`, if they start with it (names compared as [`same_name`]).
fn lexical_prefix_len(parts: &[Component], root: &Path) -> Option<usize> {
    let root: Vec<Component> = root.components().collect();
    let matches = parts.len() >= root.len()
        && parts
            .iter()
            .zip(&root)
            .all(|(a, b)| same_name(a.as_os_str(), b.as_os_str()));
    matches.then_some(root.len())
}

/// If `path` is `root` or inside it, how many components `root` has. Both have their links
/// resolved. On Windows, names compare without case. On macOS, a prefix whose spelling differs
/// only in case counts when it is the same folder as `root` (same device and inode).
fn contains(root: &Path, path: &Path) -> Option<usize> {
    let depth = root.components().count();
    if path.components().count() < depth {
        return None;
    }
    let spelled_alike = if cfg!(windows) {
        path.components()
            .zip(root.components())
            .all(|(a, b)| same_name(a.as_os_str(), b.as_os_str()))
    } else {
        path.starts_with(root)
    };
    if spelled_alike {
        return Some(depth);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        let prefix: PathBuf = path.components().take(depth).collect();
        if let (Ok(a), Ok(b)) = (fs::metadata(&prefix), fs::metadata(root))
            && a.dev() == b.dev()
            && a.ino() == b.ino()
        {
            return Some(depth);
        }
    }
    None
}

/// The filesystem adapter's way of asking for a path check (decision 0009 rule 2): the same
/// [`ProjectRoots::resolve`], so the checks live only here.
impl betterstudio_adapter_filesystem::RootCheck for ProjectRoots {
    fn resolve(
        &self,
        input: &str,
    ) -> Result<
        betterstudio_adapter_filesystem::Resolved,
        betterstudio_adapter_filesystem::PathRefusal,
    > {
        ProjectRoots::resolve(self, input)
            .map(|scoped| betterstudio_adapter_filesystem::Resolved {
                path: scoped.path().to_path_buf(),
                root_index: scoped.root_index(),
                relative: scoped.relative_string(),
            })
            .map_err(|err| betterstudio_adapter_filesystem::PathRefusal {
                code: err.code(),
                reason: err.kind().name().to_string(),
                message: err.to_string(),
            })
    }
}

/// Windows' path rules, as plain string checks so they can be tested on every OS. Only Windows
/// builds apply them in [`ProjectRoots::resolve`].
///
/// Why each holds against `std::path` and Win32 (Microsoft's "Naming Files, Paths, and
/// Namespaces"): Win32 strips trailing dots and spaces and maps reserved names to devices before
/// a file is opened, so `name.` and `nul.txt` would not name what the check saw; `\\?\` turns
/// that normalisation off and `\\.\` reaches devices, so neither may be used; `C:foo` depends on
/// the process's current folder on drive C, and `\foo` on the current drive, neither of which the
/// check controls; `\\server\share` leaves the machine; a `:` after the drive names an alternate
/// data stream, a hidden part of a file.
pub mod windows_rules {
    use super::PathErrorKind;

    /// Checks `input` against the Windows rules, treating `/` and `\\` alike.
    pub fn check(input: &str) -> Result<(), PathErrorKind> {
        let path = input.replace('/', "\\");
        if path.starts_with(r"\\?\") || path.starts_with(r"\\.\") || path.starts_with(r"\??\") {
            return Err(PathErrorKind::DevicePath);
        }
        if path.starts_with(r"\\") {
            return Err(PathErrorKind::UncPath);
        }
        let bytes = path.as_bytes();
        let rest = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            if bytes.get(2) != Some(&b'\\') {
                return Err(PathErrorKind::DriveRelative);
            }
            &path[3..]
        } else if path.starts_with('\\') {
            return Err(PathErrorKind::RootedWithoutDrive);
        } else {
            &path[..]
        };
        for name in rest.split('\\') {
            if name.is_empty() || name == "." || name == ".." {
                continue;
            }
            if name
                .chars()
                .any(|c| c < ' ' || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
            {
                return Err(PathErrorKind::InvalidCharacter);
            }
            if name.contains(':') {
                return Err(PathErrorKind::AlternateDataStream);
            }
            if name.ends_with('.') || name.ends_with(' ') {
                return Err(PathErrorKind::TrailingDotOrSpace);
            }
            if is_reserved(name) {
                return Err(PathErrorKind::ReservedName);
            }
        }
        Ok(())
    }

    /// `CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9` (and the superscript digits ¹²³),
    /// `CONIN$` and `CONOUT$`, in any case, alone or before an extension.
    fn is_reserved(name: &str) -> bool {
        let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
        let stem = stem.to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) {
            return true;
        }
        let mut chars = stem.chars();
        let prefix: String = chars.by_ref().take(3).collect();
        let digit: Vec<char> = chars.collect();
        (prefix == "COM" || prefix == "LPT")
            && matches!(digit.as_slice(), [d] if d.is_ascii_digit() || matches!(d, '¹' | '²' | '³'))
    }
}

/// A path for people: on Windows, `\\?\C:\x` is shown as `C:\x`. Other paths are unchanged.
pub fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows)
        && let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return rest.to_string();
    }
    text
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tempfile::TempDir;

    #[cfg(windows)]
    #[test]
    fn a_file_on_a_mapped_drive_has_a_spelling_that_is_taken() {
        let roots = ProjectRoots {
            roots: vec![Root {
                given: r"Z:\game".into(),
                canonical: r"\\?\UNC\server\share\game".into(),
            }],
        };
        let path = ScopedPath {
            root: 0,
            path: r"\\?\UNC\server\share\game\art\a.blend".into(),
            relative: r"art\a.blend".into(),
        };
        let resolved = display_path(path.path());
        assert!(windows_rules::check(&resolved).is_err(), "{resolved}");
        let spelled = roots.spelled(&path);
        assert_eq!(spelled, r"Z:\game\art\a.blend");
        assert_eq!(windows_rules::check(&spelled), Ok(()));
    }

    /// A project `game` with an extra root `shared` beside it, and a folder `outside` that is in
    /// neither:
    ///
    /// ```text
    /// <tmp>/game/src/main.luau      project folder (root 0)
    /// <tmp>/game/a/, <tmp>/game/b/
    /// <tmp>/shared/asset.txt        extra root "../shared" (root 1)
    /// <tmp>/outside/secret.txt      outside every root
    /// ```
    pub(crate) struct Fixture {
        _dir: TempDir,
        pub(crate) project: PathBuf,
        pub(crate) shared: PathBuf,
        pub(crate) outside: PathBuf,
        pub(crate) roots: ProjectRoots,
    }

    pub(crate) fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("game");
        let shared = dir.path().join("shared");
        let outside = dir.path().join("outside");
        for folder in [
            project.join("src"),
            project.join("a"),
            project.join("b"),
            shared.clone(),
            outside.clone(),
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(project.join("src").join("main.luau"), "print(1)").unwrap();
        fs::write(shared.join("asset.txt"), "asset").unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        let roots = ProjectRoots::new(&project, &["../shared".to_string()]).unwrap();
        Fixture {
            _dir: dir,
            project,
            shared,
            outside,
            roots,
        }
    }

    /// Makes a directory symlink. Never skips: if the OS refuses, the test fails.
    pub(crate) fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).expect("create a symlink");
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(target, link).expect("create a directory symlink");
    }

    fn text(path: &Path) -> String {
        path.to_str().expect("test paths are UTF-8").to_string()
    }

    /// The filesystem adapter checks every mapping path through this module (decision 0009
    /// rule 2): a sync mapping whose folder reaches outside, or links outside, is refused for
    /// that entry, and the rest maps.
    #[test]
    fn filesystem_adapter_checks_paths_through_project_roots() {
        use betterstudio_adapter_filesystem::{Mapping, RootCheck, WarningReason};
        let fx = fixture();
        let checked = RootCheck::resolve(&fx.roots, "src/main.luau").unwrap();
        assert_eq!(checked.relative, "src/main.luau");
        assert_eq!(checked.root_index, 0);
        let refused = RootCheck::resolve(&fx.roots, "../outside/secret.txt").unwrap_err();
        assert_eq!(refused.code, ErrorCode::PathOutsideProject);
        assert_eq!(refused.reason, "traversal");
        let outside = text(&fx.outside.join("secret.txt"));
        let refused = RootCheck::resolve(&fx.roots, &outside).unwrap_err();
        assert_eq!(refused.reason, "outside_roots");

        link_dir(&fx.outside, &fx.project.join("linked"));
        fs::create_dir_all(fx.project.join(".betterstudio")).unwrap();
        fs::write(
            fx.project.join(".betterstudio").join("sync.json"),
            r#"{ "format_version": 1, "tool": "script_sync", "folders": [
                { "dir": "src", "studio_path": "ServerScriptService" },
                { "dir": "linked", "studio_path": "ServerStorage" },
                { "dir": "../outside", "studio_path": "Workspace" } ] }"#,
        )
        .unwrap();
        let mapping = Mapping::load(&fx.roots).unwrap();
        let mapped: Vec<(&str, &str)> = mapping
            .mapped_files()
            .map(|(path, script)| (path, script.studio_path.as_str()))
            .collect();
        assert_eq!(mapped, vec![("src/main.luau", "ServerScriptService.main")]);
        let warnings: Vec<_> = mapping.warnings().iter().map(|w| w.reason).collect();
        assert_eq!(
            warnings,
            vec![
                WarningReason::PathOutsideProject,
                WarningReason::PathOutsideProject
            ]
        );
    }

    pub(crate) fn accepted(roots: &ProjectRoots, input: &str) -> ScopedPath {
        roots
            .resolve(input)
            .unwrap_or_else(|err| panic!("{input:?} was refused: {err:?}"))
    }

    pub(crate) fn refused(roots: &ProjectRoots, input: &str, kind: PathErrorKind) -> PathError {
        let err = match roots.resolve(input) {
            Ok(path) => panic!("{input:?} was accepted as {path:?}"),
            Err(err) => err,
        };
        assert_eq!(err.kind(), kind, "{input:?}");
        assert_eq!(err.input(), input);
        err
    }

    #[test]
    fn a_plain_relative_file_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, "src/main.luau");
        assert_eq!(path.root_index(), 0);
        assert_eq!(path.relative_string(), "src/main.luau");
        assert_eq!(
            path.path(),
            fs::canonicalize(f.project.join("src").join("main.luau")).unwrap()
        );
    }

    #[test]
    fn a_file_that_doesnt_exist_yet_in_an_existing_folder_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, "src/new.luau");
        assert_eq!(path.relative_string(), "src/new.luau");
        let deeper = accepted(&f.roots, "src/new/deeper/file.luau");
        assert_eq!(deeper.relative_string(), "src/new/deeper/file.luau");
    }

    #[test]
    fn dot_dot_that_stays_inside_is_accepted() {
        let f = fixture();
        assert_eq!(accepted(&f.roots, "a/../b").relative_string(), "b");
        assert_eq!(
            accepted(&f.roots, "./src/./main.luau").relative_string(),
            "src/main.luau"
        );
    }

    #[test]
    fn the_project_folder_itself_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, ".");
        assert_eq!(path.relative_string(), ".");
        assert_eq!(path.path(), f.roots.project_folder());
    }

    #[test]
    fn dot_dot_escaping_a_root_is_refused() {
        let f = fixture();
        for input in [
            "..",
            "../outside/secret.txt",
            "a/../../x",
            "src/../../shared/asset.txt",
        ] {
            let err = refused(&f.roots, input, PathErrorKind::Traversal);
            assert_eq!(err.code(), ErrorCode::PathOutsideProject);
        }
    }

    #[test]
    fn dot_dot_that_leaves_and_comes_back_is_refused() {
        let f = fixture();
        refused(
            &f.roots,
            "a/../../game/src/main.luau",
            PathErrorKind::Traversal,
        );
        let absolute = format!("{}/../game/src/main.luau", text(&f.project));
        refused(&f.roots, &absolute, PathErrorKind::Traversal);
    }

    #[test]
    fn an_absolute_path_with_dot_dot_that_stays_inside_is_accepted() {
        let f = fixture();
        let input = format!("{}/src/../src/main.luau", text(&f.project));
        assert_eq!(
            accepted(&f.roots, &input).relative_string(),
            "src/main.luau"
        );
    }

    #[test]
    fn an_absolute_path_outside_every_root_is_refused() {
        let f = fixture();
        let err = refused(
            &f.roots,
            &text(&f.outside.join("secret.txt")),
            PathErrorKind::OutsideRoots,
        );
        assert_eq!(err.code(), ErrorCode::PathOutsideProject);
        refused(
            &f.roots,
            &text(&f.outside.join("new.txt")),
            PathErrorKind::OutsideRoots,
        );
    }

    #[test]
    fn an_absolute_path_inside_an_extra_root_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, &text(&f.shared.join("asset.txt")));
        assert_eq!(path.root_index(), 1);
        assert_eq!(path.relative_string(), "asset.txt");
    }

    #[test]
    fn an_absolute_path_inside_the_project_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, &text(&f.project.join("src").join("main.luau")));
        assert_eq!(path.root_index(), 0);
        assert_eq!(path.relative_string(), "src/main.luau");
    }

    #[test]
    fn a_symlink_to_outside_is_refused() {
        let f = fixture();
        link_dir(&f.outside, &f.project.join("escape"));
        refused(&f.roots, "escape", PathErrorKind::OutsideRoots);
        refused(&f.roots, "escape/secret.txt", PathErrorKind::OutsideRoots);
    }

    #[test]
    fn a_missing_file_under_a_symlinked_folder_outside_is_refused() {
        let f = fixture();
        link_dir(&f.outside, &f.project.join("escape"));
        refused(&f.roots, "escape/new.txt", PathErrorKind::OutsideRoots);
        refused(
            &f.roots,
            "escape/new/deeper.txt",
            PathErrorKind::OutsideRoots,
        );
    }

    #[test]
    fn a_symlink_pointing_inside_is_accepted() {
        let f = fixture();
        link_dir(&f.project.join("src"), &f.project.join("alias"));
        let path = accepted(&f.roots, "alias/main.luau");
        assert_eq!(path.root_index(), 0);
        assert_eq!(path.relative_string(), "src/main.luau");
        // A link from the project into an extra root lands in that root.
        link_dir(&f.shared, &f.project.join("to_shared"));
        let shared = accepted(&f.roots, "to_shared/asset.txt");
        assert_eq!(shared.root_index(), 1);
    }

    #[test]
    fn a_dangling_symlink_is_refused() {
        let f = fixture();
        link_dir(&f.outside.join("missing"), &f.project.join("dangling"));
        refused(&f.roots, "dangling", PathErrorKind::DanglingLink);
        refused(&f.roots, "dangling/new.txt", PathErrorKind::DanglingLink);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_through_a_file_is_refused_as_unresolvable() {
        // Reading `main.luau/x` fails with "not a directory", not "not found", so the walk up to
        // an existing ancestor stops there instead of skipping the part.
        let f = fixture();
        let err = refused(&f.roots, "src/main.luau/x", PathErrorKind::Unresolvable);
        assert_eq!(err.code(), ErrorCode::PathOutsideProject);
    }

    #[test]
    fn an_empty_path_is_refused_as_malformed() {
        let f = fixture();
        let err = refused(&f.roots, "", PathErrorKind::Empty);
        assert_eq!(err.code(), ErrorCode::InvalidRequest);
    }

    #[test]
    fn a_path_with_a_nul_byte_is_refused_as_malformed() {
        let f = fixture();
        let err = refused(&f.roots, "src/ma\0in.luau", PathErrorKind::NulByte);
        assert_eq!(err.code(), ErrorCode::InvalidRequest);
    }

    #[test]
    fn a_refusal_carries_the_input_and_rule_but_no_resolved_path() {
        let f = fixture();
        let error = refused(&f.roots, "../outside", PathErrorKind::Traversal).to_operation_error();
        assert_eq!(error.code, ErrorCode::PathOutsideProject);
        assert_eq!(
            error.details,
            Some(json!({ "input": "../outside", "reason": "traversal" }))
        );
        let project = text(f.roots.project_folder());
        assert!(!error.message.contains(&project), "{}", error.message);
    }

    #[test]
    fn is_within_compares_resolved_paths() {
        let f = fixture();
        let src = accepted(&f.roots, "src");
        assert!(accepted(&f.roots, "src/main.luau").is_within(&src));
        assert!(accepted(&f.roots, "src/new/x.luau").is_within(&src));
        assert!(src.is_within(&src));
        assert!(!accepted(&f.roots, "a/x").is_within(&src));
        assert!(!accepted(&f.roots, "srcx").is_within(&src));
    }

    fn refused_root(project: &Path, extra: &[String]) -> (String, RootRefusal) {
        match ProjectRoots::new(project, extra) {
            Err(RootError::Refused { root, reason }) => (root, reason),
            Err(err) => panic!("{extra:?} failed with {err:?}, not a refusal"),
            Ok(roots) => panic!("{extra:?} was accepted: {roots:?}"),
        }
    }

    /// The file system root above `path`: `/`, or `C:\` on Windows.
    fn filesystem_root(path: &Path) -> String {
        text(path.ancestors().last().unwrap())
    }

    #[test]
    fn a_filesystem_root_as_an_extra_root_is_refused() {
        let f = fixture();
        let root = filesystem_root(&f.project);
        let (name, reason) = refused_root(&f.project, std::slice::from_ref(&root));
        assert_eq!(reason, RootRefusal::FilesystemRoot);
        assert_eq!(name, root);
    }

    #[test]
    fn a_relative_extra_root_that_climbs_to_the_filesystem_root_is_refused() {
        let f = fixture();
        let climb = vec!["..".to_string(); f.project.components().count() + 2].join("/");
        let (_, reason) = refused_root(&f.project, &[climb]);
        assert_eq!(reason, RootRefusal::FilesystemRoot);
    }

    #[test]
    fn the_home_folder_as_an_extra_root_is_refused() {
        let f = fixture();
        let home = std::env::home_dir().expect("the test machine has a home folder");
        let (_, reason) = refused_root(&f.project, &[text(&home)]);
        assert_eq!(reason, RootRefusal::ContainsHomeFolder);
    }

    #[test]
    fn the_home_folder_or_a_filesystem_root_as_the_project_folder_is_refused() {
        let home = std::env::home_dir().expect("the test machine has a home folder");
        let (name, reason) = refused_root(&home, &[]);
        assert_eq!(
            (name.as_str(), reason),
            (".", RootRefusal::ContainsHomeFolder)
        );
        let root = PathBuf::from(filesystem_root(&home));
        let (name, reason) = refused_root(&root, &[]);
        assert_eq!((name.as_str(), reason), (".", RootRefusal::FilesystemRoot));
    }

    /// A fake home folder at `<tmp>/users/me` holding the project `game` and a folder `shared`.
    struct FakeHome {
        _dir: tempfile::TempDir,
        /// As spelled, for roots: on Windows the resolved spelling is a verbatim `\\?\` path,
        /// which an extra root may not use.
        given: PathBuf,
        /// With links resolved, as [`ProjectRoots::with_home`] wants it.
        resolved: PathBuf,
    }

    fn fake_home() -> FakeHome {
        let dir = tempfile::tempdir().unwrap();
        let given = dir.path().join("users").join("me");
        fs::create_dir_all(given.join("game")).unwrap();
        fs::create_dir_all(given.join("shared")).unwrap();
        let resolved = fs::canonicalize(&given).unwrap();
        FakeHome {
            _dir: dir,
            given,
            resolved,
        }
    }

    fn refused_with_home(
        project: &Path,
        extra: &[String],
        home: &FakeHome,
    ) -> (String, RootRefusal) {
        match ProjectRoots::with_home(project, extra, Some(&home.resolved)) {
            Err(RootError::Refused { root, reason }) => (root, reason),
            Err(err) => panic!("{extra:?} failed with {err:?}, not a refusal"),
            Ok(roots) => panic!("{extra:?} was accepted: {roots:?}"),
        }
    }

    #[test]
    fn the_parent_of_the_home_folder_as_an_extra_root_is_refused() {
        let home = fake_home();
        let parent = text(home.given.parent().unwrap());
        let project = home.given.join("game");
        let (name, reason) = refused_with_home(&project, std::slice::from_ref(&parent), &home);
        assert_eq!((name, reason), (parent, RootRefusal::ContainsHomeFolder));
    }

    #[test]
    fn a_relative_extra_root_that_climbs_above_the_home_folder_is_refused() {
        let home = fake_home();
        let project = home.given.join("game");
        let (name, reason) = refused_with_home(&project, &["../..".to_string()], &home);
        assert_eq!(
            (name.as_str(), reason),
            ("../..", RootRefusal::ContainsHomeFolder)
        );
        let (_, reason) = refused_with_home(&project, &["..".to_string()], &home);
        assert_eq!(reason, RootRefusal::ContainsHomeFolder);
    }

    #[test]
    fn a_project_folder_that_holds_the_home_folder_is_refused() {
        let home = fake_home();
        let (name, reason) = refused_with_home(home.given.parent().unwrap(), &[], &home);
        assert_eq!(
            (name.as_str(), reason),
            (".", RootRefusal::ContainsHomeFolder)
        );
    }

    #[test]
    fn roots_inside_the_home_folder_are_accepted() {
        let home = fake_home();
        let project = home.given.join("game");
        let roots =
            ProjectRoots::with_home(&project, &["../shared".to_string()], Some(&home.resolved))
                .expect("roots inside the home folder are fine");
        let (game, shared) = (home.resolved.join("game"), home.resolved.join("shared"));
        assert_eq!(
            roots.folders().collect::<Vec<_>>(),
            vec![game.as_path(), shared.as_path()]
        );
    }

    #[test]
    fn a_refused_root_message_names_the_rule_and_not_a_full_path() {
        let home = std::env::home_dir().expect("the test machine has a home folder");
        let err = ProjectRoots::new(&home, &[]).unwrap_err();
        let message = err.to_string();
        assert_eq!(
            message,
            "the project folder isn't allowed: the home folder, or a folder that holds it, can't be a root"
        );
        assert!(!message.contains(&text(&home)), "{message}");
    }

    #[test]
    fn roots_outside_the_project_folder_are_listed() {
        let f = fixture();
        fs::create_dir(f.project.join("art")).unwrap();
        let roots = ProjectRoots::new(
            &f.project,
            &["art".to_string(), "../shared".to_string(), text(&f.outside)],
        )
        .unwrap();
        let outside: Vec<PathBuf> = roots
            .outside_project_folder()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        assert_eq!(
            outside,
            [
                fs::canonicalize(&f.shared).unwrap(),
                fs::canonicalize(&f.outside).unwrap()
            ]
        );
        let inside_only = ProjectRoots::new(&f.project, &["art".to_string()]).unwrap();
        assert!(inside_only.outside_project_folder().is_empty());
    }

    // The Windows rules as plain string checks, run on every OS. `paths::windows` runs them
    // through `resolve` on Windows.

    #[test]
    fn windows_rules_refuse_prefixes() {
        use windows_rules::check;
        assert_eq!(check(r"\\?\C:\x"), Err(PathErrorKind::DevicePath));
        assert_eq!(check(r"\\.\pipe\x"), Err(PathErrorKind::DevicePath));
        assert_eq!(check("//?/C:/x"), Err(PathErrorKind::DevicePath));
        assert_eq!(check(r"\??\C:\x"), Err(PathErrorKind::DevicePath));
        assert_eq!(check(r"\\server\share\x"), Err(PathErrorKind::UncPath));
        assert_eq!(check("//server/share/x"), Err(PathErrorKind::UncPath));
        assert_eq!(check("C:foo"), Err(PathErrorKind::DriveRelative));
        assert_eq!(check("C:"), Err(PathErrorKind::DriveRelative));
        assert_eq!(check(r"\Windows"), Err(PathErrorKind::RootedWithoutDrive));
    }

    #[test]
    fn windows_rules_refuse_names() {
        use windows_rules::check;
        for (input, kind) in [
            ("file.txt:stream", PathErrorKind::AlternateDataStream),
            (r"C:\x\file.txt::$DATA", PathErrorKind::AlternateDataStream),
            ("CON", PathErrorKind::ReservedName),
            ("src/con", PathErrorKind::ReservedName),
            ("nul.txt", PathErrorKind::ReservedName),
            ("NUL .txt", PathErrorKind::ReservedName),
            ("COM1", PathErrorKind::ReservedName),
            ("lpt9.log", PathErrorKind::ReservedName),
            ("com¹", PathErrorKind::ReservedName),
            ("conin$", PathErrorKind::ReservedName),
            ("name.", PathErrorKind::TrailingDotOrSpace),
            ("name ", PathErrorKind::TrailingDotOrSpace),
            ("dir./x", PathErrorKind::TrailingDotOrSpace),
            ("a?b", PathErrorKind::InvalidCharacter),
            ("a*b", PathErrorKind::InvalidCharacter),
            ("a\u{1}b", PathErrorKind::InvalidCharacter),
        ] {
            assert_eq!(check(input), Err(kind), "{input:?}");
        }
    }

    #[test]
    fn windows_rules_accept_ordinary_paths() {
        use windows_rules::check;
        for input in [
            "src/main.luau",
            r"src\main.luau",
            r"C:\Users\me\game\src",
            "C:/Users/me/game",
            "a/../b",
            "./x",
            "console.log",
            "COM10",
            "CONFIG",
            "nullable.txt",
            ".betterstudio",
        ] {
            assert_eq!(check(input), Ok(()), "{input:?}");
        }
    }
}

/// Windows-only cases, through [`ProjectRoots::resolve`] on a real Windows file system (CI's
/// `windows-latest`).
#[cfg(all(test, windows))]
mod windows {
    use super::tests::{accepted, fixture, refused};
    use super::*;

    fn text(path: &Path) -> String {
        path.to_str().unwrap().to_string()
    }

    /// Makes a directory junction with `mklink /J`, which needs no privilege. Never skips.
    fn junction(target: &Path, link: &Path) {
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("run mklink");
        assert!(
            output.status.success(),
            "mklink /J failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn refused_root(project: &Path, extra: &[&str]) -> RootRefusal {
        let extra: Vec<String> = extra.iter().map(|root| root.to_string()).collect();
        match ProjectRoots::new(project, &extra) {
            Err(RootError::Refused { reason, .. }) => reason,
            Err(err) => panic!("{extra:?} failed with {err:?}, not a refusal"),
            Ok(roots) => panic!("{extra:?} was accepted: {roots:?}"),
        }
    }

    #[test]
    fn a_unc_extra_root_is_refused_without_contacting_the_server() {
        let f = fixture();
        // The name doesn't resolve; a refusal after a network lookup would take seconds and
        // fail as Missing or Unreadable instead.
        for root in [
            r"\\betterstudio-no-such-host\share",
            "//betterstudio-no-such-host/share",
        ] {
            assert_eq!(
                refused_root(&f.project, &[root]),
                RootRefusal::Spelling(PathErrorKind::UncPath),
                "{root}"
            );
        }
    }

    #[test]
    fn a_device_or_verbatim_extra_root_is_refused() {
        let f = fixture();
        for root in [
            r"\\.\C:\Windows",
            r"\\?\UNC\betterstudio-no-such-host\share",
            r"\\?\C:\Windows",
            r"\\.\pipe\x",
        ] {
            assert_eq!(
                refused_root(&f.project, &[root]),
                RootRefusal::Spelling(PathErrorKind::DevicePath),
                "{root}"
            );
        }
    }

    #[test]
    fn a_drive_relative_or_driveless_extra_root_is_refused() {
        let f = fixture();
        assert_eq!(
            refused_root(&f.project, &["C:Windows"]),
            RootRefusal::Spelling(PathErrorKind::DriveRelative)
        );
        assert_eq!(
            refused_root(&f.project, &[r"\Windows"]),
            RootRefusal::Spelling(PathErrorKind::RootedWithoutDrive)
        );
    }

    #[test]
    fn a_drive_root_as_an_extra_root_is_refused() {
        let f = fixture();
        let drive = format!("{}\\", &text(&f.project)[..2]);
        assert_eq!(
            refused_root(&f.project, &[drive.as_str()]),
            RootRefusal::FilesystemRoot
        );
        assert_eq!(
            refused_root(&f.project, &["C:/"]),
            RootRefusal::FilesystemRoot
        );
    }

    #[test]
    fn a_unc_or_device_project_folder_is_refused() {
        for folder in [
            r"\\betterstudio-no-such-host\share\game",
            r"\\?\UNC\betterstudio-no-such-host\share\game",
            r"\\.\C:\game",
        ] {
            assert_eq!(
                refused_root(Path::new(folder), &[]),
                RootRefusal::NotLocal,
                "{folder}"
            );
        }
    }

    #[test]
    fn a_verbatim_drive_project_folder_is_accepted() {
        let f = fixture();
        let verbatim = fs::canonicalize(&f.project).unwrap();
        assert!(text(&verbatim).starts_with(r"\\?\"), "{verbatim:?}");
        ProjectRoots::new(&verbatim, &["../shared".to_string()]).unwrap();
    }

    #[test]
    fn a_verbatim_path_outside_is_refused() {
        let f = fixture();
        let input = format!(r"\\?\{}", text(&f.outside.join("secret.txt")));
        refused(&f.roots, &input, PathErrorKind::DevicePath);
        refused(
            &f.roots,
            r"\\?\C:\Windows\win.ini",
            PathErrorKind::DevicePath,
        );
    }

    #[test]
    fn a_verbatim_path_inside_is_refused_too() {
        let f = fixture();
        let input = format!(r"\\?\{}", text(&f.project.join("src").join("main.luau")));
        refused(&f.roots, &input, PathErrorKind::DevicePath);
    }

    #[test]
    fn a_device_path_is_refused() {
        let f = fixture();
        refused(&f.roots, r"\\.\pipe\x", PathErrorKind::DevicePath);
        refused(&f.roots, r"\\.\C:\x", PathErrorKind::DevicePath);
    }

    #[test]
    fn a_unc_path_is_refused() {
        let f = fixture();
        refused(&f.roots, r"\\server\share\x", PathErrorKind::UncPath);
        refused(&f.roots, "//server/share/x", PathErrorKind::UncPath);
    }

    #[test]
    fn a_drive_relative_path_is_refused() {
        let f = fixture();
        refused(&f.roots, "C:foo", PathErrorKind::DriveRelative);
    }

    #[test]
    fn a_path_rooted_without_a_drive_is_refused() {
        let f = fixture();
        refused(
            &f.roots,
            r"\Windows\win.ini",
            PathErrorKind::RootedWithoutDrive,
        );
    }

    #[test]
    fn an_alternate_data_stream_is_refused() {
        let f = fixture();
        refused(
            &f.roots,
            "file.txt:stream",
            PathErrorKind::AlternateDataStream,
        );
        refused(
            &f.roots,
            r"src\main.luau:hidden",
            PathErrorKind::AlternateDataStream,
        );
    }

    #[test]
    fn con_is_refused() {
        let f = fixture();
        refused(&f.roots, "CON", PathErrorKind::ReservedName);
        refused(&f.roots, r"src\con", PathErrorKind::ReservedName);
    }

    #[test]
    fn nul_with_an_extension_is_refused() {
        let f = fixture();
        refused(&f.roots, "nul.txt", PathErrorKind::ReservedName);
    }

    #[test]
    fn com1_is_refused() {
        let f = fixture();
        refused(&f.roots, "COM1", PathErrorKind::ReservedName);
        refused(&f.roots, "lpt1.log", PathErrorKind::ReservedName);
    }

    #[test]
    fn a_trailing_dot_is_refused() {
        let f = fixture();
        refused(&f.roots, "name.", PathErrorKind::TrailingDotOrSpace);
    }

    #[test]
    fn a_trailing_space_is_refused() {
        let f = fixture();
        refused(&f.roots, "name ", PathErrorKind::TrailingDotOrSpace);
    }

    #[test]
    fn a_character_windows_forbids_is_refused_as_malformed() {
        let f = fixture();
        let err = refused(&f.roots, "a?b", PathErrorKind::InvalidCharacter);
        assert_eq!(err.code(), ErrorCode::InvalidRequest);
    }

    #[test]
    fn a_junction_to_outside_is_refused() {
        let f = fixture();
        junction(&f.outside, &f.project.join("escape"));
        refused(&f.roots, r"escape\secret.txt", PathErrorKind::OutsideRoots);
        refused(&f.roots, r"escape\new.txt", PathErrorKind::OutsideRoots);
    }

    #[test]
    fn a_junction_inside_is_accepted() {
        let f = fixture();
        junction(&f.project.join("src"), &f.project.join("alias"));
        assert_eq!(
            accepted(&f.roots, r"alias\main.luau").relative_string(),
            "src/main.luau"
        );
    }

    #[test]
    fn a_path_in_different_letter_case_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, r"SRC\MAIN.LUAU");
        assert_eq!(path.root_index(), 0);
        let upper = text(&f.project.join("src").join("main.luau")).to_uppercase();
        assert_eq!(accepted(&f.roots, &upper).root_index(), 0);
    }

    #[test]
    fn forward_slashes_are_accepted() {
        let f = fixture();
        assert_eq!(
            accepted(&f.roots, "src/main.luau").relative_string(),
            "src/main.luau"
        );
        let absolute = format!("{}/src/main.luau", text(&f.project).replace('\\', "/"));
        assert_eq!(
            accepted(&f.roots, &absolute).relative_string(),
            "src/main.luau"
        );
    }
}

/// macOS-only cases, on the runner's default case-insensitive volume (CI's `macos-latest`).
#[cfg(all(test, target_os = "macos"))]
mod macos {
    use super::tests::{accepted, fixture};

    #[test]
    fn a_relative_path_in_different_letter_case_is_accepted() {
        let f = fixture();
        let path = accepted(&f.roots, "SRC/MAIN.LUAU");
        assert_eq!(path.root_index(), 0);
    }

    #[test]
    fn an_absolute_path_in_different_letter_case_is_accepted() {
        let f = fixture();
        let input = format!(
            "{}/SRC/MAIN.LUAU",
            f.project.to_str().unwrap().to_uppercase()
        );
        let path = accepted(&f.roots, &input);
        assert_eq!(path.root_index(), 0);
        assert_eq!(path.relative_string().to_lowercase(), "src/main.luau");
    }

    #[test]
    fn a_path_spelled_through_the_var_symlink_is_accepted() {
        // The temp folder is under /var, a link to /private/var, so the project folder's
        // spelling and its resolved path differ.
        let f = fixture();
        let input = format!("{}/src/main.luau", f.project.to_str().unwrap());
        assert_eq!(
            accepted(&f.roots, &input).relative_string(),
            "src/main.luau"
        );
        let dotted = format!("{}/a/../src/main.luau", f.project.to_str().unwrap());
        assert_eq!(
            accepted(&f.roots, &dotted).relative_string(),
            "src/main.luau"
        );
    }
}
