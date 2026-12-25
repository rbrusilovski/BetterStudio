//! `betterstudio skills` (decision 0019): the project's skills, and the checker for whoever writes
//! one.
//!
//! `list`, `inspect`, `use`, `read`, `report`, `rollback`, `remove`, `install <id>` and `update <id>` run the daemon's
//! operations, as an agent would. `install --folder` and `update --folder` are for a person only, so
//! they are no operation: they run here, ask on the terminal, and have no option that answers for
//! them. `index` runs here too: it is about a file that agents without the daemon read.

use std::path::Path;

use betterstudio_core::ops::skills::{computer, index_warning, lock_file_refused, refresh_index};
use betterstudio_core::project::Project;
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationError};
use betterstudio_sdk::frontdoor::reports::{
    SkillCheckReport, SkillNote, SkillPartReport, SkillsIndexReport, SkillsIndexResult,
};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, project_folder};
use betterstudio_skill_package::{Finding, LOCK_FILE, Package, Reason, Refused, tokens};
use betterstudio_skill_store::{AGENTS_FILE, Approvals, Done, Shelf, Store};
use serde_json::{Value, json};

use crate::args::{
    ProjectArgs, SkillsCheckArgs, SkillsIndexArgs, SkillsInspectArgs, SkillsInstallArgs,
    SkillsListArgs, SkillsReadArgs, SkillsRemoveArgs, SkillsReportArgs, SkillsRollbackArgs,
    SkillsUpdateArgs, SkillsUseArgs,
};
use crate::connect::{person_is_here, types_the_number};
use crate::output::Output;
use crate::{evidence, op, skill_text};

/// `betterstudio skills list`.
pub async fn list(out: Output, args: SkillsListArgs) -> u8 {
    let project = args.project.project.as_deref();
    evidence::call(out, project, "skills.list", json!({}), skill_text::list).await
}

/// `betterstudio skills inspect`.
pub async fn inspect(out: Output, args: SkillsInspectArgs) -> u8 {
    let project = args.project.project.as_deref();
    let input = json!({ "id": args.id });
    evidence::call(out, project, "skills.inspect", input, skill_text::inspect).await
}

/// The operations that give a skill's page.
pub(crate) const SKILL_PAGES: [&str; 2] = ["skills.use", "skills.read"];

/// `betterstudio skills use`.
pub async fn start_use(out: Output, args: SkillsUseArgs) -> u8 {
    let project = args.project.project.as_deref();
    let input = json!({ "id": args.id });
    evidence::call(out, project, "skills.use", input, page).await
}

/// `betterstudio skills read`.
pub async fn read(out: Output, args: SkillsReadArgs) -> u8 {
    let project = args.project.project.as_deref();
    let mut input = json!({ "use": args.use_id, "path": args.path });
    if let Some(skill) = args.skill {
        input["skill"] = json!(skill);
    }
    evidence::call(out, project, "skills.read", input, page).await
}

/// A page exactly as it was counted. A package and a project's changes can't hold characters that a
/// terminal would act on.
fn page(output: &Value) -> String {
    output["text"].as_str().unwrap_or_default().into()
}

/// `betterstudio skills report`.
pub async fn report_use(out: Output, args: SkillsReportArgs) -> u8 {
    let project = args.project.project.as_deref();
    let input = json!({ "use": args.use_id });
    evidence::call(out, project, "skills.report", input, skill_text::report).await
}

/// `betterstudio skills remove`.
pub async fn remove(out: Output, args: SkillsRemoveArgs) -> u8 {
    let input = json!({ "id": args.id });
    op::run_change(out, "skills.remove", &input, args.dry_run, args.project).await
}

/// `betterstudio skills install`.
pub async fn install(out: Output, args: SkillsInstallArgs) -> u8 {
    if let Some(folder) = &args.folder {
        return from_folder(out, By::Install, folder, &args.project, args.dry_run);
    }
    let mut input = json!({ "id": args.id });
    if let Some(version) = args.version {
        input["version"] = json!(version);
    }
    op::run_change(out, "skills.install", &input, args.dry_run, args.project).await
}

/// `betterstudio skills update`.
pub async fn update(out: Output, args: SkillsUpdateArgs) -> u8 {
    if let Some(folder) = &args.folder {
        return from_folder(out, By::Update, folder, &args.project, args.dry_run);
    }
    let skills = args.skills.iter().map(|skill| match skill.split_once('@') {
        Some((id, version)) => json!({ "id": id, "version": version }),
        None => json!({ "id": skill }),
    });
    let input = json!({ "skills": skills.collect::<Vec<_>>() });
    op::run_change(out, "skills.update", &input, args.dry_run, args.project).await
}

/// `betterstudio skills rollback`.
pub async fn rollback(out: Output, args: SkillsRollbackArgs) -> u8 {
    let input = json!({ "ids": args.ids });
    op::run_change(out, "skills.rollback", &input, args.dry_run, args.project).await
}

/// How a package comes from a folder into the project.
#[derive(Debug, Clone, Copy)]
enum By {
    /// It is new to the project, or the very version that the lock file names.
    Install,
    /// It takes the place of another version of the project's own skill.
    Update,
}

impl By {
    fn command(self) -> &'static str {
        match self {
            Self::Install => "betterstudio skills install --folder <folder>",
            Self::Update => "betterstudio skills update --folder <folder>",
        }
    }

    fn question(self) -> &'static str {
        match self {
            Self::Install => {
                "# To approve this package on this computer and install it, type {number}.\n\
                 # Anything else changes nothing: "
            }
            Self::Update => {
                "# To approve this package on this computer and update to it, type {number}.\n\
                 # Anything else changes nothing: "
            }
        }
    }

    /// `shown` is what the person said yes to. Without it, this only checks.
    fn run(
        self,
        store: &Store<'_>,
        package: Package,
        shown: Option<&Done>,
    ) -> Result<Done, OperationError> {
        match self {
            Self::Install => store.install_approved(package, shown.is_none()),
            Self::Update => {
                store.update_approved(package, shown.and_then(|shown| shown.was.as_ref()))
            }
        }
    }
}

fn from_folder(out: Output, by: By, folder: &Path, project: &ProjectArgs, dry_run: bool) -> u8 {
    match ask_and_run(out, by, folder, project.project.as_deref(), dry_run) {
        Ok(()) => exit::SUCCESS,
        Err(err) => out.fail(&err),
    }
}

/// Installs a package from a folder, or updates to it, for the person at the terminal, who sees what
/// it may do and says yes. Nothing of the package is shown to anyone else, because it may be an
/// agent that no person has let read it (0019 rule 6).
fn ask_and_run(
    out: Output,
    by: By,
    folder: &Path,
    project: Option<&Path>,
    dry_run: bool,
) -> Result<(), FrontDoorError> {
    if !person_is_here(out) {
        let command = by.command();
        return Err(FrontDoorError {
            code: ErrorCode::ApprovalRequired,
            message: format!(
                "only a person can install a skill from a folder, after seeing what it may do: ask \
                 them to run `{command}` in a terminal, without --json and without sending what it \
                 says to a file. An agent can't answer for them"
            ),
            exit: exit::REFUSED,
            details: None,
        });
    }
    let project = open_project(project)?;
    let package = Package::read_folder(folder).map_err(|refused| error(&refused))?;
    let computer = computer(&betterstudio_core::daemon::registry());
    let store = Store::new(
        project.folder(),
        Shelf::released(),
        Approvals::in_home(),
        &computer,
    );
    let plan = by.run(&store, package.clone(), None).map_err(failure)?;
    out.human(&skill_text::question(&package, &plan, &computer));
    if dry_run {
        out.human("\nThis was a dry run: nothing was changed.");
        return Ok(());
    }
    if !types_the_number(by.question())? {
        return Err(FrontDoorError {
            code: ErrorCode::ApprovalRequired,
            message: "that wasn't the number, so nothing was changed".into(),
            exit: exit::REFUSED,
            details: None,
        });
    }
    // The very package that was shown: the folder isn't read again.
    let done = by.run(&store, package, Some(&plan)).map_err(failure)?;
    out.human(&skill_text::installed(&done, &plan));
    let agents_file = project.roots().resolve(AGENTS_FILE);
    let allowed = agents_file.map(|_| ());
    match refresh_index(
        &store,
        allowed.map_err(|err| err.to_operation_error()),
        None,
    ) {
        Ok(Some(index)) if index.before.as_ref() != Some(&index.after) => {
            out.human(&format!(
                "The list of skills in {AGENTS_FILE} is up to date."
            ));
        }
        Ok(_) => {}
        Err(err) => out.human(&index_warning(&err, false)),
    }
    Ok(())
}

/// The project, if its lock file is one that may be used.
pub(crate) fn open_project(folder: Option<&Path>) -> Result<Project, FrontDoorError> {
    let project = Project::open(&project_folder(folder)?);
    let project = project.map_err(|err| failure(err.to_operation_error()))?;
    let lock_file = project.roots().resolve(LOCK_FILE);
    lock_file.map_err(|err| failure(lock_file_refused(err.to_operation_error())))?;
    Ok(project)
}

/// `betterstudio skills index`.
pub fn index(out: Output, args: &SkillsIndexArgs) -> u8 {
    match show_or_write_index(out, args) {
        Ok(()) => exit::SUCCESS,
        Err(err) => out.fail(&err),
    }
}

fn show_or_write_index(out: Output, args: &SkillsIndexArgs) -> Result<(), FrontDoorError> {
    let project = open_project(args.project.project.as_deref())?;
    let computer = computer(&betterstudio_core::daemon::registry());
    let approvals = Approvals::in_home();
    let store = Store::new(project.folder(), Shelf::released(), approvals, &computer);
    let mut result = SkillsIndexResult::Shown;
    if args.write {
        if project.max_access() == AccessLevel::ReadOnly {
            return Err(FrontDoorError {
                code: ErrorCode::PermissionDenied,
                message: "`max_access` in .betterstudio/project.json is read_only, so nothing may \
                          change this project's files. A person may change that"
                    .into(),
                exit: exit::REFUSED,
                details: None,
            });
        }
        let agents_file = project.roots().resolve(AGENTS_FILE);
        agents_file.map_err(|err| failure(err.to_operation_error()))?;
        let index = store.write_index().map_err(failure)?;
        result = match index.before.as_ref() == Some(&index.after) {
            true => SkillsIndexResult::Nothing,
            false => SkillsIndexResult::Written,
        };
    }
    let block = store.index().map_err(failure)?;
    let tokens = tokens::count(&block);
    if out.json {
        out.json(&SkillsIndexReport {
            file: AGENTS_FILE.into(),
            result,
            block,
            tokens,
        });
        return Ok(());
    }
    match result {
        SkillsIndexResult::Shown => out.human(&block),
        SkillsIndexResult::Written => out.human(&format!(
            "{AGENTS_FILE} has the list of this project's skills now, about {tokens} tokens. Changes \
             to the skills keep it up to date. Add the file to Git.\nIt is for agents without \
             BetterStudio's MCP server. An agent that has both reads the skills twice, up to about \
             2,400 tokens at the start of each session."
        )),
        SkillsIndexResult::Nothing => {
            out.human(&format!("The list of skills in {AGENTS_FILE} was up to date."));
        }
    }
    Ok(())
}

pub(crate) fn failure(err: OperationError) -> FrontDoorError {
    FrontDoorError {
        code: err.code,
        message: err.message,
        exit: exit::exit_code_for_error(err.code),
        details: err.details,
    }
}

/// Checks the package in a folder and prints what an author wants to know. None of the package's
/// own text is printed, because an agent may be reading and no person has approved the package (0019
/// rule 6).
pub fn check(out: Output, args: SkillsCheckArgs) -> u8 {
    let report = match report(&args) {
        Ok(report) => report,
        Err(refused) => return out.fail(&error(&refused)),
    };
    if out.json {
        out.json(&report);
    } else {
        out.human(&human(&report));
    }
    exit::SUCCESS
}

fn report(args: &SkillsCheckArgs) -> Result<SkillCheckReport, Refused> {
    let package = Package::read_folder(&args.folder)?;
    let notes = package.check(&betterstudio_core::daemon::registry().list())?;
    let manifest = package.manifest();
    let parts = manifest.parts.iter().enumerate().map(|(at, part)| {
        let field = format!("parts[{at}]");
        SkillPartReport {
            line: package.line(&field),
            field,
            kind: part.kind.word().into(),
            tokens: tokens::count(package.text(&part.path).unwrap_or_default()),
            most_tokens: part.kind.most_tokens(),
        }
    });
    let notes = notes.into_iter().map(|note| SkillNote {
        file: note.file,
        line: note.line,
        field: note.field,
        message: note.message,
    });
    Ok(SkillCheckReport {
        id: manifest.id.to_string(),
        version: manifest.version.to_string(),
        sha256: package.checksum(),
        parts: parts.collect(),
        notes: notes.collect(),
    })
}

fn error(refused: &Refused) -> FrontDoorError {
    let error = refused.to_operation_error();
    let what = match refused.reason {
        Reason::Unreadable => "the skill package couldn't be checked, so nothing is known about it",
        Reason::Broken | Reason::NewerFormat => "the skill package was refused",
    };
    FrontDoorError {
        code: error.code,
        message: format!("{what}:\n{}", error.message),
        exit: exit::exit_code_for_error(error.code),
        details: error.details,
    }
}

fn human(report: &SkillCheckReport) -> String {
    let mut text = format!(
        "{} {} is a good package.\n  checksum {}\n",
        report.id, report.version, report.sha256
    );
    for part in &report.parts {
        let line = part.line.map(|line| format!(", line {line}"));
        text.push_str(&format!(
            "  `{}`{} ({}): about {} of {} tokens\n",
            part.field,
            line.unwrap_or_default(),
            part.kind,
            part.tokens,
            part.most_tokens
        ));
    }
    for note in &report.notes {
        let note = Finding {
            file: note.file.clone(),
            line: note.line,
            field: note.field.clone(),
            message: note.message.clone(),
            ..Finding::default()
        };
        text.push_str(&format!("  Note: {note}\n"));
    }
    text
}
