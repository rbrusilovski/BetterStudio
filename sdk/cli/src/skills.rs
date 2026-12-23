//! `betterstudio skills` (decision 0019): the project's skills, and the checker for whoever writes
//! one. Updating and using skills are later steps of roadmap 2B.
//!
//! `list`, `inspect`, `remove` and `install <id>` run the daemon's operations, as an agent would.
//! `install --folder` is for a person only, so it is no operation: it runs here, asks on the
//! terminal, and has no option that answers for them.

use std::io::IsTerminal;
use std::path::Path;

use betterstudio_core::ops::skills::{about, computer};
use betterstudio_core::project::Project;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_sdk::frontdoor::reports::{SkillCheckReport, SkillNote, SkillPartReport};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, project_folder};
use betterstudio_skill_package::{Finding, LOCK_FILE, Package, Reason, Refused, tokens};
use betterstudio_skill_store::{Approvals, Done, Shelf, Store, What};
use serde_json::{Value, json};

use crate::args::{
    SkillsCheckArgs, SkillsInspectArgs, SkillsInstallArgs, SkillsListArgs, SkillsRemoveArgs,
};
use crate::connect::ask;
use crate::output::Output;
use crate::{evidence, op};

/// `betterstudio skills list`.
pub async fn list(out: Output, args: SkillsListArgs) -> u8 {
    let project = args.project.project.as_deref();
    evidence::call(out, project, "skills.list", json!({}), list_text).await
}

/// `betterstudio skills inspect`.
pub async fn inspect(out: Output, args: SkillsInspectArgs) -> u8 {
    let project = args.project.project.as_deref();
    let input = json!({ "id": args.id });
    evidence::call(out, project, "skills.inspect", input, inspect_text).await
}

/// `betterstudio skills remove`.
pub async fn remove(out: Output, args: SkillsRemoveArgs) -> u8 {
    let input = json!({ "id": args.id });
    op::run_change(out, "skills.remove", &input, args.dry_run, args.project).await
}

/// `betterstudio skills install`.
pub async fn install(out: Output, args: SkillsInstallArgs) -> u8 {
    if let Some(folder) = &args.folder {
        let project = args.project.project.as_deref();
        return match install_folder(out, folder, project, args.dry_run) {
            Ok(()) => exit::SUCCESS,
            Err(err) => out.fail(&err),
        };
    }
    let mut input = json!({ "id": args.id });
    if let Some(version) = args.version {
        input["version"] = json!(version);
    }
    op::run_change(out, "skills.install", &input, args.dry_run, args.project).await
}

/// Installs a package from a folder for the person at the terminal, who sees what it may do and
/// says yes. Nothing of the package is shown to anyone else, because it may be an agent that no
/// person has let read it (0019 rule 6).
fn install_folder(
    out: Output,
    folder: &Path,
    project: Option<&Path>,
    dry_run: bool,
) -> Result<(), FrontDoorError> {
    if out.json || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        let folder = "betterstudio skills install --folder <folder>";
        return Err(FrontDoorError {
            code: ErrorCode::ApprovalRequired,
            message: format!(
                "only a person can install a skill from a folder, after seeing what it may do: ask \
                 them to run `{folder}` in a terminal, without --json. An agent can't answer for \
                 them"
            ),
            exit: exit::REFUSED,
            details: None,
        });
    }
    let project = Project::open(&project_folder(project)?);
    let project = project.map_err(|err| failure(err.to_operation_error()))?;
    let package = Package::read_folder(folder).map_err(|refused| error(&refused))?;
    let computer = computer(&betterstudio_core::daemon::registry());
    let store = Store::new(
        project.folder(),
        Shelf::released(),
        Approvals::in_home(),
        &computer,
    );
    let plan = store.install_approved(package.clone(), true);
    let plan = plan.map_err(failure)?;
    out.human(&question_text(
        &package,
        &plan,
        &store.offer(&package).tools,
    ));
    if dry_run {
        out.human("\nThis was a dry run: nothing was changed.");
        return Ok(());
    }
    let answer = ask("Approve this package on this computer and install it? [y/N] ")?;
    if !["y", "yes"].contains(&answer.to_lowercase().as_str()) {
        return Err(FrontDoorError {
            code: ErrorCode::ApprovalRequired,
            message: "nothing was changed".into(),
            exit: exit::REFUSED,
            details: None,
        });
    }
    // The very package that was shown: the folder isn't read again.
    let done = store.install_approved(package, false).map_err(failure)?;
    out.human(&match done.what {
        What::Installed => format!(
            "Installed `{}` {}. Add {LOCK_FILE} to Git, so others get this exact version.",
            done.id, done.pin.version
        ),
        _ => format!(
            "`{}` {} can be used on this computer. The project already had it, so {LOCK_FILE} \
             didn't change.",
            done.id, done.pin.version
        ),
    });
    Ok(())
}

fn failure(err: OperationError) -> FrontDoorError {
    FrontDoorError {
        code: err.code,
        message: err.message,
        exit: exit::exit_code_for_error(err.code),
        details: err.details,
    }
}

/// What a person sees before they say yes: everything the package says about itself, and what it
/// can and can't do.
fn question_text(
    package: &Package,
    plan: &Done,
    tools: &std::collections::BTreeMap<String, betterstudio_skill_store::ToolChoice>,
) -> String {
    let m = package.manifest();
    let mut text = format!("{} {}\n  checksum {}\n", m.id, m.version, plan.pin.sha256);
    let about = serde_json::to_value(about(package, tools)).unwrap_or_default();
    text.push_str(&about_text(&about));
    text.push_str("  Files:\n");
    for (path, content) in package.files() {
        text.push_str(&format!("    {path} ({} bytes)\n", content.len()));
    }
    for note in &plan.notes {
        text.push_str(&format!("  Note: {note}\n"));
    }
    text.push_str(
        "\nIts pages tell your agent what to do, and BetterStudio can't judge them: read them \
         before you say yes. BetterStudio itself runs nothing from the package. Through the skill, \
         an agent can run only the tools above.\n",
    );
    text
}

/// The text of `value`'s field `key`.
fn field(value: &Value, key: &str) -> String {
    escape_invisible(value[key].as_str().unwrap_or("?"))
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn list_text(output: &Value) -> String {
    let mut text = String::new();
    let skills = items(&output["skills"]);
    if skills.is_empty() {
        text.push_str("This project has no skills.\n");
    }
    for skill in skills {
        text.push_str(&format!(
            "{} {}: {}\n",
            field(skill, "id"),
            field(skill, "version"),
            state_text(skill)
        ));
        if skill["use_when"].is_string() {
            text.push_str(&format!("  Use when: {}\n", field(skill, "use_when")));
        }
        text.push_str(&problems_text(skill));
    }
    let available = items(&output["available"]);
    if available.is_empty() {
        text.push_str("BetterStudio comes with no other skills.\n");
    } else {
        text.push_str("Could be installed:\n");
    }
    for skill in available {
        text.push_str(&format!(
            "  {} {} ({}): {}\n",
            field(skill, "id"),
            field(skill, "version"),
            field(skill, "status"),
            field(skill, "use_when")
        ));
    }
    text
}

fn state_text(skill: &Value) -> &'static str {
    match skill["state"].as_str() {
        Some("ready") => "READY",
        Some("stopped") => "STOPPED",
        Some("not_here") => "NOT ON THIS COMPUTER",
        Some("needs_approval") => "WAITS FOR A PERSON'S APPROVAL",
        Some("changed") => "CHANGED SINCE IT WAS INSTALLED",
        Some("available") => "not in this project",
        _ => "CAN'T BE READ",
    }
}

fn problems_text(skill: &Value) -> String {
    let mut text = String::new();
    for problem in items(&skill["problems"]) {
        let message = problem["message"].as_str().unwrap_or("?");
        for (nth, line) in message.lines().enumerate() {
            let start = if nth == 0 { "Problem: " } else { "  " };
            text.push_str(&format!("  {start}{}\n", escape_invisible(line)));
        }
    }
    for gap in items(&skill["gaps"]) {
        let gap = escape_invisible(gap.as_str().unwrap_or("?"));
        text.push_str(&format!("  Note: it {gap}\n"));
    }
    text
}

fn inspect_text(output: &Value) -> String {
    let mut text = format!(
        "{} {}: {}\n  checksum {}\n",
        field(output, "id"),
        field(output, "version"),
        state_text(output),
        field(output, "sha256")
    );
    text.push_str(&problems_text(output));
    if output["about"].is_object() {
        text.push_str(&about_text(&output["about"]));
    }
    text
}

/// What a trusted package, or one a person is asked about, says about itself.
fn about_text(about: &Value) -> String {
    let mut text = String::new();
    let mut line = |name: &str, value: String| text.push_str(&format!("  {name}: {value}\n"));
    let list = |key: &str| {
        let words: Vec<_> = (items(&about[key]).iter())
            .map(|word| escape_invisible(word.as_str().unwrap_or("?")))
            .collect();
        match words.is_empty() {
            true => "nothing".into(),
            false => words.join(", "),
        }
    };
    line("Status", field(about, "status"));
    line("Use when", field(about, "use_when"));
    line("Not when", field(about, "not_when"));
    line("What it does", field(about, "description"));
    line("What it gives", field(about, "outputs"));
    line("Needs", list("requires"));
    line("Can do without", list("optional"));
    line("May leave behind", list("changes"));
    line("Conflicts with", list("conflicts"));
    let optional = |value: &Value| match value["optional"].as_bool() {
        Some(true) => ", optional",
        _ => "",
    };
    if items(&about["tools"]).is_empty() {
        line("May run", "no tools".into());
    }
    for tool in items(&about["tools"]) {
        let versions: Vec<_> = items(&tool["versions"])
            .iter()
            .map(Value::to_string)
            .collect();
        let here = match (tool["runs_version"].as_u64(), tool["tested"].as_bool()) {
            (Some(version), Some(true)) => format!("version {version} here"),
            (Some(version), _) => format!("version {version} here, which it wasn't tested with"),
            (None, _) => "can't run here".into(),
        };
        line(
            "May run",
            format!(
                "{} (tested with version {}; {here}{})",
                field(tool, "name"),
                versions.join(", "),
                optional(tool)
            ),
        );
    }
    line("Only names", list("mentions"));
    for skill in items(&about["skills"]) {
        line(
            "Needs the skill",
            format!(
                "{} ({} or later, earlier than {}{})",
                field(skill, "id"),
                field(skill, "from"),
                field(skill, "below"),
                optional(skill)
            ),
        );
    }
    for source in items(&about["sources"]) {
        line(
            "Source",
            format!(
                "{} ({}), {}. {}",
                field(source, "title"),
                field(source, "link"),
                field(source, "license"),
                field(source, "credit")
            ),
        );
    }
    text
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
