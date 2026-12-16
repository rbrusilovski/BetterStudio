//! How this crate asks for a path to be checked against the project's roots (decision 0006 rule
//! 7, decision 0009 rules 2 and 5).
//!
//! The checks themselves live once, in core's `paths.rs`. This crate never repeats them: it
//! defines [`RootCheck`], core implements it over its `ProjectRoots`, and every path this crate
//! reads, lists or writes goes through it first.

use std::path::PathBuf;

use betterstudio_protocol::{ErrorCode, OperationError};
use serde_json::json;

/// Resolves a path and checks it is inside the project's roots, or refuses it.
pub trait RootCheck {
    /// Resolves `input` (relative to the project folder, or absolute) the way core's path check
    /// does: `..` by name, links followed, the real target inside a root.
    fn resolve(&self, input: &str) -> Result<Resolved, PathRefusal>;
}

/// A path that passed the root check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The absolute path to use, with the links in its existing part resolved.
    pub path: PathBuf,
    /// Which root it is in: 0 for the project folder, then the extra roots.
    pub root_index: usize,
    /// The path relative to its root with `/` separators, `.` for the root itself.
    pub relative: String,
}

impl Resolved {
    /// Whether the path is inside the project folder (root 0), not an extra root.
    pub fn in_project_folder(&self) -> bool {
        self.root_index == 0
    }
}

/// Why the root check refused a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathRefusal {
    /// `path_outside_project`, or `invalid_request` for a malformed path.
    pub code: ErrorCode,
    /// Which rule the path broke, as a short snake_case name such as `traversal`.
    pub reason: String,
    /// What went wrong, for people. Never holds a full path.
    pub message: String,
}

impl PathRefusal {
    /// The 0005 error, with the input as sent and the rule in `details`.
    pub fn to_operation_error(&self, input: &str) -> OperationError {
        OperationError {
            code: self.code,
            message: self.message.clone(),
            resource: None,
            details: Some(json!({ "input": input, "reason": self.reason })),
            retriable: false,
        }
    }
}

/// Joins a relative path (`.` for the root) and a name with `/`.
pub(crate) fn join(relative: &str, name: &str) -> String {
    if relative == "." || relative.is_empty() {
        name.to_string()
    } else {
        format!("{relative}/{name}")
    }
}

/// Whether names compare without regard to case on this OS's default file systems.
pub(crate) const CASE_INSENSITIVE: bool = cfg!(any(windows, target_os = "macos"));

/// A relative path as compared on this OS: lowercased where the file system ignores case.
pub(crate) fn path_key(relative: &str) -> String {
    if CASE_INSENSITIVE {
        relative.to_lowercase()
    } else {
        relative.to_string()
    }
}

/// Whether `path` is `dir` or inside it, comparing whole `/`-separated parts as this OS does.
/// Returns the rest of `path` after `dir` (empty when they're equal).
pub(crate) fn strip_dir(path: &str, dir: &str) -> Option<String> {
    if dir == "." {
        return Some(path.to_string());
    }
    let mut parts = path.split('/');
    for want in dir.split('/') {
        let got = parts.next()?;
        if path_key(got) != path_key(want) {
            return None;
        }
    }
    Some(parts.collect::<Vec<_>>().join("/"))
}
