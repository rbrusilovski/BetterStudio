//! Types the core daemon shares with its clients and with the project folder (decision 0006).
//!
//! - [`ProjectFile`]: the project identity file, `.betterstudio/project.json` (0006 rule 6).
//! - [`AccessLevel`]: what a session may do (0006 rule 8).
//! - [`OperationDescriptor`]: how the registry describes an operation to both front doors, with
//!   its [`SideEffects`] and [`DurationClass`] (0006 rule 9, spec §13.3).
//! - [`ToolFacts`]: what a tool adds to its descriptor: what it needs, what it leaves behind and
//!   its limits (roadmap 2A, spec §19).
//! - [`OperationList`]: every descriptor, as `daemon.operations` returns them (0008 rule 11).
//! - [`StudioChoice`]: the Studio a person chose with `betterstudio connect`,
//!   `.betterstudio/studio.json` (0008 rule 8).
//! - [`SyncFile`]: the sync tool and Script Sync folders a person declared with `betterstudio
//!   sync map`, `.betterstudio/sync.json` (0009 rule 3).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{OperationName, OperationVersion, ProjectId};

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

/// What running an operation can change (decision 0006 rule 9). It sets the access the operation
/// needs and whether a person must approve it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SideEffects {
    /// `read_only`: changes nothing. Any session may run it.
    ReadOnly,
    /// `changes_daemon`: changes the daemon's own state, such as stopping it, not the project.
    /// Needs `read_write`.
    ChangesDaemon,
    /// `changes_project`: changes files or state of the project. Needs `read_write`.
    ChangesProject,
    /// `external`: reaches outside the machine, such as an asset upload. Needs `read_write` and a
    /// person's approval.
    External,
    /// `irreversible`: can't be undone, such as a publish. Needs `read_write` and a person's
    /// approval.
    Irreversible,
}

impl SideEffects {
    /// The lowest access level that may run an operation with these side effects.
    pub fn required_access(self) -> AccessLevel {
        match self {
            SideEffects::ReadOnly => AccessLevel::ReadOnly,
            _ => AccessLevel::ReadWrite,
        }
    }

    /// Whether a person must approve each run (spec §13.6).
    pub fn needs_approval(self) -> bool {
        matches!(self, SideEffects::External | SideEffects::Irreversible)
    }
}

/// How long an operation is expected to take (spec §13.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DurationClass {
    /// `instant`: well under a second.
    Instant,
    /// `seconds`: up to about a minute.
    Seconds,
    /// `minutes`: longer.
    Minutes,
}

/// One registered operation, as both front doors list it (decision 0006 rule 9, spec §13.3: "cost,
/// expected duration class, side effects, permissions and whether an interactive editor is
/// needed").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OperationDescriptor {
    /// The operation's name, such as `project.info`.
    pub name: OperationName,
    /// The version of its input and output. A tool's goes up whenever the same input could give
    /// another answer, also when neither shape changed: a changed measurement, or a fixed mistake.
    pub version: OperationVersion,
    /// What it does, in one line.
    pub description: String,
    /// What running it can change.
    pub side_effects: SideEffects,
    /// The lowest session access level that may run it (from `side_effects`).
    pub required_access: AccessLevel,
    /// Whether a person must approve each run (from `side_effects`).
    pub needs_approval: bool,
    /// How long it is expected to take.
    pub duration: DurationClass,
    /// What it costs to run, for people: time, money, quota or load.
    pub cost: String,
    /// Whether it needs an interactive editor (Studio) to be open.
    pub needs_editor: bool,
    /// The longest the operation can take for any input, in seconds, measured by the daemon
    /// from when its handler starts (decision 0010 rule 16): the daemon answers by then. Every
    /// operation that isn't `read_only` has one; a front door waits this plus 10 s for its
    /// result, and the usual 30 s for an operation without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_seconds: Option<u32>,
    /// The JSON Schema of its `input`, generated from its input type.
    pub input_schema: Value,
    /// The JSON Schema of its `output`, generated from its output type.
    pub output_schema: Value,
    /// Given when the operation runs as a tool does: it can be cancelled, and keeps to these
    /// limits. That is every tool, and the two operations that run one for a skill
    /// ([`OperationDescriptor::is_a_tool`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolFacts>,
}

/// Runs a read-only tool for a skill.
pub const SKILLS_RUN: &str = "skills.run";
/// Runs a tool that changes something for a skill.
pub const SKILLS_RUN_CHANGE: &str = "skills.run_change";

impl OperationDescriptor {
    /// Whether this is a tool: one that `betterstudio tool` runs and that a skill can declare.
    /// [`SKILLS_RUN`] and [`SKILLS_RUN_CHANGE`] aren't, though they run as one does.
    pub fn is_a_tool(&self) -> bool {
        self.tool.is_some() && ![SKILLS_RUN, SKILLS_RUN_CHANGE].contains(&self.name.as_str())
    }
}

/// The most bytes a tool's result envelope may take as JSON. A bigger answer is saved in the
/// project, and the result says where.
pub const TOOL_ANSWER_BYTES: u64 = 32 * 1024;

/// What a tool says about itself beyond what every operation says (spec §13.3, §19): enough to
/// decide, before running it, whether it can run here and whether it may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ToolFacts {
    /// What has to be there for it to run, such as `studio`. Empty when it needs nothing beyond
    /// BetterStudio.
    pub needs: Vec<ToolFact>,
    /// What a run can leave behind besides its answer, such as `saved_answers`. Whatever isn't
    /// listed here stays as it was.
    pub changes: Vec<ToolFact>,
    /// How far a run may go.
    pub limits: ToolLimits,
}

/// One thing a tool needs or changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ToolFact {
    /// Its name in snake_case, for programs to compare. New names can be added. A reader accepts a
    /// description that has a name it doesn't know, but not the thing itself: an unknown need
    /// counts as not available, and an unknown change as not allowed. It never counts as nothing.
    pub name: String,
    /// What it means for this tool, for people.
    pub description: String,
}

/// How far a tool's run may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ToolLimits {
    /// The longest a run may work, in seconds. One that isn't finished by then fails with
    /// `timeout`, answered within 5 more seconds, and the programs it started are stopped.
    pub time_seconds: u32,
    /// The largest file it reads, in bytes. Left out when it reads none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_bytes: Option<u64>,
    /// The largest result envelope it gives, in bytes of JSON. A bigger answer is saved to a file
    /// in the project instead.
    pub answer_bytes: u64,
}

/// What `daemon.operations` returns (decision 0008 rule 11): every registered operation's
/// descriptor, with its input and output schemas, sorted by name, then version. Both front doors
/// build their lists of operations from it (decision 0006 rule 9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OperationList {
    /// Every registered operation, sorted by name, then version.
    pub operations: Vec<OperationDescriptor>,
}

/// The only `format_version` of [`StudioChoice`] this crate reads and writes.
pub const STUDIO_CHOICE_FORMAT_VERSION: u32 = 1;

/// The file inside the project's `.betterstudio/` folder that holds the [`StudioChoice`].
pub const STUDIO_CHOICE_FILE: &str = "studio.json";

/// The Studio a person chose with `betterstudio connect`, remembered in
/// `.betterstudio/studio.json` (decision 0008 rule 8). Both front doors fill `studio_id` from it
/// into a request whose operation's input requires one and leaves it out; nothing else reads it.
/// The names are what the probe showed when the person chose, for people only. Unknown fields
/// are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StudioChoice {
    /// The file's format; `1` today. Any other value is refused.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub format_version: u32,
    /// The chosen Studio's id, as `studio.probe` listed it. Studio gives a new one when its
    /// place closes or it restarts, so the choice can go stale.
    #[schemars(length(min = 1))]
    pub studio_id: String,
    /// The Studio's name as the probe listed it, when it gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_name: Option<String>,
    /// The open place's name as the probe read it, when it read one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_name: Option<String>,
}

/// The only `format_version` of [`SyncFile`] this crate reads and writes.
pub const SYNC_MAPPING_FORMAT_VERSION: u32 = 1;

/// The file inside the project's `.betterstudio/` folder that holds the [`SyncFile`].
pub const SYNC_MAPPING_FILE: &str = "sync.json";

/// `.betterstudio/sync.json`: which sync tool a project uses and, for Script Sync, which folders
/// map to which Studio instances (decision 0009 rule 3). Written by `betterstudio sync map`
/// with the person's permission; unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub enum SyncFile {
    /// Roblox Studio's built-in Script Sync, which keeps its own mapping inside the place, where
    /// BetterStudio can't read it, so the person declares it here.
    ScriptSync {
        /// Always `1`.
        format_version: u32,
        /// The synced folders. `dir`s may not overlap, and two entries may not name the same
        /// `studio_path`.
        folders: Vec<SyncFolder>,
    },
    /// Rojo, with its project file.
    Rojo {
        /// Always `1`.
        format_version: u32,
        /// The Rojo project file, relative to the project folder. Default `default.project.json`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_file: Option<String>,
    },
}

impl SyncFile {
    /// The file's `format_version`.
    pub fn format_version(&self) -> u32 {
        match self {
            SyncFile::ScriptSync { format_version, .. } | SyncFile::Rojo { format_version, .. } => {
                *format_version
            }
        }
    }
}

/// One folder Script Sync keeps in step with a Studio instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncFolder {
    /// The folder, relative to the project folder, with `/` separators.
    pub dir: String,
    /// The Studio instance whose children are the folder's contents, as a dot path such as
    /// `ServerScriptService.Server`.
    pub studio_path: String,
}
