//! A project's roots, and the one function that turns a path an operation receives into a checked
//! path inside them (spec §13.6, decision 0006 rule 7).

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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
}

impl fmt::Display for RootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RootError::Missing { root } => write!(f, "root {root:?} doesn't exist"),
            RootError::NotAFolder { root } => write!(f, "root {root:?} isn't a folder"),
            RootError::Unreadable { root, source } => {
                write!(f, "root {root:?} can't be read: {source}")
            }
        }
    }
}

impl std::error::Error for RootError {}

impl ProjectRoots {
    /// The project folder and its extra roots. Relative extra roots are relative to the project
    /// folder. Each must exist and be a folder.
    pub fn new(project_folder: &Path, extra: &[String]) -> Result<Self, RootError> {
        let folder_name = project_folder.display().to_string();
        let mut roots = vec![Root::open(project_folder, &folder_name)?];
        for root in extra {
            if root.is_empty() {
                return Err(RootError::Missing { root: root.clone() });
            }
            roots.push(Root::open(&roots[0].given.join(root), root)?);
        }
        Ok(Self { roots })
    }

    /// The project folder, with links resolved.
    pub fn project_folder(&self) -> &Path {
        &self.roots[0].canonical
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
        Ok(Self { given, canonical })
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
