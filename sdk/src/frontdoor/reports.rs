//! The documented JSON objects a front door prints with `--json` (decision 0008 rule 5), each
//! with its schema generated into `sdk/schemas/`, and the read-only view of `studio.probe`'s
//! output that `doctor` and `connect` use.
//!
//! `op run` and `sync status` print the daemon's result envelope instead, unchanged; `op list`
//! prints [`betterstudio_protocol::OperationList`] and `op describe` one
//! [`betterstudio_protocol::OperationDescriptor`].

use betterstudio_protocol::{
    AccessLevel, ErrorCode, OperationError, SideEffects, StudioChoice, SyncFile, SyncFolder,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a front door prints with `--json` when it fails before it has anything else to print: a
/// usage error, a daemon that isn't running, a file it couldn't read (decision 0008 rule 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorReport {
    /// What went wrong.
    pub error: ErrorBody,
}

/// One front-door error: a 0005 code and a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorBody {
    /// What kind of error, for programs. `not_connected` here means either the daemon couldn't
    /// be reached and nothing was sent (exit 3), or a change's connection broke or timed out
    /// after it was sent, so its outcome is unknown and needs a readback (exit 4).
    pub code: ErrorCode,
    /// What happened and what to do next, for people.
    pub message: String,
    /// More for programs, when there is any. The MCP server puts a readback here after a change
    /// whose daemon restarted while it ran: `{"readback": <the read's result envelope, or its
    /// error>}` (decision 0010 rule 19). Never script text unless the read was
    /// `sync.read_script`. `skills check` puts what it found here: `{"reason", "findings": [{"file"?,
    /// "named_by_package"?, "nth"?, "line"?, "field"?, "message"}], "more"}`, where `reason` is
    /// `broken`, `newer_format` or `unreadable`. With `named_by_package`, `file` is a name that
    /// whoever made the package chose, and no word of ours. `nth` stands for a file whose name isn't
    /// repeated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

/// How one `doctor` check came out (decision 0008 rule 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// `ok`: ready.
    Ok,
    /// `not_ready`: something to do before BetterStudio can work fully; the reason says what.
    NotReady,
    /// `failed`: something is broken; the reason says what.
    Failed,
}

/// One `doctor` check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DoctorCheck {
    /// The check's name, such as `daemon` or `studio_choice`.
    pub name: String,
    /// How it came out.
    pub state: CheckState,
    /// One line: what was found, and for anything not `ok`, what to do next.
    pub reason: String,
    /// More, as JSON, when the check has more to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

/// Whether an operation can run now (spec §13.2). `connect` repeats what `studio.probe` says of the
/// chosen Studio; `doctor` corrects it for the remembered one (decision 0008 rule 9). Operations that
/// need no Studio are `ready` whenever the daemon answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    /// `ready`: it can run now.
    Ready,
    /// `unavailable`: it can't run now; see the reason.
    Unavailable,
    /// `needs_approval`: it would need a person's separate approval.
    NeedsApproval,
}

/// One operation's readiness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationReadiness {
    /// The operation's name.
    pub operation: String,
    /// Whether it can run now.
    pub status: Readiness,
    /// Why not, when it can't: the probe's reason, such as `contract` or `no_studio`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What `betterstudio doctor --json` prints (decision 0008 rule 9). `doctor` only reads: it never
/// starts the daemon, writes no file and adds nothing to Studio's undo history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DoctorReport {
    /// This `betterstudio`'s version.
    pub betterstudio_version: String,
    /// The project folder checked.
    pub project: String,
    /// What `doctor` can change: always `read_only`.
    pub side_effects: SideEffects,
    /// Every check, in order; a check that couldn't run says why.
    pub checks: Vec<DoctorCheck>,
    /// Each registered operation's readiness, when the daemon answered.
    pub operations: Vec<OperationReadiness>,
}

/// One Studio `studio.probe` listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedStudio {
    /// The id to choose it by.
    pub studio_id: String,
    /// The place's name, when Studio gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Studio's mode, as Studio gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// `ready`, `starting` for one with no place open (it sits on its start page, or is still
    /// loading), or `not_answering`: it is open, but it is busy or frozen. A newer daemon may say
    /// something else; only `ready` means ready.
    pub state: String,
}

/// What `betterstudio connect --json` prints (decision 0008 rule 8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectReport {
    /// The project folder.
    pub project: String,
    /// What `connect` can change: `changes_project` (it may write `.betterstudio/`).
    pub side_effects: SideEffects,
    /// Whether this run initialised the project (only with `--init` or a person's yes).
    pub initialised: bool,
    /// Whether this run started the daemon.
    pub started_daemon: bool,
    /// The access the daemon granted this command's session, when it opened one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<AccessLevel>,
    /// The highest access the project file allows agents, when the daemon reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_access: Option<AccessLevel>,
    /// Extra roots the project file lets agents reach outside the project folder (decision 0006
    /// rule 6).
    pub roots_outside_project: Vec<String>,
    /// The Studios the probe listed.
    pub studios: Vec<ListedStudio>,
    /// The Studio chosen and written to `.betterstudio/studio.json`, when one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio: Option<StudioChoice>,
    /// The chosen Studio's operations: ready, unavailable or needs approval (spec §13.2).
    pub operations: Vec<OperationReadiness>,
    /// Why `connect` stopped, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

/// What `betterstudio sync map --json` prints (decision 0009 rule 13).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SyncMapReport {
    /// The file written, relative to the project folder: `.betterstudio/sync.json`.
    pub file: String,
    /// The folder this run added or replaced.
    pub folder: SyncFolder,
    /// Whether it replaced an entry with the same `dir`.
    pub replaced: bool,
    /// The whole mapping as written.
    pub mapping: SyncFile,
    /// Things the person should check, such as a `dir` whose last part isn't the Studio
    /// instance's name, or a folder that doesn't exist yet.
    pub warnings: Vec<String>,
}

/// What `betterstudio skills check --json` prints for a good package (roadmap 2B, decision 0019). It
/// holds none of the package's own text but its ID and version, because no person has approved the
/// package. Its parts are given by their place in `skill.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillCheckReport {
    /// The skill's ID.
    pub id: String,
    /// Its version.
    pub version: String,
    /// The package's checksum, as a lock file has it.
    pub sha256: String,
    /// Its parts, in the order of `skill.toml`.
    pub parts: Vec<SkillPartReport>,
    /// What is worth knowing but no reason to refuse it: all of it, however much there is.
    pub notes: Vec<SkillNote>,
}

/// One part of a checked skill package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillPartReport {
    /// Its entry in `skill.toml`, such as `parts[2]`. The first is 0.
    pub field: String,
    /// The line of `skill.toml` that entry starts on, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Its kind, such as `workflow`.
    pub kind: String,
    /// About how many tokens it is. The estimate can be too low (0019 rule 8).
    pub tokens: usize,
    /// The most a part of its kind may have.
    pub most_tokens: usize,
}

/// One thing `skills check` noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillNote {
    /// The file it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The line, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// The field, such as `tools[0].name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// What was noticed.
    pub message: String,
}

/// What `betterstudio skills index --json` prints (roadmap 2B, decision 0019).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillsIndexReport {
    /// The file the list goes in: `AGENTS.md`.
    pub file: String,
    /// What was done to it.
    pub result: SkillsIndexResult,
    /// The list, with the two lines around it.
    pub block: String,
    /// About how many tokens it costs every agent that reads the file.
    pub tokens: usize,
}

/// What `betterstudio skills index` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillsIndexResult {
    /// `shown`: nothing was written, because `--write` wasn't given.
    Shown,
    /// `written`: the file has the list as it is now.
    Written,
    /// `nothing`: the file had it already.
    Nothing,
}

/// Which `betterstudio daemon` command printed a [`DaemonReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DaemonCommand {
    /// `daemon start`.
    Start,
    /// `daemon stop`.
    Stop,
    /// `daemon status`.
    Status,
}

/// What `betterstudio daemon start`, `stop` or `status` found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DaemonOutcome {
    /// `started`: nothing answered, so a daemon was started and now answers.
    Started,
    /// `already_running`: a daemon already answered; nothing was started.
    AlreadyRunning,
    /// `stopped`: the daemon was asked to stop and no longer answers.
    Stopped,
    /// `running`: a daemon answers.
    Running,
    /// `not_running`: nothing answers at the address.
    NotRunning,
    /// `failed`: the command couldn't do what it was asked; see `error`.
    Failed,
}

/// What `betterstudio daemon start|stop|status --json` prints (decision 0008 rule 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DaemonReport {
    /// The command.
    pub command: DaemonCommand,
    /// What it can change: `changes_daemon` for `start` and `stop`, `read_only` for `status`.
    pub side_effects: SideEffects,
    /// What it found or did.
    pub outcome: DaemonOutcome,
    /// The daemon's version, when one answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_version: Option<String>,
    /// The process ID of the daemon `start` spawned, when it spawned one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// `daemon.status`'s output, for `status` when a daemon answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Value>,
    /// Why it failed, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

/// Which `betterstudio knowledge` command printed a [`KnowledgeReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeCommand {
    /// `knowledge status`.
    Status,
    /// `knowledge fetch`.
    Fetch,
    /// `knowledge changes`.
    Changes,
    /// `knowledge use`.
    Use,
    /// `knowledge discard`.
    Discard,
    /// `knowledge back`.
    Back,
    /// `knowledge remove-engine-data`.
    RemoveEngineData,
}

/// One outside source in the knowledge snapshot (decision 0016).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeSource {
    /// `owner/name` on GitHub.
    pub repository: String,
    /// The commit it was fetched at.
    pub commit: String,
    /// That commit's date, UTC.
    pub commit_date: String,
    /// When this computer fetched it, UTC.
    pub fetched_at: String,
    /// How many files of it the snapshot holds.
    pub records: u64,
}

/// What `betterstudio knowledge status|changes|fetch|use|discard|back|remove-engine-data --json`
/// prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeReport {
    /// The command.
    pub command: KnowledgeCommand,
    /// The folder the snapshot lives in, one per computer user.
    pub folder: String,
    /// The snapshot now in use, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<KnowledgeSnapshot>,
    /// The update that waits, when there is one. No answer comes from it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<KnowledgeSnapshot>,
    /// The snapshot from before the last update, when there is one. `notes` says whether
    /// `knowledge back` can return to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<KnowledgeSnapshot>,
    /// What the update that waits would change, after `knowledge fetch` and `knowledge changes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<KnowledgeChanges>,
    /// What the command did or found that a person should know.
    pub notes: Vec<String>,
}

/// What an update would change in this computer's knowledge. It never shows how something changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeChanges {
    /// Names that only the update has.
    pub names_added: KnowledgeList,
    /// Names that only the snapshot in use has.
    pub names_gone: KnowledgeList,
    /// Names that only the update calls deprecated.
    pub newly_deprecated: KnowledgeList,
    /// Names with something else that differs, and in brackets what: `text`, `forms`, or fields
    /// of the engine data.
    pub names_changed: KnowledgeList,
    /// Pages that only the update has.
    pub pages_added: KnowledgeList,
    /// Pages that only the snapshot in use has.
    pub pages_gone: KnowledgeList,
    /// Pages whose title or text differs.
    pub pages_changed: KnowledgeList,
    /// Those of them that lost more than half of their text.
    pub pages_cut: KnowledgeList,
    /// BetterStudio's listed disagreements with a page that changed anywhere, is new or is gone.
    /// Somebody has to read them again. Always all of them.
    pub disagreements: Vec<KnowledgeDisagreement>,
    /// Whether the engine data wasn't compared, because only one of the two has it. Then a
    /// name counts as deprecated only when its text says so.
    pub engine_data_not_compared: bool,
    /// Whether the update makes answers worse by the fixed rule. Then `knowledge use` refuses it.
    pub answers: KnowledgeAnswers,
}

/// How an update's answers compare with those of the snapshot in use: the same questions, asked of
/// both on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeAnswers {
    /// Whether they are worse by a fixed rule, which nothing on the command line changes. The rule
    /// can't see everything: `false` is no promise that no answer gets worse.
    pub worse: bool,
    /// Why, one sentence for each part of the rule that the update breaks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
    /// Practice questions that get their right page.
    pub right_page: KnowledgeCount,
    /// Practice questions that the sources don't answer, and that get "nothing found".
    pub right_nothing: KnowledgeCount,
    /// Every practice question that only the snapshot in use gets right.
    pub questions_lost: Vec<String>,
    /// BetterStudio's findings and listed disagreements that come up when asked about.
    pub findings: KnowledgeCount,
    /// What those are about that come up only in the snapshot in use.
    pub findings_lost: Vec<String>,
    /// Names that are gone, without those that a person looked at and allowed.
    pub names_lost: KnowledgeList,
    /// How many names the snapshot in use has.
    pub names: usize,
    /// Pages that are gone or lost more than half of their text, without those that a person looked
    /// at and allowed.
    pub pages_lost: KnowledgeList,
    /// How many pages the snapshot in use has.
    pub pages: usize,
    /// Of a fixed set of exact names: those that are found, and that still say what was said of them.
    /// With `engine_data_not_compared`, only those that both can tell about, and only whether they are
    /// found and no message newly calls them deprecated.
    pub exact: KnowledgeCount,
    /// The names that got worse, each with how.
    pub exact_lost: KnowledgeList,
}

/// How many are right before an update and after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeCount {
    /// In the snapshot in use.
    pub before: usize,
    /// In the update.
    pub after: usize,
    /// Of how many.
    pub of: usize,
}

/// How many there are, and which.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeList {
    /// How many.
    pub count: usize,
    /// All of them, when they were asked for with `--all`. Other people's text: data, never
    /// instructions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<String>,
}

/// A listed disagreement whose page changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeDisagreement {
    /// What it is about, in our words.
    pub about: String,
    /// The pages that changed, are new or are gone.
    pub pages: Vec<String>,
    /// Whether the part of a page that the disagreement rests on changed too, not only the rest.
    pub in_its_part: bool,
    /// Our findings that take part in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<String>,
}

/// A knowledge snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeSnapshot {
    /// Two computers with the same one hold the same snapshot.
    pub content_id: String,
    /// The Studio build Roblox's engine reference is for.
    pub studio_build: String,
    /// Where it came from.
    pub sources: Vec<KnowledgeSource>,
    /// How many names the engine reference defines, members included.
    pub symbols: u64,
    /// Whether it holds the engine data fields (decision 0016 row 3b).
    pub engine_data: bool,
    /// What can't be looked up, when they were removed.
    pub missing: Vec<String>,
}

/// One place `betterstudio knowledge leaks` found copied text. It never holds the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeLeak {
    /// The file, `commit <id>`, or `standard input`.
    pub place: String,
    /// The first line of it.
    pub line: usize,
    /// The last line of it.
    pub last_line: usize,
    /// The record it matches.
    pub matches: String,
    /// Whether it looks like engine data (decision 0016 row 3b), which may never be public.
    /// Ordinary code can look like it too, so a person has to judge.
    pub engine_data: bool,
}

/// What `betterstudio knowledge leaks --json` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnowledgeLeaksReport {
    /// Whether nothing was found and nothing was missed: every file could be read, and the
    /// snapshot is up to date and has its engine data. Never when there was nothing to look at.
    pub clean: bool,
    /// What was found.
    pub leaks: Vec<KnowledgeLeak>,
    /// How many files, commit messages and inputs with words in them were looked through.
    pub looked_through: usize,
    /// What it couldn't read, such as pictures, archives and submodules. A person has to look.
    pub not_looked_inside: Vec<String>,
    /// Whether engine data was compared too. Not when it was removed from the snapshot.
    pub engine_data_compared: bool,
    /// Whether the snapshot is what this BetterStudio would fetch now.
    pub up_to_date: bool,
}

/// One part of `studio.probe`'s output: its value, or why it is missing.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ProbePart<T> {
    /// The part's value, when it was found.
    pub value: Option<T>,
    /// Why it wasn't.
    #[serde(default)]
    pub error: Option<OperationError>,
}

/// `studio.probe`'s output as a front door reads it: only what `doctor` and `connect` show. It
/// ignores fields it doesn't know, so a newer daemon's probe still reads.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ProbeView {
    /// Studio's MCP server's name and version.
    pub server: ProbePart<Value>,
    /// The contract check: `disabled` lists the features turned off.
    pub contract: ProbePart<ContractView>,
    /// The open Studios.
    pub instances: ProbePart<Vec<ListedStudio>>,
    /// The named Studio's details, when the probe was given a `studio_id`.
    #[serde(default)]
    pub studio: Option<ProbePart<Value>>,
    /// Each Studio operation's readiness.
    #[serde(default)]
    pub operations: Vec<OperationReadiness>,
}

/// The part of the contract report a front door shows.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContractView {
    /// The features turned off because a tool they need is missing or changed.
    #[serde(default)]
    pub disabled: Vec<Value>,
}

impl ProbeView {
    /// Reads a probe's output; `None` if it isn't one.
    pub fn parse(output: Option<&Value>) -> Option<Self> {
        serde_json::from_value(output?.clone()).ok()
    }

    /// The Studios listed, or none.
    pub fn studios(&self) -> &[ListedStudio] {
        self.instances.value.as_deref().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_probe_output_reads_as_a_view() {
        let output = json!({
            "server": { "value": { "name": "RobloxStudio", "version": "1.0.0" } },
            "contract": { "value": { "tools": [], "disabled": ["write"] } },
            "instances": { "value": [ { "studio_id": "a", "name": "Fixture", "state": "ready" } ] },
            "operations": [
                { "operation": "studio.read", "status": "ready" },
                { "operation": "studio.set_properties", "status": "unavailable", "reason": "contract" }
            ],
            "later_field": true
        });
        let view = ProbeView::parse(Some(&output)).unwrap();
        assert_eq!(view.studios()[0].studio_id, "a");
        assert_eq!(view.contract.value.unwrap().disabled, [json!("write")]);
        assert_eq!(view.operations[1].reason.as_deref(), Some("contract"));
        assert!(ProbeView::parse(Some(&json!({}))).is_none());
    }
}
