//! Reads and checks a skill package, a project's lock file and its own changes to a skill (roadmap 2B). The format is
//! [decision 0019](../../../docs/decisions/0019-skill-package-and-lock.md) and its
//! [format page](../../../docs/survey/2B-skill-format/README.md); this crate only follows them.
//!
//! - [`Package::read_folder`] and [`Package::read_copy`] read a package. What they return has the
//!   right form, holds exactly the files it lists, and is the very bytes that were checked.
//! - [`Package::check`] adds what only a version that is new to a project must pass: the token
//!   limits, the entry page's headings, and the operations its pages name. A version the lock file
//!   already names is never refused for these.
//! - [`LockFile::parse`] reads a lock file, all or nothing.
//! - [`Overrides::read`] reads a project's own changes to a skill, and [`Overrides::check`] compares
//!   them with one version of it.
//!
//! **Nothing here follows, runs or trusts a package.** A [`Refused`] names the file, the line and
//! the field, but never repeats a value: until a person approves a package, none of its text may
//! reach an agent (0019 rule 6), and an error is a way to reach one. There is one exception, which
//! the format page describes: a refusal may name a file whose path has the form a package allows,
//! marked as the package's own name. Any other file is given by its number. A project's own changes
//! are no package's: what is said about them names the parts they are for.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

mod check;
mod finding;
mod folder;
mod forms;
mod licenses;
mod lock;
mod manifest;
mod overrides;
mod package;
mod text;
pub mod tokens;
mod tree;
mod unicode;

pub use check::{
    ENTRY_TOKENS, HEADINGS, OTHER_TOKENS, OUTLINE_TOKENS, SUMMARY_TOKENS, USE_WHEN_TOKENS,
    WORKFLOW_TOKENS, why_no_skill_runs,
};
pub use finding::{
    FIND_BY_NUMBER_POWERSHELL, FIND_BY_NUMBER_SH, Finding, Reason, Refused, without_how_to_find,
};
pub use folder::{MOST_FILE_BYTES, MOST_FILES, changed_files, read_at_most};
pub use forms::{SkillId, SkillVersion};
pub use licenses::Source;
pub use lock::{LOCK_FILE, LockFile, Locked, MOST_LOCK_BYTES, Origin, Pin};
pub use manifest::{Manifest, NeededSkill, Part, PartKind, SkillTool, Stage};
pub use overrides::{NOTES_TOKENS, OVERRIDES_FOLDER, Overrides};
pub use package::Package;

/// The only `format_version` this crate reads, in every file of the format.
pub const FORMAT_VERSION: i64 = 1;
/// The file that lists everything in a package.
pub const MANIFEST_FILE: &str = "skill.toml";
/// The file with each outside source's license.
pub const LICENSES_FILE: &str = "licenses.json";
/// The page an agent reads first.
pub const ENTRY_FILE: &str = "SKILL.md";
