//! The skill operations (roadmap 2B, decision 0019): `skills.list` and `skills.inspect`, which only
//! read, and `skills.install`, `skills.update`, `skills.rollback` and `skills.remove`, which change
//! the project's lock file.
//!
//! They are for agents too, so `skills.install` and `skills.update` take only skills that come with
//! BetterStudio. A person installs or updates any other in a terminal, after seeing what it may do
//! (`betterstudio skills install --folder`), which is no operation.
//!
//! What a package says is given only once the package is trusted, and then as data. Its pages are
//! given by `skill_uses`.

use std::collections::BTreeMap;
use std::path::Path;

use betterstudio_adapter_filesystem::file_revision;
use betterstudio_adapter_studio::connection::launch::plan_from_env;
use betterstudio_adapter_studio::connection::{LaunchCommand, LaunchPlan};
use betterstudio_protocol::{
    Acknowledgement, Change, ChangeKind, ChangeState, DurationClass, ErrorCode, EvidenceCheck,
    EvidenceKind, EvidenceResult, OperationError, ResourceId, ResourceKind, ResourceRef, Revision,
    SideEffects, Tested, Warning,
};
use betterstudio_skill_package::{
    LOCK_FILE, OVERRIDES_FOLDER, Overrides, Package, SkillId, SkillVersion, Stage,
};
use betterstudio_skill_store::{
    AGENTS_FILE, Approvals, Computer, Done, INDEX_UNCONFIRMED, Indexed, Shelf, State, Store,
    ToolChoice, UNCONFIRMED, What,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::evidence::EvidenceDraft;
use crate::ops::NoInput;
use crate::permissions::FILE_KIND;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::tools::STUDIO;
use crate::tools::blender::{self, BLENDER};

pub(super) fn register(registry: &mut Registry) {
    registry.add(SkillsList);
    registry.add(SkillsInspect);
    registry.add(SkillsInstall);
    registry.add(SkillsUpdate);
    registry.add(SkillsRollback);
    registry.add(SkillsRemove);
}

/// What this computer and this BetterStudio offer a skill.
pub fn computer(registry: &Registry) -> Computer {
    Computer {
        operations: registry.list(),
        fits_since: registry.fits_since().clone(),
        needs: needs(),
    }
}

/// Every need of BetterStudio's tools, with what to do when it isn't here. Quick, because every
/// look at a project's skills asks: it starts no program.
fn needs() -> BTreeMap<String, Option<String>> {
    let studio = match plan_from_env() {
        LaunchPlan::Command(command) if on_this_computer(&command) => None,
        LaunchPlan::Unsupported => {
            Some("Roblox Studio runs only on Windows and macOS: use one of those".into())
        }
        LaunchPlan::Command(_) | LaunchPlan::Misconfigured(_) => Some(
            "install Roblox Studio on this computer, or update it, then run `betterstudio doctor`"
                .into(),
        ),
    };
    BTreeMap::from([
        (STUDIO.into(), studio),
        (BLENDER.0.into(), blender::missing()),
        #[cfg(feature = "test-support")]
        (crate::tools::test_tool::NEED.0.into(), None),
    ])
}

/// Whether the file that starts Studio's server is there. On Windows it is a script that `cmd.exe`
/// runs, so its last argument.
fn on_this_computer(command: &LaunchCommand) -> bool {
    match command.args.last() {
        Some(script) => Path::new(script).exists(),
        None => command.program.exists(),
    }
}

/// Says that it is about the lock file, which nobody named in the request.
pub fn lock_file_refused(err: OperationError) -> OperationError {
    // Such as a link out of the project. A session's scope is another matter.
    let why = match err.code {
        ErrorCode::PathOutsideProject => ". It must be a real file in the project's own folder",
        _ => "",
    };
    OperationError {
        message: format!("{LOCK_FILE} can't be used: {}{why}", err.message),
        ..err
    }
}

/// Runs `work` with the project's skills, once the session may use the lock file.
pub(super) fn with_store<T>(
    ctx: &Context<'_>,
    work: impl FnOnce(&Store<'_>) -> Result<T, OperationError>,
) -> Result<T, OperationError> {
    let project = ctx.project_session()?.project();
    ctx.resolve_path(LOCK_FILE).map_err(lock_file_refused)?;
    let computer = computer(ctx.registry());
    let approvals = Approvals::in_home();
    work(&Store::new(
        project.folder(),
        Shelf::released(),
        approvals,
        &computer,
    ))
}

fn invalid(message: &str) -> OperationError {
    OperationError {
        code: ErrorCode::InvalidRequest,
        message: message.into(),
        resource: None,
        details: None,
        retriable: false,
    }
}

pub(super) fn skill_id(text: &str) -> Result<SkillId, OperationError> {
    SkillId::parse(text).ok_or_else(|| {
        invalid(
            "`id` is a skill's ID: 2 to 40 of `a-z 0-9 -`, starting with a letter. A skill in a \
             folder is installed by a person, in a terminal: `betterstudio skills install --folder \
             <folder>`",
        )
    })
}

fn skill_version(text: Option<&str>) -> Result<Option<SkillVersion>, OperationError> {
    let parse = |text| {
        SkillVersion::parse(text)
            .ok_or_else(|| invalid("`version` is three whole numbers, such as 1.4.0"))
    };
    text.map(parse).transpose()
}

/// How a skill is, for this project on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillState {
    /// `ready`: it can be used.
    Ready,
    /// `stopped`: it lacks something, or doesn't fit with another skill. `problems` says what.
    Stopped,
    /// `not_here`: its files aren't on this computer.
    NotHere,
    /// `needs_approval`: it is from a folder, and no person approved it on this computer.
    NeedsApproval,
    /// `changed`: its files aren't what was installed.
    Changed,
    /// `unreadable`: the computer couldn't read it.
    Unreadable,
    /// `available`: it comes with BetterStudio, and isn't in this project.
    Available,
}

impl From<State> for SkillState {
    fn from(state: State) -> Self {
        match state {
            State::Ready => Self::Ready,
            State::Stopped => Self::Stopped,
            State::NotHere => Self::NotHere,
            State::NeedsApproval => Self::NeedsApproval,
            State::Changed => Self::Changed,
            State::Unreadable => Self::Unreadable,
        }
    }
}

/// Why a skill can't be used.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillProblem {
    /// The code its use would fail with.
    pub code: ErrorCode,
    /// The reason, for programs.
    pub reason: String,
    /// What is wrong and what to do.
    pub message: String,
}

impl From<OperationError> for SkillProblem {
    fn from(err: OperationError) -> Self {
        let reason = err.details.as_ref().and_then(|d| d["reason"].as_str());
        Self {
            code: err.code,
            reason: reason.unwrap_or_default().into(),
            message: err.message,
        }
    }
}

/// How far a skill has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    /// `candidate`: not through its checks yet.
    Candidate,
    /// `preview`: through them, with incomplete coverage.
    Preview,
    /// `stable`: released.
    Stable,
}

impl From<Stage> for SkillStatus {
    fn from(stage: Stage) -> Self {
        match stage {
            Stage::Candidate => Self::Candidate,
            Stage::Preview => Self::Preview,
            Stage::Stable => Self::Stable,
        }
    }
}

/// `skills.list`: the project's skills and those that could be installed.
#[derive(Debug, Clone, Copy)]
pub struct SkillsList;

/// What `skills.list` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillsListOutput {
    /// The project's skills, by ID.
    pub skills: Vec<ListedSkill>,
    /// The skills that come with BetterStudio and aren't in the project, by ID, each in the version
    /// that installing it would take.
    pub available: Vec<AvailableSkill>,
}

/// One skill of the project.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ListedSkill {
    /// Its ID.
    pub id: String,
    /// Its exact version, from the lock file.
    pub version: String,
    /// Its checksum, from the lock file.
    pub sha256: String,
    /// How it is.
    pub state: SkillState,
    /// When to use it: the skill's own words. Left out when it isn't trusted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// Why it can't be used, and what to do. Empty when it is ready.
    pub problems: Vec<SkillProblem>,
    /// The optional things it lacks here, each as the end of a sentence about it.
    pub gaps: Vec<String>,
}

/// One skill that could be installed.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AvailableSkill {
    /// Its ID.
    pub id: String,
    /// Its version.
    pub version: String,
    /// How far it has come. A `candidate` is only installed when its version is named.
    pub status: SkillStatus,
    /// When to use it: the skill's own words.
    pub use_when: String,
}

impl Handler for SkillsList {
    type Input = NoInput;
    type Output = SkillsListOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "skills.list",
            version: 1,
            description: "Lists the project's skills with their exact versions, whether each can \
                          be used here and what to do if not, and the skills that come with \
                          BetterStudio and could be installed.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads the files of the project's skills.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        _: NoInput,
    ) -> Result<Outcome<SkillsListOutput>, OperationError> {
        let (skills, unused) = with_store(ctx, |store| {
            let skills = store.look()?;
            let unused = store.unused_changes(&skills);
            Ok((skills, unused))
        })?;
        let shelf = Shelf::released();
        let available = shelf
            .ids()
            .into_iter()
            .filter(|id| !skills.contains_key(id));
        let available = available.filter_map(|id| {
            let candidate = || shelf.of(id).max_by_key(|p| p.manifest().version);
            let m = shelf.newest(id).or_else(candidate)?.manifest();
            Some(AvailableSkill {
                id: m.id.to_string(),
                version: m.version.to_string(),
                status: m.status.into(),
                use_when: m.use_when.clone(),
            })
        });
        let available = available.collect();
        let listed = skills.into_iter().map(|(id, skill)| ListedSkill {
            id: id.to_string(),
            version: skill.pin.version.to_string(),
            sha256: skill.pin.sha256,
            state: skill.state.into(),
            use_when: skill.package.map(|p| p.manifest().use_when.clone()),
            problems: skill.stops.into_iter().map(Into::into).collect(),
            gaps: skill.gaps,
        });
        let output = SkillsListOutput {
            skills: listed.collect(),
            available,
        };
        Ok(about_unused(output, unused))
    }
}

/// `skills.inspect`: one skill, without its pages.
#[derive(Debug, Clone, Copy)]
pub struct SkillsInspect;

/// Which skill.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillInput {
    /// The skill's ID.
    pub id: String,
}

/// What `skills.inspect` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillsInspectOutput {
    /// Its ID.
    pub id: String,
    /// The version the project has, or the one that installing it would take.
    pub version: String,
    /// Its checksum.
    pub sha256: String,
    /// How it is.
    pub state: SkillState,
    /// Why it can't be used, or installed if it is `available`, and what to do.
    pub problems: Vec<SkillProblem>,
    /// The optional things it lacks here, each as the end of a sentence about it.
    pub gaps: Vec<String>,
    /// The project's own changes to it. Left out when it has none that can be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_changes: Option<ProjectChanges>,
    /// What the package says about itself. Left out when it isn't trusted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<AboutSkill>,
}

/// A project's own changes to a skill. They add or replace text, and never give it a tool or a need.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ProjectChanges {
    /// Their file in the project.
    pub file: String,
    /// Whether they add notes to its entry page.
    pub notes: bool,
    /// The parts they have a text of their own for.
    pub replaces: Vec<String>,
}

impl ProjectChanges {
    fn of(id: &SkillId, changes: &Overrides) -> Self {
        Self {
            file: format!("{OVERRIDES_FOLDER}/{id}.toml"),
            notes: changes.notes().is_some(),
            replaces: (changes.replaced().into_iter()).map(Into::into).collect(),
        }
    }
}

/// What a package says about itself, in its author's words.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AboutSkill {
    /// How far it has come.
    pub status: SkillStatus,
    /// When to use it.
    pub use_when: String,
    /// When not to.
    pub not_when: String,
    /// What it does.
    pub description: String,
    /// What it gives.
    pub outputs: String,
    /// What it can't do without, such as `studio`.
    pub requires: Vec<String>,
    /// What it can do without.
    pub optional: Vec<String>,
    /// What a run may leave behind.
    pub changes: Vec<String>,
    /// The tools it may run.
    pub tools: Vec<AboutTool>,
    /// Operations its pages name but that it doesn't run.
    pub mentions: Vec<String>,
    /// The skills it needs.
    pub skills: Vec<AboutNeededSkill>,
    /// The skills that can't be in the same project.
    pub conflicts: Vec<String>,
    /// The outside sources it draws on, with their licenses.
    pub sources: Vec<AboutSource>,
}

/// A tool a skill may run.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AboutTool {
    /// Its name.
    pub name: String,
    /// The versions the skill was tested with.
    pub versions: Vec<u32>,
    /// Whether the skill can do without it.
    pub optional: bool,
    /// The version that would run here. Left out when the skill can't run the tool here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_version: Option<u32>,
    /// Whether the skill was tested with that version. If not, the tool's author says it still fits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tested: Option<bool>,
}

/// A skill that another one needs.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AboutNeededSkill {
    /// Its ID.
    pub id: String,
    /// This version or later.
    pub from: String,
    /// Earlier than this version.
    pub below: String,
    /// Whether the skill can do without it.
    pub optional: bool,
}

/// An outside source.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AboutSource {
    /// Its title.
    pub title: String,
    /// Where it is.
    pub link: String,
    /// The SPDX name of its license.
    pub license: String,
    /// The line owed to its author.
    pub credit: String,
}

/// What a trusted package says about itself. `tools` is what each tool would run as here.
pub fn about(package: &Package, tools: &BTreeMap<String, ToolChoice>) -> AboutSkill {
    let m = package.manifest();
    AboutSkill {
        status: m.status.into(),
        use_when: m.use_when.clone(),
        not_when: m.not_when.clone(),
        description: m.description.clone(),
        outputs: m.outputs.clone(),
        requires: m.requires.clone(),
        optional: m.optional.clone(),
        changes: m.changes.clone(),
        tools: (m.tools.iter())
            .map(|tool| {
                let choice = tools.get(tool.name.as_str());
                AboutTool {
                    name: tool.name.to_string(),
                    versions: tool.versions.iter().map(|v| v.get()).collect(),
                    optional: tool.optional,
                    runs_version: choice.map(|choice| choice.version.get()),
                    tested: choice.map(|choice| choice.tested),
                }
            })
            .collect(),
        mentions: m.mentions.iter().map(ToString::to_string).collect(),
        skills: (m.skills.iter())
            .map(|need| AboutNeededSkill {
                id: need.id.to_string(),
                from: need.from.to_string(),
                below: need.below.to_string(),
                optional: need.optional,
            })
            .collect(),
        conflicts: m.conflicts.iter().map(ToString::to_string).collect(),
        sources: (package.sources().iter())
            .map(|source| AboutSource {
                title: source.title.clone(),
                link: source.link.clone(),
                license: source.license.clone(),
                credit: source.credit.clone(),
            })
            .collect(),
    }
}

impl Handler for SkillsInspect {
    type Input = SkillInput;
    type Output = SkillsInspectOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "skills.inspect",
            version: 1,
            description: "Shows one skill without its pages: version, status, needs, conflicts, \
                          the tools it may run, its sources and licenses, and whether it can be \
                          used here. Works for a skill that isn't installed too.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads the files of the project's skills.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillInput,
    ) -> Result<Outcome<SkillsInspectOutput>, OperationError> {
        let id = skill_id(&input.id)?;
        let mut unused = None;
        let output = with_store(ctx, |store| {
            let mut skills = store.look()?;
            unused = store.unused_changes(&skills);
            if let Some(skill) = skills.remove(&id) {
                return Ok(SkillsInspectOutput {
                    id: id.to_string(),
                    version: skill.pin.version.to_string(),
                    sha256: skill.pin.sha256,
                    state: skill.state.into(),
                    problems: skill.stops.into_iter().map(Into::into).collect(),
                    gaps: skill.gaps,
                    project_changes: (skill.changes.as_ref())
                        .map(|changes| ProjectChanges::of(&id, changes)),
                    about: skill.package.map(|package| about(&package, &skill.tools)),
                });
            }
            let candidate = || {
                Shelf::released()
                    .of(&id)
                    .max_by_key(|p| p.manifest().version)
            };
            let package = match store.released(&id, None) {
                Ok(package) => package,
                Err(err) => candidate().ok_or(err)?,
            };
            let version = package.manifest().version;
            // The same as installing it would say.
            let (problems, gaps, tools) = match store.install(&id, Some(version), true) {
                Ok(done) => (done.stops, done.gaps, done.tools),
                Err(err) => {
                    let offer = store.offer(package);
                    (vec![err], offer.gaps, offer.tools)
                }
            };
            Ok(SkillsInspectOutput {
                id: id.to_string(),
                version: version.to_string(),
                sha256: package.checksum(),
                state: SkillState::Available,
                problems: problems.into_iter().map(Into::into).collect(),
                gaps,
                project_changes: None,
                about: Some(about(package, &tools)),
            })
        })?;
        Ok(about_unused(output, unused))
    }
}

/// `skills.install`: puts a skill that comes with BetterStudio in the project.
#[derive(Debug, Clone, Copy)]
pub struct SkillsInstall;

/// What to install.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillsInstallInput {
    /// The skill's ID. Only skills that come with BetterStudio can be installed this way.
    pub id: String,
    /// The exact version, such as `1.4.0`. Without it, the version the project has, or else the
    /// newest one that is through its checks.
    #[serde(default)]
    pub version: Option<String>,
}

/// What a change to the project's skills did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillChange {
    /// `installed`: it is new to the project's lock file.
    Installed,
    /// `put_back`: the project had this version, and its files are on this computer again. The lock
    /// file is as it was.
    PutBack,
    /// `nothing`: the project had this version, and its files were good.
    Nothing,
    /// `removed`: it is no longer in the project's lock file.
    Removed,
}

/// What `skills.install` and `skills.remove` return.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillChangeOutput {
    /// The skill's ID.
    pub id: String,
    /// Its exact version.
    pub version: String,
    /// Its checksum.
    pub sha256: String,
    /// What was done, or in a dry run what would be.
    pub result: SkillChange,
    /// How far the change to the lock file got, as in `changes`: `verified` when the file was read
    /// back. Left out when it didn't change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_file: Option<ChangeState>,
    /// The same for the list of skills in the project's `AGENTS.md`, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents_file: Option<ChangeState>,
}

/// What `skills.update` and `skills.rollback` return.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillVersionsOutput {
    /// Each skill that was named.
    pub skills: Vec<SkillVersionChange>,
    /// How far the change to the lock file got, as in `changes`: `verified` when the file was read
    /// back. Left out when it didn't change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_file: Option<ChangeState>,
    /// The same for the list of skills in the project's `AGENTS.md`, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents_file: Option<ChangeState>,
}

/// What a change of versions did to one skill.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillVersionChange {
    /// Its ID.
    pub id: String,
    /// The version it has now.
    pub version: String,
    /// The checksum of that version.
    pub sha256: String,
    /// What was done, or in a dry run what would be.
    pub result: VersionChange,
    /// The version it had. Left out when nothing was done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
}

/// What was done to a skill's version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VersionChange {
    /// `updated`: it has another version, and `skills.rollback` goes back to the one it had.
    Updated,
    /// `rolled_back`: it has the version from before its last update again.
    RolledBack,
    /// `nothing`: it stays as it was.
    Nothing,
}

/// A file in the project's main folder as a resource.
fn file(name: &str) -> ResourceRef {
    ResourceRef {
        kind: ResourceKind::parse(FILE_KIND).expect("a valid kind"),
        id: ResourceId::parse(name).expect("a valid ID"),
    }
}

/// A look at the project's skills, with what `Store::unused_changes` says.
fn about_unused<T>(output: T, unused: Option<String>) -> Outcome<T> {
    let warnings = unused.into_iter().map(|message| Warning {
        message,
        resource: None,
    });
    Outcome {
        warnings: warnings.collect(),
        ..Outcome::output(output)
    }
}

/// How far the change to each file got. None for one that didn't change.
struct ChangedFiles {
    lock: Option<ChangeState>,
    agents: Option<ChangeState>,
}

/// The output of a change to one skill.
fn one_skill(mut done: Vec<Done>, files: ChangedFiles) -> SkillChangeOutput {
    let done = done.remove(0);
    SkillChangeOutput {
        id: done.id.to_string(),
        version: done.pin.version.to_string(),
        sha256: done.pin.sha256,
        result: match done.what {
            What::Installed => SkillChange::Installed,
            What::PutBack => SkillChange::PutBack,
            What::Removed => SkillChange::Removed,
            What::Nothing | What::Updated | What::RolledBack => SkillChange::Nothing,
        },
        lock_file: files.lock,
        agents_file: files.agents,
    }
}

/// The output of a change of versions.
fn versions(done: Vec<Done>, files: ChangedFiles) -> SkillVersionsOutput {
    let skills = done.into_iter().map(|done| SkillVersionChange {
        id: done.id.to_string(),
        version: done.pin.version.to_string(),
        sha256: done.pin.sha256,
        result: match done.what {
            What::Updated => VersionChange::Updated,
            What::RolledBack => VersionChange::RolledBack,
            _ => VersionChange::Nothing,
        },
        was: done.was.map(|was| was.version.to_string()),
    });
    SkillVersionsOutput {
        skills: skills.collect(),
        lock_file: files.lock,
        agents_file: files.agents,
    }
}

/// A change to the lock file as an operation's outcome. `done` has at least one skill, and all of
/// them changed in the same step. `index` is what was then done to `AGENTS.md`.
fn report<T>(
    done: Vec<Done>,
    index: Result<Option<Indexed>, OperationError>,
    output: impl FnOnce(Vec<Done>, ChangedFiles) -> T,
    dry_run: bool,
) -> Outcome<T> {
    let many = done.len() > 1;
    let sentences = done.iter().flat_map(|one| {
        let sentences = one.sentences().into_iter();
        sentences.map(move |text| match many {
            true => format!("`{}`: {text}", one.id),
            false => text,
        })
    });
    let warning = |message, name| Warning {
        message,
        resource: Some(file(name)),
    };
    let mut warnings: Vec<_> = sentences.map(|text| warning(text, LOCK_FILE)).collect();
    let before = done[0].before.as_deref().map(file_revision);
    let after = done[0].after.as_deref().map(file_revision);
    let state = if dry_run {
        ChangeState::Planned
    } else {
        ChangeState::Verified
    };
    // How far the change to `AGENTS.md` got, with its revision if that is known.
    let mut errors = Vec::new();
    let agents = match index {
        Ok(index) => index.and_then(|index| {
            let before = index.before.as_deref().map(file_revision);
            let after = file_revision(&index.after);
            (before.as_ref() != Some(&after)).then_some((state, Some(after)))
        }),
        Err(err) if has_reason(&err, INDEX_UNCONFIRMED) => {
            errors.push(err);
            Some((ChangeState::Unknown, None))
        }
        Err(err) => {
            warnings.push(warning(index_warning(&err, dry_run), AGENTS_FILE));
            None
        }
    };
    let lock_changed = before != after;
    let files = ChangedFiles {
        lock: lock_changed.then_some(state),
        agents: agents.as_ref().map(|(state, _)| *state),
    };
    let mut outcome = Outcome {
        revision_before: before.clone(),
        warnings,
        errors,
        ..Outcome::output(output(done, files))
    };
    let mut changed = |name, kind, state, revision: Option<Revision>, state_in_output| {
        outcome.changes.push(Change {
            resource: file(name),
            kind,
            state,
            evidence_ids: Vec::new(),
        });
        if state == ChangeState::Verified {
            outcome.acknowledgement = Acknowledgement::Readback;
            let evidence = read_back(name, revision, state_in_output);
            outcome.evidence.push(evidence);
        }
    };
    if lock_changed {
        let kind = match before {
            Some(_) => ChangeKind::Modified,
            None => ChangeKind::Created,
        };
        changed(LOCK_FILE, kind, state, after.clone(), "/lock_file");
    }
    if let Some((state, revision)) = agents {
        let kind = ChangeKind::Modified;
        changed(AGENTS_FILE, kind, state, revision, "/agents_file");
    }
    // While a change is unknown, the last revision that is sure is the one before.
    if lock_changed && !dry_run && outcome.errors.is_empty() {
        outcome.revision_after = after;
    }
    outcome
}

/// The record of a file that was read back after it was replaced. The store refuses if the bytes
/// aren't those it wrote.
fn read_back(name: &str, revision: Option<Revision>, state_in_output: &str) -> EvidenceDraft {
    let measured = json!({ "revision": revision });
    EvidenceDraft {
        change: file(name),
        kind: EvidenceKind::Readback,
        tested: vec![Tested {
            resource: file(name),
            revision,
            studio_id: None,
            path: Some(name.into()),
        }],
        checks: vec![EvidenceCheck {
            name: state_in_output.trim_start_matches('/').into(),
            result: EvidenceResult::Pass,
            expected: Some(measured.clone()),
            measured: Some(measured),
            note: Some(format!("{name} was read back after it was replaced")),
        }],
        state_in_output: Some(state_in_output.into()),
    }
}

/// Brings the list of skills in the project's `AGENTS.md` up to date, if it has one. `allowed` is
/// whether this caller may change that file, and `planned` as for [`Store::refresh_index`]. Do it
/// also when the lock file didn't change: BetterStudio may have been stopped between the two before.
pub fn refresh_index(
    store: &Store<'_>,
    allowed: Result<(), OperationError>,
    planned: Option<&[u8]>,
) -> Result<Option<Indexed>, OperationError> {
    match allowed {
        Ok(()) => store.refresh_index(planned),
        Err(_) if !store.has_index() => Ok(None),
        Err(err) => Err(err),
    }
}

/// Added to why a change was refused, when the list is old. BetterStudio may have been stopped
/// between the lock file and `AGENTS.md`, and the same `skills.remove` or `skills.rollback` is then
/// refused.
const OLD_INDEX: &str = ".\nThe list of skills in this project's AGENTS.md is out of date too: \
                         `betterstudio skills index --write` puts it right";

/// What to know when the list in `AGENTS.md` couldn't be brought up to date, or in a dry run
/// wouldn't be.
pub fn index_warning(err: &OperationError, dry_run: bool) -> String {
    // It was written, so nothing else is true of it but what the error says.
    if has_reason(err, INDEX_UNCONFIRMED) {
        return err.message.clone();
    }
    let what = match dry_run {
        true => "wouldn't be",
        false => "wasn't",
    };
    format!(
        "The list of skills in this project's {AGENTS_FILE} {what} brought up to date: {}. When that \
         is put right, `betterstudio skills index --write` does it.",
        err.message
    )
}

fn has_reason(err: &OperationError, reason: &str) -> bool {
    let details = err.details.as_ref();
    details.is_some_and(|details| details["reason"] == reason)
}

/// Runs a change to the project's skills. A lock file that something else changed right after ours
/// was written leaves the outcome unknown; after any other error nothing changed.
fn change<T>(
    ctx: &Context<'_>,
    output: impl FnOnce(Vec<Done>, ChangedFiles) -> T,
    work: impl FnOnce(&Store<'_>) -> Result<Vec<Done>, OperationError>,
) -> Result<Outcome<T>, OperationError> {
    if ctx.request().expected_revision.is_some() {
        return Err(invalid(
            "this operation takes no expected_revision: it always changes the lock file as it is \
             now, and does nothing if that changes meanwhile",
        ));
    }
    let work = |store: &Store<'_>| {
        let allowed = ctx.resolve_path(AGENTS_FILE).map(|_| ());
        let done = work(store).map_err(|mut err| {
            if !has_reason(&err, UNCONFIRMED) && allowed.is_ok() && store.index_is_old() {
                err.message += OLD_INDEX;
            }
            err
        })?;
        // All of them changed in the same step.
        let after = done[0].after.as_deref().unwrap_or_default();
        let planned = ctx.dry_run().then_some(after);
        let index = refresh_index(store, allowed, planned);
        Ok((done, index))
    };
    match with_store(ctx, work) {
        Ok((done, index)) => Ok(report(done, index, output, ctx.dry_run())),
        Err(err) => {
            if !has_reason(&err, UNCONFIRMED) {
                return Err(err);
            }
            Ok(Outcome {
                changes: vec![Change {
                    resource: file(LOCK_FILE),
                    kind: ChangeKind::Modified,
                    state: ChangeState::Unknown,
                    evidence_ids: Vec::new(),
                }],
                errors: vec![err],
                ..Outcome::empty()
            })
        }
    }
}

impl Handler for SkillsInstall {
    type Input = SkillsInstallInput;
    type Output = SkillChangeOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "skills.install",
            version: 1,
            description: "Installs a skill that comes with BetterStudio: records its exact version \
                          and checksum in betterstudio.lock.json, which Git carries. If the project \
                          has the skill, puts back that version's files.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "Writes the lock file and a copy of the skill in .betterstudio/skills/.",
            needs_editor: false,
            deadline_seconds: Some(45),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsInstallInput,
    ) -> Result<Outcome<SkillChangeOutput>, OperationError> {
        let id = skill_id(&input.id)?;
        let version = skill_version(input.version.as_deref())?;
        change(ctx, one_skill, |store| {
            Ok(vec![store.install(&id, version, ctx.dry_run())?])
        })
    }
}

/// `skills.update`: changes skills that come with BetterStudio to other versions.
#[derive(Debug, Clone, Copy)]
pub struct SkillsUpdate;

/// What to update.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillsUpdateInput {
    /// The skills, all updated in one step. Two that need each other's new version go together.
    pub skills: Vec<SkillToUpdate>,
}

/// One skill to update.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillToUpdate {
    /// Its ID. Only skills that come with BetterStudio can be updated this way.
    pub id: String,
    /// The exact version, such as `1.4.0`, which may be an older one. Without it, the newest one
    /// that is through its checks, if that is newer.
    #[serde(default)]
    pub version: Option<String>,
}

impl Handler for SkillsUpdate {
    type Input = SkillsUpdateInput;
    type Output = SkillVersionsOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "skills.update",
            version: 1,
            description: "Changes one or more skills that come with BetterStudio to another \
                          version, all in one step. Keeps the version before for skills.rollback. \
                          Refused if a skill, or the project's own changes to one, don't fit.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "Writes the lock file and a copy of each skill in .betterstudio/skills/.",
            needs_editor: false,
            deadline_seconds: Some(45),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsUpdateInput,
    ) -> Result<Outcome<SkillVersionsOutput>, OperationError> {
        let wanted = input.skills.iter();
        let wanted =
            wanted.map(|one| Ok((skill_id(&one.id)?, skill_version(one.version.as_deref())?)));
        let wanted = wanted.collect::<Result<Vec<_>, OperationError>>()?;
        change(ctx, versions, |store| store.update(&wanted, ctx.dry_run()))
    }
}

/// `skills.rollback`: undoes the last update of skills.
#[derive(Debug, Clone, Copy)]
pub struct SkillsRollback;

/// What to roll back.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillsRollbackInput {
    /// The IDs of the skills, all rolled back in one step.
    pub ids: Vec<String>,
}

impl Handler for SkillsRollback {
    type Input = SkillsRollbackInput;
    type Output = SkillVersionsOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "skills.rollback",
            version: 1,
            description: "Puts back the version from before the last update of one or more skills, \
                          all in one step, and forgets the later one. Refused if there is none, or \
                          if a skill or the project's own changes to one don't fit.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "Writes the lock file, and a copy of each skill if it is gone.",
            needs_editor: false,
            deadline_seconds: Some(45),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsRollbackInput,
    ) -> Result<Outcome<SkillVersionsOutput>, OperationError> {
        let ids = input.ids.iter().map(|id| skill_id(id));
        let ids = ids.collect::<Result<Vec<_>, _>>()?;
        change(ctx, versions, |store| store.roll_back(&ids, ctx.dry_run()))
    }
}

/// `skills.remove`: takes a skill out of the project.
#[derive(Debug, Clone, Copy)]
pub struct SkillsRemove;

impl Handler for SkillsRemove {
    type Input = SkillInput;
    type Output = SkillChangeOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "skills.remove",
            version: 1,
            description: "Takes a skill out of the project's lock file. Refused while another \
                          skill needs it. Its copy on this computer stays.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "Writes the lock file.",
            needs_editor: false,
            deadline_seconds: Some(45),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillInput,
    ) -> Result<Outcome<SkillChangeOutput>, OperationError> {
        let id = skill_id(&input.id)?;
        change(ctx, one_skill, |store| {
            Ok(vec![store.remove(&id, ctx.dry_run())?])
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use betterstudio_protocol::AccessLevel;

    use super::*;
    use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
    use crate::session::SessionTable;
    use crate::session::tests::{client, file, project};

    /// A need that nobody can look for would stop every skill that has it.
    #[test]
    fn every_need_of_a_tool_can_be_looked_for() {
        let known: std::collections::BTreeSet<String> = needs().into_keys().collect();
        for descriptor in crate::daemon::registry().list() {
            for need in descriptor.tool.into_iter().flat_map(|facts| facts.needs) {
                assert!(known.contains(&need.name), "{}", need.name);
            }
        }
    }

    /// Only what is wrong with the file is said to be.
    #[test]
    fn a_link_out_of_the_project_is_told_apart_from_a_scope() {
        let said = |code| {
            let err = OperationError {
                code,
                ..invalid("no")
            };
            lock_file_refused(err).message
        };
        let real = "It must be a real file";
        assert!(said(ErrorCode::PathOutsideProject).contains(real));
        assert!(!said(ErrorCode::PermissionDenied).contains(real));
    }

    /// Something else writes `AGENTS.md` at each moment of a change. If what it says then isn't
    /// known, the result says that (decision 0005 R12), as it does for the lock file.
    #[test]
    fn a_list_that_may_be_another_ones_is_an_unknown_change() {
        use betterstudio_protocol::Status;
        use betterstudio_skill_store::test_steps;
        let list = "<!-- betterstudio-skills:start v1 -->\n<!-- betterstudio-skills:end -->\n";
        let (mut unknown, mut step) = (0, 0);
        loop {
            let (dir, project) = project(AccessLevel::ReadWrite);
            let lock = json!({
                "format_version": 1,
                "skills": { "some-skill": {
                    "version": "1.0.0", "sha256": "0".repeat(64), "from": "betterstudio"
                }},
            });
            std::fs::write(dir.path().join(LOCK_FILE), lock.to_string()).unwrap();
            let agents = dir.path().join(AGENTS_FILE);
            std::fs::write(&agents, list).unwrap();
            let sessions = Arc::new(SessionTable::new());
            let session = sessions.open(project, AccessLevel::ReadWrite, vec![], client());
            let session = session.unwrap();
            let dispatcher =
                Dispatcher::new(Registry::builtin(), sessions, DEFAULT_IDEMPOTENCY_CAP);
            let request = json!({
                "envelope_version": 1,
                "project": session.project_id(),
                "session": session.id(),
                "operation": { "name": "skills.remove", "version": 1 },
                "input": { "id": "some-skill" },
            });
            let write = move || drop(std::fs::write(agents, "Theirs.\n"));
            test_steps::at(step, test_steps::Then::Do(Box::new(write)));
            let result = dispatcher.handle(&session, request.to_string().as_bytes());
            if test_steps::clear() {
                assert_eq!(result.status, Status::Succeeded, "{result:?}");
                break;
            }
            let states: Vec<_> = result.changes.iter().map(|change| change.state).collect();
            assert_eq!(states[0], ChangeState::Verified, "{result:?}");
            if states.get(1) == Some(&ChangeState::Unknown) {
                assert_eq!(result.status, Status::PartiallyApplied);
                assert_eq!(result.errors.len(), 1, "{result:?}");
                assert_eq!(result.revision_after, None);
                let output = result.output.as_ref().unwrap();
                assert_eq!(output["agents_file"], "unknown", "{output}");
                unknown += 1;
            }
            step += 1;
        }
        assert!(cfg!(windows) || unknown > 0, "{step}");
    }

    /// A session that may use only some of the project's files doesn't reach its skills, not even
    /// to look, and gets nothing changed.
    #[test]
    fn a_session_that_may_not_use_the_lock_file_is_refused() {
        let (dir, project) = project(AccessLevel::ReadWrite);
        let lock = dir.path().join(LOCK_FILE);
        let text = r#"{ "format_version": 1, "skills": {} }"#;
        std::fs::write(&lock, text).unwrap();
        let sessions = Arc::new(SessionTable::new());
        let dispatcher = Dispatcher::new(
            Registry::builtin(),
            Arc::clone(&sessions),
            DEFAULT_IDEMPOTENCY_CAP,
        );
        let send = |scope: Vec<ResourceRef>, name: &str, input: serde_json::Value| {
            let project = Arc::clone(&project);
            let session = sessions.open(project, AccessLevel::ReadWrite, scope, client());
            let session = session.unwrap();
            let request = json!({
                "envelope_version": 1,
                "project": session.project_id(),
                "session": session.id(),
                "operation": { "name": name, "version": 1 },
                "input": input,
            });
            dispatcher.handle(&session, request.to_string().as_bytes())
        };
        let one = json!({ "id": "some-skill" });
        let some_use = "00000000-0000-4000-8000-000000000000";
        let some_run = json!({ "use": some_use, "tool": "mesh.inspect", "input": {} });
        for (name, input) in [
            ("skills.list", json!({})),
            ("skills.inspect", one.clone()),
            ("skills.use", one.clone()),
            (
                "skills.read",
                json!({ "use": some_use, "path": "SKILL.md" }),
            ),
            ("skills.report", json!({ "use": some_use })),
            ("skills.run", some_run.clone()),
            ("skills.run_change", some_run),
            ("skills.install", one.clone()),
            ("skills.update", json!({ "skills": [one] })),
            ("skills.rollback", json!({ "ids": ["some-skill"] })),
            ("skills.remove", one),
        ] {
            let result = send(vec![file("src")], name, input);
            assert_eq!(result.errors[0].code, ErrorCode::PermissionDenied, "{name}");
        }
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), text);
        let result = send(vec![file(LOCK_FILE)], "skills.list", json!({}));
        assert!(result.errors.is_empty(), "{result:?}");
    }
}
