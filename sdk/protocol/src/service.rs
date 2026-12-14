//! Types the core daemon shares with its clients and with the project folder (decision 0006).
//!
//! - [`ProjectFile`]: the project identity file, `.betterstudio/project.json` (0006 rule 6).
//! - [`AccessLevel`]: what a session may do (0006 rule 8).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::ProjectId;

/// The only `format_version` of [`ProjectFile`] this crate reads and writes.
pub const PROJECT_FILE_FORMAT_VERSION: u32 = 1;

/// What a session may do (decision 0006 rule 8). `read_only` is lower than `read_write`, so the
/// granted level is the lower (`min`) of what a client asks for and the project's `max_access`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AccessLevel {
    /// `read_only`: may run read-only operations only.
    ReadOnly,
    /// `read_write`: may also run operations that change the project or the daemon.
    ReadWrite,
}

/// The project identity file, `.betterstudio/project.json` in the project folder (decision 0006
/// rule 6). Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    /// The file's format; `1` today. Any other value is refused.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub format_version: u32,
    /// The project's stable ID. It is stored here, never used as a file or folder name.
    pub id: ProjectId,
    /// Extra roots operations may also touch: folders, relative to the project folder or
    /// absolute. The project folder itself is always the first root and isn't listed.
    #[serde(default)]
    pub roots: Vec<String>,
    /// The highest access level an agent may get on this project.
    pub max_access: AccessLevel,
}
