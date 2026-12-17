//! Test helpers: a simple [`RootCheck`] over temporary folders, and fixture copies.
//!
//! The real root check is core's `paths.rs` (decision 0006 rule 7), which this crate can't depend
//! on. This stand-in applies the two rules the filesystem crate's behaviour depends on (`..` may
//! not leave the project folder; links are followed and must end inside a root) so tests can show
//! the crate refuses what the check refuses. Core has one test of the crate over the real check.

#![allow(dead_code)]

use std::fs;
use std::path::{Component, Path, PathBuf};

use betterstudio_adapter_filesystem::{PathRefusal, Resolved, RootCheck};
use betterstudio_protocol::ErrorCode;

/// A project folder and any extra roots, with links resolved.
pub struct TestRoots {
    roots: Vec<PathBuf>,
}

impl TestRoots {
    pub fn new(project: &Path) -> Self {
        Self::with_extra(project, &[])
    }

    pub fn with_extra(project: &Path, extra: &[&Path]) -> Self {
        let mut roots = vec![fs::canonicalize(project).unwrap()];
        roots.extend(extra.iter().map(|root| fs::canonicalize(root).unwrap()));
        Self { roots }
    }

    pub fn project(&self) -> &Path {
        &self.roots[0]
    }
}

fn refuse(code: ErrorCode, reason: &str) -> PathRefusal {
    PathRefusal {
        code,
        reason: reason.to_string(),
        message: format!("path refused: {reason}"),
    }
}

impl RootCheck for TestRoots {
    fn resolve(&self, input: &str) -> Result<Resolved, PathRefusal> {
        if input.is_empty() {
            return Err(refuse(ErrorCode::InvalidRequest, "empty"));
        }
        let given = Path::new(input);
        let mut path = if given.is_absolute() {
            PathBuf::new()
        } else {
            self.roots[0].clone()
        };
        let mut depth = 0usize;
        for part in given.components() {
            match part {
                Component::Prefix(_) | Component::RootDir => path.push(part.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    if depth == 0 {
                        return Err(refuse(ErrorCode::PathOutsideProject, "traversal"));
                    }
                    path.pop();
                    depth -= 1;
                }
                Component::Normal(name) => {
                    path.push(name);
                    depth += 1;
                }
            }
        }
        let mut existing = path.clone();
        let mut tail = Vec::new();
        while fs::symlink_metadata(&existing).is_err() {
            tail.push(existing.file_name().unwrap().to_owned());
            existing.pop();
        }
        let mut full = fs::canonicalize(&existing)
            .map_err(|_| refuse(ErrorCode::PathOutsideProject, "dangling_link"))?;
        for name in tail.iter().rev() {
            full.push(name);
        }
        let (root_index, root) = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, root)| full.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())
            .ok_or_else(|| refuse(ErrorCode::PathOutsideProject, "outside_roots"))?;
        let parts: Vec<String> = full
            .strip_prefix(root)
            .unwrap()
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        let relative = if parts.is_empty() {
            ".".to_string()
        } else {
            parts.join("/")
        };
        Ok(Resolved {
            path: full,
            root_index,
            relative,
        })
    }
}

/// The checked-in fixture folder `name`.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// Writes `contents` to `root/relative`, creating folders.
pub fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Makes `link` a link to the folder `target`: a symlink on Unix, a junction on Windows.
pub fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        // A junction needs no special privilege. Test-only: product code never starts a shell.
        let status = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }
}
